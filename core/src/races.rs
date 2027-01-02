//! Races one can still enter: the 10 km runs, half marathons and marathons that the coach of Sport
//! finds (`crate::coach`). **A race that is sold out must never show.**
//!
//! No calendar and no single page can be trusted with that, so a race is kept only with a proof:
//! the organiser's own words that entries are open, standing on a page the app has read itself.
//! Words such as "sold out" or "waiting list" on any of its pages stand against it until the agent
//! has said of each that it is about something else (another distance, an earlier year, a price
//! step). Then the app reads the same pages again and again, without the agent: once there is one
//! such word more, or the day is gone, the race is gone too ([`Race::check`]), and one that wasn't
//! checked for a day and a half doesn't show ([`Race::shown`]). No list of words is complete, so a
//! race also goes when its pages say anything new, or no longer say something about entries and
//! distances ([`Kept::said`]); after news about entries only the agent brings it back
//! ([`Race::stale`]). What can't be known doesn't show.
//!
//! Pure: the app fetches the pages (`backend/src/web.rs`) and keeps the races (`backend/src/coach.rs`).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::ops::Range;
use std::sync::OnceLock;

use chrono::{Datelike, Duration, Months, NaiveDate};
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::{json, Value};

use crate::clock::{Ts, MIN};
use crate::geo::{self, Point};
use crate::i18n::tr;
use crate::page::{fold, Folded, Page, CHOICE, HIDDEN, OFF, SHOWN};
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

impl Distance {
    /// An option of a form that names it, or has its number: "Jesenická 10".
    fn may_be(self, folded: &str) -> bool {
        let number = ["10", "21", "42"][self as usize];
        self.named(folded) || folded.split(' ').any(|w| w == number) && folded.split(' ').any(|w| w.chars().filter(|c| c.is_alphabetic()).count() > 3)
    }
}

/// A piece of HTML names one of the distances.
pub fn names_a_distance(html: &str) -> bool {
    names(&fold(html))
}

fn names(folded: &str) -> bool {
    Distance::ALL.iter().any(|d| d.named(folded))
}

// ---- words ----

/// Words that say nobody can enter, or not everybody, or not yet. Seen on the sites of races, or
/// what their languages say; compared without accents and signs ([`fold`]). Parts of words on
/// purpose: endings differ, and pages glue words together. One with a space after it is whole.
const CLOSED: [&str; 29] = [
    "sold out|soldout|out of stock|fully booked|fully subscribed|oversubscribed|now full|is full|are full|race full|event full|marathon full|km full|k full|registration full|entries full|no more places|unavailable|not accepting|no more spots|no more tickets|no more bibs|no more entries|no longer available|no longer possible|no longer accept|no longer being|no longer taking|no longer open|no remaining|not available|has been reached|limit reached|capacity reached|reached capacity|reached its|reached the limit|reached the maximum|at capacity|full capacity|marathon closed|km closed|k closed|no entries available|no tickets available|none available|been sold|tickets sold|sales ended|sales have ended|sales closed|deadline has passed|not take place|not be held|called off|we re full|all taken|all places taken|now taken|any more entries|any further entries|no further entries|no places|no spots|no slots|no spaces|no longer register|no longer on sale|ticket sales have|sales have now|deadline was|registration starts|registration begins|entries go live|not yet available|not yet on sale|on sale soon|on sale from|registration tbc|register your interest|random draw|guaranteed entr|invitation only|access code|spots are taken|places are taken|slots are taken|been snapped|been booked|has filled|registration is over|is now over|has expired|been disabled|been stopped|have gone|fully allocated|off sale|standby list|not opened|hasn't opened|has not started|come to an end|now complete|is inactive|by draw|members only|charity partners|travel partners|enter your code",
    "waiting list|waitlist|wait list|reserve list|ballot|lottery|has been drawn|charity places|charity entries|registration code|with code|resale|cancelled|canceled|postponed",
    "not yet open|not open yet|is not open|are not open|isn't open|aren't open|opens on|opens in|open on|opens soon|open soon|opening soon|coming soon|registration opens|will open|in preparation|put on hold|is on hold|are on hold",
    "vyprodán|naplněn|vyčerpán|už se přihlásit|už se registrovat|již se přihlásit|již se registrovat|kapacita je pln|není dostupný žádný|žádný dostupný|nedostupn|zaplněn|žádné volné|bez volných|ukončeno|uzavřeno|obsazeno|plně obsazen|kapacita obsazen|nejsou volná míst|žádná volná míst|čekací listin|náhradníc|losování|zrušen|nekoná|neuskuteční|je odložen|byl odložen|odložen na|s kódem|není spuštěn|není otevřen|neotevřen|nespuštěn|nezahájen|neprobíh|registrace bude|registrace začne|registrace se připravuje|stop stav|stopstav|máme plno|jsme plní|konec registr|uzávěrka přihlášek byla|nemůžeme přijmout|nepřijmeme|náhradník|registraci spust|registraci spoušt|registraci otev|registrace se ote|registrace se spust|registrace budou|registrace začín|spuštění registr|zahájení registr|otevření registr|registrace již brzy|registrace brzy|los rozhodne|rozhodne los|rozebran|listina je uzav|listina je pln|prodej startovného|už nejde|již proběhla|již uplynul|už uplynul|lhůta pro registr|lhůta uplynul|už nemáme|do pořadník|v pořadník|se losuj|byla zastaven|registrace nezačal|registrace ještě|pouze pro zvané|jen pro zvané|jen pro členy|pouze pro členy",
    "vypredan|obsadené|neuskutoční|čakac|registrácia sa pripravuje|registrácia bude|registrácia sa otvor|registrácia sa spust|registráciu spúšť|registráciu otvor|spustenie registr|otvorenie registr|začiatok registr|registrácia čoskoro|koniec registr|uzávierka prihlášok bola|štartové čísla sú rozobr|nemôžeme prijať|sú plné|je plný|už nedá|poradovník|ešte nie je|zatiaľ nie je|žreb|len pre členov|len na pozvánk|prihlásenie uplynul",
    "ausverkauft|ausgebucht|ausgeschöpft|vergriffen|keine startplätze|keine startnummern|keine plätze|keine freien|nicht verfügbar|warteliste|nachrück|limit erreicht|limit ist|teilnehmerlimit|startplatzbörse|verlosung|losverfahren|auslosung|abgesagt|fällt aus|nicht statt|verschoben|keine anmeldung|anmeldung nicht möglich|derzeit nicht möglich|anmeldung startet|anmeldung öffnet|anmeldestart|starterfeld ist|starterfeld voll|wir sind voll|lauf ist voll|startliste ist voll|sind vergeben|keine weiteren anmeldungen|keine weiteren meldungen|keine tickets|nicht mehr anmelden|nicht mehr angenommen|anmeldung ist leider nicht|meldeschluss war|noch nicht geöffnet|noch nicht freigesch|anmeldung beginnt|anmeldebeginn|start der anmeldung|anmeldung folgt|anmeldung demnächst|anmeldung in kürze|online meldung ist|wird freigeschaltet|ausgelost|sind weg|sind verkauft|plätze weg|onlinemeldung ist|wir komplett|feld ist komplett|ersatzliste|meldestopp|gestoppt|pausiert|inaktiv|alles weg|voll belegt|kapazität erschöpft|leider keine mehr|verlost|das los |nur auf einladung|nur für vereins|nur für mitglied|nur mit code|zugangscode|nur noch über|nur noch charity|anmeldezeitraum ist|teilnehmerfeld ist|feld ist voll",
    "est complet|sont complet|course complète|épreuve complète|affiche complet|marathon complet|plus de dossard|plus de place|plus aucun|aucun dossard|aucune place|indisponib|épuisé|liste d'attente|tirage au sort|seconde chance|annulé|aura pas lieu|reporté |reportée |reportés |reportées |ouverture des inscriptions|quota atteint|quota de dossards|trouvé preneur|sont partis|affichons complet|sommes complets|fait le plein|n'est plus possible|ne pouvez plus|inscription est close|ont pris fin|fin des inscriptions|date limite était|inscriptions ouvriront|ouvrira|inscriptions bientôt|inscriptions prochainement|pas encore ouvert|débuteront|inscriptions à venir|dossards solidaires|ont été vendu|ont été attribu|sont réservé|stoppée|n'acceptons plus|inscription impossible|guichets fermés|place restante|liste complémentaire|inscriptions non ouv|le plein est fait|victime de son|est pleine|plus un seul|billetterie ferm|billetterie clos|ventes termin|vente est termin|sur invitation|réservé aux|réservée aux|avec un code",
    "agotad|agotar los|no quedan|no hay plazas|no hay dorsales|sin plazas|sin dorsales|no disponib|lista de espera|completo el cupo|plazas completas|sorteo|cancelad|aplazad|apertura de inscripciones|completado el cupo|cupo completado|inscripciones completas|vendido todos|cartel de completo|agotaron|no se admiten|cerraron las inscr|cierre de inscr|fuera de plazo|plazo ha finaliz|plazo ha termin|se abrirán|inscripciones a partir|próximamente|aún no están|todavía no se han|apertura inscr|abrimos inscr|dorsales solidarios|carrera completa|no se aceptan|plazo cerrado|inscripciones concl|todo vendido|lista de reserva|ha concluido|estamos complet|lleno total|venta finaliz|inscripciones desactiv|fin de las inscr|prueba completa|solo con invit|solo para socios|solo con código",
    "esaurit|nessun pettorale|nessun posto|non disponib|lista d'attesa|lista di attesa|sorteggio|annullat|rinviat|apertura iscrizioni|iscrizioni al completo|siamo al completo|gara al completo|non ci sono più|chiusura anticipata|stop alle iscr|stop iscr|non si accettano|chiuso le iscr|è scaduto|apriranno|apertura delle iscr|non ancora aperte|non sono ancora|prossimamente|pettorali solidali|hanno chiuso|polverizzat|iscrizioni scad|iscrizioni blocc|lista di riserva|iscrizioni in apert|iscrizioni superat|evento al compl|fine iscriz|solo su invito|gara a invito|solo con codice",
    "esgotad|sem vagas|indisponív|adiad|prova lotada|já não há|não há mais|já terminaram|prazo de inscrição terminou|inscrições abrem|inscrições abrirão|abertura das inscr|inscrições brevemente|ainda não estão|em breve|encerraram|encerrámos|lotado|não aceitamos|inscrições conclu|expirado|foram vendidos|fim das inscr|fora de prazo|estamos cheios|sorteio de|apenas por convite|só para sócios",
    "uitverkocht|volgeboekt|volzet|is vol |zit vol |niet beschikbaar|geen startbewij|wachtlijst|reservelij|loting|afgelast|zitten vol|limiet bereikt|zijn vergeven|zijn verkocht|zijn bezet|geen plekken|geen plaatsen|inschrijving opent|inschrijving start|nog niet geopend|binnenkort|zijn uitgegeven|nummers zijn op|geen startplekken|is verlopen|is verstreken|inschrijving verlop|is gesloten|is gestopt|worden verloot|is voorbij|niet meer worden|veld is compleet|stopgezet|inschrijfstop|zijn weg|alleen op uitnod|alleen voor leden|alleen met een code",
    "wyczerpan|lista rezerwowa|listę rezerwow|liście rezerwow|lista oczekujących|brak miejsc|brak wolnych|nie ma miejsc|limit miejsc został|limit uczestników został|wyprzedan|koniec zapisów|losowani|odwołan|nie odbędzie|zapisy ruszą|zapisy wystartują|start zapisów|mamy komplet|komplet uczestn|komplet zawodn|lista startowa jest pełn|lista pełna|osiągnięto limit|pakiety startowe zostały sprzed|brak pakiet|nie ma już|zakończono zapis|nie przyjmujemy już|nie jest już możliw|dobiegły końca|termin zapisów min|zapisy startują|rejestracja rusz|rozpocznie się|rozpoczną się|otwarcie zapis|uruchomienie zapis|zapisy wkrótce|nie zostały jeszcze|jeszcze nie jest|rejestracja startuje|zapisy zakończono|rozeszły|nie są już|termin zgłoszeń upł|nieaktywn|zapisy wyłącz|zawieszon|wypełnion|startowe rozdan|zgłoszenia zamkn|nie ruszyły|tylko na listę|tylko dla zapro|tylko z kodem|wyłącznie dla|tylko pakiety char",
    "betelt|megtelt|nincs szabad|várólista|létszámot|elkelt|telt ház|sorsolás|elmarad|elfogytak|elfogyott|teltház|létszámlimit|nincs több|már nem lehet|volt nevez|nevezés indul|hamarosan|még nem indult|még nem nyílt|nevezés megnyit|nevezés zár|további nevez|felfüggeszt|megszűnt|nevezési stop|kisorsol|csak meghív|csak egyes",
    "epuizat|nu mai sunt|listă de așteptare|anulat|nu mai avem|au fost ocupate|s au ocupat|cursa este completă|nu mai acceptăm|nu te mai poți|nu se mai fac|a expirat|au luat sfârșit|înscrierile se deschid|înscrierile se vor|înscrierile încep|înscrieri în curând|nu sunt deschise|nu s au deschis|deschiderea înscr|s au terminat|listă de rezerv|tragere la sor|s au vândut|sunt oprit|doar pe baz|doar pentru memb",
    "slutsål|fullboka|fullteckna|inga platser|kölista|väntelista|lottning|inställt|loppet är full|platserna är slut|platser är slut|platser är bokade|platser är sålda|startfältet är|anmälningstiden har|anmälningsdag har|anmälningsdag var|inte att anmäla|inte emot fler|anmälan öppnar|inte öppen|inte öppnat|öppnar anmälan|slut på platser|är fyllda|fullsatt|reservlista|ställ dig i kö|lottas ut|försäljningen är|det fullt|endast för medlem|endast inbjud",
    "udsolgt|ingen ledige|venteliste|lodtrækning|aflyst|ikke flere|pladser er optag|ingen pladser|løbet er fyldt|er solgt|tilmeldingen er slut|fristen er udløb|fristen er overskr|tilmeldingen åbner|tilmelding åbner|ikke åben|åbnes for|fuldt booket|fuldtegn|salget er|kun for medlem|kun for inviter",
    "utsolgt|fulltegn|ingen plasser|avlyst|løpet er full|plassene er tatt|plasser er opptatt|fristen har gått|fristen er utløpt|fristen var|påmeldingen åpner|påmelding åpner|ikke åpnet|ikke åpen|feltet er fullt|trekning|påmeldingen er over",
    "loppuunmyy|täynnä|jonotuslista|peruttu|peruutettu|loppuunvarattu|on täyttynyt|ovat täyttyneet|paikat loppu|paikat ovat loppu|paikat on varattu|paikat on myyty|ei vapaita|ei paikkoja|päättyi|ei ole enää|et voi enää|ilmoittautuminen avautuu|ilmoittautuminen aukeaa|ilmoittautuminen alkaa|ilmoittautuminen avataan|ei ole vielä|on kiinni|umpeutun|emme ota|odotuslista|varasija|arvotaan|lipunmyynti on|vain kutsutui|vain jäsen",
    "välja müüdud|izpārdot|išparduot",
    "razprodan|rasprodan|lista čekanja|listu čekanja|čakalna lista|popunjen|zapolnjen|zaseden|otkazan|ni več |niso več|rok za prijavo je potekel|ne sprejemamo več|prijave se odpr|prijave bodo|odprtje prijav|prijave kmalu|še niso odprt|začetek prijav|nema više|prijave su završ|rok za prijave je ist|više nisu moguć|više nije moguć|ne primamo više|prijave se otvar|prijave će|prijave kreću|otvaranje prijava|prijave uskoro|još nisu otvor|početak prijava|startnine so po|so prodane|so oddane|čakalni sez|so se zaklj|konec prijav|prijave so konč|prijave so potek|je poln|su podijeljeni|su prodane|prijave su got|kraj prijava|je puna|puni smo|izvlačenje|samo za povab|samo za član|samo za pozvan",
    "εξαντλ|συμπληρώθηκ|λίστα αναμονής|ακυρώθηκε|έχει συμπληρωθεί|δεν υπάρχουν|έχουν ολοκληρωθεί|έχουν λήξει|τερματίστηκαν|λήξη εγγραφ|δεν γίνονται δεκτ|θα ανοίξουν|έναρξη εγγραφ|δεν έχουν ανοίξει|εγγραφές σύντομα|πλήρες|τέλος εγγραφ|δεν δεχόμαστε|κλήρωση|έχει παρέλθει|μόνο με πρόσ",
    "tükendi|kontenjan dol|bekleme listesi|dolmuştur|doldu|tükenmiş|yer kalma|kapatıl|tamamlan|kayıt süresi|tarihi geçmiş|alınmamakta|artık kayıt|açılacak|açılıyor|başlıyor|henüz açılm|kayıt başlang|yedek liste|satışlar kapan|satış sona|sadece davet|sadece üye",
    "распродан|недоступ|солд аут|солдаут|слотов нет|слотов больше нет|нет слотов|билетов нет|мест нет|мест больше нет|нет мест|нет свободных мест|лист ожидания|лимит участников|лимит исчерпан|лотере|жеребьёвк|отменён|перенесён|отложен|не состоится|регистрация откроется|открытие регистрации|слоты выкупл|лимит слотов|набор участников|регистрация закончен|регистрация останов|регистрация невозмож|уже нельзя|срок регистрации ист|регистрация начн|регистрация старту|старт регистрац|начало регистрац|регистрация скоро|еще не открыт|закрылась|слоты кончил|набор закрыт|продажи закрыт|список ожидан|резервный спис|перепродаж|розыгрыш слот|забег заполн|дистанция заполн|распродал|только по приглаш|только для член|только по промокод",
    "розпродан|слотів немає|немає слотів|місць немає|немає місць|лист очікування|скасован|місць більше немає|місця зайняті|місця розібр|місця закінч|слоти розібр|слоти розкупл|слоти продан|слотів не залиш|ліміт учасн|ліміт вичерп|реєстрацію зупинен|вже не можна|реєстрація відкриється|реєстрація розпочн|реєстрація старту|старт реєстрац|відкриття реєстр|реєстрація скоро|незабаром|ще не відкрит|реєстрація неможлив|список очікув|резервний спис|жеребкув|реєстрації минув|тільки за запрош|лише для член",
    "разпродаден|списък на чакащите",
    "完売|受付終了|締め切り|締切|満員|定員に達し|抽選",
    // Called off, moved to another day, full in other words.
    "event is closed|at our limit|praskáme ve švech|omejitev števila|kommer snart|tulossa pian|in kürze|a breve |în curând|çok yakında|σύντομα |скоро |registraci připravujeme|registráciu pripravujeme|anmeldung folgen|bourse aux dossards|revente de dossard|bolsa de dorsal|cambio de titular|scambio pettoral|cessione pettoral|giełda pakiet|odsprzedaż pakiet|doorverkoop|ticketswap|salg af startnum|salg av startnum|sälj startplats|interessentenliste|jen na pozvánku|kura ile",
    "not go ahead|abandoned|call off|be no race|rescheduled|new date|has moved to|been moved to|filled up|full house|no room for|reached our|all gone|ausfallen|entfällt|nicht durchgeführt|nicht geben|absagen|neuer termin|verlegt|terminänderung|nicht aufnehmen|nebude konat|nebude konať|rušíme|museli zrušit|neproběhne|změna termínu|přesouvá|nový termín|presúva|už plný|odwołuj|przełożon|nowy termin|już pełna|ne se tiendra|pas lieu|nouvelle date|c'est plein|suspendid|suspender|no se celebrar|nueva fecha|está llena|non si terrà|non avrà luogo|annullare|è sospesa|spostat|al completo|gaat niet door|gaan niet door|helaas niet door|jaar niet door|verplaatst naar|geannuleerd|uitgesteld|helemaal vol|ställs|inställd |flyttas|är fullt|aflyse|avlyse|ikke arrangert|fyldt op|er fullt|ei järjestetä|nem rendezzük|új időpont|megteltünk|отмена забега|не проводится|отменить забег|новая дата|мы заполнены|принять не можем|nu va avea loc",
    "售罄|报名截止|報名截止|额满|額滿|名额已满|抽签|抽籤|매진|마감|대기자|אזל|ההרשמה נסגרה|نفدت|أغلق التسجيل",
];

/// Words that say it together, one of each side in a line: "Registration for the 10 km is now
/// closed". Alone the second ones are about roads, offices and lists of results.
const CLOSED_TO: [[&str; 2]; 30] = [
    ["registration|entry|entries|sign up|signup|booking|application", "closed|ended|finished|suspended|paused|shut |locked"],
    ["places|spots|slots|bibs|entries|tickets", "gone |been taken|all taken|been allocated|been filled|are filled|claimed|snapped up|been sold|are sold|all sold|are taken|run out|ran out"],
    ["registr|přihláš|přihlás|volná míst|volných míst|voľn", "není možn|nelze se|ukončena|ukončeny|ukončené|ukončen |uzavřena|uzavřeny|uzavřené|uzavřen |vypršel|uzavret|uzatvoren|skončil|pozastaven|zastavil|již není|již nejsou|již nelze|už není|už nejsou|už nelze|už nie|zavřen|nepřijím|uzavřel|ukončil|zastavil"],
    ["startovní čísl|startovních čís|startovní pol|startovní balíč|startovní míst|startovních míst", "pryč|prodan|rozdan|rozebran|kompletní|obsazen|došl|vydán|vyčerp"],
    ["míst|kapacit|limit", "obsazen|došl|naplněn|plná |plný |plné |jsou pln"],
    ["marat|halb|km|závod|registr", "geschlossen |plno "],
    ["anmeldung|meldeportal|meldeschluss|meldefrist|startpl|plätze|registrierung|kontingent", "belegt|erschöpft|besetzt|geschlossen|beendet|nicht mehr möglich|nicht mehr verfügbar|abgelaufen|vorbei|vergeben|erreicht|deaktiviert"],
    ["inscription|dossard|places", "prises |closes|fermée|terminée|clôturée|suspendue|plus possible|plus disponible|vendus|attribués"],
    ["marathon|semi|km|course|épreuve|inscription|dossard", "complet |complets |complète |complètes "],
    ["inscripcion|plazas|dorsal|cupo", "cerrad|finalizad|terminad|suspendid|cubiert|completad|ocupad|acabar|acabad|agotó|vendid|asignad"],
    ["cupo|aforo|plazas|dorsales", "completo |completos |completas |lleno "],
    ["iscrizion|pettoral|posti", "chiuse|chiusa|vendut|assegnat|terminat|conclus|sospes|finit|non è più|non sono più|non accett"],
    ["inscriç|vagas|dorsais", "encerrad|fechad|terminad|suspens|preenchid|não há|acabaram"],
    ["inschrij|startbewij", "gesloten|beëindigd|niet meer|niet langer"],
    ["zapis|rejestrac|pakiet", "zakończone|zakończona|zakończyły|zamknięt|wstrzyman"],
    ["miejsc|pakiet|numer", "zajęte|skończył|rozdysponowan|wykorzystan|rozdan|zapełnion"],
    ["nevez|regisztr", "lezár|lejárt|véget ért|befejeződött|leállít"],
    ["rajtszám|hely", "elfogy|elkelt|gazdára"],
    ["startnum|plasser|plads|platser|nummerlapp|startplats", "borte|slut |tagna|optaget|opptatt|fyldt"],
    ["inschrij|startbewij|startnummers|plaatsen|plekken", "vergeven|verkocht"],
    ["înscrier", "închis|încheiat|suspendat"],
    ["anmäl|tilmeld|påmeld", "stängd|stängt|avslutad|lukket|afsluttet|stengt|avsluttet"],
    ["ilmoittautum|registreerim", "päättyn|suljett|sulkeutun|suletud|lõppenud"],
    ["reģistrāc|registracij|prijav", "slēgta|beigus|uždaryt|baigta|pasibaig|zaprt|zatvor|zaključ|završen"],
    ["εγγραφ", "έκλεισ|κλείσει|κλειστ|ολοκληρώθηκ|έληξ"],
    ["kayıt|başvur", "kapand|kapanmış|kapalı|sona erdi|sona ermiş"],
    ["регистрац|слот|заявок|реєстрац", "закрыта|закрыто|закрыты|завершен|окончен|закончил|приостановлен|прекращен|закрит|закінчил|призупинен|затворен|приключи"],
    ["мест|слот|билет|номера", "заняты|не осталось|проданы|закончились|разобран|раскуплен|выданы"],
    // "The maximum number of runners has been reached", in any language.
    ["maxim|massim|tetto|maksim|maksym|max antal|maxantal|największ|največj|μεγιστ|enimmäis|максим|limit|límit|лимит|ліміт|quota|contingent|kontingent|kapaz|kapacit|capacit|capacid|jauge|aforo|cupo|lotaç|teilnehmerzahl|höchstzahl|deltagar|deltager|deltak|létszám|indulósz", "reached|exceeded|hit |attein|dépass|alcanz|alcanç|raggiun|superat|llegado al|complet|nått|dosežen|atins|atingid|bereikt|erreicht|überschritt|dosažen|dosáhl|dosiahnu|dosiahl|osiągn|dosegn|dosegl|dosegen|nådd|nået|uppnå|saavut|ulaş|elért|elérv|достигн|исчерп|набран|досягн|вичерп|заповн|заполн"],
    // "Online entries are no longer possible".
    ["regist|entry|entries|enter |anmeld|meldung|startpl|inscri|inscre|iscri|inschrij|schrijf|melde |zapis|prihlas|nevez|prijav|tilmeld|påmeld|anmäl|ilmoit|osallist|înscri|реєстр|регистр|εγγραφ|dorsa|pettoral|vagas|plazas", "no longer|not possible|più possibil|nicht möglich|nicht mehr|noch nicht|no es posible|no es ya|non è possibile|não é possível|não existem|pas possible|niet mogelijk|niet langer|nie je možn|nie je aktívn|nije moguć|ni mogoč|ikke læng|ikke mulig|ikke leng|inte läng|inte möjlig|ei ole mahd|nu este posib|невозможн|неможлив|αδύνατ|vypnut|wyłączon|désactiv|desactiv|disattiv|deaktiv|disabled|inaktiv|inactive|nieaktywn"],
];

/// What says it only when it stands alone, in a cell, in a line or between signs: "Half marathon | full",
/// "10 km – plno", "VOLL!". Whole words.
const ALONE: &str = "full|closed|sold|ended|expired|plno|plný|plná|plné|obsazeno|uzavřeno|uzavřena|uzavřený|uzavřené|ukončena|zavřeno|zavřena|zatvorené|zatvorená|uzavreté|uzavretá|uzavretý|voll|geschlossen|beendet|besetzt|belegt|\
    komplett|komplet|pełne|pełna|pełny|brak|zamknięte|zamknięta|zamknięty|zakończone|zakończona|complet|complets|complète|complètes|fermé|fermée|fermées|clos|terminée|terminées|clôturé|clôturées|completo|\
    completos|completa|completas|cerrado|cerrada|cerradas|lleno|finalizado|finalizada|al completo|chiuso|chiusa|chiuse|chiusi|terminate|encerrado|encerrada|encerradas|fechado|esgotado|lotado|vol|gesloten|fuldt|\
    lukket|fullt|stängd|stängt|stengt|täynnä|suljettu|loppu|lezárva|lezárult|zárva|tele|închis|închise|zatvoreno|zaprto|zaprte|polno|puno|popunjeno|κλειστό|κλειστές|κλειστή|dolu|kapalı|kapandı|doldu|закрыта|закрыто|закрыт|\
    закрыты|заполнено|завершена|завершено|окончена|закрита|закрито|затворено|затворена|нет мест";

/// Those that say nothing but "sold out", and what makes a condition of them: "until all places are
/// sold out".
const SOLD_OUT: &str = "sold out|soldout|fully booked|vyprodán|vypredan|ausverkauft|ausgebucht|agotad|esaurit|esgotad|uitverkocht|volgeboekt|volzet|wyprzedan|wyczerpan|betelt|elkelt|epuizat|slutsål|udsolgt|utsolgt|loppuunmyy|välja müüdud|izpārdot|išparduot|razprodan|rasprodan|tükendi|распродан|розпродан|разпродаден|εξαντλ|完売|售罄|매진";
const IF: [&str; 29] = [
    "until", "till", "til", "when", "once", "if", "unless", "bis", "wenn", "sobald", "falls", "do", "az", "pokud", "jestli", "jakmile", "kdyz", "ked", "ak", "hasta", "fino", "ad", "tot", "als", "jesli", "gdy", "до", "если", "когда",
];

/// Words of a sentence or a button about entering a race.
const ENTRY: [&str; 9] = [
    "regist|sign up|signup|enter |entry|entries|closing date|book |bib|places|spots|slots|on sale",
    "přihlá|prihlá|zápis|volných míst|volná míst|voľných miest|účastník|startovn|štartovn",
    "anmeld|melde|meldung|nennung|nennschluss|startpl|ticket|buchen|frei|inscri|inscre|apúnt|dorsal|plazas|iscri|pettoral|posti|vagas|inschrij|schrijf|startbewij|plaatsen",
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
    "otevřen|otvoren|otevřel|otvoril|spust|zahájen|zahájil|volných míst|volná míst|voľných miest|probíhá|prebieha|běží|je možn|jsou možn|sú možn",
    "öffnet|offen|gestartet|frei |freie|freigeschaltet|freigegeben|verfügbar|möglich|plätze|läuft|ouvert|disponib|abiert|quedan|apert|abert|disponí|geopend|beschikbaar",
    "otwart|uruchomi|trwają|wolnych miejsc|ruszyły|wystartowały|megnyí|elindult|nyitva|deschis",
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
    let text = format!("{folded} ");
    words.iter().any(|w| text.contains(w.as_str()))
}

/// Where words stand in a folded text: one with a space after it is whole there, and "0 places"
/// isn't in "100 places".
fn places(text: &str, words: &[String]) -> Vec<(usize, usize)> {
    let sign = |at: usize| text.as_bytes().get(at).copied();
    let whole = |from: usize, to: usize| !(sign(from).is_some_and(|c| c.is_ascii_digit()) && from > 0 && sign(from - 1).is_some_and(|c| c.is_ascii_digit())) && sign(to).is_none_or(|c| c == b' ');
    let all = words.iter().flat_map(|w| text.match_indices(w.trim_end()).map(move |(at, found)| (at, at + found.len(), w.ends_with(' '))));
    all.filter(|(from, to, ends)| whole(*from, if *ends { *to } else { text.len() })).map(|(from, to, _)| (from, to)).collect()
}

fn about_entries(folded: &str) -> bool {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    has(folded, list(&WORDS, &ENTRY))
}

fn open_words() -> &'static [String] {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    list(&WORDS, &SAYS_OPEN)
}

fn says_open(folded: &str) -> bool {
    has(folded, open_words())
}

/// "Entries are not open", "will be open soon": a sentence that says "no" or "later" in the languages
/// of Europe, whole words. `name`: of the race, a charity run may be called so.
fn not_yet(sentence: &str, name: &str) -> bool {
    const NO: &str = "not|no|isn t|aren t|can t|won t|cannot|never|nicht|kein|keine|keinen|není|nejsou|nebyla|nebyly|nebude|nebudou|nelze|nie|ne|nije|nisu|pas|non|niet|geen|inte|ikke|ej|ei|nem|nincs|nincsenek|δεν|не|нет|нельзя|немає|ні|değil|não|nav|nera|nu este|nu sunt|nu mai|nu se|\
        aucun|aucune|nessun|nessuna|ningún|ninguna|nenhum|nenhuma|žádné|žádná|žiadne|žiadna|żadnych|ingen|inga";
    const LATER: &str = "will|soon|shortly|next week|next month|bude|budou|budú|brzy|čoskoro|příští týden|příští měsíc|wird|werden|demnächst|bald|in kürze|nächste woche|seront|sera|bientôt|prochainement|saranno|sarà|presto|estarán|estará|pronto|próximamente|estarão|em breve|będą|będzie|zostaną|zostanie|wkrótce|binnenkort|\
        snart|kommer|pian|varsti|greitai|uskoro|kmalu|va fi|vor fi|în curând|hamarosan|yakında|θα|σύντομα|скоро|будет|будут|откроется|буде|будуть|незабаром|spring|na jaře|frühjahr|printemps|primavera|wiosną|весной|навесні";
    static WORDS: [OnceLock<Vec<String>>; 2] = [const { OnceLock::new() }; 2];
    // "Entries for the race, which will be on 5 June, are open": what comes later counts only in the
    // part that says "open".
    let open = |part: &&str| says_open(&fold(part));
    let parts = || sentence.split([',', ';', '(', ')', '–', '—']);
    let one_is_open = parts().any(|part| open(&part));
    says(sentence, name, &WORDS[0], NO) || parts().filter(|part| !one_is_open || open(part)).any(|part| says(part, name, &WORDS[1], LATER))
}

/// One of the `words` stands in a text, whole and not in the `name` of the race.
fn says(text: &str, name: &str, of: &'static OnceLock<Vec<String>>, words: &str) -> bool {
    let (text, words) = (unnamed(text, name), of.get_or_init(|| words.split('|').map(|w| format!(" {} ", fold(w))).collect()));
    words.iter().any(|w| text.contains(w.as_str()))
}

/// "Only with a code", "a change is possible until then", "open until the limit is reached": a
/// sentence with a condition or about something else, or one that says [`not_yet`].
fn denies(sentence: &str, name: &str) -> bool {
    const NO: &str = "only|nur|pouze|jen|jenom|len|iba|tylko|wyłącznie|seulement|uniquement|solo|solamente|soltanto|alleen|endast|kun|csak|doar|numai|samo|только|лише|тільки|\
        as possible|wie möglich|přeregistrace|přeregistraci|změna|změny|změnu|zmena|zmeny|převod|ummeldung|umschreibung|\
        when|once|if|as soon as|whenever|sobald|wenn|falls|jakmile|když|jestli|keď|gdy|kiedy|jak tylko|jeśli|dès que|lorsque|lorsqu|quand|cuando|en cuanto|quando|appena le|non appena|qualora|zodra|wanneer|assim que|amint|kada|čim|når|hvis|när|jos paikkoja|jos tilaa|când|dacă|коли|якщо|когда|если|как только|όταν|μόλις|εάν|až bude|až budou|až je|až se|ko so|ko je|ko bodo|kad|kui|kai|amikor|mihelyt|açıldığında|açılınca|\
        code|codes|kód|kódem|kod|kodem|código|codice|access code|zugangscode|invitation|einladung|members|mitglieder|charity|tour operator|tour operators|reiseveranstalter|draw|ballot|lottery|sorteio|sorteo|sorteggio|burza|burzu|tauschbörse|bourse|transfer|transfers|resale|interest|virtual|virtuell|virtuální|\
        pre registration|preregistration|on site|on the day|na místě|na mieste|vor ort|sur place|na miejscu|на месте|на місці|\
        is reached|are reached|until the limit|until capacity|until full|while|as long as|subject to|solange|solang|erreichen|erreichung|vorbehaltlich|tant que|dans la limite|hasta completar|hasta agotar|hasta alcanzar|mientras|\
        esaurimento|raggiungimento|finché|enquanto|até esgotar|zolang|maximum|dopóki|osiągnięcia|dokud|pokud|dokiaľ|pokiaľ|kým|så länge|så længe|så lenge|amíg|în limita|dok|dokler|исчерпания|заполнения|пока|поки|вичерпання";
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    // "Is registration open yet?"
    sentence.trim_end().ends_with('?') || says(sentence, name, &WORDS, NO) || not_yet(sentence, name)
}

/// The [`fold`]ed sentence is about somebody or something else: helpers, children, relays, those who
/// have a place already. Parts of words, as in [`CLOSED`].
fn of_others(folded: &str) -> bool {
    const OTHERS: [&str; 7] = [
        "volunteer|helfer|dobrovoln|dobrovoľn|bénévol|voluntar|volontar|vrijwillig|wolontar|frivillig|funktionär|talkoo|önként|prostovol|волонт|εθελοντ|gönüllü|newsletter|spectator|media |medien|akredit|partner",
        "child|kids|minipůl|mini půl|minimar|mini mar|kinder|bambini|děti |dětsk|detsk|dziec|enfant|infantil|barnel|børnel|barnlo|lasten|gyerek|otrosk|dječj|copii|дитяч|детск|παιδικ|çocuk|junior|school|škol|schul|szkol",
        "relay|staffel|štafet|sztafet|relais|relev|staffett|estafet|stafett|viesti|váltó|эстафет|естафет|training|trénink|pasta party|nudelparty|wheelchair|handbike|inline|nordic walking|walking|marsz|randonn|marcha|camminat|caminhad",
        "invited|eingeladen|zvané|pozvan|zaproszon|invitad|invitat|genodigd|convidad|inbjud|kutsut|запрошен|приглаш|elite|good for age|residents|stammläufer|firmen|firemní|company|entreprise|empresas|företag|bedrift|корпоратив",
        "already have|already registered|already entered|bereits angemeldet|bereits gemeldet|déjà inscrit|ya inscrit|già iscritt|al ingeschreven|już zapisan|již přihláš|už přihláš|уже зарегистр|change of distance|changes of|změny |úpravy |änderung|wijzig|cambio",
        "past finisher|last year|loyal|minulého ročník|loňsk|vorjahr|poprzednich edycji|éditions précédentes|pasada edición|empadronad|edizioni precedenti|vorig jaar|inwoners|edição anterior|tavalyi|prejšnjih let|prošlih godina|sidste års|förra årets|fjorårets|viime vuoden|прошлых лет",
        "preregist|pre regist|předregist|predregist|vorregist|preinscri|pre inscri|preiscri|voorregist|voorinschr|predprijav|előregiszt|forhånds|föranmäl|intresseanm|ennakkoilm|preînscri|попередня реєстр|предварительная регистр|προεγγραφ|ön kayıt|wstępna rejestr|businessloop|kurumsal|виртуальн|віртуальн",
    ];
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    has(folded, list(&WORDS, &OTHERS))
}

/// The folded words of a text without the name of the race, with a space on both ends: "the 23rd
/// Prague Marathon" says nothing of the marathon.
fn unnamed(text: &str, name: &str) -> String {
    let name = fold(name);
    format!(" {} ", fold(text)).replace(&format!(" {} ", name.trim_matches(|c: char| c.is_ascii_digit() || c == ' ')), " ")
}

/// Every place in a text that says "open", with the words next to it.
fn open_places(text: &str) -> BTreeSet<String> {
    let f = Folded::new(text);
    places(&f.text, open_words()).into_iter().map(|(from, to)| f.text[f.before(from, 1)..f.after(to, 1)].to_string()).collect()
}

/// Where the sentences of a text stand: its lines, cut after each full stop that ends a sentence, as
/// the one in "18. ročník" doesn't and the one after "(23:59)" does.
fn sentences(text: &str) -> Vec<Range<usize>> {
    let (mut all, mut from) = (vec![], 0);
    for (i, c) in text.char_indices() {
        let to = i + c.len_utf8();
        let ends = || {
            let (word, mut next) = (text[..i].chars().rev().take_while(|c| c.is_alphanumeric()).count(), text[to..].chars());
            (c != '.' || word > 3 || text[..i].ends_with([')', ']', '"', '“', '”', '»'])) && next.next().is_some_and(char::is_whitespace) && next.find(|c| !c.is_whitespace()).is_some_and(|c| !c.is_lowercase() && !c.is_numeric())
        };
        if c == '\n' || matches!(c, '.' | '!' | '?') && ends() {
            all.push(from..to);
            from = to;
        }
    }
    all.push(from..text.len());
    all
}

/// The sentences of a text as they are compared: folded, without numbers; with the signs, as "✅" may
/// become "❌".
fn told(text: &str) -> Vec<String> {
    // A cell that is empty, or became so.
    let text = &text.split('\n').map(|l| if l.contains('|') { l.split('|').map(|cell| if cell.trim_matches([' ', '-', '–', '—']).is_empty() { " \u{2205} " } else { cell }).collect::<Vec<_>>().join("|") } else { l.to_string() }).collect::<Vec<_>>().join("\n");
    let signs = |s: &str| s.chars().filter(|c| matches!(c, '\u{2190}'..='\u{2bff}' | '\u{1f000}'..='\u{1faff}')).collect::<String>();
    sentences(text).into_iter().map(|at| format!("{} {}", without_numbers(&fold(&text[at.clone()])), signs(&text[at])).trim().to_string()).filter(|s| !s.is_empty()).collect()
}

/// The whole sentences in which a quote stands, at every place: "Entries are open" may go on "to
/// members only". One that has it many times comes once.
fn quoted(text: &str, quote: &str) -> Vec<String> {
    let (f, said, all) = (Folded::new(text), fold(quote), sentences(text));
    let sentence = |at: usize| all.iter().find(|s| s.contains(&at)).cloned().unwrap_or(0..text.len());
    let gap = |at: usize| f.text.as_bytes().get(at).is_none_or(|c| *c == b' ');
    let mut whole: Vec<String> = f
        .text
        .match_indices(&said)
        .map(|(at, _)| (at, at + said.len()))
        .filter(|(from, to)| (*from == 0 || gap(from - 1)) && gap(*to))
        .map(|(from, to)| text[sentence(f.place(text, from, to).start).start..sentence(f.place(text, to - 1, to).start).end].trim().to_string())
        .collect();
    whole.dedup();
    whole
}

/// A place on a page that says entries are closed, or may say so.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Closed {
    /// The same as long as the words right around it are the same, and whether a browser shows them.
    /// Numbers farther away don't count, unless they are a distance or a year: how many places are
    /// left changes every day, but "wave 2 is full" isn't "wave 1 is full". Where those words stand
    /// more than once on a page, more of them count; what still is the same gets a number
    /// ("1ab757-2").
    pub id: String,
    /// What stands there.
    pub words: String,
}

/// "500 of 500".
const OF: [&str; 14] = ["of", "out of", "z", "ze", "von", "de", "sur", "su", "di", "van", "av", "af", "из", "з"];

/// Words behind a price.
const MONEY: [&str; 19] = ["kc", "czk", "eur", "euro", "usd", "gbp", "pln", "zl", "huf", "ft", "chf", "sek", "dkk", "nok", "kr", "ron", "lei", "руб", "грн"];
/// "Entries from 1 March".
const SINCE: [&str; 21] = ["since", "from", "od", "ab", "seit", "dal", "dalla", "des", "depuis", "desde", "vanaf", "sinds", "fran", "fra", "din", "partir", "tol", "с", "з", "від", "απο"];

/// Where the numbers say that every place is taken: "350 / 350", "500 z 500", "Limit 500 | Zapisanych
/// 500", "100 % full", or that none is left: "0 spaces left", "Volná místa: -2", a 0 alone in its cell
/// in the row of a distance. Numbers up to 31 may be days, and some are money or kilometres.
fn all_taken(text: &str) -> Vec<Range<usize>> {
    const LEFT: &str = "left|free|availab|remain|space|place|spot|slot|bib|ticket|míst|voln|zbývá|miest|frei|platz|plätz|startpl|dossard|restant|dispon|plaza|dorsal|posti|pettoral|vaga|plaats|plek|miejsc|woln|hely|plats|kvar|ledig|plads|plass|locuri|paikk|jäljellä|mest|mjest|θέσ|kontenjan|мест|слот|остал|місц|вільн";
    const FULL: &str = "full|taken|booked|reserved|belegt|voll|vergeben|obsaz|napln|zapln|kapac|capac|kapaz|zajęt|zapełn|complet|occup|ocupa|bezet|vol |заполн|занят|зайнят|auslast";
    static WORDS: [OnceLock<Vec<String>>; 2] = [const { OnceLock::new() }; 2];
    let digit = |i: usize| text.as_bytes().get(i).is_some_and(u8::is_ascii_digit);
    let mut numbers: Vec<(Range<usize>, u64)> = vec![];
    let mut i = 0;
    while i < text.len() {
        if !digit(i) {
            i += 1;
            continue;
        }
        let (from, mut number) = (i, 0u64);
        // "24 000", "24.000".
        while digit(i) || matches!(text.as_bytes().get(i), Some(b' ' | b'.' | b',')) && (1..4).all(|j| digit(i + j)) && !digit(i + 4) {
            if digit(i) {
                number = number.saturating_mul(10).saturating_add((text.as_bytes()[i] - b'0').into());
            }
            i += 1;
        }
        numbers.push((from..i, number));
    }
    let unit = |w: &str| MONEY.contains(&w) || ["km", "k", "m", "км", "x"].contains(&w);
    // The line of a number, or what is near in a very long one.
    let line = |at: &Range<usize>| {
        let from = text[..at.start].char_indices().rev().take(300).take_while(|c| c.1 != '\n').last().map_or(at.start, |c| c.0);
        from..at.end + text[at.end..].chars().take(300).take_while(|c| *c != '\n').map(char::len_utf8).sum::<usize>()
    };
    let none = |i: usize| {
        let (at, number) = &numbers[i];
        let line = line(at);
        let (before, after) = (&text[line.start..at.start], &text[at.end..line.end]);
        if *number == 100 && after.trim_start().starts_with('%') {
            return has(&fold(&text[line]), list(&WORDS[1], &[FULL])).then(|| at.clone());
        }
        // "0:30", "0,5", "0–3 years".
        let one = |a: &Range<usize>, b: &Range<usize>| text[a.end..b.start].chars().all(|c| " -–—:.,/".contains(c));
        let less = before.strip_suffix(['-', '−']).is_some_and(|b| b.ends_with([' ', '|', ':']));
        if *number > 0 && !less || i > 0 && one(&numbers[i - 1].0, at) || numbers.get(i + 1).is_some_and(|next| one(at, &next.0)) {
            return None;
        }
        let (said, goes_on) = (fold(before), fold(after));
        let near = said.split(' ').rev().take(2).chain(goes_on.split(' ').take(2)).collect::<Vec<_>>().join(" ");
        let cell = before.trim_end().ends_with('|') && after.trim_start().chars().next().is_none_or(|c| c == '|');
        (!goes_on.split(' ').next().is_some_and(unit) && (has(&near, list(&WORDS[0], &[LEFT])) || cell && names(&fold(&text[line.clone()])))).then(|| at.clone())
    };
    let full = |pair: &[(Range<usize>, u64)]| {
        let [(a, taken), (b, of)] = pair else { return None };
        let between = &text[a.end..b.start];
        // "Maximum: 400", and "Registered: 400" in the next line.
        let below = between.split_once('\n').is_some_and(|(rest, next)| rest.trim().is_empty() && !next.contains('\n') && about_entries(&fold(next)) && about_entries(&fold(&text[line(a)])));
        if !(32..1_000_000).contains(of) || (2001..2100).contains(of) || !(*of..=of + of / 20).contains(taken) || between.len() > 60 || between.contains('\n') && !below || between.contains(['€', '£', '$', '+']) || text[..a.start].trim_end_matches(' ').ends_with(['€', '£', '$']) {
            return None;
        }
        let line = line(&(a.start..b.end));
        let (words, after) = (fold(between), fold(&text[b.end..line.end]));
        let said = || fold(&text[line.clone()]);
        let apart = || below || !words.is_empty() && words.split(' ').count() <= 3 && about_entries(&said()) || between.trim() == "|" && (names(&said()) || has(&said(), list(&WORDS[1], &[FULL])));
        (!words.split(' ').any(unit) && !after.split(' ').next().is_some_and(unit) && (words.is_empty() && between.contains('/') || OF.contains(&words.as_str()) || apart())).then(|| a.start..b.end)
    };
    numbers.windows(2).filter_map(full).chain((0..numbers.len()).filter_map(none)).collect()
}

/// Every such place in the text of a page.
pub fn closed(text: &str) -> Vec<Closed> {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    static STATES: OnceLock<Vec<String>> = OnceLock::new();
    static PAIRS: [[OnceLock<Vec<String>>; 2]; CLOSED_TO.len()] = [const { [const { OnceLock::new() }; 2] }; CLOSED_TO.len()];
    let f = Folded::new(text);
    let mut spans = places(&f.text, list(&WORDS, &CLOSED));
    for (words, of) in CLOSED_TO.iter().zip(&PAIRS) {
        let over = places(&f.text, list(&of[1], &words[1..]));
        let entering = if over.is_empty() { vec![] } else { places(&f.text, list(&of[0], &words[..1])) };
        for (o, e) in over.iter().flat_map(|o| entering.iter().map(move |e| (o, e))) {
            let (from, to) = (o.0.min(e.0), o.1.max(e.1));
            // A heading and the label next to it, or one line.
            let near = |apart: usize| apart <= 1 || apart <= 100 && !text[f.place(text, from, to)].contains('\n');
            if near(o.0.max(e.0).saturating_sub(o.1.min(e.1))) {
                spans.push((from, to));
            }
        }
    }
    // Nothing but signs next to it, or the ends of its line.
    let alone = |(from, to): &(usize, usize)| {
        let at = f.place(text, *from, *to);
        let sign = |c: Option<char>| c.is_none_or(|c| !c.is_alphanumeric());
        sign(text[..at.start].trim_end_matches(' ').chars().next_back()) && sign(text[at.end..].trim_start_matches(' ').chars().next())
    };
    spans.extend(places(&f.text, list(&STATES, &[ALONE])).into_iter().filter(alone));
    spans.extend(all_taken(text).into_iter().map(|at| (f.find(at.start), f.find(at.end))));
    // A distance that is switched off or crossed out, or whose button is.
    for (from, _) in text.match_indices(OFF) {
        let to = text[from..].find(SHOWN).map_or(text.len(), |i| from + i);
        let (own, line) = (fold(&text[from..to]), text[..from].rfind('\n').map_or(0, |i| i + 1)..text[to..].find('\n').map_or(text.len(), |i| to + i));
        if names(&own) || about_entries(&own) && names(&fold(&text[line])) {
            spans.push((f.find(from), f.find(to)));
        }
    }
    spans.sort();
    let mut found: Vec<Closed> = vec![];
    // "registrace uzavřena" and "uzavřena registrace", "sold out" and "waiting list" next to it are
    // one place.
    spans.dedup_by(|next, last| next.0 <= last.1 + 1 && { last.1 = last.1.max(next.1); true });
    // "hidden ", "switched off ", or nothing.
    let hidden = |from: usize, to: usize| match text[..f.place(text, from, to).start].rfind([HIDDEN, OFF, SHOWN]) {
        Some(i) if text[i..].starts_with(HIDDEN) => "hidden",
        Some(i) if text[i..].starts_with(OFF) => "switched off",
        _ => "",
    };
    let id = |from: usize, to: usize, before: usize, after: usize| {
        // "3 of 4 waves are sold out" isn't "4 of 4 waves are sold out", but 655 places taken of 800
        // are no other news than 701.
        let near = [3, 4, 5].map(|n| f.before(from, n)).into_iter().find(|at| f.text[*at..from].split(' ').nth(1).is_some_and(|w| OF.contains(&w))).unwrap_or(f.before(from, 2));
        let hides = hidden(from, to);
        let said = &f.text[near..to];
        let numbers: Vec<u64> = said.split(' ').filter_map(|w| w.parse().ok()).collect();
        let said = if matches!(numbers[..], [taken, of] if taken < of && of >= 32) { without_numbers(said) } else { said.to_string() };
        let (before, after) = (without_numbers(&f.text[f.before(from, before)..near]), without_numbers(&f.text[to..f.after(to, after)]));
        hash(&format!("{before} {said} {after}{hides}")) & 0xff_ffff
    };
    let mut alike: HashMap<u32, usize> = HashMap::new();
    for (from, to) in &spans {
        *alike.entry(id(*from, *to, 8, 4)).or_default() += 1;
    }
    let mut times: HashMap<u32, usize> = HashMap::new();
    for (from, to) in spans {
        let (hidden, near) = (hidden(from, to), id(from, to, 8, 4));
        let id = if alike[&near] == 1 { near } else { id(from, to, 20, 10) };
        let words = text[f.place(text, f.before(from, 20), f.after(to, 10))].replace([HIDDEN, OFF, SHOWN], "").split_whitespace().collect::<Vec<_>>().join(" ");
        let nth = times.entry(id).and_modify(|n| *n += 1).or_insert(1);
        found.push(Closed { id: if *nth == 1 { format!("{id:06x}") } else { format!("{id:06x}-{nth}") }, words: if hidden.is_empty() { words } else { format!("[{hidden}] {words}") } });
    }
    found
}

/// The sentences about entries that speak of another time than now: not open yet, open from a day to
/// come, or until one that has passed, on a page that names none later. The form may stand there all
/// the same.
fn not_now(page: &Page, name: &str, race: NaiveDate, today: NaiveDate) -> Vec<Closed> {
    // "Possible" is said of much else: showers, refunds, a place for the children.
    const STATE: &str = "is open|are open|be open|been opened|open yet|not open|otevřen|otvoren|geöffnet|offen |freigeschaltet|ouvert|abiert|apert|abert|geopend|otwart|nyitva|öppen|åben|åbn|åpen|auki|avoin|odprt|ανοιχτ|ανοικτ|açık|открыт|відкрит|отворен";
    const STARTS: [&str; 4] = [
        "open |opens |opening|start |starts |starter |startar |begin|launch|öffnung|anmeldebeginn|anmeldestart|startet |öffnet |öffnen |freigeschaltet|otevře|otevřou|otevír|spust|spoušt|spúšť|zaháj|začín|začát|začne|začnou|začia|otvor|ouvr|ouverture|débute|début des",
        "abre |abren |abrir|apertura|inicio de|comienz|comenz|empiez|empez|apre |apron|aprir|inizi|abertur|abrem|início das|opent |begint |ruszają|rusza |ruszy|rozpocz|otwar|otwier|startują|startuje|nyíl|nyit|indul|kezd|deschid|încep",
        "öppna|öppning|åbner|åbning|åpner|åpning|avau|avataan|alkaa|ανοίγ|άνοιγ|έναρξη|açıl|başla|otvar|počet|počin|odpre|odprtje|začet|kreće|kreću",
        "откры|откро|стартуе|начн|начина|начало|відкри|почн|почина|початок",
    ];
    static WORDS: [OnceLock<Vec<String>>; 2] = [const { OnceLock::new() }; 2];
    let shown = page.shown();
    let about = sentences(&shown).into_iter().map(|at| shown[at].trim()).filter(|s| about_entries(&fold(s)));
    let all: Vec<(&str, Vec<(NaiveDate, NaiveDate, bool)>)> = about.map(|s| (s, days(s, race))).collect();
    let over = all.iter().flat_map(|(_, days)| days).all(|(_, last, until)| !until || *last < today);
    // In the last week before the race one only gets the number.
    let later = |(from, last, until): &(NaiveDate, NaiveDate, bool)| !until && *from > today && *last < race - Duration::days(7);
    // "Entries from 1 February", "Entries: 1 February – 30 April"; not what they cost from then on.
    let since = |s: &str, days: &[(NaiveDate, NaiveDate, bool)]| {
        let said = fold(s);
        let any = |words: &[&str]| said.split(' ').any(|w| words.contains(&w));
        (days.len() == 1 && any(&SINCE) || matches!(days, [(_, _, false), (_, _, true)])) && !any(&MONEY) && !s.contains(['€', '£', '$'])
    };
    let other = |(s, days): &&(&str, Vec<(NaiveDate, NaiveDate, bool)>)| {
        let (said, starts) = (fold(s), list(&WORDS[0], &STARTS));
        // "Entries will be opened on 1 December" of a day that has passed.
        let passed = || !days.is_empty() && days.iter().all(|(from, _, until)| !until && *from <= today);
        over && days.iter().any(|d| d.2) || (has(&said, list(&WORDS[1], &[STATE])) || has(&said, starts)) && not_yet(s, name) && !passed() || days.iter().any(later) && (has(&said, starts) || since(s, days))
    };
    let mut all: Vec<Closed> = all.iter().filter(other).map(|(s, _)| Closed { id: format!("{:06x}", hash(&told(s).join(" ")) & 0xff_ffff), words: s.to_string() }).collect();
    all.dedup();
    all
}

/// The line that says nothing but that this day is closed: "28 February 2027 – Closed".
fn closed_day(page: &Page, race: NaiveDate) -> Option<String> {
    let shown = page.shown();
    let only = |line: &&str| {
        let said = fold(line);
        let (numbers, words): (Vec<&str>, Vec<&str>) = said.split(' ').partition(|w| w.starts_with(|c: char| c.is_numeric()) || is_month(w, race.month()));
        numbers.len() <= 4 && words.len() <= 3 && !names(&said) && names_day(&said, race) && !closed(line).is_empty()
    };
    let found = shown.lines().find(only);
    found.map(String::from)
}

/// The sentences that say "sold out": those of a switched-off button, and hidden ones too, as a
/// script may show them.
fn sold_out(page: &Page) -> Vec<String> {
    static WORDS: OnceLock<Vec<String>> = OnceLock::new();
    let all = page.text.replace([HIDDEN, OFF, SHOWN], "");
    let says = |line: &String| {
        let said = fold(line);
        places(&said, list(&WORDS, &[SOLD_OUT])).iter().any(|(at, _)| !said[..*at].split_whitespace().rev().take(5).any(|w| IF.contains(&w)))
    };
    sentences(&all).into_iter().map(|at| all[at].trim().to_string()).filter(says).collect()
}

/// The [`fold`]ed words of a form's options and radio buttons; those of children and relays left out.
fn choices(page: &Page) -> Vec<String> {
    let shown = page.shown();
    let lines: Vec<&str> = shown.lines().collect();
    // A button alone in its line belongs to the one before or after it.
    let choice = |i: usize| if fold(lines[i]).is_empty() { lines[i.saturating_sub(1)..lines.len().min(i + 2)].to_vec() } else { vec![lines[i]] };
    (0..lines.len()).filter(|i| lines[*i].contains(CHOICE)).flat_map(choice).map(fold).filter(|l| !of_others(l)).collect()
}

/// A year of these times.
fn is_year(word: &str) -> bool {
    word.len() == 4 && word.starts_with("20") && word.bytes().all(|b| b.is_ascii_digit())
}

/// Folded words with only the numbers of distances ("10 km", "21 1 km"), years and a 0: that many
/// places may be left.
fn without_numbers(folded: &str) -> String {
    let number = |w: &&&str| w.starts_with(|c: char| c.is_numeric());
    let words: Vec<&str> = folded.split(' ').collect();
    let keep = |i: usize| !number(&&words[i]) || is_year(words[i]) || words[i] == "0" || words[i..].iter().find(|w| !number(w)).is_some_and(|unit| ["km", "k", "км", "m", "м", "mi", "mile", "miles"].contains(unit));
    (0..words.len()).filter(|i| keep(*i)).map(|i| words[i]).collect::<Vec<_>>().join(" ")
}

/// FNV-1a: the same in every version of the app, as what is saved needs.
fn hash(s: &str) -> u32 {
    s.bytes().fold(0x811c_9dc5, |h, b| (h ^ b as u32).wrapping_mul(0x0100_0193))
}

/// How the months begin in the languages of Europe, [`fold`]ed; with a space: the whole word.
const MONTH_NAMES: [&str; 12] = [
    "jan |janu|jann|janv|janei|jaan|leden|ledn|stycz|sijec|ene |ener|genn|ian |ianu|tammi|saus|ocak|ιαν|γεναρ|янв|яну|січ",
    "feb|fev|unor|velj|lute|luty|helmi|veeb|vasar|subat|φεβ|φλεβ|фев|лют",
    "march |mar |marz|marec|marc |marca|marci|marco|mars |mart |marta |marti |martie|martu |marts|martis|maart|maalis|brezen|brezn|ozuj|kovo|kovas|μαρτ|март|берез",
    "apr |april|avr|abr |abril|duben|dubn|travnj|travanj|kwie|huhti|baland|nisan|απρ|апр|квіт",
    "may|mai |maj |maja|majus|maij|mei |mag |maggi|maio|kvet|svib|touko|geguz|μαι|мая|маи|трав",
    "jun |june |juni |junio |junho |juna |junu |juno |junij|junius|juniu|juin|juun|iun|giu |giugn|cerven |cervn|czerw|lipnj|lipanj|kesa|birzel|hazir|ιουν|июн|юни|черв",
    "jul |july |juli |julio |julho |jula |julu |julij|julius|juliu|julii|juil|juul|iul|lug|cervenec|cervenc|lipca|lipiec|srpnj|srpanj|heina|liep|temm|ιουλ|июл|юли|лип",
    "aug |august|auguszt|aout|ago |agost|srpen|srpn|sierp|kolov|eloku|rugpj|agust|αυγ|авг|серп",
    "sep|szept|set |setem|sett |settem|setiem|zari|wrzes|rujn|rujan|syys|rugsej|eyl|σεπ|сен|септ|верес",
    "oct|okt|ott |ottob|outub|rijn|rijen|pazdz|listopad|lokak|spal|ekim|οκτ|окт|жовт",
    "nov |novemb|noviemb|noi|listopad|studen|marras|lapkr|kasim|νοε|ноя|ноем|листоп",
    "dec |decemb|desemb|dez |dezem|dic |dicie|dicem|dets |detse|prosin|grud|joulu|gruod|aralik|δεκ|дек|груд",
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

/// The days a sentence names, each with whether it says "until"; a month without a day from its
/// first day to its last. One without its year is the last one before the race.
fn days(sentence: &str, race: NaiveDate) -> Vec<(NaiveDate, NaiveDate, bool)> {
    const UNTIL: [&str; 31] = [
        "until", "senest", "till", "til", "to", "by", "before", "through", "do", "bis", "jusqu", "au", "hasta", "al", "fino", "entro", "ate", "tot", "senast", "до", "kuni", "lidz", "iki", "μεχρι",
        "по", "εωσ", "pana", "indtil", "inntil", "than", "met",
    ];
    /// Anywhere in the sentence, when it names one day.
    const ENDS: [&str; 122] = [
        "closes", "ends", "deadline", "meldeschluss", "anmeldeschluss", "nennschluss", "uzaverka", "uzavirka", "konec", "koniec", "scadenza", "cierre", "close", "end", "konci", "konczy",
        "koncza", "uplynie", "uplyne", "uplywa", "endet", "enden", "schliesst", "anmeldefrist", "meldefrist", "frist", "sluit", "eindigt", "fin", "cloture", "ferment", "cierra", "cierran",
        "termina", "terminan", "chiudono", "chiusura", "encerram", "encerra", "terminam", "fim", "zamkniecie", "zarul", "hatarido", "stanger", "slutter", "lukker", "stenger", "paattyy",
        "закрывается", "закрытие", "заканчивается", "ληξη", "nejpozdeji", "posledni", "uzavira", "uzavierka", "najneskor", "uzatvara", "posledny", "endete", "spatestens", "letzter",
        "letzte", "ostatni", "closing", "cut", "last", "latest", "limite", "terminent", "finaliza", "finalizan", "cerraran", "ultimo", "termine", "chiudera", "chiuderanno", "sluiten",
        "sluiting", "uiterste", "uiterlijk", "encerramento", "prazo", "rok", "zakljucijo", "zatvaraju", "zadnji", "fristen", "tilmeldingsfrist", "pameldingsfrist", "sidste", "sista",
        "siste", "viimeinen", "viimeistaan", "limita", "inchid", "кінець", "закінчується", "закривається", "окончание", "καταληκτικη", "κλεινουν", "ληγουν", "son", "bitis", "koncici",
        "lhuta", "ukonceni", "ending", "ukoncena", "ukoncen", "ukoncit", "ukoncime", "zamykamy", "zamykaja", "zamkniemy", "zaronap", "последнии", "останніи", "schluss",
    ];
    // A month alone stands behind one of these or before its year: "junior" begins like June.
    const IN: [&str; 23] = ["in", "im", "v", "ve", "u", "w", "en", "em", "de", "da", "i", "в", "у", "ende", "anfang", "mitte", "konce", "koncem", "konca", "of", "early", "late", "fine"];
    // Behind the day: "április 30-ig", "30. huhtikuuta mennessä".
    const AFTER: [&str; 10] = ["ig", "asti", "saakka", "mennessa", "kadar", "включительно", "включно", "ejfelig", "kapaniyor", "tarihine"];
    let f = Folded::new(sentence);
    let mut at = 0;
    // Each word with the signs after it.
    let words: Vec<(&str, &str)> = f
        .text
        .split(' ')
        .map(|w| {
            at += w.len() + 1;
            (w, sentence[f.place(sentence, at.saturating_sub(2), at)].trim_start_matches(char::is_alphanumeric).trim())
        })
        .collect();
    let word = |i: usize| words.get(i).map_or(("", ""), |w| *w);
    let number = |i: usize| Some(word(i).0).filter(|w| w.len() <= 2).and_then(|w| w.parse::<u32>().ok());
    let sign = |i: usize| [".", "/", "-"].contains(&word(i).1);
    // From the end of the year: "listopad" is November in more countries than October.
    let month = |i: usize| (1..=12).rev().find(|m| is_month(word(i).0, *m));
    // "15th", "1er", "de".
    let small = |i: usize| i + ["st", "nd", "rd", "th", "er", "de", "di", "of", "ter", "го"].contains(&word(i).0) as usize;
    // The year that may come next, and where it goes on.
    let year = |i: usize| if is_year(word(small(i)).0) { (word(small(i)).0.parse::<i32>().ok(), small(i) + 1) } else { (None, i) };
    let (mut found, mut done, mut since) = (vec![], 0, false);
    // "Rok za prijavu", not "rok 2027".
    let ends = |i: usize| ENDS.contains(&word(i).0) && !(word(i).0 == "rok" && is_year(word(i + 1).0));
    for i in 0..words.len() {
        if i < done {
            continue;
        }
        let behind = |list: &[&str]| i > 0 && list.contains(&word(i - 1).0);
        let name = small(small(i + 1));
        let named = match (number(i), month(i)) {
            (Some(day), _) if month(name).is_some() => Some((year(name + 1), month(name), Some(day))),
            // "12.9.", "12/9/2027"; not "21.1 km", "1.–5. 9.".
            (Some(day), _) => (word(i).1 == "." && word(i + 1).1.starts_with('.') || sign(i) && year(i + 2).0.is_some()).then(|| (year(i + 2), number(i + 1), Some(day))),
            (None, Some(month)) => match number(i + 1).filter(|_| word(i + 2).0 != "km") {
                Some(day) => Some((year(i + 2), Some(month), Some(day))),
                // "From February": its first day.
                None if behind(&SINCE) => Some((year(i + 1), Some(month), Some(1))),
                None => (behind(&IN) || behind(&UNTIL) || year(i + 1).0.is_some()).then(|| (year(i + 1), Some(month), None)),
            },
            // "2027-01-17", "2027. január 17."
            _ => (is_year(word(i).0) && (sign(i) && sign(i + 1) || month(i + 1).is_some() && number(i + 2).is_some())).then(|| ((word(i).0.parse().ok(), i + 3), number(i + 1).or(month(i + 1)), number(i + 2))),
        };
        let Some(((year, next), Some(month), day)) = named else { continue };
        let of = |year: i32| {
            let first = NaiveDate::from_ymd_opt(year, month, day.unwrap_or(1))?;
            Some((first, if day.is_some() { first } else { first + Months::new(1) - Duration::days(1) }))
        };
        let Some((first, last)) = year.map_or_else(|| of(race.year()).filter(|d| d.0 <= race).or(of(race.year() - 1)), of) else { continue };
        // "1. 10. – 31. 12." ends with the second one; "t/m 15 januari".
        let until = (i.saturating_sub(3)..i).any(|j| UNTIL.contains(&word(j).0) || ends(j)) || i > 0 && done == i && word(i - 1).1.contains(['–', '—', '-']) || i > 1 && word(i - 1).0 == "m" && ["t", "e", "o"].contains(&word(i - 2).0) || (next..next + 2).any(|j| AFTER.contains(&word(j).0));
        since = behind(&SINCE);
        found.push((first, last, until));
        done = next;
    }
    // "Entries close at midnight on 15 January 2027", "15. 1. 2027 uzávěrka přihlášek".
    if let [(.., until)] = &mut found[..] {
        if !since && (0..words.len()).any(ends) {
            *until = true;
        }
    }
    found
}

/// The [`fold`]ed sentence is about another year than the race's: it names one that is no part of a
/// day, and not as "2026/27". One long gone is when runners were born, or the race began.
fn names_another_year(folded: &str, race: NaiveDate) -> bool {
    let words: Vec<&str> = folded.split_whitespace().collect();
    let number = |i: usize| words.get(i).is_some_and(|w| w.len() <= 2 && w.parse::<u32>().is_ok());
    let year = race.year().to_string();
    let day = |i: usize| i > 0 && (number(i - 1) || (1..=12).any(|m| is_month(words[i - 1], m))) || number(i + 1) && number(i + 2);
    !words.contains(&year.as_str()) && (0..words.len()).any(|i| is_year(words[i]) && words[i].parse().is_ok_and(|year: i32| year > race.year() - 6) && !day(i) && words.get(i + 1) != Some(&&year[2..]))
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
    // Each line says for itself that it is hidden or switched off.
    let mut hidden = "";
    let lines = page.text.split('\n').flat_map(|l| if l.len() > 300 { l.split_inclusive(". ").collect() } else { vec![l] });
    let lines: Vec<String> = lines
        .map(|l| {
            let was = hidden;
            hidden = l.rfind([HIDDEN, OFF, SHOWN]).map_or(was, |i| if l[i..].starts_with(HIDDEN) { "[hidden: " } else if l[i..].starts_with(OFF) { "[switched off: " } else { "" });
            format!("{was}{l}{}", if hidden.is_empty() { "" } else { "]" }).replace(HIDDEN, "[hidden: ").replace(OFF, "[switched off: ").replace(SHOWN, "]")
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
    json!({ "page": url, "title": page.title, "entry_form": page.form(), "text": text.trim(), "closed_words": closed(&page.text), "links": links })
}

/// Where the links of the page at `url` lead to that are about entering a race. On the page where one
/// `enters` also a frame of another site is.
fn entry_links<'a>(url: &str, page: &'a Page, enters: bool) -> Vec<&'a str> {
    /// Sites where one enters races of many organisers.
    const SITES: [&str; 24] = [
        "njuko", "sportsoft", "onreg", "raceresult", "mikatiming", "datasport", "runsignup", "raceroster", "irontime", "championchip", "hakuapp", "redion", "time2win", "eventreg", "ptime.cz", "sportt.cz", "davengo", "xivado", "klikego", "protiming",
        "dostartu", "b4sport", "endu.net", "entrycentral",
    ];
    /// Frames with films, maps and the like.
    const FRAMES: [&str; 24] = [
        "google", "youtu", "recaptcha", "facebook", "instagram", "vimeo", "mapy", "openstreetmap", "calameo", "issuu", "spotify", "strava", "komoot", "windy", "sendcockpit", "mailchimp", "captcha", "cloudflare", "soundcloud", "twitter", "tiktok", "elfsight",
        "map", "player",
    ];
    static WORDS: [OnceLock<Vec<String>>; 3] = [const { OnceLock::new() }; 3];
    let enter = list(&WORDS[0], &["regist|sign up|signup|entry|entries|enter now|ticket|prihlas|anmeld|startplatz|buchen|inscri|inscre|iscri|inschrij|zapis|nevez|tilmeld|pameld|anmal|ilmoit|prijav|регистр|реестр|заявк"]);
    // Lists, rules and what isn't for runners; files; on the site itself also its accounts.
    let other = list(&WORDS[1], &["google|facebook|instagram|youtube|newsletter|volunteer|dobrovol|helfer|how to|manual|transfer|result|vysledk|ergebnis|startlist|startovni listin|startovka|teilnehmerliste|privacy|terms|podmink|pdf |jpg |png |doc |docx "]);
    let account = list(&WORDS[2], &["login|log in|sign in|account|profil|user|uzivatel|konto|ucet|runner s area"]);
    let about = |(words, to): &&(String, String)| {
        let path = to.split(['?', '#']).next().unwrap_or(to).splitn(4, '/').nth(3).unwrap_or_default();
        let all = format!("{} {}", fold(words), fold(path));
        let own = host(to) == host(url);
        let is = |list: &[&str]| host(to).is_some_and(|h| list.iter().any(|site| h.contains(site)) && !h.starts_with("vysledky."));
        let site = || !own && !path.is_empty() && (is(&SITES) || host(to).is_some_and(|h| has(&fold(h), enter)));
        let frame = || enters && !own && words == "[frame]" && (to.contains("/forms/") || !is(&FRAMES));
        (has(&all, enter) && !own || (has(&all, enter) || site() || frame()) && !has(&all, account)) && !has(&all, other)
    };
    page.links.iter().filter(about).map(|(_, to)| to.as_str()).collect()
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
    /// The whole of their sentence.
    pub words: String,
}

/// What a page of a race said when the race was saved.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Kept {
    /// Where its address led to.
    pub at: String,
    /// Whether it named the day.
    pub day: bool,
    /// It was an entry form.
    #[serde(default)]
    pub form: bool,
    /// [`Page::sells`].
    #[serde(default)]
    pub sells: bool,
    /// The ids of the words on it that say "closed" of something else.
    pub closed: Vec<String>,
    /// What it said, sentence by sentence, and what of that was about entries, places and distances
    /// ([`Kept::said`]).
    #[serde(default)]
    pub said: BTreeSet<u32>,
    #[serde(default)]
    pub offers: BTreeSet<u32>,
}

impl Kept {
    fn of(page: &Page, date: NaiveDate, last_day: Option<NaiveDate>) -> Kept {
        // Not one that is crossed out.
        let all = format!("{} {}", fold(&page.title), fold(&page.shown()));
        let said = Kept::said(page, date);
        Kept {
            at: page.at.clone(),
            day: names_day(&all, date) || last_day.is_some_and(|last| names_day(&all, last)),
            form: page.form(),
            sells: page.sells,
            closed: closed(&page.text).into_iter().map(|c| c.id).collect(),
            offers: said.iter().filter(|s| s.1).map(|s| s.0).collect(),
            said: said.into_iter().map(|s| s.0).collect(),
        }
    }

    /// What a page says, as numbers to compare, each with whether it is about entries, places or
    /// distances: every sentence, as "FULL" may come in any words; each last day, as the numbers of a
    /// sentence don't count; and where the links lead by which one enters. A sentence that stands
    /// there once more counts once more.
    fn said(page: &Page, date: NaiveDate) -> Vec<(u32, bool)> {
        static WORDS: OnceLock<Vec<String>> = OnceLock::new();
        static OTHER: OnceLock<Vec<String>> = OnceLock::new();
        // A new banner about cookies, a new year in the footer and one more runner in the list of those
        // who have entered, with the year of birth, are no news of the race.
        let runner = |l: &str| l.contains('|') && l.split('|').any(|cell| cell.trim().parse().is_ok_and(|year: i32| (1930..2020).contains(&year)));
        let shown = page.shown();
        let lines = shown.lines().filter(|l| !l.contains('©') && !runner(l) && !has(&fold(l), list(&OTHER, &["cookie|copyright"]))).collect::<Vec<_>>().join("\n");
        let ends: BTreeSet<NaiveDate> = sentences(&lines).into_iter().map(|at| &lines[at]).filter(|s| about_entries(&fold(s))).flat_map(|s| days(s, date)).filter(|d| d.2 && d.1 < date).map(|d| d.1).collect();
        let all = told(&lines);
        // Of other races in a list.
        let day = |s: &str| s.split(' ').all(|w| is_year(w) || (1..=12).any(|m| is_month(w, m)));
        let offer = |s: &str| about_entries(s) || names(s) || has(s, list(&WORDS, &["kapacit|kapazit|capacit|capienza|pojemno|kontingent|contingent|limit|лимит|вместим"])) || !closed(s).is_empty();
        let mut times: HashMap<String, usize> = HashMap::new();
        let words = all.into_iter().filter(|s| !day(s)).map(|s| (offer(&s), s)).map(|(offer, s)| {
            let nth = times.entry(s.clone()).and_modify(|n| *n += 1).or_insert(1);
            (hash(&if *nth == 1 { s } else { format!("{s} {nth}") }), offer)
        });
        let links = entry_links(&page.at, page, true).into_iter().map(|to| (hash(to.split(['?', '#']).next().unwrap_or(to)), true));
        words.chain(links).chain(ends.into_iter().map(|day| (hash(&format!("until {day}")), true))).collect()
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
    /// The first day to come that its pages name as the last one, of entries or of a price: after
    /// it the agent has to look again.
    #[serde(default)]
    pub ends: Option<NaiveDate>,
    /// Addresses of pictures of it, the best first; a few may turn out to be no photo.
    #[serde(default)]
    pub photos: Vec<String>,
    pub open: Vec<Proof>,
    /// Its pages.
    pub pages: BTreeMap<String, Kept>,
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
    /// News about entries closed it, in words of no list: it too stays closed when they go.
    #[serde(default)]
    pub stale: bool,
    /// The same of the distances that were left out after the race was found closed.
    #[serde(default)]
    pub lost: BTreeMap<Distance, BTreeSet<String>>,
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
        self.pages.keys().cloned().collect()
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
        let read = |url: &String| match pages.get(url)? {
            // A form that made way for one sentence about entries has said enough.
            Read::Page(p) if about_entries(&fold(&p.text)) => Some(p),
            read => read.page(),
        };
        let now: Vec<(Kept, Option<Kept>)> = self.pages.iter().map(|(url, then)| (then.clone(), read(url).map(|p| Kept::of(p, self.date, self.last_day)))).collect();
        // One that doesn't answer doesn't hide what another one says.
        let shut: Vec<String> = now.iter().filter_map(|(then, now)| Some((then, now.as_ref()?))).flat_map(|(then, now)| now.closed.iter().filter(|id| !then.closed.contains(id))).cloned().collect();
        if !shut.is_empty() {
            self.said_open = self.read().iter().filter_map(read).flat_map(|p| open_places(&p.shown())).collect();
            self.shut = shut;
            return Check::Closed;
        }
        // The last ones: something new stands there, in words of no list above; a button, the words
        // that proved it or a distance of a form is gone.
        let news = |then: &Kept, now: &Kept| !now.said.is_subset(&then.said) || !then.offers.is_subset(&now.offers);
        let other = |(then, now): &(Kept, Option<Kept>)| now.as_ref().is_some_and(|now| now.at != then.at || then.day && !now.day || then.form && !now.form || then.sells && !now.sells || news(then, now));
        if self.read().iter().any(|url| pages.get(url) == Some(&Read::Gone)) || now.iter().any(other) {
            self.stale = now.iter().filter_map(|(then, now)| Some((then, now.as_ref()?))).any(|(then, now)| !now.offers.is_subset(&then.said));
            return Check::Closed;
        }
        if now.iter().any(|(_, now)| now.is_none()) { Check::Unknown } else { Check::Open }
    }

    /// Whether this race, found anew, may take the place of `old`, which was found closed: the words
    /// that closed it are still there and were said to be about something else, or the organiser
    /// says with new words that entries are open. On a page that wasn't read then nobody knows how
    /// old the words are.
    pub fn back(&self, old: &Race) -> bool {
        let explained = |id: &String| self.pages.values().any(|p| p.closed.contains(id));
        let anew = |o: &Proof, then: &BTreeSet<String>| old.pages.contains_key(&o.page) && open_places(&o.words).iter().any(|place| !then.iter().any(|was| was.contains(place)));
        (old.shut.iter().all(explained) || self.open.iter().all(|o| anew(o, &old.said_open))) && self.open.iter().all(|o| old.lost.get(&o.distance).is_none_or(|then| anew(o, then)))
    }

    /// It is still to come, and entries haven't ended by the calendar.
    pub fn ahead(&self, today: NaiveDate) -> bool {
        self.date > today && [self.until, self.ends].into_iter().flatten().all(|last| last >= today)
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
        self.same_days(other) && (self.page.trim_end_matches('/') == other.page.trim_end_matches('/') || fold(&self.name) == fold(&other.name))
    }

    /// What may be the same race under its name in another language: on the same days, on the same
    /// site, in the same town, with a distance of the other one.
    pub fn maybe_same(&self, other: &Race) -> bool {
        let alike = || host(&self.page) == host(&other.page) && self.at.km(other.at) < 10 && self.distances().iter().any(|d| other.distances().contains(d));
        self.same(other) || self.same_days(other) && alike()
    }

    fn same_days(&self, other: &Race) -> bool {
        self.date <= other.last_day.unwrap_or(other.date) && other.date <= self.last_day.unwrap_or(self.date)
    }
}

// ---- what the agent found ----

/// Where the agent says one can enter a distance.
#[derive(Debug, Clone, Deserialize)]
pub struct DraftOpen {
    pub distance: Distance,
    pub quote: String,
}

/// A day, or nothing: "".
fn day<'de, D: Deserializer<'de>>(d: D) -> Result<Option<NaiveDate>, D::Error> {
    let said = Option::<String>::deserialize(d)?.filter(|s| !s.is_empty());
    said.map(|s| s.parse().map_err(serde::de::Error::custom)).transpose()
}

/// A race as the agent gives it.
#[derive(Debug, Clone, Deserialize)]
pub struct Draft {
    pub name: String,
    pub date: NaiveDate,
    #[serde(default, deserialize_with = "day")]
    pub last_day: Option<NaiveDate>,
    pub place: String,
    pub page: String,
    pub entry_page: String,
    #[serde(default, deserialize_with = "day")]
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
        for url in self.pages() {
            if is_calendar(&url) || host(&url).is_none() {
                no.push(tr!("races_not_the_organisers_page", page = url));
                continue;
            }
            // A wall that asks for a password and says nothing of the race hides its form.
            let wall = |page: &&Page| page.login && !names_year(page, self.date);
            let Some(page) = pages.get(&url).and_then(Read::page).filter(|page| !wall(page)) else {
                no.push(tr!("races_the_page_cant_be_read", page = url));
                continue;
            };
            // "Half marathon: sold out" is about nothing else, whatever the agent says.
            let this = |line: &String| {
                let said = fold(line);
                let named: Vec<Distance> = Distance::ALL.into_iter().filter(|d| d.named(&said)).collect();
                (!named.is_empty() || format!(" {said} ").contains(&format!(" {} ", fold(&name)))) && named.iter().all(|d| self.open.iter().any(|o| o.distance == *d)) && !names_another_year(&said, self.date)
            };
            let mut against: Vec<String> = closed(&page.text).iter().chain(&not_now(page, &name, self.date, today)).filter(|c| !self.not_about_it.contains(&c.id)).map(|c| format!("[{}] {}", c.id, c.words)).collect();
            if against.len() > 15 {
                against.splice(15.., ["…".to_string()]);
            }
            if let Some(line) = sold_out(page).into_iter().find(this).or_else(|| closed_day(page, self.date)) {
                no.push(tr!("races_it_says_sold_out", page = url, words = tidy(&line, 300)));
            } else if !against.is_empty() {
                no.push(tr!("races_these_words_stand_against_it", page = url, words = against.join(" | ")));
            }
            kept.insert(url, Kept::of(page, self.date, self.last_day));
        }
        if !kept.is_empty() && !kept.values().any(|p| p.day) {
            no.push(tr!("races_no_page_names_the_day", date = self.date));
        }
        let read: Vec<(&String, &Page)> = [&self.page, &self.entry_page].into_iter().filter_map(|url| Some((url, pages.get(url)?.page()?))).collect();
        let form = pages.get(&self.entry_page).and_then(Read::page).filter(|page| kept.contains_key(&self.entry_page) && page.form());
        // One enters somewhere else: there the last place may be gone while the organiser's page
        // still says "open".
        if form.is_none() && host(&self.entry_page) == host(&self.page) {
            let (here, elsewhere): (Vec<&str>, Vec<&str>) = read.iter().flat_map(|(url, page)| entry_links(url, page, *url == &self.entry_page)).partition(|to| host(to) == host(&self.page));
            let one_page = self.entry_page.trim_end_matches('/') == self.page.trim_end_matches('/');
            let mut there = if !elsewhere.is_empty() { elsewhere } else if one_page { here } else { vec![] };
            there.sort();
            there.dedup();
            if !there.is_empty() {
                no.push(tr!("races_one_enters_on_another_page", pages = there[..there.len().min(4)].join(", ")));
            }
        }
        // The organiser's words for each distance. The form itself has the distance to choose: "Prague
        // Marathon" on it doesn't say that one can still choose the marathon.
        let (on_form, to_choose) = (form.map(|page| unnamed(&page.shown(), &name)), form.map(choices).unwrap_or_default());
        let offers = |d: Distance| on_form.as_ref().is_some_and(|words| d.named(words));
        let mut open: Vec<Proof> = vec![];
        for o in self.open.iter().filter(|o| wanted.contains(&o.distance)) {
            if to_choose.iter().any(|l| names(l) || ["km", "k", "км"].iter().any(|unit| l.split(' ').any(|w| w == *unit))) && !to_choose.iter().any(|l| o.distance.may_be(l)) {
                no.push(tr!("races_the_form_has_other_distances", distance = o.distance.key(), page = self.entry_page));
            }
            let (words, said) = (tidy(&o.quote, 400), fold(&o.quote));
            // Only on its own pages: "Enter now" under its name on another race's page stays for ever.
            let fits = (8..=300).contains(&said.chars().count());
            let about = |(from, to): (NaiveDate, NaiveDate), day: Option<NaiveDate>, last: Option<NaiveDate>| day.is_some_and(|day| from <= last.unwrap_or(day) && day <= to);
            let wrong = |(from, to, until): &(NaiveDate, NaiveDate, bool)| *to < today && *until || *from > today && !about((*from, *to), Some(self.date), self.last_day) && !about((*from, *to), self.entries_until, None);
            // What the whole of its sentence says, wherever it stands.
            let another = |sentence: &String| {
                let said = unnamed(sentence, &name);
                !o.distance.named(&said) && (Distance::ALL.iter().any(|d| d.named(&said)) || of_others(&said)) || names_another_year(&said, self.date)
            };
            let proof = |(url, page): &(&String, &Page)| {
                let sentences = quoted(&page.shown(), &o.quote);
                let first = tidy(sentences.first()?, 400);
                // The line of the form itself, where the distance is there to choose, or a sentence.
                let choice = offers(o.distance) && (about_entries(&said) || *url == &self.entry_page && o.distance.named(&unnamed(&o.quote, &name)));
                Some(if !closed(&o.quote).is_empty() || sentences.iter().any(|s| denies(s, &name)) {
                    Err(tr!("races_the_whole_sentence_must_say", quote = first))
                } else if sentences.iter().any(another) {
                    Err(tr!("races_the_quote_is_about_another", quote = first, distance = o.distance.key(), year = self.date.year()))
                } else if !names_year(page, self.date) {
                    // Last year's "entries are open" stays on many a page.
                    Err(tr!("races_the_page_doesnt_name_the_year", page = url, year = self.date.year()))
                } else if !choice && !(about_entries(&said) && says_open(&said)) {
                    Err(tr!("races_a_button_proves_something_only", quote = words))
                } else if let Some((day, ..)) = sentences.iter().flat_map(|s| days(s, self.date)).find(wrong) {
                    Err(tr!("races_the_quote_names_a_day", quote = first, date = day))
                } else {
                    Ok(Proof { distance: o.distance, page: url.to_string(), words: sentences[0].clone() })
                })
            };
            // It may stand on both pages, and prove something on one of them.
            match read.iter().filter(|_| fits).filter_map(proof).reduce(Result::or) {
                Some(Ok(proof)) => open.push(proof),
                Some(Err(why)) => no.push(why),
                None => no.push(tr!("races_the_quote_isnt_on_the_page", quote = words)),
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
        let about: Vec<String> = read.iter().flat_map(|(_, page)| { let shown = page.shown(); sentences(&shown).into_iter().map(|at| shown[at].to_string()).collect::<Vec<_>>() }).filter(|s| about_entries(&fold(s))).collect();
        let ends = about.iter().flat_map(|s| days(s, self.date)).filter(|(_, last, until)| *until && (today..self.date).contains(last)).map(|(_, last, _)| last).min();
        Ok(Race { name, date: self.date, last_day, place, page: self.page.clone(), until: self.entries_until, ends, photos, open, pages: kept, calendar, shut: vec![], said_open: BTreeSet::new(), stale: false, lost: BTreeMap::new(), at, found: now, checked: now })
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
        // What was sold out and isn't saved now is still sold out when its news leave the page.
        race.lost = old.lost.clone();
        if !old.shut.is_empty() {
            race.lost.extend(old.distances().into_iter().map(|d| (d, old.said_open.clone())));
        }
        race.lost.retain(|d, _| !race.open.iter().any(|o| o.distance == *d));
    }
    races.push(race);
    races.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));
    let known: Vec<usize> = (0..races.len()).filter(|i| races[*i].shut.is_empty()).collect();
    if known.len() > MAX_RACES {
        races.remove(known.into_iter().min_by_key(|i| (races[*i].checked, std::cmp::Reverse(*i))).expect("races"));
    }
    old.is_none()
}

/// Whether any of its pages names the town of `place`: where a race is, isn't the agent's to say.
pub fn names_town(pages: &HashMap<String, Read>, place: &str) -> bool {
    let mut name = fold(geo::name_of(place));
    // "Jesenice", but "v Jesenici".
    if name.chars().count() > 4 {
        name.pop();
    }
    let name = format!(" {name}");
    pages.values().filter_map(Read::page).any(|p| format!(" {} {}", fold(&p.title), fold(&p.text)).contains(&name))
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
    /// The day of this edition, and where it is.
    pub day: Option<NaiveDate>,
    pub at: Option<Point>,
}

pub fn calendar_race(html: &str) -> InCalendar {
    let official = html.split("<a ").skip(1).filter_map(|a| a.split('>').next()).find(|a| a.contains("data-out=\"website\"")).and_then(|a| Some(a.split("href=\"").nth(1)?.split('"').next()?.replace("&amp;", "&")));
    let event = data(html).find(|event| point(event).is_some()).unwrap_or_default();
    let day = event["startDate"].as_str().and_then(|day| day.get(..10)?.parse().ok());
    InCalendar { official, closed: html.contains("race-status-banner-"), day, at: point(&event) }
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

    /// The same as an entry form.
    fn form(text: &str) -> Read {
        Read::Page(Page { text: format!("{text}\n{LONG}"), fields: 10, ..Page::default() })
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
        pages(&[(ORG, page("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!")), (FORM, form("Přihláška na závod 2027, půlmaraton: vyplňte jméno"))])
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
    fn what_is_sold_out_cant_be_explained_away() {
        let all = |line: &str, distances: &[Distance]| {
            let text = format!("15. května 2027\nPůlmaraton a 10 km: registrace otevřena!\n{line}\n{LONG}");
            let open = distances.iter().map(|d| DraftOpen { distance: *d, quote: "Půlmaraton a 10 km: registrace otevřena".into() }).collect();
            check(&Draft { open, not_about_it: closed(&text).into_iter().map(|c| c.id).collect(), ..draft() }, &pages(&[(ORG, Read::Page(Page { text, ..Page::default() })), (FORM, page("Přihláška"))]))
        };
        for (line, half, both) in [
            ("Půlmaraton: VYPRODÁNO", false, false), ("[data: Half sold out]", false, false), ("Běh kolem řeky je vyprodán", false, false),
            // What a script may show, and the button one can't press any more.
            ("\u{e000}Půlmaraton: vyprodáno\u{e001}", false, false), ("\u{e004}Půlmaraton: vyprodáno\u{e001}", false, false),
            // About the other one, an earlier year, something else.
            ("10 km: vyprodáno", true, false), ("10 km je vyprodáno, půlmaraton má volná místa", true, false), ("Půlmaraton 2026 byl vyprodán", true, true), ("Vyprodáno", true, true), ("Trička: vyprodáno", true, true),
            // A condition.
            ("Půlmaraton: registrace běží až do úplného vyprodání", true, true), ("Once the half marathon is sold out, we open a waiting list", true, true),
        ] {
            assert_eq!((all(line, &[Distance::Half]).is_ok(), all(line, &[Distance::Ten, Distance::Half]).is_ok()), (half, both), "{line}");
        }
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
            "Melde dich so schnell wie möglich an", "Die Onlineanmeldung ist bis zum Erreichen der Teilnehmendenlimits geöffnet", "Entries are open until the limit is reached", "Die Anmeldung ist offen, solange Plätze da sind",
            "Inscriptions ouvertes dans la limite des places disponibles", "Registrace je otevřena, dokud jsou volná místa"] {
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
    fn a_button_proves_something_only_with_its_form() {
        let button = Draft { open: vec![DraftOpen { distance: Distance::Half, quote: "Půlmaraton Registrovat".into() }], ..draft() };
        let with = |form: Read| pages(&[(ORG, page("15. května 2027 Půlmaraton: registrovat\nPůlmaraton 21,1 km: registrace otevřena")), (FORM, form)]);
        let race = check(&button, &with(form("Přihláška: 10 km, půlmaraton"))).unwrap();
        // The form has gone: there is no more entering.
        assert_eq!(race.clone().check(&with(page("Přihláška: 10 km, půlmaraton")), 2000), Check::Closed);
        // One that can't be read may say that the last place is gone: no words of the organiser help.
        let login = |text: &str| match page(text) { Read::Page(p) => Read::Page(Page { login: true, fields: 2, ..p }), read => read };
        for form in [Read::Silent("JavaScript".into()), Read::Gone, Read::Page(Page { text: "Loading…".into(), ..Page::default() }), login("Přihlaste se: e-mail, heslo")] {
            assert!(check(&button, &with(form.clone())).is_err() && check(&draft(), &with(form.clone())).is_err(), "{form:?}");
        }
        // It can be read and is no form: "Register" stays on the page for ever, a sentence is kept up.
        for page in [page("Přihláška: 10 km, půlmaraton"), login("Registrace 2027, 21. 1.: přihlaste se k účtu. Deutsch, Polski, social media")] {
            assert!(check(&button, &with(page.clone())).is_err() && check(&draft(), &with(page.clone())).is_ok(), "{page:?}");
        }
        let same = Draft { entry_page: ORG.into(), ..button.clone() };
        assert!(check(&same, &with(Read::Gone)).is_err());
        assert!(check(&same, &pages(&[(ORG, form("15. května 2027 Půlmaraton Registrovat"))])).is_ok());
        // The name of the race offers nothing, and a half marathon is no marathon.
        let named = Draft { name: "Pražský půlmaraton".into(), ..button.clone() };
        assert!(check(&named, &with(form("Pražský půlmaraton: přihláška"))).is_err() && check(&named, &with(form("Pražský půlmaraton: přihláška na 21 km"))).is_ok());
        for (text, all) in [("half marathon 10 km", &[Distance::Ten, Distance::Half][..]), ("pulmaraton maraton", &[Distance::Half, Distance::Marathon]), ("42 195 m", &[Distance::Marathon]), ("полумарафон", &[Distance::Half]), ("ημιμαραθωνιος", &[Distance::Half]), ("110 km", &[])] {
            assert_eq!(Distance::ALL.into_iter().filter(|d| d.named(text)).collect::<Vec<_>>(), all, "{text}");
        }
        // A line of the form is enough, with the years of birth that may enter: elsewhere it proves nothing.
        let line = |distance, quote: &str| Draft { open: vec![DraftOpen { distance, quote: quote.into() }], ..draft() };
        let lines = "Přihláška 2027\n10 km ročník 2012 a starší 499 Kč\n21,1 km ročník 2012 a starší 899 Kč";
        let half = line(Distance::Half, "21,1 km ročník 2012 a starší 899 Kč");
        assert!(check(&half, &with(form(lines))).is_ok() && check(&half, &with(page(lines))).is_err());
        assert!(check(&line(Distance::Half, "10 km ročník 2012 a starší 499 Kč"), &with(form(lines))).is_err());
        // The organiser's page has the same line.
        let both = pages(&[(ORG, page(&format!("15. května 2027\n{lines}"))), (FORM, form(lines))]);
        assert_eq!(check(&half, &both).unwrap().open[0].page, FORM);
        // The organiser's own page has to be there in any case.
        let mut no_page = open_pages();
        no_page.insert(ORG.into(), Read::Silent(String::new()));
        assert!(check(&draft(), &no_page).is_err());
    }

    #[test]
    fn the_page_where_one_enters_must_be_given() {
        let here = Draft { entry_page: ORG.into(), ..draft() };
        let Read::Page(org) = page("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!") else { panic!() };
        let with = |words: &str, to: &str| Page { links: vec![(words.into(), to.into())], ..org.clone() };
        for (words, to, other) in [
            ("Registrace", FORM, true), ("Hier klicken", "https://my.raceresult.com/439377/registration", true), ("Jetzt anmelden", "https://www.beh.cz/anmeldung", true),
            // Only its address says it, a site for entries, a frame.
            ("Clique aqui!", "https://meia.inscricoes.maratonaportugal.com/default.aspx?prova_id=3767", true), ("21 km", "https://www.njuko.com/beh", true), ("[frame]", "https://docs.google.com/forms/d/e/1FA/viewform", true), ("[frame]", "https://beh.example.com/2027", true),
            ("Runner's Area", "https://register.beh.com/in", false), ("[frame]", "https://www.youtube.com/embed/1", false), ("njuko", "https://www.njuko.com/", false),
            ("Registrace: výsledky", "https://vysledky.cz/beh", false), ("Anmeldung zum Newsletter", "https://mail.com/beh", false), ("Registrovat se", "https://www.beh.cz/uzivatel/novy", false), ("Registrace na místě", "https://www.beh.cz/rad.pdf", false), ("Mapa", "https://mapy.cz/beh", false),
        ] {
            let found = check(&here, &pages(&[(ORG, Read::Page(with(words, to)))]));
            assert_eq!(found.is_err(), other, "{words}");
            assert!(found.is_ok() || found.unwrap_err()[0].contains(to), "{words}");
            // Given, or right here.
            assert!(check(&draft(), &pages(&[(ORG, Read::Page(with(words, to))), (FORM, page("Přihláška"))])).is_ok());
            assert!(check(&here, &pages(&[(ORG, Read::Page(Page { fields: 10, ..with(words, to) }))])).is_ok());
        }
    }

    #[test]
    fn a_quote_counts_with_its_whole_sentence() {
        let org = |line: &str| pages(&[(ORG, page(&format!("15. května 2027\n{line}\nDalší informace"))), (FORM, page("Přihláška"))]);
        let quoted = |quote: &str, line: &str| check(&Draft { open: vec![DraftOpen { distance: Distance::Half, quote: quote.into() }], ..draft() }, &org(line));
        for (quote, line, ok) in [
            ("Registration for the half marathon is open", "Registration for the half marathon is open!", true),
            ("Registration for the half marathon is open", "Registration for the half marathon is open to charity runners only", false),
            ("Registrace na půlmaraton je otevřena", "Registrace na půlmaraton je otevřena od 1. března 2027", false),
            ("Registrace je otevřena", "Přeregistrace je otevřena", false),
            ("Registrace je otevřena", "Registrace je otevřena. Na místě se nelze přihlásit, kapacita je 500 běžců.", true),
            ("Registrace přes web je možná (nižší startovné).", "Registrace přes web je možná (nižší startovné). Registrace na místě je možná jen v sobotu.", true),
            ("registrace na 24. ročník jsou spuštěny", "Od pondělí registrace na 24. ročník jsou spuštěny.", true),
            // What opens later, the race itself may be later.
            ("Registration will be open soon", "Registration will be open soon", false), ("Die Anmeldung ist ab Februar 2027 möglich", "Die Anmeldung ist ab Februar 2027 möglich", false),
            ("Entries for the race, which will take you through the town, are open", "Entries for the race, which will take you through the town, are open", true),
            // Another distance, another year, none at all.
            ("10 km: registrace otevřena", "10 km: registrace otevřena", false), ("Registration for the marathon is open", "Registration for the marathon is open", false),
            ("Registrace na ročník 2026 je otevřena", "Registrace na ročník 2026 je otevřena", false), ("Registrace na závod, který běháme od roku 2015, je otevřena", "Registrace na závod, který běháme od roku 2015, je otevřena", true), ("Registrace na sezónu 2026/27 je otevřena", "Registrace na sezónu 2026/27 je otevřena", true),
            ("Půlmaraton a 10 km: registrace otevřena", "Půlmaraton a 10 km: registrace otevřena", true),
            // For others, unless it is for these too; and a condition.
            ("Registration is open", "Registration is open for volunteers", false), ("Registrace štafet je otevřena", "Registrace štafet je otevřena", false), ("Registration for last year's finishers is open", "Registration is open. Registration for last year's finishers is open", false),
            ("Registrace na půlmaraton i štafety je otevřena", "Registrace na půlmaraton i štafety je otevřena", true),
            ("registration is open", "So you ask: registration is open?", false), ("registration is open", "Once registration is open, you will find the link here", false), ("die Anmeldung geöffnet ist", "Sobald die Anmeldung geöffnet ist, sagen wir es euch", false),
        ] {
            let found = quoted(quote, line);
            assert_eq!(found.is_ok(), ok, "{quote} | {line}: {found:?}");
        }
        // The organiser makes it longer later on.
        let open = "Registration for the half marathon is open";
        let race = quoted(open, open).unwrap();
        assert_eq!((race.clone().check(&org(open), 2000), race.clone().check(&org(&format!("{open} to charity runners only")), 2000)), (Check::Open, Check::Closed));
    }

    #[test]
    fn the_words_of_real_pages_still_prove_it() {
        for quote in [
            "Ab sofort ist die Anmeldung für den Lahntallauf 2027 freigeschaltet und ihr könnt euch hier anmelden.", "Die Online-Anmeldung ist ab sofort geöffnet", "Ab sofort ist das Anmeldeportal für den 17. Tangermünder Elbdeichmarathon offiziell geöffnet.",
            "Seit dem 11. November 2026 ist die Anmeldung für den 18. Klingenthal Salzkotten Marathon geöffnet.", "Das Anmeldeportal für unsere Jubiläumsveranstaltung, den 25. Remmers-Hasetal-Marathon, ist geöffnet", "Seit dem 18. Dezember 2026 ist die Anmeldung für den 23. Magdeburg Marathon eröffnet!",
            "Registrace jsou otevřeny.", "REGISTRACE SPUŠTĚNA", "Registrace na rok 2027 zahájena", "jsme zahájili registraci na Nymburský půlmaraton a desítku", "Registrace na 47. Pečeckou desítku MJK 2027 již běží, registrovat se můžete na www.sportt.cz",
            "registrace na 24. ročník a tím i na první akci Modřanského běžeckého trojboje 2027 jsou spuštěny.", "Registrace na všechny tratě NN Prague Run 2027 probíhá výhradně online přes registrační systém Eventreg.cz.", "ČSOB Bratislava Marathon 2027 - registrácia je otvorená!",
            "Registrácia na ďalší ročník, ktorý bude 18. septembra 2027, je otvorená.", "REGISTRATIONS NOW OPEN", "Die Anmeldung für den 20. Leuchtturmlauf ist geöffnet!", "Anmeldung ist geöffnet!", "Marathon (0,00 €) 12 Plätze frei",
        ] {
            let said = fold(quote);
            assert!(about_entries(&said) && says_open(&said) && !denies(quote, "Elbdeichmarathon") && closed(quote).is_empty(), "{quote}");
        }
    }

    #[test]
    fn anything_new_on_its_pages_hides_a_race() {
        let org = |more: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\nZbývá 57 míst\nPůlmaraton\n{more}\nDalší informace o trati"))), (FORM, page("Přihláška"))]);
        let race = check(&draft(), &org("")).unwrap();
        let found = |more: &str| race.clone().check(&org(more), 2000);
        for (more, check) in [
            ("", Check::Open), ("Tento web používá cookies i k registraci návštěv", Check::Open), ("© 2028 Registrace běhů", Check::Open), ("květen 2028", Check::Open),
            ("Jan Novák | 1985 | SK Nymburk", Check::Open),
            // In words of no list: any of them may say it.
            ("Trať vede kolem řeky a zpátky, v cíli na všechny čeká teplý čaj a polévka", Check::Closed),
            ("Registrační formulář už neuvidíte, děkujeme všem, kdo s námi letos na jaře poběží", Check::Closed), ("do dalšího roku", Check::Closed), ("Je to za námi!", Check::Closed), ("Půlmaraton", Check::Closed), ("❌", Check::Closed),
        ] {
            assert_eq!(found(more), check, "{more}");
        }
        let fewer = |line: &str| race.clone().check(&pages(&[(ORG, match &org("")[ORG] { Read::Page(p) => Read::Page(Page { text: p.text.replace("Zbývá 57 míst", line), ..p.clone() }), _ => panic!() }), (FORM, page("Přihláška"))]), 2000);
        assert_eq!((fewer("Zbývá 12 míst"), fewer("Zbývá 0 míst")), (Check::Open, Check::Closed));
        // A page that sold something doesn't any more.
        let shop = |sells: bool| match &org("")[ORG] { Read::Page(p) => pages(&[(ORG, Read::Page(Page { sells, ..p.clone() })), (FORM, page("Přihláška"))]), _ => panic!() };
        let race = check(&draft(), &shop(true)).unwrap();
        assert_eq!((race.clone().check(&shop(true), 2000), race.clone().check(&shop(false), 2000)), (Check::Open, Check::Closed));
    }

    #[test]
    fn a_last_day_on_the_page_ends_it() {
        let today = day("2027-01-02");
        let org = |more: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{more}"))), (FORM, page("Přihláška"))]);
        for (more, ends) in [("", None), ("Online registrace do 5. května 2027, na místě do startu.", Some("2027-05-05")), ("Startovné 390 Kč do 31. 1., 450 Kč do 30. 4.", Some("2027-01-31")), ("Registrace do 31. 12. 2026 za 300 Kč, do 31. 1. 2027 za 400 Kč", Some("2027-01-31")), ("Trať otevřeme do 5. 5. 2027", None)] {
            let race = check(&draft(), &org(more)).unwrap();
            assert_eq!(race.ends, ends.map(day), "{more}");
            assert!(race.shown(1000, today) && race.shown(1000, race.ends.unwrap_or(today)) && ends.is_none_or(|last| !race.shown(1000, day(last).succ_opt().unwrap())), "{more}");
        }
        // All of them are over, and the form may still stand there: of a price step, says the agent.
        for more in ["Uzávěrka přihlášek je 31. 12. 2026. V den závodu se přihlásit nedá.", "Přihlášky přijímáme do 31. prosince 2026", "Zvýhodněné startovné do 31. 12. 2026"] {
            let no = check(&draft(), &org(more)).unwrap_err();
            let id = no[0].split(['[', ']']).nth(1).unwrap().to_string();
            assert!(no.len() == 1 && check(&Draft { not_about_it: vec![id], ..draft() }, &org(more)).is_ok(), "{no:?}");
        }
    }

    #[test]
    fn a_last_day_is_known_in_many_words() {
        for line in [
            "Konec on-line přihlašování | 26.02.2027 21:00", "Uzávěrka online registrace je v pátek 26. února 2027.", "Meldeschluss | 26.02.2027", "Die Anmeldung schließt allerspätestens am 26. Februar 2027", "Anmeldezeitraum: 01.10.2026 – 26.02.2027",
            "Entries close at midnight on Friday 26 February 2027", "Registration deadline: February 26, 2027", "Inscriptions jusqu'au vendredi 26 février 2027", "Las inscripciones terminan el 26 de febrero de 2027", "Inschrijven kan tot en met vrijdag 26 februari 2027", "Zapisy zamykamy 26 lutego 2027 r.",
            "Nevezési határidő: 2027. február 26.", "Nevezés 2027. február 26-ig", "Ilmoittautuminen 26.2.2027 mennessä", "Εγγραφές έως 26 Φεβρουαρίου 2027", "Регистрация открыта до 26 февраля 2027 года", "Rok za prijavu je 26. 2. 2027", "Tilmelding senest 26. februar 2027",
        ] {
            let found = check(&draft(), &pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{line}"))), (FORM, page("Přihláška"))]));
            assert_eq!(found.map(|race| race.ends), Ok(Some(day("2027-02-26"))), "{line}");
        }
    }

    #[test]
    fn entries_that_open_later_are_refused() {
        let org = |line: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{line}"))), (FORM, page("Přihláška"))]);
        for (line, ok) in [
            ("Registrace od 1. února 2027", false), ("Anmeldung: 01.02.2027 – 30.04.2027", false), ("Registration will begin on January 14, 2027", false), ("Entries open 1 March", false), ("Entries Open", true), ("Registration open from 1 October 2026 until 30 April 2027", true), ("Online přihlášky zatím nejsou otevřené", false), ("Přihlášky se otevřou 14. ledna", false),
            // It has begun, is about money or about the day of the race.
            ("Registrace od 1. října 2026", true), ("Registrace byla spuštěna 1. 12. 2026", true), ("Registrace od 1. února 2027 za 450 Kč", true), ("Registrace na místě 15. 5. 2027 od 8:00", true), ("Registrace: 1. 10. 2026 – 30. 4. 2027", true),
        ] {
            assert_eq!(check(&draft(), &org(line)).is_ok(), ok, "{line}");
        }
        // The day alone in its line says it of the race, whatever the agent says.
        for (line, ok) in [("15 May 2027 – Closed", false), ("15 May 2027 – Road along the river closed", true)] {
            let known = Draft { not_about_it: closed(line).into_iter().map(|c| c.id).collect(), ..draft() };
            assert_eq!(check(&known, &org(line)).is_ok(), ok, "{line}");
        }
    }

    #[test]
    fn a_race_that_closed_in_any_words_stays_closed() {
        let org = |line: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{line}"))), (FORM, page("Přihláška"))]);
        let race = check(&draft(), &org("")).unwrap();
        for (pages, closed, stale) in [
            (org("Startovní čísla už hledejte jen u kamarádů"), Check::Closed, true), (org("Mostem letos neprojdete"), Check::Closed, false), (org(""), Check::Open, false),
            // All that is left of the form.
            (pages(&[(ORG, org("")[ORG].clone()), (FORM, Read::Page(Page { text: "Přihlášky už neuvidíte".into(), ..Page::default() }))]), Check::Closed, true),
        ] {
            let mut now = race.clone();
            assert_eq!((now.check(&pages, 2000), now.stale), (closed, stale), "{pages:?}");
        }
    }

    #[test]
    fn a_form_says_what_one_can_choose() {
        // The distance stands on it in any case.
        let form = |html: &str| Read::Page(crate::page::read(&format!("<p>Přihláška 2027</p>{html}{}<p>Tričko Půlmaraton 790 Kč</p><p>{LONG}</p>", "<input>".repeat(7))));
        let at = |html: &str| pages(&[(ORG, page("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!")), (FORM, form(html))]);
        let list = "<a href=\"https://prihlasky.cz/2027/koupit\">Přihlásit</a><select><option>Vyberte<option>10 km<option>Půlmaraton</select>";
        let race = check(&draft(), &at(list)).unwrap();
        assert_eq!(race.clone().check(&at(list), 2000), Check::Open);
        for (was, is) in [("<option>Půlmaraton", ""), ("<option>Půl", "<option disabled>Půl"), ("<a ", "<a class=disabled "), ("koupit", "poradnik")] {
            assert_eq!(race.clone().check(&at(&list.replace(was, is)), 2000), Check::Closed, "{is}");
        }
        for (html, ok) in [
            ("<select><option>10 km</select>", false), ("<select><option>Muž<option>Žena</select>", true), ("<select><option>10 km<option>Minipůlmaraton</select>", false),
            ("<label><input type=radio> 10 km</label><label><input type=radio> Půlmaraton</label>", true), ("<label>Půlmaraton <input type=radio></label><label>10 km <input type=radio></label>", true),
            ("<label><input type=radio> 10 km</label><label><input type=radio disabled> Půlmaraton</label>", false), ("<table><tr><td><input type=radio><td>10 km</table>", false),
        ] {
            let known = Draft { not_about_it: closed(&form(html).page().unwrap().text).into_iter().map(|c| c.id).collect(), ..draft() };
            assert_eq!(check(&known, &at(html)).is_ok(), ok, "{html}");
        }
    }

    #[test]
    fn the_town_of_a_race_stands_on_its_pages() {
        let pages = pages(&[(ORG, page("15. května 2027 poběžíme v Jesenici u Prahy")), (FORM, Read::Silent("Brno".into()))]);
        for (place, named) in [("Jesenice, Central Bohemia, Czechia", true), ("Praha, Czechia", true), ("Brno, Czechia", false), ("Jesen, Czechia", true), ("Esenice, Czechia", false)] {
            assert_eq!(names_town(&pages, place), named, "{place}");
        }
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
            ("b", "Přihláška na 15. 9. 2027 místo 15. 5. 2027: 10 km, půlmaraton", Check::Closed),
            ("b", "Přihláška na \u{e004}15. 5. 2027\u{e001}: 10 km, půlmaraton", Check::Closed),
        ] {
            assert_eq!(race.clone().check(&pages(&[(ORG, at("a", org)), (FORM, at(now_at, text))]), 2000), found, "{now_at} {text}");
        }
    }

    #[test]
    fn a_sold_out_race_comes_back_only_by_new_words() {
        let org = |more: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{more}"))), (FORM, page("Přihláška"))]);
        let mut old = check(&draft(), &org("")).unwrap();
        assert_eq!(old.check(&org("Novinky: je vyprodáno"), 2000), Check::Closed);
        assert_eq!(old.shut.len(), 1);
        // The news moved on, the old words stay.
        assert!(!check(&draft(), &org("")).unwrap().back(&old));
        let quote = |quote: &str| check(&Draft { open: vec![DraftOpen { distance: Distance::Half, quote: quote.into() }], ..draft() }, &org(&format!("{quote}\nDalší informace"))).unwrap();
        assert!(!quote("21,1 km: Registrace otevřena!").back(&old));
        assert!(quote("Uvolnili jsme 50 volných míst pro půlmaraton").back(&old) && quote("Registrace je znovu otevřena").back(&old));
        // They were about something else, as the agent says now.
        let about = Draft { not_about_it: old.shut.clone(), ..draft() };
        assert!(check(&about, &org("Novinky: je vyprodáno")).unwrap().back(&old));
        // New words on a page that wasn't read then: nobody knows how old they are.
        let other = Draft { entry_page: "https://www.beh.cz/en".into(), open: vec![DraftOpen { distance: Distance::Half, quote: "Registration is open".into() }], name: "Run around the river".into(), ..draft() };
        let other = check(&other, &pages(&[(ORG, page("15. května 2027")), ("https://www.beh.cz/en", page("2027: Registration is open"))])).unwrap();
        assert!(other.maybe_same(&old) && !other.back(&old));
        let elsewhere = Race { at: Point { lat: 49.0, lon: 15.0 }, page: "https://www.beh.cz/jinde".into(), ..other.clone() };
        assert!(!elsewhere.maybe_same(&old) && !Race { page: "https://jiny.cz".into(), ..other }.maybe_same(&old));
        // Without any: a page was gone for a while.
        old.shut.clear();
        assert!(check(&draft(), &org("")).unwrap().back(&old));
    }

    #[test]
    fn a_distance_that_sold_out_is_remembered() {
        let both = "15. května 2027\nPůlmaraton 21,1 km: registrace otevřena\n10 km: registrace otevřena";
        let org = |more: &str| pages(&[(ORG, page(&format!("{both}\n{more}"))), (FORM, page("Přihláška"))]);
        let open = |distances: &[Distance]| Draft { open: distances.iter().map(|d| DraftOpen { distance: *d, quote: if *d == Distance::Ten { "10 km: registrace otevřena" } else { "Půlmaraton 21,1 km: registrace otevřena" }.into() }).collect(), ..draft() };
        let mut races = vec![check(&open(&[Distance::Ten, Distance::Half]), &org("")).unwrap()];
        let sold_out = org("Novinky: půlmaraton je vyprodán");
        assert_eq!(races[0].check(&sold_out, 2000), Check::Closed);
        // The agent saves the 10 km alone and says what the words are about. Then the news move on.
        let ten = check(&Draft { not_about_it: races[0].shut.clone(), ..open(&[Distance::Ten]) }, &sold_out).unwrap();
        assert!(ten.back(&races[0]) && !add(&mut races, ten));
        assert!(check(&open(&[Distance::Ten]), &org("")).unwrap().back(&races[0]));
        assert!(!check(&open(&[Distance::Ten, Distance::Half]), &org("")).unwrap().back(&races[0]));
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
            ("Entries are open in February 2027", "2027-05-15", None, false),
            ("Registration is open from 1 October to 31 December 2026", "2027-05-15", None, false),
            ("Registrace otevřena: 1. 10. – 31. 12. 2026", "2027-05-15", None, false),
            ("Registrace otevřena: 1. 10. 2026 – 30. 4. 2027", "2027-05-15", Some("2027-04-30"), true),
            ("Entries have been open since October 2026", "2027-05-15", None, true),
            ("Registrace na květen 2027 je otevřena", "2027-05-15", None, true),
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
    fn a_counter_is_news_only_when_it_is_full() {
        let id = |taken: u32| closed(&format!("Halbmarathon: {taken} von 800 Startplätzen belegt")).remove(0).id;
        assert_eq!(id(655), id(701));
        assert_ne!(id(655), id(800));
        let id = |waves: u32| closed(&format!("{waves} of 4 waves are sold out")).remove(0).id;
        assert_ne!(id(3), id(4));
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
        (race.until, race.ends) = (Some(day("2027-02-01")), Some(today));
        assert!(race.shown(1000, today) && !race.shown(1000, day("2027-01-03")));
        (race.until, race.ends) = (None, None);
        assert!(!race.shown(1000, day("2027-05-15")), "on its day it is too late");
    }

    #[test]
    fn one_distance_less_is_for_the_agent() {
        let mut both = draft();
        both.open.push(DraftOpen { distance: Distance::Ten, quote: "10 km: registrace otevřena".into() });
        let text = |ten: &str| pages(&[(ORG, page(&format!("15. května 2027\nPůlmaraton 21,1 km: Registrace otevřena!\n{ten}"))), (FORM, page("Přihláška"))]);
        let race = check(&both, &text("10 km: registrace otevřena")).unwrap();
        assert_eq!(race.distances(), [Distance::Ten, Distance::Half]);
        for ten in ["10 km: už jen na místě", ""] {
            assert_eq!(race.clone().check(&text(ten), 2000), Check::Closed, "{ten}");
        }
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
        // What a reviewer found missing: full or closed, off, for some, later.
        for text in [
            "Příjem přihlášek byl ukončen", "Na závod se již nelze registrovat", "Volných míst: 0", "Alle Startplätze sind belegt", "Das Kontingent ist erschöpft", "Halbmarathon: geschlossen", "All places have been sold", "All tickets sold", "Places left: 0", "Sales ended", "The registration deadline has passed",
            "Toutes les places sont prises", "Koniec zapisów", "Nevezés lezárva", "Ingen ledige plasser", "Слотов нет", "Závod se nekoná", "Závod je odložen na neurčito", "Der Lauf fällt aus", "The race will not take place", "De loop gaat dit jaar helaas niet door", "Letošní ročník jsme museli zrušit", "Půlmaraton: PLNO", "Kapacita závodu je plná", "Inscriptions indisponibles", "Регистрация недоступна",
            "Freie Startplätze: 0", "Свободных мест: 0", "Aucun dossard disponible", "Nessun pettorale disponibile", "Sin dorsales disponibles", "Registrace na seznam náhradníků je otevřena", "Zapisy na listę rezerwową otwarte", "Die Anmeldung für die Nachrückerliste ist offen", "Iscrizioni aperte per la lista di attesa", "Kapacita 2. vlny je naplněna",
        ] {
            assert!(!closed(text).is_empty(), "{text}");
        }
        for text in ["Registration is open with an access code", "Anmeldung mit Zugangscode möglich", "Entries still available via official tour operators", "Places available through our charity partners", "Registration for the draw is open", "Inscrições abertas para o sorteio", "Burza startovních čísel je otevřena", "Entry transfers are open", "Pre-registration is open",
            "Registrace na půlmaraton bude spuštěna v únoru 2027", "Les inscriptions seront ouvertes en février 2027", "Le iscrizioni saranno aperte da febbraio", "Zapisy zostaną otwarte w lutym 2027", "Регистрация будет открыта в феврале"] {
            assert!(denies(text, "Praha") || !closed(text).is_empty(), "{text}");
        }
        for text in ["Registrace otevřena", "Jetzt anmelden", "Inscriptions ouvertes", "Открыта регистрация", "Register now: 118 remaining places", "Die Strecke ist flach"] {
            assert_eq!(closed(text), [], "{text}");
            assert!(about_entries(&fold(text)) || text.starts_with("Die"), "{text}");
        }
        for text in ["Roads closed from 9:00\nRegistration open", "Registration closes on 10 March", "Ukončení registrace: 10. 3. 2027", "Конец регистрации 10 марта", "Full marathon: register now", "The currency can no longer be changed during the booking", "Reporter_new_2026.png"] {
            assert_eq!(closed(text), [], "{text}");
        }
        // A state alone in its cell or line, numbers that say the same, and what is switched off or
        // crossed out.
        for text in [
            "Half marathon | 9:00 | Full", "Půlmaraton | 9:00 | 650 Kč | uzavřena", "10 km – plno", "Halbmarathon: voll", "VOLL!", "19 September 2027 – Closed", "Semi | complet", "Полумарафон | закрыта", "Półmaraton | zamknięte",
            "Půlmaraton 350 / 350", "Obsazeno 500 z 500 míst", "Zapisanych 24 000/24.000", "Limit 500 | zapisanych 500", "Entries 1200 of 1200",
            "0 spaces left", "Halbmarathon | 9:00 | 0", "Free places: -2", "Auslastung Halbmarathon: 100 %", "Půlmaraton | 400 | 400", "Obsazeno | 400 | 400", "Maximum entries: 400\nRegistered runners: 400",
            "\u{e004}Half Marathon – £35\u{e001}", "Half marathon | 9:00 | \u{e004}Register\u{e001}",
        ] {
            assert_eq!(closed(text).len(), 1, "{text}");
        }
        for text in [
            "Full details of the half marathon", "Plné znění pravidel", "26 / 350 účastníků", "100/24 000 miejsc", "12/12", "2026/2027", "Registrace 500 Kč / 500 Kč", "Entries €500 or 500 on site", "Startovné 400 / 400 Kč", "Entries from 10 000 to 10 000 m",
            "Places left: 10", "Entry 99999999999999999999 / 99999999999999999999", "Registrace 1024x1024 foto", "M40-49Z40-49M50+Z50+ registrace", "gegevens die niet door de abonnee zijn aangevraagd", "Registrace | 500 | 500", "Half marathon: start at 0:30", "Free for children 0–3 years", "Triko: 100 % bavlna", "Startovné 400 Kč\nKauce za čip 400 Kč",
            "\u{e004}Register\u{e001}", "Half marathon \u{e004}900 Kč\u{e001} 700 Kč",
        ] {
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
        assert_ne!(ids("Kapacita 1. vlny je naplněna"), ids("Kapacita 2. vlny je naplněna"));
        assert_ne!(ids("First 300 places sold out"), ids("First 1500 places sold out"));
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
        assert_eq!(calendar_race(page), InCalendar { official: Some("https://www.beh.cz/?a=1&b=2".into()), closed: false, day: None, at: None });
        let event = item("a")["item"].to_string();
        let sold_out = calendar_race(&format!("<script type=\"application/ld+json\">{event}</script><div class=\"race-status-banner race-status-banner-sold-out\">"));
        assert!(sold_out.closed && sold_out.at == Some(Point { lat: 50.1, lon: 14.4 }) && sold_out.day == Some(day("2027-05-15")));
    }
}
