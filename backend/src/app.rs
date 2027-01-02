//! Shared state, the ticker loop, reactions to timer events and Tauri commands.

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

use clockmanage_core::clock::{self, Ts, MIN};
use clockmanage_core::chrono::{self, Datelike, NaiveDate};
use clockmanage_core::config::{AgentSettings, BlockList, DayKind, EditContext, NightStart, SchemeVariant, ThemeMode, MAX_PLAN_AHEAD_DAYS, MAX_TIME_OFF_DAYS, WEEKDAYS};
use clockmanage_core::day::{fmt_change, fmt_day_min, fmt_min, same_name, worked_min, Event, Forecast, LockState, PlanBlock, QueuedSegment, SingleCfg};
use clockmanage_core::stats::{self, DayStats};
use clockmanage_core::view::{self, View};
use clockmanage_core::mcp::{McpHost, NightStartRequest, PlanRequest};
use clockmanage_core::ai::OWN_SERVICE;
use clockmanage_core::{Config, DayState};
use serde::Serialize;
use serde_json::{json, Value};

use crate::blocker::Blocker;
use crate::mcp_server::{McpServer, McpStatus};
use crate::phone_server::{PhoneServer, PhoneStatus};
use crate::sound::{self, Sound};
use crate::store::Store;
use crate::system;
use crate::{Host, TrayView, UiEvent, Updater};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;

/// The agent's "finish block" confirmation lives this long.
const FINISH_TOKEN_MS: i64 = 120_000;

pub struct FinishToken {
    token: String,
    block: String,
    until: Ts,
}

pub struct Inner {
    pub cfg: Config,
    pub day: DayState,
    pub force_emit: bool,
    pub last_emit_sec: i64,
    pub last_access_sec: i64,
    pub last_save: Ts,
    pub last_kill_note: Ts,
    /// The block list changed: re-apply it on the next tick, not on the 30 s check.
    pub resync: bool,
}

pub struct Shared {
    pub inner: Mutex<Inner>,
    pub store: Store,
    pub blocker: Mutex<Blocker>,
    /// The blocker's last result for the state; the snapshot never waits for the blocker itself.
    pub blocker_status: Mutex<crate::blocker::Status>,
    pub mcp: McpServer,
    pub phone: PhoneServer,
    pub updates: Box<dyn Updater>,
    pub host: Box<dyn Host>,
    pub admin: bool,
    pub overlay: Mutex<Option<Value>>,
    /// What the tray shows now: only what changes is set again.
    pub tray: Mutex<Option<TrayView>>,
    pub finish_token: Mutex<Option<FinishToken>>,
    /// Bundled Android APK + apk.json (version), served to paired phones for self-update.
    pub apk_dir: Option<std::path::PathBuf>,
    pub meals: Mutex<crate::meals::MealsRt>,
    pub sport: Mutex<crate::sport::SportRt>,
    pub coach: Mutex<crate::coach::CoachRt>,
    pub iphone: Mutex<crate::iphone::IphoneRt>,
    /// The PC's colours for the phone app (`set_phone_theme`), kept in `phone-theme.json`.
    pub phone_theme: Mutex<Option<Value>>,
    /// A development preview (`Paths::demo`): no blocking, autostart or servers.
    pub demo: bool,
}

#[derive(Serialize, Clone)]
pub struct Meta {
    pub admin: bool,
    pub version: &'static str,
    pub mcp: McpStatus,
    pub phone: PhoneStatus,
    pub blocker_error: Option<String>,
    pub blocking_applied: bool,
    /// Last disk write error (`config.json` / day log / `sport.json`), shown in the problem banner so failures are never silent.
    pub store_error: Option<String>,
    /// Active browser without managed URL policies `(exe_name, display_name)` detected during a lock.
    pub unmanaged_browser: Option<(String, String)>,
    pub sound: bool,
    pub overlay: bool,
    pub break_access: bool,
    /// With `break_access`: the breaks between the parts of a block open too.
    pub break_access_parts: bool,
    pub emergency_min: u32,
    pub lunch_min: u32,
    /// Segment types, so the "Отрезок" picker opens without a round trip.
    pub segments: Vec<clockmanage_core::config::SegmentType>,
    pub seed: String,
    pub theme_mode: ThemeMode,
    pub variant: SchemeVariant,
    pub mini_contrast: bool,
    pub data_dir: String,
    pub tz_offset_min: i32,
    pub tz: Option<String>,
    /// The interface language in force ("ru" | "en"): the setting, "auto" resolved.
    pub lang: &'static str,
    pub update: crate::UpdateStatus,
    /// Meals is on: its screen shows in the menu.
    pub meals: bool,
    /// Sport is on, the same.
    pub sport: bool,
}

#[derive(Serialize, Clone)]
pub struct Snapshot {
    pub view: View,
    pub meta: Meta,
}

impl Shared {
    pub fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn snapshot_locked(&self, g: &Inner, now: Ts) -> Snapshot {
        let blocker = self.blocker_status.lock().unwrap_or_else(|e| e.into_inner()).clone();
        Snapshot {
            view: view::build(&g.day, &g.cfg, now),
            meta: Meta {
                admin: self.admin,
                version: env!("CARGO_PKG_VERSION"),
                mcp: self.mcp.status.lock().unwrap().clone(),
                phone: self.phone.status(&g.cfg, self.apk_dir.as_deref()),
                blocker_error: blocker.error,
                blocking_applied: blocker.active,
                store_error: self.store.last_error(),
                unmanaged_browser: blocker.unmanaged_browser,
                sound: g.cfg.sound,
                overlay: g.cfg.overlay,
                break_access: g.cfg.break_access,
                break_access_parts: g.cfg.break_access_parts,
                emergency_min: g.cfg.emergency_min,
                lunch_min: g.day.timing.lunch_min,
                segments: g.cfg.segments.clone(),
                seed: g.cfg.appearance.seed.clone(),
                theme_mode: g.cfg.appearance.mode,
                variant: g.cfg.appearance.variant,
                mini_contrast: g.cfg.appearance.mini_contrast,
                data_dir: self.store.dir.display().to_string(),
                tz_offset_min: g.cfg.tz_offset_at(now),
                tz: g.cfg.tz.clone(),
                lang: clockmanage_core::i18n::get().key(),
                update: self.updates.status(),
                meals: g.cfg.meals.enabled,
                sport: g.cfg.sport.enabled,
            },
        }
    }

    pub fn snapshot(&self) -> Snapshot {
        let g = self.lock();
        self.snapshot_locked(&g, clock::now_ts())
    }

    fn save_day(&self, g: &mut Inner, now: Ts) {
        g.day.saved_at = now;
        g.last_save = now;
        self.store.save_day(&g.day);
    }

    /// Run a state change, persist and broadcast it.
    pub fn mutate<T>(&self, f: impl FnOnce(&mut Inner, Ts) -> Result<T, String>) -> Result<T, String> {
        let now = clock::now_ts();
        let (res, snap) = {
            let mut g = self.lock();
            let res = f(&mut g, now);
            if res.is_ok() {
                self.save_day(&mut g, now);
            }
            (res, self.snapshot_locked(&g, now))
        };
        self.host.state(&snap);
        self.phone.notify_state();
        self.update_tray(&snap.view);
        res
    }

    pub fn notify(&self, title: &str, body: &str) {
        self.host.notify(title, body);
    }

    pub(crate) fn play(&self, s: Sound) {
        if self.lock().cfg.sound && !self.demo {
            sound::play(s);
        }
    }

    pub fn show_overlay(&self, payload: Value) {
        // The nap alarm shows even with cards turned off: it is the alarm clock.
        let forced = payload.get("force").and_then(Value::as_bool).unwrap_or(false);
        if !self.lock().cfg.overlay && !forced {
            return;
        }
        let passive = payload.get("passive").and_then(Value::as_bool).unwrap_or(false);
        // A passive notice ("Nope", a break) never covers a card waiting for the user: "Start
        // part 2", "I'm up" or the block line would vanish with it.
        let gym = {
            let mut cur = self.overlay.lock().unwrap_or_else(|e| e.into_inner());
            let waiting = cur.as_ref().is_some_and(|p| !p.get("passive").and_then(Value::as_bool).unwrap_or(false)) && self.host.overlay_visible();
            if passive && waiting {
                return;
            }
            let was = cur.replace(payload.clone());
            waiting && was.is_some_and(|p| p["kind"] == "gym") && payload["kind"] != "gym"
        };
        if gym {
            crate::sport::covered(self);
        }
        self.host.show_overlay(&payload, passive);
    }

    /// The kind of the card on the screen that waits for an answer.
    pub(crate) fn waiting_card(&self) -> Option<String> {
        if !self.host.overlay_visible() {
            return None;
        }
        let cur = self.overlay.lock().unwrap_or_else(|e| e.into_inner());
        let card = cur.as_ref().filter(|p| !p["passive"].as_bool().unwrap_or(false))?;
        card["kind"].as_str().map(str::to_owned)
    }

    /// End of a nap: the overlay that only "Встал" closes (the ticker rings meanwhile).
    fn wake_overlay(&self, name: &str, over_ms: i64) {
        self.show_overlay(json!({
            "kind": "wake", "passive": false, "force": true,
            "title": tr("app_wake_up"),
            "text": if over_ms > 0 { tr!("app_ended_ago", over_ms = fmt_dur(over_ms), name = name) } else { tr!("app_is_over", name = name) },
            "action": tr("app_im_up"),
        }));
    }

    /// Getting ready for a nap is over: "Лёг" starts the countdown (nothing starts by itself).
    fn prep_overlay(&self, name: &str, over_ms: i64) {
        self.show_overlay(json!({
            "kind": "prep", "passive": false,
            "title": tr("app_time_to_lie_down"),
            "text": if over_ms > 0 {
                tr!("app_getting_ready_has_run_longer_starts", over_ms = fmt_dur(over_ms), name = name)
            } else {
                tr!("app_times_up_for_getting_ready_and", name = name)
            },
            "action": tr("app_in_bed"),
        }));
    }

    /// End of another segment: "Закончил" or keep going.
    fn segment_overlay(&self, name: &str, over_ms: i64, v: &View) {
        self.show_overlay(json!({
            "kind": "segment", "passive": false,
            "title": if over_ms > 0 { format!("{name}: +{}", fmt_dur(over_ms)) } else { tr!("app_is_over", name = name) },
            "text": if v.phase.queue.is_empty() { v.phase.subtitle.clone() } else { tr!("view_then", v = v.phase.queue.join(" → ")) },
            "action": tr!("app_done_with", name = name.to_lowercase()),
        }));
    }

    /// Playful "no-no-no" finger wag over the screen when something blocked is opened.
    pub fn nope(&self, text: &str) {
        self.play(Sound::Nope);
        self.show_overlay(json!({
            "kind": "nope", "passive": true, "auto_hide_ms": 3000,
            "title": tr("app_nope"), "text": text,
        }));
    }

    /// Something was changed by the agent through MCP or from the phone, not in this window:
    /// say so in the UI.
    pub fn notice(&self, title: &str, text: &str) {
        self.host.event(UiEvent::Agent { title: title.into(), text: text.into() });
        self.notify(title, text);
    }

    pub fn update_tray(&self, v: &View) {
        let (label, enabled) = if v.can.resume {
            (tr("app_resume"), true)
        } else if v.can.pause {
            (tr("day_pause"), true)
        } else if v.phase.kind == "await" || v.phase.kind == "lunch" {
            (tr("app_start_the_next_part"), true)
        } else if v.can.lay_down {
            (tr("app_in_bed"), true)
        } else if v.can.back_start && !v.phase.alarm {
            (tr("app_start_the_next_part"), true)
        } else if v.can.end_segment {
            (if v.phase.alarm { tr("app_im_up") } else { tr("app_end_the_segment") }, true)
        } else if v.can.start_day {
            // At night the day starts only from the app window, with a confirmation.
            (tr("app_start_day"), !v.can.night_start)
        } else {
            (tr("day_pause"), false)
        };
        let quit = if !v.lock.base {
            tr("app_quit")
        } else if v.lock.reason == "autolock" {
            tr("app_quit_is_unavailable_during_the_autolock")
        } else if v.lock.focus_until.is_some() && v.lock.reason != "study" {
            tr("app_quit_is_unavailable_until_the_focus")
        } else {
            tr("app_quit_is_unavailable_during_study")
        };
        let next = TrayView {
            action: label.into(),
            enabled,
            quit: quit.into(),
            quit_enabled: !v.lock.base,
            tip: tray_tooltip(v),
            open: tr("app_open").into(),
            mini: tr("app_mini_timer").into(),
        };
        // No lock may be held while the host sets it: it hands the setters to its UI thread.
        let prev = {
            let mut shown = self.tray.lock().unwrap_or_else(|e| e.into_inner());
            if shown.as_ref() == Some(&next) {
                return;
            }
            shown.replace(next.clone())
        };
        self.host.tray(prev.as_ref(), &next);
    }

    /// Quitting from the tray: refused (`Err` with the reason) while a lock holds; otherwise the
    /// system is let go and the shell may exit.
    pub fn quit(&self) -> Result<(), String> {
        let snap = self.snapshot();
        if snap.view.lock.base {
            let reason = snap.view.lock.reason.as_str();
            return Err(match snap.view.lock.focus_until {
                // During the day's own lock (the study day, the autolock) name that one.
                Some(u) if reason != "study" && reason != "autolock" => {
                    tr!("tray_a_focus_lock_runs_until_only", clockmanage_core = clock::hm(u, snap.meta.tz_offset_min))
                }
                _ if reason == "autolock" => tr!("tray_the_autolock_is_on_it_lifts"),
                _ => tr!("tray_a_study_day_is_running_the"),
            });
        }
        if !self.demo {
            let mut b = self.blocker.lock().unwrap_or_else(|e| e.into_inner());
            b.sync(None, true, false);
            b.sync_launch_guard(None, false);
        }
        let _ = std::fs::remove_file(self.store.dir.join("guard.beat"));
        self.mcp.stop();
        Ok(())
    }

    /// The paired iPhone gets a notification too (it can't count the day by itself in the
    /// background), in place of the last one with this `tag`. Off the caller's thread: it goes
    /// over the internet.
    pub(crate) fn push_iphone(self: &Arc<Self>, title: &str, body: &str, tag: &str) {
        if self.lock().cfg.iphone.subscription.is_none() {
            return;
        }
        let (s, payload) = (self.clone(), json!({ "title": title, "body": body, "tag": tag }).to_string());
        // A phone without a network at the gym doesn't get the reminders after the workout.
        let ttl = if tag == "sport" { 900 } else { 7200 };
        std::thread::spawn(move || {
            if let Err(e) = crate::iphone::push(&s, &payload, ttl) {
                eprintln!("iphone push: {e}");
            }
        });
    }

    fn react(self: &Arc<Self>, events: &[Event], snap: &Snapshot) {
        let v = &snap.view;
        // The last block closes the day in the same tick: one card asks for its line.
        let day_done = events.iter().any(|e| matches!(e, Event::DayCompleted { .. }));
        let closed_block = events.iter().find_map(|e| match e {
            Event::BlockCompleted { block, .. } => Some(*block),
            _ => None,
        });
        for e in events {
            match e {
                Event::WorkEnded { block_done: false, block_name, part, parts } => {
                    self.play(Sound::BreakStart);
                    let brk = if v.phase.kind == "break" { v.phase.dur_ms / MIN } else { 0 };
                    let body = if *parts > 0 {
                        tr!("app_part_of_done_break_min", block_name = block_name, part = part, parts = parts, brk = brk)
                    } else {
                        tr!("app_round_done_break_min", part = part, brk = brk)
                    };
                    self.notify(tr("view_break"), &body);
                    self.show_overlay(json!({
                        "kind": "break", "passive": true, "auto_hide_ms": 5200,
                        "title": tr("view_break"), "text": body,
                    }));
                }
                Event::WorkEnded { block_done: true, .. } => {}
                Event::BlockCompleted { block, block_name, work_ms, pauses, pause_ms } => {
                    self.play(Sound::Done);
                    let facts = tr!(
                        "app_of_work_pauses",
                        work_ms = fmt_dur(*work_ms),
                        pauses = pauses,
                        extra = if *pauses > 0 { format!(" ({})", fmt_dur(*pause_ms)) } else { String::new() },
                    );
                    self.notify(&tr!("app_block_closed", block_name = block_name), tr("app_what_was_boring_what_distracted_you"));
                    if day_done {
                        continue;
                    }
                    self.show_overlay(json!({
                        "kind": "block", "passive": false,
                        "title": tr!("app_closed", block_name = block_name),
                        "text": facts,
                        "ask_note": true, "block": block,
                    }));
                }
                Event::DayCompleted { work_ms } => {
                    let tail = if v.lock.blocked { tr("app_the_focus_lock_goes_on") } else { tr("app_the_lock_is_off") };
                    self.notify(tr("view_day_closed"), &tr!("app_of_study", work_ms = fmt_dur(*work_ms), tail = tail));
                    let mut card = json!({
                        "kind": "day", "passive": false,
                        "title": tr("view_day_closed"),
                        "text": tr!("app_of_study", work_ms = fmt_dur(*work_ms), tail = tail),
                    });
                    if let Some(b) = closed_block {
                        card["ask_note"] = json!(true);
                        card["block"] = json!(b);
                    }
                    self.show_overlay(card);
                }
                Event::BreakEnded { next_name, next_part, next_parts, lunch } => {
                    self.play(Sound::Alarm);
                    let action = start_label(next_name, *next_part, *next_parts);
                    self.notify(if *lunch { tr("day_lunch_over") } else { tr("view_break_over") }, &tr!("app_press_the_lock_is_still_on", action = action));
                    self.push_iphone(if *lunch { tr("day_lunch_over") } else { tr("view_break_over") }, &action, "day");
                    self.show_overlay(json!({
                        "kind": "await", "passive": false,
                        "title": if *lunch { tr("day_lunch_over") } else { tr("view_break_over") },
                        "text": if *next_parts > 0 { tr!("app_part_of", next_name = next_name, next_part = next_part, next_parts = next_parts) } else { tr!("app_round", next_part = next_part) },
                        "action": action,
                    }));
                }
                Event::AwaitReminder { waiting_ms, next_name, next_part, next_parts } => {
                    self.play(Sound::Alarm);
                    let action = start_label(next_name, *next_part, *next_parts);
                    self.show_overlay(json!({
                        "kind": "await", "passive": false,
                        "title": tr!("app_waiting_for", waiting_ms = fmt_dur(*waiting_ms)),
                        "text": if *next_parts > 0 { tr!("app_part_of", next_name = next_name, next_part = next_part, next_parts = next_parts) } else { tr!("app_round", next_part = next_part) },
                        "action": action,
                    }));
                }
                Event::PauseReminder { paused_ms } => {
                    self.play(Sound::Ping);
                    self.notify(tr("app_youre_paused"), &tr!("app_already_the_timer_is_waiting_for", paused_ms = fmt_dur(*paused_ms)));
                }
                Event::EmergencyEnded => {
                    self.play(Sound::Ping);
                    self.notify(tr("app_emergency_access_is_over"), tr("app_lock_back_on_text"));
                }
                Event::FocusEnded => {
                    self.play(Sound::Ping);
                    let text = if !v.lock.base {
                        tr("app_the_lock_is_off")
                    } else if v.lock.reason == "single" {
                        tr("app_the_lock_for_the_timer_goes")
                    } else if v.autolock.as_ref().is_some_and(|a| a.on) {
                        if v.lock.blocked { tr("app_the_autolock_goes_on") } else { tr("app_the_autolock_goes_on_access") }
                    } else if v.lock.blocked {
                        tr("app_the_study_lock_goes_on")
                    } else {
                        tr("app_the_study_lock_goes_on_access")
                    };
                    self.notify(tr("app_the_focus_lock_is_over"), text);
                }
                Event::DayEndReached => {
                    self.play(Sound::Done);
                    if v.lock.blocked {
                        self.notify(&tr!("app_the_study_day_is_over", day_end = v.day_end), tr("app_the_focus_lock_goes_on"));
                    } else {
                        self.notify(&tr!("app_day_end_lock_off", day_end = v.day_end), tr("app_the_study_day_ended_on_time"));
                    }
                }
                Event::SegmentWarning { name, left_ms } => {
                    self.play(Sound::Ping);
                    let text = tr!("app_left", left_ms = fmt_dur(*left_ms), name = name);
                    self.notify(tr("app_ending_soon"), &text);
                    self.push_iphone(tr("app_ending_soon"), &text, "day");
                    self.show_overlay(json!({ "kind": "break", "passive": true, "auto_hide_ms": 4200, "title": tr("app_ending_soon"), "text": text }));
                }
                Event::SegmentEnded { name, alarm: true } => {
                    // The nap alarm: the ticker keeps ringing until "Встал".
                    self.notify(&tr!("app_is_over_get_up", name = name), tr("app_the_alarm_rings_until_you_press"));
                    self.wake_overlay(name, 0);
                }
                Event::SegmentEnded { name, alarm: false } => {
                    // It ended by itself: the next queued one runs, or the part waits for a press.
                    self.play(Sound::Alarm);
                    if v.phase.kind == "segment" {
                        let text = tr!("app_next_segment", name = v.phase.title, minutes = v.phase.minutes);
                        self.notify(&tr!("app_is_over", name = name), &text);
                        self.push_iphone(&tr!("app_is_over", name = name), &text, "day");
                        self.show_overlay(json!({ "kind": "break", "passive": true, "auto_hide_ms": 5200, "title": tr!("app_is_over", name = name), "text": text }));
                    } else {
                        let next = v.phase.subtitle.clone();
                        self.notify(&tr!("app_is_over", name = name), &tr!("app_start_when_youre_back", next = next));
                        self.push_iphone(&tr!("app_is_over", name = name), &tr!("app_start_when_youre_back", next = next), "day");
                        self.show_overlay(json!({
                            "kind": "await", "passive": false,
                            "title": tr!("app_is_over", name = name),
                            "text": next,
                            "action": tr("app_start_the_next_part"),
                            "extend": v.can.extend_ended,
                        }));
                    }
                }
                Event::SegmentOverrun { name, alarm, over_ms } => {
                    let title = tr!("app_over", over_ms = fmt_dur(*over_ms), name = name);
                    if *alarm {
                        self.notify(&title, tr("app_get_up_the_alarm_wont_stop"));
                        self.wake_overlay(name, *over_ms);
                    } else {
                        self.play(Sound::Alarm);
                        self.notify(&title, tr("app_press_done_when_youre_back"));
                        self.segment_overlay(name, *over_ms, &snap.view);
                    }
                }
                Event::SegmentPrepOver { name, over_ms } => {
                    self.play(Sound::Ping);
                    self.notify(tr("app_time_to_lie_down"), &tr!("app_times_up_for_getting_ready_press", name = name.to_lowercase()));
                    self.prep_overlay(name, *over_ms);
                }
                Event::SegmentLong { name, elapsed_ms } => {
                    // A stopwatch segment: no alarm, just a quiet word that it is still on.
                    self.notify(&tr!("app_has_run_for", elapsed_ms = fmt_dur(*elapsed_ms), name = name), tr("app_untimed_press_done_when_youre_back"));
                }
                Event::AutoLockSoon { left_ms, at } => {
                    self.play(Sound::Ping);
                    let min = (left_ms + MIN - 1) / MIN;
                    let time = clock::hm(*at, snap.meta.tz_offset_min);
                    self.notify(&tr!("app_lock_in_min", min = min), &tr!("app_at_the_block_list_goes_on_unless", time = time));
                }
                Event::AutoLockOn { .. } => {
                    self.play(Sound::Ping);
                    self.notify(tr("app_autolock_on"), tr("app_the_day_hasnt_started_the_block_list"));
                }
                Event::AskWhatNow => {
                    self.play(Sound::Ping);
                    let types = self.lock().cfg.segments.iter().map(|t| json!({ "name": t.name, "minutes": t.minutes })).collect::<Vec<_>>();
                    self.notify(tr("app_what_now"), tr("app_a_block_closed_10_minutes_ago"));
                    self.show_overlay(json!({
                        "kind": "ask", "passive": false, "title": tr("app_what_now"),
                        "text": tr("app_what_now_pick_timer"),
                        "types": types,
                    }));
                }
            }
        }
    }
}

fn start_label(name: &str, part: u32, parts: u32) -> String {
    if parts == 0 {
        tr!("app_start_round", part = part)
    } else if part == 1 {
        tr!("app_start", name = name)
    } else {
        tr!("app_start_part", part = part)
    }
}

/// "DiscordPTB.exe" -> "Discord", "steam.exe" -> "Steam". One app may run several processes.
pub fn app_display_name(exe: &str) -> String {
    let base = exe.rsplit(['\\', '/']).next().unwrap_or(exe);
    let stem = base.strip_suffix(".exe").or_else(|| base.strip_suffix(".EXE")).unwrap_or(base);
    let lower = stem.to_lowercase();
    let known = [
        ("telegram", "Telegram"),
        ("ayugram", "AyuGram"),
        ("discord", "Discord"),
        ("steam", "Steam"),
        ("twitch", "Twitch"),
        ("spotify", "Spotify"),
        ("epicgameslauncher", "Epic Games"),
        ("riotclient", "Riot"),
    ];
    if let Some((_, name)) = known.iter().find(|(k, _)| lower.starts_with(k)) {
        return name.to_string();
    }
    let mut c = stem.chars();
    match c.next() {
        Some(f) => f.to_uppercase().chain(c).collect(),
        None => stem.to_string(),
    }
}

pub fn fmt_dur(ms: i64) -> String {
    let m = (ms.max(0) + 30_000) / MIN;
    match (m / 60, m % 60) {
        (0, m) => tr!("app_min", m = m),
        (h, 0) => tr!("app_h", h = h),
        (h, m) => tr!("app_h_min", h = h, m = m),
    }
}

fn mmss(ms: i64) -> String {
    let s = (ms.max(0) + 999) / 1000;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{:02}:{:02}", s / 60, s % 60)
    }
}

fn tray_tooltip(v: &View) -> String {
    let p = &v.phase;
    let head = match p.kind.as_str() {
        "work" | "break" | "lunch_break" => {
            format!("{} — {}{}", p.title, mmss(p.remaining_ms), if p.paused { tr("app_paused") } else { "" })
        }
        "segment" if p.prep => tr!("app_getting_ready", title = p.title, extra = if p.remaining_ms < 0 { tr!("mini_time_to_lie_down") } else { mmss(p.remaining_ms) }),
        "segment" if p.stopwatch => tr!("app_untimed", title = p.title, elapsed_ms = mmss(p.elapsed_ms)),
        "segment" if p.remaining_ms < 0 => tr!("app_tray_segment_over", title = p.title, p = mmss(-p.remaining_ms)),
        "segment" => format!("{} — {}", p.title, mmss(p.remaining_ms)),
        _ => p.title.clone(),
    };
    let lock = if v.lock.blocked { tr("app_lock_on") } else if v.lock.base { tr("app_access_open_for_now") } else { tr("app_no_lock") };
    format!("ClockManage\n{head}\n{lock}")
}

// ---------------- day rollover & ticker ----------------

fn today_str(now: Ts, cfg: &Config) -> String {
    clock::local_date(now, cfg.tz_spec()).format("%Y-%m-%d").to_string()
}

/// True only while a live phase is actively counting (not Idle, Done, or Paused): periodic
/// crash-recovery saves run only then so an idle PC does not fsync every 10 seconds.
fn day_ticking(day: &DayState) -> bool {
    day.pause.is_none() && !matches!(day.phase, clockmanage_core::day::Phase::Idle | clockmanage_core::day::Phase::Done)
}

/// Load (or create) today's day, closing a day left open from an earlier date.
pub fn load_today(store: &Store, cfg: &Config, now: Ts) -> DayState {
    let today = today_str(now, cfg);
    if let Some(mut old) = store.last_other_day(&today) {
        // Yesterday's day end was moved past midnight and is still ahead: it is still "today".
        if old.is_live(now, cfg) {
            old.restore(now, cfg);
            return old;
        }
        if old.pause.is_some() || !matches!(old.phase, clockmanage_core::day::Phase::Idle | clockmanage_core::day::Phase::Done) {
            let end = old.saved_at;
            old.finalize(end);
            store.save_day(&old);
        }
    }
    let mut day = match store.load_day(&today) {
        Some(mut d) => {
            d.restore(now, cfg);
            d
        }
        None => DayState::new(now, cfg),
    };
    // A focus lock started yesterday may still be running.
    if let Some(old) = store.last_other_day(&today) {
        day.carry_focus(&old, now, cfg);
    }
    day
}

/// What the system should be held to. The ticker hands it over every tick; the enforcer
/// applies it on its own thread, so hosts, DNS, policies and process scans never hold the timer.
#[derive(Clone, PartialEq)]
struct Want {
    blocked: bool,
    sites: Vec<String>,
    apps: Vec<String>,
    restart_ff: bool,
    /// For the "closed until …" notice.
    reason: String,
    focus_until: Option<Ts>,
    tz: clock::TzSpec,
}

#[derive(Default)]
struct Handover {
    want: Option<Want>,
    resync: bool,
}

type HandoverCell = Arc<(Mutex<Handover>, Condvar)>;

pub fn spawn_ticker(shared: Arc<Shared>) {
    let cell: HandoverCell = Arc::default();
    let (s, c) = (shared.clone(), cell.clone());
    if !shared.demo {
        std::thread::Builder::new()
            .name("enforcer".into())
            .spawn(move || enforcer(s, c))
            .expect("spawn enforcer");
    }
    std::thread::Builder::new()
        .name("ticker".into())
        .spawn(move || ticker(shared, cell))
        .expect("spawn ticker");
}

/// The moment (ms within a second) the shown time changes: the timer's own seconds, not the
/// wall clock's. Ticking on wall seconds showed a fresh "25:00" for up to two seconds.
fn display_anchor(p: &view::PhaseView, now: Ts) -> Ts {
    let at = match p.kind.as_str() {
        "segment" if p.stopwatch => now - p.elapsed_ms,
        "work" | "break" | "lunch_break" | "segment" => now + p.remaining_ms,
        "lunch" => now - p.elapsed_ms,
        "await" => now - p.waiting_ms,
        _ => 0,
    };
    at.rem_euclid(1000)
}

fn ticker(shared: Arc<Shared>, cell: HandoverCell) {
    let mut last_blocked: Option<bool> = None;
    let mut last_tray: Ts = 0;
    let mut last_ring: Ts = 0;
    let mut nap_ms: i64 = 0;
    loop {
        std::thread::sleep(Duration::from_millis(nap_ms as u64));
        let now = clock::now_ts();
        let (events, snap, emit, notify_phone, want, resync) = {
            let mut g = shared.lock();
            let g = &mut *g;
            let resync = std::mem::take(&mut g.resync);
            if g.cfg.tz.is_some() {
                let off = g.cfg.tz_offset_at(now);
                if g.cfg.tz_offset_min != off {
                    g.cfg.tz_offset_min = off;
                    g.force_emit = true;
                }
            }
            if !g.day.is_live(now, &g.cfg) {
                g.day.finalize(now);
                shared.store.save_day(&g.day);
                let prev = std::mem::replace(&mut g.day, DayState::new(now, &g.cfg));
                g.day.carry_focus(&prev, now, &g.cfg);
                // `|` not `||`: both run.
                if g.cfg.drop_overrides_through(g.day.date) | g.cfg.apply_autolock_next(g.day.date) {
                    shared.store.save_config(&g.cfg);
                }
                g.force_emit = true;
            }
            let events = g.day.tick(now, &g.cfg);
            if !events.is_empty() || (day_ticking(&g.day) && now - g.last_save > 10_000) {
                shared.save_day(g, now);
            }
            let mut snap = shared.snapshot_locked(g, now);
            let blocked = snap.view.lock.blocked;
            if last_blocked.is_some() && last_blocked != Some(blocked) {
                let text = if blocked { tr!("app_tray_lock_on") } else { tr!("app_lock_off", reason = snap.view.lock.reason) };
                g.day.log(now, "lock", text);
                g.force_emit = true;
                snap = shared.snapshot_locked(g, now);
            }
            last_blocked = Some(blocked);
            // The timer and an open access ("back in 04:12") each change on their own second.
            let anchor = display_anchor(&snap.view.phase, now);
            let access = snap.view.lock.until.map(|u| u.rem_euclid(1000));
            let sec = (now - anchor).div_euclid(1000);
            let access_sec = access.map(|a| (now - a).div_euclid(1000)).unwrap_or(0);
            let notify_phone = g.force_emit || !events.is_empty();
            let emit = notify_phone || sec != g.last_emit_sec || access_sec != g.last_access_sec;
            g.force_emit = false;
            g.last_emit_sec = sec;
            g.last_access_sec = access_sec;
            // Wake right after the next change of either, and at least 5 times a second.
            let wait = |a: Ts| 1000 - (now - a).rem_euclid(1000) + 3;
            nap_ms = wait(anchor).min(access.map(wait).unwrap_or(1000)).min(200);
            let want = Want {
                blocked,
                sites: g.cfg.blocklist.sites.clone(),
                apps: g.cfg.blocklist.apps.clone(),
                restart_ff: g.cfg.restart_firefox,
                reason: snap.view.lock.reason.clone(),
                focus_until: snap.view.lock.focus_until,
                tz: g.cfg.tz_spec(),
            };
            (events, snap, emit, notify_phone, want, resync)
        };
        {
            let (m, cv) = &*cell;
            let mut h = m.lock().unwrap_or_else(|e| e.into_inner());
            if h.want.as_ref() != Some(&want) || resync {
                h.want = Some(want);
                h.resync |= resync;
                cv.notify_one();
            }
        }

        if emit {
            shared.host.state(&snap);
        }
        if notify_phone {
            shared.phone.notify_state();
        }
        if !events.is_empty() {
            shared.react(&events, &snap);
        }
        // Nap over: the alarm rings back to back until "Встал" — even with sounds turned off,
        // it is the alarm clock.
        let p = &snap.view.phase;
        if !shared.demo && p.kind == "segment" && p.alarm && !p.prep && !p.stopwatch && p.remaining_ms <= 0 && now - last_ring >= 3_400 {
            last_ring = now;
            sound::play(Sound::Alarm);
        }
        if emit && now - last_tray >= 900 {
            last_tray = now;
            shared.update_tray(&snap.view);
        }
    }
}

/// Holds the system to what the ticker wants: the hosts section and browser policies, the
/// launch guard, closing blocked apps, the finger wag on a blocked tab.
fn enforcer(shared: Arc<Shared>, cell: HandoverCell) {
    let mut seen: Option<Want> = None;
    let mut last_blocked: Option<bool> = None;
    let mut last_verify: Ts = 0;
    let mut last_kill: Ts = 0;
    let mut last_nope: Ts = 0;
    let mut last_tab_check: Ts = 0;
    let mut last_ub_check: Ts = 0;
    let mut last_tab_hit: Option<(String, Ts)> = None;
    let mut last_beat: Ts = 0;
    let mut last_beat_blocked = false;
    let mut last_attempts: Ts = 0;
    loop {
        let (want, resync) = {
            let (m, cv) = &*cell;
            let mut h = m.lock().unwrap_or_else(|e| e.into_inner());
            if h.want == seen && !h.resync {
                h = cv.wait_timeout(h, Duration::from_millis(200)).unwrap_or_else(|e| e.into_inner()).0;
            }
            (h.want.clone(), std::mem::take(&mut h.resync))
        };
        let Some(want) = want else { continue };
        seen = Some(want.clone());
        let now = clock::now_ts();
        let blocked = want.blocked;

        // Apply on change, verify/repair every 30 s.
        if last_blocked != Some(blocked) || now - last_verify > 30_000 || resync {
            let (note, status) = {
                let mut b = shared.blocker.lock().unwrap_or_else(|e| e.into_inner());
                let note = b.sync(blocked.then_some(want.sites.as_slice()), last_blocked.is_none(), want.restart_ff);
                (note, b.status())
            };
            let changed = {
                let mut cur = shared.blocker_status.lock().unwrap_or_else(|e| e.into_inner());
                let prev_ub = if blocked { cur.unmanaged_browser.clone() } else { None };
                let changed = cur.error != status.error || cur.active != status.active || cur.unmanaged_browser != prev_ub;
                *cur = crate::blocker::Status { unmanaged_browser: prev_ub, ..status };
                changed
            };
            if changed {
                shared.lock().force_emit = true;
            }
            if let Some(n) = note {
                shared.lock().day.log(now, "firefox", n.clone());
                shared.notify("Firefox", &n);
            }
            let restart_ff_now = {
                let mut b = shared.blocker.lock().unwrap_or_else(|e| e.into_inner());
                b.sync_launch_guard(blocked.then_some(want.apps.as_slice()), last_blocked == Some(blocked));
                b.take_firefox_restart()
            };
            if restart_ff_now {
                // Takes seconds (waits for Firefox to close and come back): never on this thread.
                let s = shared.clone();
                std::thread::spawn(move || {
                    let text = match crate::blocker::restart_firefox() {
                        Ok(()) => tr!("app_firefox_was_restarted_so_the_lock"),
                        Err(e) => tr!("app_couldnt_restart_firefox_restart_it_by", e = e),
                    };
                    s.lock().day.log(clock::now_ts(), "firefox", text.clone());
                    s.notify("Firefox", &text);
                });
            }
            last_verify = now;
            last_blocked = Some(blocked);
        }
        if blocked && now - last_kill >= 1_000 {
            last_kill = now;
            let killed = shared.blocker.lock().unwrap_or_else(|e| e.into_inner()).kill_apps(&want.apps);
            if !killed.is_empty() {
                let mut names: Vec<String> = vec![];
                for k in &killed {
                    let n = app_display_name(k);
                    if !names.contains(&n) {
                        names.push(n);
                    }
                }
                if now - last_nope > 3_000 {
                    last_nope = now;
                    shared.nope(&tr!("app_after_studying", v = names.join(", ")));
                }
                let mut g = shared.lock();
                g.day.log(now, "app_killed", tr!("app_closed_list", v = killed.join(", ")));
                if now - g.last_kill_note > 20_000 {
                    g.last_kill_note = now;
                    drop(g);
                    let (title, until) = match want.focus_until {
                        _ if want.reason == "autolock" => (tr("app_autolock_on"), tr!("app_locked_until_start_day")),
                        Some(u) if want.reason != "study" => (tr("app_focus_lock"), tr!("app_locked_until", clock = clock::hm(u, want.tz))),
                        _ => (tr("app_study_time"), tr!("app_locked_until_the_days_blocks_are")),
                    };
                    shared.notify(title, &tr!("app_is_closed", v = killed.join(", "), until = until));
                }
            }
        }

        // Launch guard: heartbeat tells it the lock is live; it reports stopped launches back.
        if now - last_beat >= 4_000 || last_beat_blocked != blocked {
            last_beat = now;
            last_beat_blocked = blocked;
            let beat = shared.store.dir.join("guard.beat");
            if blocked {
                let _ = std::fs::write(&beat, now.to_string());
            } else {
                let _ = std::fs::remove_file(&beat);
            }
        }
        if now - last_attempts >= 400 {
            last_attempts = now;
            let dir = shared.store.dir.join("attempts");
            if let Ok(rd) = std::fs::read_dir(&dir) {
                let mut names: Vec<String> = vec![];
                for e in rd.flatten() {
                    let exe = std::fs::read_to_string(e.path()).unwrap_or_default();
                    let _ = std::fs::remove_file(e.path());
                    let n = app_display_name(exe.trim());
                    if !n.is_empty() && !names.contains(&n) {
                        names.push(n);
                    }
                }
                if !names.is_empty() {
                    shared.lock().day.log(now, "app_blocked", tr!("app_kept_from_starting", v = names.join(", ")));
                    if now - last_nope > 1_500 {
                        last_nope = now;
                        shared.nope(&tr!("app_after_studying", v = names.join(", ")));
                    }
                }
            }
        }

        // Foreground browser tab showing a blocked site -> wag a finger (once per site per 20 s).
        // Also detect browsers whose URL policies ClockManage cannot write (DoH bypass risk).
        if blocked && now - last_tab_check >= 800 {
            last_tab_check = now;
            let (hit, unmanaged) = {
                let b = shared.blocker.lock().unwrap_or_else(|e| e.into_inner());
                (b.blocked_tab(&want.sites), b.unmanaged_browser())
            };
            let unmanaged = unmanaged.filter(|(exe, _)| !want.apps.iter().any(|a| a.eq_ignore_ascii_case(exe)));
            if let Some(ub) = unmanaged {
                let changed = {
                    let mut cur = shared.blocker_status.lock().unwrap_or_else(|e| e.into_inner());
                    if cur.unmanaged_browser.as_ref() != Some(&ub) {
                        cur.unmanaged_browser = Some(ub);
                        true
                    } else {
                        false
                    }
                };
                if changed {
                    shared.lock().force_emit = true;
                }
            } else if now - last_ub_check >= 5_000 {
                // The warning stays while that browser runs (it may be just behind another
                // window), and goes once it is closed.
                last_ub_check = now;
                let shown = shared.blocker_status.lock().unwrap_or_else(|e| e.into_inner()).unmanaged_browser.clone();
                let gone = shown.filter(|(exe, _)| !shared.blocker.lock().unwrap_or_else(|e| e.into_inner()).exe_running(exe));
                if let Some((exe, _)) = gone {
                    let mut cur = shared.blocker_status.lock().unwrap_or_else(|e| e.into_inner());
                    if cur.unmanaged_browser.as_ref().is_some_and(|(e, _)| *e == exe) {
                        cur.unmanaged_browser = None;
                        drop(cur);
                        shared.lock().force_emit = true;
                    }
                }
            }
            match hit {
                Some(site) if last_tab_hit.as_ref().map(|(s, t)| s != &site || now - t > 20_000).unwrap_or(true) => {
                    last_tab_hit = Some((site.clone(), now));
                    last_nope = now;
                    shared.lock().day.log(now, "site_attempt", tr!("app_tried_to_open", site = site));
                    shared.nope(&tr!("app_site_after_studying", site = site));
                }
                _ => {}
            }
        } else if !blocked {
            let mut cur = shared.blocker_status.lock().unwrap_or_else(|e| e.into_inner());
            if cur.unmanaged_browser.is_some() {
                cur.unmanaged_browser = None;
                drop(cur);
                shared.lock().force_emit = true;
            }
        }
    }
}

// ---------------- MCP bridge ----------------

/// What MCP calls reach, and the run of the meal agent they come from (`None`: the coach or the user's own assistant).
pub struct McpBridge(pub Arc<Shared>, pub Option<u64>);

impl McpHost for McpBridge {
    fn session_state(&self) -> Value {
        let s = self.0.snapshot();
        let v = s.view;
        json!({
            "date": v.date,
            "day": if v.completed { "completed" } else if v.started { "started" } else { "not_started" },
            "study_day": v.study_day,
            "profile": v.kind,
            "mode": v.mode,
            "phase": v.phase.kind,
            "title": v.phase.title,
            "subtitle": v.phase.subtitle,
            "paused": v.phase.paused,
            "remaining": mmss(v.phase.remaining_ms),
            "remaining_ms": v.phase.remaining_ms,
            "elapsed_ms": v.phase.elapsed_ms,
            "waiting_for_start_ms": v.phase.waiting_ms,
            "current_block": v.phase.block.and_then(|i| v.blocks.get(i)).map(|b| b.name.clone()),
            "blocks": v.blocks.iter().map(|b| if b.kind.is_study() {
                json!({
                    "name": b.name, "planned_min": b.minutes, "done_min": worked_min(b.work_ms),
                    "parts": b.parts, "parts_done": b.parts_done, "done": b.done, "current": b.current
                })
            } else {
                json!({ "name": b.name, "type": "break", "planned_min": b.minutes, "done": b.done, "taken": b.started || b.queued, "queued": b.queued })
            }).collect::<Vec<_>>(),
            "worked": fmt_dur(v.work_ms),
            "planned": fmt_dur(v.planned_ms),
            "blocking": blocking_json(&v.lock, s.meta.tz_offset_min),
            "day_end": v.day_end,
            "day_end_default": v.day_end_base,
            "day_end_next_day": v.day_end_next_day,
            "plan_forecast": forecast_json(&v.forecast, s.meta.tz_offset_min),
            "segment": (v.phase.kind == "segment").then(|| {
                let (planned, prep_min) = segment_minutes(&self.0);
                json!({
                    "type": v.phase.title,
                    "planned_min": planned,
                    // While getting ready: minutes of the preparation and how far past it.
                    "elapsed_min": v.phase.elapsed_ms / MIN,
                    "overrun_min": (-v.phase.remaining_ms).max(0) / MIN,
                    "alarm": v.phase.alarm,
                    "prep": v.phase.prep,
                    "prep_min": prep_min,
                    "stopwatch": v.phase.stopwatch,
                    "max_min": v.phase.max_min,
                    "access": v.phase.access,
                    "ends_at": v.phase.ends_at.map(|t| clock::hm(t, s.meta.tz_offset_min)),
                    "queue": v.phase.queue,
                })
            }),
        })
    }

    fn day_stats(&self, date: Option<&str>) -> Result<Value, String> {
        let now = clock::now_ts();
        let g = self.0.lock();
        let tz = g.cfg.tz_spec();
        let today = g.day.date.format("%Y-%m-%d").to_string();
        let stats = match date {
            None => stats::day_stats(&g.day, tz, now),
            Some(d) if d == today => stats::day_stats(&g.day, tz, now),
            Some(d) => {
                let day = self.0.store.load_day(d).ok_or(tr!("app_no_records_for", d = d))?;
                stats::day_stats(&day, tz, now)
            }
        };
        serde_json::to_value(stats).map_err(|e| e.to_string())
    }

    fn week_stats(&self, date: Option<&str>) -> Result<Value, String> {
        let (w, tsv) = week(&self.0, date)?;
        let mut v = serde_json::to_value(w).map_err(|e| e.to_string())?;
        v["tsv"] = json!(tsv);
        Ok(v)
    }

    fn get_plan(&self, date: Option<&str>) -> Result<Value, String> {
        let g = self.0.lock();
        let today = g.day.date;
        let mut v = json!({
            "date": today.format("%Y-%m-%d").to_string(),
            "today": g.day.plan,
            "profile": g.day.kind,
            "template": g.cfg.template_on(g.day.kind, today),
            "time_off": g.cfg.time_off.iter().filter(|t| t.to >= today).collect::<Vec<_>>(),
            "started": g.day.started_at.is_some(),
            "day_end": fmt_day_min(g.day.day_end(&g.cfg)),
            "day_end_default": clockmanage_core::config::fmt_hm(g.cfg.day_end_min),
            "segment_types": g.cfg.segments.iter().map(|t| json!({ "name": t.name, "minutes": t.minutes, "alarm": t.alarm })).collect::<Vec<_>>(),
            "templates": templates_json(&g.cfg),
            "week": week_json(&g.cfg),
            "upcoming": (1..=7).map(|n| day_ahead_json(&g.cfg, today + chrono::Days::new(n))).collect::<Vec<_>>(),
            "autolock": autolock_json(&g.day, &g.cfg, clock::now_ts()),
        });
        if let Some(d) = date {
            let d = parse_plan_date(d)?;
            v["day"] = if d == today {
                json!({ "date": d.format("%Y-%m-%d").to_string(), "weekday": WEEKDAYS[g.day.weekday()], "profile": g.day.kind, "plan": g.day.plan, "source": "today" })
            } else if d < today {
                return Err(tr!("app_has_passed_for_past_days_see", d = d));
            } else {
                day_ahead_json(&g.cfg, d)
            };
        }
        Ok(v)
    }

    fn set_plan(&self, req: PlanRequest) -> Result<Value, String> {
        let (today, template) = {
            let g = self.0.lock();
            (g.day.date, g.cfg.template_on(g.day.kind, g.day.date).clone())
        };
        match req.date.as_deref().map(parse_plan_date).transpose()? {
            Some(d) if d != today => apply_plan_ahead(&self.0, d, req, "mcp"),
            // Today back to its template: a plain set_plan, with the usual rules for started blocks.
            Some(_) if req.use_template => apply_plan(&self.0, template, &[], false, "mcp"),
            _ => apply_plan(&self.0, req.plan, &req.close, req.save_as_template, "mcp"),
        }
    }

    fn set_template(&self, profile: DayKind, plan: Vec<PlanBlock>) -> Result<Value, String> {
        let (mut next, before) = {
            let g = self.0.lock();
            (g.cfg.clone(), g.day.plan.clone())
        };
        next.profiles.get_mut(profile).plan = plan;
        let saved = apply_config_as(&self.0, next, true)?;
        let today_updated = self.0.lock().day.plan != before;
        let overridden: Vec<String> = saved
            .plan_overrides
            .keys()
            .filter(|d| saved.kind_on(**d) == profile)
            .map(|d| d.format("%Y-%m-%d").to_string())
            .collect();
        let days: Vec<&str> = (0..7).filter(|&i| saved.week[i] == profile).map(|i| WEEKDAYS[i]).collect();
        self.0.notice(&tr!("app_the_agent_changed_the_template", profile = profile.label()), &plan_line(&saved.profile(profile).plan));
        Ok(json!({
            "ok": true,
            "profile": profile,
            "template": saved.profile(profile).plan,
            "weekdays": days,
            "today_plan_updated": today_updated,
            "overridden_dates": overridden,
            "upcoming": upcoming_json(&self.0),
        }))
    }

    fn set_week_schedule(&self, days: Vec<(usize, DayKind)>) -> Result<Value, String> {
        let (mut next, kind_before) = {
            let g = self.0.lock();
            (g.cfg.clone(), g.day.kind)
        };
        let mut changed = vec![];
        for (i, k) in days {
            if next.week[i] != k {
                changed.push(format!("{} → {}", WEEKDAYS[i], k.label()));
                next.week[i] = k;
            }
        }
        let saved = apply_config_as(&self.0, next, true)?;
        let kind_now = self.0.lock().day.kind;
        if !changed.is_empty() {
            self.0.notice(tr("app_the_agent_changed_the_week"), &changed.join(", "));
        }
        Ok(json!({
            "ok": true,
            "changed": changed,
            "week": week_json(&saved),
            "today_profile": kind_now,
            "today_profile_changed": kind_now != kind_before,
            "upcoming": upcoming_json(&self.0),
        }))
    }

    fn set_day_end(&self, time: &str, reason: Option<&str>) -> Result<Value, String> {
        apply_day_end(&self.0, time, reason, "mcp")
    }

    fn set_block_note(&self, name: Option<&str>, note: &str) -> Result<Value, String> {
        apply_block_note(&self.0, None, name, Some(note), "mcp")
    }

    fn get_blocklist(&self) -> Value {
        let now = clock::now_ts();
        let g = self.0.lock();
        let lock = g.day.lock_state(now, &g.cfg);
        json!({
            "sites": g.cfg.blocklist.sites,
            "apps": g.cfg.blocklist.apps,
            "phone_apps": g.cfg.phone.apps,
            "blocking": blocking_json(&lock, g.cfg.tz_spec()),
            "can_remove": !lock.base || g.cfg.agent_settings == AgentSettings::Always,
            "admin": self.0.admin,
        })
    }

    fn edit_blocklist(&self, remove: bool, sites: Vec<String>, apps: Vec<String>) -> Result<Value, String> {
        apply_blocklist(&self.0, remove, &sites, &apps, "mcp")
    }

    fn start_focus_lock(&self, minutes: u32, reason: Option<&str>) -> Result<Value, String> {
        let (res, notice) = self.0.mutate(|g, now| {
            let ch = g.day.start_focus(now, &g.cfg, minutes, reason, "mcp")?;
            let tz = g.cfg.tz_offset_min;
            let lock = g.day.lock_state(now, &g.cfg);
            let why = g.day.focus.iter().rev().find(|f| f.until == ch.until).and_then(|f| f.reason.clone());
            let notice = tr!("app_until", clock = clock::hm(ch.until, tz), r = why.map(|r| format!(" ({r})")).unwrap_or_default());
            let res = json!({
                "ok": true,
                "until": clock::hm(ch.until, tz),
                "until_ms": ch.until,
                "minutes_left": (ch.until - now + MIN - 1) / MIN,
                "extended": ch.extended,
                "from": ch.from.map(|f| clock::hm(f, tz)),
                "blocklist": { "sites": g.cfg.blocklist.sites, "apps": g.cfg.blocklist.apps },
                "blocking": blocking_json(&lock, tz),
                "admin": self.0.admin,
            });
            Ok((res, (ch.extended, notice)))
        })?;
        let (extended, text) = notice;
        self.0.notice(if extended { tr("app_the_agent_extended_the_focus_lock") } else { tr("app_the_agent_turned_on_a_focus") }, &text);
        Ok(res)
    }

    fn set_night_start(&self, r: NightStartRequest) -> Result<Value, String> {
        let mut next = self.0.lock().cfg.clone();
        let before = next.night_start.clone();
        let n = &mut next.night_start;
        if let Some(v) = r.enabled {
            n.enabled = v;
        }
        if let Some(v) = r.until_min {
            n.until_min = v;
        }
        if let Some(v) = r.after_day_end {
            n.after_day_end = v;
        }
        if let Some(v) = r.hold_sec {
            n.hold_sec = v;
        }
        let changed = next.night_start != before;
        if changed {
            apply_config_as(&self.0, next, true)?;
        }
        let g = self.0.lock();
        let ns = g.cfg.night_start.clone();
        let night_now = g.day.started_at.is_none() && g.day.night_start(clock::now_ts(), &g.cfg);
        drop(g);
        if changed {
            self.0.notice(tr("app_the_agent_changed_the_night_start"), &night_summary(&ns));
        }
        Ok(json!({
            "ok": true,
            "changed": changed,
            "night_start": {
                "enabled": ns.enabled,
                "until": fmt_day_min(ns.until_min),
                "after_day_end": ns.after_day_end,
                "hold_sec": ns.hold_sec,
            },
            "summary": night_summary(&ns),
            "night_now": night_now,
        }))
    }

    fn set_autolock(&self, profile: DayKind, min: Option<u32>) -> Result<Value, String> {
        let mut next = self.0.lock().cfg.clone();
        // Later or off takes the user's emergency phrase in the app.
        if clockmanage_core::config::autolock_is_later(next.autolock_min(profile), min) {
            return Err(tr("app_only_the_user_can_move_the_autolock").into());
        }
        let p = next.profiles.get_mut(profile);
        p.autolock = min.is_some();
        if let Some(m) = min {
            p.autolock_min = m;
        }
        let changed = next.autolock_min(profile) != self.0.lock().cfg.autolock_min(profile);
        let saved = if changed { apply_config_as(&self.0, next, true)? } else { self.0.lock().cfg.clone() };
        let time = saved.autolock_min(profile).map(clockmanage_core::config::fmt_hm);
        let (today, held) = {
            let g = self.0.lock();
            let now = clock::now_ts();
            (autolock_json(&g.day, &g.cfg, now), g.day.kind == profile && g.day.autolock_on(now, &g.cfg))
        };
        if changed {
            let text = match &time {
                Some(t) => tr!("app_autolock_from", profile = profile.label(), time = t),
                None => tr!("app_autolock_off", profile = profile.label()),
            };
            self.0.notice(tr("app_the_agent_changed_the_autolock"), &text);
        }
        let mut res = json!({ "ok": true, "changed": changed, "profile": profile, "autolock": time, "autolock_next": autolock_next_json(&saved, profile), "today": today });
        if changed && held {
            res["note"] = json!(tr("app_todays_autolock_is_already_on"));
        }
        Ok(res)
    }

    fn set_time_off(&self, remove: bool, from: NaiveDate, to: NaiveDate) -> Result<Value, String> {
        let (mut next, today, kind_before) = {
            let g = self.0.lock();
            (g.cfg.clone(), g.day.date, g.day.kind)
        };
        if !remove && to < today {
            return Err(tr!("app_has_passed_time_off_can_only", to = to));
        }
        if (to - from).num_days() >= MAX_TIME_OFF_DAYS {
            return Err(tr!("app_time_off_is_at_most_days", max = MAX_TIME_OFF_DAYS));
        }
        next.edit_time_off(remove, from, to);
        let changed = next.time_off != self.0.lock().cfg.time_off;
        let saved = if changed { apply_config_as(&self.0, next, true)? } else { self.0.lock().cfg.clone() };
        let range = format!("{} – {}", from.format("%d.%m"), to.format("%d.%m"));
        if changed {
            let title = if remove { tr("app_the_agent_took_out_time_off") } else { tr("app_the_agent_set_time_off") };
            self.0.notice(title, &range);
        }
        let kind_now = self.0.lock().day.kind;
        let mut res = json!({
            "ok": true,
            "changed": changed,
            "time_off": saved.time_off.iter().filter(|t| t.to >= today).collect::<Vec<_>>(),
            "today_time_off": saved.is_time_off(today),
            "today_profile": kind_now,
            "today_profile_changed": kind_now != kind_before,
            "upcoming": upcoming_json(&self.0),
        });
        // A running day (or one the autolock holds) stays as it is.
        if !remove && saved.is_time_off(today) && kind_now != DayKind::Off {
            res["note"] = json!(tr("app_today_stays_as_it_is_time"));
        }
        Ok(res)
    }

    fn agent_settings(&self) -> AgentSettings {
        self.0.lock().cfg.agent_settings
    }

    fn get_settings(&self) -> Value {
        let g = self.0.lock();
        let locked = g.day.base_lock(clock::now_ts(), &g.cfg);
        let access = g.cfg.agent_settings;
        json!({
            "settings": g.cfg.agent_view(),
            "agent_access": access,
            "can_change_now": access == AgentSettings::Always || (access == AgentSettings::OutsideStudy && !locked),
            "locked": locked,
            "fixed": clockmanage_core::config::AGENT_FIXED,
        })
    }

    fn set_settings(&self, changes: Value) -> Result<Value, String> {
        let (next, changed) = {
            let g = self.0.lock();
            match g.cfg.agent_settings {
                AgentSettings::Never => return Err(tr("mcp_the_user_turned_off_settings_changes").into()),
                AgentSettings::OutsideStudy if g.day.base_lock(clock::now_ts(), &g.cfg) => return Err(tr("app_during_the_lock_the_agent_cant_change").into()),
                _ => g.cfg.agent_patch(&changes)?,
            }
        };
        let saved = if changed.is_empty() { self.0.lock().cfg.clone() } else { apply_config_as(&self.0, next, true)? };
        if !changed.is_empty() {
            self.0.notice(tr("app_the_agent_changed_the_settings"), &changed.join(", "));
        }
        Ok(json!({ "ok": true, "changed": changed, "settings": saved.agent_view() }))
    }

    fn finish_block(&self, name: Option<&str>, confirm_token: Option<&str>) -> Result<Value, String> {
        let now = clock::now_ts();
        let Some(typed) = confirm_token else {
            // Step 1: nothing changes, the agent has to ask the user first.
            let g = self.0.lock();
            let i = g.day.finish_target(name)?;
            let worked = g.day.block_work_live(i, now);
            let b = g.day.plan[i].clone();
            drop(g);
            if worked < MIN {
                return Err(tr!("app_less_than_a_minute_worked_on", name = b.name));
            }
            // The same rounding as the close itself and done_min: whole minutes, down.
            let to_min = worked_min(worked).max(1);
            let token = {
                use rand::Rng;
                format!("{:08x}", rand::thread_rng().gen::<u32>())
            };
            *self.0.finish_token.lock().unwrap() = Some(FinishToken { token: token.clone(), block: b.name.clone(), until: now + FINISH_TOKEN_MS });
            let cut = b.minutes.saturating_sub(to_min);
            return Ok(json!({
                "needs_confirmation": true,
                "block": b.name,
                "worked_min": fmt_min(worked).replace(',', ".").parse::<f64>().unwrap_or(0.0),
                "planned_min": b.minutes,
                "new_planned_min": to_min,
                "cut_min": cut,
                "confirm_token": token,
                "expires_in_s": FINISH_TOKEN_MS / 1000,
                "ask_user": tr!(
                    "app_close_now_at_min_of_this",
                    name = b.name,
                    worked = fmt_min(worked),
                    minutes = b.minutes,
                    extra = if cut > 0 { tr!("app_min_will_leave_the_plan", cut = cut) } else { String::new() },
                ),
                "next_step": tr("app_ask_the_user_the_question_from"),
            }));
        };
        // Step 2: one-time token for the block shown in step 1.
        let t = self.0.finish_token.lock().unwrap().take();
        let t = t.ok_or(tr("app_no_pending_confirmation_call_finish_block"))?;
        if t.token != typed.trim() || now > t.until {
            return Err(tr!("app_confirm_token_is_wrong_or_expired"));
        }
        apply_finish(&self.0, Some(&t.block), "mcp")
    }

    fn meals_enabled(&self) -> bool {
        self.0.lock().cfg.meals.enabled
    }

    fn get_diet(&self) -> Value {
        let g = self.0.lock();
        let (m, address) = (&g.cfg.meals, &g.cfg.address);
        json!({ "diet": m.diet, "service": clockmanage_core::meals::service_name(&m.service), "address": address.text, "location_set": address.at.is_some() })
    }

    fn set_diet(&self, text: &str) -> Result<Value, String> {
        {
            let mut g = self.0.lock();
            g.cfg.meals.diet = text.trim().to_string();
            g.cfg.meals.normalize();
            self.0.store.save_config(&g.cfg);
        }
        self.0.host.event(UiEvent::Config);
        self.0.host.event(UiEvent::Meals);
        self.0.notice(tr("meals_diet"), tr("meals_the_diet_was_updated"));
        Ok(json!({ "saved": true, "chars": text.trim().chars().count() }))
    }

    fn food_search(&self, query: Option<&str>, store: Option<&str>) -> Result<Value, String> {
        crate::meals::food_search(&self.0, query, store)
    }

    fn get_shopping_list(&self) -> Result<Value, String> {
        crate::meals::get_shopping_list(&self.0)
    }

    fn set_shopping_list(&self, draft: clockmanage_core::meals::Draft) -> Result<Value, String> {
        crate::meals::set_shopping_list(&self.0, draft, self.1)
    }

    fn coach_enabled(&self) -> bool {
        crate::coach::enabled(&self.0)
    }

    fn coach_tool(&self, name: &str, args: Value) -> Result<Value, String> {
        crate::coach::tool(&self.0, name, args)
    }
}

/// End-of-block line from the UI, the overlay or the agent.
pub fn apply_block_note(shared: &Arc<Shared>, block: Option<usize>, name: Option<&str>, note: Option<&str>, by: &str) -> Result<Value, String> {
    shared.mutate(|g, now| {
        let i = match (block, name.map(str::trim).filter(|n| !n.is_empty())) {
            (Some(i), _) => i,
            (None, Some(n)) => g.day.plan.iter().position(|b| !b.is_break() && same_name(&b.name, n)).ok_or(tr!("app_theres_no_block_in_the_plan", n = n))?,
            (None, None) => g
                .day
                .pending_note()
                .or_else(|| (0..g.day.plan.len()).filter(|&i| g.day.is_block_done(i)).max_by_key(|&i| g.day.progress[i].completed_at))
                .ok_or(tr("app_no_blocks_closed_today_yet_give"))?,
        };
        g.day.set_block_note(now, i, note, by)?;
        Ok(json!({ "ok": true, "block": g.day.plan[i].name, "note": g.day.progress[i].note }))
    })
}

/// "Finish block" from the UI (`by = "ui"`) or the agent (`"mcp"`).
pub fn apply_finish(shared: &Arc<Shared>, name: Option<&str>, by: &str) -> Result<Value, String> {
    let (res, events) = shared.mutate(|g, now| {
        let (cfg, day) = (&g.cfg, &mut g.day);
        let (f, events) = day.finish_block(now, cfg, name, by)?;
        let v = view::build(&g.day, &g.cfg, now);
        let res = json!({
            "ok": true,
            "block": f.block,
            "worked_min": fmt_min(f.worked_ms).replace(',', ".").parse::<f64>().unwrap_or(0.0),
            "planned_min_before": f.from_min,
            "planned_min": f.to_min,
            "now": v.phase.title,
            "phase": v.phase.kind,
            "plan_forecast": forecast_json(&g.day.forecast(now, &g.cfg), g.cfg.tz_spec()),
        });
        Ok((res, events))
    })?;
    let snap = shared.snapshot();
    shared.react(&events, &snap);
    if by == "mcp" {
        let text = tr!("app_of_min", res = res["block"].as_str().unwrap_or(""), res2 = res["worked_min"], res3 = res["planned_min_before"]);
        shared.notice(tr("app_the_agent_closed_a_block"), &text);
    }
    Ok(res)
}

/// Planned minutes of the running segment and its preparation (0 without one).
fn segment_minutes(shared: &Shared) -> (u32, u32) {
    let g = shared.lock();
    g.day.segment().map(|r| (r.planned_min, r.prep_min)).unwrap_or((0, 0))
}

fn forecast_json(f: &Forecast, tz: impl Into<clock::TzSpec>) -> Value {
    json!({
        "plan_left_min": (f.work_left_ms + MIN - 1) / MIN,
        "breaks_left_min": f.breaks_left_ms / MIN,
        "finish_estimate": clock::hm(f.finish_at, tz),
        "segments_left_min": (f.segments_left_ms + MIN - 1) / MIN,
        "fits": f.fits,
        "margin_min": f.margin_ms.div_euclid(MIN),
        "note": tr("app_if_you_go_on_right_now"),
    })
}

fn templates_json(cfg: &Config) -> Value {
    let mut v = json!({});
    for k in DayKind::ALL {
        v[k.key()] = json!({
            "label": k.label(),
            "plan": cfg.profile(k).plan,
            "blocking": cfg.profile(k).block,
            "autolock": cfg.autolock_min(k).map(clockmanage_core::config::fmt_hm),
            "autolock_next": autolock_next_json(cfg, k),
        });
    }
    v
}

/// A later autolock (or off) waiting for its day, typed in by the user with the emergency phrase.
fn autolock_next_json(cfg: &Config, k: DayKind) -> Value {
    match cfg.profile(k).autolock_next {
        Some(n) => json!({ "from": n.from.format("%Y-%m-%d").to_string(), "time": n.min.map(clockmanage_core::config::fmt_hm) }),
        None => Value::Null,
    }
}

/// Today's autolock for the agent: still ahead, holding, or handed over to the day.
fn autolock_json(d: &DayState, cfg: &Config, now: Ts) -> Value {
    match view::AutoLockView::of(d, cfg, now) {
        Some(a) => json!({
            "time": a.time,
            "at": clock::hm(a.at, cfg.tz_spec()),
            "on": a.on,
            "start_delay_min": a.start_delay_min,
        }),
        None => Value::Null,
    }
}

fn week_json(cfg: &Config) -> Value {
    let mut v = json!({});
    for (i, d) in WEEKDAYS.iter().enumerate() {
        v[*d] = json!(cfg.week[i]);
    }
    v
}

/// What a day after today starts with.
fn day_ahead_json(cfg: &Config, d: NaiveDate) -> Value {
    json!({
        "date": d.format("%Y-%m-%d").to_string(),
        "weekday": WEEKDAYS[d.weekday().num_days_from_monday() as usize],
        "profile": cfg.kind_on(d),
        "plan": cfg.plan_on(d),
        "source": if cfg.is_time_off(d) { "time_off" } else if cfg.plan_overrides.contains_key(&d) { "date" } else { "template" },
    })
}

fn upcoming_json(shared: &Shared) -> Vec<Value> {
    let g = shared.lock();
    (1..=7).map(|n| day_ahead_json(&g.cfg, g.day.date + chrono::Days::new(n))).collect()
}

fn parse_plan_date(s: &str) -> Result<NaiveDate, String> {
    NaiveDate::parse_from_str(s.trim(), "%Y-%m-%d").map_err(|_| tr!("app_a_date_is_yyyy_mm_dd", s = s))
}

fn plan_line(plan: &[PlanBlock]) -> String {
    if plan.is_empty() {
        return tr!("app_empty");
    }
    plan.iter().map(|b| format!("{} {}", b.name, b.minutes)).collect::<Vec<_>>().join(" · ")
}

/// A plan for a later day (MCP `set_plan` with `date`): today's plan stays as it is.
pub fn apply_plan_ahead(shared: &Arc<Shared>, date: NaiveDate, req: PlanRequest, by: &str) -> Result<Value, String> {
    let (cfg, today, before) = {
        let g = shared.lock();
        (g.cfg.clone(), g.day.date, g.day.plan.clone())
    };
    if date < today {
        return Err(tr!("app_has_passed_a_plan_can_be", date = date));
    }
    if req.close.iter().any(|c| *c) {
        return Err(tr!("app_close_closes_a_started_block_of"));
    }
    if (date - today).num_days() > MAX_PLAN_AHEAD_DAYS {
        return Err(tr!("app_a_plan_can_be_set_at", MAX_PLAN_AHEAD_DAYS = MAX_PLAN_AHEAD_DAYS));
    }
    if cfg.is_time_off(date) && !req.use_template {
        return Err(tr!("app_is_in_time_off", date = date));
    }
    let kind = cfg.kind_on(date);
    let mut plan = req.plan;
    for b in &mut plan {
        b.normalize();
    }
    if req.save_as_template {
        // Through the settings path: today follows an untouched template of the same profile.
        let mut next = cfg;
        next.profiles.get_mut(kind).plan = plan.clone();
        apply_config(shared, next)?;
    }
    let (plan, source, today_changed) = shared.mutate(|g, _| {
        if req.use_template {
            g.cfg.plan_overrides.remove(&date);
        } else {
            g.cfg.plan_overrides.insert(date, plan);
        }
        shared.store.save_config(&g.cfg);
        let source = if g.cfg.plan_overrides.contains_key(&date) { "date" } else { "template" };
        Ok((g.cfg.plan_on(date).clone(), source, g.day.plan != before))
    })?;
    shared.host.event(UiEvent::Config);
    if by == "mcp" {
        let label = date.format("%d.%m");
        let text = if req.use_template { tr!("app_back_to_the_template", kind = kind.label(), label = label) } else { format!("{label}: {}", plan_line(&plan)) };
        shared.notice(tr("app_the_agent_set_a_plan_for"), &text);
    }
    Ok(json!({
        "ok": true,
        "date": date.format("%Y-%m-%d").to_string(),
        "weekday": WEEKDAYS[date.weekday().num_days_from_monday() as usize],
        "profile": kind,
        "plan": plan,
        "source": source,
        "saved_as_template": req.save_as_template,
        "today_plan_changed": today_changed,
        "note": tr!("app_will_start_with_this_plan_profile", kind = kind.label(), extra = if today_changed { "" } else { tr("app_todays_plan_didnt_change") }, date = date),
    }))
}

/// Set today's plan from the UI (`by = "ui"`), the phone or the agent (`"mcp"`); `close[j]`
/// closes started block `j` as it is.
pub fn apply_plan(shared: &Arc<Shared>, plan: Vec<PlanBlock>, close: &[bool], save_as_template: bool, by: &str) -> Result<Value, String> {
    let (res, changes, events) = shared.mutate(|g, now| {
        let locked = g.day.plan_lock(now, &g.cfg);
        let (cfg, day) = (&g.cfg, &mut g.day);
        let (changes, events) = day.edit_plan(now, cfg, plan.clone(), close, locked, by)?;
        if save_as_template {
            let kind = g.day.kind;
            g.cfg.profiles.get_mut(kind).plan = g.day.plan.clone();
            shared.store.save_config(&g.cfg);
        }
        let res = json!({
            "ok": true,
            "plan": g.day.plan,
            "locked": locked,
            "changes": changes,
            "changed": changes.iter().map(fmt_change).collect::<Vec<_>>(),
            "plan_forecast": forecast_json(&g.day.forecast(now, &g.cfg), g.cfg.tz_spec()),
        });
        Ok((res, changes, events))
    })?;
    if !events.is_empty() {
        let snap = shared.snapshot();
        shared.react(&events, &snap);
    }
    shared.host.event(UiEvent::Config);
    if by != "ui" && !changes.is_empty() {
        shared.notice(if by == "mcp" { tr("app_the_agent_changed_the_plan") } else { tr("app_the_phone_changed_the_plan") }, &changes.iter().map(fmt_change).collect::<Vec<_>>().join(", "));
    }
    Ok(res)
}

/// One-off shift of today's day end from the UI or the agent.
/// The lock as the agent sees it.
fn blocking_json(l: &LockState, tz: impl Into<clock::TzSpec>) -> Value {
    let tz = tz.into();
    json!({
        "active": l.blocked,
        "day_lock": l.base,
        "reason": l.reason,
        "until": l.until.map(|u| clock::hm(u, tz)),
        "focus_until": l.focus_until.map(|u| clock::hm(u, tz)),
        "focus_until_ms": l.focus_until,
    })
}

/// Add sites and apps to the block list, or take them out (the lock rules forbid that while
/// it is on). Applied to the system at once when blocking is on.
pub fn apply_blocklist(shared: &Arc<Shared>, remove: bool, sites: &[String], apps: &[String], by: &str) -> Result<Value, String> {
    let (res, changed) = shared.mutate(|g, now| {
        let mut next = g.cfg.clone();
        let ch = next.edit_blocklist(remove, sites, apps);
        let lock = g.day.lock_state(now, &g.cfg);
        let line = ch.sites.iter().chain(&ch.apps).cloned().collect::<Vec<_>>().join(", ");
        if !ch.is_empty() {
            let free = by == "mcp" && g.cfg.agent_settings == AgentSettings::Always;
            g.cfg.check_update(&next, EditContext { locked: lock.base && !free })?;
            g.cfg = next;
            shared.store.save_config(&g.cfg);
            g.resync = true;
            g.day.log(now, "blocklist", format!("{}: {line}", if remove { tr("app_removed_from_the_block_list") } else { tr("app_added_to_the_block_list") }));
        }
        let mut res = json!({
            "ok": true,
            "changed": !ch.is_empty(),
            "unchanged": ch.unchanged,
            "invalid": ch.invalid,
            "blocklist": { "sites": g.cfg.blocklist.sites, "apps": g.cfg.blocklist.apps },
            "blocking": blocking_json(&lock, g.cfg.tz_spec()),
            "admin": shared.admin,
        });
        res[if remove { "removed" } else { "added" }] = json!({ "sites": ch.sites, "apps": ch.apps });
        if !remove && !ch.is_empty() && !lock.base {
            res["note"] = json!(tr("app_the_lock_isnt_active_now_the"));
        }
        Ok((res, (!ch.is_empty()).then_some(line)))
    })?;
    if let Some(line) = changed {
        shared.host.event(UiEvent::Config);
        if by == "mcp" {
            shared.notice(if remove { tr("app_the_agent_removed_from_the_block") } else { tr("app_the_agent_added_to_the_block") }, &line);
        }
    }
    Ok(res)
}

pub fn apply_day_end(shared: &Arc<Shared>, time: &str, reason: Option<&str>, by: &str) -> Result<Value, String> {
    let (res, notice) = shared.mutate(|g, now| {
        let c = g.day.set_day_end(now, &g.cfg, time, reason, by)?;
        let tz = g.cfg.tz_spec();
        let changed = c.from_min != c.to_min;
        let lock = g.day.lock_state(now, &g.cfg);
        let res = json!({
            "ok": true,
            "changed": changed,
            "old": fmt_day_min(c.from_min),
            "new": fmt_day_min(c.to_min),
            "new_is_next_day": c.to_min >= 24 * 60,
            "day_end_default": clockmanage_core::config::fmt_hm(g.cfg.day_end_min),
            "reason": c.reason,
            "plan": forecast_json(&g.day.forecast(now, &g.cfg), tz),
            "blocking": { "active": lock.blocked, "day_lock": lock.base, "reason": lock.reason },
        });
        let notice = changed.then(|| {
            format!(
                "{} → {}{}",
                fmt_day_min(c.from_min),
                fmt_day_min(c.to_min),
                c.reason.as_ref().map(|r| format!(" ({r})")).unwrap_or_default()
            )
        });
        Ok((res, notice))
    })?;
    if let (Some(text), "mcp") = (notice, by) {
        shared.notice(tr("app_the_agent_moved_the_day_end"), &text);
    }
    Ok(res)
}

// ---------------- commands ----------------

type S<'a> = &'a Arc<Shared>;

// What the windows ask for. Each may wait for the state lock or the disk: never call one on a
// UI thread.

pub fn get_state(s: S) -> Snapshot {
    s.snapshot()
}

pub fn get_config(s: S) -> Config {
    s.lock().cfg.clone()
}

pub fn default_sites() -> Vec<String> {
    BlockList::default_sites()
}

pub fn save_config(s: S, cfg: Config) -> Result<Config, String> {
    apply_config(s, cfg)
}

/// Save a whole config (settings screen, templates, the agent's templates and week) under the
/// lock rules; today follows a re-assigned weekday or an untouched template.
pub fn apply_config(shared: &Arc<Shared>, cfg: Config) -> Result<Config, String> {
    apply_config_as(shared, cfg, false)
}

/// `apply_config` for a change `by_agent`: with the agent's access set to always, the lock rules
/// don't bind it, and what loosens today applies today.
pub fn apply_config_as(shared: &Arc<Shared>, mut cfg: Config, by_agent: bool) -> Result<Config, String> {
    cfg.normalize();
    let shared = shared.clone();
    let (autostart_changed, mcp_changed, phone_changed, meals_changed, lists_changed, sport_changed, coach_changed, saved) = shared.mutate(|g, now| {
        // Paired phones are managed by pairing / "forget" only: a settings screen opened before
        // a phone was paired must not drop its token. Plans set ahead for dates come from MCP.
        cfg.phone.devices = g.cfg.phone.devices.clone();
        cfg.plan_overrides = g.cfg.plan_overrides.clone();
        // A later autolock waiting for the next day comes only with the phrase; an autolock
        // changed now (earlier) replaces it.
        for k in DayKind::ALL {
            let keep = cfg.autolock_min(k) == g.cfg.autolock_min(k);
            cfg.profiles.get_mut(k).autolock_next = g.cfg.profile(k).autolock_next.filter(|_| keep);
        }
        // The iPhone link and the push keys change only through pairing.
        let i = &g.cfg.iphone;
        (cfg.iphone.link, cfg.iphone.subscription, cfg.iphone.vapid_key) = (i.link.clone(), i.subscription.clone(), i.vapid_key.clone());
        // The link of Sport comes with its first start, and later only from "New link".
        cfg.sport.topic = g.cfg.sport.topic.clone();
        if cfg.sport.enabled && cfg.sport.topic.is_empty() {
            cfg.sport.new_link();
        }
        // The address is saved only as the map finds it (`crate::address`).
        (cfg.address, cfg.sport.coach.home) = (g.cfg.address.clone(), g.cfg.sport.coach.home.clone());
        if cfg.tz.is_some() {
            cfg.tz_offset_min = cfg.tz_offset_at(now);
        }
        let free = by_agent && g.cfg.agent_settings == AgentSettings::Always;
        let ctx = EditContext { locked: g.day.base_lock(now, &g.cfg) && !free };
        g.cfg.check_update(&cfg, ctx)?;
        // The key for the user's own service goes only to the address it was checked at.
        if cfg.ai.api_url != g.cfg.ai.api_url {
            if crate::agent::has_login(&cfg.ai.api_url) {
                return Err(tr("meals_the_address_starts_with_https").into());
            }
            crate::api_key::save(&shared.store.dir, OWN_SERVICE, "")?;
        }
        system::apply_lang(&cfg);
        // A language switch takes the untouched defaults along (today's untouched plan follows below).
        cfg.follow_lang();
        let autostart_changed = cfg.autostart != g.cfg.autostart;
        let mcp_changed = cfg.mcp_enabled != g.cfg.mcp_enabled || cfg.mcp_port != g.cfg.mcp_port;
        let phone_changed = cfg.phone.enabled != g.cfg.phone.enabled || cfg.phone.port != g.cfg.phone.port;
        let meals_changed = cfg.meals.enabled != g.cfg.meals.enabled;
        let times = |s: &clockmanage_core::sport::Sport| (s.enabled, s.days, s.time_min, s.until_min, s.lead_min);
        let sport_changed = times(&cfg.sport) != times(&g.cfg.sport);
        let coach = |c: &Config| (c.sport.coach_on(), c.sport.coach.near(c.tz_spec()), c.sport.coach.km, c.sport.coach.distances.clone());
        let coach_changed = coach(&cfg) != coach(&g.cfg);
        let lists = |m: &clockmanage_core::meals::Meals| (m.enabled, m.list_days, m.list_min);
        let lists_changed = cfg.meals.enabled && lists(&cfg.meals) != lists(&g.cfg.meals);
        let old = std::mem::replace(&mut g.cfg, cfg.clone());
        // During the lock what would loosen today waits for tomorrow (an earlier day end).
        if ctx.locked {
            g.day.keep_today(&old, &g.cfg);
        }
        // A site added during the lock is blocked at once, not on the next 30 s check.
        if old.blocklist != g.cfg.blocklist {
            g.resync = true;
        }
        if g.day.started_at.is_none() {
            let (date, kind) = (g.day.date, g.day.kind);
            if old.kind_on(date) != g.cfg.kind_on(date) {
                // Today was re-assigned in the week schedule, or a week off took it: follow it.
                // (The config is already accepted; syncing today is best effort.)
                let (cfg, day) = (&g.cfg, &mut g.day);
                let _ = day.set_kind(now, cfg, cfg.kind_on(date), false);
            } else if g.day.plan == *old.template_on(kind, date) && old.template_on(kind, date) != g.cfg.template_on(kind, date) {
                // Today's plan was still the untouched template (or a week off's empty one): take the new one.
                let plan = g.cfg.template_on(kind, date).clone();
                let _ = g.day.set_plan(now, plan, false);
            }
            g.day.study_day = g.day.blocks_by_profile(&g.cfg);
            g.day.timing = g.cfg.timing.clone();
        } else {
            // A running day takes shorter breaks at once; longer ones only outside the lock.
            let locked = ctx.locked;
            let (t, n) = (&mut g.day.timing, &cfg.timing);
            for (cur, new) in [
                (&mut t.short_break_min, n.short_break_min),
                (&mut t.between_blocks_min, n.between_blocks_min),
                (&mut t.lunch_min, n.lunch_min),
            ] {
                if new < *cur || !locked {
                    *cur = new;
                }
            }
        }
        shared.store.save_config(&g.cfg);
        Ok((autostart_changed, mcp_changed, phone_changed, meals_changed, lists_changed, sport_changed, coach_changed, g.cfg.clone()))
    })?;
    if lists_changed {
        crate::meals::start_from_now(&shared);
    }
    if shared.demo {
        shared.host.event(UiEvent::Config);
        shared.host.state(&shared.snapshot());
        return Ok(saved);
    }
    if autostart_changed {
        system::set_autostart(saved.autostart)?;
    }
    if mcp_changed {
        shared.mcp.start(shared.clone(), saved.mcp_enabled, saved.mcp_port);
    }
    if phone_changed {
        shared.phone.start(shared.clone(), &saved);
    }
    if meals_changed {
        crate::meals::wake(&shared);
    }
    if sport_changed {
        crate::sport::switched(&shared);
    }
    if coach_changed {
        crate::coach::switched(&shared);
    }
    shared.host.event(UiEvent::Config);
    shared.host.state(&shared.snapshot());
    let cfg = shared.lock().cfg.clone();
    Ok(cfg)
}

/// The window's colour scheme, light and dark, as the phone app should draw it: the phone gets
/// it with its state and looks like the PC. Saved only when it changed.
pub fn set_phone_theme(s: S, theme: Value) {
    let mut cur = s.phone_theme.lock().unwrap_or_else(|e| e.into_inner());
    if cur.as_ref() == Some(&theme) {
        return;
    }
    let _ = crate::store::write_atomic(&s.store.dir.join("phone-theme.json"), &theme.to_string());
    *cur = Some(theme);
}

/// "Check now" in Settings: the check and the download run off the UI thread.
pub fn check_update(s: S) {
    let shared = s.clone();
    std::thread::spawn(move || shared.updates.check(&shared, true));
}

/// "Restart and update" in Settings. Off the UI thread: on Linux a .deb waits for the password.
pub fn install_update(s: S) -> Result<(), String> {
    s.updates.install(s, false)
}

#[derive(Serialize)]
pub struct PinView {
    pin: String,
    until: Ts,
}

/// Open a 6-digit PIN for pairing a phone (two minutes).
pub fn phone_pin(s: S) -> Result<PinView, String> {
    if !s.lock().cfg.phone.enabled {
        return Err(tr!("app_turn_on_phone_sync_first"));
    }
    let (pin, until) = s.phone.new_pin();
    s.host.state(&s.snapshot());
    Ok(PinView { pin, until })
}

pub fn phone_forget(s: S, id: String) -> Result<(), String> {
    s.mutate(|g, now| {
        let name = g.cfg.phone.devices.iter().find(|d| d.id == id).map(|d| d.name.clone()).ok_or(tr("app_no_such_phone"))?;
        g.cfg.phone.devices.retain(|d| d.id != id);
        s.store.save_config(&g.cfg);
        g.day.log(now, "phone", tr!("app_phone_disconnected", name = name));
        Ok(())
    })?;
    s.host.event(UiEvent::Config);
    Ok(())
}

/// `night`: the user confirmed a start at night (see `DayState::night_start`).
pub fn start_day(s: S, night: Option<bool>) -> Result<(), String> {
    if night == Some(true) {
        s.mutate(|g, now| g.day.start_day_at_night(now, &g.cfg))
    } else {
        s.mutate(|g, now| g.day.start_day(now, &g.cfg))
    }
}

pub fn set_day_kind(s: S, kind: DayKind) -> Result<(), String> {
    s.mutate(|g, now| {
        let locked = g.day.plan_lock(now, &g.cfg);
        let (cfg, day) = (&g.cfg, &mut g.day);
        day.set_kind(now, cfg, kind, locked)
    })
}

pub fn extend_day_end(s: S, minutes: u32) -> Result<(), String> {
    s.mutate(|g, now| {
        let (cfg, day) = (&g.cfg, &mut g.day);
        day.extend_day_end(now, cfg, minutes)
    })
}

pub fn pause(s: S) -> Result<(), String> {
    s.mutate(|g, now| g.day.pause(now, &g.cfg))
}

pub fn resume(s: S) -> Result<(), String> {
    s.mutate(|g, now| g.day.resume(now))
}

pub fn start_next(s: S, expect: Option<String>) -> Result<(), String> {
    let r = s.mutate(|g, now| {
        // The button was drawn for a phase; if the timer moved on since (a click queued
        // behind another one), don't skip into the next part by accident.
        if let Some(e) = &expect {
            if view::build(&g.day, &g.cfg, now).phase.kind != *e {
                return Err(tr!("app_the_timer_has_already_moved_on"));
            }
        }
        g.day.start_next(now)
    });
    if r.is_ok() {
        s.host.hide_overlay();
    }
    r
}

/// `note: None` = skip ("не сейчас").
pub fn set_block_note(s: S, block: usize, note: Option<String>) -> Result<(), String> {
    apply_block_note(s, Some(block), None, note.as_deref(), "ui").map(|_| ())
}

#[derive(serde::Deserialize)]
pub struct SegmentPick {
    pub name: String,
    pub minutes: Option<u32>,
    /// "Без времени": a stopwatch instead of a countdown.
    #[serde(default)]
    pub stopwatch: bool,
}

/// Start segments now (or queue them behind the running one): lunch → nap.
pub fn start_segments(s: S, items: Vec<SegmentPick>) -> Result<(), String> {
    let r = s.mutate(|g, now| {
        let items = items
            .iter()
            .map(|i| {
                let q = QueuedSegment::of(&g.cfg, &i.name, i.minutes);
                if i.stopwatch { q.stopwatch() } else { q }
            })
            .collect();
        g.day.start_segments(now, items)
    });
    if r.is_ok() {
        s.host.hide_overlay();
    }
    r
}

pub fn end_segment(s: S) -> Result<(), String> {
    let r = s.mutate(|g, now| g.day.end_segment(now));
    if r.is_ok() {
        s.host.hide_overlay();
    }
    r
}

/// "Вернулся · начать …": the segment ends and the next part starts.
pub fn back_start(s: S) -> Result<(), String> {
    let r = s.mutate(|g, now| g.day.end_segment_and_start(now));
    if r.is_ok() {
        s.host.hide_overlay();
    }
    r
}

/// The running segment's length ("−5" / "+10"): returns the length it got.
pub fn set_segment_minutes(s: S, minutes: u32) -> Result<u32, String> {
    s.mutate(|g, now| g.day.set_segment_minutes(now, minutes))
}

/// "+10" for a segment that just ended by itself.
pub fn extend_ended(s: S, minutes: u32) -> Result<(), String> {
    let r = s.mutate(|g, now| g.day.extend_ended_segment(now, minutes));
    if r.is_ok() {
        s.host.hide_overlay();
    }
    r
}

/// "+5": the running break ends five minutes later (a day's breaks get 15 minutes longer at most).
pub fn extend_break(s: S) -> Result<(), String> {
    s.mutate(|g, now| g.day.extend_break(now))
}

/// "Лёг": the nap's countdown and alarm start now.
pub fn lay_down(s: S) -> Result<(), String> {
    let r = s.mutate(|g, now| g.day.lay_down(now));
    if r.is_ok() {
        s.host.hide_overlay();
    }
    r
}

/// The running segment: a stopwatch ("без времени") or back to the countdown.
pub fn set_segment_mode(s: S, stopwatch: bool) -> Result<(), String> {
    s.mutate(|g, now| g.day.set_segment_mode(now, stopwatch))
}

pub fn drop_queued(s: S, index: usize) -> Result<(), String> {
    s.mutate(|g, now| g.day.drop_queued(now, index))
}

pub fn undo_skip(s: S) -> Result<(), String> {
    s.mutate(|g, now| g.day.undo_skip(now))
}

/// "Night until 05:00 and after the day end, hold 2 s", or "Off: ...".
fn night_summary(n: &NightStart) -> String {
    if !n.enabled {
        return tr("app_night_start_off").into();
    }
    let after = if n.after_day_end { tr("app_night_start_and_after_the_day_end") } else { "" };
    tr!("app_night_start_until_hold", until = fmt_day_min(n.until_min), after = after, hold = n.hold_sec)
}

/// Tray / mini window "main button": whatever the primary action is right now.
pub fn primary_action(shared: &Arc<Shared>) -> Result<(), String> {
    let v = shared.snapshot().view;
    if v.can.resume {
        shared.mutate(|g, now| g.day.resume(now))
    } else if v.can.pause {
        shared.mutate(|g, now| g.day.pause(now, &g.cfg))
    } else if v.phase.kind == "await" || v.phase.kind == "lunch" {
        let r = shared.mutate(|g, now| g.day.start_next(now));
        shared.host.hide_overlay();
        r
    } else if v.can.lay_down {
        let r = shared.mutate(|g, now| g.day.lay_down(now));
        shared.host.hide_overlay();
        r
    } else if v.can.back_start && !v.phase.alarm {
        back_start(shared)
    } else if v.can.end_segment {
        let r = shared.mutate(|g, now| g.day.end_segment(now));
        shared.host.hide_overlay();
        r
    } else if v.can.start_day && !v.can.night_start {
        shared.mutate(|g, now| g.day.start_day(now, &g.cfg))
    } else {
        Ok(())
    }
}

pub fn primary(s: S) -> Result<(), String> {
    primary_action(s)
}

pub fn start_single(s: S, cfg: SingleCfg) -> Result<(), String> {
    s.mutate(|g, now| g.day.start_single(now, cfg))
}

pub fn stop_single(s: S) -> Result<(), String> {
    s.mutate(|g, now| g.day.stop_single(now))
}

pub fn set_plan(s: S, blocks: Vec<PlanBlock>, save_template: bool) -> Result<(), String> {
    apply_plan(s, blocks, &[], save_template, "ui").map(|_| ())
}

pub fn set_day_end(s: S, time: String, reason: Option<String>) -> Result<Value, String> {
    apply_day_end(s, &time, reason.as_deref(), "ui")
}

pub fn finish_block(s: S, name: Option<String>) -> Result<Value, String> {
    apply_finish(s, name.as_deref(), "ui")
}

pub fn emergency(s: S, phrase: String) -> Result<Ts, String> {
    s.mutate(|g, now| g.day.emergency(now, &g.cfg, &phrase))
}

/// The autolock of a profile later, or off (`min` = null): with the emergency phrase, from the
/// next day.
pub fn autolock_later(s: S, profile: DayKind, min: Option<u32>, phrase: String) -> Result<Config, String> {
    autolock_next_change(s, |g, now| {
        let (day, cfg) = (&mut g.day, &mut g.cfg);
        day.autolock_later(now, cfg, profile, min, &phrase).map(|_| ())
    })
}

/// Drop a later autolock still waiting for its day: today's stays.
pub fn autolock_cancel(s: S, profile: DayKind) -> Result<Config, String> {
    autolock_next_change(s, |g, _| {
        g.cfg.profiles.get_mut(profile).autolock_next = None;
        Ok(())
    })
}

fn autolock_next_change(shared: &Arc<Shared>, f: impl FnOnce(&mut Inner, Ts) -> Result<(), String>) -> Result<Config, String> {
    let cfg = shared.mutate(|g, now| {
        f(g, now)?;
        shared.store.save_config(&g.cfg);
        Ok(g.cfg.clone())
    })?;
    shared.host.event(UiEvent::Config);
    Ok(cfg)
}

pub fn end_access(s: S) -> Result<(), String> {
    s.mutate(|g, now| g.day.end_access_early(now))
}

#[derive(Serialize)]
pub struct DaySummary {
    date: String,
    planned_min: u32,
    actual_min: f64,
    blocks_done: usize,
    blocks: usize,
    pauses: usize,
    pauses_min: f64,
    emergencies: usize,
    pause_access_min: f64,
    kind: DayKind,
    study_day: bool,
    started: bool,
}

pub fn list_days(s: S) -> Vec<DaySummary> {
    let now = clock::now_ts();
    let (tz, today) = {
        let g = s.lock();
        (g.cfg.tz_spec(), g.day.clone())
    };
    let today_str = today.date.format("%Y-%m-%d").to_string();
    let mut out = vec![];
    let mut dates = s.store.list_dates();
    if !dates.contains(&today_str) {
        dates.insert(0, today_str.clone());
    }
    for d in dates.into_iter().take(120) {
        let day = if d == today_str { Some(today.clone()) } else { s.store.load_day(&d) };
        let Some(day) = day else { continue };
        let st = stats::day_stats(&day, tz, now);
        out.push(DaySummary {
            date: st.date,
            planned_min: st.planned_min,
            actual_min: st.actual_min,
            blocks_done: st.blocks.iter().filter(|b| b.done).count(),
            blocks: st.blocks.len(),
            pauses: st.pauses_count,
            pauses_min: st.pauses_min,
            emergencies: st.emergency_count,
            pause_access_min: st.pause_access_min,
            kind: st.kind,
            study_day: st.study_day,
            started: st.started_at.is_some(),
        });
    }
    out
}

pub fn day_stats(s: S, date: String) -> Result<DayStats, String> {
    let now = clock::now_ts();
    let g = s.lock();
    if g.day.date.format("%Y-%m-%d").to_string() == date {
        return Ok(stats::day_stats(&g.day, g.cfg.tz_spec(), now));
    }
    let tz = g.cfg.tz_spec();
    drop(g);
    let day = s.store.load_day(&date).ok_or(tr!("app_no_records_for_date", date = date))?;
    Ok(stats::day_stats(&day, tz, now))
}

/// The week (Monday..Sunday) containing `date` (default: today) from the saved days.
pub fn week(shared: &Shared, date: Option<&str>) -> Result<(stats::WeekStats, String), String> {
    let now = clock::now_ts();
    let (tz, today, cfg) = {
        let g = shared.lock();
        (g.cfg.tz_spec(), g.day.clone(), g.cfg.clone())
    };
    let anchor = match date {
        Some(d) => clockmanage_core::chrono::NaiveDate::parse_from_str(d.trim(), "%Y-%m-%d").map_err(|_| tr("app_the_date_must_be_yyyy_mm"))?,
        None => today.date,
    };
    let monday = stats::week_monday(anchor);
    let mut days = vec![];
    for i in 0..7 {
        let d = monday + clockmanage_core::chrono::Duration::days(i);
        let day = if d == today.date { Some(today.clone()) } else { shared.store.load_day(&d.format("%Y-%m-%d").to_string()) };
        if let Some(day) = day {
            days.push(stats::day_stats(&day, tz, now));
        }
    }
    let mut w = stats::week_stats(monday, &days);
    w.time_off = std::array::from_fn(|i| cfg.is_time_off(monday + clockmanage_core::chrono::Duration::days(i as i64)));
    let tsv = stats::week_tsv(&w);
    Ok((w, tsv))
}

/// Habit & focus trends across saved days (`window_days`: Some(30), Some(90), or None for all time).
pub fn trends_stats(s: S, window_days: Option<usize>) -> stats::TrendsStats {
    let now = clock::now_ts();
    let (tz, today) = {
        let g = s.lock();
        (g.cfg.tz_spec(), g.day.clone())
    };
    let today_str = today.date.format("%Y-%m-%d").to_string();
    let mut dates = s.store.list_dates();
    if !dates.contains(&today_str) {
        dates.insert(0, today_str.clone());
    }
    // Load at least 12 weeks (84 days) so weekly bars stay populated even on a 30-day window.
    let limit = match window_days {
        Some(n) => n.max(90),
        None => 3650,
    };
    let mut days = Vec::new();
    for d in dates.into_iter().take(limit) {
        let day = if d == today_str { Some(today.clone()) } else { s.store.load_day(&d) };
        if let Some(day) = day {
            days.push(stats::day_stats(&day, tz, now));
        }
    }
    stats::trends_stats(today.date, &days, window_days)
}

/// Add a single app executable to the block list (used e.g. by the one-click unmanaged-browser banner).
pub fn add_blocked_app(s: S, exe: String) -> Result<(), String> {
    apply_blocklist(s, false, &[], &[exe.clone()], "ui")?;
    let mut st = s.blocker_status.lock().unwrap_or_else(|e| e.into_inner());
    if st.unmanaged_browser.as_ref().is_some_and(|(e, _)| e.eq_ignore_ascii_case(&exe)) {
        st.unmanaged_browser = None;
    }
    drop(st);
    s.lock().force_emit = true;
    Ok(())
}

#[derive(Serialize)]
pub struct WeekView {
    week: stats::WeekStats,
    tsv: String,
}

pub fn week_stats(s: S, date: Option<String>) -> Result<WeekView, String> {
    let (week, tsv) = week(s, date.as_deref())?;
    Ok(WeekView { week, tsv })
}

pub fn export_log(s: S, format: String) -> Result<String, String> {
    let now = clock::now_ts();
    let (tz, today) = {
        let g = s.lock();
        (g.cfg.tz_spec(), g.day.clone())
    };
    let today_str = today.date.format("%Y-%m-%d").to_string();
    let mut days: Vec<DayStats> = vec![];
    for d in s.store.list_dates() {
        if d == today_str {
            continue;
        }
        if let Some(day) = s.store.load_day(&d) {
            days.push(stats::day_stats(&day, tz, now));
        }
    }
    days.insert(0, stats::day_stats(&today, tz, now));
    days.sort_by(|a, b| a.date.cmp(&b.date));
    let stamp = clock::local(now, tz).format("%Y-%m-%d_%H-%M").to_string();
    let (name, data) = match format.as_str() {
        "csv" => (format!("clockmanage_{stamp}.csv"), stats::to_csv(&days)),
        _ => (format!("clockmanage_{stamp}.json"), serde_json::to_string_pretty(&days).map_err(|e| e.to_string())?),
    };
    let path = s.store.write_export(&name, &data).map_err(|e| tr!("app_couldnt_save", e = e))?;
    system::reveal(&path);
    Ok(path.display().to_string())
}

pub fn open_data_dir(s: S) {
    system::open_path(&s.store.dir);
}

pub fn test_sound(kind: String) {
    if let Some(k) = Sound::parse(&kind) {
        sound::play(k);
    }
}

pub fn preview_overlay(s: S, kind: String) {
    let p = match kind.as_str() {
        "break" => json!({"kind": "break", "passive": true, "auto_hide_ms": 5200, "title": tr("view_break"), "text": tr("app_math_part_1_of_2_done"), "preview": true}),
        "nope" => json!({"kind": "nope", "passive": true, "auto_hide_ms": 3000, "title": tr("app_nope"), "text": tr("app_telegram_after_studying"), "preview": true}),
        "block" => json!({"kind": "block", "passive": false, "title": tr("app_math_closed"), "text": tr("app_1_h_30_min_of_work"), "ask_note": true, "block": 0, "preview": true}),
        _ => json!({"kind": "await", "passive": false, "title": tr("view_break_over"), "text": tr("app_preview_await_text"), "action": tr("app_preview_await_action"), "preview": true}),
    };
    let was = s.lock().cfg.overlay;
    s.lock().cfg.overlay = true;
    s.show_overlay(p);
    s.lock().cfg.overlay = was;
}

pub fn get_overlay(s: S) -> Option<Value> {
    s.overlay.lock().unwrap().clone()
}

pub fn restart_firefox(s: S) -> Result<(), String> {
    if s.demo {
        return Ok(());
    }
    // Takes seconds (waits for Firefox to close and come back). Restart without holding the
    // blocker lock, so the timer thread keeps ticking.
    let r = crate::blocker::restart_firefox();
    if r.is_ok() {
        s.blocker.lock().unwrap_or_else(|e| e.into_inner()).mark_firefox_restarted();
    }
    let text = match &r {
        Ok(()) => tr!("app_firefox_restarted_by_hand"),
        Err(e) => tr!("app_firefox_restart_failed", e = e),
    };
    s.lock().day.log(clock::now_ts(), "firefox", text);
    r
}
