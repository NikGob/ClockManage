//! The coach of Sport, off until turned on: an AI with a face that looks for races one can still
//! enter (`crate::races`) and says how the training goes.
//!
//! Pure: its settings ([`Coach`]), what it keeps ([`Notes`], in `coach.json`), what it is told and
//! asked, and what the iPhone gets. `backend/src/coach.rs` runs it with the AI of Settings → AI.

use std::collections::BTreeMap;

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::{self, Ts, TzSpec, MIN};
use crate::i18n::tr;
use crate::meals::Failed;
use crate::races::{self, Distance, Race};
use crate::sport::{Journal, Sport, EFFORTS};
use crate::tr;

/// How often the coach may work, days.
pub const EVERY_DAYS: [u32; 5] = [1, 3, 7, 14, 30];
/// It works by itself only in these hours: its news rings on the iPhone.
const HOURS: std::ops::Range<u32> = 9 * 60..21 * 60;
/// Weeks of training it looks at.
const WEEKS: i64 = 12;
/// Races sent to the iPhone.
const FOR_PHONE: usize = 12;

/// The settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Coach {
    /// While off, it does nothing, goes nowhere and its tools are hidden.
    pub enabled: bool,
    /// How often it looks for races and at the training, one of [`EVERY_DAYS`].
    pub every_days: u32,
    /// The races wanted; one distance at least.
    pub distances: Vec<Distance>,
    /// Where they may be, in the user's own words; empty: around the city of the time zone.
    pub place: String,
    /// What the user tells the coach about themselves. Only the review gets it, not the search.
    pub about: String,
}

impl Default for Coach {
    fn default() -> Self {
        Self { enabled: false, every_days: 7, distances: Distance::ALL.to_vec(), place: String::new(), about: String::new() }
    }
}

impl Coach {
    pub fn normalize(&mut self) {
        if !EVERY_DAYS.contains(&self.every_days) {
            self.every_days = 7;
        }
        self.distances.sort();
        self.distances.dedup();
        if self.distances.is_empty() {
            self.distances = Distance::ALL.to_vec();
        }
        self.place = self.place.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(120).collect::<String>().trim_end().into();
        self.about = self.about.trim().chars().take(1000).collect();
    }

    /// Where the races may be. Empty only when nobody said and the time zone is a bare offset.
    pub fn near(&self, tz: TzSpec) -> String {
        if !self.place.is_empty() {
            return self.place.clone();
        }
        tz.iana_name().and_then(|name| name.rsplit_once('/')).filter(|(area, _)| *area != "Etc").map(|(_, city)| city.replace('_', " ")).unwrap_or_default()
    }
}

/// How the coach feels about the training: its face.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mood {
    Proud,
    Happy,
    #[default]
    Calm,
    Worried,
    Sleepy,
}

/// What the coach said.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Word {
    pub at: Ts,
    pub mood: Mood,
    pub headline: String,
    pub text: String,
    /// The next step.
    pub next: String,
    /// The page of the race it advises, one of those saved.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub race: Option<String>,
}

impl Word {
    /// As the agent gives it, or what is wrong with it.
    pub fn check(mut self, notes: &Notes, now: Ts) -> Result<Word, String> {
        let long = |name: &str, s: &mut String, max: usize| {
            *s = s.split_whitespace().collect::<Vec<_>>().join(" ");
            let len = s.chars().count();
            if len == 0 || len > max { Err(tr!("coach_the_words_dont_fit", name = name, max = max, len = len)) } else { Ok(()) }
        };
        long("headline", &mut self.headline, 70)?;
        long("text", &mut self.text, 600)?;
        long("next", &mut self.next, 200)?;
        if self.race.as_ref().is_some_and(|page| !notes.races.iter().any(|r| r.page == *page)) {
            return Err(tr("coach_race_must_be_a_saved_one").into());
        }
        self.at = now;
        Ok(self)
    }
}

/// What the coach is to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Job {
    /// Look for races.
    Races,
    /// Say how the training goes.
    Word,
}

/// What the coach keeps (`coach.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub races: Vec<Race>,
    pub word: Option<Word>,
    /// When it last worked by itself, or was turned on, and whether that came to nothing.
    pub worked: Option<Ts>,
    pub failed: Option<Failed>,
    /// When it last found out which races there are.
    pub looked: Option<Ts>,
}

impl Notes {
    /// The races that show: still open as far as anybody can know, of the distances and the place
    /// that are wanted now.
    pub fn shown(&self, cfg: &Coach, tz: TzSpec, now: Ts) -> Vec<&Race> {
        let (today, near) = (clock::local_date(now, tz), cfg.near(tz));
        self.races.iter().filter(|r| r.near == near && r.shown(now, today) && r.distances().iter().any(|d| cfg.distances.contains(d))).collect()
    }

    /// The day it works next by itself.
    pub fn next(&self, cfg: &Coach, tz: TzSpec) -> Option<NaiveDate> {
        // After a run that came to nothing it tries again the next day.
        let days = if self.failed.is_some() { 1 } else { cfg.every_days };
        Some(clock::local_date(self.worked?, tz) + Duration::days(days.into()))
    }

    pub fn due(&self, cfg: &Coach, tz: TzSpec, now: Ts) -> bool {
        HOURS.contains(&clock::minute_of_day(now, tz)) && self.next(cfg, tz).is_none_or(|day| day <= clock::local_date(now, tz))
    }

    /// Takes out the races that are over.
    pub fn tidy(&mut self, today: NaiveDate) {
        self.races.retain(|r| r.date > today);
    }
}

// ---- what the agent is told ----

/// The training of the last weeks in numbers.
pub fn training(journal: &Journal, cfg: &Sport, notes: &Notes, tz: TzSpec, now: Ts) -> Value {
    let today = clock::local_date(now, tz);
    let monday = |d: NaiveDate| d - Duration::days(d.weekday().num_days_from_monday().into());
    let first = monday(today) - Duration::days(7 * (WEEKS - 1));
    let done = || journal.visits.iter().filter(|v| v.to.is_some() && v.counts(now)).map(|v| (clock::local_date(v.from, tz), v));
    // By its Monday: the days with a workout, all minutes, the days skipped.
    let mut weeks: BTreeMap<NaiveDate, (Vec<NaiveDate>, i64, usize)> = (0..WEEKS).map(|w| (first + Duration::days(7 * w), Default::default())).collect();
    for (day, v) in done() {
        if let Some(week) = weeks.get_mut(&monday(day)) {
            if !week.0.contains(&day) {
                week.0.push(day);
            }
            week.1 += v.len(now) / MIN;
        }
    }
    for day in journal.skips.keys() {
        weeks.entry(monday(*day)).and_modify(|week| week.2 += 1);
    }
    let effort = |e: u8| ["easy", "normal", "hard", "all out"][EFFORTS.iter().position(|x| *x == e).unwrap_or(1)];
    let workouts: Vec<Value> = done()
        .filter(|(day, _)| *day >= first)
        .map(|(day, v)| json!({ "date": day, "what": if v.name.is_empty() { "gym" } else { &v.name }, "minutes": v.len(now) / MIN, "effort": v.effort.map(effort) }))
        .collect();
    let now_is = journal.overview(cfg, tz, now);
    let races: Vec<Value> = notes.shown(&cfg.coach, tz, now).iter().map(|r| json!({ "race": r.page, "name": r.name, "date": r.date, "place": r.place, "distances": r.distances(), "days_left": (r.date - today).num_days() })).collect();
    let skip = workouts.len().saturating_sub(40);
    json!({
        "today": today, "weekday": today.format("%A").to_string(), "goal_workouts_a_week": cfg.goal, "weeks_in_a_row_with_the_goal_met": now_is.streak,
        "workout_days": (0..7).filter(|d| cfg.days[*d]).map(|d| crate::config::WEEKDAYS[d]).collect::<Vec<_>>(),
        "first_workout_on_record": done().map(|(day, _)| day).min(),
        "weeks": weeks.iter().map(|(from, (days, minutes, skipped))| json!({ "from": from, "workout_days": days.len(), "minutes": minutes, "skipped": skipped, "still_going": *from == monday(today) })).collect::<Vec<_>>(),
        "workouts": workouts[skip..], "about_the_user": cfg.coach.about,
        "last_word": notes.word.as_ref().map(|w| json!({ "on": clock::local_date(w.at, tz), "headline": w.headline, "text": w.text, "next": w.next })),
        "races": races,
    })
}

/// What the agent is asked to do (English: the model reads it).
pub fn prompt(job: Job, lang: &str) -> String {
    let alone = "You run unattended inside ClockManage: nobody will answer questions.";
    match job {
        Job::Races => format!(
            "{alone} Find running races the user can still enter, for the Running tab of the app.\n\
             One rule stands above all others: a race that is sold out or closed must never be saved, and neither must one whose entries haven't opened yet or that is open only by ballot, \
             waiting list, charity, code, resale or a tour operator. What you can't tell, you leave out. Few races are fine, a wrong one is not.\n\
             1) Call get_races: the distances the user wants, the place in their own words, the days a race may be on, and what is saved already.\n\
             2) Collect candidates with find_races, a calendar of races by distance, country and month. Work out from the user's place which countries to ask for. If it is only a city: that city first, \
             then its country, then what can be reached from there in a few hours, the neighbouring countries' well-known races too. Ask for several months and every wanted distance, many searches in one turn. \
             If you can search the web, also look for races the calendar lacks, above all when it doesn't have the country.\n\
             3) Pick about 20 candidates: the near ones first, spread over the coming months and over the wanted distances, well-known races and small ones.\n\
             4) Read their pages with read_race_pages, 6 in a call and several calls in one turn. A link of the calendar gives the calendar's page together with the organiser's page it leads to. \
             From there read the organiser's page about entries and the page where one enters. \
             The answer lists `closed_words`: every place on a page that says sold out, full, closed, waiting list, not open yet and the like. Look at each of them and at the text around it. \
             When one is about a distance you want to save, that distance is out. When you can't tell what it is about, the race is out.\n\
             5) Save with add_races as soon as you have a few; what isn't saved when the time is up (10 minutes for everything) is lost. For every distance one can enter now give a `quote`: the organiser's own words, \
             copied from the page letter by letter, that say so, such as \"Registration for the half marathon is open\" or the line of the distance with its button to enter. \
             Mind the year: pages of last year stay online, and an \"entries are open\" that stands with last year's edition says nothing about this one.\n\
             Put into `not_about_it` the ids of closed words that are surely about something else: another distance, an earlier year, a price step that is over, a condition (\"until sold out\"), a menu. \
             Never put one there only to get a race through.\n\
             6) When a race is refused, the answer says why. Put right what is a matter of form (a better quote, the right page) and try once more; drop it when it may be closed.\n\
             Stop when about 12 races are saved or the candidates are used up. Write names of races and places as their organisers do."
        ),
        Job::Word => format!(
            "{alone} You are the user's coach in the Sport section: they see your face and read your words. Call get_training, then tell them how their training goes with set_coach_word, once.\n\
             Write in the language with the code \"{lang}\", to the user, warmly, plainly and politely (in Russian with «вы»), without emoji and exclamation marks in a row.\n\
             - Go only by what get_training says. It knows when the user trained, for how long and how hard it felt, and nothing else: no distances, paces or weights. Never invent any, and no illness or reasons either.\n\
             - Look at the last 4 weeks against the 4 before them and against the goal: how often, how long, how hard, how regular. The week marked still_going isn't over: don't count what is missing in it as missed.\n\
             - `headline`: the verdict in up to 60 characters. `text`: 2-4 short sentences, up to 450 characters, with the numbers that matter: what got better, what got worse. \
             `next`: one concrete step for the next days, up to 150 characters. Don't say again what last_word said.\n\
             - `mood` is your face: proud (the goal met several weeks in a row), happy (it goes well or gets better), calm (steady, or too little is known), worried (it is falling off), sleepy (no workout for two weeks or more).\n\
             - Few workouts on record: say that it is too early to judge, and what to do to have something to look at.\n\
             - `race`: if one of `races` fits the user's shape and the time left, put its link there and say why it fits. About 8 weeks of regular running are needed for 10 km, 12 for a half marathon and 16-20 for a marathon, \
             and more for a beginner. Gym workouts aren't running: if nothing shows that the user runs, advise 10 km at most, and no marathon. Leave it out if none fits.\n\
             - You are no doctor: if about_the_user speaks of pain, an injury or an illness, say to ask one, and advise nothing harder than now."
        ),
    }
}

/// What the search is to look for, and what is there already.
pub fn wishes(notes: &Notes, cfg: &Coach, tz: TzSpec, now: Ts) -> Value {
    let (today, near) = (clock::local_date(now, tz), cfg.near(tz));
    let saved: Vec<Value> = notes
        .races
        .iter()
        .filter(|r| r.near == near)
        .map(|r| json!({ "name": r.name, "date": r.date, "place": r.place, "page": r.page, "open": r.distances(), "state": if r.shown(now, today) { "open" } else { "closed or not known since the last check" } }))
        .collect();
    json!({ "distances": cfg.distances, "place": near, "place_said_by_the_user": !cfg.place.is_empty(), "from": today + Duration::days(7), "to": today + Duration::days(365), "today": today, "saved": saved })
}

// ---- what the app says ----

/// The news after a run: how many races are new and what the coach said.
pub fn news(notes: &Notes, new: usize, job: Option<Job>) -> (String, String) {
    let races = || if new > 0 { tr!("coach_new_races", n = new) } else { tr("coach_no_new_races").to_string() };
    match (&notes.failed, &notes.word) {
        (Some(f), _) => (tr("coach_the_coach_couldnt_do_it").into(), f.text.clone()),
        (None, Some(word)) if job != Some(Job::Races) => (word.headline.clone(), if new > 0 { format!("{} {}", races(), word.next) } else { word.next.clone() }),
        _ => (tr("coach_races").into(), races()),
    }
}

/// What the web app shows of the coach.
pub fn for_phone(notes: &Notes, cfg: &Coach, tz: TzSpec, now: Ts, at_work: Option<Job>) -> Value {
    let races: Vec<Value> = notes
        .shown(cfg, tz, now)
        .into_iter()
        .take(FOR_PHONE)
        .map(|r| json!({ "name": r.name, "date": r.date, "last_day": r.last_day, "place": r.place, "distances": r.distances(), "page": r.page, "photo": r.photos.first(), "until": r.until, "checked": r.checked }))
        .collect();
    json!({ "t": "coach", "word": notes.word, "races": races, "near": cfg.near(tz), "at_work": at_work, "failed": notes.failed.as_ref().map(|f| &f.text), "looked": notes.looked, "fresh": races::FRESH })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::races::Proof;
    use crate::sport::{By, Visit};

    const PRAGUE: TzSpec = TzSpec::Iana(chrono_tz::Europe::Prague);

    fn t(date: &str, hm: &str) -> Ts {
        clock::date_minute(date.parse().unwrap(), PRAGUE, clock::parse_hm(hm).unwrap())
    }

    fn race(name: &str, distance: Distance, near: &str, checked: Ts) -> Race {
        Race {
            name: name.into(), date: "2027-05-15".parse().unwrap(), last_day: None, place: "Praha".into(), page: format!("https://{name}.cz"), until: None, photos: vec!["https://a.cz/1.jpg".into()],
            open: vec![Proof { distance, page: format!("https://{name}.cz"), words: "Registrace otevřena".into() }], pages: Default::default(), calendar: None, near: near.into(), found: checked, checked,
        }
    }

    #[test]
    fn settings_stay_in_their_limits() {
        let mut c = Coach { every_days: 5, distances: vec![Distance::Marathon, Distance::Ten, Distance::Marathon], place: "  Brno  and\naround ".into(), about: "  I run \n twice a week ".into(), ..Coach::default() };
        c.normalize();
        assert_eq!((c.every_days, c.distances.clone(), c.place.as_str(), c.about.as_str()), (7, vec![Distance::Ten, Distance::Marathon], "Brno and around", "I run \n twice a week"));
        assert_eq!(c.near(PRAGUE), "Brno and around");
        c = Coach { distances: vec![], ..Coach::default() };
        c.normalize();
        assert_eq!(c.distances, Distance::ALL);
        assert_eq!((c.near(PRAGUE).as_str(), c.near(TzSpec::Iana(chrono_tz::America::Argentina::Buenos_Aires)).as_str(), c.near(TzSpec::Fixed(60)).as_str()), ("Prague", "Buenos Aires", ""));
        assert_eq!(c.near(TzSpec::Iana(chrono_tz::Etc::GMTMinus2)), "");
    }

    #[test]
    fn it_works_every_so_many_days_and_never_at_night() {
        let cfg = Coach::default();
        let mut n = Notes { worked: Some(t("2027-01-04", "23:30")), ..Notes::default() };
        for (date, hm, due) in [("2027-01-10", "12:00", false), ("2027-01-11", "08:59", false), ("2027-01-11", "09:00", true), ("2027-01-11", "21:00", false), ("2027-01-20", "15:00", true)] {
            assert_eq!(n.due(&cfg, PRAGUE, t(date, hm)), due, "{date} {hm}");
        }
        // It came to nothing: once more the next day.
        n.failed = Some(Failed::default());
        assert!(n.due(&cfg, PRAGUE, t("2027-01-05", "09:00")) && !n.due(&cfg, PRAGUE, t("2027-01-04", "20:00")));
    }

    #[test]
    fn only_what_is_wanted_now_shows() {
        let now = t("2027-01-04", "12:00");
        let notes = Notes { races: vec![race("ten", Distance::Ten, "Prague", now), race("marathon", Distance::Marathon, "Prague", now), race("brno", Distance::Ten, "Brno", now), race("old", Distance::Ten, "Prague", now - races::FRESH)], ..Notes::default() };
        let names = |cfg: &Coach| notes.shown(cfg, PRAGUE, now).iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&Coach::default()), ["ten", "marathon"]);
        assert_eq!(names(&Coach { distances: vec![Distance::Ten], ..Coach::default() }), ["ten"]);
        assert_eq!(names(&Coach { place: "Brno".into(), ..Coach::default() }), ["brno"]);
        let phone = for_phone(&notes, &Coach::default(), PRAGUE, now, None);
        assert_eq!((phone["races"].as_array().unwrap().len(), &phone["races"][0]["photo"], &phone["races"][1]["distances"]), (2, &json!("https://a.cz/1.jpg"), &json!(["marathon"])));
        let saved = wishes(&notes, &Coach::default(), PRAGUE, now);
        assert_eq!(saved["saved"].as_array().unwrap().iter().map(|r| r["state"] == "open").collect::<Vec<_>>(), [true, true, false]);
    }

    #[test]
    fn the_training_is_told_in_weeks() {
        let now = t("2027-01-06", "12:00");
        let visit = |date: &str, minutes: i64, effort| Visit { from: t(date, "18:00"), to: Some(t(date, "18:00") + minutes * MIN), start: By::Logged, end: By::Logged, effort, ..Visit::default() };
        let mut journal = Journal { visits: vec![visit("2026-09-01", 60, None), visit("2026-12-28", 60, Some(7)), visit("2026-12-28", 30, None), visit("2026-12-30", 90, None), visit("2027-01-05", 45, Some(2))], ..Journal::default() };
        journal.skips.insert("2027-01-01".parse().unwrap(), String::new());
        let told = training(&journal, &Sport { goal: 2, ..Sport::default() }, &Notes::default(), PRAGUE, now);
        let weeks = told["weeks"].as_array().unwrap();
        assert_eq!(weeks.len(), 12);
        assert_eq!(weeks[10], json!({ "from": "2026-12-28", "workout_days": 2, "minutes": 180, "skipped": 1, "still_going": false }));
        assert_eq!(weeks[11], json!({ "from": "2027-01-04", "workout_days": 1, "minutes": 45, "skipped": 0, "still_going": true }));
        assert_eq!(told["workouts"].as_array().unwrap().len(), 4, "the one of September is too old");
        assert_eq!((&told["workouts"][0]["effort"], &told["workouts"][1]["effort"], &told["first_workout_on_record"]), (&json!("hard"), &Value::Null, &json!("2026-09-01")));
        assert_eq!(told["weeks_in_a_row_with_the_goal_met"], 1);
    }

    #[test]
    fn a_word_fits_and_names_a_saved_race() {
        let notes = Notes { races: vec![race("ten", Distance::Ten, "Prague", 1)], ..Notes::default() };
        let word = Word { headline: " Going  well ".into(), text: "Twice a week.".into(), next: "Run on Friday.".into(), race: Some("https://ten.cz".into()), ..Word::default() };
        let ok = word.clone().check(&notes, 5).unwrap();
        assert_eq!((ok.at, ok.headline.as_str()), (5, "Going well"));
        for bad in [Word { text: String::new(), ..word.clone() }, Word { headline: "x".repeat(71), ..word.clone() }, Word { race: Some("https://other.cz".into()), ..word }] {
            assert!(bad.check(&notes, 5).is_err());
        }
    }

    #[test]
    fn the_news_says_what_came_of_the_run() {
        let mut n = Notes { word: Some(Word { headline: "Хорошая неделя".into(), next: "В среду — зал.".into(), ..Word::default() }), ..Notes::default() };
        assert_eq!(news(&n, 2, None), ("Хорошая неделя".into(), "Новых забегов: 2. В среду — зал.".into()));
        assert_eq!(news(&n, 0, Some(Job::Word)).1, "В среду — зал.");
        assert_eq!(news(&n, 2, Some(Job::Races)), ("Забеги".into(), "Новых забегов: 2.".into()));
        n.failed = Some(Failed { text: "Нет ключа".into(), ..Failed::default() });
        assert_eq!(news(&n, 2, None).1, "Нет ключа");
    }
}
