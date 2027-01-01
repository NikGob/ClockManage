//! A web page as a reader sees it: its words, links and pictures. For the agent that looks for
//! races and for the app's own check that their entries are open (`crate::races`).

use serde_json::Value;

/// What a page says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Page {
    pub title: String,
    /// Its words, line by line. What a browser wouldn't show stands in brackets: `[hidden: …]`, and
    /// `[data: …]` for what only its data says.
    pub text: String,
    /// Its links: their words and their addresses, as the page has them.
    pub links: Vec<(String, String)>,
    /// The addresses of its photos, the one it shows of itself to messengers first.
    pub photos: Vec<String>,
}

/// Tags that stand inside a line; every other one begins a new line.
const INLINE: [&str; 24] = [
    "a", "abbr", "b", "bdi", "bdo", "big", "cite", "code", "em", "font", "i", "ins", "label", "mark", "s", "small", "span", "strong", "sub", "sup", "time", "u", "var", "wbr",
];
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

    fn hides(&self) -> bool {
        let style = self.attr("style").unwrap_or_default().to_ascii_lowercase().replace(' ', "");
        self.attr("hidden").is_some() || style.contains("display:none") || style.contains("visibility:hidden")
    }
}

/// Where `</name` stands in `s`, or its end.
fn end_of(s: &str, name: &str) -> usize {
    s.match_indices("</").map(|(i, _)| i).find(|i| s[i + 2..].get(..name.len()).is_some_and(|n| n.eq_ignore_ascii_case(name))).unwrap_or(s.len())
}

/// Reads a page. Comments are left out: old states of a page live on in them.
pub fn read(html: &str) -> Page {
    let mut page = Page::default();
    let text = &mut page.text;
    let mut rest = html;
    // The tag that hides and how many of its name are open inside; the link that is open: where its
    // words begin and where it goes; the list that is open: where it begins and how long it is.
    let mut hidden: Option<(String, usize)> = None;
    let mut link: Option<(usize, String)> = None;
    let mut list: Option<(usize, usize)> = None;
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
        rest = &rest[tag.len..];
        let name = tag.name.as_str();
        if name.is_empty() {
            continue;
        }
        if !INLINE.contains(&name) {
            line(text);
        }
        if tag.closes {
            match (name, link.take()) {
                ("a", Some((from, to))) => {
                    let said = text.get(from..).unwrap_or_default().trim().to_string();
                    page.links.push((said, to));
                }
                (_, open) => link = open,
            }
            if name == "select" {
                if let Some((from, _)) = list.take().filter(|l| l.1 > OPTIONS) {
                    text.truncate(from);
                }
            }
            if let Some((by, depth)) = &mut hidden {
                if by == name {
                    *depth -= 1;
                    if *depth == 0 {
                        hidden = None;
                        let empty = text.ends_with("[hidden: ");
                        if empty {
                            text.truncate(text.len() - "[hidden: ".len());
                        } else {
                            text.truncate(text.trim_end().len());
                            text.push(']');
                        }
                        line(text);
                    }
                }
            }
            continue;
        }
        if SKIPPED.contains(&name) || name == "title" {
            let end = end_of(rest, name);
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
                _ => {}
            }
            continue;
        }
        if let Some((by, depth)) = &mut hidden {
            if by == name && !VOID.contains(&name) {
                *depth += 1;
            }
        } else if !VOID.contains(&name) && tag.hides() {
            hidden = Some((name.to_string(), 1));
            line(text);
            text.push_str("[hidden: ");
        }
        // A state that only a class, a sign or the data of the page shows.
        let marked = tag.attr("class").map(fold).filter(|c| ["sold out", "soldout", "out of stock", "outofstock"].iter().any(|m| c.contains(m)));
        if marked.is_some() {
            note(text, "marked as sold out");
        }
        if tag.attr("itemprop") == Some("availability") {
            if let Some(state) = tag.attr("content").or(tag.attr("href")).and_then(not_for_sale) {
                note(text, state);
            }
        }
        match name {
            "a" => link = tag.attr("href").map(|to| (text.len(), to.to_string())),
            "select" => list = Some((text.len(), 0)),
            "option" => list.iter_mut().for_each(|l| l.1 += 1),
            "input" if matches!(tag.attr("type"), Some("submit" | "button")) => words(text, tag.attr("value").unwrap_or_default()),
            "meta" if matches!(tag.attr("property").or(tag.attr("name")), Some("og:image" | "og:image:url" | "twitter:image")) => {
                photo(&mut page.photos, tag.attr("content").unwrap_or_default());
            }
            "img" => {
                if let Some(alt) = tag.attr("alt").filter(|alt| !crate::races::closed(alt).is_empty()) {
                    note(text, &format!("picture: {alt}"));
                }
                let (src, width) = largest(&tag);
                if width >= 600 || tag.attr("fetchpriority") == Some("high") {
                    photo(&mut page.photos, &src);
                }
            }
            _ => {}
        }
    }
    words(text, rest);
    page.text.truncate(page.text.trim_end().len());
    page.photos.truncate(PHOTOS);
    page
}

/// Adds the words of `html` (no tags in it), one space between them.
fn words(text: &mut String, html: &str) {
    for c in unescape(html).chars() {
        if !c.is_whitespace() {
            // Invisible marks inside words.
            if !matches!(c, '\u{ad}' | '\u{200b}'..='\u{200f}' | '\u{2060}' | '\u{feff}') {
                text.push(c);
            }
        } else if !text.is_empty() && !text.ends_with([' ', '\n']) {
            text.push(' ');
        }
    }
}

/// Goes on in a new line.
fn line(text: &mut String) {
    if text.ends_with(' ') {
        text.pop();
    }
    if !text.is_empty() && !text.ends_with('\n') && !text.ends_with("[hidden:") {
        text.push('\n');
    } else if text.ends_with("[hidden:") {
        text.push(' ');
    }
}

fn note(text: &mut String, said: &str) {
    text.push_str(&format!("[data: {said}] "));
}

/// What the data of a page (JSON-LD) says and its text may not: when it is and what can't be
/// bought. "InStock" is left out: most sites say it of sold out races too.
fn said_by_data(json: &str, photos: &mut Vec<String>) -> Vec<String> {
    fn walk(v: &Value, said: &mut Vec<String>, photos: &mut Vec<String>) {
        match v {
            Value::Array(list) => list.iter().for_each(|v| walk(v, said, photos)),
            Value::Object(map) => {
                let name = map.get("name").and_then(Value::as_str).unwrap_or_default();
                if let Some(day) = map.get("startDate").and_then(Value::as_str) {
                    said.push(format!("{name} {day}"));
                    match &map.get("image").unwrap_or(&Value::Null) {
                        Value::Array(list) => list.iter().filter_map(Value::as_str).for_each(|p| photo(photos, p)),
                        image => image.as_str().or(image["url"].as_str()).into_iter().for_each(|p| photo(photos, p)),
                    }
                }
                let state = ["availability", "eventStatus"].iter().filter_map(|k| map.get(*k)?.as_str()).find_map(not_for_sale);
                said.extend(state.map(|state| format!("{name} {state}")));
                map.values().for_each(|v| walk(v, said, photos));
            }
            _ => {}
        }
    }
    let mut said = vec![];
    match serde_json::from_str::<Value>(json) {
        Ok(v) => walk(&v, &mut said, photos),
        // Broken data is common.
        Err(_) => said.extend(not_for_sale(json).map(String::from)),
    }
    said.truncate(8);
    said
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
    const NAMED: [(&str, &str); 24] = [
        ("amp", "&"), ("lt", "<"), ("gt", ">"), ("quot", "\""), ("apos", "'"), ("nbsp", " "), ("ensp", " "), ("emsp", " "), ("thinsp", " "), ("ndash", "–"), ("mdash", "—"), ("hellip", "…"),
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
            <input type="submit" value="Odeslat"><iframe src="https://forms.example/1"></iframe></body></html>"#,
        );
        assert_eq!(page.title, "Half & 10K – 2027");
        assert_eq!(page.text, "Půlmaraton\n21,1 km\nRegistrace otevřena do 10. dubna, 5 < 6\nPsihlasit se\nOdeslat");
        assert_eq!(page.links, [("Psihlasit se".to_string(), "/prihlaska?a=1&b=2".to_string()), ("[frame]".into(), "https://forms.example/1".into())]);
        assert_eq!(page.photos, ["https://a.cz/photo one.jpg", "big.webp", "l.jpg"]);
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
            "[hidden: Waiting list\nis full]\n10 km\n[data: marked as sold out] Half\n[data: picture: Vyprodáno]\n[data: sold out]\n[data: Run 2027-05-15] [data: Half sold out]\n[data: sold out]"
        );
        assert_eq!(page.photos, ["a.jpg"]);
    }

    #[test]
    fn a_long_list_to_choose_from_is_left_out() {
        let options = |n: usize| (0..n).map(|i| format!("<option>Country {i}</option>")).collect::<String>();
        let page = read(&format!("<p>Race</p><select>{}</select><select><option>10 km</option><option>Half</option></select>", options(60)));
        assert_eq!(page.text, "Race\n10 km\nHalf");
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
