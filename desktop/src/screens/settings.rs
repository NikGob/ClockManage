//! "Настройки": the week and its profiles, the study day, segment types, sounds, the look, the
//! phones, Meals, MCP, the system and the version. Every change saves at once; the backend
//! refuses what the lock doesn't allow, and the screen then shows the saved settings again.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::{Color32, Frame, Label, Margin, Response, Ui};
use nikgob_md3e::components::{Button, FilterChip, IconButton, Size, Style, Switch, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::{Ctx, Loader};
use crate::widgets;

mod about;
mod alerts;
mod day;
mod look;
mod phone;
mod segments;
mod tz;
mod week;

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
    /// The time off being picked, until it is added.
    off_from: Option<clockmanage_core::chrono::NaiveDate>,
    off_to: Option<clockmanage_core::chrono::NaiveDate>,
    autolock: day::AutolockLater,
    /// The new segment type's name takes the focus.
    focus_seg: Option<usize>,
    pwa_open: bool,
    custom_open: bool,
    picking: Option<Color32>,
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
        }
        if self.iphone_dirty.swap(false, Ordering::Relaxed) {
            self.iphone.reload();
        }
        let mut cfg = self.draft.take().unwrap_or_else(|| c.cfg.clone());
        let ctx = ui.ctx().clone();
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width().min(860.0);
            ui.vertical_centered(|ui| {
                ui.allocate_ui_with_layout(egui::vec2(w, 0.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.set_width(w);
                    self.lock_note(ui, c);
                    self.week(ui, c, &mut cfg);
                    self.study_day(ui, c, &mut cfg);
                    self.segments(ui, c, &mut cfg);
                    self.alerts(ui, c, &mut cfg);
                    self.look(ui, c, &mut cfg);
                    self.phone(ui, c, &mut cfg);
                    self.meals(ui, c, &mut cfg);
                    self.mcp(ui, c, &mut cfg);
                    self.system(ui, c, &mut cfg);
                    self.about(ui, c, &mut cfg);
                    about::signature(ui);
                });
            });
        });
        self.autolock.show(&ctx, c, &cfg);
        self.draft = Some(cfg);
    }

    pub fn entered(&mut self) {
        self.draft = None;
        self.edits.clear();
        self.iphone.reload();
    }

    pub fn config_changed(&mut self) {
        self.stale = true;
    }

    pub fn iphone_changed(&mut self) {
        self.iphone.reload();
    }

    /// Save the draft as it is now; `ok` is said once it is saved.
    fn save(&self, c: &Ctx<'_>, cfg: &Config, ok: Option<String>) {
        let n = self.saves.seq.fetch_add(1, Ordering::Relaxed) + 1;
        let saves = self.saves.clone();
        let cfg = cfg.clone();
        saves.pending.fetch_add(1, Ordering::Relaxed);
        let job = move |s: &Arc<Shared>| -> Result<(), String> {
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
        };
        match ok {
            Some(text) => c.run_say(move |s| job(s).map(|()| text)),
            None => c.run(job),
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
            ui.horizontal(|ui| {
                ui.add(Icon::Lock.widget(false, s.on_secondary_container, 20.0));
                ui.add(Label::new(TypeRole::BodyMedium.style().rich(text, s.on_secondary_container)).wrap());
            });
        });
        ui.add_space(8.0);
    }
}

// ---- pieces the sections share ----

/// A group of settings: a heading, a line under it and the rows on a surface.
fn section(ui: &mut Ui, title: Option<&str>, desc: Option<&str>, add: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.add_space(20.0);
    if let Some(t) = title {
        widgets::heading(ui, t);
        ui.add_space(4.0);
    }
    if let Some(d) = desc {
        widgets::muted(ui, d);
        ui.add_space(8.0);
    }
    widgets::surface(ui, s.surface_container_low, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        add(ui);
    });
}

/// One setting: its name (with an info tooltip), a line under it, the controls on the right.
/// The right side is laid out right to left: add its controls last first.
fn row(ui: &mut Ui, title: &str, info_tip: Option<&str>, desc: Option<&str>, right: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    egui::Sides::new().shrink_left().wrap().height(48.0).show(
        ui,
        |ui| {
            ui.vertical(|ui| {
                ui.horizontal(|ui| {
                    ui.label(TypeRole::BodyLarge.style().rich(title, s.on_surface));
                    if let Some(t) = info_tip {
                        info(ui, t);
                    }
                });
                if let Some(d) = desc.filter(|d| !d.is_empty()) {
                    widgets::muted(ui, d);
                }
            });
        },
        right,
    );
}

/// The "i" whose tooltip holds the longer explanation.
fn info(ui: &mut Ui, text: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    let r = ui.add(Icon::Info.widget(false, s.on_surface_variant, 18.0));
    tip(&r, text);
}

/// A tooltip that wraps (the explanations are paragraphs).
fn tip(r: &Response, text: &str) {
    if text.is_empty() || !r.ctx.data(|d| d.get_temp::<bool>(egui::Id::new("md3e-tooltips"))).unwrap_or(true) {
        return;
    }
    let s = Theme::get(&r.ctx).scheme;
    let mut t = egui::Tooltip::for_widget(r).width(340.0);
    t.popup = t.popup.frame(Frame::new().fill(s.inverse_surface).corner_radius(4).inner_margin(Margin::symmetric(8, 6)));
    t.show(|ui| {
        ui.add(Label::new(TypeRole::BodySmall.style().rich(text, s.inverse_on_surface)).wrap());
    });
}

/// A switch; `Some(new)` when flipped.
fn switch(ui: &mut Ui, salt: &str, on: bool, label: &str, tip_text: Option<&str>, enabled: bool) -> Option<bool> {
    let mut v = on;
    let r = ui.add(Switch::new(&mut v).enabled(enabled).label(label).id_salt(("cm-set-sw", salt)));
    if let Some(t) = tip_text {
        tip(&r, t);
    }
    (r.changed() && v != on).then_some(v)
}

/// A small text over a control (the segment rows' "Alarm", "Up to"…).
fn small(ui: &mut Ui, text: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.label(TypeRole::LabelMedium.style().rich(text, s.on_surface_variant));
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
struct Step<'a> {
    min: u32,
    max: u32,
    step: u32,
    unit: &'a str,
    ceil: u32,
}

/// − value + for minutes or seconds; `Some(new)` after a click.
fn stepper(ui: &mut Ui, salt: &str, v: u32, st: &Step<'_>) -> Option<u32> {
    let s = Theme::get(ui.ctx()).scheme;
    let hi = st.max.min(st.ceil);
    let down = snap(v, false, st.step);
    let up = snap(v, true, st.step);
    let mut out = None;
    let mut minus = |ui: &mut Ui| {
        let r = ui.add(IconButton::new(Icon::Remove).size(Size::Xs).style(Style::Tonal).enabled(down >= i64::from(st.min)).id_salt(("cm-step-", salt)).tooltip(format!("{}: {} {}", tr("settings_less"), down, st.unit)));
        if r.clicked() {
            out = Some(down.clamp(i64::from(st.min), i64::from(hi.max(st.min))) as u32);
        }
    };
    let value = |ui: &mut Ui| {
        ui.add_sized([64.0, 32.0], Label::new(TypeRole::TitleSmall.style().rich(format!("{v} {}", st.unit), s.on_surface)));
    };
    let mut plus_out = None;
    let mut plus = |ui: &mut Ui| {
        let r = ui.add(IconButton::new(Icon::Add).size(Size::Xs).style(Style::Tonal).enabled(up <= i64::from(hi)).id_salt(("cm-step+", salt)).tooltip(format!("{}: {} {}", tr("settings_more"), up, st.unit)));
        if r.clicked() {
            plus_out = Some(up.clamp(i64::from(st.min), i64::from(hi.max(st.min))) as u32);
        }
    };
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        if rtl(ui) {
            plus(ui);
            value(ui);
            minus(ui);
        } else {
            minus(ui);
            value(ui);
            plus(ui);
        }
    });
    out.or(plus_out).filter(|n| *n != v)
}

/// One of a few (the theme, the language, the agent's access): `Some(picked)` after a click.
/// Each option: value, label, tooltip, enabled.
fn choice<T: Copy + PartialEq>(ui: &mut Ui, salt: &str, cur: T, opts: &[(T, &str, Option<&str>, bool)]) -> Option<T> {
    let mut out = None;
    let mut one = |ui: &mut Ui, i: usize| {
        let (v, label, tip_text, enabled) = opts[i];
        let r = ui.add(FilterChip::new(label, v == cur).one_of().enabled(enabled).id_salt(("cm-choice", salt, i)));
        if let Some(t) = tip_text {
            tip(&r, t);
        }
        if r.clicked() && enabled && v != cur {
            out = Some(v);
        }
    };
    if rtl(ui) {
        for i in (0..opts.len()).rev() {
            one(ui, i);
        }
    } else {
        for i in 0..opts.len() {
            one(ui, i);
        }
    }
    out
}

fn rtl(ui: &Ui) -> bool {
    ui.layout().main_dir() == egui::Direction::RightToLeft
}

/// A labelled button (the right side of a row, the dialogs' extras).
fn btn(ui: &mut Ui, label: &str, icon: Option<Icon>, style: Style, enabled: bool) -> Response {
    let mut b = Button::new(label).style(style).size(Size::S).enabled(enabled);
    if let Some(i) = icon {
        b = b.icon(i);
    }
    ui.add(b)
}

/// "13:45" of minutes since midnight.
fn hm(min: u32) -> String {
    format!("{:02}:{:02}", min / 60 % 24, min % 60)
}

/// A typed time: "14:30", "1430", "9:05", "9". `None` when it isn't one.
fn parse_hm(text: &str) -> Option<u32> {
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

/// A time field ("HH:MM") that saves when it is left or on Enter, not on every typed digit.
/// `Some(minutes)` once a new time was typed in; a wrong one shows the saved time again.
fn time_field(ui: &mut Ui, edits: &mut HashMap<String, String>, key: &str, label: &str, cur: u32, enabled: bool) -> Option<u32> {
    let buf = edits.entry(key.to_owned()).or_insert_with(|| hm(cur));
    let out = TextField::new(buf, label).outlined().width(116.0).enabled(enabled).id_salt(("cm-time", key)).show(ui);
    if out.submitted || out.response.lost_focus() {
        let v = parse_hm(buf);
        edits.remove(key);
        return v.filter(|m| *m != cur);
    }
    if !out.response.has_focus() {
        *buf = hm(cur);
    }
    None
}

/// Copy a text and say so.
fn copy(ui: &Ui, c: &Ctx<'_>, text: &str) {
    ui.ctx().copy_text(text.to_owned());
    c.say(tr("settings_copied"));
}
