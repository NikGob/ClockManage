//! The web UI's commands: each hands over to the backend.
//!
//! A plain command runs on the window's main thread: one that waits for the state lock or the
//! disk would freeze the window (white, "Not responding"). So commands are `async` (a thread
//! pool); only the ones that move windows stay plain.

use std::sync::Arc;

use clockmanage_backend::address;
use clockmanage_backend::ai::{self, AiView};
use clockmanage_backend::app::{self, DaySummary, PinView, SegmentPick, WeekView};
use clockmanage_backend::iphone::{self, IphoneView, PairView};
use clockmanage_backend::meals::{self, MealsView};
use clockmanage_backend::{system, Shared, Snapshot};
use clockmanage_core::clock::Ts;
use clockmanage_core::config::DayKind;
use clockmanage_core::day::{PlanBlock, SingleCfg};
use clockmanage_core::geo::Address;
use clockmanage_core::meals::Mark;
use clockmanage_core::stats::DayStats;
use clockmanage_core::Config;
use serde_json::Value;
use tauri::{AppHandle, Emitter, State};

type S<'a> = State<'a, Arc<Shared>>;

#[tauri::command(async)]
pub fn get_state(s: S) -> Snapshot {
    app::get_state(&s)
}

#[tauri::command(async)]
pub fn get_config(s: S) -> Config {
    app::get_config(&s)
}

#[tauri::command]
pub fn get_default_sites() -> Vec<String> {
    app::default_sites()
}

#[tauri::command(async)]
pub fn save_config(s: S, cfg: Config) -> Result<Config, String> {
    app::save_config(&s, cfg)
}

#[tauri::command(async)]
pub fn start_day(s: S, night: Option<bool>) -> Result<(), String> {
    app::start_day(&s, night)
}

#[tauri::command(async)]
pub fn set_day_kind(s: S, kind: DayKind) -> Result<(), String> {
    app::set_day_kind(&s, kind)
}

#[tauri::command(async)]
pub fn extend_day_end(s: S, minutes: u32) -> Result<(), String> {
    app::extend_day_end(&s, minutes)
}

#[tauri::command(async)]
pub fn pause(s: S) -> Result<(), String> {
    app::pause(&s)
}

#[tauri::command(async)]
pub fn resume(s: S) -> Result<(), String> {
    app::resume(&s)
}

#[tauri::command(async)]
pub fn start_next(s: S, expect: Option<String>) -> Result<(), String> {
    app::start_next(&s, expect)
}

#[tauri::command(async)]
pub fn primary(s: S) -> Result<(), String> {
    app::primary(&s)
}

#[tauri::command(async)]
pub fn start_single(s: S, cfg: SingleCfg) -> Result<(), String> {
    app::start_single(&s, cfg)
}

#[tauri::command(async)]
pub fn stop_single(s: S) -> Result<(), String> {
    app::stop_single(&s)
}

#[tauri::command(async)]
pub fn set_plan(s: S, blocks: Vec<PlanBlock>, save_template: bool) -> Result<(), String> {
    app::set_plan(&s, blocks, save_template)
}

#[tauri::command(async)]
pub fn set_day_end(s: S, time: String, reason: Option<String>) -> Result<Value, String> {
    app::set_day_end(&s, time, reason)
}

#[tauri::command(async)]
pub fn emergency(s: S, phrase: String) -> Result<Ts, String> {
    app::emergency(&s, phrase)
}

#[tauri::command(async)]
pub fn autolock_later(s: S, profile: DayKind, min: Option<u32>, phrase: String) -> Result<Config, String> {
    app::autolock_later(&s, profile, min, phrase)
}

#[tauri::command(async)]
pub fn autolock_cancel(s: S, profile: DayKind) -> Result<Config, String> {
    app::autolock_cancel(&s, profile)
}

#[tauri::command(async)]
pub fn end_access(s: S) -> Result<(), String> {
    app::end_access(&s)
}

#[tauri::command(async)]
pub fn list_days(s: S) -> Vec<DaySummary> {
    app::list_days(&s)
}

#[tauri::command(async)]
pub fn day_stats(s: S, date: String) -> Result<DayStats, String> {
    app::day_stats(&s, date)
}

#[tauri::command(async)]
pub fn week_stats(s: S, date: Option<String>) -> Result<WeekView, String> {
    app::week_stats(&s, date)
}

#[tauri::command(async)]
pub fn export_log(s: S, format: String) -> Result<String, String> {
    app::export_log(&s, format)
}

#[tauri::command(async)]
pub fn open_data_dir(s: S) {
    app::open_data_dir(&s)
}

#[tauri::command(async)]
pub fn test_sound(kind: String) {
    app::test_sound(kind)
}

#[tauri::command(async)]
pub fn preview_overlay(s: S, kind: String) {
    app::preview_overlay(&s, kind)
}

#[tauri::command(async)]
pub fn get_overlay(s: S) -> Option<Value> {
    app::get_overlay(&s)
}

#[tauri::command]
pub fn hide_overlay(app: AppHandle) {
    crate::windows::hide_overlay(&app);
}

#[tauri::command]
pub fn show_main(app: AppHandle, route: Option<String>) {
    crate::windows::show_main(&app);
    if let Some(r) = route {
        let _ = app.emit_to("main", "navigate", r);
    }
}

#[tauri::command]
pub fn toggle_mini(app: AppHandle) {
    crate::windows::toggle_mini(&app);
}

#[tauri::command]
pub fn style_titlebar(window: tauri::WebviewWindow, bg: String, fg: String, dark: bool) {
    #[cfg(windows)]
    if let Ok(hwnd) = window.hwnd() {
        system::style_titlebar(hwnd.0 as isize, &bg, &fg, dark);
    }
    #[cfg(not(windows))]
    let _ = (window, bg, fg, dark);
}

#[tauri::command]
pub async fn restart_firefox(s: S<'_>) -> Result<(), String> {
    let shared = s.inner().clone();
    // Restarting waits for Firefox to close and come back: keep it off the UI thread.
    tauri::async_runtime::spawn_blocking(move || app::restart_firefox(&shared)).await.map_err(|e| e.to_string())?
}

#[tauri::command(async)]
pub fn phone_pin(s: S) -> Result<PinView, String> {
    app::phone_pin(&s)
}

#[tauri::command(async)]
pub fn phone_forget(s: S, id: String) -> Result<(), String> {
    app::phone_forget(&s, id)
}

#[tauri::command(async)]
pub fn finish_block(s: S, name: Option<String>) -> Result<Value, String> {
    app::finish_block(&s, name)
}

#[tauri::command(async)]
pub fn undo_skip(s: S) -> Result<(), String> {
    app::undo_skip(&s)
}

#[tauri::command(async)]
pub fn set_block_note(s: S, block: usize, note: Option<String>) -> Result<(), String> {
    app::set_block_note(&s, block, note)
}

#[tauri::command(async)]
pub fn start_segments(s: S, items: Vec<SegmentPick>) -> Result<(), String> {
    app::start_segments(&s, items)
}

#[tauri::command(async)]
pub fn end_segment(s: S) -> Result<(), String> {
    app::end_segment(&s)
}

#[tauri::command(async)]
pub fn back_start(s: S) -> Result<(), String> {
    app::back_start(&s)
}

#[tauri::command(async)]
pub fn set_segment_minutes(s: S, minutes: u32) -> Result<u32, String> {
    app::set_segment_minutes(&s, minutes)
}

#[tauri::command(async)]
pub fn extend_ended(s: S, minutes: u32) -> Result<(), String> {
    app::extend_ended(&s, minutes)
}

#[tauri::command(async)]
pub fn extend_break(s: S) -> Result<(), String> {
    app::extend_break(&s)
}

#[tauri::command(async)]
pub fn lay_down(s: S) -> Result<(), String> {
    app::lay_down(&s)
}

#[tauri::command(async)]
pub fn set_segment_mode(s: S, stopwatch: bool) -> Result<(), String> {
    app::set_segment_mode(&s, stopwatch)
}

#[tauri::command(async)]
pub fn drop_queued(s: S, index: usize) -> Result<(), String> {
    app::drop_queued(&s, index)
}

#[tauri::command(async)]
pub fn set_phone_theme(s: S, theme: Value) {
    app::set_phone_theme(&s, theme)
}

#[tauri::command(async)]
pub fn check_update(s: S) {
    app::check_update(&s)
}

/// Off the UI thread: on Linux a .deb waits for the password.
#[tauri::command]
pub async fn install_update(s: S<'_>) -> Result<(), String> {
    let shared = s.inner().clone();
    tauri::async_runtime::spawn_blocking(move || app::install_update(&shared)).await.map_err(|e| e.to_string())?
}

#[tauri::command(async)]
pub fn ai_state(s: S) -> AiView {
    ai::ai_state(&s)
}

#[tauri::command]
pub async fn ai_set_key(s: S<'_>, provider: String, key: String) -> Result<String, String> {
    let shared = s.inner().clone();
    tauri::async_runtime::spawn_blocking(move || ai::ai_set_key(&shared, clockmanage_core::ai::provider(&provider), &key)).await.map_err(|e| e.to_string())?
}

#[tauri::command(async)]
pub fn meals_state(s: S) -> MealsView {
    meals::meals_state(&s)
}

#[tauri::command(async)]
pub fn meals_new_list(s: S) -> Result<(), String> {
    meals::meals_new_list(&s)
}

#[tauri::command(async)]
pub fn meals_mark(s: S, name: String, mark: Mark, on: bool) -> Result<(), String> {
    meals::meals_mark(&s, &name, mark, on)
}

#[tauri::command(async)]
pub fn meals_another(s: S, name: String) -> Result<String, String> {
    meals::meals_another(&s, &name)
}

#[tauri::command(async)]
pub fn meals_refresh(s: S) {
    meals::meals_refresh(&s)
}

#[tauri::command]
pub async fn set_address(s: S<'_>, text: String) -> Result<Address, String> {
    let shared = s.inner().clone();
    tauri::async_runtime::spawn_blocking(move || address::set_address(&shared, &text)).await.map_err(|e| e.to_string())?
}

#[tauri::command(async)]
pub fn open_url(url: String) -> Result<(), String> {
    meals::open_url(&url)
}

#[tauri::command(async)]
pub fn iphone_state(s: S) -> IphoneView {
    iphone::iphone_state(&s)
}

#[tauri::command(async)]
pub fn iphone_pair(s: S) -> Result<PairView, String> {
    iphone::iphone_pair(&s)
}

#[tauri::command(async)]
pub fn iphone_unpair(s: S) {
    iphone::iphone_unpair(&s)
}
