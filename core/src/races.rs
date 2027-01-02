//! Races one can still enter: the 10 km runs, half marathons and marathons that the coach of Sport
//! finds (`crate::coach`). **A race that is sold out must never show.**
//!
//! No calendar and no single page can be trusted with that, so a race is kept only with a proof:
//! the organiser's own words that entries are open, standing on a page the app has read itself.
//! Words such as "sold out" or "waiting list" on any of its pages stand against it until the agent
//! has said of each that it is about something else (another distance, an earlier year, a price
//! step). Then the app reads the same pages again and again, without the agent: once the proof, the
//! day or the distance is gone or there is one such word more, the race is gone too
//! ([`Race::check`]), and one that wasn't checked for a day and a half doesn't show
//! ([`Race::shown`]). What can't be known doesn't show.
//!
//! Pure: the app fetches the pages (`backend/src/web.rs`) and keeps the races (`backend/src/coach.rs`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::OnceLock;

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::{Ts, MIN};
use crate::geo::Point;
use crate::i18n::tr;
use crate::page::{fold, Folded, Page, HIDDEN, SHOWN};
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

    /// The [`fold`]ed text names it.
    fn named(self, text: &str) -> bool {
        const HALF: [&str; 23] = [
            "half mar", "halfmar", "halbmar", "halvmar", "halve mar", "semimar", "semi mar", "mezza mar", "mezzamar", "media mar", "meia mar", "pulmar", "pol mar", "polmar", "polumar", "felmar", "puolimar", "poolmar", "pusmar", "yari mar", " 1 2 mar",
            "полумар", "напівмар",
        ];
        let text = format!(" {text} ");
        let has = |words: &[&str]| words.iter().any(|w| text.contains(w));
        match self {
            Distance::Ten => has(&[" 10 km", " 10 k ", " 10 kilom", " 10 000 m", " 10 км", "desitk"]),
            Distance::Half => has(&HALF) || has(&[" half ", "mezza", "pulka", "ημιμαρ", " 21 km", " 21 k ", " 21 1 k", " 21 097", " 21 км", " 21 1 км"]),
            // "Half marathon" doesn't name it.
            Distance::Marathon => {
                let without = HALF.iter().fold(text.replace("ημιμαρ", " "), |text, half| text.replace(half, " "));
                has(&[" 42 km", " 42 k ", " 42 2 k", " 42 195", " 42 км"]) || ["marat", "марафон", "μαραθ"].iter().any(|w| without.contains(w))
            }
        }
    }
}

/// A piece of HTML names one of the distances.
pub fn names_a_distance(html: &str) -> bool {
    let text = fold(html);
    Distance::ALL.iter().any(|d| d.named(&text))
}

// ---- words ----

/// Words that say nobody can enter, or not everybody, or not yet. Seen on the sites of races, or
/// what their languages say; compared without accents and signs ([`fold`]). Parts of words on
/// purpose: endings differ, and pages glue words together. One with a space after it is whole.
const CLOSED: [&str; 27] = [
    "sold out|soldout|out of stock|fully booked|fully subscribed|oversubscribed|now full|is full|are full|race full|event full|marathon full|km full|k full|registration full|entries full|no places left|no spots left|no more places|unavailable|not accepting|no more spots|no more tickets|no more bibs|no more entries|no longer available|no longer possible|no longer accept|no longer taking|no longer open|0 remaining places|0 places left|0 spots left|0 spots remaining|has been reached|limit reached|capacity reached|reached capacity|reached its|reached the limit|reached the maximum|at capacity|full capacity|marathon closed|km closed|k closed|no entries available|no places available|no spots available|no tickets available|none available",
    "waiting list|waitlist|wait list|ballot|lottery|has been drawn|charity places|charity entries|registration code|with code|resale|cancelled|canceled|postponed",
    "not yet open|not open yet|is not open|are not open|isn't open|aren't open|opens on|open on|opening soon|coming soon|registration opens|entries open on|will open|in preparation",
    "vyprodán|vyprodan|naplněn|vyčerpán|kapacita je pln|není dostupný žádný|žádný dostupný|ukončeno|uzavřeno|obsazeno|plně obsazen|kapacita obsazen|nejsou volná míst|žádná volná míst|čekací listin|náhradníc|losování|zrušen|s kódem|není spuštěn|není otevřen|neotevřen|nespuštěn|nezahájen|neprobíh|registrace bude|registrace začne|registrace se připravuje",
    "vypredan|naplnen|vyčerpan|obsadené|čakac|registrácia sa pripravuje|registrácia bude",
    "ausverkauft|ausgebucht|ausgeschöpft|vergriffen|keine startplätze|keine plätze|keine freien|warteliste|limit erreicht|limit ist|teilnehmerlimit|startplatzbörse|verlosung|losverfahren|auslosung|abgesagt|verschoben|keine anmeldung|anmeldung nicht möglich|derzeit nicht möglich|anmeldung startet|anmeldung öffnet|anmeldestart",
    "est complet|sont complet|course complète|épreuve complète|affiche complet|marathon complet|plus de dossard|plus de place|plus aucun|épuisé|liste d'attente|tirage au sort|seconde chance|annulé|reporté |reportée |reportés |reportées |ouverture des inscriptions",
    "agotad|agotar los|no quedan|no hay plazas|no hay dorsales|sin plazas|lista de espera|completo el cupo|plazas completas|sorteo|cancelad|aplazad|apertura de inscripciones",
    "esaurit|lista d'attesa|sorteggio|annullat|rinviat|apertura iscrizioni",
    "esgotad|adiad",
    "uitverkocht|volgeboekt|volzet|wachtlijst|loting|afgelast",
    "wyczerpan|lista rezerwowa|lista oczekujących|brak miejsc|brak wolnych|nie ma miejsc|limit miejsc został|limit uczestników został|wyprzedan|losowani|odwołan|zapisy ruszą|zapisy wystartują|start zapisów",
    "betelt|várólista|létszámot|elkelt|telt ház|sorsolás|elmarad",
    "epuizat|listă de așteptare|lista de așteptare|anulat",
    "slutsål|fullbokat|fulltecknat|kölista|väntelista|lottning|inställt",
    "udsolgt|venteliste|lodtrækning|aflyst",
    "utsolgt|fulltegnet|avlyst|loddtrekning",
    "loppuunmyyty|täynnä|jonotuslista|peruttu|peruutettu",
    "välja müüdud|izpārdot|išparduot",
    "razprodan|rasprodan|lista čekanja|čakalna lista|popunjen|otkazan",
    "εξαντλ|λίστα αναμονής|ακυρώθηκε",
    "tükendi|kontenjan dol|bekleme listesi",
    "распродан|мест нет|мест больше нет|нет мест|нет свободных мест|лист ожидания|лимит участников|лимит исчерпан|лотере|жеребьёвк|отменён|отменен|перенесён|перенесен|регистрация откроется|открытие регистрации",
    "розпродан|місць немає|немає місць|лист очікування|скасован",
    "разпродаден|списък на чакащите",
    "完売|受付終了|締め切り|締切|満員|定員に達し|抽選",
    "售罄|报名截止|報名截止|额满|額滿|名额已满|抽签|抽籤|매진|마감|대기자|אזל|ההרשמה נסגרה|نفدت|أغلق التسجيل",
];

/// Words that say it together, one of each side in a line: "Registration for the 10 km is now
/// closed". Alone the second ones are about roads, offices and lists of results.
const CLOSED_TO: [[&str; 2]; 23] = [
    ["registration|entry|entries|sign up|signup|booking|application", "closed|ended|finished|suspended|paused"],
    ["places|spots|slots|bibs|entries|tickets", "gone |been taken|all taken|been allocated|been filled|are filled"],
    ["registrac|přihláš|přihlás|volná míst|volných míst|voľn", "není možn|nelze se|ukončena|ukončeny|ukončené|uzavřena|uzavřeny|uzavřené|uzavret|uzatvoren|skončil|pozastaven|zastavil|již není|již nejsou|již nelze|už není|už nejsou|už nelze|už nie|zavřen|nepřijím"],
    ["míst|kapacit", "obsazen|došl|naplněn"],
    ["anmeldung|meldeportal|meldeschluss|meldefrist|startpl|plätze|registrierung", "geschlossen|beendet|nicht mehr möglich|nicht mehr verfügbar|abgelaufen|vorbei|vergeben|erreicht"],
    ["inscription|dossard", "closes|fermée|terminée|clôturée|suspendue|plus possible|plus disponible|vendus|attribués"],
    ["marathon|semi|km|course|épreuve|inscription|dossard", "complet |complets |complète |complètes "],
    ["inscripcion|plazas|dorsal", "cerrad|finalizad|terminad|suspendid|cubiert|completad"],
    ["cupo|aforo|plazas|dorsales", "completo |completos |completas |lleno "],
    ["iscrizion|pettoral|posti", "chiuse|chiusa|terminat|conclus|sospes|finit|non è più|non sono più"],
    ["inscriç|vagas", "encerrad|fechad|terminad|suspens|preenchid"],
    ["inschrij|startbewij", "gesloten|beëindigd|niet meer|niet langer"],
    ["zapis|rejestrac|pakiet", "zakończone|zakończona|zakończyły|zamknięt|wstrzyman"],
    ["miejsc|pakiet", "zajęte|skończył|rozdysponowan"],
    ["nevez|regisztr", "lezárt|lezárult|véget ért|befejeződött"],
    ["înscrier", "închis|încheiat|suspendat"],
    ["anmäl|tilmeld|påmeld", "stängd|stängt|avslutad|lukket|afsluttet|stengt|avsluttet"],
    ["ilmoittautum|registreerim", "päättyn|suljett|sulkeutun|suletud|lõppenud"],
    ["reģistrāc|registracij|prijav", "slēgta|beigus|uždaryt|baigta|pasibaig|zaprt|zatvoren|zaključen|završen"],
    ["εγγραφ", "έκλεισ|κλείσει|κλειστ|ολοκληρώθηκ|έληξ"],
    ["kayıt|başvur", "kapand|kapanmış|kapalı|sona erdi|sona ermiş"],
    ["регистрац|слот|заявок|реєстрац", "закрыта|закрыто|закрыты|завершен|окончен|закончил|приостановлен|прекращен|закрит|закінчил|призупинен|затворен|приключи"],
    ["мест|слот|билет", "не осталось|проданы|закончились|разобран|раскуплен"],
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
    "otevřen|otvoren|otevřel|spust|zahájen|volných míst|volná míst|voľných miest|probíhá|prebieha|běží|je možn|jsou možn|sú možn",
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

fn open_words() -> &'static [String] {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    list(&WORDS, &SAYS_OPEN)
}

fn says_open(folded: &str) -> bool {
    has(folded, open_words())
}

/// "Entries are not open", "only with a code", "a change is possible until then": what says "no",
/// "only" or something else in the languages of Europe, whole words.
fn denies(folded: &str) -> bool {
    const NO: &str = "not|no|isn t|aren t|can t|won t|cannot|never|nicht|kein|keine|keinen|není|nejsou|nebyla|nebyly|nebude|nebudou|nelze|nie|ne|nije|nisu|pas|non|niet|geen|inte|ikke|ej|ei|nem|nincs|nincsenek|δεν|не|нет|нельзя|немає|ні|değil|não|nav|nera|nu este|nu sunt|nu mai|nu se|\
        only|nur|pouze|jen|jenom|len|iba|tylko|wyłącznie|seulement|uniquement|solo|solamente|soltanto|alleen|endast|kun|csak|doar|numai|samo|только|лише|тільки|\
        as possible|wie möglich|přeregistrace|přeregistraci|změna|změny|změnu|zmena|zmeny|převod|ummeldung|umschreibung";
    let text = format!(" {folded} ");
    NO.split('|').any(|no| text.contains(&format!(" {} ", fold(no))))
}

/// Every place in a text that says "open", with the words next to it.
fn open_places(text: &str) -> BTreeSet<String> {
    let f = Folded::new(text);
    open_words().iter().flat_map(|w| f.text.match_indices(w.as_str())).map(|(at, w)| f.text[f.before(at, 1)..f.after(at + w.len(), 1)].to_string()).collect()
}

/// A place on a page that says entries are closed, or may say so.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Closed {
    /// The same as long as the words right around it are the same, and whether a browser shows them.
    /// Numbers don't count, unless they are a distance or a year: how many places are left changes
    /// every day. Where those words stand more than once on a page, more of them count; what still
    /// is the same gets a number ("1ab757-2").
    pub id: String,
    /// What stands there.
    pub words: String,
}

/// Every such place in the text of a page.
pub fn closed(text: &str) -> Vec<Closed> {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    static PAIRS: [[OnceLock<Vec<String>>; 2]; CLOSED_TO.len()] = [const { [const { OnceLock::new() }; 2] }; CLOSED_TO.len()];
    let f = Folded::new(text);
    let sign = |at: usize| f.text.as_bytes().get(at).copied();
    // "100 places left" isn't "0 places left".
    let whole = |from: usize, to: usize| !(sign(from).is_some_and(|c| c.is_ascii_digit()) && from > 0 && sign(from - 1).is_some_and(|c| c.is_ascii_digit())) && sign(to).is_none_or(|c| c == b' ');
    let places = |words: &[String]| {
        let all = words.iter().flat_map(|w| f.text.match_indices(w.trim_end()).map(move |(at, found)| (at, at + found.len(), w.ends_with(' '))));
        all.filter(|(from, to, ends)| if *ends { whole(*from, *to) } else { whole(*from, f.text.len()) }).map(|(from, to, _)| (from, to)).collect::<Vec<_>>()
    };
    let mut spans = places(list(&WORDS, &CLOSED));
    for (words, of) in CLOSED_TO.iter().zip(&PAIRS) {
        let over = places(list(&of[1], &words[1..]));
        let entering = if over.is_empty() { vec![] } else { places(list(&of[0], &words[..1])) };
        for (o, e) in over.iter().flat_map(|o| entering.iter().map(move |e| (o, e))) {
            let (from, to) = (o.0.min(e.0), o.1.max(e.1));
            // A heading and the label next to it, or one line.
            let near = |apart: usize| apart <= 1 || apart <= 100 && !text[f.place(text, from, to)].contains('\n');
            if near(o.0.max(e.0).saturating_sub(o.1.min(e.1))) {
                spans.push((from, to));
            }
        }
    }
    spans.sort();
    let mut found: Vec<Closed> = vec![];
    // "registrace uzavřena" and "uzavřena registrace", "sold out" and "waiting list" next to it are
    // one place.
    spans.dedup_by(|next, last| next.0 <= last.1 + 1 && { last.1 = last.1.max(next.1); true });
    let hidden = |from: usize, to: usize| text[..f.place(text, from, to).start].rfind([HIDDEN, SHOWN]).is_some_and(|i| text[i..].starts_with(HIDDEN));
    let id = |from: usize, to: usize, before: usize, after: usize| hash(&format!("{}{}", without_numbers(&f.text[f.before(from, before)..f.after(to, after)]), if hidden(from, to) { " hidden" } else { "" })) & 0xff_ffff;
    let mut alike: HashMap<u32, usize> = HashMap::new();
    for (from, to) in &spans {
        *alike.entry(id(*from, *to, 8, 4)).or_default() += 1;
    }
    let mut times: HashMap<u32, usize> = HashMap::new();
    for (from, to) in spans {
        let (hidden, near) = (hidden(from, to), id(from, to, 8, 4));
        let id = if alike[&near] == 1 { near } else { id(from, to, 20, 10) };
        let words = text[f.place(text, f.before(from, 20), f.after(to, 10))].replace([HIDDEN, SHOWN], "").split_whitespace().collect::<Vec<_>>().join(" ");
        let nth = times.entry(id).and_modify(|n| *n += 1).or_insert(1);
        found.push(Closed { id: if *nth == 1 { format!("{id:06x}") } else { format!("{id:06x}-{nth}") }, words: if hidden { format!("[hidden] {words}") } else { words } });
    }
    found
}

/// A year of these times.
fn is_year(word: &str) -> bool {
    word.len() == 4 && word.starts_with("20") && word.bytes().all(|b| b.is_ascii_digit())
}

/// Folded words with only the numbers of distances ("10 km", "21 1 km") and years.
fn without_numbers(folded: &str) -> String {
    let number = |w: &&&str| w.starts_with(|c: char| c.is_numeric());
    let words: Vec<&str> = folded.split(' ').collect();
    let keep = |i: usize| !number(&&words[i]) || is_year(words[i]) || words[i..].iter().find(|w| !number(w)).is_some_and(|unit| ["km", "k", "км", "m", "м", "mi", "mile", "miles"].contains(unit));
    (0..words.len()).filter(|i| keep(*i)).map(|i| words[i]).collect::<Vec<_>>().join(" ")
}

/// FNV-1a: the same in every version of the app, as what is saved needs.
fn hash(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// How the months begin in the languages of Europe, [`fold`]ed; with a space: the whole word.
const MONTH_NAMES: [&str; 12] = [
    "jan |janu|janv|janei|jaan|leden|ledn|stycz|sijec|ene |ener|genn|ian |ianu|tammi|saus|ocak|ιαν|γεναρ|янв|яну|січ",
    "feb|fev|unor|velj|lut|helmi|veeb|vasar|subat|φεβ|φλεβ|фев|лют",
    "march|mar |marz|marec|marc|mars |mart|maart|maalis|brezen|brezn|ozuj|kovo|kovas|μαρτ|март|берез",
    "apr|avr|abr|duben|dubn|travnj|travanj|kwie|huhti|baland|nisan|απρ|апр|квіт",
    "may|mai |mai|maj |maja|majus|maij|mei |mag |maggi|maio|kvet|svib|touko|geguz|μαι|мая|маи|трав",
    "jun|juin|juun|iun|giu|cerven |cervn|czerw|lipnj|lipanj|kesa|birzel|hazir|ιουν|июн|юни|черв",
    "jul|juil|juul|iul|lug|cervenec|cervenc|lipca|lipiec|srpnj|srpanj|heina|liep|temm|ιουλ|июл|юли|лип",
    "aug|aout|ago |agost|srpen|srpn|sierp|kolov|eloku|rugpj|agust|αυγ|авг|серп",
    "sep|szept|set |setem|sett|setiem|zari|wrzes|rujn|rujan|syys|rugsej|eyl|σεπ|сен|септ|верес",
    "oct|okt|ott |ottob|outub|rijn|rijen|pazdz|listopad|loka|spal|ekim|οκτ|окт|жовт",
    "nov|noi|listopad|studen|marras|lapkr|kasim|νοε|ноя|ноем|листоп",
    "dec|dez|dic|dets|prosin|grud|joulu|gruod|aralik|δεκ|дек|груд",
];

fn is_month(word: &str, month: u32) -> bool {
    MONTH_NAMES[month as usize - 1].split('|').any(|name| name.strip_suffix(' ').map_or_else(|| word.starts_with(name), |name| word == name))
}

/// The [`fold`]ed text names this day: its number and its month close to its year.
fn names_day(text: &str, date: NaiveDate) -> bool {
    let words: Vec<&str> = text.split(' ').collect();
    let (year, whole) = (date.year().to_string(), date.format("%Y%m%d").to_string());
    let is = |w: &str, number: u32| w.len() <= 2 && w.parse() == Ok(number);
    words.iter().enumerate().any(|(i, w)| {
        let near = &words[i.saturating_sub(5)..words.len().min(i + 5)];
        let day = |j: usize| is(near[j], date.day());
        let month = |j: usize| is(near[j], date.month()) || is_month(near[j], date.month());
        *w == whole || *w == year && (0..near.len()).any(|j| day(j) && (0..near.len()).any(|k| k != j && month(k)))
    })
}

/// The page names the year of the race, not only in its footer.
fn names_year(page: &Page, date: NaiveDate) -> bool {
    let year = date.year().to_string();
    let named = |text: &str| {
        text.match_indices(&year).any(|(at, _)| {
            let (before, after) = (&text[..at], &text[at + year.len()..]);
            let number = |c: Option<char>| c.is_some_and(|c| c.is_ascii_digit());
            let around: String = before.chars().rev().take(20).chain(after.chars().take(4)).collect::<String>().to_lowercase();
            !number(before.chars().next_back()) && !number(after.chars().next()) && !["©", ")c(", "thgirypoc"].iter().any(|sign| around.contains(sign))
        })
    };
    named(&page.title) || named(&page.shown())
}

/// The days a quote names, each with whether it says "until". One without its year is the last one
/// before the race.
fn days(quote: &str, race: NaiveDate) -> Vec<(NaiveDate, bool)> {
    const UNTIL: [&str; 19] = ["until", "till", "til", "by", "before", "do", "bis", "jusqu", "hasta", "fino", "entro", "ate", "tot", "senast", "до", "kuni", "lidz", "iki", "μεχρι"];
    let f = Folded::new(quote);
    let mut at = 0;
    // Each word with the sign after it.
    let words: Vec<(&str, char)> = f
        .text
        .split(' ')
        .map(|w| {
            at += w.len() + 1;
            (w, quote[f.place(quote, at.saturating_sub(2), 0).start..].chars().nth(1).unwrap_or(' '))
        })
        .collect();
    let number = |i: usize| words.get(i).filter(|w| w.0.len() <= 2).and_then(|w| w.0.parse::<u32>().ok());
    let sign = |i: usize| words.get(i).is_some_and(|w| matches!(w.1, '.' | '/' | '-'));
    // From the end of the year: "listopad" is November in more countries than October.
    let month = |i: usize| words.get(i).and_then(|w| (1..=12).rev().find(|m| is_month(w.0, *m)));
    // "15th", "1er", "de".
    let small = |i: usize| i + words.get(i).is_some_and(|w| ["st", "nd", "rd", "th", "er", "de", "di", "of", "ter", "го"].contains(&w.0)) as usize;
    let year = |i: usize| words.get(small(i)).filter(|w| is_year(w.0)).and_then(|w| w.0.parse::<i32>().ok());
    let mut found = vec![];
    for i in 0..words.len() {
        let named = match (number(i), month(i)) {
            (Some(day), _) => match (month(small(i + 1)), number(i + 1)) {
                (Some(month), _) => Some((year(small(i + 1) + 1), month, day)),
                // "12.9.", "12/9/2027"; not "21.1 km".
                (None, Some(month)) if sign(i) && (sign(i + 1) || year(i + 2).is_some()) => Some((year(i + 2), month, day)),
                _ => None,
            },
            (None, Some(month)) => number(i + 1).map(|day| (year(small(i + 2)), month, day)),
            _ => is_year(words[i].0).then(|| Some((Some(words[i].0.parse().ok()?), number(i + 1)?, number(i + 2)?))).flatten(),
        };
        let Some((year, month, day)) = named else { continue };
        let of = |year: i32| NaiveDate::from_ymd_opt(year, month, day);
        let day = year.map_or_else(|| of(race.year()).filter(|d| *d <= race).or(of(race.year() - 1)), of);
        found.extend(day.map(|day| (day, words[i.saturating_sub(3)..i].iter().any(|w| UNTIL.contains(&w.0)))));
    }
    found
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
    // Each line says for itself that it is hidden.
    let mut hidden = false;
    let lines = page.text.split('\n').flat_map(|l| if l.len() > 300 { l.split_inclusive(". ").collect() } else { vec![l] });
    let lines: Vec<String> = lines
        .map(|l| {
            let was = hidden;
            hidden = l.rfind([HIDDEN, SHOWN]).map_or(was, |i| l[i..].starts_with(HIDDEN));
            format!("{}{l}{}", if was { "[hidden: " } else { "" }, if hidden { "]" } else { "" }).replace(HIDDEN, "[hidden: ").replace(SHOWN, "]")
        })
        .collect();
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

/// What a page of a race said when the race was saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// Where its address led to.
    pub at: String,
    /// Whether it named the day, and the distances it named besides the name of the race.
    pub day: bool,
    pub distances: Vec<Distance>,
    /// The ids of the words on it that say "closed" of something else.
    pub closed: Vec<String>,
}

impl Kept {
    fn of(page: &Page, name: &str, date: NaiveDate, last_day: Option<NaiveDate>) -> Kept {
        let all = format!("{} {}", fold(&page.title), fold(&page.text));
        // "Prague Marathon" on a page doesn't say that one can still choose the marathon.
        let shown = fold(&page.shown()).replace(&fold(name), " ");
        Kept {
            at: page.at.clone(),
            day: names_day(&all, date) || last_day.is_some_and(|last| names_day(&all, last)),
            distances: Distance::ALL.into_iter().filter(|d| d.named(&shown)).collect(),
            closed: closed(&page.text).into_iter().map(|c| c.id).collect(),
        }
    }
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
    /// Its pages.
    pub pages: BTreeMap<String, Kept>,
    /// The page where one enters, if that said nothing then: once it says something, that counts.
    #[serde(default)]
    pub form: Option<String>,
    /// Its page in the calendar it was found in: that one may learn of the last place first.
    #[serde(default)]
    pub calendar: Option<String>,
    /// The ids of the words that closed it, and what said "open" next to them all the same. "Sold
    /// out" may go from a page as older news do: the race comes back only when the agent finds it
    /// anew ([`Race::back`]).
    #[serde(default)]
    pub shut: Vec<String>,
    #[serde(default)]
    pub said_open: BTreeSet<String>,
    /// Where its town is.
    pub at: Point,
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
    /// The page, if it says anything: "Registration is closed" alone is a lot.
    pub fn page(&self) -> Option<&Page> {
        match self {
            Read::Page(p) if p.text.len() >= SAYS_NOTHING || !closed(&p.text).is_empty() => Some(p),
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
    /// The pages to read before [`Race::check`].
    pub fn read(&self) -> Vec<String> {
        self.pages.keys().chain(&self.form).cloned().collect()
    }

    /// Reads it again: `pages` are its pages as they are now. Closed, it is hidden at once.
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
        let read = |url: &String| pages.get(url).and_then(Read::page);
        let now: Vec<(Kept, Option<Kept>)> = self.pages.iter().map(|(url, then)| (then.clone(), read(url).map(|p| Kept::of(p, &self.name, self.date, self.last_day)))).collect();
        // One that doesn't answer doesn't hide what another one says.
        let mut shut: Vec<String> = now.iter().filter_map(|(then, now)| Some((then, now.as_ref()?))).flat_map(|(then, now)| now.closed.iter().filter(|id| !then.closed.contains(id))).cloned().collect();
        if let Some(form) = self.form.as_ref().and_then(read) {
            shut.extend(closed(&form.text).into_iter().map(|c| c.id));
        }
        if !shut.is_empty() {
            self.said_open = self.read().iter().filter_map(read).flat_map(|p| open_places(&p.shown())).collect();
            self.shut = shut;
            return Check::Closed;
        }
        let other = |(then, now): &(Kept, Option<Kept>)| now.as_ref().is_some_and(|now| now.at != then.at || then.day && !now.day);
        if self.read().iter().any(|url| pages.get(url) == Some(&Read::Gone)) || now.iter().any(other) {
            return Check::Closed;
        }
        // Its words still stand there, and the distance wasn't taken off a form or a list.
        let still = |o: &&Proof| {
            read(&o.page).is_none_or(|p| fold(&p.shown()).contains(&fold(&o.words)))
                && now.iter().all(|(then, now)| !then.distances.contains(&o.distance) || now.as_ref().is_none_or(|now| now.distances.contains(&o.distance)))
        };
        let open: Vec<Proof> = self.open.iter().filter(still).cloned().collect();
        let silent = now.iter().any(|(_, now)| now.is_none());
        if open.is_empty() {
            return Check::Closed;
        }
        self.open = open;
        if silent { Check::Unknown } else { Check::Open }
    }

    /// Whether this race, found anew, may take the place of `old`, which was found closed: the words
    /// that closed it are still there and were said to be about something else, or the organiser
    /// says with new words that entries are open.
    pub fn back(&self, old: &Race) -> bool {
        let explained = |id: &String| self.pages.values().any(|p| p.closed.contains(id));
        let anew = |o: &Proof| open_places(&o.words).iter().any(|place| !old.said_open.iter().any(|was| was.contains(place)));
        old.shut.iter().all(explained) || self.open.iter().all(anew)
    }

    /// It is still to come, and entries haven't ended by the calendar.
    pub fn ahead(&self, today: NaiveDate) -> bool {
        self.date > today && self.until.is_none_or(|until| until >= today)
    }

    /// Entries are open as far as anybody can know, and it is still to come.
    pub fn shown(&self, now: Ts, today: NaiveDate) -> bool {
        (0..FRESH).contains(&(now - self.checked)) && self.ahead(today)
    }

    pub fn distances(&self) -> Vec<Distance> {
        let mut all: Vec<Distance> = self.open.iter().map(|o| o.distance).collect();
        all.sort();
        all.dedup();
        all
    }

    /// "Nymburk, Czechia · 46 km": how far it is from home, unless that is next door.
    pub fn place_line(&self, home: Point) -> String {
        match self.at.km(home) {
            0..5 => self.place.clone(),
            km => tr!("races_place_km", place = self.place, km = km),
        }
    }

    /// "10 km, Half marathon".
    pub fn distances_line(&self) -> String {
        self.distances().iter().map(|d| d.label()).collect::<Vec<_>>().join(", ")
    }

    /// The same race, found once more.
    pub fn same(&self, other: &Race) -> bool {
        let days = |a: &Race, b: &Race| a.date <= b.last_day.unwrap_or(b.date) && b.date <= a.last_day.unwrap_or(a.date);
        days(self, other) && (self.page.trim_end_matches('/') == other.page.trim_end_matches('/') || fold(&self.name) == fold(&other.name))
    }
}

// ---- what the agent found ----

/// Where the agent says one can enter a distance.
#[derive(Debug, Clone, Deserialize)]
pub struct DraftOpen {
    pub distance: Distance,
    pub quote: String,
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
        let mut all = vec![self.page.clone(), self.entry_page.clone()];
        all.dedup();
        all
    }

    /// The race, or everything that stands against it. `at`: where its town is.
    pub fn check(&self, pages: &HashMap<String, Read>, wanted: &[Distance], at: Point, now: Ts, today: NaiveDate) -> Result<Race, Vec<String>> {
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
        let mut kept: BTreeMap<String, Kept> = BTreeMap::new();
        let mut silent = None;
        for url in self.pages() {
            if is_calendar(&url) || host(&url).is_none() {
                no.push(tr!("races_not_the_organisers_page", page = url));
                continue;
            }
            let Some(page) = pages.get(&url).and_then(Read::page) else {
                // The form itself may be a program: then the organiser has to say it in words.
                if url != self.entry_page || url == self.page || pages.get(&url) == Some(&Read::Gone) {
                    no.push(tr!("races_the_page_cant_be_read", page = url));
                }
                silent = Some(url);
                continue;
            };
            let mut against: Vec<String> = closed(&page.text).iter().filter(|c| !self.not_about_it.contains(&c.id)).map(|c| format!("[{}] {}", c.id, c.words)).collect();
            if against.len() > 15 {
                against.splice(15.., ["…".to_string()]);
            }
            if !against.is_empty() {
                no.push(tr!("races_these_words_stand_against_it", page = url, words = against.join(" | ")));
            }
            kept.insert(url, Kept::of(page, &name, self.date, self.last_day));
        }
        if !kept.is_empty() && !kept.values().any(|p| p.day) {
            no.push(tr!("races_no_page_names_the_day", date = self.date));
        }
        // The organiser's words for each distance.
        let read: Vec<(&String, &Page, String)> = [&self.page, &self.entry_page].into_iter().filter_map(|url| pages.get(url)?.page().map(|p| (url, p, fold(&p.shown())))).collect();
        // A form of its own, without a login, that offers the distance.
        let offers = |d: Distance| self.entry_page != self.page && read.iter().any(|r| *r.0 == self.entry_page && !r.1.login) && kept.get(&self.entry_page).is_some_and(|form| form.distances.contains(&d));
        let mut open: Vec<Proof> = vec![];
        for o in self.open.iter().filter(|o| wanted.contains(&o.distance)) {
            let (words, said) = (tidy(&o.quote, 400), fold(&o.quote));
            // Only on its own pages: "Enter now" under its name on another race's page stays for ever.
            let Some((url, page, _)) = read.iter().find(|r| (8..=300).contains(&said.chars().count()) && r.2.contains(&said)) else {
                no.push(tr!("races_the_quote_isnt_on_the_page", quote = words));
                continue;
            };
            if !about_entries(&said) || !closed(&o.quote).is_empty() || denies(&said) {
                no.push(tr!("races_the_quote_doesnt_say_it", quote = words));
            } else if !names_year(page, self.date) {
                // Last year's "entries are open" stays on many a page.
                no.push(tr!("races_the_page_doesnt_name_the_year", page = url, year = chrono::Datelike::year(&self.date)));
            } else if !offers(o.distance) && !says_open(&said) {
                no.push(tr!("races_a_button_is_not_enough", quote = words));
            } else if let Some((day, _)) = days(&o.quote, self.date).iter().find(|(day, until)| *day < today && *until || *day > today && ![Some(self.date), self.last_day, self.entries_until].contains(&Some(*day))) {
                no.push(tr!("races_the_quote_names_a_day", quote = words, date = day));
            } else {
                open.push(Proof { distance: o.distance, page: String::clone(url), words });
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
        Ok(Race { name, date: self.date, last_day, place, page: self.page.clone(), until: self.entries_until, photos, open, pages: kept, form: silent, calendar, shut: vec![], said_open: BTreeSet::new(), at, found: now, checked: now })
    }
}

/// Puts a race among those already there, the soonest first; `false` when it takes its own place.
/// When there are too many, the one goes that was last found open the longest ago. The sold-out ones
/// stay and don't count: they are known by that when the agent comes upon them again.
pub fn add(races: &mut Vec<Race>, mut race: Race) -> bool {
    let old = races.iter().position(|r| r.same(&race)).map(|i| races.remove(i));
    if let Some(old) = &old {
        race.found = old.found;
        // It may be what knew that the race is sold out.
        race.calendar = race.calendar.or(old.calendar.clone());
    }
    races.push(race);
    races.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));
    let known: Vec<usize> = (0..races.len()).filter(|i| races[*i].shut.is_empty()).collect();
    if known.len() > MAX_RACES {
        races.remove(known.into_iter().min_by_key(|i| (races[*i].checked, std::cmp::Reverse(*i))).expect("races"));
    }
    old.is_none()
}

// ---- the calendar ----

/// The calendar the races are looked up in: almost fifty countries, read without a browser. It
/// marks the editions it knows to be sold out; of the others it doesn't say that they are open.
pub const CALENDAR: &str = "https://running.life";

/// Its page with the races of a country, or of one of its [`regions`], the soonest first.
pub fn calendar_url(distance: Distance, country: &str, region: Option<&str>, page: u32) -> Option<String> {
    let part = match distance {
        Distance::Ten => "10k-races",
        Distance::Half => "half-marathons",
        Distance::Marathon => "marathon-calendar",
    };
    let slug = |name: &str| Some(fold(name).replace(' ', "-")).filter(|s| !s.is_empty() && s.is_ascii());
    let region = match region {
        Some(region) => format!("/{}", slug(region)?),
        None => String::new(),
    };
    Some(format!("{CALENDAR}/{part}/{}{region}{}", slug(country)?, if page > 1 { format!("?page={page}") } else { String::new() }))
}

/// How many pages that list has.
pub fn calendar_pages(html: &str) -> u32 {
    html.split("?page=").skip(1).filter_map(|s| s.split('"').next()?.parse().ok()).max().unwrap_or(1)
}

/// The regions that the page of a country leads to, with the number of their races in a year: the
/// last part of the address, the name, the number. A small country has none.
pub fn regions(html: &str) -> Vec<(String, String, u32)> {
    let mut all: Vec<(String, String, u32)> = vec![];
    for (tag, link) in html.split("<a ").skip(1).filter_map(|a| a.split_once('>')).filter(|(tag, _)| tag.contains("rl-region-link")) {
        let slug = tag.split("href=\"").nth(1).and_then(|href| href.split('"').next()?.rsplit('/').next()).unwrap_or_default();
        let text = crate::page::read(link.split("</a>").next().unwrap_or(link)).text;
        let mut words: Vec<&str> = text.split_whitespace().collect();
        let Some(races) = words.pop().and_then(|n| n.parse().ok()) else { continue };
        if !all.iter().any(|(known, ..)| known == slug) {
            all.push((slug.to_string(), words.join(" "), races));
        }
    }
    all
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
    #[serde(skip)]
    pub at: Option<Point>,
}

/// What the calendar says for search engines.
fn data(html: &str) -> impl Iterator<Item = Value> + '_ {
    html.split("<script type=\"application/ld+json\">").skip(1).filter_map(|s| serde_json::from_str(s.split("</script>").next()?).ok())
}

fn point(event: &Value) -> Option<Point> {
    let geo = &event["location"]["geo"];
    Some(Point { lat: geo["latitude"].as_f64()?, lon: geo["longitude"].as_f64()? })
}

/// The races on a page of the calendar, without those it marks (sold out, closed, cancelled, with
/// no fixed date yet), and how many of these there were.
pub fn calendar(html: &str) -> (Vec<Listed>, usize) {
    let (mut races, mut left_out) = (vec![], 0);
    let body = html.find("<body").map_or(html, |at| &html[at..]);
    for item in data(html).filter(|v| v["@type"] == "ItemList").flat_map(|v| v["itemListElement"].as_array().cloned().unwrap_or_default()) {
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
        races.push(Listed { name: text(&item["name"]), last_day: Some(last).filter(|l| !l.is_empty() && *l != date), date, place: place.join(", "), distances, link, at: point(item) });
    }
    (races, left_out)
}

/// A race's own page in the calendar.
#[derive(Debug, Clone, PartialEq)]
pub struct InCalendar {
    /// The organiser's page it leads to.
    pub official: Option<String>,
    /// It says that this edition is sold out, closed or off.
    pub closed: bool,
    pub at: Option<Point>,
}

pub fn calendar_race(html: &str) -> InCalendar {
    let official = html.split("<a ").skip(1).filter_map(|a| a.split('>').next()).find(|a| a.contains("data-out=\"website\"")).and_then(|a| Some(a.split("href=\"").nth(1)?.split('"').next()?.replace("&amp;", "&")));
    InCalendar { official, closed: html.contains("race-status-banner-"), at: data(html).find_map(|event| point(&event)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PRAHA: Point = Point { lat: 50.088, lon: 14.4208 };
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
        pages(&[(ORG, page("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!")), (FORM, page("Přihláška na závod 2027, půlmaraton: vyplňte jméno"))])
    }

    fn check(draft: &Draft, pages: &HashMap<String, Read>) -> Result<Race, Vec<String>> {
        draft.check(pages, &Distance::ALL, PRAHA, 1000, day("2027-01-02"))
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
        assert_eq!(race.pages[ORG].closed.len(), 1);
        named.not_about_it = vec!["ffffff".into()];
        assert!(check(&named, &pages).is_err());
    }

    #[test]
    fn a_quote_must_stand_on_the_page_and_say_it() {
        let open = |quote: &str| Draft { open: vec![DraftOpen { distance: Distance::Half, quote: quote.into() }], ..draft() };
        // Made up, about nothing, too short.
        for bad in [open("Registrace na půlmaraton je otevřena"), open("15. května 2027 Půlmaraton"), open("Půl")] {
            assert!(check(&bad, &open_pages()).is_err(), "{bad:?}");
        }
        // It stands there, and says the opposite.
        for no in ["Registrace na půlmaraton není otevřena", "Registration for the half marathon isn't open to everybody", "Anmeldung zum Halbmarathon nicht möglich", "Регистрация на полумарафон не открыта",
            "Entries are open to members of the club only", "Die Anmeldung ist nur noch mit einem gültigen Gutscheincode möglich", "Registrace je možná pouze s registračním kódem", "Přeregistrace je možná do 7 dnů před závodem",
            "Melde dich so schnell wie möglich an"] {
            let pages = pages(&[(ORG, page(&format!("15. května 2027\n{no}"))), (FORM, page("Přihláška"))]);
            let ids = closed(no).into_iter().map(|c| c.id).collect();
            assert!(check(&Draft { not_about_it: ids, ..open(no) }, &pages).is_err(), "{no}");
        }
        let form = check(&open("Přihláška na závod"), &open_pages()).unwrap();
        assert_eq!(form.open[0].page, FORM);
        let calendar = Draft { page: "https://running.life/en/event/x".into(), ..draft() };
        assert!(check(&calendar, &open_pages()).is_err());
    }

    #[test]
    fn a_form_that_cant_be_read_needs_more_than_a_button() {
        let button = Draft { open: vec![DraftOpen { distance: Distance::Half, quote: "Půlmaraton Registrovat".into() }], ..draft() };
        let with = |form: Read| pages(&[(ORG, page("15. května 2027 Půlmaraton: registrovat\nPůlmaraton 21,1 km: registrace otevřena")), (FORM, form)]);
        assert!(check(&button, &with(page("Přihláška: 10 km, půlmaraton"))).is_ok());
        for (form, kept) in [(Read::Silent("JavaScript".into()), 1), (Read::Page(Page { text: "Loading…".into(), ..Page::default() }), 1), (page("Registrace 2027, 21. 1.: přihlaste se k účtu. Deutsch, Polski, social media"), 2)] {
            assert!(check(&button, &with(form.clone())).is_err(), "{form:?}");
            let race = check(&draft(), &with(form.clone())).unwrap();
            assert_eq!((race.pages.len(), race.form.is_some()), (kept, kept == 1), "{form:?}");
        }
        // The same page, and a login: "Register" stays there for ever.
        let same = Draft { entry_page: ORG.into(), ..button.clone() };
        assert!(check(&same, &with(Read::Gone)).is_err());
        let Read::Page(login) = page("Přihláška: 10 km, půlmaraton") else { panic!() };
        assert!(check(&button, &with(Read::Page(Page { login: true, ..login }))).is_err());
        assert!(check(&draft(), &with(Read::Gone)).is_err(), "the form is gone");
        // The name of the race offers nothing, and a half marathon is no marathon.
        let named = Draft { name: "Pražský půlmaraton".into(), ..button.clone() };
        assert!(check(&named, &with(page("Pražský půlmaraton: přihláška"))).is_err() && check(&named, &with(page("Pražský půlmaraton: přihláška na 21 km"))).is_ok());
        for (text, all) in [("half marathon 10 km", &[Distance::Ten, Distance::Half][..]), ("pulmaraton maraton", &[Distance::Half, Distance::Marathon]), ("42 195 m", &[Distance::Marathon]), ("полумарафон", &[Distance::Half]), ("ημιμαραθωνιος", &[Distance::Half]), ("110 km", &[])] {
            assert_eq!(Distance::ALL.into_iter().filter(|d| d.named(text)).collect::<Vec<_>>(), all, "{text}");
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
        let stale = pages(&[(ORG, page("15. května 2027")), (FORM, page("Registrace na půlmaraton spuštěna\n© 2019–2027 Běhy"))]);
        let old = Draft { open: vec![DraftOpen { distance: Distance::Half, quote: "Registrace na půlmaraton spuštěna".into() }], ..draft() };
        assert!(check(&old, &stale).unwrap_err()[0].contains("2027"));
        for (text, named) in [
            ("15 5 2027", true), ("15 05 2027", true), ("2027 05 15 t 08 00", true), ("14 15 kvetna 2027", true), ("may 15 th 2027", true), ("20270515", true), ("2027 年 5 月 15 日", true),
            ("15 5 2026", false), ("2027", false), ("rocnik 2027 21 km", false), ("15 10 2027", false), ("15 rijna 2027", false), ("15 maraton 2027", false), ("zaterdag 15 mei 2027", true),
        ] {
            assert_eq!(names_day(text, day("2027-05-15")), named, "{text}");
        }
        let may = |d: u32| NaiveDate::from_ymd_opt(2027, 5, d).unwrap();
        assert!(names_day("5 5 2027", may(5)) && !names_day("5 10 2027", may(5)));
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
        // One page doesn't answer, the other one says it.
        for closed in ["Půlmaraton 21,1 km: Registrace otevřena!\nVyprodáno", "Půlmaraton 21,1 km"] {
            now.insert(ORG.into(), page(&format!("15. května 2027\n{closed}")));
            assert_eq!(again(&now), (Check::Closed, 0), "{closed}");
        }
    }

    #[test]
    fn a_page_that_is_no_longer_about_it_counts_as_closed() {
        let at = |at: &str, text: &str| match page(text) { Read::Page(p) => Read::Page(Page { at: at.into(), ..p }), read => read };
        let org = "15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!";
        let form = "Přihláška na 15. 5. 2027: 10 km, půlmaraton";
        let race = check(&draft(), &pages(&[(ORG, at("a", org)), (FORM, at("b", form))])).unwrap();
        for (now_at, text, found) in [
            ("b", form, Check::Open),
            ("list", form, Check::Closed),
            ("b", "Přihláška na 15. 9. 2027: 10 km, půlmaraton", Check::Closed),
            ("b", "Přihláška na 15. 5. 2027: 10 km", Check::Closed),
        ] {
            assert_eq!(race.clone().check(&pages(&[(ORG, at("a", org)), (FORM, at(now_at, text))]), 2000), found, "{now_at} {text}");
        }
        // The form said nothing when the race was saved.
        let silent = |form: Read| pages(&[(ORG, page(org)), (FORM, form)]);
        let race = check(&draft(), &silent(Read::Silent(String::new()))).unwrap();
        for (form, found) in [(Read::Silent(String::new()), Check::Open), (page("Přihláška"), Check::Open), (page("Registrace je uzavřena"), Check::Closed), (Read::Gone, Check::Closed)] {
            assert_eq!(race.clone().check(&silent(form.clone()), 2000), found, "{form:?}");
        }
    }

    #[test]
    fn a_sold_out_race_comes_back_only_by_new_words() {
        let org = |more: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{more}"))), (FORM, page("Přihláška"))]);
        let mut old = check(&draft(), &org("")).unwrap();
        assert_eq!(old.check(&org("Novinky: půlmaraton je vyprodán"), 2000), Check::Closed);
        assert_eq!(old.shut.len(), 1);
        // The news moved on, the old words stay.
        assert!(!check(&draft(), &org("")).unwrap().back(&old));
        let quote = |quote: &str| check(&Draft { open: vec![DraftOpen { distance: Distance::Half, quote: quote.into() }], ..draft() }, &org(&format!("{quote}\nDalší informace"))).unwrap();
        assert!(!quote("21,1 km: Registrace otevřena!").back(&old));
        assert!(quote("Uvolnili jsme 50 volných míst pro půlmaraton").back(&old) && quote("Registrace je znovu otevřena").back(&old));
        // They were about something else, as the agent says now.
        let about = Draft { not_about_it: old.shut.clone(), ..draft() };
        assert!(check(&about, &org("Novinky: půlmaraton je vyprodán")).unwrap().back(&old));
        // Without any: a page was gone for a while.
        old.shut.clear();
        assert!(check(&draft(), &org("")).unwrap().back(&old));
    }

    #[test]
    fn a_day_in_the_quote_must_be_known() {
        let today = day("2027-01-02");
        for (quote, race, until, ok) in [
            ("Registrace otevřena od 1. března 2027", "2027-05-15", None, false),
            ("Entries open 1 March 2027", "2027-05-15", None, false),
            ("Entries are open: race on May 15th, 2027", "2027-05-15", None, true),
            ("Anmeldung bis inkl. 12.9. möglich", "2027-09-26", None, false),
            ("Anmeldung bis inkl. 12.9. möglich", "2027-09-26", Some("2027-09-12"), true),
            ("Registrace přes web je možná do 31.3.2027 (nižší startovné)", "2027-05-15", Some("2027-03-31"), true),
            ("Registrace otevřena od 1. 10.", "2027-05-15", None, true),
            ("Registrace otevřena do 15. 12.", "2027-05-15", None, false),
            ("Půlmaraton 21.1 km, 1/2 marathon: registrace otevřena", "2027-05-15", None, true),
            ("Open until 2027-04-30", "2027-05-15", None, false),
            ("Przyjmujemy zapisy do 5 listopada 2027, otwarte", "2027-11-20", Some("2027-11-05"), true),
        ] {
            let text = format!("{}\n{quote}", day(race).format("%-d. %-m. %Y"));
            let draft = Draft { date: day(race), entries_until: until.map(day), open: vec![DraftOpen { distance: Distance::Half, quote: quote.into() }], ..draft() };
            let found = draft.check(&pages(&[(ORG, page(&text)), (FORM, page("Přihláška: půlmaraton"))]), &Distance::ALL, PRAHA, 1000, today);
            assert_eq!(found.is_ok(), ok, "{quote}: {found:?}");
        }
    }

    #[test]
    fn what_a_browser_hides_proves_nothing() {
        let read = |html: &str| Read::Page(crate::page::read(&format!("<p>15. května 2027</p>{html}<p>{LONG}</p>")));
        let shows = "<div class=\"banner\">Půlmaraton 21,1 km: Registrace otevřena</div><div class=\"banner hidden\">Vážení závodníci, děkujeme za váš velký zájem o náš závod, kapacita je naplněna</div>";
        let now = |html: &str| pages(&[(ORG, read(html)), (FORM, page("Přihláška"))]);
        let known = Draft { not_about_it: closed(&read(shows).page().unwrap().text).into_iter().map(|c| c.id).collect(), ..draft() };
        let race = check(&known, &now(shows)).unwrap();
        assert_eq!(race.clone().check(&now(shows), 2000), Check::Open);
        // The organiser shows the other one.
        assert_eq!(race.clone().check(&now(&shows.replace("banner hidden", "banner")), 2000), Check::Closed);
        assert_eq!(race.clone().check(&now(&shows.replacen("banner", "banner hidden", 1)), 2000), Check::Closed);
        assert!(check(&known, &now(&shows.replacen("banner", "banner hidden", 1))).is_err());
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
        both.open.push(DraftOpen { distance: Distance::Ten, quote: "10 km: registrace otevřena".into() });
        let text = |ten: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{ten}"))), (FORM, page("Přihláška"))]);
        let mut race = check(&both, &text("10 km: registrace otevřena")).unwrap();
        assert_eq!(race.distances(), [Distance::Ten, Distance::Half]);
        assert_eq!(race.check(&text("10 km: už jen na místě"), 2000), Check::Open);
        assert_eq!(race.distances(), [Distance::Half]);
        // Only the wanted ones are kept.
        assert!(both.check(&text("10 km: registrace otevřena"), &[Distance::Marathon], PRAHA, 1000, day("2027-01-02")).is_err());
    }

    #[test]
    fn a_race_says_how_far_it_is() {
        let race = Race { at: Point { lat: 50.1861, lon: 15.0417 }, ..check(&draft(), &open_pages()).unwrap() };
        assert_eq!((race.place_line(PRAHA), race.place_line(race.at)), ("Nymburk, Czechia · 46 км".into(), "Nymburk, Czechia".into()));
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
        // One found sold out stays as well.
        races.push(Race { name: "Plný běh".into(), page: "https://plny.cz".into(), checked: 0, shut: vec!["1ab757".into()], said_open: BTreeSet::new(), date: day("2027-08-01"), ..race.clone() });
        for i in 0..MAX_RACES - 1 {
            add(&mut races, Race { name: format!("Běh {i}"), page: format!("https://beh{i}.cz"), date: day("2027-09-01"), ..race.clone() });
        }
        assert!(races.len() == MAX_RACES + 1 && races.iter().all(|r| r.checked > 0 || r.name == "Plný běh"));
    }

    #[test]
    fn closed_words_of_many_languages_are_found() {
        for text in [
            "Startplätze: AUSVERKAUFT", "Anmeldung geschlossen", "Les dossards sont épuisés", "Semi-marathon : COMPLET", "Kapacita závodu byla vyčerpána", "Na této akci není dostupný žádný závod", "Registration for 2027 is not open", "No hay plazas", "Volzet", "¡Dorsales agotados!", "Iscrizioni chiuse", "Inscrições esgotadas", "Uitverkocht", "Brak miejsc", "Betelt a létszám", "Slutsålt",
            "Udsolgt", "Utsolgt", "Loppuunmyyty", "Мест нет", "Регистрация закрыта", "Лист ожидания", "Місць немає", "thesold-out marathon", "Kapacita je naplněna", "Registrácia uzavretá", "完売しました", "已售罄",
            "Registration for the Prague half marathon 2027 is now closed.", "We can no longer accept entries", "The application window for the 2027 marathon is closed", "Entries\nClosed", "Closed: online registration", "Registrace na závod 10 km je od 1. 3. uzavřena", "Přihlásit se již není možné", "Die Online-Anmeldung für den Halbmarathon ist seit 1. März geschlossen", "Les inscriptions au 10 km sont désormais closes",
            "Las inscripciones para la media maratón están cerradas", "Le iscrizioni alla maratona sono ormai chiuse", "Zapisy na półmaraton zostały zamknięte", "Регистрация на полумарафон уже закрыта", "Реєстрацію на 10 км завершено", "Half Marathon: FULL",
            "All places for the 10 km are gone", "The bibs have all been allocated", "Meldeschluss erreicht", "Alle Startplätze sind vergeben", "Všechna místa jsou obsazena", "Registrace dosud neotevřena", "Cupo completo", "Все места проданы", "Inscriptions : épreuve reportée",
        ] {
            assert_eq!(closed(text).len(), 1, "{text}");
        }
        for text in ["Registrace otevřena", "Jetzt anmelden", "Inscriptions ouvertes", "Открыта регистрация", "Register now: 118 remaining places", "Die Strecke ist flach"] {
            assert_eq!(closed(text), [], "{text}");
            assert!(about_entries(&fold(text)) || text.starts_with("Die"), "{text}");
        }
        for text in ["Roads closed from 9:00\nRegistration open", "Registration closes on 10 March", "Ukončení registrace: 10. 3. 2027", "Конец регистрации 10 марта", "Full marathon: register now", "The currency can no longer be changed during the booking", "Reporter_new_2026.png"] {
            assert_eq!(closed(text), [], "{text}");
        }
        // Each place has to be explained, and this year's is another one than last year's.
        let ids = |text: &str| closed(text).into_iter().map(|c| c.id).collect::<Vec<_>>();
        let twice = ids("Marathon: this event is full\nHalf marathon: register\nMarathon: this event is full");
        assert!(twice.len() == 2 && twice[0] != twice[1], "{twice:?}");
        assert_ne!(ids("Prague 2026 is sold out"), ids("Prague 2027 is sold out"));
        // Rows that differ only farther away are told apart by that, in whatever order they stand.
        let row = |name: &str| format!("{name}, start at the stadium by the river in the morning, price with a shirt: sold out. More about it on its page");
        let (two, one) = (ids(&format!("{}\n{}", row("Kids run"), row("Half marathon"))), ids(&row("Half marathon")));
        assert!(two.iter().all(|id| !id.contains('-')) && two[0] != two[1] && one.len() == 1, "{two:?} {one:?}");
        assert_eq!(ids("Sold out, 12 on the waiting list"), ids("Sold out, 15 on the waiting list"));
        assert_eq!((ids("Only 100 places left!").len(), ids("Only 0 places left!").len()), (0, 1));
    }

    #[test]
    fn the_calendar_gives_what_it_doesnt_mark() {
        assert_eq!(calendar_url(Distance::Half, "Czechia", Some("stredocesky-kraj"), 1).unwrap(), "https://running.life/half-marathons/czechia/stredocesky-kraj");
        assert_eq!(calendar_url(Distance::Marathon, "United Kingdom", None, 2).unwrap(), "https://running.life/marathon-calendar/united-kingdom?page=2");
        assert_eq!((calendar_url(Distance::Ten, "../map", None, 1).as_deref(), calendar_url(Distance::Ten, "Чехия", None, 1), calendar_url(Distance::Ten, "czechia", Some(""), 1)), (Some("https://running.life/10k-races/map"), None, None));
        let item = |slug: &str| serde_json::json!({ "@type": "ListItem", "item": { "name": slug.to_uppercase(), "url": format!("{CALENDAR}/en/event/{slug}"), "startDate": "2027-05-15", "endDate": "2027-05-16", "location": { "address": { "addressLocality": "Praha", "addressRegion": "Praha", "addressCountry": "Czechia" }, "geo": { "latitude": 50.1, "longitude": 14.4 } } } });
        let row = |slug: &str, label: &str| format!("<div data-race-url=\"{CALENDAR}/en/event/{slug}\"><a class=\"label-distance\">10 km</a> <a class=\"label-distance\">Half Marathon</a>{label}</div>");
        let data = serde_json::json!({ "@type": "ItemList", "itemListElement": [item("a"), item("b"), item("c")] });
        let html = format!("<head><script type=\"application/ld+json\">{data}</script></head><body>{}{}{}</body>", row("a", ""), row("b", "<a class=\"label-status label-status-sold-out\">Sold out</a>"), row("c", ""));
        let (races, left_out) = calendar(&html);
        assert_eq!((races.iter().map(|r| r.name.as_str()).collect::<Vec<_>>(), left_out), (vec!["A", "C"], 1));
        assert_eq!((races[0].place.as_str(), races[0].distances.clone(), races[0].last_day.as_deref()), ("Praha, Czechia", vec!["10 km".to_string(), "Half Marathon".into()], Some("2027-05-16")));
        assert_eq!(races[0].at, Some(Point { lat: 50.1, lon: 14.4 }));
        // The page of a country leads to its regions, twice, and to the next pages.
        let region = |slug: &str, name: &str, n: &str| format!("<a href=\"{CALENDAR}/10k-races/czechia/{slug}\" data-calendar-url=\"/x\" class=\"rl-region-link\"> <span>{name}</span> <!--[if BLOCK]><![endif]-->{n}<!--[if ENDBLOCK]><![endif]--></a>");
        let count = |n: u32| format!("<span class=\"rl-region-count\"> {n} </span>");
        let grid = format!("{}{}{}", region("hlavni-mesto-praha", "Praha", &count(41)), region("plzensky-kraj", "Plzeňský kraj", &count(22)), region("empty", "Ličko-senjska", ""));
        let html = format!("<a href=\"/x\">Menu</a>{grid}{grid}<a href=\"{CALENDAR}/10k-races/czechia?page=2\">2</a><a href=\"{CALENDAR}/10k-races/czechia?page=21\">21</a>");
        assert_eq!(regions(&html), [("hlavni-mesto-praha".to_string(), "Praha".to_string(), 41), ("plzensky-kraj".into(), "Plzeňský kraj".into(), 22)]);
        assert_eq!((calendar_pages(&html), calendar_pages("<p>all of it</p>")), (21, 1));
        let page = "<a :data-out=\"x\" href=\"/no\"><a href=\"https://www.beh.cz/?a=1&amp;b=2\" data-out=\"website\">Website</a>";
        assert_eq!(calendar_race(page), InCalendar { official: Some("https://www.beh.cz/?a=1&b=2".into()), closed: false, at: None });
        let event = item("a")["item"].to_string();
        let sold_out = calendar_race(&format!("<script type=\"application/ld+json\">{event}</script><div class=\"race-status-banner race-status-banner-sold-out\">"));
        assert!(sold_out.closed && sold_out.at == Some(Point { lat: 50.1, lon: 14.4 }));
    }
}
