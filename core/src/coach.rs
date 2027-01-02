//! The coach of Sport, off until turned on: an AI with a face that looks for races near the user
//! that one can still enter (`crate::races`) and says how the training goes: the week against the
//! goal, and how steady the months are.
//!
//! Pure: its settings ([`Coach`]), what it keeps ([`Notes`], in `coach.json`), what it is told and
//! asked, and what the iPhone gets. `backend/src/coach.rs` runs it with the AI of Settings → AI.

use std::collections::BTreeMap;

use chrono::{Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::{self, Ts, TzSpec, MIN};
use crate::geo::Town;
use crate::i18n::tr;
use crate::meals::Failed;
use crate::page::fold;
use crate::races::{self, Distance, Race};
use crate::sport::{Journal, Sport, EFFORTS};
use crate::stats::week_monday;
use crate::tr;
use crate::webpush::MAX_PLAINTEXT;

/// How often the coach may look for races, days.
pub const EVERY_DAYS: [u32; 5] = [1, 3, 7, 14, 30];
/// How far from home a race may be, km in a straight line.
pub const KM: [u32; 5] = [25, 50, 100, 200, 500];
/// It works by itself only in these hours: its news rings on the iPhone.
const HOURS: std::ops::Range<u32> = 9 * 60..21 * 60;
/// Weeks of training it looks at, and months.
const WEEKS: i64 = 12;
const MONTHS: usize = 6;

/// The settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Coach {
    /// While off, it does nothing, goes nowhere and its tools are hidden.
    pub enabled: bool,
    /// How often it looks for races, one of [`EVERY_DAYS`]. At the training it looks every Monday.
    pub every_days: u32,
    /// The races wanted; one distance at least.
    pub distances: Vec<Distance>,
    /// A race may be up to one of [`KM`] from the user's address, or from the city of the time zone.
    pub km: u32,
    /// What the user tells the coach about themselves. Only the review gets it, not the search.
    pub about: String,
    /// The user's address, as far as it is set: a copy of `Config::address` that
    /// `Config::normalize` makes. Only its country and its point are filled in.
    #[serde(skip)]
    pub home: Option<Town>,
}

impl Default for Coach {
    fn default() -> Self {
        Self { enabled: false, every_days: 7, distances: Distance::ALL.to_vec(), km: 50, about: String::new(), home: None }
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
        self.km = KM.into_iter().find(|km| *km >= self.km).unwrap_or(KM[4]);
        self.about = self.about.trim().chars().take(1000).collect();
    }

    /// What the races are to be near: roughly the user's address, or the city of the time zone.
    /// Empty only without an address in a time zone that is a bare offset.
    pub fn near(&self, tz: TzSpec) -> String {
        if let Some(home) = &self.home {
            let at = home.at.rough();
            return format!("{}, {}", at.lat, at.lon);
        }
        tz.iana_name().and_then(|name| name.rsplit_once('/')).filter(|(area, _)| *area != "Etc").map(|(_, city)| city.replace('_', " ")).unwrap_or_default()
    }

    /// The order of the races, the best first: near and soon weighed together. The whole of `km`
    /// weighs as much as eight months.
    pub fn rank(&self, km: u32, today: NaiveDate, date: NaiveDate) -> i64 {
        i64::from(km) * 240 + (date - today).num_days() * i64::from(self.km)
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
        // The words stay when it is sold out.
        let said = format!(" {} ", fold(&format!("{} {} {}", self.headline, self.text, self.next)));
        if let Some(race) = notes.races.iter().find(|r| said.contains(&format!(" {} ", fold(&r.name)))) {
            return Err(tr!("coach_dont_name_the_race", name = race.name));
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

/// The city of the user's time zone as the map has it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Home {
    /// What was asked for ([`Coach::near`]), and in which language of the app.
    pub asked: String,
    pub lang: String,
    /// `None`: the map doesn't know it.
    pub town: Option<Town>,
}

/// What races were looked for last, and when.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Looked {
    pub at: Ts,
    /// Near what ([`Coach::near`]).
    pub city: String,
    pub km: u32,
    pub distances: Vec<Distance>,
}

impl Looked {
    pub fn of(cfg: &Coach, tz: TzSpec, at: Ts) -> Self {
        Self { at, city: cfg.near(tz), km: cfg.km, distances: cfg.distances.clone() }
    }
}

/// What the coach keeps (`coach.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Notes {
    pub home: Option<Home>,
    pub races: Vec<Race>,
    pub looked: Option<Looked>,
    pub word: Option<Word>,
    /// When it last worked by itself, or its settings were changed.
    pub tried: Option<Ts>,
    /// Why the last run came to nothing.
    pub failed: Option<Failed>,
}

impl Notes {
    /// What the races are to be near, or what stands in the way.
    pub fn home<'a>(&'a self, cfg: &'a Coach, tz: TzSpec) -> Result<&'a Town, String> {
        if let Some(home) = &cfg.home {
            return Ok(home);
        }
        let city = cfg.near(tz);
        if city.is_empty() {
            return Err(tr("address_add_your_address_first").into());
        }
        let home = self.home.as_ref().filter(|h| h.asked == city).ok_or_else(|| tr!("coach_looking_for_city_on_the_map", city = city))?;
        home.town.as_ref().ok_or_else(|| tr!("coach_the_map_doesnt_know_city", city = city))
    }

    /// "Up to 50 km from your address", "Prague, Czechia · up to 50 km", or what stands in the way.
    pub fn around(&self, cfg: &Coach, tz: TzSpec) -> String {
        match self.home(cfg, tz) {
            Ok(_) if cfg.home.is_some() => tr!("coach_up_to_km_from_your_address", km = cfg.km),
            Ok(town) => tr!("coach_city_up_to_km", city = town.full(), km = cfg.km),
            Err(why) => why,
        }
    }

    /// The races of the distances that are wanted now, as far from home as they may be.
    fn wanted(&self, cfg: &Coach, tz: TzSpec) -> Vec<&Race> {
        let Ok(home) = self.home(cfg, tz) else { return vec![] };
        self.races.iter().filter(|r| r.at.km(home.at) <= cfg.km && r.distances().iter().any(|d| cfg.distances.contains(d))).collect()
    }

    /// Of those the ones that show, the best first: still open as far as anybody can know.
    pub fn shown(&self, cfg: &Coach, tz: TzSpec, now: Ts) -> Vec<&Race> {
        let (today, home) = (clock::local_date(now, tz), self.home(cfg, tz).map(|home| home.at).unwrap_or_default());
        let mut races: Vec<&Race> = self.wanted(cfg, tz).into_iter().filter(|r| r.shown(now, today)).collect();
        races.sort_by_key(|r| cfg.rank(r.at.km(home), today, r.date));
        races
    }

    /// None shows, and of some nobody knows whether they still have places: their pages couldn't be
    /// read for too long.
    pub fn unchecked(&self, cfg: &Coach, tz: TzSpec, now: Ts) -> bool {
        let today = clock::local_date(now, tz);
        self.shown(cfg, tz, now).is_empty() && self.wanted(cfg, tz).iter().any(|r| r.checked > 0 && r.ahead(today))
    }

    /// When it last looked for all the races that are wanted now.
    pub fn looked(&self, cfg: &Coach, tz: TzSpec) -> Option<Ts> {
        let all = |l: &&Looked| l.city == cfg.near(tz) && l.km >= cfg.km && cfg.distances.iter().all(|d| l.distances.contains(d));
        self.looked.as_ref().filter(all).map(|l| l.at)
    }

    /// The day it does `job` next by itself: the review once a week is over, and nothing twice a day,
    /// whatever came of it.
    pub fn next(&self, job: Job, cfg: &Coach, tz: TzSpec, now: Ts) -> NaiveDate {
        let today = clock::local_date(now, tz);
        // A day still to come: the clock was wrong then.
        let day = |at: Option<Ts>| at.map(|at| clock::local_date(at, tz)).filter(|day| *day <= today);
        let done = match job {
            Job::Races => day(self.looked(cfg, tz)).map(|day| day + Duration::days(cfg.every_days.into())),
            Job::Word => day(self.word.as_ref().map(|w| w.at)).map(|day| week_monday(day) + Duration::days(7)),
        };
        day(self.tried).map(|day| day + Duration::days(1)).max(done).unwrap_or(today)
    }

    /// The day it does that by itself: one that the PC slept through is over.
    pub fn next_by_itself(&self, job: Job, cfg: &Coach, tz: TzSpec, now: Ts) -> NaiveDate {
        let late = clock::minute_of_day(now, tz) >= HOURS.end;
        self.next(job, cfg, tz, now).max(clock::local_date(now, tz) + Duration::days(late.into()))
    }

    /// What it is to do now by itself.
    pub fn due(&self, cfg: &Coach, tz: TzSpec, now: Ts) -> Vec<Job> {
        if !HOURS.contains(&clock::minute_of_day(now, tz)) {
            return vec![];
        }
        // Races are looked for only when it is known where.
        let can = |job: &Job| *job == Job::Word || self.home(cfg, tz).is_ok();
        [Job::Races, Job::Word].into_iter().filter(|job| can(job) && self.next(*job, cfg, tz, now) <= clock::local_date(now, tz)).collect()
    }

    /// Takes out the races that are over, and the coach's word with the race it advises: its text may
    /// speak of a race that nobody can enter any more.
    pub fn tidy(&mut self, today: NaiveDate) {
        self.races.retain(|r| r.date > today);
        let open = |page: &String| self.races.iter().any(|r| r.page == *page && r.checked > 0 && r.ahead(today));
        if self.word.as_ref().and_then(|w| w.race.as_ref()).is_some_and(|page| !open(page)) {
            self.word = None;
        }
    }
}

// ---- what the agent is told ----

/// The training of the last weeks in numbers.
pub fn training(journal: &Journal, cfg: &Sport, notes: &Notes, tz: TzSpec, now: Ts) -> Value {
    let today = clock::local_date(now, tz);
    let this = week_monday(today);
    let first = this - Duration::days(7 * (WEEKS - 1));
    let done = || journal.visits.iter().filter(|v| v.to.is_some() && v.counts(now)).map(|v| (clock::local_date(v.from, tz), v));
    // By its Monday: the days with a workout, all minutes, the days skipped.
    let mut weeks: BTreeMap<NaiveDate, (Vec<NaiveDate>, i64, usize)> = (0..WEEKS).map(|w| (first + Duration::days(7 * w), Default::default())).collect();
    for (day, v) in done() {
        if let Some(week) = weeks.get_mut(&week_monday(day)) {
            if !week.0.contains(&day) {
                week.0.push(day);
            }
            week.1 += v.len(now) / MIN;
        }
    }
    for day in journal.skips.keys() {
        weeks.entry(week_monday(*day)).and_modify(|week| week.2 += 1);
    }
    let effort = |e: u8| ["easy", "normal", "hard", "all out"][EFFORTS.iter().position(|x| *x == e).unwrap_or(1)];
    let workouts: Vec<Value> = done()
        .filter(|(day, _)| *day >= first)
        .map(|(day, v)| json!({ "date": day, "what": if v.name.is_empty() { "gym" } else { &v.name }, "minutes": v.len(now) / MIN, "effort": v.effort.map(effort) }))
        .collect();
    let now_is = journal.overview(cfg, tz, now);
    // Not the best first: that order would tell how far each is from the address.
    let mut races = notes.shown(&cfg.coach, tz, now);
    races.sort_by(|a, b| (a.date, &a.name).cmp(&(b.date, &b.name)));
    let races: Vec<Value> = races.iter().map(|r| json!({ "race": r.page, "name": r.name, "date": r.date, "distances": r.distances(), "days_left": (r.date - today).num_days() })).collect();
    let skip = workouts.len().saturating_sub(40);
    // Of the week in which the records begin nobody knows what came before them.
    let whole = |from: NaiveDate| done().any(|(day, _)| day < from);
    let last_week = weeks.get_key_value(&(this - Duration::days(7))).map(|(from, (days, ..))| (from, days.len(), days.len() as u32 >= cfg.goal));
    let last_week = last_week.filter(|(from, _, met)| *met || whole(**from)).map(|(_, days, met)| json!({ "workout_days": days, "goal": cfg.goal, "goal_met": met }));
    json!({
        "today": today, "weekday": today.format("%A").to_string(), "goal_workouts_a_week": cfg.goal, "weeks_in_a_row_with_the_goal_met": now_is.streak,
        "workout_days": (0..7).filter(|d| cfg.days[*d]).map(|d| crate::config::WEEKDAYS[d]).collect::<Vec<_>>(),
        "first_workout_on_record": done().map(|(day, _)| day).min(),
        "weeks": weeks.iter().map(|(from, (days, minutes, skipped))| json!({ "from": from, "workout_days": days.len(), "minutes": minutes, "skipped": skipped, "still_going": *from == this })).collect::<Vec<_>>(),
        "last_week": last_week,
        "months": journal.months(cfg.goal, tz, now, MONTHS).iter().map(|m| json!({ "month": m.first.format("%Y-%m").to_string(), "workout_days_by_week": m.weeks, "weeks_with_the_goal_met": m.met, "weeks_to_judge": m.of, "still_going": m.going })).collect::<Vec<_>>(),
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
            "{alone} Find running races near the user that they can still enter, for the Running tab of the app.\n\
             Two rules stand above all others. First: a race that is sold out or closed must never be saved, and neither must one whose entries haven't opened yet or that is open only by ballot, \
             waiting list, charity, code, resale or a tour operator. What you can't tell, you leave out. Few races are fine, a wrong one is not. \
             Second: only races within `km` of the user's home, in a straight line. Nobody travels farther for them, and the app refuses them.\n\
             1) Call get_races: the distances the user wants, `home` (their city, or only the country and where in it they live, to a tenth of a degree), how many km around it, the days a race may be on, and what is saved already. \
             The user doesn't see a saved race whose `state` isn't \"open\": read its pages first of all and save it again if one can enter.\n\
             2) Collect candidates with find_races, a calendar. Ask for the user's country first: it answers with its regions. Ask again with every region that lies at least partly within `km` of home. \
             When a border is nearer than that, do the same for the countries behind it, all of them in one turn. You get the races of the wanted distances within `km` or a little more, the best first: the near and soon ones. \
             If you can search the web, also look there for races near home that the calendar lacks, above all when it gives few or doesn't have the country.\n\
             3) Pick about 25 candidates from the top of that order, but some of every wanted distance, well-known races and small ones. When there are fewer, take them all. \
             Judge those you have found yourself the same way: a near race before a far one, and the sooner the better. Three or four months ahead is fine too; take later ones only when there are too few before.\n\
             4) Read their pages with read_race_pages, 6 in a call and several calls in one turn. A link of the calendar gives the organiser's page it leads to, or says that the race is sold out or closed. \
             From there read the organiser's page about entries and the page where one enters, on whatever site that is: \
             the last place may be gone there while the organiser's page still says \"open\". When it can't be read, the race is out. \
             Of a page in several languages take the one of its country: the others are often forgotten. \
             The answer lists `closed_words`: every place on a page that says sold out, full, closed, waiting list, not open yet and the like. Look at each of them and at the text around it. \
             When one is about a distance you want to save, that distance is out. When you can't tell what it is about, the race is out.\n\
             5) Save with add_races as soon as you have a few: what isn't saved when the time is up is lost. Each answer says how many minutes are left (`minutes_left`). For every distance one can enter now give a `quote`: the organiser's own words, \
             copied letter by letter from what a visitor sees on page or entry_page (never from [hidden: ...], [switched off: ...] or [data: ...]), that say so. The whole sentence counts, wherever its end stands: \
             \"Registration for the half marathon is open\" will do, and it won't when it goes on \"... to members only\", \"... from March\" or \"... until the limit is reached\". \
             The line of this distance in the form will do too, when entry_page is that form (`entry_form`: true): \"Enter now\" on any other page stays when the last place is gone. \
             Look for the last day of entries on both pages and give it as `entries_until`; when it is over, the race is out. A day in the quote has to be that day or the day of the race.\n\
             Mind the year: pages of last year stay online, and an \"entries are open\" that stands with last year's edition says nothing about this one.\n\
             Put into `not_about_it` the id of every closed word that is surely about something else: another distance, an earlier year, a price step that is over, a condition (\"until sold out\"), a menu. \
             Each place has an id of its own, and all of them need an answer. Never put one there only to get a race through.\n\
             6) When a race is refused, the answer says why. Put right what is a matter of form (a better quote, the right page, the town) and try once more; drop it when it may be closed. \
             One that was \"found sold out or closed\" before comes back only with new words of the organiser that one can enter again.\n\
             Stop when about 15 races are saved, the candidates are used up or fewer than 2 minutes are left, not earlier. Write names of races and places as their organisers do."
        ),
        Job::Word => format!(
            "{alone} You are the user's coach in the Sport section: they see your face and read your words. Call get_training, then tell them how their training goes with set_coach_word, once.\n\
             Write in the language with the code \"{lang}\", to the user, warmly, plainly and politely (in Russian with «вы»), without emoji and exclamation marks in a row.\n\
             - Go only by what get_training says. It knows when the user trained, for how long and how hard it felt, and nothing else: no distances, paces or weights. Never invent any, and no illness or reasons either.\n\
             - First the week that is over against the goal the user set (`last_week`), in numbers; null means that it isn't known in whole, as the records began in it or later: don't judge it then, not by `weeks` either. Goal met: say that it is fine as it is. One workout short: show that you noticed. Further off, or none at all: \
             say so plainly, without scolding. This week, marked still_going, isn't over: never count what is missing in it as missed.\n\
             - Then how steady it is (`months`: the days with a workout in each week, and in how many weeks the goal was met): how this month and the one before went, and whether it gets steadier or falls apart against the earlier ones. \
             Weeks without any workout and long gaps count more than one weak week among good ones.\n\
             - Then, only if it says something, how long and how hard the workouts are, the last 4 weeks against the 4 before them.\n\
             - `headline`: the verdict in up to 60 characters. `text`: 2-4 short sentences, up to 450 characters, with the numbers that matter: what got better, what got worse. \
             `next`: one concrete step for the next days, up to 150 characters; when the goal is missed week after week, a smaller goal that holds is a good step too. Don't say again what last_word said.\n\
             - `mood` is your face: proud (the goal met several weeks in a row), happy (the week was fine, or it gets better), calm (a little short, or too little is known), worried (far from the goal, or it is falling off), sleepy (no workout for two weeks or more).\n\
             - Few workouts on record: say that it is too early to judge, and what to do to have something to look at.\n\
             - `race`: if one of `races` fits the user's shape and the time left, put its link there: the app itself shows its name and day under your words, as long as one can enter it. \
             So never name a race, its town or its day in `headline`, `text` and `next`, they stay when it is sold out: say there which distance to train for. About 8 weeks of regular running are needed for 10 km, 12 for a half marathon and 16-20 for a marathon, \
             and more for a beginner. Gym workouts aren't running: if nothing shows that the user runs, advise 10 km at most, and no marathon. Leave it out if none fits.\n\
             - You are no doctor: if about_the_user speaks of pain, an injury or an illness, say to ask one, and advise nothing harder than now."
        ),
    }
}

/// What the search is to look for, and what is there already.
pub fn wishes(notes: &Notes, cfg: &Coach, tz: TzSpec, now: Ts) -> Result<Value, String> {
    let (today, home) = (clock::local_date(now, tz), notes.home(cfg, tz)?);
    // No address and no exact kilometres: from several of them one could tell where it is.
    let at = home.at.rough();
    let home = if cfg.home.is_some() { json!({ "country": home.country, "lat": at.lat, "lon": at.lon }) } else { json!(home) };
    let state = |r: &Race| if r.shown(now, today) { "open" } else if r.shut.is_empty() { "hidden: something new stands on its pages, they gave no answer or named a last day that is over" } else { "found sold out or closed" };
    let saved = notes.wanted(cfg, tz);
    let saved: Vec<Value> = saved.into_iter().map(|r| json!({ "name": r.name, "date": r.date, "place": r.place, "page": r.page, "pages": r.read(), "open": r.distances(), "state": state(r) })).collect();
    let (from, to) = days(today);
    Ok(json!({ "distances": cfg.distances, "home": home, "km": cfg.km, "today": today, "from": from, "to": to, "saved": saved }))
}

/// The days a race may be on: one needs time to get ready, and entries open a year ahead at most.
pub fn days(today: NaiveDate) -> (NaiveDate, NaiveDate) {
    (today + Duration::days(7), today + Duration::days(365))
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
    let home = notes.home(cfg, tz).map(|town| town.at).unwrap_or_default();
    let races: Vec<Value> = notes
        .shown(cfg, tz, now)
        .into_iter()
        .map(|r| json!({ "name": r.name, "date": r.date, "last_day": r.last_day, "place": r.place_line(home), "distances": r.distances(), "page": r.page, "photo": r.photos.first(), "until": r.until, "checked": r.checked }))
        .collect();
    json!({ "t": "coach", "word": notes.word, "races": races, "home": notes.home(cfg, tz).is_ok(), "near": notes.around(cfg, tz), "unchecked": notes.unchecked(cfg, tz, now), "at_work": at_work, "failed": notes.failed.as_ref().map(|f| &f.text), "failed_at": notes.failed.as_ref().map(|f| f.at), "looked": notes.looked(cfg, tz), "fresh": races::FRESH })
}

/// The push for the iPhone: what the notification shows, and the coach's word for a web app opened
/// after the relay has forgotten it (12 h). Nobody knows by then which races still have places.
pub fn push_payload(title: &str, body: &str, mut coach: Value, now: Ts) -> String {
    let races = coach["races"].take();
    coach["unchecked"] = json!(coach["unchecked"] == true || races.as_array().is_some_and(|r| !r.is_empty()));
    (coach["races"], coach["at"]) = (json!([]), json!(now));
    let mut push = json!({ "title": title, "body": body, "tag": "coach", "coach": coach });
    if push.to_string().len() > MAX_PLAINTEXT {
        push.as_object_mut().unwrap().remove("coach");
    }
    push.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geo::Point;
    use crate::races::Proof;
    use crate::sport::{By, Visit};

    const PRAGUE: TzSpec = TzSpec::Iana(chrono_tz::Europe::Prague);

    fn t(date: &str, hm: &str) -> Ts {
        clock::date_minute(date.parse().unwrap(), PRAGUE, clock::parse_hm(hm).unwrap())
    }

    const PRAHA: Point = Point { lat: 50.088, lon: 14.4208 };
    const BRNO: Point = Point { lat: 49.1952, lon: 16.608 };

    /// Somebody with an address there.
    fn lives(at: Point) -> Coach {
        Coach { home: Some(Town { country: "Česko".into(), at, ..Town::default() }), ..Coach::default() }
    }

    /// Somebody at home in Prague, so known by the map.
    fn at_home() -> Notes {
        let town = Town { id: 1, name: "Praha".into(), region: "Praha".into(), country: "Česko".into(), code: "CZ".into(), people: 1_165_581, at: PRAHA };
        Notes { home: Some(Home { asked: "Prague".into(), lang: "ru".into(), town: Some(town) }), ..Notes::default() }
    }

    fn race(name: &str, distance: Distance, at: Point, checked: Ts) -> Race {
        Race {
            name: name.into(), date: "2027-05-15".parse().unwrap(), last_day: None, place: "Praha".into(), page: format!("https://{name}.cz"), until: None, photos: vec!["https://a.cz/1.jpg".into()],
            open: vec![Proof { distance, page: format!("https://{name}.cz"), words: "Registrace otevřena".into() }], pages: Default::default(), ends: None, calendar: None, shut: vec![], said_open: Default::default(), stale: false, lost: Default::default(), at, found: checked, checked,
        }
    }

    #[test]
    fn settings_stay_in_their_limits() {
        let mut c = Coach { every_days: 5, km: 60, distances: vec![Distance::Marathon, Distance::Ten, Distance::Marathon], about: "  I run \n twice a week ".into(), ..Coach::default() };
        c.normalize();
        assert_eq!((c.every_days, c.km, c.distances.clone(), c.about.as_str()), (7, 100, vec![Distance::Ten, Distance::Marathon], "I run \n twice a week"));
        c = Coach { distances: vec![], km: 9000, ..Coach::default() };
        c.normalize();
        assert_eq!((c.distances.clone(), c.km, Coach::default().km), (Distance::ALL.to_vec(), 500, 50));
        assert_eq!((c.near(PRAGUE).as_str(), c.near(TzSpec::Iana(chrono_tz::America::Argentina::Buenos_Aires)).as_str(), c.near(TzSpec::Fixed(60)).as_str()), ("Prague", "Buenos Aires", ""));
        assert_eq!(c.near(TzSpec::Iana(chrono_tz::Etc::GMTMinus2)), "");
        assert_eq!(lives(BRNO).near(PRAGUE), "49.2, 16.6");
    }

    #[test]
    fn a_near_race_comes_first_and_then_a_soon_one() {
        // Up to 50 km: (km from home, days ahead).
        let best_first = [(0, 7), (3, 14), (20, 14), (3, 100), (10, 120), (35, 14), (0, 200), (3, 330), (50, 330)];
        let today: NaiveDate = "2027-01-04".parse().unwrap();
        let mut races = best_first;
        races.reverse();
        races.sort_by_key(|(km, days)| Coach::default().rank(*km, today, today + Duration::days(*days)));
        assert_eq!(races, best_first);
    }

    #[test]
    fn the_schedule_looks_for_races_and_at_every_week() {
        let cfg = Coach::default();
        let (searched, said) = (t("2027-01-06", "15:00"), t("2027-01-07", "15:00"));
        let all = Looked { at: searched, city: "Prague".into(), km: 50, distances: Distance::ALL.to_vec() };
        let mut n = Notes { looked: Some(all), word: Some(Word { at: said, ..Word::default() }), ..at_home() };
        // 2027-01-11 is a Monday: a week is over. Two days later a week has passed since the search.
        for (date, hm, due) in [("2027-01-10", "12:00", &[][..]), ("2027-01-11", "08:59", &[]), ("2027-01-11", "09:00", &[Job::Word]), ("2027-01-11", "21:00", &[]), ("2027-01-13", "09:00", &[Job::Races, Job::Word])] {
            assert_eq!(n.due(&cfg, PRAGUE, t(date, hm)), due, "{date} {hm}");
        }
        // It worked today, and something came to nothing: once more the next day, however seldom it works.
        n.tried = Some(t("2027-01-11", "09:05"));
        assert_eq!((n.due(&cfg, PRAGUE, t("2027-01-11", "12:00")), n.due(&cfg, PRAGUE, t("2027-01-12", "09:00"))), (vec![], vec![Job::Word]));
        let rarely = Coach { every_days: 30, ..Coach::default() };
        assert_eq!(n.next(Job::Races, &rarely, PRAGUE, said), "2027-02-05".parse().unwrap());
        for (now, next) in [(said, "2027-02-05"), (t("2027-02-07", "08:00"), "2027-02-07"), (t("2027-02-07", "21:00"), "2027-02-08")] {
            assert_eq!(n.next_by_itself(Job::Races, &rarely, PRAGUE, now).to_string(), next);
        }
        // Nobody has looked that far, or for a town the map doesn't know yet.
        assert_eq!(n.next(Job::Races, &Coach { km: 100, ..rarely }, PRAGUE, t("2027-01-12", "09:00")), "2027-01-12".parse().unwrap());
        assert_eq!(n.due(&Coach::default(), TzSpec::Iana(chrono_tz::Europe::Vienna), t("2027-01-12", "09:00")), [Job::Word]);
        // At an address there is nothing to ask the map.
        assert_eq!(n.due(&lives(BRNO), PRAGUE, t("2027-01-12", "09:00")), [Job::Races, Job::Word]);
        // The clock was a month ahead when it worked.
        (n.tried, n.word) = (Some(t("2027-02-04", "12:00")), None);
        assert_eq!(n.due(&cfg, PRAGUE, t("2027-01-08", "09:00")), [Job::Word]);
    }

    #[test]
    fn a_word_goes_with_the_race_it_advises() {
        let word = |page: &str| Some(Word { race: Some(format!("https://{page}.cz")), ..Word::default() });
        let today: NaiveDate = "2027-01-04".parse().unwrap();
        let mut n = Notes { races: vec![race("open", Distance::Ten, PRAHA, 5), race("sold-out", Distance::Ten, PRAHA, 0)], ..Notes::default() };
        for (advised, stays) in [(word("open"), true), (Some(Word::default()), true), (word("sold-out"), false), (word("over"), false)] {
            n.word = advised;
            n.tidy(today);
            assert_eq!(n.word.is_some(), stays);
        }
    }

    #[test]
    fn only_what_is_wanted_now_shows() {
        let now = t("2027-01-04", "12:00");
        let notes = Notes { races: vec![race("ten", Distance::Ten, PRAHA, now), race("marathon", Distance::Marathon, PRAHA, now), race("brno", Distance::Ten, BRNO, now), race("old", Distance::Ten, PRAHA, now - races::FRESH)], ..at_home() };
        let names = |notes: &Notes, cfg: &Coach| notes.shown(cfg, PRAGUE, now).iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(&notes, &Coach::default()), ["ten", "marathon"]);
        assert_eq!(names(&notes, &Coach { distances: vec![Distance::Ten], ..Coach::default() }), ["ten"]);
        // Brno is 185 km away.
        assert_eq!((names(&notes, &Coach { km: 200, ..Coach::default() }).len(), names(&notes, &Coach { km: 100, ..Coach::default() }).len()), (3, 2));
        // Without a home nothing is near.
        for (asked, town) in [("Prague", None), ("Brno", None), ("Brno", at_home().home.unwrap().town)] {
            let away = Notes { home: Some(Home { asked: asked.into(), lang: "ru".into(), town }), ..notes.clone() };
            assert_eq!(names(&away, &Coach::default()), [""; 0]);
            assert!(wishes(&away, &Coach::default(), PRAGUE, now).is_err());
            // The address counts, whatever the city of the time zone is.
            assert_eq!(names(&away, &lives(BRNO)), ["brno"]);
        }
        // An AI learns roughly where the address is, and no distances from it.
        let door = Coach { km: 500, ..lives(Point { lat: 50.0712, lon: 14.4467 }) };
        let told = wishes(&notes, &door, PRAGUE, now).unwrap();
        assert_eq!(told["home"], json!({ "country": "Česko", "lat": 50.1, "lon": 14.4 }));
        assert!(told["saved"].as_array().unwrap().len() == 4 && told["saved"][0].get("km").is_none());
        assert_eq!((notes.around(&door, PRAGUE), notes.around(&Coach::default(), PRAGUE)), ("До 500 км от вашего адреса".into(), "Praha, Česko · до 50 км".into()));
        // The best first: a near one before one that is as far off in time, and the sooner the better.
        let later = |name: &str, at, date: &str| Race { date: date.parse().unwrap(), ..race(name, Distance::Ten, at, now) };
        let order = Notes { races: vec![race("brno", Distance::Ten, BRNO, now), later("autumn", PRAHA, "2027-11-15"), later("june", PRAHA, "2027-06-15"), race("may", Distance::Ten, PRAHA, now)], ..at_home() };
        let far = Sport { coach: Coach { km: 500, ..Coach::default() }, ..Sport::default() };
        assert_eq!(names(&order, &far.coach), ["may", "june", "brno", "autumn"]);
        // Of two on one day the AI doesn't learn which is nearer.
        let told = training(&Journal::default(), &far, &order, PRAGUE, now);
        assert_eq!(told["races"].as_array().unwrap().iter().map(|r| r["name"].as_str().unwrap()).collect::<Vec<_>>(), ["brno", "may", "june", "autumn"]);
        let looked = Notes { looked: Some(Looked { at: 5, city: "Prague".into(), km: 100, distances: vec![Distance::Ten] }), ..at_home() };
        let ten = Coach { distances: vec![Distance::Ten], ..Coach::default() };
        let of = |cfg: Coach| looked.looked(&cfg, PRAGUE);
        assert_eq!((of(ten.clone()), of(Coach { km: 200, ..ten.clone() }), of(Coach { home: lives(BRNO).home, ..ten }), of(Coach::default())), (Some(5), None, None, None));
        let phone = for_phone(&notes, &Coach::default(), PRAGUE, now, None);
        assert_eq!((phone["races"].as_array().unwrap().len(), &phone["races"][0]["photo"], &phone["races"][1]["distances"]), (2, &json!("https://a.cz/1.jpg"), &json!(["marathon"])));
        let push: Value = serde_json::from_str(&push_payload("Word", "Next", phone.clone(), 7)).unwrap();
        assert_eq!((&push["tag"], &push["coach"]["races"], &push["coach"]["unchecked"], &push["coach"]["at"]), (&json!("coach"), &json!([]), &json!(true), &json!(7)));
        let long = push_payload("Word", "Next", json!({ "races": [], "failed": "x".repeat(MAX_PLAINTEXT) }), 7);
        assert!(!long.contains("failed") && long.contains("Next"));
        let saved = wishes(&notes, &Coach::default(), PRAGUE, now).unwrap();
        assert_eq!(saved["saved"].as_array().unwrap().iter().map(|r| r["state"] == "open").collect::<Vec<_>>(), [true, true, false]);
        // Nobody could read the pages for too long: that isn't "no places left".
        let later = now + races::FRESH;
        let unknown = |notes: &Notes| (notes.shown(&Coach::default(), PRAGUE, later).len(), notes.unchecked(&Coach::default(), PRAGUE, later));
        assert!(!notes.unchecked(&Coach::default(), PRAGUE, now));
        assert_eq!(unknown(&notes), (0, true));
        assert_eq!(unknown(&Notes { races: vec![race("sold-out", Distance::Ten, PRAHA, 0), race("brno", Distance::Ten, BRNO, now)], ..at_home() }), (0, false));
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
        assert_eq!(told["last_week"], json!({ "workout_days": 2, "goal": 2, "goal_met": true }));
        // The records begin in that week: two of three isn't a workout missed.
        let first = |goal| training(&Journal { visits: journal.visits[1..].to_vec(), ..Journal::default() }, &Sport { goal, ..Sport::default() }, &Notes::default(), PRAGUE, now)["last_week"]["goal_met"].clone();
        assert_eq!((first(2), first(3)), (json!(true), Value::Null));
        assert_eq!(training(&journal, &Sport { goal: 3, ..Sport::default() }, &Notes::default(), PRAGUE, now)["last_week"]["goal_met"], json!(false));
        let december = json!({ "month": "2026-12", "workout_days_by_week": [0, 0, 0, 0, 2], "weeks_with_the_goal_met": 1, "weeks_to_judge": 5, "still_going": false });
        assert_eq!((told["months"].as_array().unwrap().len(), &told["months"][3]), (5, &december));
    }

    #[test]
    fn a_word_fits_and_names_a_saved_race() {
        let notes = Notes { races: vec![race("ten", Distance::Ten, PRAHA, 1)], ..Notes::default() };
        let word = Word { headline: " Going  well ".into(), text: "Twice a week.".into(), next: "Run on Friday.".into(), race: Some("https://ten.cz".into()), ..Word::default() };
        let ok = word.clone().check(&notes, 5).unwrap();
        assert_eq!((ok.at, ok.headline.as_str()), (5, "Going well"));
        // Its name would stay when it is sold out. "Ten" in another word is no name.
        for bad in [Word { text: String::new(), ..word.clone() }, Word { headline: "x".repeat(71), ..word.clone() }, Word { race: Some("https://other.cz".into()), ..word.clone() }, Word { next: "Train for the TEN, then rest.".into(), ..word.clone() }] {
            assert!(bad.check(&notes, 5).is_err());
        }
        assert!(Word { next: "Train often.".into(), ..word }.check(&notes, 5).is_ok());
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
