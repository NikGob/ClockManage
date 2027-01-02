//! Persistent user configuration (config.json).

use std::collections::BTreeMap;

use chrono::{Datelike, NaiveDate};
use serde::{Deserialize, Serialize};

use crate::day::PlanBlock;
use crate::geo::{Address, Point, Town};
use crate::i18n::{tr, LangPref};
use crate::tr;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Timing {
    /// Length of one work segment inside a block.
    pub work_segment_min: u32,
    /// Break between segments of one block.
    pub short_break_min: u32,
    /// Break between two blocks.
    pub between_blocks_min: u32,
    /// Lunch with timer.
    pub lunch_min: u32,
}

impl Default for Timing {
    fn default() -> Self {
        Self { work_segment_min: 45, short_break_min: 10, between_blocks_min: 20, lunch_min: 45 }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct BlockList {
    /// Domains (`x.com`) or domain + path (`youtube.com/shorts`).
    pub sites: Vec<String>,
    /// Executable names (`Telegram.exe`).
    pub apps: Vec<String>,
}

/// Default blocked sites for a fresh config and "Reset to defaults".
pub const DEFAULT_SITES: [&str; 11] = [
    "web.telegram.org",
    "x.com",
    "twitter.com",
    "twitch.tv",
    "discord.com",
    "discordapp.com",
    "discord.gg",
    "youtube.com/shorts",
    "2ch.su",
    "2ch.org",
    "2ch.life",
];

impl BlockList {
    pub fn default_sites() -> Vec<String> {
        DEFAULT_SITES.iter().map(|s| (*s).to_string()).collect()
    }

    /// Whether `sites` holds the exact default set of sites (case-insensitive, any order).
    pub fn sites_are_default(&self) -> bool {
        self.sites.iter().all(|s| DEFAULT_SITES.iter().any(|d| d.eq_ignore_ascii_case(s)))
            && DEFAULT_SITES.iter().all(|d| self.sites.iter().any(|s| s.eq_ignore_ascii_case(d)))
    }

    /// Whether `sites` contains any site outside [`DEFAULT_SITES`].
    pub fn has_custom_sites(&self) -> bool {
        self.sites.iter().any(|s| !DEFAULT_SITES.iter().any(|d| d.eq_ignore_ascii_case(s)))
    }

    /// Whether resetting `sites` to [`DEFAULT_SITES`] changes the list and is allowed under `locked`.
    pub fn can_reset_sites(&self, locked: bool) -> bool {
        !self.sites_are_default() && !(locked && self.has_custom_sites())
    }
}

impl Default for BlockList {
    fn default() -> Self {
        Self {
            sites: Self::default_sites(),
            apps: ["Telegram.exe", "AyuGram.exe", "Discord.exe", "DiscordPTB.exe", "DiscordCanary.exe"]
                .iter()
                .map(|s| s.to_string())
                .collect(),
        }
    }
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ThemeMode {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum SchemeVariant {
    /// Seed colour kept as is — strongest accent.
    Fidelity,
    /// Calm tonal spot.
    TonalSpot,
    /// Maximum colourfulness.
    Vibrant,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Appearance {
    pub seed: String,
    pub mode: ThemeMode,
    pub variant: SchemeVariant,
    /// Mini timer in inverse colours: a dark pill on a light theme and vice versa.
    pub mini_contrast: bool,
}

impl Default for Appearance {
    fn default() -> Self {
        Self { seed: "#2E7D32".into(), mode: ThemeMode::System, variant: SchemeVariant::Fidelity, mini_contrast: false }
    }
}

/// Kind of day. Ordered by strictness: during the lock a day may only move up this order.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
#[serde(rename_all = "snake_case")]
pub enum DayKind {
    Off,
    Light,
    #[default]
    Full,
}

impl DayKind {
    pub const ALL: [DayKind; 3] = [DayKind::Full, DayKind::Light, DayKind::Off];

    /// "full" | "light" | "off" — the same names as in config.json.
    pub fn key(self) -> &'static str {
        match self {
            DayKind::Full => "full",
            DayKind::Light => "light",
            DayKind::Off => "off",
        }
    }

    pub fn from_key(s: &str) -> Option<DayKind> {
        DayKind::ALL.into_iter().find(|k| k.key() == s.trim())
    }

    pub fn label(self) -> &'static str {
        match self {
            DayKind::Full => tr("config_full"),
            DayKind::Light => tr("config_light"),
            DayKind::Off => tr("config_day_off"),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct DayProfile {
    /// Plan a new day of this kind starts with.
    pub plan: Vec<PlanBlock>,
    /// "Начать день" turns on blocking.
    pub block: bool,
    /// "Автоблокировка с …": the block list goes on at `autolock_min` when the day has not
    /// started by then, and holds until "Начать день". Configs from before 0.5.1 have none: on at
    /// 13:00. Never on a day off.
    pub autolock: bool,
    /// Minutes after midnight.
    pub autolock_min: u32,
    /// A later autolock (or none), typed in with the emergency phrase: it takes the place of
    /// `autolock` / `autolock_min` when a day of `from` or later begins. Set only by
    /// `DayState::autolock_later`, never by a settings save.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autolock_next: Option<AutoLockNext>,
}

impl Default for DayProfile {
    fn default() -> Self {
        Self { plan: vec![], block: false, autolock: true, autolock_min: DEFAULT_AUTOLOCK_MIN, autolock_next: None }
    }
}

/// "Автоблокировка с 13:00" unless the profile says otherwise.
pub const DEFAULT_AUTOLOCK_MIN: u32 = 13 * 60;

/// The autolock a profile takes from the day `from` on.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
pub struct AutoLockNext {
    pub from: NaiveDate,
    /// Minutes after midnight; `None`: off.
    pub min: Option<u32>,
}

/// An autolock at `new` lets the day go longer unlocked than one at `old` (`None`: off). That
/// takes the emergency phrase and waits for the next day; an earlier one applies at once.
pub fn autolock_is_later(old: Option<u32>, new: Option<u32>) -> bool {
    match (old, new) {
        (None, _) => false,
        (Some(_), None) => true,
        (Some(a), Some(b)) => b > a,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Profiles {
    pub full: DayProfile,
    pub light: DayProfile,
    pub off: DayProfile,
}

impl Default for Profiles {
    fn default() -> Self {
        Self {
            full: DayProfile {
                plan: vec![
                    PlanBlock::new(tr("config_math"), 90),
                    PlanBlock::new(tr("config_languages"), 90),
                    PlanBlock::new(tr("config_project"), 150),
                ],
                block: true,
                ..Default::default()
            },
            light: DayProfile {
                plan: vec![PlanBlock::new(tr("config_math"), 60), PlanBlock::new(tr("config_languages"), 60)],
                block: true,
                ..Default::default()
            },
            off: DayProfile { autolock: false, ..Default::default() },
        }
    }
}

impl Profiles {
    pub fn get(&self, k: DayKind) -> &DayProfile {
        match k {
            DayKind::Full => &self.full,
            DayKind::Light => &self.light,
            DayKind::Off => &self.off,
        }
    }

    pub fn get_mut(&mut self, k: DayKind) -> &mut DayProfile {
        match k {
            DayKind::Full => &mut self.full,
            DayKind::Light => &mut self.light,
            DayKind::Off => &mut self.off,
        }
    }
}

/// A non-study stretch with its own countdown: lunch, a nap, a walk…
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct SegmentType {
    pub name: String,
    pub minutes: u32,
    /// The end is a loud alarm that rings until "Встал" (a nap). No 5-minute warning.
    pub alarm: bool,
    /// Blocked sites/apps open while it runs (until its end), once a day: a second one of the
    /// same type that day keeps the lock. Such a type has no alarm and no getting ready.
    pub open_access: bool,
    /// Time to get ready before the countdown (coffee, getting to bed): the segment waits for
    /// "Лёг", only reminds when this is up. 0 = the countdown starts at once. Configs from
    /// before 0.4.7 have none: an alarm segment (a nap) gets [`DEFAULT_PREP_MIN`].
    pub prep_min: Option<u32>,
    /// The longest it may run: picked at the start or stretched with "+10" up to here (a type
    /// with access opens everything for its starting length, up to here; "+10" keeps the lock).
    /// Configs from before 0.7 have none: see [`SegmentType::max`].
    pub max_min: Option<u32>,
}

impl SegmentType {
    pub fn prep(&self) -> u32 {
        self.prep_min.unwrap_or(if self.alarm { DEFAULT_PREP_MIN } else { 0 })
    }

    /// The longest it may run; without a limit set, up to [`MAX_SEGMENT_MIN`]. A type with
    /// access opens everything for the length it started with (up to here); "+10" runs locked.
    pub fn max(&self) -> u32 {
        self.max_min.unwrap_or(MAX_SEGMENT_MIN).clamp(self.minutes, MAX_SEGMENT_MIN)
    }
}

impl Default for SegmentType {
    fn default() -> Self {
        Self { name: tr("config_segment").into(), minutes: 15, alarm: false, open_access: false, prep_min: None, max_min: None }
    }
}

pub fn default_segments(lunch_min: u32) -> Vec<SegmentType> {
    vec![
        SegmentType { name: tr("config_lunch").into(), minutes: lunch_min, open_access: true, max_min: Some(lunch_min.saturating_add(20).min(MAX_SEGMENT_MIN)), ..Default::default() },
        SegmentType { name: tr("config_nap").into(), minutes: 20, alarm: true, prep_min: Some(DEFAULT_PREP_MIN), max_min: Some(30), ..Default::default() },
        SegmentType { name: tr("config_walk").into(), minutes: 30, max_min: Some(90), ..Default::default() },
    ]
}

pub const MAX_SEGMENT_MIN: u32 = 240;
/// The shortest segment, and the step of its "−" / "+" when it is picked or runs.
pub const SEGMENT_STEP_MIN: u32 = 5;
/// Preparation before a nap unless the type says otherwise.
pub const DEFAULT_PREP_MIN: u32 = 10;
pub const MAX_PREP_MIN: u32 = 60;

/// Weekday keys, Monday..Sunday (the order of `Config::week`).
pub const WEEKDAYS: [&str; 7] = ["mon", "tue", "wed", "thu", "fri", "sat", "sun"];

/// How many days ahead a plan may be set for one date.
pub const MAX_PLAN_AHEAD_DAYS: i64 = 60;

/// How many stretches of time off the config keeps (the oldest go first).
pub const MAX_TIME_OFF: usize = 52;
/// The longest stretch of time off, days.
pub const MAX_TIME_OFF_DAYS: i64 = 366;

/// A rest from study, `from` through `to` (both days included): every day of it is a day off
/// with no plan, no lock and no autolock.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord)]
pub struct TimeOff {
    pub from: NaiveDate,
    pub to: NaiveDate,
}

impl TimeOff {
    pub fn contains(&self, date: NaiveDate) -> bool {
        self.from <= date && date <= self.to
    }
}

/// A phone paired over the local network.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Default)]
#[serde(default)]
pub struct PhoneDevice {
    pub id: String,
    pub name: String,
    /// Bearer token the phone sends with every request.
    pub token: String,
    pub paired_at: i64,
}

/// Phone sync over Wi-Fi: the PC serves the timer to the Android app in the same network.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Phone {
    pub enabled: bool,
    /// TCP port of the phone API (the discovery reply tells it to the phone).
    pub port: u16,
    /// Android package names blocked on the phone during the lock (sites come from `blocklist`).
    pub apps: Vec<String>,
    pub devices: Vec<PhoneDevice>,
}

pub const PHONE_PORT: u16 = 47811;
/// UDP port the PC answers discovery broadcasts on.
pub const PHONE_DISCOVERY_PORT: u16 = 47810;
/// Port of the local MCP server until the user picks another: the first start takes it, or the
/// next free one when it is held (ClockManage of another Windows account). It never changes by
/// itself after that: MCP clients keep the address.
pub const MCP_PORT: u16 = 47812;
/// MCP ports the user can pick. From 49152 on Windows hands out ports to outgoing connections,
/// and Hyper-V / WSL / Docker reserve blocks there at every boot: a reserved port never frees up.
pub const MCP_PORTS: std::ops::RangeInclusive<u16> = 1024..=49_151;

impl Default for Phone {
    fn default() -> Self {
        Self {
            enabled: false,
            port: PHONE_PORT,
            apps: [
                "org.telegram.messenger",
                "com.discord",
                "com.twitter.android",
                "tv.twitch.android.app",
            ]
            .iter()
            .map(|s| s.to_string())
            .collect(),
            devices: vec![],
        }
    }
}

/// A default text still untouched in another language: the same default in the current one.
fn default_in_other_lang(text: &str, keys: &[&'static str]) -> Option<&'static str> {
    let now = crate::i18n::get();
    keys.iter().find_map(|&key| {
        let other = crate::i18n::langs().any(|l| l != now && crate::i18n::tr_in(l, key) == text);
        let ours = crate::i18n::tr_in(now, key);
        (other && ours != text).then_some(ours)
    })
}

/// Rename the untouched defaults among `names` into the current language, unless the new name
/// is taken already (two segment types or blocks with one name would merge).
fn follow_lang_names<'a>(names: impl Iterator<Item = &'a mut String>, keys: &[&'static str]) -> bool {
    let mut names: Vec<&mut String> = names.collect();
    let mut changed = false;
    for i in 0..names.len() {
        let Some(to) = default_in_other_lang(names[i], keys) else { continue };
        if !names.iter().any(|n| n.to_lowercase() == to.to_lowercase()) {
            *names[i] = to.into();
            changed = true;
        }
    }
    changed
}

impl Config {
    /// The defaults (plan names, segment types, the emergency phrase, the diet, the gym) are
    /// written in the language of the first run. While the user hasn't changed them they follow
    /// the interface language: a later language switch, or a config from an older version, doesn't
    /// leave them in another language. Returns whether anything changed.
    pub fn follow_lang(&mut self) -> bool {
        const BLOCKS: [&str; 3] = ["config_math", "config_languages", "config_project"];
        const SEGMENTS: [&str; 3] = ["config_lunch", "config_nap", "config_walk"];
        let mut changed = false;
        for k in [DayKind::Full, DayKind::Light, DayKind::Off] {
            changed |= follow_lang_names(self.profiles.get_mut(k).plan.iter_mut().map(|b| &mut b.name), &BLOCKS);
        }
        changed |= follow_lang_names(self.segments.iter_mut().map(|t| &mut t.name), &SEGMENTS);
        if let Some(to) = default_in_other_lang(&self.emergency_phrase, &["config_i_am_consciously_interrupting_my_study"]) {
            self.emergency_phrase = to.into();
            changed = true;
        }
        if let Some(to) = default_in_other_lang(&self.meals.diet, &["meals_goal_a_clear_steady_mind"]) {
            self.meals.diet = to.into();
            changed = true;
        }
        if let Some(to) = default_in_other_lang(&self.sport.place, &["sport_gym"]) {
            self.sport.place = to.into();
            changed = true;
        }
        changed
    }
}

pub fn default_phrase() -> &'static str {
    tr("config_i_am_consciously_interrupting_my_study")
}

/// Latest end of the night for `NightStart::until_min` (12:00).
pub const MAX_NIGHT_UNTIL_MIN: u32 = 12 * 60;
/// Longest hold of the night start button, seconds.
pub const MAX_NIGHT_HOLD_SEC: u32 = 10;

/// "Start day" at night: only in the app window and after holding the button, so a stray
/// click doesn't start a new day.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct NightStart {
    pub enabled: bool,
    /// The night runs from midnight until this time (minutes after midnight; 0 = no such part).
    pub until_min: u32,
    /// After today's day end it is night too.
    pub after_day_end: bool,
    /// How long to hold the button, seconds.
    pub hold_sec: u32,
}

impl Default for NightStart {
    fn default() -> Self {
        Self { enabled: true, until_min: 5 * 60, after_day_end: true, hold_sec: 2 }
    }
}

/// How far the agent changes settings over MCP (`set_settings` and the other setting tools).
/// Ordered by freedom: during the lock the user may only pick a stricter one.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, PartialOrd, Ord, Default)]
#[serde(rename_all = "snake_case")]
pub enum AgentSettings {
    /// Never: the agent only tells the user what to change.
    Never,
    /// Only while no lock is in force.
    #[default]
    OutsideStudy,
    /// Always, even during the lock: the lock rules don't bind the agent.
    Always,
}

/// Settings the agent never changes: its own access, its connection, pairings and keys, the AI the
/// app runs (a command, where the user's API key goes and what is bought with it), the address (the
/// map finds it as it is typed in Settings), and the page the iPhone opens.
pub const AGENT_FIXED: [&str; 11] = [
    "agent_settings",
    "mcp_enabled",
    "mcp_port",
    "plan_overrides",
    "phone.devices",
    "ai",
    "address",
    "sport.topic",
    "profiles.full.autolock_next",
    "profiles.light.autolock_next",
    "profiles.off.autolock_next",
];
/// The paired iPhone: never changed by the agent (`iphone` is fixed as a whole) and left out of
/// what it reads (its keys).
const AGENT_IPHONE: &str = "iphone";
/// Left out of what the agent reads: tokens and keys, where the user lives (the coach's agent reads
/// the pages of strangers, and a command of the user's has every tool), and what they wrote for the
/// coach's review alone (plans set ahead come with `get_plan`).
const AGENT_HIDDEN: [&str; 6] = ["plan_overrides", "phone.devices", "address", "sport.topic", "sport.coach.about", AGENT_IPHONE];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Config {
    /// Kind of each weekday, Monday..Sunday.
    pub week: [DayKind; 7],
    pub profiles: Profiles,
    /// Minutes after local midnight when blocking ends (22:00 = 1320).
    pub day_end_min: u32,
    /// Offset of the "study clock" from UTC (minutes). Used directly when `tz` is None,
    /// and kept synced to the current offset of `tz` for legacy consumers.
    pub tz_offset_min: i32,
    /// Optional IANA time zone (e.g. "Europe/Bratislava") with automatic DST transitions.
    /// `None` uses the fixed UTC offset in `tz_offset_min`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tz: Option<String>,
    /// The first start asks for the time zone (the system's is set meanwhile); off once answered.
    /// Missing in an old config.json -> false: it has its zone already.
    pub ask_time_zone: bool,
    pub timing: Timing,
    pub blocklist: BlockList,
    /// Open blocked things during the break between blocks (until the break timer runs out;
    /// a paused break stays blocked). Took the place of access on pause in 0.5.0, so an old
    /// config keeps its choice. Missing -> false (only a new install starts with it on).
    #[serde(alias = "pause_access", default)]
    pub break_access: bool,
    /// With `break_access`: the short breaks between the parts of a block open too. Missing in
    /// an old config -> false, so an update never loosens the lock; a new install has both on.
    #[serde(default)]
    pub break_access_parts: bool,
    pub emergency_phrase: String,
    pub emergency_min: u32,
    /// Loud reminder period while the timer waits for "start next part".
    pub reminder_sec: u32,
    pub sound: bool,
    pub overlay: bool,
    /// Ask "What now?" 10 minutes after a block closes if nothing started since.
    /// Missing in an existing config.json -> false (off by default).
    #[serde(default)]
    pub ask_what_now: bool,
    /// Restart a running Firefox when path rules (Shorts) start to apply.
    pub restart_firefox: bool,
    pub autostart: bool,
    /// Check GitHub Releases for a new version, download it and install it while no day runs.
    pub auto_update: bool,
    pub mcp_enabled: bool,
    /// 0 until the app's start picks a free port from `MCP_PORT` on.
    pub mcp_port: u16,
    pub agent_settings: AgentSettings,
    pub appearance: Appearance,
    /// Interface language; "auto" follows the Windows UI language.
    pub lang: LangPref,
    /// Types of non-study segments ("Отрезок" button and `type: "break"` plan items).
    /// Missing in an old config.json -> empty, and `normalize` fills it keeping the old lunch length.
    #[serde(default = "Vec::new")]
    pub segments: Vec<SegmentType>,
    pub phone: Phone,
    pub night_start: NightStart,
    /// Plans set ahead for particular dates (MCP `set_plan` with `date`): that day starts with
    /// it instead of its profile's template. Dropped once that date's day exists.
    pub plan_overrides: BTreeMap<NaiveDate, Vec<PlanBlock>>,
    /// Time off: every day of it is a day off with no plan, no lock and no autolock, whatever the
    /// week schedule says. Sorted, never overlapping; past ones stay for the journal.
    pub time_off: Vec<TimeOff>,
    /// Who does what the app has for an AI.
    pub ai: crate::ai::Ai,
    /// Where the user lives, for Meals and Sport. Only `set_address` of the backend changes it.
    pub address: Address,
    /// The diet and the days of a shopping list.
    pub meals: crate::meals::Meals,
    /// Workout days, their reminders and the iPhone's link.
    pub sport: crate::sport::Sport,
    /// The paired iPhone web app.
    pub iphone: crate::iphone::Iphone,
    /// Before profiles (0.1.x): study day flags, migrated into `week` by `normalize`.
    #[serde(skip_serializing)]
    pub study_days: Option<[bool; 7]>,
    /// Before profiles (0.1.x): the single plan template, migrated into the full profile.
    #[serde(skip_serializing)]
    pub plan_template: Option<Vec<PlanBlock>>,
}

/// Tests: the defaults with a study week, Mon–Fri Full and Sat–Sun off.
#[cfg(test)]
impl Config {
    pub(crate) fn study_week() -> Self {
        let mut c = Self::default();
        c.week = [DayKind::Full, DayKind::Full, DayKind::Full, DayKind::Full, DayKind::Full, DayKind::Off, DayKind::Off];
        c
    }
}

impl Default for Config {
    fn default() -> Self {
        Self {
            // A new user picks their study days themselves.
            week: [DayKind::Off; 7],
            profiles: Profiles::default(),
            day_end_min: 22 * 60,
            tz_offset_min: 180,
            tz: None,
            ask_time_zone: false,
            timing: Timing::default(),
            blocklist: BlockList::default(),
            // Every break is free by default: the timer still ends it, a pause stays locked.
            break_access: true,
            break_access_parts: true,
            emergency_phrase: default_phrase().into(),
            emergency_min: 10,
            reminder_sec: 60,
            sound: true,
            overlay: true,
            ask_what_now: false,
            restart_firefox: true,
            autostart: true,
            auto_update: true,
            mcp_enabled: true,
            mcp_port: 0,
            agent_settings: AgentSettings::default(),
            appearance: Appearance::default(),
            lang: LangPref::Auto,
            segments: default_segments(45),
            phone: Phone::default(),
            night_start: NightStart::default(),
            plan_overrides: BTreeMap::new(),
            time_off: vec![],
            ai: crate::ai::Ai::default(),
            address: Address::default(),
            meals: crate::meals::Meals::default(),
            sport: crate::sport::Sport::default(),
            iphone: crate::iphone::Iphone::default(),
            study_days: None,
            plan_template: None,
        }
    }
}

/// Which parts of the config are protected while the lock is active.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EditContext {
    /// Blocking is currently in force (study day started and not finished, or a blocking
    /// single timer runs). Outside of it everything may be changed.
    pub locked: bool,
}

impl Config {
    pub fn tz_spec(&self) -> crate::clock::TzSpec {
        crate::clock::TzSpec::parse(self.tz.as_deref(), self.tz_offset_min)
    }

    pub fn tz_offset_at(&self, ts: crate::clock::Ts) -> i32 {
        self.tz_spec().offset_min(ts)
    }

    pub fn profile(&self, k: DayKind) -> &DayProfile {
        self.profiles.get(k)
    }

    /// The time off `date` falls in.
    pub fn time_off_on(&self, date: NaiveDate) -> Option<&TimeOff> {
        self.time_off.iter().find(|t| t.contains(date))
    }

    pub fn is_time_off(&self, date: NaiveDate) -> bool {
        self.time_off_on(date).is_some()
    }

    /// Add `from..=to` to the time off (merged with what it touches), or take it out (a stretch
    /// it cuts in two stays as two). Normalized like the settings; the lock rules are the caller's.
    pub fn edit_time_off(&mut self, remove: bool, from: NaiveDate, to: NaiveDate) {
        let (from, to) = (from.min(to), from.max(to));
        if remove {
            let mut left = vec![];
            for t in &self.time_off {
                if t.to < from || t.from > to {
                    left.push(*t);
                    continue;
                }
                if t.from < from {
                    left.push(TimeOff { from: t.from, to: from.pred_opt().unwrap_or(from) });
                }
                if t.to > to {
                    left.push(TimeOff { from: to.succ_opt().unwrap_or(to), to: t.to });
                }
            }
            self.time_off = left;
        } else {
            self.time_off.push(TimeOff { from, to });
        }
        self.normalize_time_off();
    }

    /// An iPhone paired before 0.7 (under `meals`) stays paired: its link moves to `iphone`.
    fn migrate_iphone(&mut self) {
        let m = &mut self.meals;
        let (url, key, link, sub) = (m.old_pwa_url.take(), m.old_vapid_key.take(), m.old_link.take(), m.old_subscription.take());
        let to = &mut self.iphone;
        if let Some(u) = url.filter(|u| !u.trim().is_empty()) {
            to.pwa_url = u;
        }
        if let Some(k) = key.filter(|k| !k.is_empty()) {
            to.vapid_key = k;
        }
        if link.is_none() || to.link.is_some() {
            return;
        }
        (to.link, to.subscription) = (link, sub);
    }

    /// The AI set up in 0.7.0 or before (under `meals`) stays the one that works: it moves to `ai`.
    fn migrate_ai(&mut self) {
        let (m, ai) = (&mut self.meals, &mut self.ai);
        let texts = [
            (&mut m.old_agent, &mut ai.agent),
            (&mut m.old_provider, &mut ai.provider),
            (&mut m.old_api_url, &mut ai.api_url),
            (&mut m.old_agent_cmd, &mut ai.agent_cmd),
        ];
        for (old, new) in texts {
            if let Some(text) = old.take() {
                *new = text;
            }
        }
        if let Some(models) = m.old_models.take() {
            ai.models = models;
        }
    }

    /// The address Meals had in 0.7.0 or before stays the user's: it moves to `address`.
    fn migrate_address(&mut self) {
        let m = &mut self.meals;
        let (text, place, lat, lon) = (m.old_address.take(), m.old_place.take(), m.old_lat.take(), m.old_lon.take());
        if let (None, Some((lat, lon))) = (self.address.at, lat.zip(lon)) {
            let text = text.unwrap_or_default();
            self.address = Address { place: place.filter(|p| !p.is_empty()).unwrap_or_else(|| text.clone()), text, at: Some(Point { lat, lon }) };
        }
    }

    /// Sorted, each at most [`MAX_TIME_OFF_DAYS`] long, overlapping and adjacent ones merged.
    fn normalize_time_off(&mut self) {
        let mut v: Vec<TimeOff> = self
            .time_off
            .iter()
            .map(|t| {
                let (from, to) = (t.from.min(t.to), t.from.max(t.to));
                TimeOff { from, to: to.min(from + chrono::Duration::days(MAX_TIME_OFF_DAYS - 1)) }
            })
            .collect();
        v.sort();
        let mut out: Vec<TimeOff> = vec![];
        for t in v {
            match out.last_mut() {
                Some(last) if t.from <= last.to + chrono::Duration::days(1) => last.to = last.to.max(t.to),
                _ => out.push(t),
            }
        }
        if out.len() > MAX_TIME_OFF {
            out.drain(..out.len() - MAX_TIME_OFF);
        }
        self.time_off = out;
    }

    /// Kind of a day on `date` by the week schedule; a day off all through time off.
    pub fn kind_on(&self, date: NaiveDate) -> DayKind {
        if self.is_time_off(date) {
            return DayKind::Off;
        }
        self.week[date.weekday().num_days_from_monday() as usize]
    }

    /// The plan a day on `date` starts with: the one set ahead for that date, else the template.
    pub fn plan_on(&self, date: NaiveDate) -> &Vec<PlanBlock> {
        self.plan_overrides.get(&date).filter(|_| !self.is_time_off(date)).unwrap_or(self.template_on(self.kind_on(date), date))
    }

    /// The template a day of `kind` on `date` starts with: none for a day off in time off.
    pub fn template_on(&self, kind: DayKind, date: NaiveDate) -> &Vec<PlanBlock> {
        static NONE: Vec<PlanBlock> = Vec::new();
        if kind == DayKind::Off && self.is_time_off(date) {
            return &NONE;
        }
        &self.profile(kind).plan
    }

    /// "Начать день" turns on the lock for a day of `kind` on `date`: never on a day off in time
    /// off, whatever its profile says.
    pub fn blocks_on(&self, kind: DayKind, date: NaiveDate) -> bool {
        self.profile(kind).block && !(kind == DayKind::Off && self.is_time_off(date))
    }

    /// Drop plans set ahead for `date` and earlier: those days have their own plan now.
    pub fn drop_overrides_through(&mut self, date: NaiveDate) -> bool {
        let n = self.plan_overrides.len();
        self.plan_overrides.retain(|d, _| *d > date);
        n != self.plan_overrides.len()
    }

    /// "Автоблокировка с …" of a profile, minutes after midnight; `None`: off (always on a day off).
    pub fn autolock_min(&self, k: DayKind) -> Option<u32> {
        let p = self.profile(k);
        (k != DayKind::Off && p.autolock).then_some(p.autolock_min)
    }

    /// A profile whose autolock `new` moves later or turns off.
    pub fn autolock_later_in(&self, new: &Config) -> Option<DayKind> {
        DayKind::ALL.into_iter().find(|&k| autolock_is_later(self.autolock_min(k), new.autolock_min(k)))
    }

    /// The later autolocks due by `date` take their place (a day of `date` begins). Returns
    /// whether any did.
    pub fn apply_autolock_next(&mut self, date: NaiveDate) -> bool {
        let mut changed = false;
        for k in DayKind::ALL {
            let p = self.profiles.get_mut(k);
            let Some(n) = p.autolock_next.filter(|n| n.from <= date) else {
                continue;
            };
            p.autolock = n.min.is_some();
            if let Some(m) = n.min {
                p.autolock_min = m;
            }
            p.autolock_next = None;
            changed = true;
        }
        changed
    }

    /// The segment type called `name` (case-insensitive).
    pub fn segment_type(&self, name: &str) -> Option<&SegmentType> {
        let n = name.trim();
        self.segments.iter().find(|t| t.name.eq_ignore_ascii_case(n) || t.name.to_lowercase() == n.to_lowercase())
    }

    pub fn normalize(&mut self) {
        self.migrate_ai();
        self.ai.normalize();
        self.migrate_address();
        self.meals.normalize();
        self.sport.normalize();
        self.sport.coach.home = self.address.at.map(|at| Town { country: self.address.country().into(), at, ..Town::default() });
        self.migrate_iphone();
        self.iphone.normalize();
        if let Some(days) = self.study_days.take() {
            self.week = days.map(|d| if d { DayKind::Full } else { DayKind::Off });
        }
        if let Some(plan) = self.plan_template.take() {
            self.profiles.full.plan = plan;
        }
        self.timing.work_segment_min = self.timing.work_segment_min.clamp(5, 240);
        self.timing.short_break_min = self.timing.short_break_min.clamp(1, 120);
        self.timing.between_blocks_min = self.timing.between_blocks_min.clamp(1, 180);
        self.timing.lunch_min = self.timing.lunch_min.clamp(5, 180);
        self.emergency_min = self.emergency_min.clamp(1, 60);
        self.reminder_sec = self.reminder_sec.clamp(15, 600);
        self.day_end_min = self.day_end_min.min(24 * 60 - 1);
        self.tz = self.tz.as_deref().and_then(crate::clock::parse_iana).map(|z| z.name().to_string());
        self.tz_offset_min = self.tz_offset_min.clamp(-12 * 60, 14 * 60);
        self.night_start.until_min = self.night_start.until_min.min(MAX_NIGHT_UNTIL_MIN);
        self.night_start.hold_sec = self.night_start.hold_sec.clamp(1, MAX_NIGHT_HOLD_SEC);
        for k in DayKind::ALL {
            let p = self.profiles.get_mut(k);
            p.autolock_min = p.autolock_min.min(24 * 60 - 1);
            if let Some(n) = &mut p.autolock_next {
                n.min = n.min.map(|m| m.min(24 * 60 - 1));
            }
        }
        self.profiles.off.autolock = false;
        self.profiles.off.autolock_next = None;
        self.blocklist.sites = normalize_list(&self.blocklist.sites, normalize_site);
        self.blocklist.apps = normalize_list(&self.blocklist.apps, normalize_app);
        // Configs from before 0.3 have no segment types: start from the defaults, lunch keeps
        // its old length.
        if self.segments.is_empty() {
            self.segments = default_segments(self.timing.lunch_min);
        }
        let mut segs: Vec<SegmentType> = vec![];
        for t in &self.segments {
            let name: String = t.name.trim().chars().take(24).collect();
            if name.is_empty() || segs.iter().any(|s| s.name.to_lowercase() == name.to_lowercase()) {
                continue;
            }
            // Access opens the whole segment: it can't wait for "Лёг" or ring.
            let (alarm, prep_min) = if t.open_access { (false, Some(0)) } else { (t.alarm, Some(t.prep().min(MAX_PREP_MIN))) };
            let minutes = t.minutes.clamp(1, MAX_SEGMENT_MIN);
            let t = SegmentType { name, minutes, alarm, prep_min, ..t.clone() };
            let max_min = Some(t.max());
            segs.push(SegmentType { max_min, ..t });
        }
        segs.truncate(10);
        self.segments = segs;
        if self.phone.port < 1024 {
            self.phone.port = PHONE_PORT;
        }
        // Installs before 0.4.8 drew ports up to 64999: those get a free one once, like a new install.
        if !MCP_PORTS.contains(&self.mcp_port) {
            self.mcp_port = 0;
        }
        self.phone.apps = normalize_list(&self.phone.apps, normalize_package);
        self.phone.devices.retain(|d| d.token.len() >= 16);
        let p = &mut self.profiles;
        let plans = [&mut p.full.plan, &mut p.light.plan, &mut p.off.plan].into_iter().chain(self.plan_overrides.values_mut());
        for plan in plans {
            for b in plan.iter_mut() {
                b.normalize();
            }
            plan.retain(|b| b.minutes > 0);
            plan.truncate(16);
        }
        self.plan_overrides.retain(|_, p| !p.is_empty());
        self.normalize_time_off();
        while self.plan_overrides.len() > MAX_PLAN_AHEAD_DAYS as usize {
            self.plan_overrides.pop_last();
        }
        if self.emergency_phrase.trim().chars().count() < 30 {
            self.emergency_phrase = default_phrase().into();
        }
    }

    /// Validate a config change against the lock rules. Returns a human readable refusal.
    pub fn check_update(&self, new: &Config, ctx: EditContext) -> Result<(), String> {
        // Always, lock or not: a later autolock takes the phrase (`DayState::autolock_later`).
        if let Some(k) = self.autolock_later_in(new) {
            return Err(tr!("config_the_autolock_of_moves_later_or", profile = k.label()));
        }
        if !ctx.locked {
            return Ok(());
        }
        if new.break_access && !self.break_access {
            return Err(tr!(
                "config_access_during_the_break_between_blocks",
                day_end_min = fmt_hm(self.day_end_min),
            ));
        }
        if new.break_access && new.break_access_parts && !(self.break_access && self.break_access_parts) {
            return Err(tr!("config_access_in_the_breaks_between_parts", day_end_min = fmt_hm(self.day_end_min)));
        }
        let lower = |v: &[String]| v.iter().map(|s| s.to_ascii_lowercase()).collect::<Vec<_>>();
        let new_sites = lower(&new.blocklist.sites);
        if lower(&self.blocklist.sites).iter().any(|s| !new_sites.contains(s)) {
            return Err(tr!("config_while_the_lock_is_on_sites"));
        }
        let new_apps = lower(&new.blocklist.apps);
        if lower(&self.blocklist.apps).iter().any(|s| !new_apps.contains(s)) {
            return Err(tr!("config_while_the_lock_is_on_apps"));
        }
        let new_phone = lower(&new.phone.apps);
        if lower(&self.phone.apps).iter().any(|s| !new_phone.contains(s)) {
            return Err(tr!("config_while_the_lock_is_on_phone"));
        }
        // Time settings are templates and change freely: today keeps its work parts and breaks
        // (the day state holds them), and a day end moved earlier waits for tomorrow
        // (`Day::keep_today`). Only what opens something earlier or for longer is refused.
        if new.tz != self.tz || (new.tz.is_none() && new.tz_offset_min != self.tz_offset_min) {
            return Err(tr!("config_the_time_zone_can_only_be"));
        }
        for t in &new.segments {
            match self.segment_type(&t.name) {
                // A segment that opens access would open it for longer (at start it can be picked
                // up to its limit, and a stopwatch uses its usual length).
                Some(old) if old.open_access && t.open_access && (t.minutes > old.minutes || t.max() > old.max() || t.prep() > old.prep()) => {
                    return Err(tr!("config_during_the_study_day_name_opens", name = old.name));
                }
                Some(old) if t.open_access && !old.open_access => {
                    return Err(tr!("config_access_during_a_segment_can_only"));
                }
                None if t.open_access => return Err(tr!("config_access_during_a_segment_can_only")),
                _ => {}
            }
        }
        if new.emergency_min > self.emergency_min || new.emergency_phrase != self.emergency_phrase {
            return Err(tr!("config_emergency_access_can_only_be_configured"));
        }
        if !new.autostart && self.autostart {
            return Err(tr!("config_autostart_cant_be_turned_off_during"));
        }
        if new.agent_settings > self.agent_settings {
            return Err(tr!("config_during_the_study_day_the_agent"));
        }
        Ok(())
    }

    /// The settings as the agent reads them: everything but tokens and keys.
    pub fn agent_view(&self) -> serde_json::Value {
        let mut v = serde_json::to_value(self).unwrap_or_default();
        for path in AGENT_HIDDEN {
            let (parent, key) = path.rsplit_once('.').map_or((String::new(), path), |(p, k)| (format!("/{}", p.replace('.', "/")), k));
            if let Some(serde_json::Value::Object(m)) = v.pointer_mut(&parent) {
                m.remove(key);
            }
        }
        v
    }

    /// The agent's `changes` (a JSON merge patch over the settings: objects merge, anything else
    /// replaces) applied to a copy. Returns the normalized config and the dotted paths that
    /// actually changed. The lock rules are the caller's.
    pub fn agent_patch(&self, changes: &serde_json::Value) -> Result<(Config, Vec<String>), String> {
        // Against the normalized settings: what normalize alone fills in is not the agent's change.
        let mut base = self.clone();
        base.normalize();
        let before = serde_json::to_value(&base).map_err(|e| e.to_string())?;
        let mut next = before.clone();
        merge_patch(&mut next, changes, "")?;
        let mut cfg: Config = serde_json::from_value(next).map_err(|e| tr!("config_a_setting_has_a_wrong_value", e = e))?;
        cfg.normalize();
        let mut changed = vec![];
        diff_paths(&before, &serde_json::to_value(&cfg).map_err(|e| e.to_string())?, "", &mut changed);
        Ok((cfg, changed))
    }

    /// Add `sites` / `apps` to the block list, or take them out. Entries are normalized like the
    /// settings screen does; the lock rules are checked by the caller (`check_update`).
    pub fn edit_blocklist(&mut self, remove: bool, sites: &[String], apps: &[String]) -> BlocklistChange {
        let mut ch = BlocklistChange::default();
        ch.sites = edit_list(&mut self.blocklist.sites, sites, normalize_site, remove, &mut ch);
        ch.apps = edit_list(&mut self.blocklist.apps, apps, normalize_app, remove, &mut ch);
        ch
    }
}

/// `patch` merged into `base` (the settings under `path`): a fixed or unknown setting is refused.
fn merge_patch(base: &mut serde_json::Value, patch: &serde_json::Value, path: &str) -> Result<(), String> {
    let serde_json::Value::Object(p) = patch else {
        return Err(if path.is_empty() { tr!("config_changes_must_be_an_object") } else { tr!("config_a_setting_has_a_wrong_value", e = path) });
    };
    for (k, v) in p {
        let key = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
        if AGENT_FIXED.contains(&key.as_str()) || key == AGENT_IPHONE {
            return Err(tr!("config_the_agent_cant_change", key = key));
        }
        let Some(slot) = base.get_mut(k) else {
            return Err(tr!("config_there_is_no_setting", key = key));
        };
        // Also when `v` isn't an object: serde reads a section from a list too, past the fixed settings.
        if slot.is_object() {
            merge_patch(slot, v, &key)?;
        } else {
            *slot = v.clone();
        }
    }
    Ok(())
}

/// Dotted paths where `b` differs from `a` (a list counts as one value).
fn diff_paths(a: &serde_json::Value, b: &serde_json::Value, path: &str, out: &mut Vec<String>) {
    match (a, b) {
        (serde_json::Value::Object(x), serde_json::Value::Object(y)) => {
            for (k, v) in y {
                let key = if path.is_empty() { k.clone() } else { format!("{path}.{k}") };
                diff_paths(x.get(k).unwrap_or(&serde_json::Value::Null), v, &key, out);
            }
        }
        _ if a != b => out.push(path.to_string()),
        _ => {}
    }
}

/// One list of `edit_blocklist`; returns the entries added (or removed).
fn edit_list(list: &mut Vec<String>, input: &[String], normalize: fn(&str) -> Option<String>, remove: bool, ch: &mut BlocklistChange) -> Vec<String> {
    let mut changed: Vec<String> = vec![];
    for raw in input {
        let Some(n) = normalize(raw) else {
            ch.invalid.push(raw.trim().to_string());
            continue;
        };
        let at = list.iter().position(|s| s.eq_ignore_ascii_case(&n));
        match (remove, at) {
            (false, None) => {
                list.push(n.clone());
                changed.push(n);
            }
            (true, Some(at)) => changed.push(list.remove(at)),
            _ if !changed.iter().chain(&ch.unchanged).any(|s| s.eq_ignore_ascii_case(&n)) => ch.unchanged.push(n),
            _ => {}
        }
    }
    changed
}

/// What `edit_blocklist` did.
#[derive(Debug, Clone, Default, Serialize, PartialEq)]
pub struct BlocklistChange {
    /// Sites added (or removed), as stored.
    pub sites: Vec<String>,
    pub apps: Vec<String>,
    /// Already in the list (adding) or not in it (removing).
    pub unchanged: Vec<String>,
    /// Not a site / an exe name, or a system app that is never blocked.
    pub invalid: Vec<String>,
}

impl BlocklistChange {
    pub fn is_empty(&self) -> bool {
        self.sites.is_empty() && self.apps.is_empty()
    }
}

fn normalize_list(v: &[String], f: impl Fn(&str) -> Option<String>) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    for s in v {
        if let Some(n) = f(s) {
            if !out.iter().any(|o| o.eq_ignore_ascii_case(&n)) {
                out.push(n);
            }
        }
    }
    out
}

/// Processes that must never be blocked: Windows itself, the WebView runtime, ClockManage, and
/// the Linux session (on Linux `gnome-shell.exe` matches the process `gnome-shell`).
/// Blocking any of them would break the system (or the app) for the whole study day.
const PROTECTED_APPS: [&str; 37] = [
    "explorer.exe", "svchost.exe", "csrss.exe", "wininit.exe", "winlogon.exe", "lsass.exe",
    "services.exe", "smss.exe", "dwm.exe", "fontdrvhost.exe", "sihost.exe", "ctfmon.exe",
    "taskhostw.exe", "runtimebroker.exe", "searchhost.exe", "startmenuexperiencehost.exe",
    "shellexperiencehost.exe", "conhost.exe", "msedgewebview2.exe", "clockmanage.exe",
    "cm-guard.exe", "system",
    "systemd.exe", "init.exe", "dbus-daemon.exe", "dbus-broker.exe", "xorg.exe", "xwayland.exe",
    "gnome-shell.exe", "gnome-session-binary.exe", "plasmashell.exe", "kwin_wayland.exe",
    "kwin_x11.exe", "ksmserver.exe", "pipewire.exe", "wireplumber.exe", "webkitwebprocess.exe",
];

/// Only a bare file name: "C:\x\Steam" -> "Steam.exe". System apps are dropped.
pub fn normalize_app(s: &str) -> Option<String> {
    let s = s.trim().rsplit(['\\', '/']).next().unwrap_or("").trim();
    let exe = if s.is_empty() {
        return None;
    } else if s.to_ascii_lowercase().ends_with(".exe") {
        s.to_string()
    } else {
        format!("{s}.exe")
    };
    (!is_protected_app(&exe)).then_some(exe)
}

pub fn is_protected_app(exe: &str) -> bool {
    let e = exe.to_ascii_lowercase();
    PROTECTED_APPS.contains(&e.as_str())
}

/// Phone apps that must stay usable: calls (emergency!), system UI, settings, launchers, ClockManage.
pub fn is_protected_package(p: &str) -> bool {
    let p = p.to_ascii_lowercase();
    ["com.android.systemui", "com.android.settings", "com.nikgob.clockmanage", "android"].contains(&p.as_str())
        || ["dialer", "launcher", "emergency", "incallui", ".phone", "telecom"].iter().any(|k| p.contains(k))
}

/// `org.telegram.messenger` (trimmed); anything that is not a package name is dropped.
pub fn normalize_package(s: &str) -> Option<String> {
    let s = s.trim();
    let valid = s.contains('.')
        && !s.starts_with('.')
        && !s.ends_with('.')
        && s.len() <= 120
        && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '_');
    (valid && !is_protected_package(s)).then(|| s.to_string())
}

/// `https://www.YouTube.com/shorts/` -> `youtube.com/shorts`.
pub fn normalize_site(s: &str) -> Option<String> {
    let mut s = s.trim().to_ascii_lowercase();
    for p in ["https://", "http://", "*://", "*."] {
        if let Some(r) = s.strip_prefix(p) {
            s = r.to_string();
        }
    }
    if let Some(r) = s.strip_prefix("www.") {
        s = r.to_string();
    }
    while s.ends_with('/') || s.ends_with('*') {
        s.pop();
    }
    let host = s.split('/').next().unwrap_or("");
    let valid = !host.is_empty()
        && host.contains('.')
        && host.chars().all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    valid.then_some(s)
}

pub fn fmt_hm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60, min % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_port_stays_put() {
        let mut c: Config = serde_json::from_str(r#"{"mcp_port": 0}"#).unwrap();
        c.normalize();
        assert_eq!(c.mcp_port, 0);
        c.mcp_port = 22126;
        c.normalize();
        assert_eq!(c.mcp_port, 22126);
        // A port that can't be kept goes back to 0: the start picks a free one.
        for moved in [80, 52154] {
            c.mcp_port = moved;
            c.normalize();
            assert_eq!(c.mcp_port, 0);
        }
    }

    #[test]
    fn site_normalization() {
        assert_eq!(normalize_site("https://www.YouTube.com/shorts/").as_deref(), Some("youtube.com/shorts"));
        assert_eq!(normalize_site("x.com").as_deref(), Some("x.com"));
        assert_eq!(normalize_site("nonsense"), None);
        assert_eq!(normalize_site("  "), None);
    }

    #[test]
    fn system_apps_cannot_be_blocked() {
        let mut c = Config::default();
        c.blocklist.apps = vec!["explorer.exe".into(), "Steam".into(), r"C:\Games\Epic.exe".into(), "ClockManage.exe".into()];
        c.normalize();
        assert_eq!(c.blocklist.apps, vec!["Steam.exe".to_string(), "Epic.exe".to_string()]);
    }

    #[test]
    fn blocklist_edits() {
        let mut c = Config::default();
        let s = |v: &[&str]| v.iter().map(|x| x.to_string()).collect::<Vec<_>>();
        let ch = c.edit_blocklist(false, &s(&["https://www.YouTube.com/", "X.com", "nonsense", "youtube.com"]), &s(&["Steam", r"C:\x\telegram.exe", "explorer.exe", " "]));
        assert_eq!(ch.sites, s(&["youtube.com"]));
        assert_eq!(ch.apps, s(&["Steam.exe"]));
        assert_eq!(ch.unchanged, s(&["x.com", "telegram.exe"]));
        assert_eq!(ch.invalid, s(&["nonsense", "explorer.exe", ""]));
        assert!(c.blocklist.sites.contains(&"youtube.com".to_string()) && c.blocklist.apps.contains(&"Steam.exe".to_string()));

        let before = c.clone();
        let ch = c.edit_blocklist(true, &s(&["YOUTUBE.com", "reddit.com"]), &s(&["steam.exe"]));
        assert_eq!((ch.sites, ch.apps, ch.unchanged), (s(&["youtube.com"]), s(&["Steam.exe"]), s(&["reddit.com"])));
        assert!(!c.blocklist.sites.contains(&"youtube.com".to_string()));
        // Removing is what the lock forbids.
        assert!(before.check_update(&c, EditContext { locked: true }).is_err());
        assert!(before.check_update(&c, EditContext { locked: false }).is_ok());
        assert!(c.edit_blocklist(true, &[], &[]).is_empty());
    }

    #[test]
    fn locked_blocklist_only_grows() {
        let cfg = Config::default();
        let ctx = EditContext { locked: true };
        let mut n = cfg.clone();
        n.blocklist.sites.push("reddit.com".into());
        assert!(cfg.check_update(&n, ctx).is_ok());
        n.blocklist.sites.retain(|s| s != "x.com");
        assert!(cfg.check_update(&n, ctx).is_err());
    }

    #[test]
    fn reset_default_sites_rules() {
        let def = Config::default();
        assert!(def.blocklist.sites_are_default());
        assert!(!def.blocklist.has_custom_sites());
        assert!(!def.blocklist.can_reset_sites(false));
        assert!(!def.blocklist.can_reset_sites(true));

        // Same set in another order or case is still the default set.
        let mut reordered = def.clone();
        reordered.blocklist.sites.reverse();
        reordered.blocklist.sites[0] = reordered.blocklist.sites[0].to_uppercase();
        assert!(reordered.blocklist.sites_are_default());
        assert!(!reordered.blocklist.can_reset_sites(false));

        // Missing defaults only: resetting only adds sites, so it works even while locked.
        let mut subset = def.clone();
        subset.blocklist.sites.retain(|s| s != "x.com" && s != "twitch.tv");
        assert!(!subset.blocklist.sites_are_default());
        assert!(!subset.blocklist.has_custom_sites());
        assert!(subset.blocklist.can_reset_sites(false));
        assert!(subset.blocklist.can_reset_sites(true));
        assert!(subset.check_update(&def, EditContext { locked: true }).is_ok());
        assert!(subset.check_update(&def, EditContext { locked: false }).is_ok());

        // Empty list: restoring defaults works both unlocked and locked.
        let mut empty = def.clone();
        empty.blocklist.sites.clear();
        assert!(empty.blocklist.can_reset_sites(false));
        assert!(empty.blocklist.can_reset_sites(true));
        assert!(empty.check_update(&def, EditContext { locked: true }).is_ok());

        // Custom site added: resetting removes it, so it is allowed only outside the lock.
        let mut custom = def.clone();
        custom.blocklist.sites.push("reddit.com".into());
        assert!(!custom.blocklist.sites_are_default());
        assert!(custom.blocklist.has_custom_sites());
        assert!(custom.blocklist.can_reset_sites(false));
        assert!(!custom.blocklist.can_reset_sites(true));
        assert!(custom.check_update(&def, EditContext { locked: false }).is_ok());
        assert!(custom.check_update(&def, EditContext { locked: true }).is_err());

        // Missing default plus custom site: still removes custom site, so blocked while locked.
        let mut mixed = subset.clone();
        mixed.blocklist.sites.push("reddit.com".into());
        assert!(mixed.blocklist.has_custom_sites());
        assert!(mixed.blocklist.can_reset_sites(false));
        assert!(!mixed.blocklist.can_reset_sites(true));
        assert!(mixed.check_update(&def, EditContext { locked: false }).is_ok());
        assert!(mixed.check_update(&def, EditContext { locked: true }).is_err());
    }

    #[test]
    fn locked_time_settings_change_freely() {
        let cfg = Config::default();
        let ctx = EditContext { locked: true };
        // Today keeps its own; these shape the days ahead.
        let mut n = cfg.clone();
        n.day_end_min = 21 * 60;
        n.timing.short_break_min = 25;
        n.timing.between_blocks_min = 40;
        n.timing.work_segment_min = 30;
        n.week[2] = DayKind::Light;
        assert!(cfg.check_update(&n, ctx).is_ok());
        // The time zone moves every clock of today.
        let mut n = cfg.clone();
        n.tz_offset_min += 60;
        assert!(cfg.check_update(&n, ctx).is_err());
    }

    #[test]
    fn legacy_config_migrates() {
        let json = r#"{"study_days":[true,true,false,true,true,false,true],"plan_template":[{"name":"X","minutes":60}]}"#;
        let mut c: Config = serde_json::from_str(json).unwrap();
        c.normalize();
        assert_eq!(c.week[2], DayKind::Off);
        assert_eq!(c.week[6], DayKind::Full);
        assert_eq!(c.profiles.full.plan, vec![PlanBlock::new("X", 60)]);
        let out = serde_json::to_string(&c).unwrap();
        assert!(!out.contains("study_days") && !out.contains("plan_template"));
    }

    #[test]
    fn phone_apps_normalize_and_only_grow() {
        let mut c = Config::default();
        c.phone.apps = vec![" com.discord ".into(), "com.google.android.dialer".into(), "nonsense".into(), "com.discord".into()];
        c.normalize();
        assert_eq!(c.phone.apps, vec!["com.discord".to_string()]);
        let ctx = EditContext { locked: true };
        let mut n = c.clone();
        n.phone.apps.push("com.zhiliaoapp.musically".into());
        assert!(c.check_update(&n, ctx).is_ok());
        n.phone.apps.clear();
        assert!(c.check_update(&n, ctx).is_err());
        assert!(c.check_update(&n, EditContext { locked: false }).is_ok());
    }

    #[test]
    fn segment_types_migrate_and_only_tighten() {
        let mut c: Config = serde_json::from_str(r#"{"timing":{"lunch_min":60}}"#).unwrap();
        c.normalize();
        assert_eq!(c.segments.len(), 3);
        assert_eq!(c.segment_type("обед").unwrap().minutes, 60);
        assert!(c.segment_type("Сон").unwrap().alarm);
        // A nap gets 10 minutes to get ready, other segments start their countdown at once.
        assert_eq!(c.segment_type("Сон").unwrap().prep_min, Some(10));
        assert_eq!(c.segment_type("Обед").unwrap().prep_min, Some(0));
        let ctx = EditContext { locked: true };
        let mut n = c.clone();
        n.segments[0].minutes = 30;
        n.segments.push(SegmentType { name: "Душ".into(), minutes: 10, ..Default::default() });
        assert!(c.check_update(&n, ctx).is_ok());
        // A segment without access keeps everything closed: it may get longer.
        let mut n = c.clone();
        n.segments[1].minutes = 90;
        n.segments[1].prep_min = Some(20);
        assert!(c.check_update(&n, ctx).is_ok());
        // A new config's lunch opens access; a walk only outside the lock.
        assert!(c.segments[0].open_access && !c.segments[2].open_access);
        let mut n = c.clone();
        n.segments[2].open_access = true;
        assert!(c.check_update(&n, ctx).is_err());
        assert!(c.check_update(&n, EditContext { locked: false }).is_ok());
        // One with access only gets shorter: its limit too.
        assert_eq!(Config::default().segments[0].max(), 65);
        let open = c.clone();
        assert_eq!(open.segments[0].max(), 80);
        let mut n = open.clone();
        n.segments[0].minutes += 15;
        assert!(open.check_update(&n, ctx).unwrap_err().contains(&open.segments[0].name));
        // A longer limit would allow starting a longer segment with access: refused during lock.
        let mut n = open.clone();
        n.segments[0].max_min = Some(90);
        assert!(open.check_update(&n, ctx).is_err());
        n.segments[0].max_min = Some(50);
        n.segments[0].minutes = 10;
        assert!(open.check_update(&n, ctx).is_ok());
        // Access can't ring or wait for "Лёг"; an old type with access gets the usual limit.
        let mut n = open.clone();
        n.segments[0].alarm = true;
        n.segments[0].prep_min = Some(5);
        n.normalize();
        assert!(!n.segments[0].alarm && n.segments[0].prep() == 0);
        let old: SegmentType = serde_json::from_str(r#"{"name":"Обед","minutes":40,"open_access":true}"#).unwrap();
        assert_eq!(old.max(), MAX_SEGMENT_MIN);
        let old: SegmentType = serde_json::from_str(r#"{"name":"Прогулка","minutes":15}"#).unwrap();
        assert_eq!(old.max(), MAX_SEGMENT_MIN);
    }

    #[test]
    fn nap_from_an_old_config_gets_its_preparation() {
        // 0.4.6 configs have no prep_min: a nap gets the default, a walk none.
        let mut c: Config = serde_json::from_str(
            r#"{"segments":[{"name":"Сон","minutes":20,"alarm":true},{"name":"Прогулка","minutes":15}]}"#,
        )
        .unwrap();
        c.normalize();
        assert_eq!(c.segment_type("Сон").unwrap().prep(), DEFAULT_PREP_MIN);
        assert_eq!(c.segment_type("Прогулка").unwrap().prep(), 0);
        let back: Config = serde_json::from_str(&serde_json::to_string(&c).unwrap()).unwrap();
        assert_eq!(back.segment_type("Сон").unwrap().prep_min, Some(DEFAULT_PREP_MIN));
    }

    #[test]
    fn break_access_turns_on_only_outside_lock() {
        let cfg = Config { break_access: false, break_access_parts: false, ..Config::default() };
        let mut n = cfg.clone();
        n.break_access = true;
        assert!(cfg.check_update(&n, EditContext { locked: true }).is_err());
        assert!(cfg.check_update(&n, EditContext { locked: false }).is_ok());
        // Turning it off only makes the lock stricter.
        assert!(n.check_update(&cfg, EditContext { locked: true }).is_ok());
        // Between blocks -> every break loosens it too; back is stricter.
        let mut every = n.clone();
        every.break_access_parts = true;
        assert!(n.check_update(&every, EditContext { locked: true }).is_err());
        assert!(n.check_update(&every, EditContext { locked: false }).is_ok());
        assert!(every.check_update(&n, EditContext { locked: true }).is_ok());
        // The parts flag alone (access off) changes nothing.
        let parts_only = Config { break_access_parts: true, ..cfg.clone() };
        assert!(cfg.check_update(&parts_only, EditContext { locked: true }).is_ok());
    }

    #[test]
    fn every_break_is_free_on_a_new_install_but_not_after_an_update() {
        let new = Config::default();
        assert!(new.break_access && new.break_access_parts);
        let old: Config = serde_json::from_str(r#"{"break_access": true}"#).unwrap();
        assert!(old.break_access && !old.break_access_parts);
    }

    #[test]
    fn autolock_defaults_to_13_and_never_on_a_day_off() {
        let c = Config::default();
        assert_eq!(c.autolock_min(DayKind::Full), Some(13 * 60));
        assert_eq!(c.autolock_min(DayKind::Light), Some(13 * 60));
        assert_eq!(c.autolock_min(DayKind::Off), None);
        // A config from before the setting: on at 13:00 for study profiles, off for a day off.
        let json = r#"{"profiles":{"full":{"plan":[],"block":true},"light":{"block":true},"off":{"block":false}}}"#;
        let mut old: Config = serde_json::from_str(json).unwrap();
        old.normalize();
        assert_eq!(old.autolock_min(DayKind::Full), Some(13 * 60));
        assert_eq!(old.autolock_min(DayKind::Light), Some(13 * 60));
        assert!(!old.profiles.off.autolock);
        let mut c = c;
        c.profiles.light.autolock = false;
        c.profiles.full.autolock_min = 99 * 60;
        c.profiles.off.autolock = true;
        c.normalize();
        assert_eq!(c.autolock_min(DayKind::Light), None);
        assert_eq!(c.autolock_min(DayKind::Full), Some(24 * 60 - 1));
        assert_eq!(c.autolock_min(DayKind::Off), None);
    }

    #[test]
    fn the_agent_patches_settings_but_not_its_own_access() {
        let mut c = Config::default();
        c.phone.devices.push(PhoneDevice { id: "a".into(), token: "t".repeat(20), ..Default::default() });
        let (next, changed) = c
            .agent_patch(&serde_json::json!({ "timing": { "short_break_min": 15 }, "profiles": { "full": { "autolock_min": 840 } }, "sound": false }))
            .unwrap();
        assert_eq!(next.timing.short_break_min, 15);
        assert_eq!(next.profiles.full.autolock_min, 840);
        assert!(!next.sound);
        assert_eq!(next.timing.work_segment_min, c.timing.work_segment_min);
        changed.iter().for_each(|p| assert!(["timing.short_break_min", "profiles.full.autolock_min", "sound"].contains(&p.as_str()), "{p}"));
        assert_eq!(changed.len(), 3);
        // The same value again changes nothing; normalize still applies.
        assert!(next.agent_patch(&serde_json::json!({ "sound": false })).unwrap().1.is_empty());
        assert_eq!(c.agent_patch(&serde_json::json!({ "emergency_min": 500 })).unwrap().0.emergency_min, 60);
        for fixed in [
            serde_json::json!({ "agent_settings": "always" }),
            serde_json::json!({ "mcp_enabled": false }),
            serde_json::json!({ "phone": { "devices": [] } }),
            serde_json::json!({ "ai": { "agent": "custom" } }),
            serde_json::json!({ "ai": { "agent_cmd": "calc" } }),
            serde_json::json!({ "ai": { "provider": "other" } }),
            serde_json::json!({ "ai": { "api_url": "https://example.org/v1" } }),
            serde_json::json!({ "ai": { "models": { "openai": "the-dearest" } } }),
            // Where they were up to 0.7.0: `normalize` still reads them there.
            serde_json::json!({ "meals": { "agent": "custom" } }),
            serde_json::json!({ "meals": { "agent_cmd": "calc" } }),
            serde_json::json!({ "meals": { "provider": "other" } }),
            serde_json::json!({ "meals": { "api_url": "https://example.org/v1" } }),
            serde_json::json!({ "meals": { "models": { "openai": "the-dearest" } } }),
            serde_json::json!({ "address": { "text": "Praha" } }),
            serde_json::json!({ "meals": { "address": "Praha" } }),
            serde_json::json!({ "iphone": { "pwa_url": "https://example.org/" } }),
            serde_json::json!({ "sport": { "topic": "cm1" } }),
            // The values of a section in a row, without their names.
            serde_json::json!({ "meals": [true, "wolt", "fish"] }),
            serde_json::json!({ "phone": [true] }),
        ] {
            assert!(c.agent_patch(&fixed).is_err(), "{fixed}");
        }
        assert!(c.agent_patch(&serde_json::json!({ "no_such": 1 })).is_err());
        assert!(c.agent_patch(&serde_json::json!({ "sound": "loud" })).is_err());
        assert!(c.agent_patch(&serde_json::json!({ "profiles": { "full": 840 } })).unwrap_err().ends_with(": profiles.full"));
        // Tokens and keys never reach the agent, nor the address and what the user wrote for the coach.
        let v = c.agent_view();
        assert!(v.get("address").is_none());
        assert!(v["sport"]["coach"]["km"].is_number() && v["sport"]["coach"].get("about").is_none() && v["sport"].get("topic").is_none());
        assert!(v["phone"].get("devices").is_none() && v.get("iphone").is_none() && v.get("plan_overrides").is_none());
        assert_eq!(v["agent_settings"], "outside_study");
    }

    #[test]
    fn an_iphone_paired_under_meals_stays_paired() {
        let old = serde_json::json!({ "meals": { "enabled": false, "pwa_url": "https://example.org/cm/", "vapid_key": "k", "link": { "up": "u", "down": "d", "key": "s" } } });
        let mut c: Config = serde_json::from_value(old).unwrap();
        c.normalize();
        // The old way up, an ntfy.sh topic, is of no use any more.
        let link = c.iphone.link.as_ref().unwrap();
        assert_eq!((link.up.as_str(), link.down.as_str(), link.key.as_str(), c.iphone.vapid_key.as_str()), ("", "d", "s", "k"));
        assert_eq!(c.iphone.pwa_url, "https://example.org/cm/");
        // The address the PC has now stays.
        c.iphone.link.as_mut().unwrap().up = "https://push/1".into();
        c.normalize();
        assert_eq!(c.iphone.link.as_ref().unwrap().up, "https://push/1");
        // Saved under `iphone` only.
        let v = serde_json::to_value(&c).unwrap();
        assert!(v["meals"].get("link").is_none() && v["meals"].get("pwa_url").is_none());
        let mut again: Config = serde_json::from_value(v).unwrap();
        again.normalize();
        assert_eq!(again.iphone, c.iphone);
    }

    #[test]
    fn the_ai_set_up_under_meals_still_works() {
        let set = serde_json::json!({ "agent": "api", "provider": "other", "models": { "other": "grok" }, "api_url": "https://api.x.ai/v1", "agent_cmd": "codex exec -" });
        let mut old: Config = serde_json::from_value(serde_json::json!({ "meals": set })).unwrap();
        old.normalize();
        // Saved under `ai` only, and read from there.
        let v = serde_json::to_value(&old).unwrap();
        assert_eq!(v["ai"], set);
        assert!(set.as_object().unwrap().keys().all(|k| v["meals"].get(k).is_none()), "{}", v["meals"]);
        let mut again: Config = serde_json::from_value(v).unwrap();
        again.normalize();
        assert_eq!(again, old);
    }

    #[test]
    fn the_address_set_up_under_meals_is_everybodys() {
        let meals = serde_json::json!({ "address": "Hlavní 5, Praha", "place": "5, Hlavní, Praha, Česko", "lat": 50.01, "lon": 14.52 });
        let mut old: Config = serde_json::from_value(serde_json::json!({ "meals": meals })).unwrap();
        old.normalize();
        let at = Point { lat: 50.01, lon: 14.52 };
        assert_eq!(old.address, Address { text: "Hlavní 5, Praha".into(), place: "5, Hlavní, Praha, Česko".into(), at: Some(at) });
        // The coach looks for races around it, and its settings don't save it once more.
        let home = old.sport.coach.home.clone().unwrap();
        assert_eq!((home.at, home.country.as_str()), (at, "Česko"));
        let v = serde_json::to_value(&old).unwrap();
        assert!(v["sport"]["coach"].get("home").is_none() && meals.as_object().unwrap().keys().all(|k| v["meals"].get(k).is_none()), "{v}");
        let mut again: Config = serde_json::from_value(v).unwrap();
        again.normalize();
        assert_eq!(again, old);
        // One without a place on the map was none.
        let mut none: Config = serde_json::from_value(serde_json::json!({ "meals": { "address": "Praha", "lat": null, "lon": null, "place": "" } })).unwrap();
        none.normalize();
        assert!(none.address == Address::default() && none.sport.coach.home.is_none());
    }

    #[test]
    fn during_the_lock_the_agents_access_only_gets_stricter() {
        let c = Config::default();
        let locked = EditContext { locked: true };
        let with = |a| Config { agent_settings: a, ..c.clone() };
        assert!(c.check_update(&with(AgentSettings::Never), locked).is_ok());
        assert!(c.check_update(&with(AgentSettings::Always), locked).is_err());
        assert!(c.check_update(&with(AgentSettings::Always), EditContext { locked: false }).is_ok());
    }

    #[test]
    fn old_pause_access_carries_over() {
        let c: Config = serde_json::from_str(r#"{"pause_access": true, "pause_access_min": 15}"#).unwrap();
        assert!(c.break_access);
    }

    #[test]
    fn ask_what_now_defaults_off_and_is_editable() {
        assert!(!Config::default().ask_what_now);
        let mut missing: Config = serde_json::from_str("{}").unwrap();
        assert!(!missing.ask_what_now);
        missing.normalize();
        assert!(!missing.ask_what_now);
        assert_eq!(missing.agent_view()["ask_what_now"], false);
        let (next, changed) = missing.agent_patch(&serde_json::json!({ "ask_what_now": true })).unwrap();
        assert!(next.ask_what_now);
        assert_eq!(changed, vec!["ask_what_now".to_string()]);
        assert!(missing.check_update(&next, EditContext { locked: true }).is_ok());
    }
}
