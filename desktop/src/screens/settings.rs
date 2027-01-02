//! "Настройки": the week and its profiles, the study day, segment types, sounds, the look, the
//! phones, Meals, Sport, the address, the AI, MCP, the system and the version. Every change saves
//! at once; the backend refuses what the lock doesn't allow, and the screen then shows the saved
//! settings again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::{pos2, vec2, Align, Color32, CornerRadius, Frame, Id, Key, Label, Layout, Margin, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2};
use nikgob_md3e::components::{Button, IconButton, SearchBar, Size, Style, Switch};
use nikgob_md3e::{ColorScheme, Icon, Theme, TypeRole};

use crate::app::{Ctx, Loader};
use crate::screens::segmented::Part;
use crate::screens::Route;

mod about;
mod address;
pub(super) mod ai;
mod alerts;
mod day;
mod look;
mod phone;
mod segments;
mod tz;
pub(super) mod week;

pub use tz::TimeZoneDialog;

#[derive(Default)]
pub struct Settings {
    /// The settings as edited: shown at once, saved in the background.
    draft: Option<Config>,
    /// The config changed outside: reload the draft once no save is on its way.
    stale: bool,
    saves: Saves,
    /// What is being typed into a field (a time, a segment name), by field.
    edits: HashMap<String, String>,
    iphone: Loader<phone::IphoneState>,
    iphone_dirty: Arc<AtomicBool>,
    address: address::AddressState,
    ai: ai::AiState,
    /// The time off being picked, until it is added.
    off_from: Option<clockmanage_core::chrono::NaiveDate>,
    off_to: Option<clockmanage_core::chrono::NaiveDate>,
    autolock: day::AutolockLater,
    /// The new segment type's name takes the focus.
    focus_seg: Option<usize>,
    pwa_open: bool,
    custom_open: bool,
    picking: Option<Color32>,
    /// When a keyboard-nudged custom colour commits to config.
    pick_at: Option<f64>,
    /// The custom colour on the sliders: hue, how much of the most chroma there, tone. Kept so
    /// a grey colour doesn't lose its hue.
    hct: Option<[f32; 3]>,
    /// The custom colour's code as typed.
    hex: String,
    /// Searchable IANA / UTC time zone dialog.
    tz_picker: tz::TzPicker,
    /// Quick section filter at the top of Settings.
    search: String,
}

/// Saves run one after another; each sends the whole draft, so an older one that comes late is
/// dropped (the newer draft already holds its change).
#[derive(Clone, Default)]
struct Saves {
    seq: Arc<AtomicU64>,
    applied: Arc<Mutex<u64>>,
    pending: Arc<AtomicUsize>,
    failed: Arc<AtomicBool>,
}

impl Settings {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        // A refused change: show the saved settings again.
        if self.saves.failed.swap(false, Ordering::Relaxed) || (self.stale && self.saves.pending.load(Ordering::Relaxed) == 0) {
            // A field being typed into keeps its text; the others follow the saved settings.
            self.draft = None;
            self.stale = false;
            self.picking = None;
            self.pick_at = None;
        }
        if self.iphone_dirty.swap(false, Ordering::Relaxed) {
            self.iphone.reload();
        }
        let mut cfg = self.draft.take().unwrap_or_else(|| c.cfg.clone());
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            // Left-aligned under the title, as wide as reads well; in a narrow window the
            // scroll bar keeps a gutter of its own.
            let w = (ui.available_width() - 12.0).min(READABLE);
            ui.allocate_ui_with_layout(vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                ui.spacing_mut().item_spacing.y = 0.0;
                ui.data_mut(|d| d.insert_temp(sections_id(), 0u32));
                let _p = crate::perf::Span::new("s_head");
                self.lock_note(ui, c);

                // Quick settings filter (Esc clears while focused).
                let sb = SearchBar::new("cm-settings-search")
                    .placeholder(tr("settings_search_placeholder"))
                    .width(w)
                    .shortcut(false)
                    .show(ui, &mut self.search);
                if sb.focused && ui.input(|i| i.key_pressed(Key::Escape)) {
                    self.search.clear();
                    sb.response.surrender_focus();
                }
                ui.add_space(16.0);

                let q = self.search.trim().to_lowercase();
                let matches = |keys: &[&str]| q.is_empty() || keys.iter().any(|k| k.contains(&q));
                let mut shown = 0usize;

                if matches(&["неделя", "week", "пояс", "часов", "время", "time zone", "utc", "dst", "летн", "зимн", "профил", "profile", "отпуск", "time off", "выходн", "полный", "лёгкий", "легкий", "блок"]) {
                    let _p = crate::perf::Span::new("s_week");
                    self.week(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["учебн", "день", "study day", "таймер", "timer", "конец", "day end", "ноч", "night", "автоблок", "autolock", "перерыв", "break", "част", "part", "обед", "lunch", "экстрен", "emergency", "фраз", "phrase", "пауза", "pause"]) {
                    let _p = crate::perf::Span::new("s_study_day");
                    self.study_day(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["отрез", "segment", "обед", "lunch", "сон", "nap", "прогулк", "walk", "будильн", "alarm", "доступ", "access"]) {
                    let _p = crate::perf::Span::new("s_segments");
                    self.segments(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["оповещ", "alert", "увед", "notif", "звук", "sound", "напомин", "remind", "карточк", "overlay", "оверлей", "что дальше", "what now", "firefox", "фаерфокс"]) {
                    let _p = crate::perf::Span::new("s_alerts");
                    self.alerts(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["оформл", "внешн", "look", "appearance", "цвет", "color", "colour", "тема", "theme", "тёмн", "темн", "dark", "светл", "light", "мини", "mini", "контраст", "contrast"]) {
                    let _p = crate::perf::Span::new("s_look");
                    self.look(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["телефон", "phone", "android", "андроид", "iphone", "айфон", "wi-fi", "wifi", "qr", "pin", "пин", "pwa"]) {
                    let _p = crate::perf::Span::new("s_phone");
                    self.phone(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["еда", "meals", "food", "список покупок", "покупки", "shopping list", "магазины", "stores", "диет", "diet", "wolt", "вольт", "доставк", "delivery"]) {
                    let _p = crate::perf::Span::new("s_meals");
                    self.meals(ui, c, &mut cfg);
                    shown += 1;
                }
                // "порт" and "port" inside "спорт" and "sport" are not meant: that's MCP's.
                if matches(&["напоминания о тренировках", "тренировки", "workout reminders", "workouts", "зал", "gym", "iphone", "айфон"]) || ["спорт", "sport"].iter().any(|k| k.starts_with(&q)) {
                    let _p = crate::perf::Span::new("s_sport");
                    self.sport(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["адрес", "address", "дом", "home", "где вы живёте", "where you live", "город", "city", "улица", "street", "доставк", "delivery", "забег", "races"]) {
                    let _p = crate::perf::Span::new("s_address");
                    self.address(ui, c);
                    shown += 1;
                }
                if matches(&["ии", "ai", "нейросет", "модель", "model", "claude code", "клод", "агент", "agent", "api", "ключ", "key", "anthropic", "openai", "gpt", "gemini", "deepseek", "openrouter", "ollama", "тренер", "coach"]) {
                    let _p = crate::perf::Span::new("s_ai");
                    self.ai(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["mcp", "claude", "клод", "агент", "agent", "порт", "port", "сервер", "server", "ии", "ai"]) {
                    let _p = crate::perf::Span::new("s_mcp");
                    self.mcp(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["систем", "system", "язык", "language", "автозапуск", "autostart", "трей", "tray", "папк", "data", "данн", "folder"]) {
                    let _p = crate::perf::Span::new("s_system");
                    self.system(ui, c, &mut cfg);
                    shown += 1;
                }
                if matches(&["о программе", "about", "верси", "version", "обновл", "update"]) {
                    let _p = crate::perf::Span::new("s_about");
                    self.about(ui, c, &mut cfg);
                    shown += 1;
                }
                if shown == 0 {
                    crate::widgets::muted(ui, tr("settings_search_empty"));
                }
                if q.is_empty() {
                    about::signature(ui);
                }
            });
        });
        if let Some((new_iana, new_off)) = self.tz_picker.show(&ctx, cfg.tz.as_deref(), c.snap.meta.tz_offset_min) {
            cfg.tz = new_iana;
            cfg.tz_offset_min = new_off;
            self.save(c, &cfg, None);
        }
        self.autolock.show(&ctx, c, &cfg);
        self.draft = Some(cfg);
    }

    pub fn entered(&mut self) {
        self.draft = None;
        self.edits.clear();
        self.search.clear();
        self.iphone.reload();
        self.ai.reload();
    }

    pub fn config_changed(&mut self) {
        self.stale = true;
        self.ai.reload();
    }

    pub fn iphone_changed(&mut self) {
        self.iphone.reload();
    }

    /// Save the draft as it is now; `ok` is said once it is saved.
    fn save(&self, c: &Ctx<'_>, cfg: &Config, ok: Option<String>) {
        let job = self.save_job(cfg);
        match ok {
            Some(text) => c.run_say(move |s| job(s).map(|()| text)),
            None => c.run(job),
        }
    }

    /// What saves the draft as it is now, on a backend thread.
    fn save_job(&self, cfg: &Config) -> impl FnOnce(&Arc<Shared>) -> Result<(), String> + Send + use<> {
        let n = self.saves.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let saves = self.saves.clone();
        let cfg = cfg.clone();
        saves.pending.fetch_add(1, Ordering::Relaxed);
        move |s| {
            let r = {
                let mut last = saves.applied.lock().unwrap_or_else(|e| e.into_inner());
                if *last > n {
                    Ok(())
                } else {
                    *last = n;
                    let r = app::save_config(s, cfg).map(|_| ());
                    if r.is_err() {
                        // The older drafts hold the refused change too.
                        *last = saves.seq.load(Ordering::Relaxed);
                        saves.failed.store(true, Ordering::Relaxed);
                    }
                    r
                }
            };
            saves.pending.fetch_sub(1, Ordering::Relaxed);
            r
        }
    }

    /// During the lock: what can change and what waits.
    fn lock_note(&self, ui: &mut Ui, c: &Ctx<'_>) {
        let v = &c.snap.view;
        if !v.lock.base {
            return;
        }
        let s = Theme::get(ui.ctx()).scheme;
        let text = if v.autolock.as_ref().is_some_and(|a| a.on) { tr("settings_the_autolock_is_on_until") } else { tr("settings_a_study_day_is_running_time") };
        Frame::new().fill(s.secondary_container).corner_radius(16).inner_margin(Margin::symmetric(16, 12)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                ui.spacing_mut().item_spacing.x = 12.0;
                ui.add(Icon::Lock.widget(true, s.on_secondary_container, 20.0));
                ui.add(Label::new(TypeRole::BodyMedium.style().rich(text, s.on_secondary_container)).wrap());
            });
        });
        ui.add_space(12.0);
    }
}

/// Which section Settings keeps at the top of the window, and until when.
fn jump_id() -> Id {
    Id::new("cm-set-jump")
}

/// Opens Settings at a section: "address" or "ai".
pub(super) fn show_it(ui: &Ui, c: &mut Ctx<'_>, at: &'static str) {
    // The rows above measure themselves in the first frames.
    let until = ui.input(|i| i.time) + 0.4;
    ui.data_mut(|d| d.insert_temp(jump_id(), (at, until)));
    *c.navigate = Some(Route::Settings);
}

/// Here begins a section that [`show_it`] opens.
fn jump(ui: &mut Ui, at: &str) {
    let now = ui.input(|i| i.time);
    if ui.data(|d| d.get_temp::<(&'static str, f64)>(jump_id())).is_some_and(|(to, until)| to == at && now < until) {
        ui.scroll_to_cursor_animation(Some(Align::Min), egui::style::ScrollAnimation::none());
        ui.ctx().request_repaint();
    }
}

// ---- the page's layout: sections of rows, as the web UI's `.section`, `.surface` and `.setting` ----

/// The widest the settings get (the web UI's `.readable`).
pub(super) const READABLE: f32 = 760.0;
/// A row's padding and the gap between its parts.
const PAD_X: f32 = 20.0;
const PAD_Y: f32 = 16.0;
const GAP: f32 = 16.0;
/// Narrower than this, a row's text goes above its controls instead of beside them.
const MIN_TEXT: f32 = 180.0;

pub(super) fn sections_id() -> Id {
    Id::new("cm-set-sections")
}

fn row_index_id() -> Id {
    Id::new("cm-set-row-index")
}

/// The primary colour mixed into a surface: the web UI's `--tint-soft` (9 %) and
/// `--tint-strong` (22 %).
fn tint(s: &ColorScheme, strong: bool) -> Color32 {
    s.surface_container_high.lerp_to_gamma(s.primary, if strong { 0.22 } else { 0.09 })
}

/// A group of settings: its heading, a line about it and its rows on one surface, a thin line
/// between the rows.
pub(super) fn section(ui: &mut Ui, title: Option<&str>, desc: Option<&str>, add: impl FnOnce(&mut Ui)) {
    let _hp = crate::perf::Span::new("h_section_hdr");
    let s = Theme::get(ui.ctx()).scheme;
    let n = ui.data_mut(|d| {
        let n = d.get_temp_mut_or(sections_id(), 0u32);
        *n += 1;
        *n - 1
    });
    if n > 0 {
        ui.add_space(24.0);
    }
    if let Some(t) = title {
        ui.add_space(8.0);
        ui.label(TypeRole::TitleSmall.emphasized().rich(t, s.primary));
        ui.add_space(if desc.is_some() { 8.0 } else { 12.0 });
    }
    if let Some(d) = desc {
        ui.add(Label::new(TypeRole::BodyMedium.style().rich(d, s.on_surface_variant)).wrap());
        ui.add_space(8.0);
    }
    Frame::new().fill(s.surface_container_low).corner_radius(28).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.data_mut(|d| d.insert_temp(row_index_id(), 0u32));
        ui.push_id(("cm-set-sec", n), add);
    });
}

/// One row of a section: its padding, the line above it and, for the options of the row above
/// (`sub`), the indent with a guide line.
pub(super) fn item<R>(ui: &mut Ui, sub: bool, add: impl FnOnce(&mut Ui) -> R) -> R {
    let s = Theme::get(ui.ctx()).scheme;
    let idx = ui.data_mut(|d| {
        let n = d.get_temp_mut_or(row_index_id(), 0u32);
        *n += 1;
        *n - 1
    });
    let across = ui.max_rect().x_range();
    let top = ui.cursor().top();
    if idx > 0 {
        ui.painter().hline(across, top + 0.5, Stroke::new(1.0, s.outline_variant));
    }
    let left = if sub { 36 } else { PAD_X as i8 };
    let out = Frame::new().inner_margin(Margin { left, right: PAD_X as i8, top: PAD_Y as i8, bottom: PAD_Y as i8 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.push_id(("cm-set-item", idx), add).inner
    });
    if sub {
        let r = out.response.rect;
        ui.painter().vline(r.left() + 21.0, r.y_range(), Stroke::new(2.0, s.outline_variant));
    }
    out.inner
}

/// The square tile with an icon at the start of a row.
#[derive(Clone, Copy)]
pub(super) struct Badge {
    icon: Icon,
    fill: Color32,
    fg: Color32,
}

impl Badge {
    /// The usual one: a soft tint of the primary colour.
    pub(super) fn soft(ui: &Ui, icon: Icon) -> Self {
        let s = Theme::get(ui.ctx()).scheme;
        Self { icon, fill: tint(&s, false), fg: s.on_surface_variant }
    }

    fn paint(self, ui: &Ui, rect: Rect) {
        ui.painter().rect_filled(rect, CornerRadius::same(14), self.fill);
        self.icon.widget(false, self.fg, 20.0).paint_at(ui, Rect::from_center_size(rect.center(), vec2(20.0, 20.0)));
    }
}

/// The two sides of a row, both centred on it (the web's `align-items: center`): the text on the
/// left takes what the controls on the right leave. The right side is laid out right to left,
/// so add its controls last first. When the controls leave the text too little room, they go
/// under it. Heights come from the last pass; a change redoes the pass at once.
fn sides<L, R>(ui: &mut Ui, badge: Option<Badge>, left: impl FnOnce(&mut Ui) -> L, right: impl FnOnce(&mut Ui) -> R) -> (L, R) {
    sides_min(ui, badge, MIN_TEXT, left, right)
}

/// [`sides`] whose left side may get as narrow as `min_text` before the controls go under it.
fn sides_min<L, R>(ui: &mut Ui, badge: Option<Badge>, min_text: f32, left: impl FnOnce(&mut Ui) -> L, right: impl FnOnce(&mut Ui) -> R) -> (L, R) {
    let id = ui.next_auto_id().with("cm-sides");
    let prev: Option<(f32, f32, bool)> = ui.data(|d| d.get_temp(id));
    let (lh0, rh0, stack0) = prev.unwrap_or((24.0, 0.0, false));
    let avail = ui.available_rect_before_wrap();
    let (x0, x1, top) = (avail.left(), avail.right(), avail.top());
    let badge_w = if badge.is_some() { 40.0 + GAP } else { 0.0 };
    let badge_h = if badge.is_some() { 40.0 } else { 0.0 };
    let head = lh0.max(badge_h);
    let h = if stack0 { head } else { head.max(rh0) };
    // The controls: centred on the row's middle in a band as high as they were last pass (a
    // taller control grows it; a shorter one never shrinks it, which is unseen). Under the
    // text, the first line of them is 40 high, and what doesn't fit goes on to the next.
    let band = if stack0 {
        Rect::from_x_y_ranges(x0..=x1, (top + head + 12.0)..=(top + head + 52.0))
    } else {
        Rect::from_x_y_ranges(x0..=x1, (top + (h - rh0) / 2.0)..=(top + (h + rh0) / 2.0))
    };
    let mut rui = ui.new_child(UiBuilder::new().id_salt(id.with("r")).max_rect(band).layout(Layout::right_to_left(Align::Center).with_main_wrap(stack0)));
    rui.spacing_mut().item_spacing.y = 8.0;
    rui.spacing_mut().item_spacing.x = GAP;
    let r = right(&mut rui);
    let rr = rui.min_rect();
    let (rw, rh) = (rr.width(), rr.height());
    // (Controls that went on to a second line keep it under the text.)
    let stack = rw > 0.0 && (avail.width() - badge_w - rw - GAP < min_text || (stack0 && rh > 56.0));
    // The text, centred too.
    let lw = if stack0 || rw <= 0.0 { avail.width() - badge_w } else { (avail.width() - badge_w - rw - GAP).max(0.0) };
    let ly = if stack0 { top + (head - lh0) / 2.0 } else { top + (h - lh0) / 2.0 };
    let lrect = Rect::from_min_size(pos2(x0 + badge_w, ly), vec2(lw, lh0.max(1.0)));
    let mut lui = ui.new_child(UiBuilder::new().id_salt(id.with("l")).max_rect(lrect).layout(Layout::top_down(Align::Min)));
    lui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
    lui.spacing_mut().item_spacing.y = 2.0;
    let l = left(&mut lui);
    let lh = lui.min_rect().height();
    if let Some(b) = badge {
        let by = if stack0 { top + (head - 40.0) / 2.0 } else { top + (h - 40.0) / 2.0 };
        b.paint(ui, Rect::from_min_size(pos2(x0, by), vec2(40.0, 40.0)));
    }
    let head_now = lh.max(badge_h);
    let total = if stack { head_now + if rw > 0.0 { 12.0 + rh } else { 0.0 } } else { head_now.max(rh) };
    ui.advance_cursor_after_rect(Rect::from_min_size(avail.min, vec2(avail.width(), total)));
    let moved = prev.is_none_or(|(a, b, c)| (a - lh).abs() > 0.5 || (b - rh).abs() > 0.5 || c != stack);
    if moved {
        ui.data_mut(|d| d.insert_temp(id, (lh, rh, stack)));
        ui.ctx().request_discard("settings row size");
    }
    (l, r)
}

/// A row's title (with the "i" of a longer explanation) and the line under it.
fn texts(ui: &mut Ui, title: &str, info_tip: Option<&str>, desc: Option<&str>, sub: bool) {
    let _hp = crate::perf::Span::new("h_texts");
    let s = Theme::get(ui.ctx()).scheme;
    let (role, color) = if sub { (TypeRole::BodyMedium, s.on_surface_variant) } else { (TypeRole::BodyLarge, s.on_surface) };
    if !title.is_empty() {
        let r = ui.add(Label::new(role.style().rich(title, color)).wrap());
        if let Some(t) = info_tip {
            info(ui, r.rect, t);
        }
    }
    if let Some(d) = desc.filter(|d| !d.is_empty()) {
        ui.add(Label::new(TypeRole::BodyMedium.style().rich(d, s.on_surface_variant)).wrap());
    }
}

/// One setting: its name, a line under it, the controls on the right (added last first).
pub(super) fn row(ui: &mut Ui, title: &str, info_tip: Option<&str>, desc: Option<&str>, right: impl FnOnce(&mut Ui)) {
    item(ui, false, |ui| sides(ui, None, |ui| texts(ui, title, info_tip, desc, false), right));
}

/// A row with a tile in front.
pub(super) fn badge_row(ui: &mut Ui, badge: Badge, title: &str, info_tip: Option<&str>, desc: Option<&str>, right: impl FnOnce(&mut Ui)) {
    item(ui, false, |ui| sides(ui, Some(badge), |ui| texts(ui, title, info_tip, desc, false), right));
}

/// An option of the row above: indented, with a guide line.
fn sub_row(ui: &mut Ui, title: &str, desc: Option<&str>, right: impl FnOnce(&mut Ui)) {
    item(ui, true, |ui| sides(ui, None, |ui| texts(ui, title, None, desc, true), right));
}

/// The "i" after a text: its tooltip holds the longer explanation.
fn info(ui: &mut Ui, after: Rect, text: &str) {
    let rect = Rect::from_min_size(pos2(after.right() + 6.0, after.center().y - 8.0), vec2(16.0, 16.0));
    info_at(ui, rect, text);
}

/// The "i" in the flow of a line of text.
fn info_inline(ui: &mut Ui, text: &str) {
    let (rect, _) = ui.allocate_exact_size(vec2(18.0, 16.0), Sense::hover());
    info_at(ui, Rect::from_min_size(rect.min, vec2(16.0, 16.0)), text);
}

fn info_at(ui: &mut Ui, rect: Rect, text: &str) {
    let _hp = crate::perf::Span::new("h_info");
    let s = Theme::get(ui.ctx()).scheme;
    let r = ui.interact(rect, ui.id().with(("cm-info", text)), Sense::hover());
    let a = if r.hovered() { 1.0 } else { 0.6 };
    Icon::Info.widget(true, s.outline.gamma_multiply(a), 16.0).paint_at(ui, rect);
    tip(&r, text);
}

/// A tooltip that wraps (the explanations are paragraphs), shown while hovered.
pub(super) fn tip(r: &Response, text: &str) {
    let _hp = crate::perf::Span::new("h_tip");
    if text.is_empty() || !r.ctx.data(|d| d.get_temp::<bool>(Id::new("md3e-tooltips"))).unwrap_or(true) {
        return;
    }
    let s = Theme::get(&r.ctx).scheme;
    let mut t = egui::Tooltip::for_widget(r).width(320.0);
    // Only while hovered (a disabled control explains itself too).
    t.popup = t.popup.open(egui::Tooltip::should_show_tooltip(r, true));
    t.popup = t.popup.frame(Frame::new().fill(s.inverse_surface).corner_radius(8).inner_margin(Margin::symmetric(12, 8)));
    t.show(|ui| {
        ui.add(Label::new(TypeRole::BodySmall.style().rich(text, s.inverse_on_surface)).wrap());
    });
}

// ---- controls ----

/// A line of text laid out in a type style, letter spacing and all (as a label draws it), to
/// measure or paint.
fn galley(ui: &Ui, text: &str, style: nikgob_md3e::TypeStyle, color: Color32) -> Arc<egui::Galley> {
    let _hp = crate::perf::Span::new("h_galley");
    ui.painter().layout_job(style.job(text, color))
}

/// A switch; `Some(new)` when flipped.
pub(super) fn switch(ui: &mut Ui, salt: &str, on: bool, label: &str, tip_text: Option<&str>, enabled: bool) -> Option<bool> {
    let _hp = crate::perf::Span::new("h_switch");
    let mut v = on;
    let r = ui.add(Switch::new(&mut v).enabled(enabled).label(label).id_salt(("cm-set-sw", salt)));
    if let Some(t) = tip_text {
        tip(&r, t);
    }
    (enabled && r.changed() && v != on).then_some(v)
}

/// The size of a switch.
const SWITCH: Vec2 = vec2(52.0, 32.0);

/// A control with a small label over it (the web's `.sw-wrap`): "Блок", "Будильник", "До"…
/// `inner` is the control's size; the control is centred under the label. Returns the
/// control's result and the label (for a tooltip).
fn labelled<R>(ui: &mut Ui, label: &str, inner: Vec2, add: impl FnOnce(&mut Ui) -> R) -> (R, Response) {
    let _hp = crate::perf::Span::new("h_labelled");
    let s = Theme::get(ui.ctx()).scheme;
    let galley = galley(ui, label, TypeRole::LabelMedium.emphasized(), s.on_surface_variant);
    let size = vec2(galley.size().x.max(inner.x), 16.0 + 4.0 + inner.y);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let text = Rect::from_min_size(pos2(rect.center().x - galley.size().x / 2.0, rect.top()), galley.size());
    ui.painter().galley(text.min, galley, s.on_surface_variant);
    let label_r = ui.interact(text, ui.id().with(("cm-labelled-t", label)), Sense::hover());
    let control = Rect::from_center_size(pos2(rect.center().x, rect.bottom() - inner.y / 2.0), inner);
    let mut child = ui.new_child(UiBuilder::new().id_salt(("cm-labelled", label)).max_rect(control).layout(Layout::left_to_right(Align::Center)));
    (add(&mut child), label_r)
}

/// The next value of a stepper: multiples of `step`, single units below it.
fn snap(v: u32, up: bool, step: u32) -> i64 {
    let (v, st) = (i64::from(v), i64::from(step));
    if up {
        if v < st {
            v + 1
        } else {
            (v / st + 1) * st
        }
    } else if v <= st {
        v - 1
    } else {
        ((v + st - 1) / st - 1) * st
    }
}

/// The limits of a stepper; `ceil` caps growth (during the lock a segment with access can only
/// get shorter).
pub(super) struct Step<'a> {
    pub(super) min: u32,
    pub(super) max: u32,
    pub(super) step: u32,
    pub(super) unit: &'a str,
    pub(super) ceil: u32,
}

/// The value's room in a minutes stepper.
const STEP_VALUE_W: f32 = 68.0;

/// The size of a stepper whose value is `value_w` wide.
fn pill_size(value_w: f32) -> Vec2 {
    vec2(4.0 + 32.0 + 2.0 + value_w + 2.0 + 32.0 + 4.0, 40.0)
}

/// − value + on a pill (the web's `.num-step`): `(down, up)` clicked.
fn pill(ui: &mut Ui, salt: &str, value: &str, unit: &str, value_w: f32, down: (bool, String), up: (bool, String)) -> (bool, bool) {
    let _hp = crate::perf::Span::new("h_pill");
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(pill_size(value_w), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(20), s.surface_container_highest);
    let mut c = ui.new_child(UiBuilder::new().id_salt(("cm-pill", salt)).max_rect(rect.shrink(4.0)).layout(Layout::left_to_right(Align::Center)));
    c.spacing_mut().item_spacing.x = 2.0;
    let d = c.add(IconButton::new(Icon::Remove).size(Size::Xs).enabled(down.0).id_salt("down").tooltip(down.1)).clicked();
    let (vr, _) = c.allocate_exact_size(vec2(value_w, 32.0), Sense::hover());
    // The number and its smaller unit on one baseline.
    let format = |role: TypeRole, color| egui::TextFormat { line_height: None, valign: Align::BOTTOM, ..role.style().text_format(color) };
    let mut job = egui::text::LayoutJob::default();
    job.append(value, 0.0, format(TypeRole::BodyLarge, s.on_surface));
    if !unit.is_empty() {
        job.append(&format!(" {unit}"), 0.0, format(TypeRole::BodySmall, s.on_surface_variant));
    }
    let g = c.painter().layout_job(job);
    c.painter().galley(vr.center() - g.size() / 2.0, g, s.on_surface);
    let u = c.add(IconButton::new(Icon::Add).size(Size::Xs).enabled(up.0).id_salt("up").tooltip(up.1)).clicked();
    (d && down.0, u && up.0)
}

/// − value + for minutes or seconds; `Some(new)` after a click.
pub(super) fn stepper(ui: &mut Ui, salt: &str, v: u32, st: &Step<'_>) -> Option<u32> {
    let hi = st.max.min(st.ceil);
    let down = snap(v, false, st.step);
    let up = snap(v, true, st.step);
    let lo = i64::from(st.min);
    let (d, u) = pill(
        ui,
        salt,
        &v.to_string(),
        st.unit,
        STEP_VALUE_W,
        (down >= lo, format!("{}: {} {}", tr("settings_less"), down, st.unit)),
        (up <= i64::from(hi), format!("{}: {} {}", tr("settings_more"), up, st.unit)),
    );
    let clamp = |n: i64| n.clamp(lo, i64::from(hi.max(st.min))) as u32;
    let out = if d {
        Some(clamp(down))
    } else if u {
        Some(clamp(up))
    } else {
        None
    };
    out.filter(|n| *n != v)
}

/// One of a few (the theme, the language, the agent's access) as connected segments (the web's
/// `.segmented`): `Some(picked)` after a click. Each option: value, label, tooltip, enabled.
pub(crate) fn segmented<T: Copy + PartialEq>(ui: &mut Ui, salt: &str, cur: T, opts: &[(T, &str, Option<&str>, bool)]) -> Option<T> {
    let parts: Vec<Part<'_>> = opts.iter().map(|(_, l, t, on)| Part::new(l).tip(*t).enabled(*on)).collect();
    // No option picked (a value none of them has): none is filled.
    let sel = opts.iter().position(|(v, ..)| *v == cur).unwrap_or(usize::MAX);
    let id = ui.id().with(("cm-seg", salt));
    crate::screens::segmented::segmented(ui, id, &parts, sel).and_then(|i| opts.get(i)).map(|(v, ..)| *v)
}

/// A labelled button (the right side of a row, the dialogs' extras).
pub(super) fn btn(ui: &mut Ui, label: &str, icon: Option<Icon>, style: Style, enabled: bool) -> Response {
    let _hp = crate::perf::Span::new("h_btn");
    // Without a salt of its own a `Button` loses the keyboard focus in the next frame.
    let mut b = Button::new(label).style(style).size(Size::S).enabled(enabled).id_salt(ui.next_auto_id());
    if let Some(i) = icon {
        b = b.icon(i);
    }
    ui.add(b)
}

/// An outlined text field 40 high (the web's `.field input`); `trailing` draws an icon at its
/// end. Returns the text edit's response (it loses the focus on Enter too).
pub(super) fn field(ui: &mut Ui, id: Id, buf: &mut String, width: f32, trailing: Option<Icon>, enabled: bool) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, frame) = ui.allocate_exact_size(vec2(width, 40.0), if enabled { Sense::click() } else { Sense::hover() });
    let frame = if enabled { frame.on_hover_cursor(egui::CursorIcon::Text) } else { frame };
    if enabled && frame.clicked() {
        ui.memory_mut(|m| m.request_focus(id));
    }
    let focused = ui.memory(|m| m.has_focus(id));
    let stroke = if !enabled {
        Stroke::new(1.0, s.on_surface.gamma_multiply(0.12))
    } else if focused {
        Stroke::new(2.0, s.primary)
    } else if frame.hovered() {
        Stroke::new(1.0, s.on_surface)
    } else {
        Stroke::new(1.0, s.outline)
    };
    ui.painter().rect_stroke(rect, CornerRadius::same(4), stroke, egui::StrokeKind::Inside);
    let end = if trailing.is_some() { 40.0 } else { 14.0 };
    let text = Rect::from_min_max(rect.min + vec2(14.0, 0.0), rect.max - vec2(end, 0.0));
    let mut c = ui.new_child(UiBuilder::new().id_salt(id).max_rect(text).layout(Layout::left_to_right(Align::Center)));
    if !enabled {
        c.disable();
    }
    let color = if enabled { s.on_surface } else { s.on_surface.gamma_multiply(0.38) };
    let r = c.add(egui::TextEdit::singleline(buf).id(id).frame(Frame::NONE).margin(Margin::ZERO).font(TypeRole::BodyLarge.font_id()).text_color(color).desired_width(text.width()));
    if let Some(icon) = trailing {
        let at = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(18.0, 18.0));
        icon.widget(false, if enabled { s.on_surface_variant } else { color }, 18.0).paint_at(ui, at);
    }
    r
}

/// "13:45" of minutes since midnight.
pub(super) fn hm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60 % 24, min % 60)
}

/// A typed time: "14:30", "1430", "9:05", "9". `None` when it isn't one.
pub(super) fn parse_hm(text: &str) -> Option<u32> {
    let t = text.trim();
    let (h, m) = match t.split_once(':') {
        Some((h, m)) => (h.trim().parse::<u32>().ok()?, m.trim().parse::<u32>().ok()?),
        None if t.len() >= 3 && t.chars().all(|c| c.is_ascii_digit()) => {
            let (h, m) = t.split_at(t.len() - 2);
            (h.parse().ok()?, m.parse().ok()?)
        }
        None => (t.parse::<u32>().ok()?, 0),
    };
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// A time field ("HH:MM", a clock at its end) that saves when it is left or on Enter, not on
/// every typed digit. `Some(minutes)` once a new time was typed in; a wrong one shows the saved
/// time again.
pub(super) fn time_field(ui: &mut Ui, edits: &mut HashMap<String, String>, key: &str, cur: u32, enabled: bool) -> Option<u32> {
    let buf = edits.entry(key.to_owned()).or_insert_with(|| hm(cur));
    let r = field(ui, Id::new(("cm-time", key)), buf, 112.0, Some(Icon::Schedule), enabled);
    if r.lost_focus() {
        let v = parse_hm(buf);
        edits.remove(key);
        return v.filter(|m| *m != cur);
    }
    if !r.has_focus() {
        *buf = hm(cur);
    }
    None
}

/// Copy a text and say so.
fn copy(ui: &Ui, c: &Ctx<'_>, text: &str) {
    ui.ctx().copy_text(text.to_owned());
    c.say(tr("settings_copied"));
}

/// A line of code (an address, a command) on a tinted box as wide as the row, and a button
/// that copies it (the web's `.code`).
pub(super) fn code_line(ui: &mut Ui, c: &Ctx<'_>, text: &str, copy_tip: &str, salt: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    let (_, copy_it) = sides(
        ui,
        None,
        |ui| {
            Frame::new().fill(s.surface_container_highest).corner_radius(8).inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.add(Label::new(egui::RichText::new(text).monospace().size(13.0).color(s.on_surface)).wrap());
            });
        },
        |ui| ui.add(IconButton::new(Icon::Copy).size(Size::S).id_salt(("cm-copy", salt)).tooltip(copy_tip)).clicked(),
    );
    if copy_it {
        copy(ui, c, text);
    }
}
