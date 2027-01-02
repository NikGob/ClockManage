//! Meals, an optional feature: delivery service data for the agent, the agent run on list days and
//! the shopping list, which also goes to the paired iPhone (`crate::iphone`). While Meals is off
//! its thread doesn't even start, or sleeps.

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, OnceLock};
use std::thread::Thread;
use std::time::{Duration, Instant};

use clockmanage_core::chrono::NaiveDate;
use clockmanage_core::clock::{self, Ts};
use clockmanage_core::meals::{self, Draft, Failed, Groceries, GroceryList, Lines, Mark, Pack, Product, Provider, Store, Venue, OWN_SERVICE, PROVIDERS, SERVICES};
use clockmanage_core::wolt;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use serde::Serialize;
use serde_json::{json, Value};

use crate::agent;
use crate::app::{McpBridge, Shared};

pub const USER_AGENT: &str = concat!("ClockManage/", env!("CARGO_PKG_VERSION"), " (+https://github.com/NikGob/ClockManage)");
const CACHE_MS: Ts = 10 * 60_000;
const AGENT_TIMEOUT: Duration = Duration::from_secs(600);
/// After a start or a sleep the network comes up first.
const SETTLE_MS: Ts = 60_000;
/// How long Apple keeps a push for an iPhone that is off, seconds: the list is good for days.
const PUSH_TTL: u32 = 24 * 3600;

/// What cached stores were fetched for: the service id and the address.
type StoresKey = (&'static str, f64, f64);

/// Who asked for a list.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum By {
    Hand,
    Phone,
    /// The schedule, for this list day.
    Day(NaiveDate),
}

/// A run of the agent and what its list is for: as it was when the run began, however long it takes.
#[derive(Clone, Copy)]
struct Run {
    /// Its calls carry it. Random: an agent left behind by an app that was closed isn't taken for a new one.
    id: u64,
    /// The list day it takes care of.
    day: NaiveDate,
    days: (NaiveDate, NaiveDate),
    /// It has saved its list.
    saved: bool,
}

#[derive(Default)]
pub struct MealsRt {
    /// The list and what the user marked, read from the disk at the first use.
    groceries: Option<Groceries>,
    run: Option<Run>,
    stores: Option<(Ts, StoresKey, Vec<Venue>)>,
    /// What the searches returned, by store and id: a list is made of these.
    products: HashMap<(String, String), Product>,
    /// A run of the schedule ended during a part of study: it is told in the break.
    waiting: bool,
    /// What the web app was sent last, and when: the diet and the list.
    published: [Option<(Value, Ts)>; 2],
}

#[derive(Serialize)]
pub struct MealsView {
    /// The brand name of the chosen delivery service.
    pub service: &'static str,
    /// Every delivery service: (id, brand name).
    pub services: Vec<(&'static str, &'static str)>,
    /// Where Claude Code was found; `None` when it isn't installed.
    pub claude: Option<String>,
    /// Every service the user's own API key can be for, and whether there is one (`crate::api_key`).
    pub providers: Vec<(&'static Provider, bool)>,
    pub list: Option<GroceryList>,
    /// One order in the main store is enough for the diet.
    pub covers_diet: bool,
    pub lines: Lines,
    pub pins: Vec<String>,
    pub never: Vec<String>,
    pub have: Vec<String>,
    pub running: bool,
    pub failed: Option<Failed>,
    /// An iPhone takes the lists as notifications (paired in Settings → Phone).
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
            .user_agent(USER_AGENT)
            .connect_timeout(Duration::from_secs(20))
            .build()
            .expect("http client")
    })
}

pub(crate) fn http() -> &'static reqwest::blocking::Client {
    http_client()
}

/// JSON from a delivery service, or the geocoder (`from` names it in the error). One that has had
/// too many requests (429: the agent searches ten times at once) is asked again a little later.
fn get_json(from: &str, req: reqwest::blocking::RequestBuilder) -> Result<Value, String> {
    let req = req.timeout(Duration::from_secs(25));
    let send = |req: reqwest::blocking::RequestBuilder| req.send().map_err(|e| tr!("meals_service_didnt_answer", service = from, error = e.without_url()));
    let mut waits = [2, 5, 10].into_iter();
    let res = loop {
        let Some(copy) = req.try_clone() else { break send(req)? };
        let res = send(copy)?;
        match waits.next() {
            Some(s) if res.status().as_u16() == 429 => std::thread::sleep(Duration::from_secs(s)),
            _ => break res,
        }
    };
    if !res.status().is_success() {
        return Err(tr!("meals_service_didnt_answer", service = from, error = res.status()));
    }
    res.json().map_err(|e| tr!("meals_service_didnt_answer", service = from, error = e.without_url()))
}

/// Reads or changes what Meals remembers.
fn groceries<T>(shared: &Shared, f: impl FnOnce(&mut Groceries) -> T) -> T {
    in_run(shared, |g, _| f(g))
}

/// The same next to the run of the agent that is on: it neither ends nor gives way to another one meanwhile.
fn in_run<T>(shared: &Shared, f: impl FnOnce(&mut Groceries, &mut Option<Run>) -> T) -> T {
    let r = &mut *rt(shared);
    f(r.groceries.get_or_insert_with(|| crate::store::read_json(&shared.store.dir.join("groceries.json")).unwrap_or_default()), &mut r.run)
}

/// Changes and saves it. The file is written under the lock, so two changes never cross.
fn change<T>(shared: &Shared, f: impl FnOnce(&mut Groceries) -> Result<T, String>) -> Result<T, String> {
    change_in_run(shared, |g, _| f(g))
}

fn change_in_run<T>(shared: &Shared, f: impl FnOnce(&mut Groceries, &mut Option<Run>) -> Result<T, String>) -> Result<T, String> {
    let out = in_run(shared, |g, run| -> Result<T, String> {
        let out = f(g, run)?;
        let text = serde_json::to_string_pretty(g).map_err(|e| e.to_string())?;
        crate::store::write_atomic(&shared.store.dir.join("groceries.json"), &text).map_err(|e| e.to_string())?;
        Ok(out)
    })?;
    emit(shared);
    Ok(out)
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
        Err(tr("meals_the_shopping_list_is_off_turn").to_string())
    }
}

fn start(shared: Arc<Shared>) -> Thread {
    let handle = std::thread::Builder::new().name("meals".into()).spawn(move || {
        if groceries(&shared, |g| g.done.is_none()) {
            start_from_now(&shared);
        }
        let mut last = 0;
        let mut settled = 0;
        loop {
            if !enabled(&shared) {
                std::thread::park();
                continue;
            }
            std::thread::park_timeout(Duration::from_secs(5));
            let now = clock::now_ts();
            if now - last > SETTLE_MS {
                settled = now + SETTLE_MS;
            }
            last = now;
            let waiting = rt(&shared).waiting;
            if waiting && !studying(&shared) {
                tell(&shared);
            }
            if now >= settled && rt(&shared).run.is_none() {
                if let Some(day) = due(&shared, now) {
                    let _ = run_agent(&shared, By::Day(day));
                }
            }
        }
    });
    handle.expect("meals thread").thread().clone()
}

fn due(shared: &Shared, now: Ts) -> Option<NaiveDate> {
    let done = groceries(shared, |g| g.done);
    let g = shared.lock();
    g.cfg.meals.location()?;
    meals::due(&g.cfg, &g.day, now, done)
}

/// A part of study is going on, not paused.
fn studying(shared: &Shared) -> bool {
    let g = shared.lock();
    g.day.phase.is_work() && g.day.pause.is_none()
}

/// Meals was turned on, set up or got other list days: a list comes at the next time that is
/// still ahead, not at this moment. Why there was none before (no address, say) is over.
pub fn start_from_now(shared: &Shared) {
    let now = clock::now_ts();
    let day = {
        let g = shared.lock();
        meals::start_from(&g.cfg, &g.day, now)
    };
    rt(shared).waiting = false;
    let _ = change(shared, |g| {
        g.done = g.done.max(Some(day));
        g.failed = None;
        Ok(())
    });
}

/// What the screens say around the list.
fn lines(shared: &Shared, groceries: &Groceries) -> Lines {
    let g = shared.lock();
    meals::lines(&g.cfg, &g.day, groceries)
}

pub fn view(shared: &Shared) -> MealsView {
    let (paired, service) = {
        let g = shared.lock();
        (g.cfg.iphone.subscription.is_some(), g.cfg.meals.service.clone())
    };
    let g = groceries(shared, |g| g.clone());
    let lines = lines(shared, &g);
    let mut list = g.shown();
    let r = rt(shared);
    if let (Some(l), Some((_, _, venues))) = (&mut list, &r.stores) {
        if !venues.is_empty() {
            l.refresh(venues);
        }
    }
    MealsView {
        service: meals::service_name(&service),
        services: SERVICES.to_vec(),
        claude: find_claude().map(|p| p.display().to_string()),
        providers: PROVIDERS.iter().map(|p| (p, crate::api_key::is_saved(&shared.store.dir, p.id))).collect(),
        covers_diet: list.as_ref().is_some_and(GroceryList::covers_diet),
        list,
        lines,
        pins: g.pins,
        never: g.never,
        have: g.have,
        running: r.run.is_some(),
        failed: g.failed,
        paired,
    }
}

// ---- delivery services ----

/// A delivery service Meals buys from. Wolt is the first. Another one (Yandex Eda, Samokat,
/// Kuper…) implements this, gets its id in `clockmanage_core::meals::SERVICES` and its arm in
/// `service()`; its picture host also goes into the CSP `img-src` of `tauri.conf.json` (the web UI).
/// Prices are in minor units of the store's currency (ISO 4217).
pub trait Service: Sync {
    /// The brand name, as in `SERVICES`.
    fn name(&self) -> &'static str;
    /// Grocery stores that deliver to `at`, nearest first.
    fn stores(&self, at: (f64, f64)) -> Result<Vec<Venue>, String>;
    /// Products matching `query` of any store that delivers to `at`.
    fn search(&self, query: &str, at: (f64, f64)) -> Result<Vec<Product>, String>;
    /// Products of one store matching `query`.
    fn search_in(&self, store: &Venue, query: &str) -> Result<Vec<Product>, String>;
    /// The page of one product.
    fn item_url(&self, store: &Venue, id: &str) -> String;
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

    fn stores(&self, at: (f64, f64)) -> Result<Vec<Venue>, String> {
        let page = get_json(self.name(), http().get(format!("https://consumer-api.wolt.com/v1/pages/venue-list/category-grocery?lat={}&lon={}", at.0, at.1)))?;
        Ok(wolt::parse_stores(&page, at))
    }

    fn search(&self, query: &str, at: (f64, f64)) -> Result<Vec<Product>, String> {
        let page = get_json(self.name(), http().post("https://restaurant-api.wolt.com/v1/pages/search").json(&json!({ "q": query, "target": "items", "lat": at.0, "lon": at.1 })))?;
        Ok(wolt::parse_search(&page))
    }

    fn search_in(&self, store: &Venue, query: &str) -> Result<Vec<Product>, String> {
        let page = get_json(self.name(), http().post(format!("https://consumer-api.wolt.com/consumer-api/consumer-assortment/v1/venues/slug/{}/assortment/items/search", store.slug)).json(&json!({ "q": query })))?;
        Ok(wolt::parse_store_search(&page, &store.slug, &store.currency))
    }

    fn item_url(&self, store: &Venue, id: &str) -> String {
        wolt::product_url(&store.url, id)
    }

    fn image(&self, url: &str, width: u32) -> String {
        wolt::sized(url, width)
    }

    fn owns(&self, url: &str) -> bool {
        url.starts_with("https://wolt.com/")
    }
}

/// The chosen service and its stores that deliver to the address (cached for a few minutes).
fn stores(shared: &Shared) -> Result<(&'static dyn Service, Vec<Venue>), String> {
    let (at, id) = {
        let g = shared.lock();
        let m = &g.cfg.meals;
        (m.location().ok_or(tr("meals_set_the_address_first"))?, SERVICES.iter().find(|s| s.0 == m.service).unwrap_or(&SERVICES[0]).0)
    };
    let svc = service(id);
    let key = (id, at.0, at.1);
    let now = clock::now_ts();
    if let Some((t, k, v)) = &rt(shared).stores {
        if now - t < CACHE_MS && *k == key {
            return Ok((svc, v.clone()));
        }
    }
    let list = svc.stores(at)?;
    rt(shared).stores = Some((now, key, list.clone()));
    Ok((svc, list))
}

pub fn food_search(shared: &Shared, query: Option<&str>, store: Option<&str>) -> Result<Value, String> {
    let (svc, stores) = stores(shared)?;
    let Some(q) = query else {
        let list: Vec<Value> = meals::best_stores(&stores)
            .into_iter()
            .map(|v| json!({ "slug": v.slug, "name": v.name, "km": v.km, "eta": v.eta, "votes": v.votes, "tags": v.tags.iter().take(3).collect::<Vec<_>>() }))
            .collect();
        return Ok(json!({ "service": svc.name(), "stores": list }));
    };
    let near: HashMap<&str, &Venue> = stores.iter().map(|v| (v.slug.as_str(), v)).collect();
    // Results add up in the agent's context over many searches: a few of each store.
    let found: Vec<Product> = if let Some(slug) = store {
        let v = near.get(slug).ok_or_else(|| tr!("mcp_meals_no_such_store", store = slug))?;
        svc.search_in(v, q)?.into_iter().filter(|p| p.available).take(10).collect()
    } else {
        let at = shared.lock().cfg.meals.location().ok_or(tr("meals_set_the_address_first"))?;
        a_few_of_each(svc.search(q, at)?.into_iter().filter(|p| p.available && near.contains_key(p.store.as_str())).collect(), &meals::best_stores(&stores))
    };
    let items: Vec<Value> = found
        .iter()
        .map(|p| {
            let mut item = json!({ "id": p.id, "store": p.store, "name": p.title, "description": meals::short(&p.description, 90), "price": p.price });
            if p.by_weight {
                item["per_kg"] = json!(true);
            }
            item
        })
        .collect();
    let facts: HashMap<&str, Value> = found.iter().map(|p| near[p.store.as_str()]).map(|v| (v.slug.as_str(), json!({ "name": v.name, "km": v.km, "eta": v.eta }))).collect();
    let out = json!({ "query": q, "currency": found.first().map(|p| p.currency.as_str()), "stores": facts, "items": items });
    rt(shared).products.extend(found.into_iter().map(|p| ((p.store.clone(), p.id.clone()), p)));
    Ok(out)
}

/// 20 of the hits over all stores, two of a store: those of the `best` stores first, and what
/// another branch sells under the same name and price once.
fn a_few_of_each(mut found: Vec<Product>, best: &[&Venue]) -> Vec<Product> {
    found.sort_by_key(|p| best.iter().position(|v| v.slug == p.store).unwrap_or(usize::MAX));
    let (mut of_store, mut seen) = (HashMap::<String, usize>::new(), HashSet::new());
    found.retain(|p| {
        let n = of_store.entry(p.store.clone()).or_default();
        *n < 2 && seen.insert((p.title.clone(), p.price)) && {
            *n += 1;
            true
        }
    });
    found.truncate(20);
    found
}

/// The list day and the days of a list made now, or of the one being made.
fn target(shared: &Shared) -> (NaiveDate, (NaiveDate, NaiveDate)) {
    let run = rt(shared).run;
    if let Some(run) = run {
        return (run.day, run.days);
    }
    let now = clock::now_ts();
    let g = shared.lock();
    (meals::list_day(&g.cfg, &g.day, now), meals::covers(&g.cfg, &g.day, now))
}

pub fn get_shopping_list(shared: &Shared) -> Result<Value, String> {
    let (_, (from, to)) = target(shared);
    let tz = shared.lock().cfg.tz_spec();
    Ok(groceries(shared, |g| {
        let current = g.shown().map(|l| {
            let items: Vec<Value> = l
                .stores
                .iter()
                .flat_map(|s| {
                    s.items.iter().map(move |i| {
                        let others: Vec<&String> = i.others.iter().map(|p| &p.id).collect();
                        json!({ "name": i.name, "group": i.group, "amount": i.amount, "store": s.slug, "id": i.pack.id, "why": i.why, "others": others, "in_season": i.season, "product": i.pack.title, "price": i.pack.price, "currency": i.pack.currency })
                    })
                })
                .collect();
            let stores: Vec<Value> = l.stores.iter().map(|s| json!({ "slug": s.slug, "kind": s.kind, "special": s.special })).collect();
            json!({ "made": clock::iso(l.at, tz), "from": l.from, "to": l.to, "store_to_try": l.stores.iter().find(|s| s.to_try).map(|s| &s.slug), "stores": stores, "groups": l.groups, "items": items })
        });
        let recent = g.recent();
        let mut stores: Vec<&String> = recent.iter().flat_map(|p| &p.stores).collect();
        stores.sort();
        stores.dedup();
        let at_home = g.at_home(to);
        json!({
            "covers": { "from": from, "to": to }, "current": current,
            "recent": recent.iter().map(|p| json!({ "from": p.from, "foods": p.foods })).collect::<Vec<_>>(), "recent_stores": stores,
            "on_every_list": g.pins.iter().filter(|p| !meals::has(&at_home, p)).collect::<Vec<_>>(), "not_for_me": g.never, "have_it": at_home
        })
    }))
}

/// Saves the list of the agent's run `by`, or of the user's own assistant.
pub fn set_shopping_list(shared: &Shared, mut draft: Draft, by: Option<u64>) -> Result<Value, String> {
    // An agent that was set up by hand doesn't say who it is: what comes during a run is the run's.
    let by = by.or(rt(shared).run.map(|run| run.id));
    let (svc, venues) = stores(shared)?;
    let (day, days) = target(shared);
    let products = rt(shared).products.clone();
    // A changed list may keep what the current one has without another search.
    let current = groceries(shared, |g| g.list.clone()).unwrap_or_default();
    let venue = |slug: &str| venues.iter().find(|v| v.slug == slug);
    let store = |slug: &str| {
        // A changed list may leave out what is already said of a store.
        let (kind, special) = current.stores.iter().find(|s| s.slug == slug).map(|s| (s.kind.clone(), s.special)).unwrap_or_default();
        venue(slug).map(|v| Store { slug: v.slug.clone(), name: v.name.clone(), url: v.url.clone(), km: v.km, eta: v.eta.clone(), image: svc.image(&v.image, 600), kind, special, ..Store::default() })
    };
    let pack = |slug: &str, id: &str| {
        let Some(p) = products.get(&(slug.to_string(), id.to_string())) else {
            return current.stores.iter().filter(|s| s.slug == slug).flat_map(|s| &s.items).flat_map(|i| i.others.iter().chain([&i.pack])).find(|p| p.id == id).cloned();
        };
        Some(Pack { id: p.id.clone(), title: p.title.clone(), price: p.price, currency: p.currency.clone(), by_weight: p.by_weight, url: svc.item_url(venue(slug)?, id), image: svc.image(&p.image, 160) })
    };
    let (mut answer, first) = change_in_run(shared, |g, run| {
        // Cut off at its time limit, it may still send a list, older than the one that is there by now.
        if by.is_some() && run.map(|run| run.id) != by {
            return Err(tr("mcp_meals_this_run_is_over").to_string());
        }
        // A run makes a new list; what it saves after that corrects it.
        if let Some(run) = run {
            draft.change = run.saved;
        }
        let old = g.list.as_ref().filter(|_| draft.change).map(|l| (l.from, l.to));
        draft.change = old.is_some();
        let (groups, stores) = g.check(draft, store, pack)?;
        let ((from, to), day) = old.map_or((days, Some(day)), |old| (old, None));
        g.put(GroceryList { at: clock::now_ts(), from, to, service: svc.name().into(), groups, stores, skipped: vec![] }, day);
        let is_new: Vec<bool> = g.list.iter().flat_map(GroceryList::items).map(|i| i.new || g.past.is_empty()).collect();
        let new = is_new.iter().filter(|n| **n).count();
        let first = run.as_mut().map(|run| !std::mem::replace(&mut run.saved, true));
        Ok((json!({ "saved": true, "new": new, "repeated": is_new.len() - new, "missing": g.missing() }), first))
    })?;
    let list = groceries(shared, |g| g.list.clone()).unwrap_or_default();
    let diet = shared.lock().cfg.meals.diet.clone();
    if let Some(first) = first {
        // The agent may still correct it: its run tells at the end. What the list lacks is no reason to
        // refuse it: if the agent stopped there, the user would get none.
        answer["lacks"] = json!(list.lacks(venues.len()));
        if first {
            // Next to the diet it sees what it let through among so many products.
            let titles = |packs: &[Pack]| packs.iter().map(|p| p.title.clone()).collect::<Vec<_>>();
            let foods: Vec<Value> = list.items().map(|i| json!({ "name": i.name, "product": i.pack.title, "others": titles(&i.others) })).collect();
            answer["look_again"] = json!({ "do": tr("mcp_meals_compare_every_food_with_the"), "foods": foods, "diet": diet });
        }
    } else {
        tell(shared);
    }
    Ok(answer)
}

// ---- notifications ----

/// Says on the PC and the iPhone what the last run came to: the new list, or why there is none.
fn tell(shared: &Shared) {
    rt(shared).waiting = false;
    let g = groceries(shared, |g| g.clone());
    let lines = lines(shared, &g);
    let (title, body, push) = match &g.failed {
        Some(f) => {
            let title = tr("meals_couldnt_make_the_list");
            (title, f.text.clone(), json!({ "title": title, "body": f.text, "tag": "meals" }).to_string())
        }
        None => {
            let body = meals::news(&g, &lines);
            let push = meals::push_payload(&body, meals::for_phone(&g, &lines));
            (lines.title.as_str(), body, push)
        }
    };
    shared.notify(title, &body);
    // The whole list first: the push carries less of it.
    publish(shared, clock::now_ts());
    if let Err(e) = crate::iphone::push(shared, &push, PUSH_TTL) {
        shared.notify(tr("meals_iphone"), &e);
    }
}

// ---- the agent ----

/// No new list, and why. The schedule doesn't try again on that day.
fn fail(shared: &Shared, by: By, text: String, details: String) {
    let _ = change(shared, |g| {
        g.failed = Some(Failed { at: clock::now_ts(), text, details });
        if let By::Day(day) = by {
            g.done = g.done.max(Some(day));
        }
        Ok(())
    });
}

/// Has the agent make a new list. It takes minutes: the end comes as a notification.
pub fn run_agent(shared: &Arc<Shared>, by: By) -> Result<(), String> {
    check_on(shared)?;
    let (day, days) = target(shared);
    let id = rand::random();
    {
        let mut r = rt(shared);
        if r.run.is_some() {
            return Err(tr("meals_the_agent_is_already_making_a_list").to_string());
        }
        r.run = Some(Run { id, day, days, saved: false });
        r.waiting = false;
        r.products.clear();
    }
    let ready = change(shared, |g| {
        g.failed = None;
        Ok(())
    })
    .and_then(|()| prepare(shared, id));
    let end = move |shared: &Shared| {
        rt(shared).run = None;
        emit(shared);
        // What the schedule did waits while a part of study runs.
        if matches!(by, By::Day(_)) && studying(shared) {
            rt(shared).waiting = true;
        } else {
            tell(shared);
        }
    };
    let (prompt, agent) = match ready {
        Ok(ready) => ready,
        Err(e) => {
            fail(shared, by, e.clone(), String::new());
            if by == By::Hand {
                // The user has just pressed the button and sees why.
                rt(shared).run = None;
                emit(shared);
            } else {
                end(shared);
            }
            return Err(e);
        }
    };
    let shared = shared.clone();
    std::thread::spawn(move || {
        let res = match agent {
            Agent::Program(command) => spawn_and_wait(&shared, command, &prompt),
            Agent::Own(service) => ask_model(&shared, id, service, prompt),
        };
        if !enabled(&shared) {
            // Turned off meanwhile: nothing more to say.
            rt(&shared).run = None;
            emit(&shared);
            return;
        }
        let saved = rt(&shared).run.is_some_and(|run| run.saved);
        if !saved {
            let (text, details) = match res {
                Err(e) => (e, String::new()),
                Ok(out) => (meals::agent_gave_up(&out).to_string(), out),
            };
            fail(&shared, by, text, details);
        }
        end(&shared);
    });
    Ok(())
}

/// Who makes a list.
enum Agent {
    /// Claude Code or the user's own command, through the MCP server.
    Program(Command),
    /// The app itself, with the user's API key.
    Own(agent::Service),
}

/// The prompt of the run `id` and who gets it, or what is missing for it.
fn prepare(shared: &Shared, id: u64) -> Result<(String, Agent), String> {
    let (_, days) = target(shared);
    let (m, today) = {
        let g = shared.lock();
        (g.cfg.meals.clone(), clock::local_date(clock::now_ts(), g.cfg.tz_spec()))
    };
    m.location().ok_or(tr("meals_set_the_address_first"))?;
    let prompt = meals::agent_prompt(today, days, clockmanage_core::i18n::get().key());
    if m.agent == "api" {
        let key = crate::api_key::read(&shared.store.dir, &m.provider)?;
        return Ok((prompt, Agent::Own(agent::Service::new(&m, key)?)));
    }
    let mcp = shared.mcp.status.lock().unwrap().clone();
    if !mcp.running {
        // On, but its port is taken: say that, not "turn it on".
        return Err(mcp.error.filter(|_| mcp.enabled).unwrap_or_else(|| tr("meals_turn_on_the_mcp_server").to_string()));
    }
    let url = format!("{}/{id}", mcp.url);
    let config = shared.store.dir.join("meals-mcp.json");
    let _ = crate::store::write_atomic(&config, &json!({ "mcpServers": { "clockmanage": { "type": "http", "url": url } } }).to_string());
    let mut command = shell(&agent_line(&m, &config.display().to_string(), &url)?);
    if m.agent != "custom" {
        // Set for all of Windows, a key would pay for the lists instead of the plan.
        command.env_remove("ANTHROPIC_API_KEY");
    }
    Ok((prompt, Agent::Program(command)))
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
/// `/login`), without the user's settings, hooks and plugins, on [`meals::CLAUDE_MODEL`], and may
/// call only the meal tools.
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

/// Flags for the built-in Claude Code run. Claude Code's own tools and its prompt for programmers
/// stay out: they are 34,000 tokens of every request. ToolSearch loads the meal tools when they are
/// called. No setting sources at all: started in the home folder, the app would hand it the user's
/// settings and hooks as a project's.
fn claude_flags(config: &str) -> String {
    format!(
        "-p --model {} --tools ToolSearch --system-prompt \"You make shopping lists with the tools of ClockManage.\" --setting-sources \"\" --mcp-config \"{config}\" --strict-mcp-config --allowedTools \"{}\"",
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
        // A group of its own: `kill_tree` ends it as a whole.
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        c.arg("-c").arg(line);
        c
    }
}

/// Ends the shell and the agent it started.
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &child.id().to_string()]).creation_flags(0x0800_0000).status();
    }
    #[cfg(not(windows))]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits until the agent is `done`; an error when it takes too long or Meals is turned off.
fn wait(shared: &Shared, mut done: impl FnMut() -> bool) -> Result<(), String> {
    let mut left = AGENT_TIMEOUT;
    while !done() {
        if left.is_zero() || !enabled(shared) {
            return Err(tr("meals_the_agent_took_too_long").to_string());
        }
        let step = Instant::now();
        std::thread::sleep(Duration::from_millis(500));
        // A step that took longer slept with the PC: that time isn't the agent's.
        left = left.saturating_sub(step.elapsed().min(Duration::from_secs(5)));
    }
    Ok(())
}

/// A request to the app's own MCP tools, the server running or not, for the agent's `run`.
fn mcp(shared: &Arc<Shared>, run: Option<u64>, method: &str, params: Value) -> Value {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let answer = clockmanage_core::mcp::handle(&request.to_string(), &McpBridge(shared.clone(), run)).unwrap_or_default();
    serde_json::from_str::<Value>(&answer).unwrap_or_default()["result"].take()
}

/// The tools an agent may call, as MCP lists them.
fn agent_tools(shared: &Arc<Shared>) -> Vec<Value> {
    let mut tools: Vec<Value> = serde_json::from_value(mcp(shared, None, "tools/list", json!({}))["tools"].take()).unwrap_or_default();
    tools.retain(|t| meals::AGENT_TOOLS.split(' ').any(|name| name.strip_prefix("mcp__clockmanage__") == t["name"].as_str()));
    tools
}

/// The country of what the geocoder found ("Vinohrady, Praha, 120 00, Česko"); coordinates typed as
/// the address have none, and neither has a street with its number at the end.
fn country(place: &str) -> &str {
    let (_, last) = place.rsplit_once(',').unwrap_or_default();
    if last.contains(char::is_alphabetic) && !last.contains(char::is_numeric) { last.trim() } else { "" }
}

/// Takes out of a tool's answer what shows where the user lives: the address, but for its country
/// (it tells the language of the stores), and the distances, which cross at the door. The order of
/// the stores tells as much as the distances, so it is by votes, then by name.
fn hide_home(answer: &mut Value, place: &str) {
    if answer["address"].is_string() {
        answer["address"] = json!(country(place));
    }
    let no_km = |store: &mut Value| drop(store.as_object_mut().and_then(|s| s.remove("km")));
    match answer.get_mut("stores") {
        Some(Value::Array(list)) => {
            list.iter_mut().for_each(no_km);
            list.sort_by_cached_key(|s| (Reverse(s["votes"].as_i64()), s["slug"].to_string()));
        }
        Some(Value::Object(by_slug)) => by_slug.values_mut().for_each(no_km),
        _ => {}
    }
    // The products of a search in all stores begin with the near ones.
    if let Some(Value::Array(items)) = answer.get_mut("items") {
        items.sort_by_cached_key(|i| i["store"].to_string());
    }
}

fn use_tool(shared: &Arc<Shared>, run: u64, name: &str, args: Value) -> Result<String, String> {
    let mut result = mcp(shared, Some(run), "tools/call", json!({ "name": name, "arguments": args }));
    if result["isError"] != json!(false) {
        return Err(result["content"][0]["text"].as_str().unwrap_or_default().to_string());
    }
    let answer = &mut result["structuredContent"];
    hide_home(answer, &shared.lock().cfg.meals.place);
    Ok(answer.to_string())
}

/// Has the language model of `service` make the list of the run `id`, with the tools of the MCP server.
fn ask_model(shared: &Arc<Shared>, id: u64, service: agent::Service, prompt: String) -> Result<String, String> {
    let on = Arc::new(AtomicBool::new(true));
    let run = {
        let (shared, on) = (shared.clone(), on.clone());
        std::thread::spawn(move || service.run(&prompt, &agent_tools(&shared), &|name, args| use_tool(&shared, id, name, args), &|| on.load(Ordering::Relaxed)))
    };
    let ended = wait(shared, || run.is_finished());
    // A request still out there comes back to a run that is over.
    on.store(false, Ordering::Relaxed);
    ended?;
    run.join().unwrap_or_else(|_| Err(tr("meals_the_agent_ended_without_a_list").to_string()))
}

/// Runs a program with the prompt on stdin; the tail of its output when it ends by itself.
fn spawn_and_wait(shared: &Shared, mut command: Command, prompt: &str) -> Result<String, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tr!("meals_couldnt_start_the_agent", error = e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(prompt.as_bytes());
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (send, text) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut bytes);
            }
            let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
        });
        text
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    if let Err(e) = wait(shared, || matches!(child.try_wait(), Ok(Some(_)))) {
        kill_tree(&mut child);
        return Err(e);
    }
    // A process the agent left behind may hold its output open: the run is over all the same.
    let text = |pipe: mpsc::Receiver<String>| pipe.recv_timeout(Duration::from_secs(3)).unwrap_or_default();
    // What the agent said last is on stdout.
    let text = format!("{}\n{}", text(err), text(out));
    let tail: String = text.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
    Ok(tail)
}

// ---- the iPhone ----

/// Sends the diet and the list to the web app while Meals is on, when they changed and every 10
/// hours (ntfy keeps messages 12 h). Without a list yet it says when the first one comes. Called
/// by the iPhone thread, and before a push.
pub fn publish(shared: &Shared, now: Ts) {
    if !enabled(shared) {
        return;
    }
    let g = groceries(shared, |g| g.clone());
    let diet = shared.lock().cfg.meals.diet.clone();
    let list = meals::for_phone(&g, &lines(shared, &g));
    for (i, mut msg) in [json!({ "t": "diet", "text": diet }), json!({ "t": "picks", "picks": list })].into_iter().enumerate() {
        if rt(shared).published[i].as_ref().is_some_and(|(sent, at)| *sent == msg && now - at < 10 * 3_600_000) {
            continue;
        }
        let same = msg.clone();
        msg["at"] = json!(now);
        if msg["picks"]["at"] == json!(0) {
            // No list: as of now, or the web app keeps the picks of an older version.
            msg["picks"]["at"] = json!(now);
        }
        if crate::iphone::send(shared, &msg) == Ok(true) {
            rt(shared).published[i] = Some((same, now));
        }
    }
}

/// A new iPhone: it gets the diet and the list again.
pub fn forget_published(shared: &Shared) {
    rt(shared).published = Default::default();
}

/// What the web app sent for Meals at `time` (s): a new list asked for, a mark, a diet edit.
/// Ignored while Meals is off.
pub fn from_phone(shared: &Arc<Shared>, msg: &Value, time: i64) {
    if !enabled(shared) {
        return;
    }
    let name = msg["name"].as_str().unwrap_or_default().trim();
    match msg["t"].as_str() {
        // A web app from before the shopping list asks for a meal; it gets a list too. The web app
        // waits 10 minutes: asked while the PC was off, it isn't made hours later.
        Some("pick") if clock::now_ts() / 1000 - time <= 600 => drop(run_agent(shared, By::Phone)),
        Some("mark") if !name.is_empty() => {
            if let Ok(mark) = serde_json::from_value(msg["mark"].clone()) {
                let _ = meals_mark(shared, name, mark, msg["on"] == json!(true));
            }
        }
        Some("another") => drop(meals_another(shared, name)),
        Some("diet") => {
            let text: String = msg["text"].as_str().unwrap_or("").chars().take(8000).collect();
            save_cfg(shared, |m| {
                m.diet = text;
                m.normalize();
            });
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

pub fn meals_new_list(s: &Arc<Shared>) -> Result<(), String> {
    run_agent(s, By::Hand)
}

/// Marks a food of the list, or takes the mark off.
pub fn meals_mark(s: &Shared, name: &str, mark: Mark, on: bool) -> Result<(), String> {
    check_on(s)?;
    change(s, |g| g.mark(name, mark, on))
}

/// Another product of the same store in place of this one; its title.
pub fn meals_another(s: &Shared, name: &str) -> Result<String, String> {
    check_on(s)?;
    change(s, |g| g.another(name))
}

/// The Meals screen was opened: asks for the delivery times and what is closed now, unless that was
/// minutes ago; `view` puts them on the list. They aren't saved with it: every opening would send
/// the whole list to the iPhone again.
pub fn meals_refresh(s: &Arc<Shared>) {
    if !enabled(s) || groceries(s, |g| g.list.is_none()) {
        return;
    }
    let s = s.clone();
    std::thread::spawn(move || {
        if stores(&s).is_ok() {
            emit(&s);
        }
    });
}

/// Saves the user's API key for the service `p` once a model there has answered with it; an empty
/// one removes it. Returns what to say. Waits for the service: never on a UI thread.
pub fn meals_set_key(s: &Arc<Shared>, p: &Provider, key: &str) -> Result<String, String> {
    check_on(s)?;
    // Not the config's: another one may have been picked since.
    let m = meals::Meals { provider: p.id.into(), ..s.lock().cfg.meals.clone() };
    let key = key.trim();
    let done = if key.is_empty() {
        tr("meals_key_removed").to_string()
    } else {
        let service = agent::Service::new(&m, key.to_string())?;
        service.check(&agent_tools(s))?;
        tr!("meals_key_saved", service = service.name)
    };
    {
        let g = s.lock();
        // The address was changed during the check: the key isn't for the new one.
        if m.provider == OWN_SERVICE && g.cfg.meals.api_url != m.api_url {
            return Err(tr("meals_enter_an_api_key_first").to_string());
        }
        crate::api_key::save(&s.store.dir, &m.provider, key)?;
    }
    emit(s);
    Ok(done)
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

/// Opens a page of a delivery service, or the one where a service creates API keys, in the
/// browser; nothing else opens from here.
pub fn open_link(url: &str) -> Result<(), String> {
    let known = SERVICES.iter().any(|s| service(s.0).owns(url)) || PROVIDERS.iter().any(|p| p.key_page == url && !url.is_empty());
    if !known || url.contains(['"', '\'', ' ', '\n']) {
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
    use std::sync::Mutex;

    use super::*;
    use crate::{app, Host, Snapshot, TrayView, UiEvent, UpdateStatus, Updater};

    fn v(slug: &str) -> Venue {
        Venue { slug: slug.into(), name: slug.into(), km: 1.0, eta: String::new(), closed: false, votes: 0, tags: vec![], url: String::new(), currency: String::new(), image: String::new() }
    }

    /// A product; its title is its id too.
    fn p(store: &str, title: &str) -> Product {
        Product { id: title.into(), store: store.into(), title: title.into(), description: String::new(), price: 1, currency: String::new(), by_weight: false, available: true, image: String::new() }
    }

    struct NoWindow;

    impl Host for NoWindow {
        fn state(&self, _: &Snapshot) {}
        fn event(&self, _: UiEvent) {}
        fn notify(&self, _: &str, _: &str) {}
        fn show_overlay(&self, _: &Value, _: bool) {}
        fn hide_overlay(&self) {}
        fn overlay_visible(&self) -> bool {
            false
        }
        fn main_visible(&self) -> bool {
            false
        }
        fn show_main(&self) {}
        fn tray(&self, _: Option<&TrayView>, _: &TrayView) {}
    }

    impl Updater for NoWindow {
        fn status(&self) -> UpdateStatus {
            UpdateStatus::default()
        }
        fn check(&self, _: &Arc<Shared>, _: bool) {}
        fn install(&self, _: &Arc<Shared>, _: bool) -> Result<(), String> {
            Ok(())
        }
    }

    /// The app without its windows, threads and servers. Not `crate::start`: that sets the language of
    /// the whole process, and the other tests run in it at the same time.
    fn app_in(dir: &std::path::Path) -> Arc<Shared> {
        let (cfg, store) = (clockmanage_core::Config::default(), crate::store::Store::new(dir.to_path_buf()));
        let day = app::load_today(&store, &cfg, clock::now_ts());
        let blocker = crate::blocker::Blocker::new(dir.join("blocker.json"));
        Arc::new(Shared {
            inner: Mutex::new(app::Inner { cfg, day, force_emit: false, last_emit_sec: 0, last_access_sec: 0, last_save: 0, last_kill_note: 0, resync: false }),
            store,
            blocker_status: Mutex::new(blocker.status()),
            blocker: Mutex::new(blocker),
            mcp: Default::default(),
            phone: Default::default(),
            updates: Box::new(NoWindow),
            host: Box::new(NoWindow),
            admin: false,
            overlay: Mutex::new(None),
            tray: Mutex::new(None),
            finish_token: Mutex::new(None),
            apk_dir: None,
            meals: Default::default(),
            iphone: Default::default(),
            phone_theme: Mutex::new(None),
            demo: true,
        })
    }

    #[test]
    fn a_run_that_is_over_doesnt_replace_a_newer_list() {
        let dir = std::env::temp_dir().join(format!("cm-late-list-{}", std::process::id()));
        let shared = app_in(&dir);
        save_cfg(&shared, |m| {
            (m.enabled, m.lat, m.lon) = (true, Some(50.0), Some(14.0));
            (m.agent, m.agent_cmd) = ("custom".into(), "my-agent {mcp_url}".into());
        });
        {
            // The delivery service has answered already: nobody is asked online.
            let mut r = rt(&shared);
            r.stores = Some((clock::now_ts(), ("wolt", 50.0, 14.0), vec![v("corner")]));
            r.products = ["Kale", "Oats", "Tofu"].map(|food| (("corner".into(), food.into()), p("corner", food))).into();
        }
        let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        shared.mcp.start(shared.clone(), true, port);
        while !shared.mcp.status.lock().unwrap().running {
            std::thread::sleep(Duration::from_millis(10));
        }
        let begin = |id: u64| rt(&shared).run = Some(Run { id, day: NaiveDate::MIN, days: (NaiveDate::MIN, NaiveDate::MIN), saved: false });
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = reqwest::blocking::Client::builder().no_proxy().build().unwrap();
        // Sends a list of one food to an address of the MCP server; whether it was saved.
        let save = |path: &str, food: &str| {
            let list = json!({ "excluded": [], "stores": [], "groups": [{ "name": "Food", "why": "", "items": [{ "name": food, "store": "corner", "id": food, "why": "", "amount": 1 }] }] });
            let call = json!({ "jsonrpc": "2.0", "id": 1, "method": "tools/call", "params": { "name": "set_shopping_list", "arguments": list } });
            let answer: Value = client.post(format!("http://127.0.0.1:{port}{path}")).json(&call).send().unwrap().json().unwrap();
            answer["result"]["isError"] == json!(false)
        };
        let foods = || groceries(&shared, |g| g.list.iter().flat_map(GroceryList::items).map(|i| i.name.clone()).collect::<Vec<_>>());

        // Each run gets an address of its own.
        let Ok((_, Agent::Program(command))) = prepare(&shared, 1) else { panic!("no agent") };
        assert!(format!("{command:?}").contains("/mcp/1") && std::fs::read_to_string(dir.join("meals-mcp.json")).unwrap().contains("/mcp/1\""));
        begin(1);
        assert!(save("/mcp/1", "Kale") && rt(&shared).run.unwrap().saved);
        // Its time is up, and the user has had a list made in a chat.
        rt(&shared).run = None;
        assert!(save("/mcp", "Oats") && !save("/mcp/1", "Kale"));
        assert_eq!(foods(), ["Oats"]);
        // A newer run is on.
        begin(2);
        assert!(!save("/mcp/1", "Kale") && !rt(&shared).run.unwrap().saved);
        assert!(save("/mcp/2", "Tofu") && !save("/mcp/1", "Kale"));
        assert_eq!(foods(), ["Tofu"]);
        // An agent that was set up by hand comes to the common address: what it sends is the run's.
        begin(3);
        assert!(save("/mcp", "Kale") && rt(&shared).run.unwrap().saved);
        shared.mcp.stop();
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_wide_search_shows_the_best_stores_first() {
        let (a, b) = (v("albert"), v("branch"));
        let found = vec![p("kiosk", "Blueberry vape"), p("branch", "Borůvky 125 g"), p("albert", "Borůvky 125 g"), p("albert", "Borůvky 250 g"), p("albert", "Borůvky mražené")];
        let few = a_few_of_each(found, &[&a, &b]);
        assert_eq!(few.iter().map(|p| (p.store.as_str(), p.title.as_str())).collect::<Vec<_>>(), [("albert", "Borůvky 125 g"), ("albert", "Borůvky 250 g"), ("kiosk", "Blueberry vape")]);
    }

    #[test]
    fn only_the_country_of_the_address_goes_out() {
        for (place, country) in [("Vinohrady, Praha, 120 00, Česko", "Česko"), ("60.17, 24.94", ""), ("Hlavní 5 Praha", ""), ("Praha, Hlavní 5", ""), ("", "")] {
            let mut answer = json!({ "diet": "fish", "address": "Hlavní 5" });
            hide_home(&mut answer, place);
            assert_eq!(answer, json!({ "diet": "fish", "address": country }));
        }
        // The list of stores and a search in them come with the near ones first.
        let store = |slug: &str, votes: i64| json!({ "slug": slug, "km": 0.4, "votes": votes });
        let mut stores = json!({ "stores": [store("near", 0), store("b", 0), store("a", 7), store("known", 90)] });
        let mut search = json!({ "query": "ryba", "stores": { "a": { "km": 0.4, "eta": "20-30" } }, "items": [{ "id": "1", "store": "near" }, { "id": "3", "store": "a" }, { "id": "2", "store": "a" }] });
        for answer in [&mut stores, &mut search] {
            hide_home(answer, "Praha, Česko");
        }
        assert_eq!(stores, json!({ "stores": [{ "slug": "known", "votes": 90 }, { "slug": "a", "votes": 7 }, { "slug": "b", "votes": 0 }, { "slug": "near", "votes": 0 }] }));
        assert_eq!(search, json!({ "query": "ryba", "stores": { "a": { "eta": "20-30" } }, "items": [{ "id": "3", "store": "a" }, { "id": "2", "store": "a" }, { "id": "1", "store": "near" }] }));
    }

    #[test]
    fn claude_is_asked_for_sonnet_5_6_not_the_retired_one() {
        let flags = claude_flags(r"C:\cfg.json");
        assert!(flags.contains("--model claude-sonnet-5-6 --tools ToolSearch"), "{flags}");
        assert!(!flags.contains("claude-sonnet-4-5"), "{flags}");
        assert!(flags.contains(r#"--setting-sources "" "#), "{flags}");
        assert!(flags.contains(r#"--mcp-config "C:\cfg.json""#), "{flags}");
    }
}
