//! Races one can still enter: the 10 km runs, half marathons and marathons that the coach of Sport
//! finds (`crate::coach`). **A race that is sold out must never show.**
//!
//! No calendar and no single page can be trusted with that, so a race is kept only with a proof:
//! the organiser's own words that entries are open, standing on a page the app has read itself.
//! Words such as "sold out" or "waiting list" on any of its pages stand against it until the agent
//! has said of each that it is about something else (another distance, an earlier year, a price
//! step). Then the app reads the same pages again and again, without the agent: once the proof is
//! gone or there is one such word more, the race is gone too ([`Race::check`]), and one that wasn't
//! checked for a day and a half doesn't show ([`Race::shown`]). What can't be known doesn't show.
//!
//! Pure: the app fetches the pages (`backend/src/web.rs`) and keeps the races (`backend/src/coach.rs`).

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::{Ts, MIN};
use crate::i18n::tr;
use crate::page::{fold, Folded, Page};
use crate::tr;

/// A race shows this long after its last good check.
pub const FRESH: i64 = 36 * 60 * MIN;
/// The most races kept.
pub const MAX_RACES: usize = 24;
/// A page with fewer letters says nothing: a form that needs JavaScript or a login, repairs.
const SAYS_NOTHING: usize = 200;
/// How many days ahead a race may be.
const AHEAD: i64 = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum Distance {
    #[serde(rename = "10k")]
    Ten,
    #[serde(rename = "half")]
    Half,
    #[serde(rename = "marathon")]
    Marathon,
}

impl Distance {
    pub const ALL: [Distance; 3] = [Distance::Ten, Distance::Half, Distance::Marathon];

    pub fn label(self) -> &'static str {
        match self {
            Distance::Ten => tr("races_10_km"),
            Distance::Half => tr("races_half_marathon"),
            Distance::Marathon => tr("races_marathon"),
        }
    }

    /// Its name for the agent, and its part of the calendar.
    pub fn key(self) -> &'static str {
        match self {
            Distance::Ten => "10k",
            Distance::Half => "half",
            Distance::Marathon => "marathon",
        }
    }
}

// ---- words ----

/// Words that say nobody can enter, or not everybody, or not yet. Seen on the sites of races, or
/// what their languages say; compared without accents and signs ([`fold`]). Parts of words on
/// purpose: endings differ, and pages glue words together.
const CLOSED: [&str; 29] = [
    "sold out|soldout|out of stock|fully booked|now full|is full|are full|race full|event full|no places left|no spots left|no more places|no longer available|0 remaining places|0 places left|has been reached|limit reached|capacity reached|at capacity",
    "registration closed|registration is closed|registration has closed|registration is now closed|registrations closed|registrations are closed|entries closed|entries are closed|entries have closed|entry closed|entry is closed|entry has closed|registration ended|registration has ended",
    "waiting list|waitlist|wait list|ballot|lottery|has been drawn|charity places|charity entries|registration code|with code|resale|cancelled|canceled|postponed",
    "not yet open|opens on|open on|opening soon|coming soon|registration opens|entries open on|will open|in preparation",
    "vyprodán|vyprodan|naplněn|registrace ukončen|registrace je ukončen|registrace byla ukončen|ukončena registrace|ukončeno|registrace uzavřen|registrace je uzavřen|přihlášky uzavřen|uzavřena registrace|plně obsazen|kapacita obsazen|čekací listin|náhradníc|losování|zrušen|s kódem|registrace bude|registrace začne|registrace se připravuje",
    "vypredan|naplnen|registrácia ukončen|registrácia uzavret|registrácia je uzavret|registráciu sme zastavili|čakac|registrácia sa pripravuje|registrácia bude",
    "ausverkauft|ausgebucht|ausgeschöpft|vergriffen|anmeldung geschlossen|anmeldung ist geschlossen|anmeldungen geschlossen|anmeldung beendet|warteliste|limit erreicht|limit ist|teilnehmerlimit|startplatzbörse|verlosung|losverfahren|auslosung|abgesagt|verschoben|anmeldung startet|anmeldung öffnet|anmeldestart",
    "est complet|sont complet|course complète|épreuve complète|affiche complet|marathon complet|inscriptions closes|inscriptions fermées|inscriptions terminées|inscriptions sont closes|inscriptions sont fermées|épuisé|liste d'attente|tirage au sort|seconde chance|annulé|reporté|ouverture des inscriptions",
    "agotad|agotar los|inscripciones cerradas|inscripción cerrada|cerrado inscripciones|cerradas las inscripciones|lista de espera|completo el cupo|plazas completas|sorteo|cancelad|aplazad|apertura de inscripciones",
    "esaurit|iscrizioni chiuse|iscrizioni sono chiuse|lista d'attesa|sorteggio|annullat|rinviat|apertura iscrizioni",
    "esgotad|inscrições encerradas|inscrições fechadas|adiad",
    "uitverkocht|volgeboekt|wachtlijst|inschrijving gesloten|inschrijving is gesloten|loting|afgelast",
    "wyczerpan|zostały zakończone|zapisy zakończone|zapisy zamknięte|lista rezerwowa|lista oczekujących|brak miejsc|wyprzedan|losowani|odwołan|zapisy ruszą|zapisy wystartują|start zapisów",
    "betelt|várólista|nevezés lezár|létszámot|elkelt|telt ház|sorsolás|elmarad",
    "epuizat|înscrieri închise|înscrierile sunt închise|înscrierile s-au încheiat|listă de așteptare|lista de așteptare|anulat",
    "slutsål|fullbokat|fulltecknat|kölista|väntelista|anmälan stängd|anmälan är stängd|lottning|inställt",
    "udsolgt|venteliste|tilmelding lukket|tilmeldingen er lukket|lodtrækning|aflyst",
    "utsolgt|fulltegnet|påmelding stengt|påmeldingen er stengt|avlyst|loddtrekning",
    "loppuunmyyty|täynnä|ilmoittautuminen päättynyt|ilmoittautuminen on päättynyt|ilmoittautuminen suljettu|jonotuslista|peruttu|peruutettu",
    "välja müüdud|registreerimine suletud|registreerimine on suletud|izpārdot|reģistrācija slēgta|registracija uždaryta|išparduot",
    "razprodan|rasprodan|prijave so zaprte|prijave zatvorene|prijave su zatvorene|lista čekanja|čakalna lista|popunjen|otkazan",
    "εξαντλ|εγγραφές έκλεισαν|εγγραφές έχουν κλείσει|λίστα αναμονής|ακυρώθηκε",
    "tükendi|kayıtlar kapandı|kayıtlar kapanmıştır|kontenjan dol|bekleme listesi",
    "распродан|мест нет|мест больше нет|нет мест|нет свободных мест|слоты закончились|закончились слоты|регистрация закрыта|закрыта регистрация|регистрация завершена|регистрация окончена|лист ожидания|лимит участников|лимит исчерпан|лотере|жеребьёвк|отменён|отменен|перенесён|перенесен|регистрация откроется|открытие регистрации",
    "розпродан|місць немає|немає місць|слоти закінчил|реєстрацію закрито|реєстрація закрита|реєстрацію завершено|лист очікування|скасован",
    "разпродаден|регистрацията е затворена|списък на чакащите",
    "完売|受付終了|締め切り|締切|満員|定員に達し|抽選",
    "售罄|报名截止|報名截止|额满|額滿|名额已满|抽签|抽籤|매진|마감|대기자",
    "אזל|ההרשמה נסגרה|نفدت|أغلق التسجيل",
];

/// Words of a sentence or a button about entering a race.
const ENTRY: [&str; 9] = [
    "regist|sign up|signup|enter |entry|entries|book |bib|places|spots|slots|on sale",
    "přihlá|prihlá|zápis|volných míst|volná míst|voľných miest|účastník|startovn|štartovn",
    "anmeld|melde|startpl|ticket|buchen|frei|inscri|apúnt|dorsal|plazas|iscri|pettoral|posti|vagas|inschrij|schrijf|startbewij|plaatsen",
    "zapis|rejestr|zgłosz|miejsc|nevez|regisztr|înregistr|locuri|anmäl|plats|tilmeld|påmeld|meld deg|plads|plass|startnummer|ilmoitt|osallistu|paikko",
    "osavõt|pieteik|prijav|εγγραφ|kayıt|başvur",
    "регистр|участ|слот|заявк|мест|билет|реєстр|місц|квит|записв",
    "エントリー|申込|申し込み|受付|募集|报名|報名|접수|신청|참가",
    "הרשמה|להירשם|تسجيل|التسجيل",
    "dossard",
];

/// Words of a sentence that says it: a button alone ("Register") stays on a page after the last
/// place is gone.
const SAYS_OPEN: [&str; 7] = [
    "open|available|places left|spots left|remaining|on sale",
    "otevřen|otvoren|otevřel|spust|zahájen|volných míst|volná míst|voľných miest|probíhá|prebieha|běží",
    "öffnet|offen|frei|verfügbar|möglich|plätze|läuft|ouvert|disponib|abiert|quedan|apert|abert|disponí|geopend|beschikbaar",
    "otwart|trwają|wolnych miejsc|ruszyły|wystartowały|megnyí|elindult|nyitva|deschis",
    "öppen|öppn|åben|åbn|åpen|åpn|auki|avoin|käynniss|avattu|avatud|atvērt|atidaryt|vyksta|odprt|u toku|traju|ανοιχτ|ανοικτ|άνοιξ|açık|açıldı|başladı",
    "открыт|идёт|доступн|осталось|свободн|відкрит|триває|залишилос|вільн|отворен",
    "受付中|募集中|开放|正在报名|報名中|접수 중|접수중|פתוח|مفتوح",
];

/// Sites that list races of others: what they say of entries is often wrong, and some say "open"
/// of every race.
const CALENDARS: [&str; 22] = [
    "running.life", "jogging-plus.com", "ahotu.com", "worldsmarathons.com", "finishers.com", "letsdothis.com", "timeoutdoors.com", "raceraves.com", "findarace.com", "marathonballot.com", "marathons.com", "aims-worldrunning.org",
    "worldathletics.org", "svetbehu.cz", "behej.com", "bezvabeh.cz", "ceskybeh.cz", "runnersworld.de", "laufen.de", "beh.sk", "maratonypolskie.pl", "actigo.app",
];

fn list(of: &'static OnceLock<Vec<String>>, groups: &[&str]) -> &'static [String] {
    of.get_or_init(|| groups.iter().flat_map(|g| g.split('|')).map(|w| fold(w) + if w.ends_with(' ') { " " } else { "" }).collect())
}

fn has(folded: &str, words: &[String]) -> bool {
    words.iter().any(|w| folded.contains(w.as_str()))
}

fn about_entries(folded: &str) -> bool {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    has(&format!("{folded} "), list(&WORDS, &ENTRY))
}

fn says_open(folded: &str) -> bool {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    has(folded, list(&WORDS, &SAYS_OPEN))
}

/// A place on a page that says entries are closed, or may say so.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Closed {
    /// The same as long as the words right around it are the same. Numbers don't count, unless they
    /// are a distance: how many places are left changes every day.
    pub id: String,
    /// What stands there.
    pub words: String,
    /// How many times the page has it.
    pub times: usize,
}

/// Every such place in the text of a page.
pub fn closed(text: &str) -> Vec<Closed> {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    let f = Folded::new(text);
    let mut spans: Vec<(usize, usize)> = list(&WORDS, &CLOSED).iter().flat_map(|w| f.text.match_indices(w.as_str()).map(|(at, w)| (at, at + w.len()))).collect();
    spans.sort();
    let mut found: Vec<Closed> = vec![];
    // "registrace uzavřena" and "uzavřena registrace", "sold out" and "waiting list" next to it are
    // one place.
    spans.dedup_by(|next, last| next.0 <= last.1 + 1 && { last.1 = last.1.max(next.1); true });
    for (from, to) in spans {
        let id = format!("{:06x}", hash(&without_numbers(&f.text[f.before(from, 8)..f.after(to, 4)])) & 0xff_ffff);
        let words = text[f.place(text, f.before(from, 20), f.after(to, 10))].split_whitespace().collect::<Vec<_>>().join(" ");
        match found.iter_mut().find(|c| c.id == id && c.words == words) {
            Some(same) => same.times += 1,
            None => found.push(Closed { id, words, times: 1 }),
        }
    }
    found
}

/// Folded words with only the numbers of distances ("10 km", "21 1 km").
fn without_numbers(folded: &str) -> String {
    let number = |w: &&&str| w.starts_with(|c: char| c.is_numeric());
    let words: Vec<&str> = folded.split(' ').collect();
    let keep = |i: usize| !number(&&words[i]) || words[i..].iter().find(|w| !number(w)).is_some_and(|unit| ["km", "k", "км", "m", "м", "mi", "mile", "miles"].contains(unit));
    (0..words.len()).filter(|i| keep(*i)).map(|i| words[i]).collect::<Vec<_>>().join(" ")
}

/// FNV-1a: the same in every version of the app, as what is saved needs.
fn hash(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// The text names this day: its number close to its year.
fn names_day(text: &str, date: NaiveDate) -> bool {
    use chrono::Datelike;
    let words: Vec<&str> = text.split(' ').collect();
    let (year, whole) = (date.year().to_string(), date.format("%Y%m%d").to_string());
    words.iter().enumerate().any(|(i, w)| *w == whole || *w == year && words[i.saturating_sub(5)..words.len().min(i + 5)].iter().any(|d| d.len() <= 2 && d.parse() == Ok(date.day())))
}

/// The page names the year of the race.
fn names_year(page: &Page, date: NaiveDate) -> bool {
    let year = chrono::Datelike::year(&date).to_string();
    [&page.title, &page.text].into_iter().any(|text| fold(text).split(' ').any(|w| w == year))
}

/// What the agent gets of a page: its beginning, every line about entries, days and distances with
/// the lines around it, each place that says "closed", and the links and photos worth a look.
pub fn for_agent(url: &str, page: &Page) -> Value {
    const START: usize = 1200;
    const LETTERS: usize = 5000;
    static RACE: OnceLock<Vec<String>> = OnceLock::new();
    let race = list(&RACE, &["marat|half|semi|mezza|media|halb|půl|pol|10k|21k|42k|km|race|závod|lauf|course|event|termin|datum|date|kdy|when|wann|когда|дата"]);
    let matters = |line: &str| {
        let folded = fold(line);
        about_entries(&folded) || says_open(&folded) || has(&folded, race) || !closed(line).is_empty()
    };
    let lines: Vec<&str> = page.text.split('\n').flat_map(|l| if l.len() > 300 { l.split_inclusive(". ").collect() } else { vec![l] }).collect();
    let keep: Vec<bool> = lines.iter().map(|l| matters(l)).collect();
    let (mut text, mut read, mut gap) = (String::new(), 0, false);
    for (i, line) in lines.iter().enumerate() {
        read += line.len();
        if read > START && !keep[i.saturating_sub(1)..lines.len().min(i + 2)].contains(&true) {
            gap = true;
            continue;
        }
        if text.len() + line.len() > LETTERS {
            text.push_str("\n[… the rest is left out]");
            break;
        }
        text.push_str(if std::mem::take(&mut gap) { "\n[…]\n" } else { "\n" });
        text.push_str(line.trim_end());
    }
    // Those about entries first.
    let mut links: Vec<Value> = vec![];
    let about = |(words, to): &&(String, String)| about_entries(&format!("{} {}", fold(words), fold(to)));
    let of_race = |(words, to): &&(String, String)| has(&format!("{} {}", fold(words), fold(to)), race);
    for (words, to) in page.links.iter().filter(about).chain(page.links.iter().filter(of_race)) {
        if links.len() < 25 && !links.iter().any(|l| l["to"] == to.as_str()) {
            links.push(json!({ "words": words.chars().take(60).collect::<String>(), "to": to }));
        }
    }
    json!({ "page": url, "title": page.title, "text": text.trim(), "closed_words": closed(&page.text), "links": links })
}

fn host(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://").or(url.strip_prefix("http://"))?;
    let host = rest.split(['/', '?', '#']).next()?;
    // No ports and no logins.
    (host.contains('.') && !host.contains([':', '@', ' '])).then(|| host.strip_prefix("www.").unwrap_or(host))
}

pub fn is_calendar(url: &str) -> bool {
    host(url).is_some_and(|h| CALENDARS.iter().any(|c| h == *c || h.strip_suffix(c).is_some_and(|sub| sub.ends_with('.'))))
}

// ---- a race ----

/// The organiser's words that one can enter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Proof {
    pub distance: Distance,
    /// The page they stand on.
    pub page: String,
    pub words: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Race {
    pub name: String,
    pub date: NaiveDate,
    /// The last day, when it takes more than one.
    #[serde(default)]
    pub last_day: Option<NaiveDate>,
    pub place: String,
    /// The organiser's page about it: what a click opens.
    pub page: String,
    /// The last day of entries, when the organiser names it.
    #[serde(default)]
    pub until: Option<NaiveDate>,
    /// Addresses of pictures of it, the best first; a few may turn out to be no photo.
    #[serde(default)]
    pub photos: Vec<String>,
    pub open: Vec<Proof>,
    /// Its pages, each with the ids of the words on it that say "closed" of something else.
    pub pages: BTreeMap<String, Vec<String>>,
    /// Its page in the calendar it was found in: that one may learn of the last place first.
    #[serde(default)]
    pub calendar: Option<String>,
    /// Where the user wanted it to be.
    #[serde(default)]
    pub near: String,
    pub found: Ts,
    /// The last time everything was still in place; 0 once it was not.
    pub checked: Ts,
}

/// What came of reading a page.
#[derive(Debug, Clone, PartialEq)]
pub enum Read {
    Page(Page),
    /// The site says there is no such page.
    Gone,
    /// No answer this time, or the page is not for reading: a login, a form that is a program.
    Silent(String),
}

impl Read {
    /// The page, if it says anything.
    pub fn page(&self) -> Option<&Page> {
        match self {
            Read::Page(p) if p.text.len() >= SAYS_NOTHING => Some(p),
            _ => None,
        }
    }
}

/// What a check came to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Check {
    Open,
    /// Sold out, closed, or no longer said to be open.
    Closed,
    /// A page didn't answer: nobody knows.
    Unknown,
}

impl Race {
    /// Reads it again: `pages` are its [`pages`](Race::pages) as they are now. Closed, it is hidden
    /// at once; it is kept, as places may be given out again.
    pub fn check(&mut self, pages: &HashMap<String, Read>, now: Ts) -> Check {
        let found = self.look(pages);
        match found {
            Check::Open => self.checked = now,
            Check::Closed => self.checked = 0,
            Check::Unknown => {}
        }
        found
    }

    fn look(&mut self, pages: &HashMap<String, Read>) -> Check {
        for (url, known) in &self.pages {
            let page = match pages.get(url) {
                Some(Read::Gone) => return Check::Closed,
                read => match read.and_then(Read::page) {
                    Some(page) => page,
                    None => return Check::Unknown,
                },
            };
            let mut known = known.clone();
            for found in closed(&page.text).iter().flat_map(|c| std::iter::repeat_n(&c.id, c.times)) {
                match known.iter().position(|k| k == found) {
                    Some(i) => drop(known.swap_remove(i)),
                    None => return Check::Closed,
                }
            }
        }
        let still = |o: &&Proof| pages.get(&o.page).and_then(Read::page).is_some_and(|p| fold(&p.text).contains(&fold(&o.words)));
        let open: Vec<Proof> = self.open.iter().filter(still).cloned().collect();
        if open.is_empty() {
            return Check::Closed;
        }
        self.open = open;
        Check::Open
    }

    /// Entries are open as far as anybody can know, and it is still to come.
    pub fn shown(&self, now: Ts, today: NaiveDate) -> bool {
        (0..FRESH).contains(&(now - self.checked)) && self.date > today && self.until.is_none_or(|until| until >= today)
    }

    pub fn distances(&self) -> Vec<Distance> {
        let mut all: Vec<Distance> = self.open.iter().map(|o| o.distance).collect();
        all.sort();
        all.dedup();
        all
    }

    /// "10 km, Half marathon".
    pub fn distances_line(&self) -> String {
        self.distances().iter().map(|d| d.label()).collect::<Vec<_>>().join(", ")
    }

    /// The same race, found once more.
    pub fn same(&self, other: &Race) -> bool {
        let near = |a: &Race, b: &Race| a.date <= b.last_day.unwrap_or(b.date) && b.date <= a.last_day.unwrap_or(a.date);
        near(self, other) && (self.page.trim_end_matches('/') == other.page.trim_end_matches('/') || fold(&self.name) == fold(&other.name))
    }
}

// ---- what the agent found ----

/// Where the agent says one can enter a distance.
#[derive(Debug, Clone, Deserialize)]
pub struct DraftOpen {
    pub distance: Distance,
    pub quote: String,
    #[serde(default)]
    pub page: Option<String>,
}

/// A race as the agent gives it.
#[derive(Debug, Clone, Deserialize)]
pub struct Draft {
    pub name: String,
    pub date: NaiveDate,
    #[serde(default)]
    pub last_day: Option<NaiveDate>,
    pub place: String,
    pub page: String,
    pub entry_page: String,
    #[serde(default)]
    pub entries_until: Option<NaiveDate>,
    pub open: Vec<DraftOpen>,
    /// The ids of words that say "closed" of something else.
    #[serde(default)]
    pub not_about_it: Vec<String>,
    #[serde(default)]
    pub calendar: Option<String>,
}

impl Draft {
    /// The pages to read before [`Draft::check`].
    pub fn pages(&self) -> Vec<String> {
        let mut all: Vec<String> = [&self.page, &self.entry_page].into_iter().chain(self.open.iter().filter_map(|o| o.page.as_ref())).cloned().collect();
        all.sort();
        all.dedup();
        all
    }

    /// The race, or everything that stands against it.
    pub fn check(&self, pages: &HashMap<String, Read>, wanted: &[Distance], near: &str, now: Ts, today: NaiveDate) -> Result<Race, Vec<String>> {
        let mut no: Vec<String> = vec![];
        let tidy = |s: &str, max: usize| s.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(max).collect::<String>();
        let (name, place) = (tidy(&self.name, 90), tidy(&self.place, 80));
        if name.is_empty() || place.is_empty() {
            no.push(tr("races_a_race_needs_a_name_and").into());
        }
        if self.date <= today || self.date > today + Duration::days(AHEAD) || self.last_day.is_some_and(|last| last < self.date || last > self.date + Duration::days(4)) {
            no.push(tr!("races_the_date_must_be_ahead", days = AHEAD));
        }
        if self.entries_until.is_some_and(|until| until < today) {
            no.push(tr("races_entries_ended").into());
        }
        // Every page is read, and what it says is heard.
        let mut kept: BTreeMap<String, Vec<String>> = BTreeMap::new();
        let mut day = false;
        for url in self.pages() {
            if is_calendar(&url) || host(&url).is_none() {
                no.push(tr!("races_not_the_organisers_page", page = url));
                continue;
            }
            let Some(page) = pages.get(&url).and_then(Read::page) else {
                // The form itself may be a program: then the organiser has to say it in words.
                if url != self.entry_page || url == self.page {
                    no.push(tr!("races_the_page_cant_be_read", page = url));
                }
                continue;
            };
            let all = format!("{} {}", fold(&page.title), fold(&page.text));
            day |= names_day(&all, self.date) || self.last_day.is_some_and(|last| names_day(&all, last));
            let found = closed(&page.text);
            let against: Vec<String> = found.iter().filter(|c| !self.not_about_it.contains(&c.id)).map(|c| format!("[{}] {}", c.id, c.words)).collect();
            if !against.is_empty() {
                no.push(tr!("races_these_words_stand_against_it", page = url, words = against.join(" | ")));
            }
            kept.insert(url, found.into_iter().flat_map(|c| std::iter::repeat_n(c.id, c.times)).collect());
        }
        if !day && !kept.is_empty() {
            no.push(tr!("races_no_page_names_the_day", date = self.date));
        }
        // The organiser's words for each distance.
        let form_says = kept.contains_key(&self.entry_page);
        let mut open: Vec<Proof> = vec![];
        for o in self.open.iter().filter(|o| wanted.contains(&o.distance)) {
            let url = o.page.as_ref().unwrap_or(&self.page);
            let (words, said) = (tidy(&o.quote, 400), fold(&o.quote));
            let Some(page) = pages.get(url).and_then(Read::page) else { continue };
            if said.len() < 8 || said.len() > 300 || !fold(&page.text).contains(&said) {
                no.push(tr!("races_the_quote_isnt_on_the_page", page = url, quote = words));
            } else if !about_entries(&said) || !closed(&o.quote).is_empty() {
                no.push(tr!("races_the_quote_doesnt_say_it", quote = words));
            } else if !names_year(page, self.date) {
                // Last year's "entries are open" stays on many a page.
                no.push(tr!("races_the_page_doesnt_name_the_year", page = url, year = chrono::Datelike::year(&self.date)));
            } else if !form_says && !says_open(&said) {
                no.push(tr!("races_a_button_is_not_enough", quote = words));
            } else {
                open.push(Proof { distance: o.distance, page: url.clone(), words });
            }
        }
        if open.is_empty() && no.is_empty() {
            no.push(tr!("races_no_wanted_distance", distances = wanted.iter().map(|d| d.key()).collect::<Vec<_>>().join(", ")));
        }
        if !no.is_empty() {
            return Err(no);
        }
        let calendar = self.calendar.clone().filter(|c| is_calendar(c));
        let mut photos: Vec<String> = [&self.page, &self.entry_page].into_iter().filter_map(|url| pages.get(url)?.page()).flat_map(|p| p.photos.clone()).collect();
        photos.dedup();
        photos.truncate(3);
        let last_day = self.last_day.filter(|last| *last > self.date);
        Ok(Race { name, date: self.date, last_day, place, page: self.page.clone(), until: self.entries_until, photos, open, pages: kept, calendar, near: near.into(), found: now, checked: now })
    }
}

/// Puts a race among those already there, the soonest first; `false` when it takes its own place.
/// When there are too many, the one goes that was last found open the longest ago.
pub fn add(races: &mut Vec<Race>, mut race: Race) -> bool {
    let old = races.iter().position(|r| r.same(&race)).map(|i| races.remove(i));
    if let Some(old) = &old {
        race.found = old.found;
    }
    races.push(race);
    races.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));
    if races.len() > MAX_RACES {
        let oldest = (0..races.len()).min_by_key(|i| (races[*i].checked, std::cmp::Reverse(*i))).expect("races");
        races.remove(oldest);
    }
    old.is_none()
}

// ---- the calendar ----

/// The calendar the races are looked up in: almost fifty countries, read without a browser. It
/// marks the editions it knows to be sold out; of the others it doesn't say that they are open.
pub const CALENDAR: &str = "https://running.life";

const MONTHS: [&str; 12] = ["january", "february", "march", "april", "may", "june", "july", "august", "september", "october", "november", "december"];

/// Its page with the races of a country: for a month ("2027-05") or for the whole year. Those of
/// "europe", the best-known ones, are all on one page.
pub fn calendar_url(distance: Distance, country: &str, month: Option<&str>, page: u32) -> Option<String> {
    let part = match distance {
        Distance::Ten => "10k-races",
        Distance::Half => "half-marathons",
        Distance::Marathon => "marathon-calendar",
    };
    let country = fold(country).replace(' ', "-");
    if country.is_empty() || !country.is_ascii() {
        return None;
    }
    if country == "europe" {
        return Some(format!("{CALENDAR}/{part}/{country}"));
    }
    let month = match month {
        Some(m) => {
            let (year, month) = m.split_once('-')?;
            format!("/{}-{}", MONTHS.get(month.parse::<usize>().ok()?.checked_sub(1)?)?, year.parse::<u16>().ok()?)
        }
        None => String::new(),
    };
    Some(format!("{CALENDAR}/{part}/{country}{month}{}", if page > 1 { format!("?page={page}") } else { String::new() }))
}

/// A race of the calendar.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Listed {
    pub name: String,
    pub date: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_day: Option<String>,
    pub place: String,
    pub distances: Vec<String>,
    pub link: String,
}

/// The races on a page of the calendar, without those it marks (sold out, closed, cancelled, with
/// no fixed date yet), and how many of these there were.
pub fn calendar(html: &str) -> (Vec<Listed>, usize) {
    let (mut races, mut left_out) = famous(html);
    if !races.is_empty() {
        return (races, left_out);
    }
    let data = html.split("<script type=\"application/ld+json\">").skip(1).filter_map(|s| serde_json::from_str::<Value>(s.split("</script>").next()?).ok());
    let body = html.find("<body").map_or(html, |at| &html[at..]);
    for item in data.filter(|v| v["@type"] == "ItemList").flat_map(|v| v["itemListElement"].as_array().cloned().unwrap_or_default()) {
        let item = &item["item"];
        let text = |v: &Value| v.as_str().unwrap_or_default().trim().to_string();
        let (link, date, last) = (text(&item["url"]), text(&item["startDate"]), text(&item["endDate"]));
        if !link.starts_with(CALENDAR) || date.is_empty() {
            continue;
        }
        // Its row: from its link to the next race's.
        let row = body.split(&format!("data-race-url=\"{link}\"")).nth(1).map(|r| r.split("data-race-url=\"").next().unwrap_or(r)).unwrap_or_default();
        if row.contains("label-status-") || row.is_empty() {
            left_out += 1;
            continue;
        }
        let distances = row.split("class=\"label-distance\">").skip(1).filter_map(|d| Some(d.split('<').next()?.trim().to_string())).collect();
        let address = &item["location"]["address"];
        let mut place: Vec<String> = ["addressLocality", "addressRegion", "addressCountry"].iter().map(|k| text(&address[*k])).filter(|p| !p.is_empty()).collect();
        place.dedup();
        races.push(Listed { name: text(&item["name"]), last_day: Some(last).filter(|l| !l.is_empty() && *l != date), date, place: place.join(", "), distances, link });
    }
    (races, left_out)
}

/// What stands between two pieces of HTML.
fn between<'a>(html: &'a str, from: &str, to: &str) -> Option<&'a str> {
    html.split(from).nth(1)?.split(to).next()
}

/// The page of a continent: its best-known races, month by month.
fn famous(html: &str) -> (Vec<Listed>, usize) {
    let (mut races, mut left_out) = (vec![], 0);
    for group in html.split("class=\"cl-month-title\">").skip(1) {
        let Some((month, year)) = group.split('<').next().and_then(|title| title.trim().split_once(' ')) else { continue };
        let Some(month) = MONTHS.iter().position(|m| month.eq_ignore_ascii_case(m)) else { continue };
        for row in group.split("<a href=\"").skip(1) {
            let Some((link, row)) = row.split_once('"') else { continue };
            let row = row.split("</a>").next().unwrap_or(row);
            let (Some(name), Some(day)) = (between(row, "class=\"cl-classic-name\">", "class=\"cl-classic-meta\""), between(row, "class=\"cl-classic-day\">", "<").and_then(|d| d.trim().parse::<u32>().ok())) else { continue };
            if row.contains("cl-status-") {
                left_out += 1;
                continue;
            }
            let text = |html: &str| crate::page::read(html).text.replace('\n', " ").trim().to_string();
            let distances = between(row, "class=\"cl-classic-dist\">", "<").map(text).unwrap_or_default();
            races.push(Listed {
                name: text(name.rsplit_once('<').map_or(name, |(name, _)| name)),
                date: format!("{year}-{:02}-{day:02}", month + 1),
                last_day: None,
                place: between(row, "class=\"cl-classic-place\">", "<").map(text).unwrap_or_default(),
                distances: distances.trim_start_matches('·').split(',').map(|d| d.trim().to_string()).collect(),
                link: link.to_string(),
            });
        }
    }
    (races, left_out)
}

/// A race's own page in the calendar: the organiser's page it leads to, and whether it says that
/// this edition is sold out, closed or off.
pub fn calendar_race(html: &str) -> (Option<String>, bool) {
    let official = html.split("<a ").skip(1).filter_map(|a| a.split('>').next()).find(|a| a.contains("data-out=\"website\"")).and_then(|a| Some(a.split("href=\"").nth(1)?.split('"').next()?.replace("&amp;", "&")));
    (official, html.contains("race-status-banner-"))
}

#[cfg(test)]
mod tests {
    use super::*;

    const ORG: &str = "https://www.beh.cz/2027";
    const FORM: &str = "https://prihlasky.cz/beh";
    const LONG: &str = "Běžecký závod kolem řeky s rovnou tratí, šatnami, úschovnou a občerstvením na každém pátém kilometru. Start i cíl jsou na náměstí, vyzvednutí startovních čísel v pátek a v sobotu od osmi hodin ráno.";

    fn day(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    fn page(text: &str) -> Read {
        Read::Page(Page { text: format!("{text}\n{LONG}"), ..Page::default() })
    }

    fn pages(list: &[(&str, Read)]) -> HashMap<String, Read> {
        list.iter().map(|(url, read)| (url.to_string(), read.clone())).collect()
    }

    /// An open half marathon, as the agent gives it.
    fn draft() -> Draft {
        serde_json::from_value(serde_json::json!({
            "name": " Běh  kolem řeky ", "date": "2027-05-15", "place": "Nymburk, Czechia", "page": ORG, "entry_page": FORM,
            "open": [{ "distance": "half", "quote": "Půlmaraton 21,1 km: registrace otevřena" }]
        }))
        .unwrap()
    }

    fn open_pages() -> HashMap<String, Read> {
        pages(&[(ORG, page("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!")), (FORM, page("Přihláška na závod 2027: vyplňte jméno"))])
    }

    fn check(draft: &Draft, pages: &HashMap<String, Read>) -> Result<Race, Vec<String>> {
        draft.check(pages, &Distance::ALL, "Praha", 1000, day("2027-01-02"))
    }

    #[test]
    fn a_race_is_kept_with_the_organisers_words() {
        let race = check(&draft(), &open_pages()).unwrap();
        assert_eq!((race.name.as_str(), race.distances(), race.page.as_str()), ("Běh kolem řeky", vec![Distance::Half], ORG));
        assert_eq!(race.pages.keys().collect::<Vec<_>>(), [FORM, ORG]);
        assert!(race.shown(1000, day("2027-01-02")));
    }

    #[test]
    fn a_sold_out_race_is_refused_whatever_page_says_it() {
        for (organiser, form) in [
            ("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena! Půlmaraton je VYPRODÁN", "Přihláška"),
            ("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!", "Half marathon – Sold out"),
            ("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!", "[data: Half sold out]"),
            ("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!", "Zařadíme vás na čekací listinu"),
        ] {
            let no = check(&draft(), &pages(&[(ORG, page(organiser)), (FORM, page(form))])).unwrap_err();
            assert_eq!(no.len(), 1, "{no:?}");
        }
    }

    #[test]
    fn words_about_something_else_must_be_named() {
        let text = "15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena! Zbývá ještě mnoho volných míst pro všechny běžce a běžkyně z celé republiky.\nDětský běh 1 km: Vyprodáno";
        let pages = pages(&[(ORG, page(text)), (FORM, page("Přihláška"))]);
        let no = check(&draft(), &pages).unwrap_err();
        let id = no[0].split(['[', ']']).nth(1).unwrap().to_string();
        assert!(no[0].contains("Dětský běh 1 km: Vyprodáno"), "{no:?}");
        let mut named = Draft { not_about_it: vec![id], ..draft() };
        let race = check(&named, &pages).unwrap();
        assert_eq!(race.pages[ORG].len(), 1);
        named.not_about_it = vec!["ffffff".into()];
        assert!(check(&named, &pages).is_err());
    }

    #[test]
    fn a_quote_must_stand_on_the_page_and_say_it() {
        let open = |quote: &str, page: Option<&str>| Draft { open: vec![DraftOpen { distance: Distance::Half, quote: quote.into(), page: page.map(String::from) }], ..draft() };
        // Made up, about nothing, too short, from another site, from a calendar.
        for bad in [open("Registrace na půlmaraton je otevřena", None), open("15. května 2027 Půlmaraton", None), open("Půl", None), open("Přihláška na závod", None)] {
            assert!(check(&bad, &open_pages()).is_err(), "{bad:?}");
        }
        assert!(check(&open("Přihláška na závod", Some(FORM)), &open_pages()).is_ok());
        let calendar = Draft { page: "https://running.life/en/event/x".into(), ..draft() };
        assert!(check(&calendar, &open_pages()).is_err());
    }

    #[test]
    fn a_form_that_cant_be_read_needs_more_than_a_button() {
        let button = Draft { open: vec![DraftOpen { distance: Distance::Half, quote: "Půlmaraton Registrovat".into(), page: None }], ..draft() };
        let with = |form: Read| pages(&[(ORG, page("15. května 2027 Půlmaraton: registrovat\nPůlmaraton 21,1 km: registrace otevřena")), (FORM, form)]);
        assert!(check(&button, &with(page("Vyplňte přihlášku"))).is_ok());
        for form in [Read::Silent("JavaScript".into()), Read::Gone, Read::Page(Page { text: "Loading…".into(), ..Page::default() })] {
            assert!(check(&button, &with(form.clone())).is_err());
            let race = check(&draft(), &with(form)).unwrap();
            assert_eq!(race.pages.len(), 1, "only what can be read is read again");
        }
        // The organiser's own page has to be there in any case.
        let mut no_page = open_pages();
        no_page.insert(ORG.into(), Read::Silent(String::new()));
        assert!(check(&draft(), &no_page).is_err());
    }

    #[test]
    fn last_years_page_and_other_days_are_refused() {
        let other = pages(&[(ORG, page("16. května 2026\nPůlmaraton 21,1 km: Registrace otevřena!")), (FORM, page("© 2027"))]);
        assert!(check(&draft(), &other).is_err());
        // The new date is out, the page about entries is still last year's.
        let stale = pages(&[(ORG, page("15. května 2027")), (FORM, page("Registrace na půlmaraton spuštěna"))]);
        let old = Draft { open: vec![DraftOpen { distance: Distance::Half, quote: "Registrace na půlmaraton spuštěna".into(), page: Some(FORM.into()) }], ..draft() };
        assert!(check(&old, &stale).unwrap_err()[0].contains("2027"));
        for (text, named) in [
            ("15 5 2027", true), ("15 05 2027", true), ("2027 05 15 t 08 00", true), ("14 15 kvetna 2027", true), ("may 15 th 2027", true), ("20270515", true), ("2027 年 5 月 15 日", true),
            ("15 5 2026", false), ("2027", false), ("rocnik 2027 21 km", false),
        ] {
            assert_eq!(names_day(text, day("2027-05-15")), named, "{text}");
        }
        let mut late = draft();
        late.entries_until = Some(day("2027-01-01"));
        assert!(check(&late, &open_pages()).is_err());
        late = Draft { date: day("2027-01-02"), ..draft() };
        assert!(check(&late, &open_pages()).is_err());
    }

    #[test]
    fn a_race_goes_as_soon_as_it_is_sold_out() {
        let race = check(&draft(), &open_pages()).unwrap();
        let again = |pages: &HashMap<String, Read>| {
            let mut r = race.clone();
            (r.check(pages, 5000), r.checked)
        };
        assert_eq!(again(&open_pages()), (Check::Open, 5000));
        let mut now = open_pages();
        now.insert(ORG.into(), page("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\nPůlmaraton je již vyprodán"));
        assert_eq!(again(&now), (Check::Closed, 0));
        now.insert(ORG.into(), page("15. května 2027\nPůlmaraton 21,1 km: registrace skončila"));
        assert_eq!(again(&now), (Check::Closed, 0), "the proof is gone");
        now = open_pages();
        now.insert(FORM.into(), page("Kapacita je naplněna"));
        assert_eq!(again(&now), (Check::Closed, 0));
        now.insert(FORM.into(), Read::Gone);
        assert_eq!(again(&now), (Check::Closed, 0));
        for quiet in [Read::Silent(String::new()), Read::Page(Page { text: "We'll be back soon".into(), ..Page::default() })] {
            now.insert(FORM.into(), quiet);
            assert_eq!(again(&now), (Check::Unknown, 1000), "it stays until it is too old to show");
        }
    }

    #[test]
    fn one_more_sold_out_distance_is_noticed_next_to_a_known_one() {
        let text = |half: &str| format!("15. května 2027\nPůlmaraton 21,1 km: registrace otevřena {half}\nDětský běh 1 km: Vyprodáno");
        let mut named = draft();
        named.not_about_it = closed(&format!("{}\n{LONG}", text(""))).into_iter().map(|c| c.id).collect();
        let at = |half: &str| pages(&[(ORG, page(&text(half))), (FORM, page("Přihláška"))]);
        let mut race = check(&named, &at("")).unwrap();
        assert_eq!(race.check(&at(""), 2000), Check::Open);
        assert_eq!(race.check(&at("Vyprodáno"), 3000), Check::Closed);
    }

    #[test]
    fn only_a_fresh_check_shows_a_race() {
        let mut race = check(&draft(), &open_pages()).unwrap();
        let today = day("2027-01-02");
        assert!(race.shown(1000 + FRESH - 1, today));
        assert!(!race.shown(1000 + FRESH, today) && !race.shown(999, today), "too old, or the clock went back");
        race.until = Some(today);
        assert!(race.shown(1000, today) && !race.shown(1000, day("2027-01-03")));
        race.until = None;
        assert!(!race.shown(1000, day("2027-05-15")), "on its day it is too late");
    }

    #[test]
    fn one_distance_may_close_before_the_other() {
        let mut both = draft();
        both.open.push(DraftOpen { distance: Distance::Ten, quote: "10 km: registrace otevřena".into(), page: None });
        let text = |ten: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{ten}"))), (FORM, page("Přihláška"))]);
        let mut race = check(&both, &text("10 km: registrace otevřena")).unwrap();
        assert_eq!(race.distances(), [Distance::Ten, Distance::Half]);
        assert_eq!(race.check(&text("10 km: už jen na místě"), 2000), Check::Open);
        assert_eq!(race.distances(), [Distance::Half]);
        // Only the wanted ones are kept.
        assert!(both.check(&text("10 km: registrace otevřena"), &[Distance::Marathon], "Praha", 1000, day("2027-01-02")).is_err());
    }

    #[test]
    fn the_same_race_stands_once() {
        let race = check(&draft(), &open_pages()).unwrap();
        let mut races = vec![];
        assert!(add(&mut races, race.clone()));
        assert!(add(&mut races, Race { name: "Jiný běh".into(), page: "https://jiny.cz".into(), date: day("2027-04-01"), ..race.clone() }));
        assert!(!add(&mut races, Race { page: format!("{ORG}/"), found: 9000, checked: 9000, ..race.clone() }));
        assert_eq!(races.iter().map(|r| (r.date, r.found, r.checked)).collect::<Vec<_>>(), [(day("2027-04-01"), 1000, 1000), (race.date, 1000, 9000)]);
        // Too many: a sold-out one makes room, not the last one in the calendar.
        races[0].checked = 0;
        for i in 0..MAX_RACES - 1 {
            add(&mut races, Race { name: format!("Běh {i}"), page: format!("https://beh{i}.cz"), date: day("2027-09-01"), ..race.clone() });
        }
        assert!(races.len() == MAX_RACES && races.iter().all(|r| r.checked > 0));
    }

    #[test]
    fn closed_words_of_many_languages_are_found() {
        for text in [
            "Startplätze: AUSVERKAUFT", "Anmeldung geschlossen", "complet ? Les dossards sont épuisés", "¡Dorsales agotados!", "Iscrizioni chiuse", "Inscrições esgotadas", "Uitverkocht", "Brak miejsc", "Betelt a létszám", "Slutsålt",
            "Udsolgt", "Utsolgt", "Loppuunmyyty", "Мест нет", "Регистрация закрыта", "Лист ожидания", "Місць немає", "thesold-out marathon", "Kapacita je naplněna", "Registrácia uzavretá", "完売しました", "已售罄",
        ] {
            assert_eq!(closed(text).len(), 1, "{text}");
        }
        for text in ["Registrace otevřena", "Jetzt anmelden", "Inscriptions ouvertes", "Открыта регистрация", "Register now: 118 remaining places", "Die Strecke ist flach"] {
            assert_eq!(closed(text), [], "{text}");
            assert!(about_entries(&fold(text)) || text.starts_with("Die"), "{text}");
        }
        let twice = closed("Marathon: sold out\nMarathon: sold out");
        assert!(twice.len() == 2 || twice[0].times == 2);
    }

    #[test]
    fn the_calendar_gives_what_it_doesnt_mark() {
        assert_eq!(calendar_url(Distance::Half, "Czechia", Some("2027-05"), 1).unwrap(), "https://running.life/half-marathons/czechia/may-2027");
        assert_eq!(calendar_url(Distance::Marathon, "United Kingdom", None, 2).unwrap(), "https://running.life/marathon-calendar/united-kingdom?page=2");
        assert_eq!((calendar_url(Distance::Ten, "../map", None, 1).as_deref(), calendar_url(Distance::Ten, "Чехия", None, 1), calendar_url(Distance::Ten, "czechia", Some("2027-13"), 1)), (Some("https://running.life/10k-races/map"), None, None));
        let item = |slug: &str| serde_json::json!({ "@type": "ListItem", "item": { "name": slug.to_uppercase(), "url": format!("{CALENDAR}/en/event/{slug}"), "startDate": "2027-05-15", "endDate": "2027-05-16", "location": { "address": { "addressLocality": "Praha", "addressRegion": "Praha", "addressCountry": "Czechia" } } } });
        let row = |slug: &str, label: &str| format!("<div data-race-url=\"{CALENDAR}/en/event/{slug}\"><a class=\"label-distance\">10 km</a> <a class=\"label-distance\">Half Marathon</a>{label}</div>");
        let data = serde_json::json!({ "@type": "ItemList", "itemListElement": [item("a"), item("b"), item("c")] });
        let html = format!("<head><script type=\"application/ld+json\">{data}</script></head><body>{}{}{}</body>", row("a", ""), row("b", "<a class=\"label-status label-status-sold-out\">Sold out</a>"), row("c", ""));
        let (races, left_out) = calendar(&html);
        assert_eq!((races.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), left_out), (vec!["A", "C"], 1));
        assert_eq!((races[0].place.as_str(), races[0].distances.clone(), races[0].last_day.as_deref()), ("Praha, Czechia", vec!["10 km".to_string(), "Half Marathon".into()], Some("2027-05-16")));
        // The best-known ones of Europe, as their page has them.
        let row = |slug: &str, label: &str| {
            format!("<li><a href=\"{CALENDAR}/en/event/{slug}\" class=\"cl-classic-row\"><span class=\"cl-classic-day\">7</span><span class=\"cl-classic-name\"> <img src=\"/f.svg\" alt=\"\"/> {slug} &amp; co {label}</span><span class=\"cl-classic-meta\"><span class=\"cl-classic-place\">Riga, Latvia</span><span class=\"cl-classic-dist\">&middot; Marathon, 10 km</span></span></a></li>")
        };
        let html = format!("<a href=\"/x\">Menu</a><h3 class=\"cl-month-title\">May 2027</h3>{}{}", row("a", ""), row("b", "<span class=\"cl-status cl-status-sold-out\">Sold out</span>"));
        let (races, left_out) = calendar(&html);
        assert_eq!((races.len(), left_out, races[0].name.as_str(), races[0].date.as_str(), races[0].place.as_str()), (1, 1, "a & co", "2027-05-07", "Riga, Latvia"));
        assert_eq!((races[0].distances.clone(), races[0].link.as_str()), (vec!["Marathon".to_string(), "10 km".into()], "https://running.life/en/event/a"));
        assert_eq!(calendar_url(Distance::Marathon, "Europe", Some("2027-05"), 3).unwrap(), "https://running.life/marathon-calendar/europe");
        let page = "<a :data-out=\"x\" href=\"/no\"><a href=\"https://www.beh.cz/?a=1&amp;b=2\" data-out=\"website\">Website</a>";
        assert_eq!(calendar_race(page), (Some("https://www.beh.cz/?a=1&b=2".into()), false));
        assert!(calendar_race("<div class=\"race-status-banner race-status-banner-sold-out\">").1);
    }
}
