//! A web page as a reader sees it: its words, links and pictures. For the agent that looks for
//! races and for the app's own check that their entries are open (`crate::races`).

use serde_json::Value;

/// What a page says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: String,
    /// Its words, line by line. What a browser doesn't show, and what is switched off, stands
    /// between [`HIDDEN`] and [`SHOWN`]; `[data: …]` is what only its data says.
    pub text: String,
    /// Its links: their words and their addresses, as the page has them.
    pub links: Vec<(String, String)>,
    /// The addresses of its photos, the one it shows of itself to messengers first.
    pub photos: Vec<String>,
    /// It asks for a password.
    pub login: bool,
    /// How many fields it shows to type into or to choose in, those switched off left out.
    pub fields: usize,
    /// Its data says that there is something to buy. That proves nothing, most sites say it of sold out
    /// races too; but one that stops saying it has stopped selling.
    pub sells: bool,
    /// Where its address led to.
    pub at: String,
}

impl Page {
    /// The words a browser shows.
    pub fn shown(&self) -> String {
        let mut hidden = false;
        let shows = |c: &char| match *c {
            HIDDEN | SHOWN => { hidden = *c == HIDDEN; false }
            _ => !hidden,
        };
        self.text.chars().filter(shows).collect()
    }

    /// One enters a race here: the forms for that ask for a name, a birthday, an e-mail and have ten
    /// fields or more; with a search, a newsletter and a contact form a page has up to four.
    pub fn form(&self) -> bool {
        self.fields > 6 && !self.login
    }
}

/// Signs of fonts, which the words of a page don't have here.
pub const HIDDEN: char = '\u{e000}';
pub const SHOWN: char = '\u{e001}';

/// Tags that stand inside a line; every other one begins a new line.
const INLINE: [&str; 26] = [
    "a", "abbr", "b", "bdi", "bdo", "big", "cite", "code", "del", "em", "font", "i", "ins", "label", "mark", "s", "small", "span", "strike", "strong", "sub", "sup", "time", "u", "var", "wbr",
];
/// Tags that end where the next one like them begins.
const ENDLESS: [&str; 8] = ["li", "p", "td", "th", "tr", "dt", "dd", "option"];
/// Tags without an end.
const VOID: [&str; 14] = ["area", "base", "br", "col", "embed", "hr", "img", "input", "link", "meta", "param", "source", "track", "wbr"];
/// Tags whose inside isn't for reading.
const SKIPPED: [&str; 8] = ["script", "style", "template", "noscript", "svg", "textarea", "iframe", "object"];
/// A longer list to choose from is countries or years of birth.
const OPTIONS: usize = 20;
/// Photos kept of a page.
const PHOTOS: usize = 8;

struct Tag {
    /// Small letters; empty for `<!doctype>` and the like.
    name: String,
    closes: bool,
    attrs: Vec<(String, String)>,
    /// Its length in the page.
    len: usize,
}

impl Tag {
    /// The tag `s` begins with; `None` when its `<` is only a sign.
    fn read(s: &str) -> Option<Tag> {
        let b = s.as_bytes();
        let closes = b.get(1) == Some(&b'/');
        let mut i = 1 + closes as usize;
        if !b.get(i)?.is_ascii_alphabetic() {
            let len = s.find('>')? + 1;
            return matches!(b[1], b'!' | b'?' | b'/').then(|| Tag { name: String::new(), closes, attrs: vec![], len });
        }
        let word = |from: usize, stop: &[u8]| from + b[from..].iter().position(|c| c.is_ascii_whitespace() || stop.contains(c)).unwrap_or(b.len() - from);
        let end = word(i, b"/>");
        let mut tag = Tag { name: s[i..end].to_ascii_lowercase(), closes, attrs: vec![], len: b.len() };
        i = end;
        while i < b.len() {
            if b[i] == b'>' {
                tag.len = i + 1;
                break;
            }
            if b[i].is_ascii_whitespace() || b[i] == b'/' {
                i += 1;
                continue;
            }
            // A "=" with no name before it belongs to the name.
            let end = word(i + 1, b"=/>");
            let name = s[i..end].to_ascii_lowercase();
            i = end;
            let mut value = "";
            let eq = i + b[i..].iter().take_while(|c| c.is_ascii_whitespace()).count();
            if b.get(eq) == Some(&b'=') {
                i = eq + 1 + b[eq + 1..].iter().take_while(|c| c.is_ascii_whitespace()).count();
                let quote = b.get(i).copied().filter(|c| matches!(c, b'"' | b'\''));
                let (from, to) = match quote {
                    Some(q) => (i + 1, i + 1 + b[i + 1..].iter().position(|c| *c == q).unwrap_or(b.len() - i - 1)),
                    None => (i, word(i, b">")),
                };
                value = &s[from..to];
                i = (to + quote.is_some() as usize).min(b.len());
            }
            tag.attrs.push((name, unescape(value)));
        }
        Some(tag)
    }

    fn attr(&self, name: &str) -> Option<&str> {
        self.attrs.iter().find(|a| a.0 == name).map(|a| a.1.as_str())
    }

    /// A browser doesn't show what is in it, or crosses it out.
    fn hides(&self) -> bool {
        /// As the usual kits call it.
        const NAMES: [&str; 9] = ["hidden", "hide", "d-none", "is-hidden", "invisible", "visually-hidden", "sr-only", "screen-reader-text", "line-through"];
        let style = self.attr("style").unwrap_or_default().to_ascii_lowercase().replace(' ', "");
        let hidden = self.class(|c| NAMES.contains(&c) || c.contains("hid") && c.contains("desktop"));
        // "hidden md:block", "d-none d-lg-flex": only on a phone.
        let wide = self.class(|c| (c.contains(':') || c.starts_with("d-")) && ["block", "flex", "grid", "inline", "table"].iter().any(|s| c.contains(s)));
        let styled = ["display:none", "visibility:hidden", "line-through"].iter().any(|s| style.contains(s));
        self.attr("hidden").is_some() || styled || ["s", "strike", "del"].contains(&self.name.as_str()) || hidden && !wide && !["html", "body"].contains(&self.name.as_str())
    }

    /// A button or a choice that is switched off. One that is switched off and chosen is the
    /// "necessary cookies" of a banner.
    fn off(&self) -> bool {
        self.attr("checked").is_none() && (self.attr("disabled").is_some() || self.attr("aria-disabled") == Some("true") || self.class(|c| c == "disabled" || c.ends_with("-disabled") && ["a", "button", "label", "input"].contains(&self.name.as_str())))
    }

    fn class(&self, is: impl Fn(&str) -> bool) -> bool {
        self.attr("class").is_some_and(|all| all.to_ascii_lowercase().split_whitespace().any(is))
    }

    /// What it says of entries without words on the page: by a class, a label or a picture.
    fn sign(&self) -> Option<String> {
        const MARKS: [&str; 20] = [
            "sold out", "soldout", "out of stock", "outofstock", "vyprodan", "vypredan", "ausverkauft", "ausgebucht", "agotad", "esaurit", "esgotad", "uitverkocht", "wyprzedan", "epuise",
            "registration closed", "registrations closed", "entries closed", "booking closed", "event closed", "status closed",
        ];
        let says = |words: &str| !crate::races::closed(words).is_empty();
        let marked = |value: &str| { let value = fold(value); MARKS.iter().any(|m| value.contains(m)) };
        // The name of a picture: the end of its address.
        let file = |src: &str| src.split(['?', '#', ')']).next().and_then(|s| s.trim_matches(['"', '\'', ' ']).rsplit('/').next()).unwrap_or_default().replace("%20", " ");
        self.attrs.iter().find_map(|(name, value)| match name.as_str() {
            "class" => marked(value).then(|| "marked as sold out".to_string()),
            // Longer ones are settings of a program.
            data if data.starts_with("data-") && !data.contains("src") => (value.len() < 60 && marked(value)).then(|| "marked as sold out".to_string()),
            "title" | "aria-label" => says(value).then(|| format!("label: {value}")),
            "alt" if self.name == "img" => says(value).then(|| format!("picture: {value}")),
            "src" | "data-src" | "data-lazy-src" if self.name == "img" => Some(file(value)).filter(|f| says(f)).map(|f| format!("picture: {f}")),
            "srcset" | "data-srcset" if ["img", "source"].contains(&self.name.as_str()) => value.split(',').map(|one| file(one.trim().split(' ').next().unwrap_or_default())).find(|f| says(f)).map(|f| format!("picture: {f}")),
            "style" => value.split_once("url(").map(|(_, src)| file(src)).filter(|f| says(f)).map(|f| format!("picture: {f}")),
            _ => None,
        })
    }
}

/// Where `</name` stands in `s`, or its end.
fn end_of(s: &str, name: &str) -> usize {
    s.match_indices("</").map(|(i, _)| i).find(|i| s[i + 2..].get(..name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name))).unwrap_or(s.len())
}

/// Reads a page. Comments are left out: old states of a page live on in them.
pub fn read(html: &str) -> Page {
    let sells = html.split("schema.org").skip(1).any(|s| s.trim_start_matches(['\\', '/']).starts_with("InStock"));
    let mut page = Page { sells, ..Page::default() };
    let text = &mut page.text;
    let mut rest = html;
    // The tags that are open, and which of them hides, with where its words begin; the link that is
    // open: where its words begin and where it goes; the list that is open: its tag, where it begins
    // and how long it is.
    let mut open: Vec<String> = vec![];
    let mut hidden: Option<(usize, usize)> = None;
    let mut link: Option<(usize, String)> = None;
    let mut list: Option<(usize, usize, usize)> = None;
    while let Some(at) = rest.find('<') {
        words(text, &rest[..at]);
        rest = &rest[at..];
        if rest.starts_with("<!--") {
            rest = rest[4..].split_once("-->").map_or("", |(_, after)| after);
            continue;
        }
        let Some(tag) = Tag::read(rest) else {
            words(text, "<");
            rest = &rest[1..];
            continue;
        };
        let alone = rest[..tag.len].ends_with("/>");
        rest = &rest[tag.len..];
        let name = tag.name.as_str();
        if name.is_empty() {
            continue;
        }
        if !INLINE.contains(&name) {
            line(text);
        }
        let ends = if tag.closes { open.iter().rposition(|n| n == name) } else { open.len().checked_sub(1).filter(|last| ENDLESS.contains(&name) && open[*last] == name) };
        if let Some(ends) = ends {
            open.truncate(ends);
            // Before the end of what hides it, which is marked after its words.
            if let Some((_, from, _)) = list.take_if(|(by, ..)| *by >= ends).filter(|l| l.2 > OPTIONS) {
                let closed: Vec<String> = text[from..].lines().filter(|l| !crate::races::closed(l).is_empty()).map(|l| l.replace([HIDDEN, SHOWN], "")).collect();
                text.truncate(from);
                closed.iter().for_each(|l| { text.push_str(l); text.push('\n') });
                // What was hidden only in the list is gone with it.
                hidden.take_if(|(_, at)| *at >= from);
            }
            if let Some((_, from)) = hidden.take_if(|(by, _)| *by >= ends) {
                text.truncate(text.trim_end().len());
                // Nothing in it.
                if text.len() <= from + HIDDEN.len_utf8() {
                    text.truncate(from);
                } else {
                    text.push(SHOWN);
                }
                if !INLINE.contains(&name) {
                    line(text);
                }
            }
        }
        if tag.closes {
            match (name, link.take()) {
                ("a", Some((from, to))) => {
                    let said = text.get(from..).unwrap_or_default().replace([HIDDEN, SHOWN], "").trim().to_string();
                    page.links.push((said, to));
                }
                (_, open) => link = open,
            }
            continue;
        }
        if SKIPPED.contains(&name) || name == "title" {
            // Of these only a drawing may end where it begins.
            let end = if name == "svg" && alone { 0 } else { end_of(rest, name) };
            let inside = &rest[..end];
            rest = &rest[end..];
            match name {
                "title" if page.title.is_empty() => words(&mut page.title, inside),
                "script" if tag.attr("type").is_some_and(|t| t.contains("ld+json")) => {
                    for said in said_by_data(inside, &mut page.photos) {
                        note(text, &said);
                    }
                }
                // The entry form often stands in a frame of another site.
                "iframe" => page.links.extend(tag.attr("src").map(|to| ("[frame]".to_string(), to.to_string()))),
                "svg" => {
                    let drawn = || inside.split('<').filter_map(|s| s.split_once('>')).map(|(_, words)| words.trim()).filter(|s| !s.is_empty()).collect::<Vec<_>>().join(" ");
                    if let Some(said) = tag.sign().or_else(|| Some(drawn()).filter(|s| !crate::races::closed(s).is_empty()).map(|s| format!("picture: {s}"))) {
                        note(text, &said);
                    }
                }
                _ => {}
            }
            continue;
        }
        // A choice of a form: nothing closes it for sure, so its words are read here.
        let choice = if name == "option" { rest.find('<').unwrap_or(rest.len()) } else { 0 };
        if !VOID.contains(&name) {
            if hidden.is_none() && name != "option" && (tag.hides() || tag.off()) {
                hidden = Some((open.len(), text.len()));
                text.push(HIDDEN);
            }
            open.push(name.to_string());
        }
        // A state that only a sign or the data of the page shows.
        if let Some(said) = tag.sign() {
            note(text, &said);
        }
        // A distance nobody can choose any more.
        if tag.off() && (matches!(tag.attr("type"), Some("radio" | "checkbox")) || crate::races::names_a_distance(&rest[..choice])) {
            note(text, "switched off, may be sold out");
        }
        if tag.attr("itemprop") == Some("availability") {
            if let Some(state) = tag.attr("content").or(tag.attr("href")).and_then(not_for_sale) {
                note(text, state);
            }
        }
        let typed = || ["text", "email", "tel", "date", "number"].contains(&tag.attr("type").unwrap_or("text").to_ascii_lowercase().as_str());
        if (name == "select" || name == "input" && typed()) && hidden.is_none() && !tag.hides() && !tag.off() {
            page.fields += 1;
        }
        match name {
            "a" => link = tag.attr("href").map(|to| (text.len(), to.to_string())),
            "select" => list = Some((open.len() - 1, text.len(), 0)),
            "option" => {
                list.iter_mut().for_each(|l| l.2 += 1);
                said(text, &rest[..choice], tag.off() && hidden.is_none());
                rest = &rest[choice..];
            }
            "input" if tag.attr("type") == Some("password") => page.login = true,
            "input" if matches!(tag.attr("type"), Some("submit" | "button")) => said(text, tag.attr("value").unwrap_or_default(), tag.off() && hidden.is_none()),
            "meta" if matches!(tag.attr("property").or(tag.attr("name")), Some("og:image" | "og:image:url" | "twitter:image")) => {
                photo(&mut page.photos, tag.attr("content").unwrap_or_default());
            }
            "img" => {
                let (src, width) = largest(&tag);
                if width >= 600 || tag.attr("fetchpriority") == Some("high") {
                    photo(&mut page.photos, &src);
                }
            }
            _ => {}
        }
    }
    words(text, rest);
    if !crate::races::closed(&page.title).is_empty() {
        line(text);
        note(text, &format!("title: {}", page.title));
    }
    page.text.truncate(page.text.trim_end().len());
    page.photos.truncate(PHOTOS);
    page
}

/// Adds the words of `html` (no tags in it), one space between them.
fn words(text: &mut String, html: &str) {
    for c in unescape(html).chars() {
        if !c.is_whitespace() {
            // Invisible marks inside words, and signs of fonts.
            if !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}' | '\u{e000}'..='\u{f8ff}') {
                text.push(c);
            }
        } else if !text.is_empty() && !text.ends_with([' ', '\n', HIDDEN]) {
            text.push(' ');
        }
    }
}

/// Goes on in a new line.
fn line(text: &mut String) {
    if text.ends_with(' ') {
        text.pop();
    }
    if !text.is_empty() && !text.ends_with(['\n', HIDDEN]) {
        text.push('\n');
    }
}

fn note(text: &mut String, said: &str) {
    text.push_str("[data: ");
    words(text, said);
    text.truncate(text.trim_end().len());
    text.push_str("] ");
}

/// The words of a choice or a button, `off` when it is switched off.
fn said(text: &mut String, html: &str, off: bool) {
    let from = text.len();
    words(text, html);
    if off && !text[from..].trim().is_empty() {
        text.insert(from, HIDDEN);
        text.truncate(text.trim_end().len());
        text.push(SHOWN);
    }
}

/// What the data of a page (JSON-LD) says and its text may not: when it is, of a few events, and
/// all that can't be bought. "InStock" is left out: most sites say it of sold out races too.
fn said_by_data(json: &str, photos: &mut Vec<String>) -> Vec<String> {
    fn walk(v: &Value, days: &mut Vec<String>, said: &mut Vec<String>, photos: &mut Vec<String>) {
        match v {
            Value::Array(list) => list.iter().for_each(|v| walk(v, days, said, photos)),
            Value::Object(map) => {
                let name = map.get("name").and_then(Value::as_str).unwrap_or_default();
                if let Some(day) = map.get("startDate").and_then(Value::as_str) {
                    days.push(format!("{name} {day}"));
                    match &map.get("image").unwrap_or(&Value::Null) {
                        Value::Array(list) => list.iter().filter_map(Value::as_str).for_each(|p| photo(photos, p)),
                        image => image.as_str().or(image["url"].as_str()).into_iter().for_each(|p| photo(photos, p)),
                    }
                }
                let state = ["availability", "eventStatus"].iter().filter_map(|k| map.get(*k)?.as_str()).find_map(not_for_sale);
                said.extend(state.map(|state| format!("{name} {state}")));
                map.values().for_each(|v| walk(v, days, said, photos));
            }
            _ => {}
        }
    }
    let (mut days, mut said) = (vec![], vec![]);
    match serde_json::from_str::<Value>(json) {
        Ok(v) => walk(&v, &mut days, &mut said, photos),
        // Broken data is common.
        Err(_) => said.extend(not_for_sale(json).map(String::from)),
    }
    days.truncate(8);
    days.extend(said);
    days
}

/// The words for a state of schema.org in which nobody can enter.
fn not_for_sale(state: &str) -> Option<&'static str> {
    const STATES: [(&str, &str); 7] = [
        ("SoldOut", "sold out"),
        ("OutOfStock", "sold out"),
        ("Discontinued", "sold out"),
        ("PreOrder", "not yet open"),
        ("PreSale", "not yet open"),
        ("EventCancelled", "cancelled"),
        ("EventPostponed", "postponed"),
    ];
    STATES.iter().find(|s| state.contains(s.0)).map(|s| s.1)
}

/// The largest picture of an `<img>` and how wide it says it is.
fn largest(tag: &Tag) -> (String, u32) {
    let set = tag.attr("srcset").or(tag.attr("data-srcset")).unwrap_or_default();
    let of_set = set.split(", ").filter_map(|one| {
        let (src, width) = one.trim().rsplit_once(' ')?;
        Some((src.trim().to_string(), width.strip_suffix('w')?.parse::<u32>().ok()?))
    });
    // Larger than any card needs: the original, many megabytes of it.
    let best = of_set.filter(|p| p.1 <= 2048).max_by_key(|p| p.1);
    let width = tag.attr("width").and_then(|w| w.trim_end_matches("px").parse().ok()).unwrap_or(0);
    best.filter(|p| p.1 > width).unwrap_or_else(|| (tag.attr("src").or(tag.attr("data-src")).unwrap_or_default().to_string(), width))
}

/// Keeps the address of a picture that looks like a photo, not like a sign.
fn photo(photos: &mut Vec<String>, src: &str) {
    const SIGNS: [&str; 12] = ["logo", "icon", "sponsor", "partner", "flag", "sprite", "avatar", "placeholder", "default", ".svg", ".gif", "data:"];
    let low = src.to_lowercase();
    if !src.trim().is_empty() && !SIGNS.iter().any(|s| low.contains(s)) && !photos.iter().any(|p| p == src.trim()) {
        photos.push(src.trim().to_string());
    }
}

/// `&amp;`, `&#237;` and `&eacute;` as signs. An accented letter written by its name loses the
/// accent: that is enough to read, and comparing drops it anyway ([`fold`]).
fn unescape(s: &str) -> String {
    const NAMED: [(&str, &str); 25] = [
        ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("copy", "©"), ("nbsp", " "), ("ensp", " "), ("emsp", " "), ("thinsp", " "), ("ndash", "–"), ("mdash", "—"), ("hellip", "…"),
        ("laquo", "«"), ("raquo", "»"), ("bdquo", "„"), ("ldquo", "“"), ("rdquo", "”"), ("lsquo", "‘"), ("rsquo", "’"), ("middot", "·"), ("bull", "•"), ("euro", "€"), ("szlig", "ß"), ("shy", ""),
    ];
    const ACCENTS: [&str; 10] = ["acute", "grave", "circ", "uml", "tilde", "cedil", "ring", "caron", "slash", "strok"];
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(at) = rest.find('&') {
        out.push_str(&rest[..at]);
        rest = &rest[at + 1..];
        let name = rest.split(|c: char| !c.is_ascii_alphanumeric() && c != '#').next().unwrap_or_default();
        let number = name.strip_prefix('#').and_then(|n| n.strip_prefix(['x', 'X']).map_or_else(|| n.parse().ok(), |hex| u32::from_str_radix(hex, 16).ok()));
        let sign = number.and_then(char::from_u32).map(String::from).or_else(|| NAMED.iter().find(|n| n.0 == name).map(|n| n.1.to_string())).or_else(|| {
            let letter = name.chars().next().filter(char::is_ascii_alphabetic)?;
            ACCENTS.contains(&&name[1..]).then(|| letter.to_string())
        });
        match sign {
            Some(sign) => {
                out.push_str(&sign);
                rest = &rest[name.len()..];
                rest = rest.strip_prefix(';').unwrap_or(rest);
            }
            None => out.push('&'),
        }
    }
    out.push_str(rest);
    out
}

/// Whether the rules of a site (its robots.txt) let a program it doesn't name read `path`.
pub fn robots_allow(rules: &str, path: &str) -> bool {
    let matches = |rule: &str| {
        let (rule, whole) = rule.strip_suffix('$').map_or((rule, false), |r| (r, true));
        let mut parts = rule.split('*');
        let Some(mut rest) = path.strip_prefix(parts.next().unwrap_or_default()) else { return false };
        let mut parts = parts.peekable();
        while let Some(part) = parts.next() {
            if whole && parts.peek().is_none() {
                return rest.ends_with(part);
            }
            let Some(at) = rest.find(part) else { return false };
            rest = &rest[at + part.len()..];
        }
        !whole || rest.is_empty()
    };
    // For everybody, or after names that include everybody; the longest rule wins, and of two as
    // long the one that allows.
    let (mut ours, mut names, mut best) = (false, false, None);
    for line in rules.lines() {
        let Some((key, value)) = line.split('#').next().unwrap_or_default().split_once(':') else { continue };
        let value = value.trim();
        match key.trim().to_ascii_lowercase().as_str() {
            "user-agent" => (ours, names) = (value == "*" || names && ours, true),
            key @ ("allow" | "disallow") => {
                names = false;
                if ours && !value.is_empty() && matches(value) {
                    best = best.max(Some((value.len(), key == "allow")));
                }
            }
            _ => {}
        }
    }
    best.is_none_or(|(_, allow)| allow)
}

/// Words to compare: small letters without accents, and numbers, one space between them. Signs and
/// icons differ between two readings of the same page, and "21km" is "21 km".
pub fn fold(s: &str) -> String {
    Folded::new(s).text
}

/// [`fold`]ed text that knows where each of its letters came from.
pub struct Folded {
    pub text: String,
    /// The place in the original of each byte of `text`.
    at: Vec<usize>,
}

impl Folded {
    pub fn new(s: &str) -> Folded {
        let mut f = Folded { text: String::with_capacity(s.len()), at: Vec::with_capacity(s.len()) };
        // What the last sign was: a letter, a number, or neither.
        let mut last = None;
        for (i, c) in s.char_indices().flat_map(|(i, c)| c.to_lowercase().map(move |c| (i, c))) {
            // The accent of a letter written in two parts.
            if matches!(c, '\u{300}'..='\u{36f}') {
                continue;
            }
            let kind = c.is_alphanumeric().then(|| c.is_numeric());
            if kind != last && !f.text.is_empty() && !f.text.ends_with(' ') {
                f.push(" ", i);
            }
            last = kind;
            if kind.is_some() {
                match plain(c) {
                    Some(letters) => f.push(letters, i),
                    None => f.push(c.encode_utf8(&mut [0; 4]), i),
                }
            }
        }
        if f.text.ends_with(' ') {
            f.text.pop();
            f.at.pop();
        }
        f
    }

    fn push(&mut self, s: &str, at: usize) {
        self.text.push_str(s);
        self.at.extend(s.bytes().map(|_| at));
    }

    /// Where the `n`th word before `at` begins.
    pub fn before(&self, at: usize, n: usize) -> usize {
        self.text[..at].rmatch_indices(' ').nth(n).map_or(0, |(gap, _)| gap + 1)
    }

    /// Where the `n`th word after `at` ends.
    pub fn after(&self, at: usize, n: usize) -> usize {
        self.text[at..].match_indices(' ').nth(n).map_or(self.text.len(), |(gap, _)| at + gap)
    }

    /// Where the bytes `from..to` of the folded text stand in `original`.
    pub fn place(&self, original: &str, from: usize, to: usize) -> std::ops::Range<usize> {
        let start = self.at.get(from).copied().unwrap_or(original.len());
        start..self.at.get(to).copied().unwrap_or(original.len()).max(start)
    }
}

/// A letter without its accent.
fn plain(c: char) -> Option<&'static str> {
    const LETTERS: [(&str, &str); 44] = [
        ("àáâãäåāăąǎ", "a"), ("çćĉċč", "c"), ("ďđð", "d"), ("èéêëēĕėęěẽ", "e"), ("ĝğġģ", "g"), ("ĥħ", "h"), ("ìíîïĩīĭįı", "i"), ("ĵ", "j"), ("ķ", "k"), ("ĺļľŀł", "l"),
        ("ñńņňŋ", "n"), ("òóôõöōŏőøơ", "o"), ("ŕŗř", "r"), ("śŝşšșſ", "s"), ("ţťŧț", "t"), ("ùúûüũūŭůűųư", "u"), ("ŵ", "w"), ("ýÿŷ", "y"), ("źżž", "z"), ("æ", "ae"), ("œ", "oe"), ("ß", "ss"), ("þ", "th"),
        ("ё", "е"), ("й", "и"), ("ї", "і"), ("ў", "у"), ("ґ", "г"), ("ά", "α"), ("έ", "ε"), ("ή", "η"), ("ίϊΐ", "ι"), ("ό", "ο"), ("ύϋΰ", "υ"), ("ώ", "ω"), ("ς", "σ"),
        ("ạảấầẩẫậắằẳẵặ", "a"), ("ẹẻếềểễệ", "e"), ("ỉị", "i"), ("ọỏốồổỗộớờởỡợ", "o"), ("ụủứừửữự", "u"), ("ỳỵỷỹ", "y"), ("أإآ", "ا"), ("ى", "ي"),
    ];
    if c.is_ascii() {
        return None;
    }
    LETTERS.iter().find(|l| l.0.contains(c)).map(|l| l.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_page_is_read_as_it_looks() {
        let page = read(
            r#"<!DOCTYPE html><html><head><title>Half &amp; 10K – 2027</title><style>p { color: red }</style>
            <meta property="og:image" content="https://a.cz/photo one.jpg"><script>var t = "Sold out";</script></head>
            <body class=home><!-- <p>Sold out</p> --><h1>P&#367;lmaraton<br>21,1&nbsp;km</h1>
            <p>Registrace <b>otev&#x159;ena</b> do 10.&nbsp;dubna, 5 < 6</p>
            <a href="/prihlaska?a=1&amp;b=2" class='btn'>P&scaron;ihl&aacute;sit <i>se</i></a>
            <img src="logo.png" width="900"><img data-src=big.webp width=1200 alt="Start"><img src="s.jpg" srcset="s.jpg 300w, l.jpg 1600w, xl.jpg 6000w" width="300">
            <input type="submit" value="Odeslat"><iframe src="https://forms.example/1"></iframe><input type=password></body></html>"#,
        );
        assert_eq!(page.title, "Half & 10K – 2027");
        assert_eq!(page.text, "Půlmaraton\n21,1 km\nRegistrace otevřena do 10. dubna, 5 < 6\nPsihlasit se\nOdeslat");
        assert_eq!(page.links, [("Psihlasit se".to_string(), "/prihlaska?a=1&b=2".to_string()), ("[frame]".into(), "https://forms.example/1".into())]);
        assert_eq!(page.photos, ["https://a.cz/photo one.jpg", "big.webp", "l.jpg"]);
        assert!(page.login);
    }

    #[test]
    fn what_a_page_hides_or_says_in_its_data_stands_in_brackets() {
        let page = read(
            r#"<div hidden></div><div style="display: none"><div>Waiting list</div> is full</div><p>10 km</p>
            <li class="item label--sold-out">Half</li><img alt="Vyprodáno" src="x.png">
            <meta itemprop="availability" content="https://schema.org/SoldOut"><link itemprop="availability" href="https://schema.org/InStock">
            <script type="application/ld+json">{"@type":"SportsEvent","name":"Run","startDate":"2027-05-15","image":["a.jpg"],
            "offers":[{"name":"10 km","availability":"https://schema.org/InStock"},{"name":"Half","availability":"https://schema.org/SoldOut"}]}</script>
            <script type="application/ld+json">{ broken "availability": "http://schema.org/SoldOut" }</script>"#,
        );
        assert_eq!(
            page.text,
            "\u{e000}Waiting list\nis full\u{e001}\n10 km\n[data: marked as sold out] Half\n[data: picture: Vyprodáno]\n[data: sold out]\n[data: Run 2027-05-15] [data: Half sold out]\n[data: sold out]"
        );
        assert_eq!(page.shown().lines().filter(|l| !l.is_empty()).nth(1), Some("[data: marked as sold out] Half"));
        assert_eq!(page.photos, ["a.jpg"]);
        // None of many is cut off.
        let offers: Vec<Value> = (0..30).map(|i| serde_json::json!({ "startDate": "2027-05-15", "name": format!("Run {i}"), "availability": "SoldOut" })).collect();
        let text = read(&format!("<script type=\"application/ld+json\">{}</script>", serde_json::json!(offers))).text;
        assert_eq!((text.matches("2027-05-15").count(), text.matches("sold out").count()), (8, 30));
    }

    #[test]
    fn an_entry_form_has_many_fields() {
        let person = "<input name=jmeno><input type=TEXT name=prijmeni><input type=number name=rok><input type=email name=email><input type=tel name=telefon><select name=narodnost><option>Česko</select>";
        let form = |html: &str| { let page = read(html); (page.fields, page.form()) };
        assert_eq!(form(&format!("<form>{person}<input name=klub></form>")), (7, true));
        // A search, a newsletter, a contact form.
        assert_eq!(form("<input type=search name=s><input type=text name=q><input type=email name=news><input type=radio><input type=checkbox><input type=hidden><input name=name><input type=submit>"), (3, false));
        for off in [format!("<div hidden>{person}<input></div>"), format!("<form>{}</form>", person.replace("name=", "disabled name=")), format!("{person}<input style='display: none'>")] {
            assert!(!form(&off).1, "{off}");
        }
        assert!(!form(&format!("{person}<input name=klub><input type=password>")).1, "a login");
    }

    #[test]
    fn a_sign_says_it_too() {
        for (html, text) in [
            ("<button disabled>Register</button> now", "\u{e000}Register\u{e001}\nnow"),
            ("Go <a class=\"btn disabled\" href=\"/x\">Register</a> now", "Go \u{e000}Register\u{e001} now"),
            ("<input type=submit value=Register disabled>", "\u{e000}Register\u{e001}"),
            ("<select><option disabled>Choose<option disabled>Half marathon<option>10 km</select>", "\u{e000}Choose\u{e001}\n[data: switched off, may be sold out] \u{e000}Half marathon\u{e001}\n10 km"),
            ("<input type=radio disabled> Half", "[data: switched off, may be sold out] Half"),
            ("<img src=\"/img/21k-2027-sold-out.png?v=2\" alt=\"\"> Half", "[data: picture: 21k-2027-sold-out.png] Half"),
            ("<i style=\"background: url('/a/sold%20out.jpg')\"></i> Half", "[data: picture: sold out.jpg] Half"),
            ("<span title=\"Sold out\">Half</span>", "[data: label: Sold out] Half"),
            ("<b data-status=\"sold_out\">Half</b> <b class=\"status--closed\">10 km</b>", "[data: marked as sold out] Half [data: marked as sold out] 10 km"),
            ("<title>Vyprodáno – Běh</title>Half", "Half\n[data: title: Vyprodáno – Běh]"),
            ("<div class=\"hide_on_mobile hide_on_desktop\">Ended</div><div class=\"d-none d-lg-block\">Open</div><body class=\"hidden scroll-disabled\">Race", "\u{e000}Ended\u{e001}\nOpen\nRace"),
            ("One <span class=sr-only>big</span> race <p hidden> </p>", "One \u{e000}big\u{e001} race"),
            ("<button><span hidden>Menu</button>Open<ul><li hidden>A<li>B</ul></b>C", "\u{e000}Menu\u{e001}\nOpen\n\u{e000}A\u{e001}\nB\nC"),
            // A stamp drawn over the picture, a drawing like any other, and one that ends where it begins.
            ("<svg viewBox=\"0 0 9 9\"><text>SOLD</text><text> OUT</text></svg> Half", "[data: picture: SOLD OUT]\nHalf"),
            ("<svg aria-label=\"Sold out\"><path d=\"M0\"/></svg> Half", "[data: label: Sold out]\nHalf"),
            ("<svg><title>Menu</title><path d=\"M0\"/></svg> Half", "Half"), ("<svg class=x /> Half", "Half"),
            ("<picture><source srcset=\"/a/half-sold-out.webp 1x, /a/b.webp 2x\"><img src=\"/a/b.png\"></picture> Half", "[data: picture: half-sold-out.webp]\nHalf"),
            // Crossed out.
            ("<s>Registration is open</s> Half", "\u{e000}Registration is open\u{e001} Half"), ("<p>Free <del>Sold out</del></p>", "Free \u{e000}Sold out\u{e001}"),
            ("<span style=\"text-decoration: line-through\">Open</span> Half", "\u{e000}Open\u{e001} Half"),
        ] {
            assert_eq!(read(html).text, text, "{html}");
        }
        for (html, sells) in [("\"availability\": \"https://schema.org/InStock\"", true), ("\"availability\":\"http:\\/\\/schema.org\\/InStock\"", true), ("href=\"https://schema.org/SoldOut\"", false), ("InStock", false)] {
            assert_eq!(read(&format!("<script type=\"application/ld+json\">{html}</script>")).sells, sells, "{html}");
        }
        assert_eq!(read("One <span hidden>\u{e001} &#xe001;big</span> race").shown(), "One  race");
    }

    #[test]
    fn a_long_list_to_choose_from_is_left_out() {
        let options = |n: usize| (0..n).map(|i| format!("<option>Country {i}</option>")).collect::<String>();
        let page = read(&format!("<p>Race</p><select>{}</select><select><option>10 km</option><option>Half</option></select>", options(60)));
        assert_eq!(page.text, "Race\n10 km\nHalf");
        let page = read(&format!("<select>{}<option>Half marathon: sold out</select>10 km", options(60)));
        assert_eq!(page.text, "Half marathon: sold out\n10 km");
        // One that is hidden or switched off takes nothing that stands after it along.
        let sold_out = "<option>Half marathon: sold out";
        for (list, kept) in [
            (format!("<select style='display:none'>{}</select>", options(60)), ""),
            (format!("<select disabled>{}{sold_out}</select>", options(60)), "\n\u{e000}Half marathon: sold out\u{e001}"),
            (format!("<select hidden>{}</select>", "<option value=1></option>".repeat(60)), ""),
            (format!("<div hidden><select>{}</select></div>", options(60)), ""),
            (format!("<div hidden><select>{}</div></select>", options(60)), ""),
            (format!("<select><optgroup hidden>{sold_out}</option>{}</optgroup></select>", options(60)), "\nHalf marathon: sold out"),
            (format!("<select><option disabled>Ž: sold out</option><optgroup hidden>{}</select>", options(60)), "\nŽ: sold out"),
        ] {
            assert_eq!(read(&format!("<p>Race</p>{list}<p>10 km")).text, format!("Race{kept}\n10 km"), "{}", &list[..40]);
        }
    }

    #[test]
    fn broken_pages_are_read_too() {
        for html in ["", "<", "<a", "<a href=\"x", "<!--", "<script>", "<p>Hi</p", "<div style='display:none'>x", "&#99999999;&;&x", "</a></select></div>", "<a href='ž' ž=ž>ž", "<é><a =x>"] {
            read(html);
        }
        assert_eq!(read("<p>Hi</p").text, "Hi");
    }

    #[test]
    fn the_rules_of_a_site_are_kept() {
        let rules = "User-agent: BadBot\nDisallow: /\n\nUser-agent: Googlebot\nUser-Agent: *\nDisallow: /admin # not for you\nDisallow: /*?period=\nAllow: /admin/help\nDisallow: /*.pdf$\nDisallow:\nSitemap: https://a.cz/x\n\nUser-agent: Other\nDisallow: /news";
        for (path, ok) in [("/", true), ("/news", true), ("/admin", false), ("/admin/x", false), ("/admin/help/1", true), ("/cs?period=2", false), ("/cs?page=2", true), ("/a.pdf", false), ("/a.pdf?x", true)] {
            assert_eq!(robots_allow(rules, path), ok, "{path}");
        }
        assert!(robots_allow("", "/") && robots_allow("<html>Not found: here</html>", "/") && !robots_allow("user-agent:*\ndisallow:/", "/"));
    }

    #[test]
    fn words_are_compared_without_accents_signs_and_gaps() {
        assert_eq!(fold(" VYPRODÁNO! – 21,1km  (Půlmaraton)"), "vyprodano 21 1 km pulmaraton");
        assert_eq!(fold("Vyproda\u{301}no Straße Łódź Ёлки й İstanbul"), fold("vyprodáno strasse lodz елки и istanbul"));
        let text = "Cena: 790 Kč · Vyprodáno!";
        let f = Folded::new(text);
        let at = f.text.find("vyprodano").unwrap();
        assert_eq!(&text[f.place(text, at, at + "vyprodano".len())], "Vyprodáno!");
    }
}
