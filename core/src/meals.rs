//! Meals, an optional feature (off until turned on in Settings): a diet, the delivery address and
//! the days a new shopping list comes. An agent makes the list: what the diet needs until the
//! next one, from grocery stores that deliver. It goes to the Meals screen and the paired iPhone
//! (`crate::iphone`).
//!
//! The delivery services are listed in `SERVICES`; each one parses its own data (`crate::wolt`)
//! and is wired in by the app (`Service` in `backend/src/meals.rs`).

use std::collections::BTreeMap;

use chrono::{Datelike, Days, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::clock::{self, Ts};
use crate::config::{Config, DayKind, MAX_TIME_OFF_DAYS};
use crate::day::DayState;
use crate::i18n::{self, tr};
use crate::relay::Link;
use crate::tr;
use crate::webpush::{Subscription, MAX_PLAINTEXT};

/// The MCP tools the agent may call: the meal ones only.
pub const AGENT_TOOLS: &str = "mcp__clockmanage__get_diet mcp__clockmanage__food_search mcp__clockmanage__get_shopping_list mcp__clockmanage__set_shopping_list";
/// What Claude Code is asked to use, by its full id: an alias or the default of an older version may
/// name a retired model (`claude-sonnet-4-5-20250929` until 2026-11-30), and the run dies of a 404.
pub const CLAUDE_MODEL: &str = "claude-sonnet-5-6";
/// The command of 0.5 builds, before the agent picker: a config holding it means Claude Code.
const OLD_DEFAULT_AGENT: &str = "claude -p --mcp-config \"{mcp_config}\" --strict-mcp-config --allowedTools \"mcp__clockmanage__get_diet mcp__clockmanage__wolt_search mcp__clockmanage__wolt_menu mcp__clockmanage__set_meal_options\"";
/// Stores farther than this from the address are left out, whatever the service says.
pub const MAX_KM: f64 = 15.0;
/// The longest list, products.
const MAX_ITEMS: usize = 46;
/// A list is from at least this many stores: the user chooses where to buy this time.
const MIN_STORES: usize = 10;
/// From this many products on a store counts: fewer aren't worth an order of their own.
const STORE_ITEMS: usize = 3;
/// How many foods may be on every list: more would leave no room for anything new.
const MAX_PINS: usize = 5;
/// A food that was on none of this many last lists is new.
const NEW_AFTER: usize = 3;
/// How many past lists are remembered: a store on one of them isn't one to try.
const KEEP_PAST: usize = 8;

/// Delivery services food can come from: (id in the config, the brand name shown). A new one
/// (Yandex Eda, Samokat, Kuper…) gets its id here and its `Service` in the app.
pub const SERVICES: [(&str, &str); 1] = [("wolt", "Wolt")];

/// A language model service the app can ask with the user's own API key.
#[derive(Debug, Serialize)]
pub struct Provider {
    pub id: &'static str,
    /// The brand name.
    pub name: &'static str,
    /// Where its API is.
    pub url: &'static str,
    /// What it is asked for unless the user names another one.
    pub model: &'static str,
    /// The page where a key is created.
    pub key_page: &'static str,
}

/// The id of a service of the user's own choice: they give its address and the model.
pub const OWN_SERVICE: &str = "other";

/// The services a key can be for. How each of them is asked is in the app (`backend/src/agent.rs`).
/// The models are the middle ones: good with tools, not the dearest.
pub static PROVIDERS: [Provider; 6] = [
    Provider { id: "anthropic", name: "Anthropic", url: "https://api.anthropic.com/v1", model: CLAUDE_MODEL, key_page: "https://platform.claude.com/keys/api-keys" },
    Provider { id: "openai", name: "OpenAI", url: "https://api.openai.com/v1", model: "gpt-6.2-sol", key_page: "https://platform.openai.com/settings/organization/api-keys" },
    Provider { id: "gemini", name: "Google Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-helium", key_page: "https://aistudio.google.com/apikey" },
    Provider { id: "deepseek", name: "DeepSeek", url: "https://api.deepseek.com", model: "deepseek-flash", key_page: "https://platform.deepseek.com/api_keys" },
    Provider { id: "openrouter", name: "OpenRouter", url: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-5.6", key_page: "https://openrouter.ai/settings/keys" },
    Provider { id: OWN_SERVICE, name: "", url: "", model: "", key_page: "" },
];

/// The service of an id of `PROVIDERS`.
pub fn provider(id: &str) -> &'static Provider {
    PROVIDERS.iter().find(|p| p.id == id).unwrap_or(&PROVIDERS[0])
}

/// The brand name of a service id.
pub fn service_name(id: &str) -> &'static str {
    SERVICES.iter().find(|s| s.0 == id).unwrap_or(&SERVICES[0]).1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Meals {
    /// The whole feature: while off, nothing of it runs, polls or shows (the screen, MCP tools).
    pub enabled: bool,
    /// Where food comes from: an id of `SERVICES`.
    pub service: String,
    /// The user's diet in their own words (loaded through MCP, Settings or the iPhone).
    pub diet: String,
    pub address: String,
    pub lat: Option<f64>,
    pub lon: Option<f64>,
    /// What the geocoder found for the address, to check it by eye.
    pub place: String,
    /// The weekdays a new list comes, Monday first: as the study day closes…
    pub list_days: [bool; 7],
    /// …or at this time on a day without study, minutes after midnight.
    pub list_min: u32,
    /// Who makes the list: "claude" (Claude Code, found by itself), "api" (the app itself asks a
    /// language model, with the user's key to `provider`) or "custom" (`agent_cmd`).
    pub agent: String,
    /// Whose API key it is: an id of `PROVIDERS`.
    pub provider: String,
    /// The model to ask, for each service the user named one for; the others get that of `PROVIDERS`.
    pub models: BTreeMap<String, String>,
    /// The address of the user's own service (`OWN_SERVICE`).
    pub api_url: String,
    /// The custom agent's shell command: the prompt comes on stdin, `{mcp_url}` is the MCP
    /// address and `{mcp_config}` a Claude-style config file.
    pub agent_cmd: String,
    /// Before 0.7 the iPhone lived here: read only, `Config::normalize` moves it to `iphone`.
    #[serde(rename = "pwa_url", skip_serializing)]
    pub old_pwa_url: Option<String>,
    #[serde(rename = "vapid_key", skip_serializing)]
    pub old_vapid_key: Option<String>,
    #[serde(rename = "link", skip_serializing)]
    pub old_link: Option<Link>,
    #[serde(rename = "subscription", skip_serializing)]
    pub old_subscription: Option<Subscription>,
    #[serde(rename = "relay_seen", skip_serializing)]
    pub old_relay_seen: Option<i64>,
}

/// A diet for a clear head on study days; the user's own replaces it.
pub fn default_diet() -> &'static str {
    tr("meals_goal_a_clear_steady_mind")
}

impl Default for Meals {
    fn default() -> Self {
        Self {
            enabled: false,
            service: SERVICES[0].0.into(),
            diet: default_diet().into(),
            address: String::new(),
            lat: None,
            lon: None,
            place: String::new(),
            // Monday and Thursday.
            list_days: [true, false, false, true, false, false, false],
            list_min: 18 * 60,
            agent: "claude".into(),
            provider: PROVIDERS[0].id.into(),
            models: BTreeMap::new(),
            api_url: String::new(),
            agent_cmd: String::new(),
            old_pwa_url: None,
            old_vapid_key: None,
            old_link: None,
            old_subscription: None,
            old_relay_seen: None,
        }
    }
}

impl Meals {
    pub fn normalize(&mut self) {
        if self.diet.trim().is_empty() {
            self.diet = default_diet().into();
        }
        self.list_min = self.list_min.min(24 * 60 - 1);
        if self.agent_cmd == OLD_DEFAULT_AGENT {
            self.agent_cmd.clear();
        }
        if !["api", "custom"].contains(&self.agent.as_str()) {
            self.agent = "claude".into();
        }
        self.provider = provider(&self.provider).id.into();
        self.models.retain(|_, model| !model.is_empty());
        if !SERVICES.iter().any(|s| s.0 == self.service) {
            self.service = SERVICES[0].0.into();
        }
    }

    pub fn location(&self) -> Option<(f64, f64)> {
        Some((self.lat?, self.lon?))
    }
}

/// A grocery store of the delivery service.
#[derive(Debug, Clone, PartialEq)]
pub struct Venue {
    pub slug: String,
    pub name: String,
    pub km: f64,
    pub eta: String,
    /// Now: the user orders later.
    pub closed: bool,
    /// How many people rated it: the well-known stores have the wide choice.
    pub votes: i64,
    pub tags: Vec<String>,
    pub url: String,
    pub currency: String,
    pub image: String,
}

/// A product as a search of the delivery service returns it.
#[derive(Debug, Clone, PartialEq)]
pub struct Product {
    pub id: String,
    /// The slug of its store.
    pub store: String,
    /// The store's own name for it, with the pack size.
    pub title: String,
    pub description: String,
    /// In minor units of `currency` (ISO 4217: cents, kopecks; yen have none).
    pub price: i64,
    pub currency: String,
    /// Sold by weight: `price` is per kilogram.
    pub by_weight: bool,
    pub available: bool,
    pub image: String,
}

/// The stores an agent looks at first: the well-known and near ones. Another branch of a chain
/// (they share the first word of the name) comes after the shops that aren't on the list yet.
pub fn best_stores(all: &[Venue]) -> Vec<&Venue> {
    let rank = |v: &Venue| (v.votes + 1) as f64 / (1.0 + v.km);
    let mut list: Vec<&Venue> = all.iter().collect();
    list.sort_by(|a, b| rank(b).total_cmp(&rank(a)));
    let mut chains = std::collections::HashSet::new();
    let (first, branches): (Vec<_>, Vec<_>) = list.into_iter().partition(|v| chains.insert(v.name.split_whitespace().next().unwrap_or_default().to_lowercase()));
    first.into_iter().chain(branches).take(60).collect()
}

/// Great-circle distance in km.
pub fn km(a: (f64, f64), b: (f64, f64)) -> f64 {
    let (la1, lo1, la2, lo2) = (a.0.to_radians(), a.1.to_radians(), b.0.to_radians(), b.1.to_radians());
    let h = ((la2 - la1) / 2.0).sin().powi(2) + la1.cos() * la2.cos() * ((lo2 - lo1) / 2.0).sin().powi(2);
    6371.0 * 2.0 * h.sqrt().asin()
}

/// Whitespace folded, cut to `max` characters with an ellipsis.
pub fn short(text: &str, max: usize) -> String {
    let t = text.split_whitespace().collect::<Vec<_>>().join(" ");
    if t.chars().count() <= max {
        t
    } else {
        format!("{}…", t.chars().take(max).collect::<String>().trim_end())
    }
}

/// One product that can be bought.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Pack {
    pub id: String,
    /// The store's own name for it, with the pack size.
    pub title: String,
    /// In minor units of `currency` (ISO 4217), per kilogram when sold by weight.
    pub price: i64,
    pub currency: String,
    pub by_weight: bool,
    pub url: String,
    /// A thumbnail.
    pub image: String,
}

/// A row of the list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Item {
    /// The food in a word or two: marks and later lists know it by this name.
    pub name: String,
    pub group: String,
    /// Why the user should buy it, in the agent's words. See `GroceryList::why`.
    pub why: String,
    /// Packs (or pieces) to buy.
    pub amount: u32,
    pub pack: Pack,
    /// Products of the same store that would do as well, for "Find another".
    pub others: Vec<Pack>,
    /// On none of the last lists.
    pub new: bool,
    pub season: bool,
}

/// What the diet asks for: "Berries", "every day · for memory".
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Group {
    pub name: String,
    pub why: String,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Store {
    pub slug: String,
    pub name: String,
    pub url: String,
    pub km: f64,
    /// Minutes, "20-30".
    pub eta: String,
    /// Only after a `refresh`: by the time the list is looked at it would be old news.
    pub closed: bool,
    pub image: String,
    /// "Fish shop", "Supermarket": in the agent's words.
    pub kind: String,
    /// It has a range of its own (a national food shop, a butcher, a deli): the user goes there
    /// for a change.
    pub special: bool,
    /// Not on the last lists: a few of its products to get to know it.
    pub to_try: bool,
    pub items: Vec<Item>,
}

impl Store {
    /// In how many minutes it delivers at the soonest; one that doesn't say comes last.
    fn soonest(&self) -> u32 {
        self.eta.split(|c: char| !c.is_ascii_digit()).find_map(|n| n.parse().ok()).unwrap_or(u32::MAX)
    }
}

/// The main store first: it has the most products.
fn sort(stores: &mut [Store]) {
    stores.sort_by_key(|s| (s.to_try, std::cmp::Reverse(s.items.len())));
    sort_others(stores);
}

/// After the main store the special shops, then the everyday stores: of both kinds the soonest
/// first and those closed now last.
fn sort_others(stores: &mut [Store]) {
    if let Some((_, others)) = stores.split_first_mut() {
        others.sort_by(|a, b| (!a.special, a.closed, a.soonest()).cmp(&(!b.special, b.closed, b.soonest())).then(a.km.total_cmp(&b.km)));
    }
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GroceryList {
    pub at: Ts,
    /// The days it is for, both included.
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// The brand name of the delivery service.
    pub service: String,
    pub groups: Vec<Group>,
    /// In the order of `sort`: the main store first.
    pub stores: Vec<Store>,
    /// Foods left out because they were at home.
    pub skipped: Vec<String>,
}

/// What later lists need to know of an older one.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Past {
    /// The first day it was for.
    pub from: NaiveDate,
    pub foods: Vec<String>,
    /// Slugs.
    pub stores: Vec<String>,
}

/// Why the last run gave no list.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Failed {
    pub at: Ts,
    pub text: String,
    /// The end of what the agent printed, or nothing.
    pub details: String,
}

/// Everything Meals remembers (`groceries.json`). Foods are known by their names.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Groceries {
    pub list: Option<GroceryList>,
    /// The lists before it, newest first.
    pub past: Vec<Past>,
    /// On every list.
    pub pins: Vec<String>,
    /// Never offered.
    pub never: Vec<String>,
    /// At home: the next list leaves them out.
    pub have: Vec<String>,
    /// The last list day taken care of.
    pub done: Option<NaiveDate>,
    /// Until there is a list again, or a new run.
    pub failed: Option<Failed>,
}

/// What the ⋯ menu of a product says about its food.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    Have,
    Pin,
    Never,
}

/// The list as an agent sends it (`set_shopping_list`).
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Draft {
    /// What the diet rules out, as the agent understands it: writing it down first, it doesn't
    /// lose sight of it in a long list.
    #[serde(default)]
    pub excluded: Vec<Excluded>,
    pub groups: Vec<DraftGroup>,
    #[serde(default)]
    pub stores: Vec<DraftStore>,
    #[serde(default)]
    pub store_to_try: Option<String>,
    /// The list on the screen with something changed, not a new one.
    #[serde(default)]
    pub change: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct Excluded {
    #[serde(default)]
    pub diet_says: String,
    pub foods: Vec<String>,
    /// The same foods in the words of the stores' product names, which are often in another language.
    #[serde(default)]
    pub in_stores: Vec<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct DraftStore {
    pub slug: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub special: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct DraftGroup {
    pub name: String,
    #[serde(default)]
    pub why: String,
    pub items: Vec<DraftItem>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
pub struct DraftItem {
    pub name: String,
    pub store: String,
    pub id: String,
    #[serde(default)]
    pub why: String,
    #[serde(default)]
    pub amount: u32,
    #[serde(default)]
    pub others: Vec<String>,
    #[serde(default)]
    pub in_season: bool,
}

/// One food written two ways: "Greek yogurt" and "greek-yogurt", «Свёкла» and «свекла».
fn same(a: &str, b: &str) -> bool {
    let key = |t: &str| t.to_lowercase().replace('ё', "е").chars().filter(|c| c.is_alphanumeric()).collect::<String>();
    key(a) == key(b)
}

pub fn has(foods: &[String], name: &str) -> bool {
    foods.iter().any(|f| same(f, name))
}

/// A short name as it stands on the screens: some languages make the agent write foods in lower case.
fn label(s: &str, max: usize) -> String {
    let name = short(s, max);
    let mut letters = name.chars();
    letters.next().map(|first| first.to_uppercase().chain(letters).collect()).unwrap_or_default()
}

/// Whether a food is one of a kind: "Baby spinach" is "spinach", "Eggplant" isn't "egg" and
/// "Lamb's lettuce" isn't "lamb".
fn is_a(name: &str, kind: &str) -> bool {
    let words = |t: &str| t.to_lowercase().replace('ё', "е").replace(['\'', '’'], "").split(|c: char| !c.is_alphanumeric()).filter(|w| !w.is_empty()).map(String::from).collect::<Vec<_>>();
    let (name, kind) = (words(name), words(kind));
    !kind.is_empty() && kind.iter().all(|w| name.contains(w))
}

impl GroceryList {
    /// Why a food is on the list: one without words of its own is there for what its group
    /// is there for.
    pub fn why<'a>(&'a self, item: &'a Item) -> &'a str {
        let group = || self.groups.iter().find(|g| g.name == item.group).map_or("", |g| &g.why);
        if item.why.is_empty() { group() } else { &item.why }
    }

    pub fn items(&self) -> impl Iterator<Item = &Item> {
        self.stores.iter().flat_map(|s| &s.items)
    }

    /// What a good list has and this one doesn't, where `deliver` stores do.
    pub fn lacks(&self, deliver: usize) -> Vec<String> {
        let mut lacks = Vec::new();
        let (count, min) = (self.stores.iter().filter(|s| s.items.len() >= STORE_ITEMS).count(), MIN_STORES.min(deliver));
        if count < min {
            lacks.push(tr!("mcp_meals_too_few_stores", products = STORE_ITEMS, count = count, min = min));
        }
        if let Some(main) = self.stores.first() {
            let groups = self.not_in(main);
            if !groups.is_empty() {
                lacks.push(tr!("mcp_meals_the_main_store_has_nothing", store = main.slug, groups = groups.join(", ")));
            }
        }
        lacks
    }

    /// The food groups a store has nothing of.
    fn not_in(&self, store: &Store) -> Vec<&str> {
        self.groups.iter().filter(|g| store.items.iter().all(|i| i.group != g.name)).map(|g| g.name.as_str()).collect()
    }

    /// Whether one order in the main store is enough for the diet.
    pub fn covers_diet(&self) -> bool {
        self.stores.first().is_some_and(|main| self.not_in(main).is_empty())
    }

    /// Brings the delivery times, what is closed and the order up to date: the list is days old,
    /// `venues` are the stores that deliver now. One that isn't there any more counts as closed.
    pub fn refresh(&mut self, venues: &[Venue]) {
        for s in &mut self.stores {
            match venues.iter().find(|v| v.slug == s.slug) {
                Some(v) => (s.km, s.eta, s.closed) = (v.km, v.eta.clone(), v.closed),
                None => s.closed = true,
            }
        }
        sort_others(&mut self.stores);
    }

    fn past(&self) -> Past {
        Past { from: self.from, foods: self.items().map(|i| i.name.clone()).collect(), stores: self.stores.iter().map(|s| s.slug.clone()).collect() }
    }
}

impl Groceries {
    /// The last lists, newest first, the one on the screen included.
    pub fn recent(&self) -> Vec<Past> {
        self.list.iter().map(GroceryList::past).chain(self.past.iter().cloned()).take(KEEP_PAST).collect()
    }

    /// What a list until `to` leaves out: foods marked as being at home, and those the first try
    /// for the same days left out.
    pub fn at_home(&self, to: NaiveDate) -> Vec<String> {
        let skipped = self.list.iter().filter(|l| l.to == to).flat_map(|l| &l.skipped).filter(|f| !has(&self.have, f));
        self.have.iter().chain(skipped).cloned().collect()
    }

    /// The foods and stores of an agent's list, or everything wrong with it at once, in words the
    /// agent can act on. `store` and `pack` look up what the delivery service returned.
    pub fn check(&self, draft: Draft, store: impl Fn(&str) -> Option<Store>, pack: impl Fn(&str, &str) -> Option<Pack>) -> Result<(Vec<Group>, Vec<Store>), String> {
        let (mut groups, mut stores, mut bad) = (Vec::<Group>::new(), Vec::<Store>::new(), Vec::<String>::new());
        let mut names = Vec::<String>::new();
        for g in draft.groups {
            let group = label(&g.name, 40);
            for it in g.items {
                let name = label(&it.name, 40);
                let product = pack(&it.store, &it.id);
                // What the user keeps on every list is their own exception.
                let excluded = if has(&self.pins, &name) { &[][..] } else { &draft.excluded };
                // The agent names a food as it likes: what the store calls the product counts too.
                let ruled_out = [Some(&name), product.as_ref().map(|p| &p.title)].into_iter().flatten().find_map(|n| {
                    let rule = excluded.iter().find(|x| x.foods.iter().any(|f| is_a(n, f)))?;
                    Some((n, short(&rule.diet_says, 90)))
                });
                let product_twice = stores.iter().any(|s| s.slug == it.store && s.items.iter().any(|i| i.pack.id == it.id));
                if product_twice || has(&names, &name) {
                    bad.push(tr!("mcp_meals_is_on_the_list_twice", name = name));
                } else if has(&self.never, &name) {
                    bad.push(tr!("mcp_meals_is_not_for_the_user", name = name));
                } else if !draft.change && has(&self.have, &name) {
                    // On the list it was marked on it stays.
                    bad.push(tr!("mcp_meals_is_at_home_already", name = name));
                } else if let Some((name, rule)) = ruled_out {
                    bad.push(tr!("mcp_meals_is_ruled_out_by_the_diet", name = name, rule = rule));
                }
                names.push(name.clone());
                let (Some(found), Some(p)) = (store(&it.store), product) else {
                    bad.push(tr!("mcp_meals_unknown_product", name = name, id = it.id, store = it.store));
                    continue;
                };
                let i = stores.iter().position(|s| s.slug == found.slug).unwrap_or_else(|| {
                    stores.push(found);
                    stores.len() - 1
                });
                // Nobody has named these: what the store calls them is all there is to go by. One that
                // reads the same would make a swap look like nothing happened.
                let fits = |o: &Pack| !excluded.iter().flat_map(|x| x.foods.iter().chain(&x.in_stores)).any(|f| is_a(&o.title, f));
                let mut others = Vec::<Pack>::new();
                for o in it.others.iter().filter_map(|o| pack(&it.store, o)).filter(fits) {
                    if others.len() < 3 && !others.iter().chain([&p]).any(|x| x.title == o.title) {
                        others.push(o);
                    }
                }
                stores[i].items.push(Item { name, group: group.clone(), why: short(&it.why, 200), amount: it.amount.clamp(1, 9), pack: p, others, new: false, season: it.in_season });
            }
            if !groups.iter().any(|g| g.name == group) {
                groups.push(Group { name: group, why: short(&g.why, 90) });
            }
        }
        if names.is_empty() {
            bad.push(tr("mcp_meals_there_are_no_products").to_string());
        }
        if names.len() > MAX_ITEMS {
            bad.push(tr!("mcp_meals_too_many_products", count = names.len(), max = MAX_ITEMS));
        }
        for s in &mut stores {
            if let Some(said) = draft.stores.iter().find(|d| d.slug == s.slug) {
                (s.kind, s.special) = (label(&said.kind, 28), said.special);
            }
        }
        if let Some(slug) = draft.store_to_try.filter(|s| !s.trim().is_empty()) {
            let before = if draft.change { self.past.clone() } else { self.recent() };
            if before.iter().any(|p| p.stores.contains(&slug)) {
                bad.push(tr!("mcp_meals_store_was_on_a_recent_list", store = slug));
            }
            match stores.iter_mut().find(|s| s.slug == slug) {
                Some(s) => s.to_try = true,
                None => bad.push(tr!("mcp_meals_no_products_from_the_store_to_try", store = slug)),
            }
        }
        if !bad.is_empty() {
            return Err(bad.join(" "));
        }
        // The only store is the main one, whatever the agent called it.
        if let [only] = &mut stores[..] {
            only.to_try = false;
        }
        sort(&mut stores);
        Ok((groups, stores))
    }

    /// A new list takes the place of the old one and takes care of the list day `day`. Without a
    /// day it is the list on the screen with something changed: the marks stay for the next one.
    pub fn put(&mut self, mut list: GroceryList, day: Option<NaiveDate>) {
        let mut skipped = if day.is_some() {
            let at_home = self.at_home(list.to);
            self.past = self.recent();
            self.have.clear();
            at_home
        } else {
            self.list.take().map(|l| l.skipped).unwrap_or_default()
        };
        // The user may have asked for one of these after all.
        skipped.retain(|f| !list.items().any(|i| same(&i.name, f)));
        list.skipped = skipped;
        for item in list.stores.iter_mut().flat_map(|s| &mut s.items) {
            // Nothing is new on the very first list: there is nothing to compare it to.
            item.new = !self.past.is_empty() && !self.past.iter().take(NEW_AFTER).any(|p| has(&p.foods, &item.name));
        }
        self.list = Some(list);
        self.failed = None;
        self.done = self.done.max(day);
    }

    /// Foods meant for every list that this one lacks though they aren't at home.
    pub fn missing(&self) -> Vec<String> {
        let there = |food: &str| self.list.iter().any(|l| has(&l.skipped, food) || l.items().any(|i| same(&i.name, food)));
        self.pins.iter().filter(|p| !there(p)).cloned().collect()
    }

    /// Marks a food, or takes the mark off. "Not for me" ends the other two marks, and they end it.
    pub fn mark(&mut self, name: &str, mark: Mark, on: bool) -> Result<(), String> {
        if on && mark == Mark::Pin && !has(&self.pins, name) && self.pins.len() >= MAX_PINS {
            return Err(tr!("meals_at_most_on_every_list", max = MAX_PINS));
        }
        for (kind, foods) in [(Mark::Have, &mut self.have), (Mark::Pin, &mut self.pins), (Mark::Never, &mut self.never)] {
            if kind == mark || (on && (mark == Mark::Never || kind == Mark::Never)) {
                foods.retain(|f| !same(f, name));
            }
            if kind == mark && on {
                foods.push(short(name, 40));
            }
        }
        Ok(())
    }

    /// Swaps the product of a food for the next one that would do as well; its title.
    pub fn another(&mut self, name: &str) -> Result<String, String> {
        let item = self.list.iter_mut().flat_map(|l| &mut l.stores).flat_map(|s| &mut s.items).find(|i| same(&i.name, name)).filter(|i| !i.others.is_empty());
        let item = item.ok_or(tr("meals_no_other_product_like_it"))?;
        let next = item.others.remove(0);
        item.others.push(std::mem::replace(&mut item.pack, next));
        Ok(item.pack.title.clone())
    }

    /// The list as the screens show it: without what was marked "Not for me" since.
    pub fn shown(&self) -> Option<GroceryList> {
        let mut list = self.list.clone()?;
        for s in &mut list.stores {
            s.items.retain(|i| !has(&self.never, &i.name));
        }
        list.stores.retain(|s| !s.items.is_empty());
        Some(list)
    }
}

// ---- list days ----

fn is_list_day(cfg: &Config, d: NaiveDate) -> bool {
    cfg.meals.list_days[d.weekday().num_days_from_monday() as usize] && !cfg.is_time_off(d)
}

fn next_list_day(cfg: &Config, after: NaiveDate) -> Option<NaiveDate> {
    after.iter_days().skip(1).take(MAX_TIME_OFF_DAYS as usize + 7).find(|d| is_list_day(cfg, *d))
}

/// A day without study: its list comes at `list_min`, not when the study day closes.
fn is_free(day: &DayState) -> bool {
    day.kind == DayKind::Off && day.started_at.is_none()
}

fn list_time(cfg: &Config, day: &DayState) -> Ts {
    if is_free(day) {
        clock::date_minute(day.date, cfg.tz_spec(), cfg.meals.list_min)
    } else {
        day.completed_at.unwrap_or_else(|| day.day_end_at(cfg))
    }
}

/// The list day whose list is due: the newest one after `done` that has had its time. One missed
/// while the PC was off comes when it is on again, but not during time off. `day` is the live
/// study day.
pub fn due(cfg: &Config, day: &DayState, now: Ts, done: Option<NaiveDate>) -> Option<NaiveDate> {
    if cfg.is_time_off(day.date) {
        return None;
    }
    let last = day.date.iter_days().rev().take(7).find(|d| is_list_day(cfg, *d) && (*d < day.date || now >= list_time(cfg, day)))?;
    done.is_some_and(|done| last > done).then_some(last)
}

/// The list day to count as done when Meals is turned on or its days change: a list never starts
/// at that moment, only at the next time that is still ahead.
pub fn start_from(cfg: &Config, day: &DayState, now: Ts) -> NaiveDate {
    if now >= list_time(cfg, day) {
        day.date
    } else {
        day.date - Days::new(1)
    }
}

/// The first day a list made now is for: today, or tomorrow after 15:00 (what is ordered in the
/// evening is for the next days).
fn first_day(cfg: &Config, now: Ts) -> NaiveDate {
    let tz = cfg.tz_spec();
    clock::local_date(now, tz) + Days::new(u64::from(clock::minute_of_day(now, tz) >= 15 * 60))
}

/// The list day a list made now takes care of. Made on the eve of one it is that day's list:
/// otherwise it would be for a day, and the next one would come right after it.
pub fn list_day(cfg: &Config, day: &DayState, now: Ts) -> NaiveDate {
    let from = first_day(cfg, now);
    if is_list_day(cfg, from) && !is_list_day(cfg, day.date) { from } else { day.date }
}

/// The days a list made now is for: until the next list day, a week at most.
pub fn covers(cfg: &Config, day: &DayState, now: Ts) -> (NaiveDate, NaiveDate) {
    let from = first_day(cfg, now);
    let to = next_list_day(cfg, list_day(cfg, day, now)).unwrap_or(from + Days::new(2));
    (from, to.clamp(from, from + Days::new(6)))
}

// ---- what the screens say ----

fn weekday(d: NaiveDate) -> String {
    let name = match d.weekday().num_days_from_monday() {
        0 => tr("ui_mon"),
        1 => tr("ui_tue"),
        2 => tr("ui_wed"),
        3 => tr("ui_thu"),
        4 => tr("ui_fri"),
        5 => tr("ui_sat"),
        _ => tr("ui_sun"),
    };
    // Inside a sentence Russian writes weekdays small.
    if i18n::en() {
        name.to_string()
    } else {
        name.to_lowercase()
    }
}

/// "Thu 17 Dec".
fn date_label(d: NaiveDate) -> String {
    let month = match d.month() {
        1 => tr("log_jan"),
        2 => tr("log_feb"),
        3 => tr("log_mar"),
        4 => tr("log_apr"),
        5 => tr("log_may"),
        6 => tr("log_jun"),
        7 => tr("log_jul"),
        8 => tr("log_aug"),
        9 => tr("log_sep"),
        10 => tr("log_oct"),
        11 => tr("log_nov"),
        _ => tr("log_dec"),
    };
    format!("{} {} {month}", weekday(d), d.day())
}

/// "Thu 17 Dec, 18:40".
fn moment_label(cfg: &Config, at: Ts) -> String {
    let tz = cfg.tz_spec();
    format!("{}, {}", date_label(clock::local_date(at, tz)), clock::hm(at, tz))
}

/// "Tue 15 – Thu 17 Dec", "Wed 30 Dec – Fri 1 Jan", "Thu 17 Dec".
fn days_label(from: NaiveDate, to: NaiveDate) -> String {
    if from == to {
        date_label(to)
    } else if from.month() == to.month() {
        format!("{} {} – {}", weekday(from), from.day(), date_label(to))
    } else {
        format!("{} – {}", date_label(from), date_label(to))
    }
}

/// "Kale, Raspberries, Almonds, Oats +6".
fn some_names<'a>(names: impl Iterator<Item = &'a String>) -> String {
    let names: Vec<&str> = names.map(String::as_str).collect();
    let shown = names.iter().take(4).copied().collect::<Vec<_>>().join(", ");
    if names.len() > 4 {
        format!("{shown} +{}", names.len() - 4)
    } else {
        shown
    }
}

/// The texts around the list, the same on the PC and the iPhone. Empty = nothing to say.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct Lines {
    /// "Groceries for Tue 15 – Thu 17 Dec"; empty without a list.
    pub title: String,
    /// When it was made and when the next one comes.
    pub note: String,
    /// "New: Kale, Raspberries, Almonds, Oats +6", for the notification only.
    #[serde(skip)]
    pub new: String,
    pub skipped: String,
    /// "Couldn’t make the list · Thu 17 Dec, 18:40": the last run gave none.
    pub failed: String,
}

/// What the notification about a new list says: what is new on it, or what is on the first one.
pub fn news(g: &Groceries, lines: &Lines) -> String {
    if lines.new.is_empty() {
        some_names(g.list.iter().flat_map(GroceryList::items).map(|i| &i.name))
    } else {
        lines.new.clone()
    }
}

pub fn lines(cfg: &Config, day: &DayState, g: &Groceries) -> Lines {
    let said = |names: String, say: fn(String) -> String| if names.is_empty() { names } else { say(names) };
    let today = is_list_day(cfg, day.date) && g.done < Some(day.date);
    let next = if today { Some(day.date) } else { next_list_day(cfg, g.done.map_or(day.date, |done| done.max(day.date))) };
    let ready = cfg.meals.location().is_some();
    let next = next.filter(|_| ready).map(|d| {
        let free = if d == day.date { is_free(day) } else { cfg.kind_on(d) == DayKind::Off };
        if free {
            tr!("meals_day_at_time", day = date_label(d), time = crate::config::fmt_hm(cfg.meals.list_min))
        } else {
            tr!("meals_day_when_the_study_day_closes", day = date_label(d))
        }
    });
    let failed = g.failed.as_ref().map(|f| format!("{} · {}", tr("meals_couldnt_make_the_list"), moment_label(cfg, f.at))).unwrap_or_default();
    let Some(list) = g.shown() else {
        let note = match next {
            Some(next) => tr!("meals_no_list_yet_the_next_comes", next = next),
            None if ready => tr("meals_no_list_yet").to_string(),
            None => tr("meals_set_the_address_first").to_string(),
        };
        return Lines { note, failed, ..Lines::default() };
    };
    let made = moment_label(cfg, list.at);
    Lines {
        title: tr!("meals_groceries_for", days = days_label(list.from, list.to)),
        note: match next {
            Some(next) => tr!("meals_made_next_list", made = made, next = next),
            None => tr!("meals_made", made = made),
        },
        new: said(some_names(list.items().filter(|i| i.new).map(|i| &i.name)), |names| tr!("meals_new_names", names = names)),
        skipped: said(some_names(list.skipped.iter()), |names| tr!("meals_skipped_already_at_home", names = names)),
        failed,
    }
}

// ---- the iPhone ----

/// Everything the web app shows of Meals but the diet. It keeps the shape of the picks of 0.7 and
/// adds to it: `meal` and `why` are for a web app from before the shopping list, which shows a
/// list as the products of stores and would leave out its days and the amounts.
pub fn for_phone(g: &Groceries, lines: &Lines) -> Value {
    let list = g.shown().unwrap_or_default();
    // A push is small: what isn't there isn't said.
    let brief = |mut v: Value| {
        v.as_object_mut().unwrap().retain(|_, v| *v != json!(false) && *v != json!(""));
        v
    };
    let dish = |i: &Item| {
        brief(json!({
            "name": i.name, "amount": i.amount, "title": i.pack.title, "why": format!("×{} · {}", i.amount, i.pack.title),
            "price": i.pack.price, "currency": i.pack.currency, "by_weight": i.pack.by_weight, "url": i.pack.url, "image": i.pack.image, "group": i.group,
            "season": i.season, "pin": has(&g.pins, &i.name), "have": has(&g.have, &i.name), "another": !i.others.is_empty()
        }))
    };
    let venues: Vec<Value> = list
        .stores
        .iter()
        .map(|s| {
            brief(json!({
                "name": s.name, "store": true, "kind": s.kind, "special": s.special, "to_try": s.to_try, "url": s.url, "km": s.km, "eta": s.eta, "image": s.image,
                "dishes": s.items.iter().map(dish).collect::<Vec<_>>()
            }))
        })
        .collect();
    let mut out = json!({
        "at": list.at, "service": list.service, "meal": lines.title, "groups": list.groups, "venues": venues, "covers_diet": list.covers_diet(),
        "failed_at": g.failed.as_ref().map(|f| f.at), "failed_text": g.failed.as_ref().map(|f| &f.text),
        // Why one more food can't be on every list, once it can't.
        "pins_full": if g.pins.len() < MAX_PINS { String::new() } else { tr!("meals_at_most_on_every_list", max = MAX_PINS) }
    });
    out.as_object_mut().unwrap().extend(json!(lines).as_object().unwrap().clone());
    out
}

/// The push for the iPhone: what the notification shows, and the list for a web app opened after
/// the relay has forgotten it (12 h). It has no pictures and links of products there, a long one no
/// prices, names in the store and links either, and it is left out if it still doesn't fit one push.
pub fn push_payload(body: &str, mut list: Value) -> String {
    let mut push = json!({ "title": list["title"], "body": body, "tag": "meals" });
    list.as_object_mut().into_iter().for_each(|l| l.retain(|k, _| k != "groups" && k != "meal"));
    let steps: [(&[&str], &[&str]); 6] =
        [(&["image", "store"], &["image", "url", "why"]), (&[], &["price", "currency", "by_weight"]), (&[], &["group"]), (&[], &["another"]), (&[], &["title"]), (&["url", "km"], &[])];
    for (of_store, of_product) in steps {
        for venue in list["venues"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
            venue.retain(|k, _| !of_store.contains(&k.as_str()));
            for dish in venue["dishes"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
                // One of each is the rule: only more is said.
                dish.retain(|k, v| !of_product.contains(&k.as_str()) && !(k == "amount" && *v == json!(1)));
            }
        }
        push["list"] = list.clone();
        if push.to_string().len() <= MAX_PLAINTEXT {
            return push.to_string();
        }
    }
    push.as_object_mut().unwrap().remove("list");
    push.to_string()
}

// ---- the agent ----

/// Why there is no list when the agent ended without one; what it printed goes under "Details".
/// What Claude Code prints about itself, and a raw API 404 of a retired model, are said in words.
pub fn agent_gave_up(output: &str) -> &'static str {
    if output.contains("not_found_error") && output.contains("model") {
        tr("meals_claudes_model_is_no_longer_available")
    } else if output.contains("unknown option '--tools'") {
        tr("meals_this_claude_code_is_too_old")
    } else if output.contains("Please run /login") {
        tr("meals_claude_code_isnt_logged_in")
    } else {
        tr("meals_the_agent_ended_without_a_list")
    }
}

/// What the agent is told (English: the model reads it).
pub fn agent_prompt(today: NaiveDate, (from, to): (NaiveDate, NaiveDate), lang: &str) -> String {
    let days = (to - from).num_days() + 1;
    let products = match days {
        1 => "5-6",
        2 => "6-8",
        _ => "8-10",
    };
    let dry = days / 2 + 1;
    format!(
        "You run unattended inside ClockManage: nobody will answer questions. Make the user a shopping list: \
         the groceries their diet calls for from {from} to {to} ({days} days, one person), from stores that deliver to them. Today is {today}. \
         The user's language is the one with the code \"{lang}\": every food, group and `why` you save is in it, whatever language the stores and the diet are in.\n\
         1) Call get_diet and get_shopping_list. The diet is the user's own words and the only measure of what fits. Where it contradicts itself, \
         a specific rule wins over a general one; otherwise what the user excludes or limits wins over what it recommends. \
         If the user doesn't want a food on its own, don't offer a pack of just that food. \
         A kind of food named with an example means everything of that kind, not only the example. \
         Never pick drinks of any kind (water, juice, soda, coffee, tea, smoothies): the user buys their own.\n\
         2) Before you search, write down the foods the diet rules out or doesn't want on their own, of a kind of food every one, not only the example: \
         that is `excluded` when you save, and you don't search for any of them. Turn the rest of the diet into food groups, the ones it asks for most often first. The list is from at least {MIN_STORES} stores (all of them where fewer deliver), each worth an order of its own: \
         the user chooses where to buy this time. The main store alone has what these days need: every food group, about {products} products. \
         Each of the others has 3-4 products, never fewer than {STORE_ITEMS}, of two food groups or more unless it sells one kind of food. \
         A food is on the list once, so every store brings something else; at most {MAX_ITEMS} products in all. \
         Amounts last one person until {to}: buy more of a product before you add another one.\n\
         3) Every list is different. These rules come after the diet; where they can't all be kept, an earlier one wins, and repeating a food is better than leaving a group empty. \
         a) Foods in not_for_me and have_it are never on the list, under any name. \
         b) Every food in on_every_list is on it if a store sells it, even one the diet rules out: it is the user's own exception. The rules below don't count these foods. \
         c) A food whose pack lasts far longer than these days (oil, a big bag of grain) is left out while the pack from an earlier list should still be there, even if its group stays empty. \
         Dry grain, pasta and legumes count together: a 500 g pack of any of them is about 7 portions, so at most {dry} such packs from the main store and one from any other, \
         and fewer when the packs of the last lists can't be eaten up yet. \
         d) Of the other foods on the newest list in recent keep at most one per group, and none that was on the list before it too. \
         e) At least half of the main store's other products, and a third of the other stores', are foods on none of the three newest lists in recent. \
         f) The best foods for the diet come back on every second or third list. \
         g) Of foods that fit as well as each other take the fresh produce that is in season there this month, and mark it in_season. \
         Call a food what the earlier lists call it.\n\
         4) food_search without arguments lists the stores. The main store is one of the first there, with a wide choice, and another one than most of the current list came from \
         when it has about as much of what you need. The others are different kinds of shops, never two branches of one chain, and none of them is on the current list while enough other shops have what fits. \
         One of these is a store to try: none of recent_stores and no other branch of a chain that is there. \
         Take a shop with a range of its own (see its name and tags) and search it for what such a shop is known for. \
         When a store has too little that fits, take another one. After two shops to try with too little take the one with the most votes of all that are left, a supermarket too; \
         if that one is no use either, leave store_to_try out: a store from an older list makes up the number.\n\
         5) Find the products with food_search: one food per query, in the main language of the country the stores are in, whatever language the names come in. Name the store: \
         about 10 searches in the main one, at least one for every food group, and 4 in each of the others; a query without a store shows which stores have a food. Send up to 10 searches in one turn. \
         The run is cut off after 10 minutes and a list that isn't saved is lost: be done searching after about 8 turns of searches. \
         Take packs one person can eat up, none whose description says it expires before {to}. For each product also note the other packs of the same food the search showed in the same store (another brand, organic), up to 3, \
         of about the same size, so that the name and the amount still hold: the user can swap the product for them. None only when there is none.\n\
         6) Before saving, check every product and the packs in `others` against `excluded` and every other rule of the diet, and drop the ones that break any (foods of on_every_list stay). \
         Then check that the main store alone has a food of every group on the list, count the stores and their products and what 3 d) and e) say, \
         and search, swap or add foods until all of it holds.\n\
         7) Call set_shopping_list, with what the stores call a food translated into the user's language (\"{lang}\"; only `in_stores` is in theirs), \
         and in `stores` what kind of shop each of them is. \
         If it refuses, fix what it says and call it again. Once the list is saved, act on the answer: put right what it `lacks`, \
         compare the foods with the diet as `look_again` asks, and add foods that are `missing` if a store sells them. If something has to change, save the whole list again: it takes the place of the first. Then stop."
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::clock::MIN;
    use crate::config::TimeOff;

    fn date(s: &str) -> NaiveDate {
        s.parse().unwrap()
    }

    /// A moment of a day in UTC+1.
    fn at(day: &str, minute: u32) -> Ts {
        clock::date_minute(date(day), 60, minute)
    }

    /// Lists on Monday and Thursday; every day is a study day but Sunday.
    fn cfg() -> Config {
        let meals = Meals { lat: Some(50.08), lon: Some(14.43), ..Meals::default() };
        let mut c = Config { tz_offset_min: 60, day_end_min: 22 * 60, week: [DayKind::Full; 7], meals, ..Config::default() };
        c.week[6] = DayKind::Off;
        c
    }

    fn pack(title: &str) -> Pack {
        Pack { id: title.into(), title: title.into(), price: 3990, currency: "CZK".into(), url: format!("https://wolt.com/en/cze/prague/venue/corner/itemid-{title}"), ..Pack::default() }
    }

    fn list(names: &[&str]) -> GroceryList {
        let item = |n: &&str| Item { name: n.to_string(), group: "Greens".into(), amount: 1, pack: pack(n), others: vec![pack("second"), pack("third")], ..Item::default() };
        GroceryList {
            at: at("2026-12-14", 16 * 60 + 47),
            from: date("2026-12-15"),
            to: date("2026-12-17"),
            service: "Wolt".into(),
            groups: vec![Group { name: "Greens".into(), why: "every day".into() }],
            stores: vec![Store { slug: "corner".into(), name: "Corner".into(), items: names.iter().map(item).collect(), ..Store::default() }],
            skipped: vec![],
        }
    }

    /// The list of another few days.
    fn list_to(to: &str, names: &[&str]) -> GroceryList {
        GroceryList { to: date(to), ..list(names) }
    }

    fn draft(items: &[(&str, &str, &str)]) -> Draft {
        let items = items.iter().map(|(name, store, id)| DraftItem { name: name.to_string(), store: store.to_string(), id: id.to_string(), ..DraftItem::default() }).collect();
        Draft { groups: vec![DraftGroup { name: "Greens".into(), why: "every day".into(), items }], ..Draft::default() }
    }

    /// A list from stores a, b, c and d, each with products 1 to 30.
    fn check(g: &Groceries, d: Draft) -> Result<(Vec<Group>, Vec<Store>), String> {
        let store = |slug: &str| ["a", "b", "c", "d"].contains(&slug).then(|| Store { slug: slug.into(), ..Store::default() });
        g.check(d, store, |_, id| id.parse::<u32>().is_ok_and(|n| n <= 30).then(|| pack(id)))
    }

    #[test]
    fn meals_are_off_until_turned_on_and_the_service_is_known() {
        let mut m = Meals::default();
        assert!(!m.enabled);
        assert_eq!((m.service.as_str(), service_name(&m.service)), ("wolt", "Wolt"));
        m.service = "nowhere".into();
        m.normalize();
        assert_eq!(m.service, "wolt");
        // A config of 0.7: what only restaurants needed is dropped, the lists come on Mondays and Thursdays.
        let old: Meals = serde_json::from_str(r#"{ "diet": "x", "max_km": 3.0, "times": [780, 1140], "lead_min": 30 }"#).unwrap();
        assert!(!old.enabled);
        assert_eq!((old.diet.as_str(), old.list_days, old.list_min), ("x", [true, false, false, true, false, false, false], 1080));
    }

    #[test]
    fn the_old_default_command_means_claude_code() {
        let mut m = Meals { agent: String::new(), agent_cmd: OLD_DEFAULT_AGENT.into(), ..Meals::default() };
        m.normalize();
        assert_eq!((m.agent.as_str(), m.agent_cmd.as_str()), ("claude", ""));
        let mut m = Meals { agent: "custom".into(), agent_cmd: "codex exec -".into(), ..Meals::default() };
        m.normalize();
        assert_eq!((m.agent.as_str(), m.agent_cmd.as_str()), ("custom", "codex exec -"));
    }

    #[test]
    fn a_key_is_for_a_service_the_app_knows() {
        let mut m = Meals { agent: "api".into(), provider: "nobody".into(), ..Meals::default() };
        m.normalize();
        assert_eq!((m.agent.as_str(), m.provider.as_str()), ("api", "anthropic"));
        m.provider = OWN_SERVICE.into();
        m.models = [("openai", "gpt"), ("other", "")].map(|(id, model)| (id.to_owned(), model.to_owned())).into();
        m.normalize();
        assert_eq!((m.provider.as_str(), m.models.into_iter().collect::<Vec<_>>()), ("other", vec![("openai".into(), "gpt".into())]));
    }

    #[test]
    fn known_and_near_stores_come_first_and_branches_last() {
        let v = |name: &str, km: f64, votes: i64| Venue { slug: String::new(), name: name.into(), km, eta: String::new(), closed: false, votes, tags: vec![], url: String::new(), currency: String::new(), image: String::new() };
        let all = [v("Albert Centre", 0.4, 100), v("Corner", 0.5, 3), v("albert West", 3.0, 200), v("Tesco", 1.0, 900)];
        assert_eq!(best_stores(&all).iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["Tesco", "Albert Centre", "Corner", "albert West"]);
        let many: Vec<Venue> = (0..70).map(|n| v(&format!("Shop{n}"), 1.0, n)).collect();
        assert_eq!(best_stores(&many).len(), 60);
    }

    #[test]
    fn a_list_is_due_when_the_study_day_closes() {
        let c = cfg();
        let (mon, sun) = (at("2026-12-14", 9 * 60), Some(date("2026-12-13")));
        let mut day = DayState::new(mon, &c);
        assert_eq!(due(&c, &day, mon, sun), None);
        // Never started: at its day end.
        assert_eq!(due(&c, &day, at("2026-12-14", 21 * 60 + 59), sun), None);
        assert_eq!(due(&c, &day, at("2026-12-14", 22 * 60), sun), Some(day.date));
        day.start_day(mon, &c).unwrap();
        day.completed_at = Some(at("2026-12-14", 16 * 60 + 45));
        let closed = at("2026-12-14", 16 * 60 + 45);
        assert_eq!(due(&c, &day, closed, sun), Some(day.date));
        // Once a day: made by hand or not.
        assert_eq!(due(&c, &day, closed, Some(day.date)), None);
        // Not before the first start has set where to begin.
        assert_eq!(due(&c, &day, closed, None), None);
        // Tuesday has none.
        assert_eq!(due(&c, &DayState::new(at("2026-12-15", 0), &c), at("2026-12-15", 23 * 60), Some(date("2026-12-14"))), None);
    }

    #[test]
    fn a_missed_list_comes_when_the_pc_is_on_again() {
        let c = cfg();
        let sat = at("2026-12-19", 9 * 60);
        let day = DayState::new(sat, &c);
        assert_eq!(due(&c, &day, sat, Some(date("2026-12-14"))), Some(date("2026-12-17")));
        assert_eq!(due(&c, &day, sat, Some(date("2026-12-17"))), None);
        assert_eq!(covers(&c, &day, sat), (date("2026-12-19"), date("2026-12-21")));
        // Not on a holiday.
        let off = Config { time_off: vec![TimeOff { from: date("2026-12-18"), to: date("2026-12-27") }], ..c };
        assert_eq!(due(&off, &day, sat, Some(date("2026-12-14"))), None);
    }

    #[test]
    fn days_without_study_have_their_own_time_and_time_off_has_no_lists() {
        let mut c = cfg();
        c.meals.list_days = [false, false, false, false, false, false, true];
        let (morning, sat) = (at("2026-12-20", 9 * 60), Some(date("2026-12-19")));
        let day = DayState::new(morning, &c);
        assert_eq!(due(&c, &day, at("2026-12-20", 18 * 60 - 1), sat), None);
        assert_eq!(due(&c, &day, at("2026-12-20", 18 * 60), sat), Some(day.date));
        c.time_off = vec![TimeOff { from: date("2026-12-20"), to: date("2026-12-27") }];
        assert_eq!(due(&c, &day, at("2026-12-20", 18 * 60), sat), None);
        assert_eq!(next_list_day(&c, day.date), Some(date("2027-01-03")));
    }

    #[test]
    fn turning_meals_on_never_starts_a_list_at_once() {
        let c = cfg();
        let morning = at("2026-12-14", 9 * 60);
        let day = DayState::new(morning, &c);
        let evening = at("2026-12-14", 23 * 60);
        assert_eq!(start_from(&c, &day, morning), date("2026-12-13"));
        assert_eq!(start_from(&c, &day, evening), day.date);
        assert_eq!(due(&c, &day, morning, Some(start_from(&c, &day, morning))), None);
        assert_eq!(due(&c, &day, evening, Some(start_from(&c, &day, evening))), None);
    }

    #[test]
    fn a_list_covers_the_days_until_the_next_one() {
        let mut c = cfg();
        let day = DayState::new(at("2026-12-14", 9 * 60), &c);
        assert_eq!(covers(&c, &day, at("2026-12-14", 16 * 60)), (date("2026-12-15"), date("2026-12-17")));
        assert_eq!(covers(&c, &day, at("2026-12-14", 10 * 60)), (date("2026-12-14"), date("2026-12-17")));
        // The study day of Monday, still open after midnight.
        assert_eq!(covers(&c, &day, at("2026-12-15", 30)), (date("2026-12-15"), date("2026-12-17")));
        c.meals.list_days = [true, false, false, false, false, false, false];
        assert_eq!(covers(&c, &day, at("2026-12-14", 10 * 60)).1, date("2026-12-20"));
        c.meals.list_days = [false; 7];
        assert_eq!(covers(&c, &day, at("2026-12-14", 16 * 60)), (date("2026-12-15"), date("2026-12-17")));
    }

    #[test]
    fn a_list_made_on_the_eve_is_the_list_of_that_day() {
        let c = cfg();
        let day = DayState::new(at("2026-12-13", 9 * 60), &c);
        let (morning, evening) = (at("2026-12-13", 10 * 60), at("2026-12-13", 20 * 60));
        assert_eq!((covers(&c, &day, morning), list_day(&c, &day, morning)), ((date("2026-12-13"), date("2026-12-14")), day.date));
        assert_eq!((covers(&c, &day, evening), list_day(&c, &day, evening)), ((date("2026-12-14"), date("2026-12-17")), date("2026-12-14")));
        // Monday's own list doesn't come after it, and the screen says when the next one does.
        let mut g = Groceries::default();
        g.put(list(&["Kale"]), Some(list_day(&c, &day, evening)));
        let monday = DayState::new(at("2026-12-14", 9 * 60), &c);
        assert_eq!(due(&c, &monday, at("2026-12-14", 23 * 60), g.done), None);
        assert!(lines(&c, &day, &g).note.contains("чт 17 дек"), "{}", lines(&c, &day, &g).note);
        // With a list every day, tomorrow's still comes.
        let every = Config { meals: Meals { list_days: [true; 7], ..Meals::default() }, ..c };
        assert_eq!(list_day(&every, &day, evening), day.date);
    }

    #[test]
    fn a_new_list_remembers_the_old_ones() {
        let mut g = Groceries::default();
        g.put(list(&["Kale", "Oats"]), Some(date("2026-12-14")));
        assert!(g.list.as_ref().unwrap().items().all(|i| !i.new), "nothing to compare the first list to");
        g.mark("oats", Mark::Have, true).unwrap();
        g.put(list_to("2026-12-21", &["kale", "Raspberries"]), Some(date("2026-12-17")));
        let l = g.list.clone().unwrap();
        assert_eq!(l.items().map(|i| i.new).collect::<Vec<_>>(), [false, true]);
        assert_eq!((l.skipped, g.have.len(), g.done), (vec!["oats".to_string()], 0, Some(date("2026-12-17"))));
        // New again once it was on none of the last three.
        for (day, new) in [("2026-12-24", false), ("2026-12-28", false), ("2026-12-31", true)] {
            g.put(list_to(day, &["Eggs"]), Some(date("2026-12-16")));
            let mut next = g.clone();
            next.put(list_to("2027-01-04", &["Kale", "Eggs"]), Some(date("2026-12-16")));
            assert_eq!(next.list.unwrap().items().map(|i| i.new).collect::<Vec<_>>(), [new, false], "{day}");
        }
        assert_eq!(g.done, Some(date("2026-12-17")), "never goes back");
        for day in 1..10 {
            g.put(list_to(&format!("2027-02-0{day}"), &["Eggs"]), Some(date("2026-12-17")));
        }
        assert_eq!(g.past.len(), KEEP_PAST);
    }

    #[test]
    fn another_try_is_a_new_list_and_a_change_is_not() {
        let mut g = Groceries { have: vec!["Olive oil".into()], pins: vec!["Blueberries".into(), "Oats".into()], failed: Some(Failed::default()), ..Groceries::default() };
        g.put(list_to("2026-12-14", &["Kale"]), Some(date("2026-12-10")));
        g.put(list(&["Kale", "Eggs"]), Some(date("2026-12-14")));
        assert_eq!((g.failed.is_none(), g.missing()), (true, vec!["Blueberries".to_string(), "Oats".into()]));
        g.mark("Oats", Mark::Have, true).unwrap();
        assert_eq!(g.at_home(date("2026-12-17")), ["Oats"], "olive oil was skipped by the list before");
        // Another try for the same days: its Eggs were on the first one, its Oats are still at home.
        g.put(list(&["Eggs", "Tofu", "Blueberries"]), Some(date("2026-12-14")));
        let l = g.list.clone().unwrap();
        assert_eq!((g.past.len(), g.past[0].foods.len(), &l.skipped), (2, 2, &vec!["Oats".to_string()]));
        assert_eq!(l.items().map(|i| i.new).collect::<Vec<_>>(), [false, true, true]);
        assert!(g.missing().is_empty(), "Oats are at home");
        assert_eq!(g.at_home(date("2026-12-17")), ["Oats"], "for a third try too");

        // A change keeps the store to try, what is marked and what later lists know.
        g.mark("Tofu", Mark::Have, true).unwrap();
        g.list.as_mut().unwrap().stores[0].slug = "b".into();
        let d = Draft { store_to_try: Some("b".into()), ..draft(&[("Tofu", "a", "1"), ("Tempeh", "b", "3")]) };
        let e = check(&g, d.clone()).unwrap_err();
        assert!(e.contains("Tofu") && e.contains("store_to_try"), "{e}");
        assert!(check(&g, Draft { change: true, ..d }).is_ok());
        let before = g.clone();
        g.put(list(&["Tofu", "Oats"]), None);
        assert_eq!((&g.past, &g.have, g.done), (&before.past, &before.have, before.done));
        let l = g.list.unwrap();
        assert_eq!((l.items().map(|i| i.new).collect::<Vec<_>>(), l.skipped.len()), (vec![true, true], 0), "the user has no Oats after all");
    }

    #[test]
    fn marks_end_each_other() {
        let mut g = Groceries::default();
        g.put(list(&["Kale", "Свёкла"]), Some(date("2026-12-14")));
        g.mark("Kale", Mark::Pin, true).unwrap();
        g.mark("Свекла", Mark::Never, true).unwrap();
        assert_eq!(g.shown().unwrap().items().map(|i| i.name.as_str()).collect::<Vec<_>>(), ["Kale"]);
        g.mark("kale", Mark::Never, true).unwrap();
        assert!(g.pins.is_empty() && g.shown().unwrap().stores.is_empty());
        g.mark("Kale", Mark::Never, false).unwrap();
        g.mark("Свёкла", Mark::Pin, true).unwrap();
        assert_eq!((g.never.len(), g.shown().unwrap().items().count()), (0, 2));
        for n in ["b", "c", "d", "e"] {
            g.mark(n, Mark::Pin, true).unwrap();
        }
        assert!(g.mark("f", Mark::Pin, true).is_err());
        assert!(g.mark("свекла", Mark::Pin, true).is_ok(), "marked already");
    }

    #[test]
    fn another_product_goes_round() {
        let mut g = Groceries::default();
        g.put(list(&["Kale"]), Some(date("2026-12-14")));
        let titles: Vec<String> = (0..3).map(|_| g.another("kale").unwrap()).collect();
        assert_eq!(titles, ["second", "third", "Kale"]);
        assert!(g.another("Oats").is_err());
    }

    #[test]
    fn the_agents_list_is_checked_as_a_whole() {
        let g = Groceries { never: vec!["Sardines".into()], have: vec!["Olive oil".into()], ..Groceries::default() };
        let mut d = draft(&[("Tempeh", "b", "2"), ("Kale", "a", "1"), ("Oats", "a", "3")]);
        d.groups[0].items[1].others = ["1", "9", "9", "gone", "10", "11", "12"].map(String::from).to_vec();
        d.groups[0].items[1].in_season = true;
        d.groups[0].items[1].why = " Vitamin K\n for memory ".into();
        d.store_to_try = Some("b".into());
        let (groups, stores) = check(&g, d).unwrap();
        assert_eq!(groups, [Group { name: "Greens".into(), why: "every day".into() }]);
        assert_eq!(stores.iter().map(|s| (s.slug.as_str(), s.to_try, s.items.len())).collect::<Vec<_>>(), [("a", false, 2), ("b", true, 1)]);
        let kale = &stores[0].items[0];
        assert_eq!((kale.amount, kale.season, kale.others.iter().map(|p| p.id.as_str()).collect::<Vec<_>>()), (1, true, vec!["9", "10", "11"]));
        // A food the agent gave no reason for has the one of its group.
        let saved = GroceryList { groups: groups.clone(), ..GroceryList::default() };
        assert_eq!([kale, &stores[0].items[1]].map(|i| saved.why(i)), ["Vitamin K for memory", "every day"]);
        assert!(check(&g, draft(&[("Oats", "a", "3"), ("Oatmeal", "a", "3")])).is_err(), "one product under two names");

        // Every problem at once.
        let e = check(&g, draft(&[("Kale", "a", "1"), ("kale", "a", "2"), ("Sardines", "a", "3"), ("Olive oil", "a", "4"), ("Oats", "nowhere", "5"), ("Rice", "a", "99")])).unwrap_err();
        for name in ["Kale", "Sardines", "Olive oil", "nowhere", "99"] {
            assert!(e.contains(name), "{name}: {e}");
        }
        assert!(check(&g, draft(&[])).is_err());
        let names: Vec<String> = (0..=MAX_ITEMS).map(|n| format!("food {n}")).collect();
        assert!(check(&g, draft(&names.iter().map(|n| (n.as_str(), "a", "1")).collect::<Vec<_>>())).unwrap_err().contains("Продуктов: 47"), "too long");
        // What the agent says of a store; one it says nothing of is an everyday one.
        let kinds = vec![DraftStore { slug: "b".into(), kind: "  fish\n shop ".into(), special: true }, DraftStore { slug: "gone".into(), ..DraftStore::default() }];
        let (_, stores) = check(&g, Draft { stores: kinds, ..draft(&[("Kale", "a", "1"), ("Eggs", "a", "2"), ("Herring", "b", "3")]) }).unwrap();
        assert_eq!(stores.iter().map(|s| (s.kind.as_str(), s.special)).collect::<Vec<_>>(), [("", false), ("Fish shop", true)]);
        // A store to try needs products and must not be on a recent list.
        let to_try = |g: &Groceries, slug: &str| check(g, Draft { store_to_try: Some(slug.into()), ..draft(&[("Kale", "a", "1"), ("Tempeh", "b", "3")]) });
        assert!(to_try(&g, "b").is_ok() && to_try(&g, "c").is_err());
        let mut g = Groceries::default();
        assert!(check(&g, Draft { store_to_try: Some("a".into()), ..draft(&[("Kale", "a", "1")]) }).unwrap().1.iter().all(|s| !s.to_try), "the only store is the main one");
        g.put(list(&["Eggs"]), Some(date("2026-12-14")));
        g.list.as_mut().unwrap().stores[0].slug = "b".into();
        assert!(to_try(&g, "b").is_err());
    }

    #[test]
    fn what_the_agent_says_the_diet_rules_out_isnt_on_the_list() {
        let g = Groceries { pins: vec!["Eggs".into()], ..Groceries::default() };
        let excluded = vec![
            Excluded { diet_says: "зелень отдельно не нужна".into(), foods: vec!["kale".into(), "spinach".into()], ..Excluded::default() },
            Excluded { foods: ["egg", "eggs", "white bread", "lamb", "мёд", ""].map(String::from).to_vec(), ..Excluded::default() },
        ];
        let with = |name: &str| check(&g, Draft { excluded: excluded.clone(), ..draft(&[("Tofu", "a", "1"), (name, "a", "2")]) });
        assert!(with("Baby Spinach").unwrap_err().contains("«Baby Spinach» не подходит диете: «зелень отдельно не нужна»") && with("White bread").is_err() && with("Мед").is_err());
        // What the user keeps on every list is their own exception.
        assert!(with("Eggplant").is_ok() && with("Lamb’s lettuce").is_ok() && with("Lamb's lettuce").is_ok() && with("Rye bread").is_ok() && with("Eggs").is_ok());
    }

    #[test]
    fn what_the_diet_rules_out_isnt_offered_as_another_product_either() {
        let g = Groceries { pins: vec!["Ham".into()], ..Groceries::default() };
        let excluded = vec![Excluded { diet_says: "no fried food, no meat".into(), foods: vec!["fried tempeh".into(), "ham".into()], in_stores: vec!["smažený".into(), "šunkou".into()] }];
        let store = |slug: &str| Some(Store { slug: slug.into(), ..Store::default() });
        let item = |name: &str, id: &str, others: &[&str]| DraftItem { name: name.into(), store: "a".into(), id: id.into(), others: others.iter().map(|o| o.to_string()).collect(), ..DraftItem::default() };
        // What the stores call the products is their id here.
        let titles = |item: DraftItem| {
            let groups = vec![DraftGroup { name: "Protein".into(), items: vec![item], ..DraftGroup::default() }];
            let (_, stores) = g.check(Draft { excluded: excluded.clone(), groups, ..Draft::default() }, store, |_, id| Some(pack(id)))?;
            Ok::<_, String>(stores[0].items[0].others.iter().map(|o| o.title.clone()).collect::<Vec<_>>())
        };
        // In the user's language and in the store's. One that is left out takes nobody's place.
        let others = ["Tempeh smažený BIO 210 g", "Fried tempeh 200 g", "Hummus se šunkou", "Tempeh uzený 200 g", "Tempeh natural", "Tempeh Asia"];
        assert_eq!(titles(item("Tempeh", "Tempeh 200 g", &others)).unwrap(), ["Tempeh uzený 200 g", "Tempeh natural", "Tempeh Asia"]);
        // The name the agent gave doesn't hide what the product is.
        assert!(titles(item("Pea soup", "Pea soup with ham 400 g", &[])).unwrap_err().contains("«Pea soup with ham 400 g» не подходит диете: «no fried food, no meat»"));
        // What the user keeps on every list is their own exception.
        assert_eq!(titles(item("Ham", "Smoked ham 100 g", &["Prague ham"])).unwrap(), ["Prague ham"]);
    }

    #[test]
    fn a_good_list_is_from_enough_stores_and_the_main_one_has_every_group() {
        // How many greens and how much fish each store has, the main one first.
        let list = |stores: &[(usize, usize)]| {
            let items = |group: &str, n: usize| vec![Item { group: group.into(), ..Item::default() }; n];
            let store = |(greens, fish): &(usize, usize)| Store { slug: "a".into(), items: [items("Зелень", *greens), items("Рыба", *fish)].concat(), ..Store::default() };
            let groups = ["Зелень", "Рыба"].map(|name| Group { name: name.into(), ..Group::default() }).to_vec();
            GroceryList { groups, stores: stores.iter().map(store).collect(), ..GroceryList::default() }
        };
        // Two products aren't worth an order.
        let three = list(&[(3, 1), (3, 0), (0, 3), (1, 1)]);
        assert_eq!(three.lacks(3), [""; 0], "where only three deliver");
        assert!(three.lacks(40).concat().contains("не меньше 3 продуктов: 3, а нужно не меньше 10"));
        let no_fish = list(&[(4, 0), (0, 3), (3, 0)]);
        assert!(no_fish.lacks(3).concat().contains("a, нет ничего из групп: Рыба"));
        assert!(three.covers_diet() && !no_fish.covers_diet() && !GroceryList::default().covers_diet());
    }

    #[test]
    fn special_shops_come_after_the_main_store_and_the_soonest_first() {
        let store = |slug: &str, products: usize, eta: &str, special: bool| Store { slug: slug.into(), eta: eta.into(), special, km: 1.0, items: vec![Item::default(); products], ..Store::default() };
        let slugs = |stores: &[Store]| stores.iter().map(|s| s.slug.clone()).collect::<Vec<_>>().join(" ");
        let mut stores = vec![
            store("penny", 3, "45-55", false),
            store("minimarket", 3, "15-25", false),
            Store { to_try: true, ..store("fish", 9, "40-50", true) },
            store("silent", 3, "", false),
            store("billa", 8, "85-95", false),
            store("korean", 3, "20-30", true),
            Store { km: 0.4, ..store("near", 3, "45-55", false) },
        ];
        sort(&mut stores);
        assert_eq!(slugs(&stores), "billa korean fish minimarket near penny silent");

        // Hours later: other times, one is closed and one is gone. The main store stays on top,
        // however many of its products the user has refused.
        let mut list = GroceryList { stores, ..GroceryList::default() };
        list.stores[0].items.truncate(1);
        let venue = |slug: &str, eta: &str, closed: bool| Venue { slug: slug.into(), name: String::new(), km: 2.0, eta: eta.into(), closed, votes: 0, tags: vec![], url: String::new(), currency: String::new(), image: String::new() };
        list.refresh(&[venue("billa", "30-40", true), venue("korean", "60-70", false), venue("fish", "25-35", false), venue("minimarket", "15-25", true), venue("near", "50-60", false), venue("silent", "35-45", false)]);
        assert_eq!(slugs(&list.stores), "billa fish korean silent near minimarket penny");
        assert_eq!(list.stores.iter().filter(|s| s.closed).count(), 3);
        assert_eq!((list.stores[1].eta.as_str(), list.stores[1].km), ("25-35", 2.0));
    }

    #[test]
    fn labels() {
        assert_eq!(days_label(date("2026-12-15"), date("2026-12-17")), "вт 15 – чт 17 дек");
        assert_eq!(days_label(date("2026-12-30"), date("2027-01-01")), "ср 30 дек – пт 1 янв");
        assert_eq!(days_label(date("2026-12-17"), date("2026-12-17")), "чт 17 дек");
        let c = cfg();
        let day = DayState::new(at("2026-12-14", 9 * 60), &c);
        let mut g = Groceries { done: Some(date("2026-12-13")), ..Groceries::default() };
        assert!(lines(&c, &day, &g).note.contains("пн 14 дек, когда закроется"));
        // A day without study has a time of its own; without an address none comes.
        let sundays = Config { meals: Meals { list_days: [false, false, false, false, false, false, true], ..c.meals.clone() }, ..c.clone() };
        assert!(lines(&sundays, &DayState::new(at("2026-12-13", 9 * 60), &c), &Groceries::default()).note.contains("вс 13 дек в 18:00"));
        assert!(lines(&Config { meals: Meals::default(), ..c.clone() }, &day, &g).note.contains("адрес доставки"));
        g.put(list_to("2026-12-14", &["a", "b", "c", "d", "e", "f"]), Some(date("2026-12-14")));
        g.put(list(&["1", "2", "3", "4", "5", "6"]), Some(date("2026-12-14")));
        let l = lines(&c, &day, &g);
        assert_eq!(l.new, "Новое: 1, 2, 3, 4 +2");
        assert_eq!(news(&g, &l), l.new);
        assert_eq!(news(&g, &Lines::default()), "1, 2, 3, 4 +2");
        assert!(l.title.contains("вт 15 – чт 17 дек"));
        assert!(l.note.contains("пн 14 дек, 16:47") && l.note.contains("чт 17 дек"), "{}", l.note);
    }

    #[test]
    fn what_claude_code_ends_with_is_said_in_words() {
        let raw = r#"API Error 404 {"type":"error","error":{"type":"not_found_error","message":"model: claude-sonnet-4-5-20250929"}}"#;
        assert_eq!(agent_gave_up(raw), "Модель Claude больше недоступна. Обновите Claude Code и попробуйте ещё раз.");
        assert_ne!(agent_gave_up("stopped"), agent_gave_up(raw));
        assert!(agent_gave_up("error: unknown option '--tools'").contains("claude update"));
        assert!(agent_gave_up("Not logged in · Please run /login").contains("API-ключ"));
    }

    #[test]
    fn the_diet_alone_says_what_to_buy() {
        let p = agent_prompt(date("2026-12-14"), (date("2026-12-15"), date("2026-12-17")), "en");
        assert!(!p.contains("leafy greens") && !p.contains("eggs"), "{p}");
        assert!(p.contains("excludes or limits wins over what it recommends"));
        assert!(p.contains("from 2026-12-15 to 2026-12-17 (3 days") && p.contains("the code \"en\""), "{p}");
        assert!(p.contains("at least 10 stores") && p.contains("never fewer than 3"), "{p}");
        assert!(!p.contains("restaurant") && !p.contains("  "), "{p}");
    }

    #[test]
    fn the_iphone_gets_the_whole_list_and_a_push_what_fits() {
        let c = cfg();
        let day = DayState::new(at("2026-12-14", 9 * 60), &c);
        let mut g = Groceries::default();
        // No list yet: when it comes, and why there was none.
        g.failed = Some(Failed { at: at("2026-12-10", 18 * 60 + 40), text: "нет интернета".into(), details: "raw".into() });
        let v = for_phone(&g, &lines(&c, &day, &g));
        assert_eq!((&v["venues"], &v["title"], &v["failed_text"]), (&json!([]), &json!(""), &json!("нет интернета")));
        assert!(v["failed"].as_str().unwrap().ends_with("чт 10 дек, 18:40") && !v.to_string().contains("raw"), "{v}");

        let names: Vec<String> = (0..15).map(|n| format!("Продукт {n}")).collect();
        g.put(list(&names.iter().map(String::as_str).collect::<Vec<_>>()), Some(day.date));
        for i in g.list.as_mut().unwrap().stores[0].items.iter_mut() {
            i.pack.title = "Kadeřávek čerstvý 200 g".into();
            i.pack.image = format!("https://imageproxy.wolt.com/assets/{}?w=160", "x".repeat(24));
        }
        g.mark("Продукт 0", Mark::Pin, true).unwrap();
        g.mark("Продукт 0", Mark::Have, true).unwrap();
        let v = for_phone(&g, &lines(&c, &day, &g));
        let dish = &v["venues"][0]["dishes"][0];
        assert_eq!((&dish["pin"], &dish["have"], dish.get("season")), (&json!(true), &json!(true), None));
        // The web app from before the shopping list shows these.
        assert_eq!((&v["venues"][0]["store"], &dish["why"], &v["meal"]), (&json!(true), &json!("×1 · Kadeřávek čerstvý 200 g"), &v["title"]));

        let out = push_payload("body", v.clone());
        assert!(out.len() <= MAX_PLAINTEXT, "{}", out.len());
        let push: Value = serde_json::from_str(&out).unwrap();
        assert!(push["title"].as_str().unwrap().contains("чт 17 дек") && push["list"]["at"] == at("2026-12-14", 16 * 60) + 47 * MIN);
        let dishes = push["list"]["venues"][0]["dishes"].as_array().unwrap();
        assert_eq!((dishes.len(), &dishes[14]["title"]), (15, &json!("Kadeřávek čerstvý 200 g")));

        // A list from ten stores still comes with its foods, amounts and kinds of shops; where that
        // is short enough, with links to the stores too.
        let l = g.list.as_mut().unwrap();
        let (mut store, mut item) = (l.stores[0].clone(), l.stores[0].items[0].clone());
        (store.name, store.url, store.eta) = ("Wolt Market Holešovice".into(), format!("https://wolt.com/en/cze/prague/venue/{}", "x".repeat(24)), "40-50".into());
        (store.kind, store.special) = ("Супермаркет".into(), true);
        let mut push_of = |name: &str| {
            item.name = name.into();
            store.items = vec![item.clone(); 4];
            store.items[3].amount = 2;
            g.list.as_mut().unwrap().stores = vec![store.clone(); MIN_STORES];
            let out = push_payload("body", for_phone(&g, &lines(&c, &day, &g)));
            assert!(out.len() <= MAX_PLAINTEXT, "{}", out.len());
            serde_json::from_str::<Value>(&out).unwrap()["list"]["venues"][9].clone()
        };
        let venue = push_of("Чечевица");
        assert_eq!((&venue["dishes"][3]["name"], &venue["dishes"][3]["amount"], venue["dishes"][0].get("amount")), (&json!("Чечевица"), &json!(2), None));
        assert!(venue["url"].is_string() && venue["kind"] == json!("Супермаркет") && venue["special"] == json!(true), "{venue}");
        let venue = push_of("Брюссельская капуста");
        assert_eq!((venue["dishes"].as_array().unwrap().len(), venue.get("url"), &venue["name"]), (4, None, &json!("Wolt Market Holešovice")));

        for i in g.list.as_mut().unwrap().stores.iter_mut().flat_map(|s| &mut s.items) {
            i.name = "Название продукта".repeat(12);
        }
        let push: Value = serde_json::from_str(&push_payload("body", for_phone(&g, &lines(&c, &day, &g)))).unwrap();
        assert_eq!((push.get("list"), &push["title"], &push["tag"]), (None, &v["title"], &json!("meals")), "never a part of a list");
    }
}
