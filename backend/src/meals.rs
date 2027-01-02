//! Meals, an optional feature: delivery service data for the agent, the agent run before each
//! meal and the picks, which also go to the paired iPhone (`crate::iphone`). While Meals is off
//! its thread doesn't even start, or sleeps.

use std::collections::HashMap;
use std::io::{Read, Write};
use std::process::{Command, Stdio};
use std::sync::{Arc, Mutex, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

use clockmanage_core::chrono::NaiveDate;
use clockmanage_core::clock::{self, Ts};
use clockmanage_core::mcp::MealPick;
use clockmanage_core::meals::{self, Dish, PickDish, PickVenue, Picks, Venue, SERVICES};
use clockmanage_core::wolt;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use serde::Serialize;
use serde_json::{json, Value};

use crate::app::Shared;

const CACHE_MS: Ts = 10 * 60_000;
const AGENT_TIMEOUT: Duration = Duration::from_secs(600);

/// What cached venues were fetched for: the service id, the address and the distance limit.
type VenuesKey = (&'static str, f64, f64, f64);

#[derive(Default)]
pub struct MealsRt {
    picks: Option<Picks>,
    /// The run now: its meal time ("" by hand), kind, and whether the iPhone asked for it.
    running: Option<(String, String, bool)>,
    error: Option<String>,
    venues: Option<(Ts, VenuesKey, Vec<Venue>)>,
    dishes: HashMap<String, Dish>,
    published: Option<(String, Ts)>,
}

#[derive(Serialize)]
pub struct MealsView {
    /// The brand name of the chosen delivery service.
    pub service: &'static str,
    /// Every delivery service: (id, brand name).
    pub services: Vec<(&'static str, &'static str)>,
    /// Where Claude Code was found; `None` when it isn't installed.
    pub claude: Option<String>,
    pub picks: Option<Picks>,
    pub running: bool,
    pub error: Option<String>,
    /// An iPhone takes the picks as notifications (paired in Settings → Phone).
    pub paired: bool,
}

fn rt(shared: &Shared) -> std::sync::MutexGuard<'_, MealsRt> {
    shared.meals.lock().unwrap_or_else(|e| e.into_inner())
}

/// Shared blocking HTTP client for the backend and shells (Meals, iPhone, self-updater).
/// Callers set per-request timeouts on their builders (e.g. 25 s for API calls, 30 min for updates).
pub fn http_client() -> &'static reqwest::blocking::Client {
    static CLIENT: OnceLock<reqwest::blocking::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
        reqwest::blocking::Client::builder()
            .user_agent(concat!("ClockManage/", env!("CARGO_PKG_VERSION"), " (+https://github.com/NikGob/ClockManage)"))
            .connect_timeout(Duration::from_secs(20))
            .build()
            .expect("http client")
    })
}

pub(crate) fn http() -> &'static reqwest::blocking::Client {
    http_client()
}

/// JSON from a delivery service, or the geocoder (`from` names it in the error).
fn get_json(from: &str, req: reqwest::blocking::RequestBuilder) -> Result<Value, String> {
    let res = req.timeout(Duration::from_secs(25)).send().map_err(|e| tr!("meals_service_didnt_answer", service = from, error = e))?;
    if !res.status().is_success() {
        return Err(tr!("meals_service_didnt_answer", service = from, error = res.status()));
    }
    res.json().map_err(|e| tr!("meals_service_didnt_answer", service = from, error = e))
}

fn picks_path(shared: &Shared) -> std::path::PathBuf {
    shared.store.dir.join("meals.json")
}

fn emit(shared: &Shared) {
    shared.host.event(crate::UiEvent::Meals);
}

fn save_cfg(shared: &Shared, f: impl FnOnce(&mut clockmanage_core::meals::Meals)) {
    {
        let mut g = shared.lock();
        f(&mut g.cfg.meals);
        shared.store.save_config(&g.cfg);
    }
    shared.host.event(crate::UiEvent::Config);
}

/// The meals thread, once Meals has been on since the app started.
static THREAD: OnceLock<Thread> = OnceLock::new();

/// Call at start and after Meals is turned on or off: starts the meals thread the first time
/// Meals is on and wakes it after a change. While Meals is off there is no thread, or it sleeps.
pub fn wake(shared: &Arc<Shared>) {
    if let Some(t) = THREAD.get() {
        t.unpark();
    } else if enabled(shared) {
        THREAD.get_or_init(|| start(shared.clone()));
    }
}

fn enabled(shared: &Shared) -> bool {
    shared.lock().cfg.meals.enabled
}

/// Refuses while Meals is off (say, a command from a screen left open when it was turned off).
fn check_on(shared: &Shared) -> Result<(), String> {
    if enabled(shared) {
        Ok(())
    } else {
        Err(tr("meals_food_picks_are_off_turn_them").to_string())
    }
}

fn start(shared: Arc<Shared>) -> Thread {
    rt(&shared).picks = crate::store::read_json(&picks_path(&shared));
    let handle = std::thread::Builder::new().name("meals".into()).spawn(move || {
        loop {
            if !enabled(&shared) {
                std::thread::park();
                continue;
            }
            std::thread::park_timeout(Duration::from_secs(5));
            let now = clock::now_ts();
            if let Some(meal) = due_meal(&shared, now) {
                let _ = run_agent(shared.clone(), Some(meal), meals::kind_at(meal), false);
            }
        }
    });
    handle.expect("meals thread").thread().clone()
}

fn due_meal(shared: &Shared, now: Ts) -> Option<u32> {
    let (times, lead, tz, ready) = {
        let g = shared.lock();
        let m = &g.cfg.meals;
        (m.times.clone(), m.lead_min, g.cfg.tz_spec(), !m.diet.trim().is_empty() && m.location().is_some())
    };
    let r = rt(shared);
    if !ready || r.running.is_some() {
        return None;
    }
    let today = clock::local_date(now, tz);
    let picked: Vec<u32> = r
        .picks
        .iter()
        .filter(|p| clock::local_date(p.at, tz) == today)
        .filter_map(|p| clock::parse_hm(&p.meal))
        .collect();
    let tried: Vec<u32> = {
        let mut t = TRIED.lock().unwrap_or_else(|e| e.into_inner());
        t.retain(|(d, _)| *d == today);
        t.iter().map(|(_, m)| *m).collect()
    };
    meals::due(&times, lead, clock::minute_of_day(now, tz), &[picked, tried].concat())
}

/// Meals already tried today (a failed run is not retried every few seconds).
static TRIED: Mutex<Vec<(NaiveDate, u32)>> = Mutex::new(Vec::new());

pub fn view(shared: &Shared) -> MealsView {
    let (paired, service) = {
        let g = shared.lock();
        (g.cfg.iphone.subscription.is_some(), g.cfg.meals.service.clone())
    };
    let r = rt(shared);
    MealsView {
        service: meals::service_name(&service),
        services: SERVICES.to_vec(),
        claude: find_claude().map(|p| p.display().to_string()),
        picks: r.picks.clone(),
        running: r.running.is_some(),
        error: r.error.clone(),
        paired,
    }
}

// ---- delivery services ----

/// A delivery service Meals picks food from. Wolt is the first. Another one (Yandex Eda,
/// Samokat, Kuper…) implements this, gets its id in `clockmanage_core::meals::SERVICES` and its
/// arm in `service()`; its picture host also goes into the CSP `img-src` of `tauri.conf.json` (the web UI).
/// Prices are in minor units of the venue's currency (ISO 4217).
pub trait Service: Sync {
    /// The brand name, as in `SERVICES`.
    fn name(&self) -> &'static str;
    /// Restaurants and grocery stores that deliver to `at` within `max_km`, nearest first.
    fn nearby(&self, at: (f64, f64), max_km: f64) -> Result<Vec<Venue>, String>;
    /// Dishes and products matching `query` that deliver to `at` (the distance is checked later).
    fn search(&self, query: &str, at: (f64, f64)) -> Result<Vec<Dish>, String>;
    /// The menu of a restaurant; empty for a store that lists none.
    fn menu(&self, venue: &Venue) -> Result<Vec<Dish>, String>;
    /// The page of one dish or product.
    fn item_url(&self, venue: &Venue, id: &str) -> String;
    /// A picture URL sized for `width` pixels (or as it is).
    fn image(&self, url: &str, width: u32) -> String;
    /// Whether the app may open `url` as a page of this service.
    fn owns(&self, url: &str) -> bool;
}

/// The service of an id of `SERVICES`.
fn service(id: &str) -> &'static dyn Service {
    match id {
        "wolt" => &Wolt,
        // An unknown id never stays in the config (`Meals::normalize`).
        _ => &Wolt,
    }
}

struct Wolt;

impl Service for Wolt {
    fn name(&self) -> &'static str {
        "Wolt"
    }

    fn nearby(&self, at: (f64, f64), max_km: f64) -> Result<Vec<Venue>, String> {
        let page = get_json(self.name(), http().get(format!("https://consumer-api.wolt.com/v1/pages/restaurants?lat={}&lon={}", at.0, at.1)))?;
        let mut list = wolt::parse_venues(&page, at, max_km);
        // Stores are not on the restaurants page; a store list that fails leaves just the restaurants.
        if let Ok(page) = get_json(self.name(), http().get(format!("https://consumer-api.wolt.com/v1/pages/venue-list/category-grocery?lat={}&lon={}", at.0, at.1))) {
            let stores: Vec<Venue> = wolt::parse_venues(&page, at, max_km).into_iter().filter(|v| v.store && !list.iter().any(|r| r.slug == v.slug)).collect();
            list.extend(stores);
        }
        Ok(list)
    }

    fn search(&self, query: &str, at: (f64, f64)) -> Result<Vec<Dish>, String> {
        let page = get_json(self.name(), http().post("https://restaurant-api.wolt.com/v1/pages/search").json(&json!({ "q": query, "target": "items", "lat": at.0, "lon": at.1 })))?;
        Ok(wolt::parse_search(&page))
    }

    fn menu(&self, venue: &Venue) -> Result<Vec<Dish>, String> {
        let page = get_json(self.name(), http().get(format!("https://consumer-api.wolt.com/consumer-api/consumer-assortment/v1/venues/slug/{}/assortment", venue.slug)))?;
        Ok(wolt::parse_menu(&page, &venue.slug, &venue.currency))
    }

    fn item_url(&self, venue: &Venue, id: &str) -> String {
        wolt::dish_url(&venue.url, id)
    }

    fn image(&self, url: &str, width: u32) -> String {
        wolt::sized(url, width)
    }

    fn owns(&self, url: &str) -> bool {
        url.starts_with("https://wolt.com/")
    }
}

/// The chosen service and its venues near the address (cached for a few minutes).
fn nearby(shared: &Shared) -> Result<(&'static dyn Service, Vec<Venue>), String> {
    let (at, max_km, id) = {
        let g = shared.lock();
        let m = &g.cfg.meals;
        (m.location().ok_or(tr("meals_set_the_address_first"))?, m.max_km, SERVICES.iter().find(|s| s.0 == m.service).unwrap_or(&SERVICES[0]).0)
    };
    let svc = service(id);
    let key = (id, at.0, at.1, max_km);
    let now = clock::now_ts();
    if let Some((t, k, v)) = &rt(shared).venues {
        if now - t < CACHE_MS && *k == key {
            return Ok((svc, v.clone()));
        }
    }
    let list = svc.nearby(at, max_km)?;
    rt(shared).venues = Some((now, key, list.clone()));
    Ok((svc, list))
}

pub fn food_search(shared: &Shared, query: Option<&str>) -> Result<Value, String> {
    let (svc, venues) = nearby(shared)?;
    let Some(q) = query else {
        let list = |store: bool, n: usize| venues.iter().filter(|v| v.store == store && v.online).take(n).map(|v| json!({
            "slug": v.slug, "name": v.name, "km": v.km, "eta": v.eta, "rating": v.rating, "tags": v.tags.iter().take(3).collect::<Vec<_>>()
        })).collect::<Vec<_>>();
        return Ok(json!({ "service": svc.name(), "restaurants": list(false, 40), "stores": list(true, 15) }));
    };
    let at = shared.lock().cfg.meals.location().ok_or(tr("meals_set_the_address_first"))?;
    let near: HashMap<&str, &Venue> = venues.iter().map(|v| (v.slug.as_str(), v)).collect();
    // Results add up in the agent's context over many searches: few per venue, venue facts once.
    let mut per_venue: HashMap<String, usize> = HashMap::new();
    let found: Vec<Dish> = svc
        .search(q, at)?
        .into_iter()
        .filter(|d| d.available && near.get(d.venue.as_str()).is_some_and(|v| v.online))
        .filter(|d| {
            let n = per_venue.entry(d.venue.clone()).or_default();
            *n += 1;
            *n <= 3
        })
        .take(20)
        .collect();
    let mut seen: HashMap<&str, Value> = HashMap::new();
    for d in &found {
        let v = near[d.venue.as_str()];
        seen.entry(v.slug.as_str()).or_insert_with(|| json!({ "name": v.name, "store": v.store, "km": v.km, "eta": v.eta }));
    }
    let items: Vec<Value> = found
        .iter()
        .map(|d| json!({ "id": d.id, "venue": d.venue, "name": d.name, "description": meals::short(&d.description, 90), "price": d.price }))
        .collect();
    let currency = found.first().map(|d| d.currency.clone()).unwrap_or_default();
    let venues_out = json!(seen);
    let mut r = rt(shared);
    if r.dishes.len() > 400 {
        r.dishes.clear();
    }
    for d in found {
        r.dishes.insert(d.id.clone(), d);
    }
    Ok(json!({ "query": q, "service": svc.name(), "currency": currency, "venues": venues_out, "items": items }))
}

pub fn food_menu(shared: &Shared, slug: &str) -> Result<Value, String> {
    let max_km = shared.lock().cfg.meals.max_km;
    let (svc, venues) = nearby(shared)?;
    let v = venues.iter().find(|v| v.slug == slug).ok_or_else(|| tr!("meals_no_such_restaurant_nearby", venue = slug, km = max_km))?;
    let dishes: Vec<Dish> = svc.menu(v)?.into_iter().filter(|d| d.available).take(60).collect();
    if dishes.is_empty() {
        return Ok(json!({ "venue": v.slug, "name": v.name, "dishes": [], "note": tr("meals_no_menu_here_grocery_stores_list") }));
    }
    // Descriptions for the agent: enough to judge a dish, short enough for dozens of results.
    let out: Vec<Value> = dishes.iter().map(|d| json!({ "id": d.id, "name": d.name, "description": meals::short(&d.description, 90), "price": d.price })).collect();
    let mut r = rt(shared);
    if r.dishes.len() > 400 {
        r.dishes.clear();
    }
    for d in dishes {
        r.dishes.insert(d.id.clone(), d);
    }
    Ok(json!({ "venue": v.slug, "name": v.name, "km": v.km, "eta": v.eta, "online": v.online, "currency": v.currency, "dishes": out }))
}

pub fn set_meal_options(shared: &Shared, picks: Vec<MealPick>) -> Result<Value, String> {
    let max_km = shared.lock().cfg.meals.max_km;
    let (svc, venues) = nearby(shared)?;
    let mut r = rt(shared);
    let mut out = Vec::new();
    let (mut restaurants, mut stores) = (0, 0);
    for p in &picks {
        let v = venues.iter().find(|v| v.slug == p.venue).ok_or_else(|| tr!("meals_no_such_restaurant_nearby", venue = p.venue, km = max_km))?;
        let mut dishes = Vec::new();
        for (id, why) in &p.dishes {
            let d = r.dishes.get(id).filter(|d| d.venue == v.slug).ok_or_else(|| tr!("meals_unknown_dish", id = id))?;
            dishes.push(PickDish {
                name: d.name.clone(),
                price: d.price,
                currency: d.currency.clone(),
                url: svc.item_url(v, &d.id),
                why: why.clone(),
                image: svc.image(&d.image, 160),
            });
        }
        let (count, max) = if v.store { (&mut stores, 5) } else { (&mut restaurants, 5) };
        *count += 1;
        if *count > max {
            continue;
        }
        out.push(PickVenue { name: v.name.clone(), store: v.store, url: v.url.clone(), km: v.km, eta: v.eta.clone(), image: svc.image(&v.image, 600), dishes });
    }
    let (meal, kind) = match &r.running {
        Some((meal, kind, _)) => (meal.clone(), kind.clone()),
        None => (String::new(), now_kind(shared).to_string()),
    };
    let picks = Picks { at: clock::now_ts(), meal, kind, service: svc.name().to_string(), venues: out };
    r.picks = Some(picks.clone());
    r.error = None;
    drop(r);
    let _ = crate::store::write_atomic(&picks_path(shared), &serde_json::to_string_pretty(&picks).unwrap_or_default());
    publish_picks(shared, &picks);
    emit(shared);
    let title = meals::picks_title(&picks);
    let body = picks.venues.iter().map(|v| v.name.as_str()).collect::<Vec<_>>().join(" · ");
    shared.notify(&title, &body);
    let pushed = match crate::iphone::push(shared, &meals::push_payload(&picks, &title)) {
        Ok(sent) => sent,
        Err(e) => {
            rt(shared).error = Some(e.clone());
            emit(shared);
            return Ok(json!({ "shown": true, "pushed": false, "push_error": e }));
        }
    };
    Ok(json!({ "shown": true, "pushed": pushed, "restaurants": picks.venues.len() }))
}

// ---- the agent ----

fn now_kind(shared: &Shared) -> &'static str {
    let tz = shared.lock().cfg.tz_spec();
    meals::kind_at(clock::minute_of_day(clock::now_ts(), tz))
}

/// A notification on the iPhone that its pick failed (it would wait for nothing otherwise).
fn push_failure(shared: &Shared, error: &str) {
    let _ = crate::iphone::push(shared, &json!({ "title": tr("meals_couldnt_pick_food"), "body": error }).to_string());
}

pub fn run_agent(shared: Arc<Shared>, meal: Option<u32>, kind: &str, from_phone: bool) -> Result<(), String> {
    let (cmd, ready_err, tz) = {
        let g = shared.lock();
        let m = &g.cfg.meals;
        let err = if m.diet.trim().is_empty() {
            Some(tr("meals_write_the_diet_first"))
        } else if m.location().is_none() {
            Some(tr("meals_set_the_address_first"))
        } else {
            None
        };
        (m.clone(), err, g.cfg.tz_spec())
    };
    check_on(&shared)?;
    let label = meal.map(clockmanage_core::config::fmt_hm).unwrap_or_default();
    if let Some(m) = meal {
        let today = clock::local_date(clock::now_ts(), tz);
        let mut t = TRIED.lock().unwrap_or_else(|e| e.into_inner());
        t.retain(|(d, _)| *d == today);
        t.push((today, m));
    }
    let fail = |shared: &Shared, e: String| {
        rt(shared).error = Some(e.clone());
        emit(shared);
        if from_phone {
            push_failure(shared, &e);
        }
        Err(e)
    };
    if let Some(e) = ready_err {
        return fail(&shared, e.to_string());
    }
    let mcp = shared.mcp.status.lock().unwrap().clone();
    if !mcp.running {
        // On, but its port is taken: say that, not "turn it on".
        let e = mcp.error.filter(|_| mcp.enabled).unwrap_or_else(|| tr("meals_turn_on_the_mcp_server").to_string());
        return fail(&shared, e);
    }
    {
        let mut r = rt(&shared);
        if r.running.is_some() {
            drop(r);
            if from_phone {
                push_failure(&shared, tr("meals_the_agent_is_already_picking"));
            }
            return Err(tr("meals_the_agent_is_already_picking").to_string());
        }
        r.running = Some((label.clone(), kind.to_string(), from_phone));
        r.error = None;
        r.dishes.clear();
    }
    emit(&shared);
    let config = shared.store.dir.join("meals-mcp.json");
    let _ = crate::store::write_atomic(&config, &json!({ "mcpServers": { "clockmanage": { "type": "http", "url": mcp.url } } }).to_string());
    let line = match agent_line(&cmd, &config.display().to_string(), &mcp.url) {
        Ok(line) => line,
        Err(e) => {
            rt(&shared).running = None;
            return fail(&shared, e);
        }
    };
    let prompt = meals::agent_prompt(&label, kind, clockmanage_core::i18n::get().key());
    std::thread::spawn(move || {
        let before = rt(&shared).picks.as_ref().map(|p| p.at);
        let res = spawn_and_wait(&line, &prompt);
        let mut r = rt(&shared);
        r.running = None;
        let got = r.picks.as_ref().map(|p| p.at) != before;
        let error = (!got).then(|| match res {
            Err(e) => e,
            Ok(out) => meals::agent_gave_up(&out),
        });
        if let Some(e) = &error {
            r.error = Some(e.clone());
        }
        drop(r);
        emit(&shared);
        if let (Some(e), true) = (error, from_phone) {
            push_failure(&shared, &e);
        }
    });
    Ok(())
}

/// Claude Code on PATH, or where its installers put it.
fn find_claude() -> Option<std::path::PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for (var, sub) in [("APPDATA", "npm"), ("USERPROFILE", ".local/bin"), ("HOME", ".local/bin"), ("HOME", ".npm-global/bin")] {
        if let Some(base) = std::env::var_os(var) {
            dirs.push(std::path::PathBuf::from(base).join(sub));
        }
    }
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// The shell line of the chosen agent. Claude Code runs on its own login (`claude`, then
/// `/login`) without the user's settings, hooks and plugins, on [`meals::CLAUDE_MODEL`]
/// (its own default still asks for a retired model), and may call only the meal tools.
fn agent_line(m: &clockmanage_core::meals::Meals, config: &str, url: &str) -> Result<String, String> {
    if m.agent == "custom" {
        if m.agent_cmd.trim().is_empty() {
            return Err(tr("meals_write_the_agent_command_first").to_string());
        }
        return Ok(m.agent_cmd.replace("{mcp_config}", config).replace("{mcp_url}", url));
    }
    let claude = find_claude().ok_or(tr("meals_claude_code_isnt_found_install_it"))?;
    Ok(format!("\"{}\" {}", claude.display(), claude_flags(config)))
}

/// Flags for the built-in Claude Code run. The model id is explicit: `sonnet` still resolves
/// to the retired Sonnet 4.5 inside current Claude Code.
fn claude_flags(config: &str) -> String {
    format!(
        "-p --model {} --setting-sources project,local --mcp-config \"{config}\" --strict-mcp-config --allowedTools \"{}\"",
        meals::CLAUDE_MODEL,
        meals::AGENT_TOOLS
    )
}

fn shell(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.raw_arg(format!("/S /C \"{line}\"")).creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        c.arg("-c").arg(line);
        c
    }
}

/// Runs the agent with the prompt on stdin; the tail of its output when it ends by itself.
fn spawn_and_wait(line: &str, prompt: &str) -> Result<String, String> {
    let mut child = shell(line)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tr!("meals_couldnt_start_the_agent", error = e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes());
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut s = String::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_string(&mut s);
            }
            s
        })
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let started = Instant::now();
    loop {
        if let Ok(Some(_)) = child.try_wait() {
            break;
        }
        if started.elapsed() > AGENT_TIMEOUT {
            let _ = child.kill();
            return Err(tr("meals_the_agent_took_too_long").to_string());
        }
        std::thread::sleep(Duration::from_millis(500));
    }
    let text = format!("{}\n{}", out.join().unwrap_or_default(), err.join().unwrap_or_default());
    let tail: String = text.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
    Ok(tail)
}

// ---- the iPhone ----

/// The whole picks for the web app: a push holds 4 KB, so it may carry fewer of them.
fn publish_picks(shared: &Shared, picks: &Picks) {
    let _ = crate::iphone::send(shared, &json!({ "t": "picks", "picks": picks }));
}

/// Sends the diet to the web app while Meals is on, when it changed and every 10 hours (ntfy
/// keeps messages 12 h). Called by the iPhone thread.
pub fn publish_diet(shared: &Shared, now: Ts) {
    if !enabled(shared) {
        return;
    }
    let diet = shared.lock().cfg.meals.diet.clone();
    if rt(shared).published.as_ref().is_some_and(|(d, at)| *d == diet && now - at < 10 * 3_600_000) {
        return;
    }
    if crate::iphone::send(shared, &json!({ "t": "diet", "text": diet, "at": now })) == Ok(true) {
        rt(shared).published = Some((diet, now));
    }
}

/// A new iPhone: it gets the diet again.
pub fn forget_published(shared: &Shared) {
    rt(shared).published = None;
}

/// What the web app sent for Meals: a pick asked for, a diet edit. Ignored while Meals is off.
pub fn from_phone(shared: &Arc<Shared>, msg: &Value) {
    if !enabled(shared) {
        return;
    }
    match msg["t"].as_str() {
        // The web app waits 10 minutes: asked while the PC was off, it isn't made hours later.
        Some("pick") if clock::now_ts() - msg["at"].as_i64().unwrap_or(0) <= 600_000 => {
            if let Some(kind) = meals::KINDS.into_iter().find(|k| msg["kind"].as_str() == Some(*k)) {
                let _ = run_agent(shared.clone(), None, kind, true);
            }
        }
        Some("diet") => {
            let text: String = msg["text"].as_str().unwrap_or("").chars().take(8000).collect();
            save_cfg(shared, |m| m.diet = text);
            emit(shared);
        }
        _ => {}
    }
}

// ---- address ----

/// "60.17, 24.94" as it is, anything else through OpenStreetMap's geocoder.
pub fn geocode(address: &str) -> Result<(f64, f64, String), String> {
    let nums: Vec<f64> = address.split([',', ' ', ';']).filter(|s| !s.is_empty()).filter_map(|s| s.parse().ok()).collect();
    if nums.len() == 2 && address.chars().all(|c| c.is_ascii_digit() || " .,;-+".contains(c)) && nums[0].abs() <= 90.0 && nums[1].abs() <= 180.0 {
        return Ok((nums[0], nums[1], address.trim().to_string()));
    }
    let url = reqwest::Url::parse_with_params("https://nominatim.openstreetmap.org/search", &[("q", address), ("format", "jsonv2"), ("limit", "1")]).map_err(|e| e.to_string())?;
    let list = get_json("OpenStreetMap", http().get(url))?;
    let first = list.get(0).ok_or(tr("meals_address_not_found"))?;
    let num = |k: &str| first[k].as_str().and_then(|s| s.parse::<f64>().ok());
    match (num("lat"), num("lon")) {
        (Some(lat), Some(lon)) => Ok((lat, lon, first["display_name"].as_str().unwrap_or(address).to_string())),
        _ => Err(tr("meals_address_not_found").to_string()),
    }
}

// ---- what the windows ask for ----

pub fn meals_state(s: &Arc<Shared>) -> MealsView {
    view(s)
}

pub fn meals_pick_now(s: &Arc<Shared>) -> Result<(), String> {
    run_agent(s.clone(), None, now_kind(s), false)
}

/// Waits for the geocoder: never on a UI thread.
pub fn meals_geocode(s: &Arc<Shared>, address: &str) -> Result<Value, String> {
    check_on(s)?;
    let (lat, lon, label) = geocode(address)?;
    Ok(json!({ "lat": lat, "lon": lon, "label": label }))
}

pub fn open_url(url: &str) -> Result<(), String> {
    open_link(url)
}

/// Opens a page of a delivery service in the browser; nothing else opens from here.
pub fn open_link(url: &str) -> Result<(), String> {
    if !SERVICES.iter().any(|s| service(s.0).owns(url)) || url.contains(['"', '\'', ' ', '\n']) {
        return Err(tr("meals_only_delivery_service_links_open_from").to_string());
    }
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        Command::new("rundll32").args(["url.dll,FileProtocolHandler", url]).creation_flags(0x0800_0000).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(windows))]
    Command::new("xdg-open").arg(url).spawn().map_err(|e| e.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::claude_flags;

    #[test]
    fn claude_is_asked_for_sonnet_5_5_not_the_retired_one() {
        let flags = claude_flags(r"C:\cfg.json");
        assert!(flags.contains("--model claude-sonnet-5-5"), "{flags}");
        assert!(!flags.contains("claude-sonnet-4-5"), "{flags}");
        assert!(flags.contains("--setting-sources project,local"), "{flags}");
        assert!(flags.contains(r#"--mcp-config "C:\cfg.json""#), "{flags}");
    }
}
