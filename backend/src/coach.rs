//! The coach of Sport at work (`clockmanage_core::coach`): it has the AI of Settings → AI look for
//! races near the user's home and at the training, gives it the tools for that and tells the user
//! what came of it. Where a race's town is, and the city of the time zone while there is no
//! address, it asks Open-Meteo's map (`clockmanage_core::geo`). The pages of the saved races the
//! app reads again itself, twice a day and before one is opened,
//! without any AI: a race that is sold out must not show. While the coach is off its thread doesn't
//! even start, or sleeps.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Arc, OnceLock};
use std::thread::{self, Thread};
use std::time::{Duration, Instant};

use clockmanage_core::ai;
use clockmanage_core::chrono::NaiveDate;
use clockmanage_core::clock::{self, Ts, TzSpec, MIN};
use clockmanage_core::coach::{self, Coach, Home, Job, Looked, Notes, Word};
use clockmanage_core::geo::{self, Point, Town};
use clockmanage_core::i18n::{self, tr};
use clockmanage_core::meals::Failed;
use clockmanage_core::races::{self, Check, Distance, Draft, InCalendar, Listed, Race, Read};
use clockmanage_core::sport::Sport;
use clockmanage_core::tr;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::ai::{agent, Task, TIMEOUT};
use crate::app::Shared;
use crate::{store, web};

/// How long after they were read the pages of the saved races are read again: by itself, when one
/// of them gave no answer, and while the races are on the screen.
const CHECK: i64 = 12 * 60 * MIN;
const CHECK_SILENT: i64 = 2 * 60 * MIN;
const CHECK_SEEN: i64 = 60 * MIN;
/// After a start or a sleep the network comes up first.
const SETTLE: i64 = MIN;
/// How many pages are read at once.
const AT_ONCE: usize = 6;
/// How many pages of the calendar one search reads after the first ones, and how many races of a
/// distance the agent gets.
const PAGES: usize = 80;
const BEST: usize = 30;
/// When the map is asked again after it gave no answer.
const ASK_AGAIN: i64 = 5 * MIN;
/// How long Apple keeps a push for an iPhone that is off, seconds.
const PUSH_TTL: u32 = 24 * 3600;

/// Who asked the coach to work.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By {
    Hand,
    Phone,
    Schedule,
}

/// What it does now.
struct Run {
    job: Job,
    began: Instant,
    /// What it looks for, and where: the settings may change meanwhile.
    cfg: Coach,
    home: Option<Home>,
    /// It has read pages of races, or there are none to read; it has saved what it was asked for.
    read: bool,
    saved: bool,
}

impl Run {
    fn new(job: Job, cfg: &Coach, home: &Option<Home>) -> Self {
        Self { job, began: Instant::now(), cfg: cfg.clone(), home: home.clone(), read: false, saved: false }
    }
}

pub struct CoachRt {
    notes: Notes,
    run: Option<Run>,
    /// The city the map gave no answer about, and when.
    no_map: Option<(String, Ts)>,
    /// What the schedule's run came to waits for the end of a part of study: the new races, and what
    /// it did if not everything.
    waiting: Option<(usize, Option<Job>)>,
    /// When the pages of the races were last read again, whether one of them gave no answer, and
    /// whether they are being read now.
    checked: Ts,
    silent: bool,
    checking: bool,
    /// When the races were last on the screen.
    seen: Ts,
    /// What the iPhone got last, and when.
    published: Option<(Value, Ts)>,
}

impl CoachRt {
    pub fn load(store: &store::Store) -> Self {
        let notes: Notes = store::read_json(&store.dir.join("coach.json")).unwrap_or_default();
        // The one that waits the longest counts, of those that show.
        let now = clock::now_ts();
        let checked = notes.races.iter().map(|r| r.checked).filter(|at| now - at < races::FRESH).min().unwrap_or(0);
        Self { notes, run: None, no_map: None, waiting: None, checked, silent: false, checking: false, seen: 0, published: None }
    }

    /// The pages of the races were read at least `ago` ago, or at some time still to come: the clock
    /// was set back.
    fn unchecked_for(&self, ago: i64, now: Ts) -> bool {
        !self.notes.races.is_empty() && !self.checking && !(0..ago).contains(&(now - self.checked))
    }
}

/// What the Sport screen shows of the coach.
#[derive(Clone, Serialize)]
pub struct CoachView {
    pub word: Option<Word>,
    /// The races one can still enter.
    pub races: Vec<Race>,
    /// There are none only because nobody could read the pages lately.
    pub unchecked: bool,
    pub at_work: Option<Job>,
    /// The pages of the races are being read again.
    pub checking: bool,
    /// Why the last run came to nothing.
    pub failed: Option<Failed>,
    pub looked: Option<Ts>,
    /// The day it looks for races next by itself.
    pub next: NaiveDate,
    /// What the races are near to, and a line about it with the kilometres, or what stands in the way.
    pub home: Option<Town>,
    pub around: String,
}

fn rt(shared: &Shared) -> std::sync::MutexGuard<'_, CoachRt> {
    shared.coach.lock().unwrap_or_else(|e| e.into_inner())
}

/// The settings and the time zone. Never asked for while `rt` is held, as in `crate::sport`.
fn settings(shared: &Shared) -> (Sport, TzSpec) {
    let g = shared.lock();
    (g.cfg.sport.clone(), g.cfg.tz_spec())
}

fn emit(shared: &Shared) {
    shared.host.event(crate::UiEvent::Sport);
}

/// Changes what the coach keeps, saves it and shows it.
fn change<T>(shared: &Shared, f: impl FnOnce(&mut Notes) -> Result<T, String>) -> Result<T, String> {
    let out = {
        let mut r = rt(shared);
        let out = f(&mut r.notes)?;
        let text = serde_json::to_string_pretty(&r.notes).map_err(|e| e.to_string())?;
        store::write_atomic(&shared.store.dir.join("coach.json"), &text).map_err(|e| e.to_string())?;
        out
    };
    emit(shared);
    Ok(out)
}

/// The thread, once the coach has been on since the app started.
static THREAD: OnceLock<Thread> = OnceLock::new();

/// Starts the thread the first time the coach is on, and wakes it after a change. A preview has none:
/// there nothing works by itself.
pub fn wake(shared: &Arc<Shared>) {
    if let Some(t) = THREAD.get() {
        t.unpark();
    } else if enabled(shared) && !shared.demo {
        THREAD.get_or_init(|| start(shared.clone()));
    }
}

/// Turned on or off, or other races are wanted. The user may still be choosing: by itself it works
/// the next day at the earliest.
pub fn switched(shared: &Arc<Shared>) {
    if !enabled(shared) {
        // What a run came to before is no news when it is turned on again.
        rt(shared).waiting = None;
        return emit(shared);
    }
    let _ = change(shared, |n| {
        (n.tried, n.failed) = (Some(clock::now_ts()), None);
        Ok(())
    });
    wake(shared);
}

pub fn enabled(shared: &Shared) -> bool {
    shared.lock().cfg.sport.coach_on()
}

fn check_on(shared: &Shared) -> Result<(), String> {
    if enabled(shared) { Ok(()) } else { Err(tr("coach_the_coach_is_off").to_string()) }
}

fn start(shared: Arc<Shared>) -> Thread {
    let handle = thread::Builder::new().name("coach".into()).spawn(move || {
        let (mut last, mut settled) = (0, 0);
        loop {
            if !enabled(&shared) {
                thread::park();
                continue;
            }
            thread::park_timeout(Duration::from_secs(5));
            let now = clock::now_ts();
            if !(0..=SETTLE).contains(&(now - last)) {
                settled = now + SETTLE;
            }
            last = now;
            let waiting = rt(&shared).waiting;
            if let Some((new, job)) = waiting.filter(|_| !crate::meals::studying(&shared)) {
                tell(&shared, new, job);
            }
            let (cfg, tz) = settings(&shared);
            let city = cfg.coach.near(tz);
            let wait = rt(&shared).no_map.as_ref().is_some_and(|(asked, at)| *asked == city && (0..ASK_AGAIN).contains(&(now - at)));
            if !wait && find_home(&shared).is_err() {
                rt(&shared).no_map = Some((city, now));
            }
            if now < settled {
                continue;
            }
            let (due, check) = {
                let r = rt(&shared);
                let seen = (0..2 * MIN).contains(&(now - r.seen));
                let enough = if seen { CHECK_SEEN } else if r.silent { CHECK_SILENT } else { CHECK };
                (if r.run.is_none() { r.notes.due(&cfg.coach, tz, now) } else { vec![] }, r.unchecked_for(enough, now))
            };
            if check {
                check_all(&shared);
            }
            if !due.is_empty() {
                let _ = work(&shared, By::Schedule, due);
            }
        }
    });
    handle.expect("coach thread").thread().clone()
}

// ---- the map ----

/// The towns that may be meant, the likeliest first; none: the map doesn't know one.
fn towns(name: &str) -> Result<Vec<Town>, String> {
    let (name_of, own) = (geo::name_of(name), i18n::get().key());
    let ask = |name: &str| {
        let langs = std::iter::once(own).chain(geo::LANGS.into_iter().filter(|lang| *lang != own)).collect();
        // A smaller one of that name may be all that is left when one language gives no answer.
        each(langs, |lang| web::json(&geo::question(name, lang))).into_iter().collect::<Result<Vec<_>, _>>().map_err(|e| tr!("races_the_map_doesnt_answer", error = e))
    };
    let of = |name: &str| ask(name).map(|answers| answers.iter().map(geo::towns).collect::<Vec<_>>());
    let mut answers = of(name_of)?;
    if answers.iter().all(Vec::is_empty) && name_of.contains(' ') {
        // The map has "Нью-Йорк" only with its hyphen.
        answers = of(&name_of.replace(' ', "-"))?;
    }
    let found = geo::meant(name, &answers);
    let Some((rest, country)) = name.rsplit_once(',').filter(|_| found.is_empty()) else { return Ok(found) };
    // "Wien, Austria": no language has both names.
    let code = ask(country.trim())?.iter().find_map(|answer| geo::country(answer, country));
    Ok(code.map(|code| geo::meant(&format!("{rest}, {code}"), &answers)).unwrap_or_default())
}

/// Looks the city of the time zone up on the map, unless that is done or there is an address.
fn find_home(shared: &Shared) -> Result<(), String> {
    let (cfg, tz) = settings(shared);
    let (asked, lang) = (cfg.coach.near(tz), i18n::get().key().to_string());
    if cfg.coach.home.is_some() || asked.is_empty() || rt(shared).notes.home.as_ref().is_some_and(|h| h.asked == asked && h.lang == lang) {
        return Ok(());
    }
    let town = towns(&asked)?.into_iter().next();
    // Only other languages know "Wien", so it would come as "Wien, Østerrike".
    let own = town.as_ref().and_then(|t| web::json(&geo::one(t.id, &lang)).ok()).and_then(|answer| geo::towns(&json!({ "results": [answer] })).pop());
    change(shared, |n| {
        n.home = Some(Home { asked, lang, town: own.or(town) });
        Ok(())
    })
}

// ---- the AI ----

fn task(job: Job) -> Task {
    let (tools, saves): (&'static [&'static str], _) = match job {
        Job::Races => (&["get_races", "find_races", "read_race_pages", "add_races"], "add_races"),
        Job::Word => (&["get_training", "set_coach_word"], "set_coach_word"),
    };
    Task {
        prompt: coach::prompt(job, i18n::get().key()),
        role: "You are the coach in the Sport section of ClockManage and work with its tools.",
        tools,
        saves,
        web: job == Job::Races,
        run: None,
        on: enabled,
    }
}

/// Has the coach look for races, at the training, or both. It takes minutes: the end comes as a
/// notification.
pub fn work(shared: &Arc<Shared>, by: By, mut jobs: Vec<Job>) -> Result<(), String> {
    check_on(shared)?;
    let (cfg, tz) = settings(shared);
    if jobs.contains(&Job::Races) {
        // Without a home every race would be near: the whole world isn't worth an AI's ten minutes.
        let home = find_home(shared).and_then(|()| rt(shared).notes.home(&cfg.coach, tz).map(|_| ()));
        jobs.retain(|job| *job != Job::Races || home.is_ok());
        if jobs.is_empty() {
            return home;
        }
    }
    let home = {
        let mut r = rt(shared);
        if r.run.is_some() {
            return Err(tr("coach_the_coach_is_at_work_already").to_string());
        }
        let home = r.notes.home.clone();
        (r.run, r.waiting) = (Some(Run::new(jobs[0], &cfg.coach, &home)), None);
        home
    };
    if by == By::Hand {
        // No key, no Claude Code: whoever has just pressed the button sees why.
        if let Err(e) = agent(shared, &task(jobs[0])) {
            rt(shared).run = None;
            emit(shared);
            return Err(e);
        }
    } else if by == By::Schedule {
        // Once a day, even if the PC goes off in the middle of it.
        let _ = change(shared, |n| {
            n.tried = Some(clock::now_ts());
            Ok(())
        });
    }
    let shared = shared.clone();
    thread::spawn(move || {
        let (mut looked, mut failed, began) = (false, None, clock::now_ts());
        let told = (jobs.len() == 1).then_some(jobs[0]);
        for job in jobs {
            rt(&shared).run = Some(Run::new(job, &cfg.coach, &home));
            emit(&shared);
            let task = task(job);
            let ended = agent(&shared, &task).and_then(|agent| agent.run(&shared, task));
            let run = rt(&shared).run.take();
            if !enabled(&shared) {
                // Turned off meanwhile: nothing more to say.
                return emit(&shared);
            }
            let Some(run) = run else { continue };
            // There may be no race one can still enter: then there is nothing to save.
            let done = run.saved || run.read && ended.as_ref().is_ok_and(|end| end.well);
            looked |= done && job == Job::Races;
            if !done {
                let (text, details) = match ended {
                    Err(e) => (e, String::new()),
                    Ok(end) => (ai::gave_up(&end.said).unwrap_or(tr("ai_the_agent_ended_without_a_result")).to_string(), end.said),
                };
                failed.get_or_insert(Failed { at: clock::now_ts(), text, details });
            }
        }
        // Only those the user sees: they may have moved meanwhile.
        let ((sport, tz), now) = (settings(&shared), clock::now_ts());
        let new = rt(&shared).notes.shown(&sport.coach, tz, now).iter().filter(|r| r.found >= began).count();
        // Nobody asked, and there is nothing new: no news.
        let quiet = by == By::Schedule && told == Some(Job::Races) && new == 0 && failed.is_none();
        let _ = change(&shared, |n| {
            n.failed = failed;
            if looked {
                n.looked = Some(Looked::of(&cfg.coach, tz, now));
            }
            n.tidy(clock::local_date(now, tz));
            Ok(())
        });
        if quiet {
            return publish(&shared, now);
        }
        // What the schedule did waits while a part of study runs.
        if by == By::Schedule && crate::meals::studying(&shared) {
            rt(&shared).waiting = Some((new, told));
        } else {
            tell(&shared, new, told);
        }
    });
    Ok(())
}

/// Says on the PC and the iPhone what the last run came to.
fn tell(shared: &Shared, new: usize, job: Option<Job>) {
    let ((cfg, tz), now) = (settings(shared), clock::now_ts());
    let (title, text, push) = {
        let mut r = rt(shared);
        r.waiting = None;
        let (title, text) = coach::news(&r.notes, new, job);
        let push = coach::push_payload(&title, &text, coach::for_phone(&r.notes, &cfg.coach, tz, now, None), now);
        (title, text, push)
    };
    shared.notify(&title, &text);
    // The whole first: the push carries only the word.
    publish(shared, now);
    if let Err(e) = crate::iphone::push(shared, &push, PUSH_TTL) {
        shared.notify(tr("meals_iphone"), &e);
    }
}

/// Notes what the agent of a run does; `false` when no run asked for it: an agent of the user's own
/// called the tool.
fn in_run(shared: &Shared, job: Job, f: impl FnOnce(&mut Run)) -> bool {
    rt(shared).run.as_mut().filter(|run| run.job == job).map(f).is_some()
}

// ---- its tools ----

fn parse<T: DeserializeOwned>(args: Value) -> Result<T, String> {
    serde_json::from_value(args).map_err(|e| tr!("coach_the_arguments_dont_fit", error = e))
}

/// Runs a tool of the coach, for its own agent or through MCP.
pub fn tool(shared: &Arc<Shared>, name: &str, args: Value) -> Result<Value, String> {
    let ((mut cfg, tz), now) = (settings(shared), clock::now_ts());
    let notes = {
        let r = rt(shared);
        let mut notes = r.notes.clone();
        if let Some(run) = r.run.as_ref().filter(|run| run.job == Job::Races) {
            (cfg.coach, notes.home) = (run.cfg.clone(), run.home.clone());
        }
        notes
    };
    let home = || notes.home(&cfg.coach, tz).map(|town| town.at);
    let mut answer = match name {
        "get_training" => Ok(coach::training(&crate::sport::journal(shared), &cfg, &notes, tz, now)),
        "set_coach_word" => {
            let word: Word = parse(args)?;
            let word = change(shared, |n| {
                let word = word.check(n, now)?;
                n.word = Some(word.clone());
                Ok(word)
            })?;
            if !in_run(shared, Job::Word, |run| run.saved = true) {
                shared.notice(&word.headline, &word.next);
            }
            Ok(json!({ "saved": true }))
        }
        "get_races" => coach::wishes(&notes, &cfg.coach, tz, now),
        "find_races" => {
            let found = find(shared, &parse(args)?, &cfg.coach, home()?, clock::local_date(now, tz))?;
            // No race near by: an answer too, with no pages to read.
            if found["races"].as_array().is_some_and(Vec::is_empty) {
                in_run(shared, Job::Races, |run| run.read = true);
            }
            Ok(found)
        }
        "read_race_pages" => {
            #[derive(Deserialize)]
            struct Args {
                pages: Vec<String>,
            }
            let mut pages = parse::<Args>(args)?.pages;
            pages.truncate(6);
            in_run(shared, Job::Races, |run| run.read = true);
            Ok(json!({ "pages": each(pages, |url| while_on(shared, Value::Null, || for_agent(&url))) }))
        }
        _ => save(shared, args, &cfg.coach, home()?, tz),
    }?;
    // An agent has no clock: it stops far too early or never.
    in_run(shared, Job::Races, |run| answer["minutes_left"] = json!(TIMEOUT.saturating_sub(run.began.elapsed()).as_secs() / 60));
    Ok(answer)
}

/// Does `f` with every item, a few at once.
fn each<T: Send, R: Send>(items: Vec<T>, f: impl Fn(T) -> R + Sync) -> Vec<R> {
    let (mut items, f) = (items.into_iter().peekable(), &f);
    let mut out = vec![];
    while items.peek().is_some() {
        out.extend(thread::scope(|s| {
            let running: Vec<_> = items.by_ref().take(AT_ONCE).map(|item| s.spawn(move || f(item))).collect();
            running.into_iter().filter_map(|r| r.join().ok()).collect::<Vec<_>>()
        }));
    }
    out
}

/// Nothing more goes online once the coach is turned off.
fn while_on<T>(shared: &Shared, off: T, f: impl FnOnce() -> T) -> T {
    if enabled(shared) { f() } else { off }
}

#[derive(Deserialize)]
struct Wanted {
    country: String,
    #[serde(default)]
    regions: Vec<String>,
}

/// Pages of the calendar's lists: of a distance, in a region.
type List<'a> = (Distance, Option<&'a str>, u32);

fn read_lists<'a>(shared: &Shared, country: &str, lists: Vec<List<'a>>) -> Vec<(List<'a>, Result<String, Read>)> {
    each(lists, |list| {
        let url = races::calendar_url(list.0, country, list.1, list.2).unwrap_or_default();
        (list, while_on(shared, Err(Read::Gone), || web::html(&url).map(|(_, html)| html)))
    })
}

/// The races of the calendar that are as near `home` as wanted, or the regions of the country to
/// choose from.
fn find(shared: &Shared, w: &Wanted, cfg: &Coach, home: Point, today: NaiveDate) -> Result<Value, String> {
    // By the rounded point the AI has: the order of fifty races by the exact one, and where their list
    // ends, would tell it the address to some hundred metres. `save` measures exactly.
    let home = home.rough();
    let regions: Vec<Option<&str>> = if w.regions.is_empty() { vec![None] } else { w.regions.iter().take(12).map(|r| Some(r.as_str())).collect() };
    if regions.iter().any(|region| races::calendar_url(Distance::Ten, &w.country, *region, 1).is_none()) {
        return Err(tr("races_the_country_in_english").into());
    }
    let first = read_lists(shared, &w.country, regions.iter().flat_map(|region| cfg.distances.iter().map(|d| (*d, *region, 1))).collect());
    if let (false, Some(why)) = (first.iter().any(|(_, html)| html.is_ok()), first.iter().find_map(|(_, html)| html.as_ref().err())) {
        return match why {
            Read::Silent(why) => Err(tr!("races_the_calendar_doesnt_answer", error = why)),
            _ => Ok(json!({ "races": [], "why": tr("races_the_calendar_has_no_such_page") })),
        };
    }
    if w.regions.is_empty() {
        let mut found: BTreeMap<String, (String, serde_json::Map<String, Value>)> = BTreeMap::new();
        for ((distance, ..), html) in &first {
            for (region, name, races) in html.as_deref().map(races::regions).unwrap_or_default() {
                found.entry(region).or_insert_with(|| (name, Default::default())).1.insert(distance.key().into(), json!(races));
            }
        }
        if !found.is_empty() {
            return Ok(json!({ "regions": found.into_iter().map(|(region, (name, races))| json!({ "region": region, "name": name, "races_a_year": races })).collect::<Vec<_>>() }));
        }
    }
    // The next pages, those with the soonest races first.
    let pages = |html: &Result<String, Read>| html.as_deref().map_or(1, races::calendar_pages);
    let mut rest: Vec<List<'_>> = first.iter().flat_map(|((distance, region, _), html)| (2..=pages(html)).map(|page| (*distance, *region, page))).collect();
    rest.sort_by_key(|(.., page)| *page);
    let mut not_read = rest.len().saturating_sub(PAGES);
    rest.truncate(PAGES);
    let (from, to) = coach::days(today);
    let (mut lists, mut too_far, mut closed): (BTreeMap<Distance, Vec<(Option<u32>, Listed)>>, _, _) = (BTreeMap::new(), BTreeSet::new(), 0);
    for ((distance, ..), html) in first.into_iter().chain(read_lists(shared, &w.country, rest)) {
        let Ok(html) = html else {
            not_read += 1;
            continue;
        };
        let (races, left_out) = races::calendar(&html);
        closed += left_out;
        for race in races.into_iter().filter(|r| (from.to_string()..=to.to_string()).contains(&r.date)) {
            match race.at.map(|at| at.km(home)) {
                Some(km) if km > cfg.km + Point::ROUGH => {
                    too_far.insert(race.link);
                }
                km => lists.entry(distance).or_default().push((km, race)),
            }
        }
    }
    // One whose place the calendar doesn't tell stands with the farthest.
    let order = |(km, race): &(Option<u32>, Listed)| (cfg.rank(km.unwrap_or(cfg.km), today, race.date.parse().unwrap_or(to)), race.link.clone());
    let (mut found, mut more) = (vec![], 0);
    for mut list in lists.into_values() {
        list.sort_by_cached_key(order);
        more += list.len().saturating_sub(BEST);
        list.truncate(BEST);
        found.extend(list);
    }
    // One with several distances stands in several lists.
    found.sort_by_cached_key(order);
    found.dedup_by(|a, b| a.1.link == b.1.link);
    // Without the kilometres: from several of them an AI could tell where the address is.
    let races: Vec<Listed> = found.into_iter().map(|(_, race)| race).collect();
    Ok(json!({ "races": races, "too_far": too_far.len(), "more": more, "closed": closed, "pages_not_read": not_read }))
}

/// What the calendar has on a race, if `url` is its page there.
fn listed(url: Option<&str>) -> Option<Result<InCalendar, Read>> {
    let url = url.filter(|url| url.starts_with(races::CALENDAR))?;
    Some(web::html(url).map(|(_, html)| races::calendar_race(&html)))
}

/// What the calendar has against a race, it may learn of the last place first: that it is sold out,
/// or, while it gives no answer, that this may be why the race is off the list.
fn against(listed: Option<&Result<InCalendar, Read>>, off_the_list: bool) -> Option<Check> {
    match listed? {
        Ok(race) if race.closed => Some(Check::Closed),
        Err(_) if off_the_list => Some(Check::Unknown),
        _ => None,
    }
}

/// What the agent gets of a page; with a race's page in the calendar also the organiser's.
fn for_agent(url: &str) -> Value {
    if let Some(listed) = listed(Some(url)) {
        return match listed {
            Ok(race) if race.closed => json!({ "page": url, "sold_out_or_closed": true }),
            Ok(race) => json!({ "page": url, "organiser": race.official.filter(|page| !page.starts_with(races::CALENDAR)).map(|page| for_agent(&page)) }),
            Err(_) => json!({ "page": url, "error": tr("races_it_cant_be_read") }),
        };
    }
    let (at, read) = web::page(url, false);
    match (read.page(), &read) {
        (Some(page), _) => races::for_agent(&at, page),
        (None, Read::Silent(why)) => json!({ "page": url, "error": why }),
        (None, Read::Page(page)) => json!({ "page": url, "error": tr("races_it_cant_be_read"), "text": page.shown() }),
        _ => json!({ "page": url, "error": tr("races_it_cant_be_read") }),
    }
}

/// Saves the races one can enter; of the others it says why not.
fn save(shared: &Shared, args: Value, cfg: &Coach, home: Point, tz: TzSpec) -> Result<Value, String> {
    #[derive(Deserialize)]
    struct Args {
        races: Vec<Value>,
    }
    let list = parse::<Args>(args)?.races;
    let checked = each(list, |race| {
        let name = race["name"].as_str().unwrap_or_default().to_string();
        let check = |draft: Draft| while_on(shared, Err(vec![]), || check_draft(shared, &draft, cfg, home, tz));
        (name, serde_json::from_value::<Draft>(race).map_err(|e| vec![e.to_string()]).and_then(check))
    });
    let (mut found, mut refused) = (vec![], vec![]);
    for (name, race) in checked {
        match race {
            Ok(race) => found.push(race),
            Err(why) => refused.push(json!({ "name": name, "why": why })),
        }
    }
    let names: Vec<String> = found.iter().map(|r| r.name.clone()).collect();
    let now = clock::now_ts();
    // Turned off while the pages were read.
    check_on(shared)?;
    let (new, all) = change(shared, |n| {
        let new = found.into_iter().map(|race| races::add(&mut n.races, race)).filter(|new| *new).count();
        Ok((new, n.shown(cfg, tz, now).len()))
    })?;
    if !in_run(shared, Job::Races, |run| run.saved = true) && new > 0 {
        shared.notice(tr("coach_races"), &tr!("coach_new_races", n = new));
    }
    Ok(json!({ "saved": names, "refused": refused, "races_in_the_app": all }))
}

/// Where the calendar has a race, if its page is about this one: with days far apart it is another
/// edition, or another race.
fn in_calendar(draft: &Draft, listed: Option<&Result<InCalendar, Read>>) -> Option<Point> {
    let race = listed?.as_ref().ok()?;
    race.at.filter(|_| race.day.is_some_and(|day| (day - draft.date).num_days().abs() <= 4))
}

/// Where the town of a race is. One of several that a race may be near to or far from has to be told
/// from the others by its region.
fn on_the_map(place: &str, home: Point, max: u32) -> Result<Point, String> {
    let all = towns(place)?;
    let first = all.first().ok_or_else(|| tr!("races_the_map_doesnt_know_the_town", place = place))?;
    let (km, large) = (|town: &Town| town.at.km(home), |town: &&Town| town.people * 10 >= first.people);
    if place.split(',').count() < 3 && all.iter().filter(large).any(|town| (km(town) <= max) != (km(first) <= max)) {
        let list: Vec<String> = all.iter().filter(large).take(8).map(Town::full).collect();
        return Err(tr!("races_several_towns_are_called_so", place = place, towns = list.join(" | ")));
    }
    Ok(first.at)
}

fn check_draft(shared: &Shared, draft: &Draft, cfg: &Coach, home: Point, tz: TzSpec) -> Result<Race, Vec<String>> {
    let listing = listed(draft.calendar.as_deref());
    let known = in_calendar(draft, listing.as_ref());
    let at = known.map_or_else(|| on_the_map(&draft.place, home, cfg.km), Ok).map_err(|why| vec![why])?;
    if at.km(home) > cfg.km {
        return Err(vec![tr!("races_it_is_too_far", max = cfg.km)]);
    }
    let pages = draft.pages().into_iter().map(|url| { let read = web::page(&url, false).1; (url, read) }).collect();
    if known.is_none() && !races::names_town(&pages, &draft.place) {
        return Err(vec![tr!("races_no_page_names_the_town", place = draft.place)]);
    }
    let now = clock::now_ts();
    let race = draft.check(&pages, &cfg.distances, at, now, clock::local_date(now, tz))?;
    let known = rt(shared).notes.races.clone();
    let old = known.iter().find(|r| r.same(&race));
    let listing = listing.or_else(|| listed(old?.calendar.as_deref()));
    if against(listing.as_ref(), old.is_some_and(|r| r.checked == 0)).is_some() {
        return Err(vec![tr("races_the_calendar_says_its_closed").into()]);
    }
    if known.iter().any(|old| race.maybe_same(old) && !race.back(old)) {
        return Err(vec![tr("races_it_was_found_closed").into()]);
    }
    Ok(race)
}

// ---- the same pages again ----

/// Reads the pages of the races again: what is sold out by now goes at once.
fn check_all(shared: &Shared) {
    if std::mem::replace(&mut rt(shared).checking, true) {
        return;
    }
    emit(shared);
    let found = check_races(shared, None);
    {
        let mut r = rt(shared);
        // One that doesn't show any more may stay silent for good.
        let now = clock::now_ts();
        let hurry = found.iter().all(|(found, _)| *found == Check::Unknown) || found.iter().any(|(found, checked)| *found == Check::Unknown && now - checked < races::FRESH);
        (r.checking, r.checked, r.silent) = (false, now, hurry);
    }
    emit(shared);
}

/// Reads the pages of the races again, or of the `only` one, and says what came of each, and when it
/// was last found open.
fn check_races(shared: &Shared, only: Option<(&str, NaiveDate)>) -> Vec<(Check, Ts)> {
    let today = clock::local_date(clock::now_ts(), settings(shared).1);
    let list: Vec<Race> = rt(shared).notes.races.iter().filter(|r| r.date > today && r.shut.is_empty() && !r.stale && only.is_none_or(|(page, date)| r.page == page && r.date == date)).cloned().collect();
    let read = each(list, |mut race| {
        let was = race.checked;
        // Turned off meanwhile: nothing goes online any more.
        if !enabled(shared) {
            return (race, Check::Unknown, was);
        }
        let pages = race.read().into_iter().map(|url| { let read = web::page(&url, true).1; (url, read) }).collect();
        let mut found = race.check(&pages, clock::now_ts());
        if found != Check::Closed {
            if let Some(says) = against(listed(race.calendar.as_deref()).as_ref(), was == 0) {
                (found, race.checked) = (says, 0);
            }
        }
        (race, found, was)
    });
    let found = read.iter().map(|(race, found, _)| (*found, race.checked)).collect();
    if !read.is_empty() {
        let _ = change(shared, |n| {
            for (race, found, was) in read {
                // Unless the agent has saved it anew meanwhile.
                if let Some(saved) = n.races.iter_mut().find(|r| r.page == race.page && r.date == race.date && r.pages == race.pages) {
                    // No answer is no news, and another look may have found it closed meanwhile.
                    if found == Check::Closed || found == Check::Open && saved.checked == was {
                        saved.checked = race.checked;
                    }
                    saved.open.retain(|o| race.open.contains(o));
                    if found == Check::Closed {
                        (saved.shut, saved.said_open, saved.stale) = (race.shut, race.said_open, race.stale);
                    }
                }
            }
            n.tidy(today);
            Ok(())
        });
    }
    found
}

// ---- the iPhone ----

/// Sends the coach's word and the races to the web app when they changed, and every 10 hours (ntfy
/// keeps messages 12 h). Called by the iPhone thread, and before a push.
pub fn publish(shared: &Shared, now: Ts) {
    let (cfg, tz) = settings(shared);
    if !cfg.coach_on() {
        return;
    }
    let msg = {
        let r = rt(shared);
        let msg = coach::for_phone(&r.notes, &cfg.coach, tz, now, r.run.as_ref().map(|run| run.job));
        if r.published.as_ref().is_some_and(|(sent, at)| *sent == msg && now - at < 10 * 60 * MIN) {
            return;
        }
        msg
    };
    let mut dated = msg.clone();
    dated["at"] = json!(now);
    if crate::iphone::send(shared, &dated) == Ok(true) {
        rt(shared).published = Some((msg, now));
    }
}

/// A new iPhone: it gets everything again.
pub fn forget_published(shared: &Shared) {
    rt(shared).published = None;
}

/// What the web app asks of the coach. It waits ten minutes: asked while the PC was off, nothing is
/// done hours later.
pub fn from_phone(shared: &Arc<Shared>, msg: &Value) {
    let (asked, now) = (serde_json::from_value::<Job>(msg["ask"].clone()), clock::now_ts());
    if let (Ok(job), true) = (asked, now - msg["at"].as_i64().unwrap_or(0) <= 10 * MIN) {
        let refused = work(shared, By::Phone, vec![job]).err().filter(|_| enabled(shared) && rt(shared).run.is_none());
        if let Some(text) = refused {
            let _ = change(shared, |n| {
                n.failed = Some(Failed { at: now, text, details: String::new() });
                Ok(())
            });
        }
    }
}

// ---- what the windows ask for ----

pub fn coach_state(s: &Shared) -> CoachView {
    let ((cfg, tz), now) = (settings(s), clock::now_ts());
    let r = rt(s);
    CoachView {
        word: r.notes.word.clone(),
        races: r.notes.shown(&cfg.coach, tz, now).into_iter().cloned().collect(),
        unchecked: r.notes.unchecked(&cfg.coach, tz, now),
        at_work: r.run.as_ref().map(|run| run.job),
        // The thread reads them in a moment, after a sleep once the network is there.
        checking: r.checking || !s.demo && r.unchecked_for(CHECK_SEEN, now),
        failed: r.notes.failed.clone(),
        looked: r.notes.looked(&cfg.coach, tz),
        next: r.notes.next_by_itself(Job::Races, &cfg.coach, tz, now),
        home: r.notes.home(&cfg.coach, tz).ok().cloned(),
        around: r.notes.around(&cfg.coach, tz),
    }
}

/// "Find races" or "Ask the coach".
pub fn coach_work(s: &Arc<Shared>, job: Job) -> Result<(), String> {
    work(s, By::Hand, vec![job])
}

/// The races are on the screen: unless that was done lately, their pages are read again.
pub fn coach_seen(s: &Arc<Shared>) {
    rt(s).seen = clock::now_ts();
    wake(s);
}

/// Opens the organiser's page of a race, unless the entries have closed since the last look.
/// Reads its pages first: never on a UI thread.
pub fn coach_open(s: &Shared, page: &str, date: NaiveDate) -> Result<(), String> {
    check_on(s)?;
    if check_races(s, Some((page, date))).first().is_none_or(|(found, _)| *found == Check::Closed) {
        return Err(tr("races_something_about_entries_has_changed").into());
    }
    let url = web::address(page).ok_or(tr("races_only_public_https_pages"))?;
    crate::system::open_page(url.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sport::tests::app;
    use clockmanage_core::chrono::{self, Datelike};
    use clockmanage_core::geo::Address;
    use clockmanage_core::page::Page;

    const PRAHA: Point = Point { lat: 50.088, lon: 14.4208 };

    fn on(name: &str) -> (Arc<Shared>, std::sync::Arc<std::sync::Mutex<crate::sport::tests::Seen>>, std::path::PathBuf) {
        let (shared, seen, dir) = app(name);
        live_in(&shared, Some(PRAHA));
        shared.lock().cfg.sport.coach.enabled = true;
        (shared, seen, dir)
    }

    fn live_in(shared: &Shared, at: Option<Point>) {
        let mut g = shared.lock();
        g.cfg.address = Address { at, ..Address::default() };
        g.cfg.normalize();
    }

    fn put(url: &str, text: &str) {
        let text = format!("{text}\nTrať vede po rovné cyklostezce podél řeky v Nymburku a zpět na náměstí. Zázemí, šatny, sprchy a úschovna jsou ve sportovní hale hned vedle startu, parkování je zdarma na louce za stadionem.");
        web::tests::SITES.lock().unwrap().insert(url.into(), Read::Page(Page { text, ..Page::default() }));
    }

    #[test]
    fn a_race_shows_only_as_long_as_one_can_enter_it() {
        let (shared, seen, dir) = on("races");
        let url = "https://coach-test.cz/beh";
        let date = chrono::Utc::now().date_naive() + chrono::Duration::days(90);
        let page = |more: &str| put(url, &format!("{}. {}. {}\nPůlmaraton: registrace je otevřena\n{more}", date.day(), date.month(), date.year()));
        page("");
        let race = |quote: &str| json!({ "name": "Běh kolem řeky", "date": date, "place": "Nymburk, Czechia", "page": url, "entry_page": url, "open": [{ "distance": "half", "quote": quote }] });
        // One with a made-up quote, one that isn't a race at all, and a real one.
        let said = tool(&shared, "add_races", json!({ "races": [race("Registrace na maraton běží"), { "name": "x" }, race("Půlmaraton: registrace je otevřena")] })).unwrap();
        assert_eq!((&said["saved"], said["refused"].as_array().unwrap().len(), &said["races_in_the_app"]), (&json!(["Běh kolem řeky"]), 2, &json!(1)), "{said}");
        assert_eq!(seen.lock().unwrap().notices.len(), 1, "nobody asked for it here: the app says so");
        let races = || coach_state(&shared).races.len();
        check_all(&shared);
        assert_eq!(races(), 1);
        // The site is down: nobody knows.
        web::tests::SITES.lock().unwrap().insert(url.into(), Read::Silent("timeout".into()));
        check_all(&shared);
        assert!(races() == 1 && rt(&shared).silent);
        let word = |race: Option<&str>| tool(&shared, "set_coach_word", json!({ "mood": "calm", "headline": "Начало есть", "text": "Одна тренировка.", "next": "Бегайте дважды в неделю.", "race": race })).unwrap();
        word(Some(url));
        page("Půlmaraton: VYPRODÁNO");
        check_all(&shared);
        assert_eq!(races(), 0);
        assert!(coach_state(&shared).word.is_none(), "it advised this race");
        assert!(coach_open(&shared, url, date).is_err());
        // It is so on the disk too. Older news leave the page; that doesn't bring the race back.
        let kept = CoachRt::load(&shared.store).notes.races.remove(0);
        assert!(kept.checked == 0 && !kept.shut.is_empty() && !kept.said_open.is_empty());
        page("");
        check_all(&shared);
        let again = |quote: &str| tool(&shared, "add_races", json!({ "races": [race(quote)] })).unwrap()["saved"].as_array().unwrap().len();
        assert_eq!((races(), again("Půlmaraton: registrace je otevřena"), races()), (0, 0, 0));
        // New words of the organiser do.
        page("Uvolnili jsme padesát míst, přihlášky běží");
        assert_eq!((again("Půlmaraton: registrace je otevřena"), again("Uvolnili jsme padesát míst, přihlášky běží"), races()), (0, 1, 1));
        // Sold out once more: the English page that nobody has brought up to date doesn't bring it back.
        page("Půlmaraton: VYPRODÁNO");
        check_all(&shared);
        let english = format!("{url}/en");
        put(&english, &format!("{}. {}. {}\nHalf marathon: registration is open", date.day(), date.month(), date.year()));
        let other = json!({ "name": "Run around the river", "date": date, "place": "Nymburk, Czechia", "page": english, "entry_page": english, "entries_until": "", "open": [{ "distance": "half", "quote": "Half marathon: registration is open" }] });
        let said = tool(&shared, "add_races", json!({ "races": [other] })).unwrap();
        assert_eq!((&said["refused"][0]["why"][0], races()), (&json!(tr("races_it_was_found_closed")), 0));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_coach_speaks_and_is_asked_only_while_it_is_on() {
        let (shared, seen, dir) = on("word");
        let word = json!({ "mood": "happy", "headline": "Хорошая неделя", "text": "Две тренировки из двух.", "next": "В среду — зал." });
        tool(&shared, "set_coach_word", word.clone()).unwrap();
        assert_eq!(seen.lock().unwrap().notices, ["Хорошая неделя"]);
        assert_eq!(coach_state(&shared).word.unwrap().next, "В среду — зал.");
        assert!(tool(&shared, "set_coach_word", json!({ "mood": "angry" })).is_err());
        // In a run of its own the end of the run is the news.
        rt(&shared).run = Some(Run::new(Job::Word, &Coach::default(), &None));
        tool(&shared, "set_coach_word", word).unwrap();
        assert!(rt(&shared).run.as_ref().unwrap().saved && seen.lock().unwrap().notices.len() == 1);
        assert_eq!(work(&shared, By::Hand, vec![Job::Word]).unwrap_err(), tr("coach_the_coach_is_at_work_already"));
        rt(&shared).run = None;
        assert!(tool(&shared, "get_training", json!({})).unwrap()["weeks"].is_array());
        shared.lock().cfg.sport.enabled = false;
        assert!(work(&shared, By::Hand, vec![Job::Word]).is_err() && coach_open(&shared, "https://coach-test.cz", NaiveDate::MAX).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_town_and_its_country_may_be_written_in_two_languages() {
        assert_eq!(towns("Wien, Austria").unwrap()[0].code, "AT");
        assert!(towns("Wien, Madrid").unwrap().is_empty() && towns("Wien, Offline").is_err());
        assert_eq!(towns("Dvur Kralove").unwrap()[0].name, "Dvur-Kralove");
    }

    #[test]
    fn races_are_looked_for_only_when_it_is_known_where() {
        let (shared, _, dir) = on("where");
        let search = || work(&shared, By::Hand, vec![Job::Races]).unwrap_err();
        // Without an address it is the city of the time zone.
        live_in(&shared, None);
        assert_eq!(search(), tr("address_add_your_address_first"), "the zone is a bare offset");
        let zone = |name: &str| shared.lock().cfg.tz = Some(name.into());
        for (tz, why) in [("Europe/London", tr!("races_the_map_doesnt_answer", error = "timed out")), ("Europe/Paris", tr!("coach_the_map_doesnt_know_city", city = "Paris"))] {
            zone(tz);
            assert_eq!(search(), why);
            assert!(tool(&shared, "get_races", json!({})).is_err() && coach_state(&shared).home.is_none());
        }
        for (tz, city) in [("Europe/Madrid", "Madrid, Spain"), ("Europe/Vienna", "Vienna, Austria")] {
            zone(tz);
            find_home(&shared).unwrap();
            assert_eq!(coach_state(&shared).around, tr!("coach_city_up_to_km", city = city, km = 50));
        }
        // An address needs no map.
        zone("Europe/London");
        live_in(&shared, Some(PRAHA));
        find_home(&shared).unwrap();
        assert_eq!(coach_state(&shared).around, tr!("coach_up_to_km_from_your_address", km = 50));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_calendar_is_searched_near_home() {
        let (shared, _, dir) = on("near");
        let in_days = |days: i64| (chrono::Utc::now().date_naive() + chrono::Duration::days(days)).to_string();
        let day = in_days(60);
        let page = |html: String| Ok::<_, Read>(html);
        // Two lists: both distances of "both" stand in both, and one of the pages has another page after it.
        let race = |slug: &str, date: &str, lat: f64| {
            let item = json!({ "@type": "ItemList", "itemListElement": [{ "item": { "name": slug, "url": format!("{}/en/event/{slug}", races::CALENDAR), "startDate": date, "location": { "address": { "addressLocality": slug }, "geo": { "latitude": lat, "longitude": 14.42 } } } }] });
            format!("<script type=\"application/ld+json\">{item}</script><body><div data-race-url=\"{}/en/event/{slug}\"></div></body>", races::CALENDAR)
        };
        let at = |path: &str, html: Result<String, Read>| web::tests::HTML.lock().unwrap().insert(format!("{}/{path}", races::CALENDAR), html);
        for part in ["10k-races", "half-marathons", "marathon-calendar"] {
            at(&format!("{part}/testland"), page(format!("<a href=\"{}/{part}/testland/stred\" class=\"rl-region-link\"><span>Střed</span> <span>7</span></a>", races::CALENDAR)));
        }
        at("10k-races/testland/stred", page(race("both", &day, 50.3) + "<a href=\"?page=2\">2</a>"));
        at("10k-races/testland/stred?page=2", page(race("later", &in_days(330), 50.1) + &race("near", &day, 50.1) + &race("tomorrow", &in_days(1), 50.1)));
        at("half-marathons/testland/stred", page(race("both", &day, 50.3) + &race("far", &day, 53.5)));
        at("marathon-calendar/testland/stred", Err(Read::Gone));
        let find = |args: Value| tool(&shared, "find_races", args);
        assert_eq!(find(json!({ "country": "Testland" })).unwrap()["regions"], json!([{ "region": "stred", "name": "Střed", "races_a_year": { "10k": 7, "half": 7, "marathon": 7 } }]));
        let found = find(json!({ "country": "Testland", "regions": ["stred"] })).unwrap();
        let races = found["races"].as_array().unwrap();
        let names: Vec<_> = races.iter().map(|r| r["name"].as_str().unwrap()).collect();
        assert_eq!((names, &found["too_far"]), (vec!["near", "both", "later"], &json!(1)), "{found}");
        assert!(races.iter().all(|r| r.get("km").is_none()), "how far each is from the address is nobody's business");
        assert_eq!(find(json!({ "country": "Тестландия" })).unwrap_err(), tr("races_the_country_in_english"));
        // A run that finds nothing near by has done what it was asked for; one with races still to read has not.
        let read = |args: Value| {
            let (cfg, home) = (shared.lock().cfg.sport.coach.clone(), rt(&shared).notes.home.clone());
            rt(&shared).run = Some(Run::new(Job::Races, &cfg, &home));
            let found = find(args);
            assert!(found.as_ref().is_ok_and(|f| f["minutes_left"] == 9) || found.is_err());
            (found.map(|f| f["races"].as_array().map(Vec::len)).ok(), rt(&shared).run.take().unwrap().read)
        };
        for part in ["10k-races", "half-marathons", "marathon-calendar"] {
            at(&format!("{part}/noland"), Err(Read::Gone));
            at(&format!("{part}/downland"), Err(Read::Silent("503".into())));
        }
        assert_eq!(read(json!({ "country": "Testland" })), (Some(None), false), "only its regions");
        assert_eq!(read(json!({ "country": "Testland", "regions": ["stred"] })), (Some(Some(3)), false));
        assert_eq!(read(json!({ "country": "Noland" })), (Some(Some(0)), true));
        assert_eq!(read(json!({ "country": "Downland" })), (None, false));
        // Turned off in the middle of it: nothing more goes online.
        shared.lock().cfg.sport.coach.enabled = false;
        assert_eq!(read(json!({ "country": "Testland", "regions": ["stred"] })).0, Some(Some(0)));
        assert_eq!(tool(&shared, "read_race_pages", json!({ "pages": ["https://coach-off.cz"] })).unwrap(), json!({ "pages": [null] }));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_calendars_answer_gives_no_more_away_than_the_rounded_point() {
        let (shared, _, dir) = on("rounded");
        let date = (chrono::Utc::now().date_naive() + chrono::Duration::days(60)).to_string();
        // By the exact home "south" is the nearest to the one, "near" to the other; "edge" is within 50 km
        // of only one of them.
        let list: Vec<Value> = [("near", 50.1), ("south", 50.02), ("edge", 50.58)]
            .map(|(slug, lat)| json!({ "item": { "name": slug, "url": format!("{}/en/event/{slug}", races::CALENDAR), "startDate": date, "location": { "geo": { "latitude": lat, "longitude": 14.42 } } } }))
            .into();
        let rows: String = list.iter().map(|race| format!("<div data-race-url={}></div>", race["item"]["url"])).collect();
        let html = format!("<script type=\"application/ld+json\">{}</script><body>{rows}</body>", json!({ "@type": "ItemList", "itemListElement": list }));
        web::tests::HTML.lock().unwrap().insert(format!("{}/10k-races/cellland", races::CALENDAR), Ok(html));
        let found = |lat: f64| {
            live_in(&shared, Some(Point { lat, lon: 14.42 }));
            tool(&shared, "find_races", json!({ "country": "Cellland" })).unwrap()
        };
        let (one, other) = (found(50.051), found(50.149));
        assert_eq!(one["races"].as_array().unwrap().iter().map(|r| &r["name"]).collect::<Vec<_>>(), ["near", "south", "edge"], "{one}");
        assert_eq!(one, other);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_race_far_from_home_is_refused() {
        let (shared, _, dir) = on("far");
        let (url, calendar) = ("https://coach-far.cz/beh", "https://running.life/en/event/far");
        let date = chrono::Utc::now().date_naive() + chrono::Duration::days(90);
        put(url, &format!("{}. {}. {}\nPůlmaraton: registrace je otevřena", date.day(), date.month(), date.year()));
        let save = |place: &str, calendar: Option<&str>| {
            let race = json!({ "name": "Běh", "date": date, "place": place, "page": url, "entry_page": url, "calendar": calendar, "open": [{ "distance": "half", "quote": "Půlmaraton: registrace je otevřena" }] });
            tool(&shared, "add_races", json!({ "races": [race] })).unwrap()["refused"][0]["why"][0].as_str().map(String::from)
        };
        assert_eq!(save("Madrid, Spain", None), Some(tr!("races_it_is_too_far", max = 50)));
        assert_eq!(save("Kdesi, Czechia", None), Some(tr!("races_the_map_doesnt_know_the_town", place = "Kdesi, Czechia")));
        assert_eq!(save("Madrid, Czechia", None), Some(tr!("races_the_map_doesnt_know_the_town", place = "Madrid, Czechia")));
        assert_eq!(save("Praha, Czechia", None), Some(tr!("races_no_page_names_the_town", place = "Praha, Czechia")));
        // There are two, and only one of them is near.
        let why = save("Jesenice, Czechia", None).unwrap();
        assert!(why.contains("Jesenice, Plzeň, Czechia") && why.contains("Jesenice, Praha, Czechia"), "{why}");
        assert_eq!(save("Jesenice, Plzeň, Czechia", None), Some(tr!("races_it_is_too_far", max = 50)));
        // The calendar knows better than the agent's words, unless it has another race there.
        let event = |lat: f64, day: NaiveDate| web::tests::HTML.lock().unwrap().insert(calendar.into(), Ok(format!("<script type=\"application/ld+json\">{}</script>", json!({ "startDate": day, "location": { "geo": { "latitude": lat, "longitude": 14.42 } } }))));
        event(53.5, date);
        assert_eq!(save("Nymburk, Czechia", Some(calendar)), Some(tr!("races_it_is_too_far", max = 50)));
        event(50.4, date - chrono::Duration::days(365));
        assert_eq!(save("Praha, Czechia", Some(calendar)), Some(tr!("races_no_page_names_the_town", place = "Praha, Czechia")));
        event(50.4, date);
        assert_eq!(save("Praha, Czechia", Some(calendar)), None);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn what_the_calendar_knows_holds_until_it_says_otherwise() {
        let (shared, _, dir) = on("calendar");
        let (url, calendar) = ("https://coach-calendar.cz/beh", "https://running.life/race/beh");
        let date = chrono::Utc::now().date_naive() + chrono::Duration::days(90);
        put(url, &format!("{}. {}. {}\nPůlmaraton: registrace je otevřena", date.day(), date.month(), date.year()));
        let says = |html: Result<&str, Read>| web::tests::HTML.lock().unwrap().insert(calendar.into(), html.map(String::from));
        let sold_out = "<div class=\"race-status-banner-sold-out\">";
        let races = || { check_all(&shared); coach_state(&shared).races.len() };
        says(Ok(""));
        let race = json!({ "name": "Běh", "date": date, "place": "Nymburk, Czechia", "page": url, "entry_page": url, "calendar": calendar, "open": [{ "distance": "half", "quote": "Půlmaraton: registrace je otevřena" }] });
        assert_eq!(tool(&shared, "add_races", json!({ "races": [race.clone()] })).unwrap()["refused"], json!([]));
        // Its silence says nothing about a race that is open by the organiser's own words.
        says(Err(Read::Silent("503".into())));
        assert_eq!(races(), 1);
        says(Ok(sold_out));
        assert_eq!(races(), 0);
        says(Err(Read::Silent("503".into())));
        assert_eq!(races(), 0, "it came back because the calendar was down");
        // Nor by an agent that found only the organiser's page.
        let mut again = race.clone();
        again.as_object_mut().unwrap().remove("calendar");
        let save = |race: &Value| tool(&shared, "add_races", json!({ "races": [race] })).unwrap()["refused"].as_array().unwrap().len();
        assert_eq!(save(&again), 1);
        says(Ok(sold_out));
        assert_eq!(save(&again), 1);
        says(Ok(""));
        assert_eq!(races(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_run_looks_where_the_user_lived_when_it_began() {
        let (shared, _, dir) = on("moved");
        let url = "https://coach-moved.cz/beh";
        let date = chrono::Utc::now().date_naive() + chrono::Duration::days(90);
        put(url, &format!("{}. {}. {}\nPůlmaraton: registrace je otevřena", date.day(), date.month(), date.year()));
        let (cfg, home) = (shared.lock().cfg.sport.coach.clone(), rt(&shared).notes.home.clone());
        rt(&shared).run = Some(Run::new(Job::Races, &cfg, &home));
        live_in(&shared, Some(Point { lat: 40.4165, lon: -3.7026 }));
        let said = tool(&shared, "add_races", json!({ "races": [{ "name": "Běh", "date": date, "place": "Nymburk, Czechia", "page": url, "entry_page": url, "open": [{ "distance": "half", "quote": "Půlmaraton: registrace je otevřena" }] }] })).unwrap();
        assert_eq!((&said["refused"], coach_state(&shared).races.len()), (&json!([]), 0), "it is far from Madrid");
        live_in(&shared, Some(PRAHA));
        assert_eq!(coach_state(&shared).races.len(), 1);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn the_schedule_starts_the_day_after_it_is_turned_on() {
        let (shared, _, dir) = on("schedule");
        let (cfg, tz) = settings(&shared);
        let due = || rt(&shared).notes.due(&cfg.coach, tz, clock::now_ts());
        assert_eq!(due(), [Job::Races, Job::Word], "never worked; it is noon here");
        switched(&shared);
        assert_eq!(due(), []);
        // What a run came to before it was turned off is no news afterwards.
        rt(&shared).waiting = Some((1, None));
        shared.lock().cfg.sport.coach.enabled = false;
        switched(&shared);
        assert!(rt(&shared).waiting.is_none());
        shared.lock().cfg.sport.coach.enabled = true;
        for every_days in coach::EVERY_DAYS {
            shared.lock().cfg.sport.coach.every_days = every_days;
            assert_eq!(Some(coach_state(&shared).next), clock::local_date(clock::now_ts(), tz).succ_opt(), "however often");
        }
        assert!(!rt(&shared).unchecked_for(CHECK, clock::now_ts()), "no races, nothing to read");
        let _ = std::fs::remove_dir_all(dir);
    }
}
