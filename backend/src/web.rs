//! Pages and pictures of any site, for the coach. The addresses come from an agent and from other
//! pages, so they are not trusted: https only, public addresses only (never this PC or the home
//! network), no cookies, nothing huge, and no page that the site closes to programs.

use std::collections::HashMap;
use std::io::Read as _;
use std::net::{IpAddr, ToSocketAddrs};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use clockmanage_core::i18n::tr;
use clockmanage_core::page::{self, Page};
use clockmanage_core::races::Read;
use reqwest::blocking::Client;
use reqwest::dns::{Addrs, Name, Resolve, Resolving};
use reqwest::Url;

/// For the answer and for every piece of it; for a page or a picture as a whole.
const TIMEOUT: Duration = Duration::from_secs(20);
const TIMEOUT_WHOLE: Duration = Duration::from_secs(40);
const MAX_PAGE: u64 = 4 << 20;
const MAX_PICTURE: u64 = 12 << 20;
/// What was read this lately is read again only when asked to: the app checks a race on the pages
/// the agent has just seen.
const KEPT: Duration = Duration::from_secs(15 * 60);
/// Sites whose terms forbid programs to read them; their robots.txt doesn't say so.
const NOT_FOR_PROGRAMS: [&str; 2] = ["finishers.com", "nazavody.cz"];

/// An address on the internet, not in the home network or on this PC. 198.18.0.0/15 passes: behind
/// some VPNs every name leads there.
fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(a) => {
            let [x, y, z, _] = a.octets();
            !(a.is_private() || a.is_loopback() || a.is_link_local() || a.is_documentation() || x == 0 || x >= 224 || (x == 100 && y & 0xc0 == 64) || (x == 192 && y == 0 && z == 0))
        }
        // Only what is handed out to everybody, without the ranges that lead to an IPv4 address.
        IpAddr::V6(a) => match a.segments() {
            [0x2001, 0 | 0xdb8, ..] | [0x2002, ..] => false,
            [first, ..] => first & 0xe000 == 0x2000,
        },
    }
}

/// Names lead to public addresses only, whatever their owner has put there.
struct Public;

impl Resolve for Public {
    fn resolve(&self, name: Name) -> Resolving {
        // shortcut: holds the client's thread while the system looks the name up; move it to a
        // thread of its own if many sites are ever read at once.
        let found = (name.as_str(), 0).to_socket_addrs().map(|all| all.filter(|a| is_public(a.ip())).collect::<Vec<_>>());
        Box::pin(std::future::ready(match found {
            Ok(some) if !some.is_empty() => Ok(Box::new(some.into_iter()) as Addrs),
            Ok(_) => Err("not a public address".into()),
            Err(e) => Err(e.into()),
        }))
    }
}

fn may_visit(url: &Url) -> bool {
    url.scheme() == "https" && url.domain().is_some_and(|d| d.contains('.')) && url.port().is_none() && url.username().is_empty() && url.password().is_none()
}

fn client() -> &'static Client {
    static CLIENT: OnceLock<Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let follow = reqwest::redirect::Policy::custom(|a| if a.previous().len() > 5 || !may_visit(a.url()) { a.stop() } else { a.follow() });
        Client::builder().user_agent(crate::meals::USER_AGENT).connect_timeout(Duration::from_secs(10)).timeout(TIMEOUT).redirect(follow).dns_resolver(Arc::new(Public)).build().expect("web client")
    })
}

fn silent(why: impl ToString) -> Read {
    Read::Silent(why.to_string())
}

/// Gets `url`, at most `max` bytes: where it led and what came, or why there is nothing to read.
fn get(url: &Url, max: u64, kind: &str) -> Result<(Url, Vec<u8>), Read> {
    let res = client().get(url.clone()).send().map_err(|e| silent(e.without_url()))?;
    let status = res.status();
    if status.as_u16() == 404 || status.as_u16() == 410 {
        return Err(Read::Gone);
    }
    if !status.is_success() {
        return Err(silent(format!("HTTP {}", status.as_u16())));
    }
    let is = res.headers().get("content-type").and_then(|t| t.to_str().ok()).unwrap_or(kind).to_ascii_lowercase();
    if !is.contains(kind) {
        return Err(silent(is));
    }
    let at = res.url().clone();
    let bytes = whole(res.take(max + 1), Instant::now() + TIMEOUT_WHOLE).map_err(|e| silent(e.kind()))?;
    // Half a page may lack the very line that says "sold out".
    if bytes.len() as u64 > max { Err(silent(tr("races_the_page_is_too_big"))) } else { Ok((at, bytes)) }
}

/// All that comes until `end`: a site that drips would hold the coach for hours.
fn whole(mut from: impl std::io::Read, end: Instant) -> std::io::Result<Vec<u8>> {
    let (mut all, mut piece) = (vec![], [0; 16 << 10]);
    loop {
        match from.read(&mut piece)? {
            0 => return Ok(all),
            n => all.extend_from_slice(&piece[..n]),
        }
        if Instant::now() > end {
            return Err(std::io::ErrorKind::TimedOut.into());
        }
    }
}

/// The rules of a site (RFC 9309): one that has none or keeps them to itself allows everything; of
/// one that gives no answer nobody knows.
fn rules_in(robots: Result<(Url, Vec<u8>), Read>) -> Result<String, Read> {
    match robots {
        Ok((_, bytes)) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
        Err(Read::Silent(why)) if !why.starts_with("HTTP 4") || why == "HTTP 429" => Err(silent(why)),
        Err(_) => Ok(String::new()),
    }
}

/// Whether the site lets programs read `url`, or why not.
fn allowed(url: &Url) -> Result<(), Read> {
    const A_DAY: Duration = Duration::from_secs(24 * 3600);
    static RULES: OnceLock<Mutex<HashMap<String, (Instant, String)>>> = OnceLock::new();
    let rules = RULES.get_or_init(Default::default);
    let host = url.domain().unwrap_or_default().to_string();
    let closed = || silent(tr("races_the_site_closes_it_to_programs"));
    if NOT_FOR_PROGRAMS.iter().any(|site| host.strip_suffix(site).is_some_and(|sub| sub.is_empty() || sub.ends_with('.'))) {
        return Err(closed());
    }
    let known = rules.lock().unwrap_or_else(|e| e.into_inner()).get(&host).filter(|(at, _)| at.elapsed() < A_DAY).map(|(_, txt)| txt.clone());
    let txt = match known {
        Some(txt) => txt,
        None => {
            let txt = rules_in(get(&url.join("/robots.txt").map_err(silent)?, 1 << 20, ""))?;
            rules.lock().unwrap_or_else(|e| e.into_inner()).insert(host, (Instant::now(), txt.clone()));
            txt
        }
    };
    let path = url.query().map_or_else(|| url.path().to_string(), |q| format!("{}?{q}", url.path()));
    if page::robots_allow(&txt, &path) { Ok(()) } else { Err(closed()) }
}

/// The address as the app may visit it, without the part for the browser.
pub fn address(url: &str) -> Option<Url> {
    let mut url = Url::parse(url.trim()).ok()?;
    url.set_fragment(None);
    if url.scheme() == "http" {
        url.set_scheme("https").ok()?;
    }
    may_visit(&url).then_some(url)
}

/// The HTML at `url` and where it led to.
pub fn html(url: &str) -> Result<(Url, String), Read> {
    #[cfg(test)]
    if let Some(read) = tests::HTML.lock().unwrap().get(url) {
        return read.clone().map(|html| (Url::parse(url).unwrap(), html));
    }
    let url = address(url).ok_or_else(|| silent(tr("races_only_public_https_pages")))?;
    allowed(&url)?;
    let (at, bytes) = get(&url, MAX_PAGE, "html")?;
    if at.domain() != url.domain() {
        allowed(&at)?;
    }
    let html = String::from_utf8_lossy(&bytes);
    // An old encoding: "vyprodáno" wouldn't be found in it.
    let (lost, kept): (Vec<char>, Vec<char>) = html.chars().filter(|c| !c.is_ascii()).partition(|c| *c == '\u{fffd}');
    if lost.len() > kept.len() {
        return Err(silent(tr("races_the_page_is_in_an_old_encoding")));
    }
    Ok((at, html.into_owned()))
}

/// Reads the page at `url`: where it led to and what it says, its links and photos in full.
/// Unless `again`, one read in the last minutes is taken as it was.
pub fn page(url: &str, again: bool) -> (String, Read) {
    #[cfg(test)]
    if let Some(read) = tests::SITES.lock().unwrap().get(url) {
        return (url.to_string(), read.clone());
    }
    type Seen = HashMap<String, (Instant, (String, Read))>;
    static SEEN: OnceLock<Mutex<Seen>> = OnceLock::new();
    let seen = || SEEN.get_or_init(Default::default).lock().unwrap_or_else(|e| e.into_inner());
    if let Some((_, read)) = seen().get(url).filter(|(at, _)| !again && at.elapsed() < KEPT) {
        return read.clone();
    }
    let read = match html(url) {
        Ok((at, html)) => (at.to_string(), Read::Page(in_full(page::read(&html), &at))),
        Err(read) => (url.to_string(), read),
    };
    let mut seen = seen();
    seen.retain(|_, (at, _)| at.elapsed() < KEPT);
    // One that didn't answer may do so the next time.
    if !matches!(read.1, Read::Silent(_)) {
        seen.insert(url.to_string(), (Instant::now(), read.clone()));
    }
    read
}

/// Its links and photos as whole addresses, without those that lead nowhere else.
fn in_full(mut page: Page, at: &Url) -> Page {
    // Without what a visit adds to it.
    page.at = at.as_str().split('?').next().unwrap_or_default().to_string();
    // RACE RESULT draws its form with a program, but its data offers an entry while one can enter.
    let over = at.domain().is_some_and(|d| d.starts_with("my") && d.ends_with(".raceresult.com")) && !page.sells;
    // A Google form that takes no more entries says so in the visitor's language, and here in all.
    if over || at.path().ends_with("/closedform") {
        page.text += "\n[data: registration closed]";
    }
    let full = |to: &str| at.join(to.trim()).ok().and_then(|to| address(to.as_str()));
    page.links = page.links.into_iter().filter_map(|(words, to)| Some((words, full(&to)?))).filter(|(_, to)| to != at).map(|(words, to)| (words, to.to_string())).collect();
    page.photos = page.photos.iter().filter_map(|p| Some(full(p)?.to_string())).collect();
    page
}

/// The answer of a service that is there for programs.
pub fn json(url: &str) -> Result<serde_json::Value, String> {
    #[cfg(test)]
    return tests::map(url);
    #[cfg(not(test))]
    {
        let url = address(url).ok_or(tr("races_only_public_https_pages"))?;
        let (_, bytes) = get(&url, MAX_PAGE, "json").map_err(|e| if let Read::Silent(why) = e { why } else { "HTTP 404".into() })?;
        serde_json::from_slice(&bytes).map_err(|e| e.to_string())
    }
}

/// A picture of a race. Waits for the site: never on a UI thread.
pub fn picture(url: &str) -> Result<Vec<u8>, String> {
    let url = address(url).ok_or(tr("races_only_public_https_pages"))?;
    get(&url, MAX_PICTURE, "image/").map(|(_, bytes)| bytes).map_err(|e| format!("{e:?}"))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Pages that tests put in place of the real ones.
    pub static SITES: std::sync::LazyLock<Mutex<HashMap<String, Read>>> = std::sync::LazyLock::new(Default::default);
    /// The same for what is read as HTML: the calendar.
    pub static HTML: std::sync::LazyLock<Mutex<HashMap<String, Result<String, Read>>>> = std::sync::LazyLock::new(Default::default);

    /// What the map knows in tests: two towns near each other, two far away, two of one name and a country. About "Offline" and London it gives no answer.
    pub fn map(url: &str) -> Result<serde_json::Value, String> {
        if url.contains("/get?id=4&") {
            return Ok(serde_json::json!({ "id": 4, "name": "Vienna", "country": "Austria", "country_code": "AT", "latitude": 48.2085, "longitude": 16.3721, "feature_code": "PPLC" }));
        }
        let name = url.split("&name=").nth(1).ok_or("timed out")?;
        let (lat, lon, country, code, kind) = match name {
            "Praha" => (50.088, 14.4208, "Czechia", "CZ", "PPLC"),
            "Nymburk" => (50.1861, 15.0417, "Czechia", "CZ", "PPL"),
            "Madrid" => (40.4165, -3.7026, "Spain", "ES", "PPLC"),
            "Wien" | "Vienna" => (48.2085, 16.3721, "Österreich", "AT", "PPLC"),
            "Austria" => (47.3333, 13.3333, "Austria", "AT", "PCLI"),
            "Dvur%2DKralove" => return Ok(serde_json::json!({ "results": [{ "id": 7, "name": "Dvur-Kralove", "latitude": 50.4, "longitude": 15.8, "feature_code": "PPL" }] })),
            "Jesenice" => {
                let town = |id: u32, region: &str, lat: f64, lon: f64, people: u32| serde_json::json!({ "id": id, "name": name, "admin1": region, "country": "Czechia", "country_code": "CZ", "latitude": lat, "longitude": lon, "population": people, "feature_code": "PPL" });
                return Ok(serde_json::json!({ "results": [town(1, "Praha", 49.968, 14.5135, 9000), town(2, "Plzeň", 49.5, 13.4, 1700)] }));
            }
            "Offline" | "London" => return Err("timed out".into()),
            _ => return Ok(serde_json::json!({})),
        };
        let id = if name == "Vienna" { 4 } else { name.len() };
        Ok(serde_json::json!({ "results": [{ "id": id, "name": name, "country": country, "country_code": code, "latitude": lat, "longitude": lon, "feature_code": kind }] }))
    }

    #[test]
    fn only_addresses_of_the_internet_are_visited() {
        for (ip, public) in [
            ("93.184.216.34", true), ("2606:2800:220:1::1", true), ("172.32.0.1", true), ("100.128.0.1", true), ("198.18.0.1", true),
            ("127.0.0.1", false), ("10.0.0.1", false), ("192.168.1.1", false), ("172.16.0.1", false), ("169.254.169.254", false), ("100.64.0.1", false), ("0.0.0.0", false), ("255.255.255.255", false), ("224.0.0.1", false),
            ("::1", false), ("::", false), ("fe80::1", false), ("fd00::1", false), ("::ffff:127.0.0.1", false), ("2002:7f00:1::", false), ("2001::1", false), ("64:ff9b::7f00:1", false),
        ] {
            assert_eq!(is_public(ip.parse().unwrap()), public, "{ip}");
        }
        for (url, ok) in [
            ("https://www.beh.cz/2027#kdy", true), ("http://www.beh.cz", true),
            ("https://127.0.0.1/", false), ("https://[::1]/", false), ("https://2130706433/", false), ("https://localhost/", false), ("https://router/", false), ("https://beh.cz:8443/", false), ("https://me:pass@beh.cz/", false),
            ("file:///c:/x", false), ("ftp://beh.cz/", false), ("javascript:alert(1)", false), ("", false),
        ] {
            assert_eq!(address(url).is_some(), ok, "{url}");
        }
        assert_eq!(address("http://www.beh.cz/a?b#c").unwrap().as_str(), "https://www.beh.cz/a?b");
        // Their terms say no: nothing is asked of them at all.
        for closed in ["https://www.nazavody.cz/zavod/1", "https://finishers.com/"] {
            assert!(allowed(&address(closed).unwrap()).is_err(), "{closed}");
        }
        // A name that leads home: most systems know this one.
        assert!(matches!(html("https://localhost.localdomain/").unwrap_err(), Read::Silent(_)));
    }

    #[test]
    fn a_site_whose_rules_dont_come_is_left_alone() {
        let here = Url::parse("https://www.beh.cz/robots.txt").unwrap();
        assert_eq!(rules_in(Ok((here, b"User-agent: *".to_vec()))), Ok("User-agent: *".into()));
        for none in [Read::Gone, silent("HTTP 403")] {
            assert_eq!(rules_in(Err(none)), Ok(String::new()));
        }
        for unknown in ["HTTP 429", "HTTP 503", "error sending request"] {
            assert_eq!(rules_in(Err(silent(unknown))), Err(silent(unknown)));
        }
    }

    #[test]
    fn links_and_photos_are_whole_addresses() {
        let html = "<a href=\"prihlaska?a=1#x\">Enter</a><a href=\"#top\">Top</a><a href=\"mailto:a@b.cz\">Mail</a><a href=\"//form.cz/1\">Form</a><meta property=\"og:image\" content=\"/img/a b.jpg\">";
        let page = in_full(page::read(html), &Url::parse("https://www.beh.cz/2027/").unwrap());
        assert_eq!(page.links, [("Enter".to_string(), "https://www.beh.cz/2027/prihlaska?a=1".to_string()), ("Form".into(), "https://form.cz/1".into())]);
        assert_eq!(page.photos, ["https://www.beh.cz/img/a%20b.jpg"]);
    }

    #[test]
    fn a_google_form_that_takes_no_more_entries_is_closed() {
        let form = |at: &str| Read::Page(in_full(page::read("<p>このフォームは回答の受け付けを終了しました</p>"), &Url::parse(at).unwrap()));
        assert!(form("https://docs.google.com/forms/d/e/1/closedform").page().is_some_and(|p| !clockmanage_core::races::closed(&p.text).is_empty()));
        assert!(form("https://docs.google.com/forms/d/e/1/viewform").page().is_none());
    }

    #[test]
    fn a_race_result_form_says_in_its_data_whether_one_can_enter() {
        let form = |at: &str, offers: &str| {
            let data = format!("<script type=\"application/ld+json\">{{\"@type\": \"SportsEvent\", \"name\": \"Lauf\", \"startDate\": \"2027-05-15\", \"offers\": {offers}}}</script>");
            let Read::Page(page) = Read::Page(in_full(page::read(&data), &Url::parse(at).unwrap())) else { panic!() };
            clockmanage_core::races::closed(&page.text).len()
        };
        let open = "{\"availability\": \"https://schema.org/InStock\"}";
        for (at, offers, closed) in [("https://my.raceresult.com/1/registration", open, 0), ("https://my2.raceresult.com/1/registration", "null", 1), ("https://my.raceresult.com/1/registration", "null", 1), ("https://www.beh.cz/", "null", 0), ("https://www.raceresult.com/", "null", 0)] {
            assert_eq!(form(at, offers), closed, "{at} {offers}");
        }
    }

    #[test]
    fn a_page_that_drips_is_given_up() {
        struct Drip;
        impl std::io::Read for Drip {
            fn read(&mut self, to: &mut [u8]) -> std::io::Result<usize> {
                std::thread::sleep(Duration::from_millis(5));
                to[0] = b'x';
                Ok(1)
            }
        }
        assert_eq!(whole(Drip, Instant::now() + Duration::from_millis(30)).unwrap_err().kind(), std::io::ErrorKind::TimedOut);
        assert_eq!(whole(&b"all of it"[..], Instant::now() + Duration::from_secs(5)).unwrap(), b"all of it");
    }
}
