//! "План дня": today's plan and the templates of the Full / Light / Off days. Blocks and
//! planned segments in a list: names, lengths in steps, up / down, remove; during a running
//! study day the worked time can't be cut.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::config::DayKind;
use clockmanage_core::day::{ItemKind, Mode, PlanBlock};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use clockmanage_core::Config;
use egui::text::LayoutJob;
use egui::{Color32, CornerRadius, Margin, Sense, Ui};
use nikgob_md3e::components::{Button, Checkbox, Dialog, FilterChip, IconButton, Menu, MenuItem, Size, Style, TextField, TooltipExt};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::Ctx;
use crate::widgets;

/// A study block grows and shrinks by this many minutes, up to [`MAX_BLOCK`].
const STEP: u32 = 15;
const MAX_BLOCK: u32 = 480;
/// A planned segment: by 5 minutes, up to 4 hours.
const SEG_STEP: u32 = 5;
const MAX_SEG: u32 = 240;
/// Where another screen leaves the template tab to open (see [`open_template`]).
const TAB_KEY: &str = "cm-plan-open-tab";

/// "3 h 30 min · Math, Physics": the study time (segments are not study) and the names.
pub fn summary(plan: &[PlanBlock]) -> String {
    if plan.is_empty() {
        return tr("ui_no_plan").into();
    }
    let total: u32 = plan.iter().filter(|b| b.kind.is_study()).map(|b| b.minutes).sum();
    let (h, m) = (total / 60, total % 60);
    let mut time = vec![];
    if h > 0 {
        time.push(format!("{h} {}", tr("ui_h")));
    }
    if m > 0 || h == 0 {
        time.push(format!("{m} {}", tr("overlay_min")));
    }
    format!("{} · {}", time.join(" "), plan.iter().map(|b| b.name.as_str()).collect::<Vec<_>>().join(", "))
}

/// Open the plan screen on the template of `kind` (Settings → a day type's plan): call it,
/// then navigate to [`super::Route::Plan`].
#[allow(dead_code)] // Settings' "edit the template" links call it.
pub fn open_template(ctx: &egui::Context, kind: DayKind) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(TAB_KEY), kind));
}

/// "1.5 h", "45 min", "2 h".
fn hours_label(min: u32) -> String {
    if min % 60 == 0 {
        tr!("app_h", h = min / 60)
    } else if min < 60 {
        tr!("ui_minutes_label", min = min)
    } else {
        format!("{} {}", widgets::dec(f64::from(min) / 60.0, 2), tr("ui_h"))
    }
}

/// The parts a block of `min` runs in: `seg` each, a short tail (under 15) merged into the last.
fn parts(min: u32, seg: u32) -> Vec<u32> {
    let seg = seg.max(1);
    let mut out = vec![];
    let mut done = 0;
    while done < min {
        let rem = min - done;
        let s = if rem > seg && rem - seg < 15 { rem } else { seg.min(rem) };
        out.push(s);
        done += s;
    }
    out
}

/// Text with `<b>…</b>` from a locale string: the bold parts in a heavier weight.
fn bold_tags(ui: &mut Ui, text: &str, color: Color32, strong: Color32) {
    let style = TypeRole::BodyMedium.style();
    let mut job = LayoutJob::default();
    let (mut rest, mut bold) = (text, false);
    loop {
        let tag = if bold { "</b>" } else { "<b>" };
        let (part, next) = match rest.find(tag) {
            Some(i) => (&rest[..i], Some(&rest[i + tag.len()..])),
            None => (rest, None),
        };
        if !part.is_empty() {
            let f = if bold { style.with_weight(700).text_format(strong) } else { style.text_format(color) };
            job.append(part, 0.0, f);
        }
        match next {
            Some(n) => {
                rest = n;
                bold = !bold;
            }
            None => break,
        }
    }
    job.wrap.max_width = ui.available_width();
    ui.add(egui::Label::new(job).wrap());
}

/// What is edited: today's plan, or the template of a day type.
#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Target {
    #[default]
    Today,
    Kind(DayKind),
}

impl Target {
    fn key(self) -> &'static str {
        match self {
            Target::Today => "today",
            Target::Kind(k) => k.key(),
        }
    }
}

/// One editable row; today's rows carry the block's progress.
struct Row {
    uid: u64,
    name: String,
    minutes: u32,
    seg: bool,
    work_ms: i64,
    started: bool,
    done: bool,
}

impl Row {
    /// What goes to the backend.
    fn item(&self) -> PlanBlock {
        PlanBlock { name: self.name.trim().to_owned(), minutes: self.minutes, kind: if self.seg { ItemKind::Break } else { ItemKind::Study } }
    }

    fn touched(&self) -> bool {
        self.started || self.work_ms > 0
    }

    /// Under a minute worked: a misclick start, the block may still go.
    fn noise(&self) -> bool {
        self.work_ms < 60_000
    }

    /// Whole minutes worked, rounded down.
    fn done_min(&self) -> u32 {
        u32::try_from(self.work_ms.max(0) / 60_000).unwrap_or(u32::MAX)
    }
}

#[derive(Clone, Copy)]
enum RowAct {
    Minus,
    Plus,
    Up,
    Down,
    Remove,
}

#[derive(Default)]
pub struct Plan {
    target: Target,
    rows: Vec<Row>,
    /// The plan as loaded: the dirty check.
    base: Vec<PlanBlock>,
    /// A study day runs under the lock: started blocks keep their worked minutes.
    locked: bool,
    started: bool,
    seg: u32,
    today_kind: DayKind,
    save_template: bool,
    /// "date|target" of what the rows hold: a reload of the same keeps the edits.
    loaded_for: String,
    loaded: bool,
    /// Load on the next frame; `true` drops the edits.
    want: Option<bool>,
    next_uid: u64,
    focus: Option<u64>,
    /// Asked to switch tabs with unsaved edits.
    switch_to: Option<Target>,
    /// What a successful save leaves: the state and config after it.
    fresh: Arc<Mutex<Option<(View, Config)>>>,
    busy: Arc<AtomicBool>,
}

impl Plan {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let ctx = ui.ctx().clone();
        let tab_id = egui::Id::new(TAB_KEY);
        if let Some(k) = ctx.data(|d| d.get_temp::<DayKind>(tab_id)) {
            ctx.data_mut(|d| d.remove::<DayKind>(tab_id));
            self.target = Target::Kind(k);
            self.want = Some(true);
        }
        let fresh = self.fresh.lock().unwrap_or_else(|e| e.into_inner()).take();
        if let Some((v, cfg)) = fresh {
            self.load(&v, &cfg, true);
        } else if !self.loaded || self.want.is_some() {
            let force = self.want.unwrap_or(true);
            self.load(&c.snap.view, c.cfg, force);
        }
        self.want = None;

        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(760.0));
            self.tabs(ui, c);
            ui.add_space(12.0);
            if self.locked && self.target == Target::Today {
                self.lock_note(ui);
                ui.add_space(12.0);
            }
            self.hint(ui);
            ui.add_space(16.0);
            self.rows_ui(ui);
            ui.add_space(12.0);
            self.add_buttons(ui, c);
            ui.add_space(20.0);
            self.footer(ui, c);
            ui.add_space(24.0);
        });
        self.switch_dialog(&ctx, c);
    }

    /// Opened from the rail: today's plan, as loaded now (unsaved edits go, as in a new visit).
    pub fn entered(&mut self) {
        self.target = Target::Today;
        self.switch_to = None;
        self.want = Some(true);
    }

    /// The config changed: reload unless there are edits to this same plan.
    pub fn config_changed(&mut self) {
        self.want = Some(self.want.unwrap_or(false));
    }

    fn load(&mut self, v: &View, cfg: &Config, force: bool) {
        let key = format!("{}|{}", v.date, self.target.key());
        if !force && self.loaded && self.dirty() && self.loaded_for == key {
            return;
        }
        self.loaded_for = key;
        self.loaded = true;
        self.seg = cfg.timing.work_segment_min;
        self.today_kind = v.kind;
        self.started = v.started;
        self.locked = v.lock.base && v.started && v.mode == Mode::Plan && v.lock.reason != "single";
        let mut uid = self.next_uid;
        let mut next = || {
            uid += 1;
            uid
        };
        self.rows = match self.target {
            Target::Today => v
                .blocks
                .iter()
                .map(|b| Row { uid: next(), name: b.name.clone(), minutes: b.minutes, seg: b.kind == ItemKind::Break, work_ms: b.work_ms, started: b.started, done: b.done })
                .collect(),
            Target::Kind(k) => cfg
                .profiles
                .get(k)
                .plan
                .iter()
                .map(|b| Row { uid: next(), name: b.name.clone(), minutes: b.minutes, seg: b.is_break(), work_ms: 0, started: false, done: false })
                .collect(),
        };
        self.next_uid = uid;
        self.base = self.rows.iter().map(Row::item).collect();
        self.save_template = false;
        self.focus = None;
    }

    fn new_uid(&mut self) -> u64 {
        self.next_uid += 1;
        self.next_uid
    }

    fn dirty(&self) -> bool {
        self.rows.iter().map(Row::item).collect::<Vec<_>>() != self.base || (self.target == Target::Today && self.save_template)
    }

    /// The shortest a block may get: during the lock a started one keeps its worked minutes
    /// (the same limit the backend and the agent see).
    fn min_for(&self, r: &Row) -> u32 {
        if self.locked && r.touched() {
            r.done_min().max(1)
        } else {
            STEP
        }
    }

    fn switch(&mut self, t: Target, c: &Ctx<'_>) {
        self.target = t;
        self.switch_to = None;
        self.load(&c.snap.view, c.cfg, true);
    }

    /// Today · Full · Light · Day off.
    fn tabs(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        let mut pick = None;
        ui.horizontal_wrapped(|ui| {
            let r = ui.add(FilterChip::new(tr("main_today"), self.target == Target::Today).icon(Icon::Timer).one_of().id_salt("plan-tab-today"));
            if r.md3_tooltip(tr("plan_plan_for_today_only"), None).clicked() {
                pick = Some(Target::Today);
            }
            for k in DayKind::ALL {
                let icon = match k {
                    DayKind::Full => Icon::Bolt,
                    DayKind::Light => Icon::Eco,
                    DayKind::Off => Icon::Weekend,
                };
                let tip = tr!("plan_template_every_day_starts_like_this", k = k.label().to_lowercase());
                let r = ui.add(FilterChip::new(k.label(), self.target == Target::Kind(k)).icon(icon).one_of().id_salt(("plan-tab", k.key())));
                if r.md3_tooltip(&tip, None).clicked() {
                    pick = Some(Target::Kind(k));
                }
            }
        });
        if let Some(t) = pick.filter(|t| *t != self.target) {
            if self.dirty() {
                self.switch_to = Some(t);
            } else {
                self.switch(t, c);
            }
        }
    }

    fn switch_dialog(&mut self, ctx: &egui::Context, c: &Ctx<'_>) {
        let Some(t) = self.switch_to else { return };
        let mut open = true;
        let out = Dialog::new("cm-plan-switch", tr("plan_not_saved"))
            .supporting(tr("plan_changes_to_this_plan_will_be"))
            .action(tr("ui_cancel"))
            .action(tr("plan_switch"))
            .show(ctx, &mut open);
        if out.action == Some(1) {
            self.switch(t, c);
        } else if !open || out.action.is_some() || out.dismissed {
            self.switch_to = None;
        }
    }

    /// "A study day is running": what may still change.
    fn lock_note(&self, ui: &mut Ui) {
        let s = Theme::get(ui.ctx()).scheme;
        egui::Frame::new()
            .fill(s.secondary_container)
            .corner_radius(CornerRadius::same(16))
            .inner_margin(Margin::symmetric(16, 12))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.horizontal_top(|ui| {
                    ui.add(Icon::Lock.widget(false, s.on_secondary_container, 20.0));
                    ui.vertical(|ui| {
                        ui.label(TypeRole::TitleSmall.style().rich(tr("plan_a_study_day_is_running"), s.on_secondary_container));
                        widgets::text(ui, TypeRole::BodyMedium, tr("plan_blocks_not_started_can_be_shortened"), s.on_secondary_container);
                    });
                });
            });
    }

    fn hint(&self, ui: &mut Ui) {
        let s = Theme::get(ui.ctx()).scheme;
        let text = match self.target {
            Target::Today => tr!("plan_every_block_runs_in_parts_of", seg = self.seg),
            Target::Kind(k) => {
                let unless = if k == self.today_kind && !self.started { tr("plan_template_unless_untouched") } else { "" };
                tr!("plan_the_day_template_every_such_day", target = k.label(), unless = unless)
            }
        };
        bold_tags(ui, &text, s.on_surface_variant, s.on_surface);
    }

    fn rows_ui(&mut self, ui: &mut Ui) {
        let s = Theme::get(ui.ctx()).scheme;
        let tpl = self.target != Target::Today;
        if self.rows.is_empty() {
            widgets::muted(ui, if self.target == Target::Kind(DayKind::Off) { tr("plan_no_plan_on_a_day_off") } else { tr("plan_empty_add_the_first_block_e") });
            return;
        }
        let n = self.rows.len();
        let mut act = None;
        for i in 0..n {
            let min = self.min_for(&self.rows[i]);
            let focus = self.focus;
            let r = &mut self.rows[i];
            let (fill, fg) = if r.seg { (s.tertiary_container, s.on_tertiary_container) } else { (s.surface_container_low, s.on_surface) };
            // A planned segment that already ran (or runs) keeps its name and length.
            let taken = r.seg && !tpl && r.started;
            let name_on = if r.seg { !taken } else { tpl || !(r.started && !r.noise()) };
            let can_remove = r.seg || tpl || !r.touched() || r.noise();
            let (less_on, more_on, step) = if r.seg {
                (r.minutes > SEG_STEP && !taken, r.minutes + SEG_STEP <= MAX_SEG && !taken, SEG_STEP)
            } else {
                (r.minutes > min, r.minutes + STEP <= MAX_BLOCK, STEP)
            };
            let mut focused = false;
            egui::Frame::new()
                .fill(fill)
                .corner_radius(CornerRadius::same(16))
                .inner_margin(Margin::symmetric(12, 8))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal(|ui| {
                        let name_w = (ui.available_width() - 420.0).max(140.0);
                        let label = format!("{} {}", if r.seg { tr("config_segment") } else { tr("plan_block_name") }, i + 1);
                        let want_focus = focus == Some(r.uid);
                        let _ = TextField::new(&mut r.name, label)
                            .outlined()
                            .width(name_w)
                            .background(fill)
                            .enabled(name_on)
                            .request_focus(want_focus)
                            .id_salt(("plan-name", r.uid))
                            .show(ui);
                        focused = want_focus;
                        let max_len = if r.seg { 24 } else { 40 };
                        if r.name.chars().count() > max_len {
                            r.name = r.name.chars().take(max_len).collect();
                        }
                        let unit = tr("overlay_min");
                        let less = ui.add(IconButton::new(Icon::Remove).enabled(less_on).tooltip(format!("{} {step} {unit}", tr("plan_less_by"))).id_salt(("plan-less", r.uid)));
                        let (big, small) = if r.seg {
                            let small = if taken {
                                if r.done { tr("plan_done") } else { tr("stats_running") }
                            } else {
                                tr("plan_segment_not_study")
                            };
                            (format!("{} {unit}", r.minutes), small.to_string())
                        } else {
                            let p = parts(r.minutes, self.seg).iter().map(u32::to_string).collect::<Vec<_>>().join(" + ");
                            (hours_label(r.minutes), format!("{p} {unit}"))
                        };
                        ui.allocate_ui_with_layout(egui::vec2(150.0, 48.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.set_width(150.0);
                            ui.label(TypeRole::TitleMedium.style().rich(big, fg));
                            ui.add(egui::Label::new(TypeRole::BodySmall.style().rich_para(small, nikgob_md3e::with_opacity(fg, 0.75))).wrap());
                        });
                        let more = ui.add(IconButton::new(Icon::Add).enabled(more_on).tooltip(format!("{} {step} {unit}", tr("plan_more_by"))).id_salt(("plan-more", r.uid)));
                        let up = ui.add(IconButton::new(Icon::Up).enabled(i > 0).tooltip(tr("plan_up")).id_salt(("plan-up", r.uid)));
                        let down = ui.add(IconButton::new(Icon::Down).enabled(i + 1 < n).tooltip(tr("plan_down")).id_salt(("plan-down", r.uid)));
                        let tip = if taken { tr("plan_it_leaves_the_plan_but_stays") } else { tr("plan_remove") };
                        let del = ui.add(IconButton::new(Icon::Delete).enabled(can_remove).tooltip(tip).id_salt(("plan-del", r.uid)));
                        for (resp, a) in [(less, RowAct::Minus), (more, RowAct::Plus), (up, RowAct::Up), (down, RowAct::Down), (del, RowAct::Remove)] {
                            if resp.clicked() {
                                act = Some((i, a));
                            }
                        }
                    });
                    // A started block: how much of it is worked.
                    if !r.seg && r.started && !tpl {
                        ui.add_space(6.0);
                        let done = r.done_min();
                        ui.horizontal(|ui| {
                            let w = (ui.available_width() - 180.0).max(80.0);
                            ui.allocate_ui(egui::vec2(w, 6.0), |ui| widgets::bar(ui, done as f32 / r.minutes.max(1) as f32, 6.0));
                            let t = format!("{done} {} {} {}{}", tr("dialog_of"), r.minutes, tr("overlay_min"), if r.done { tr("plan_suffix_done") } else { "" });
                            ui.label(TypeRole::BodySmall.style().rich(t, s.on_surface_variant));
                        });
                    }
                });
            if focused {
                self.focus = None;
            }
            ui.add_space(8.0);
        }
        if let Some((i, a)) = act {
            let min = self.min_for(&self.rows[i]);
            let r = &mut self.rows[i];
            match a {
                RowAct::Plus => r.minutes = if r.seg { (r.minutes + SEG_STEP).min(MAX_SEG) } else { (r.minutes + STEP).min(MAX_BLOCK) },
                RowAct::Minus => r.minutes = if r.seg { r.minutes.saturating_sub(SEG_STEP).max(SEG_STEP) } else { r.minutes.saturating_sub(STEP).max(min) },
                RowAct::Up => self.rows.swap(i - 1, i),
                RowAct::Down => self.rows.swap(i, i + 1),
                RowAct::Remove => {
                    self.rows.remove(i);
                }
            }
        }
    }

    /// "Add block" and "Add segment" (a menu of the segment types).
    fn add_buttons(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        ui.horizontal(|ui| {
            if widgets::button(ui, tr("plan_add_block"), Some(Icon::Add), Style::Outlined, Size::S, true).clicked() {
                let uid = self.new_uid();
                self.rows.push(Row { uid, name: String::new(), minutes: 90, seg: false, work_ms: 0, started: false, done: false });
                self.focus = Some(uid);
            }
            let anchor = ui.add(Button::new(tr("plan_add_segment")).icon(Icon::Coffee).style(Style::Text).size(Size::S)).md3_tooltip(tr("plan_lunch_a_nap_a_walk_stands"), None);
            let types = &c.cfg.segments;
            let mut menu = Menu::new("cm-plan-segment").group_label(tr("plan_a_segment_in_the_plan"));
            for t in types {
                let sub = format!("{} {}{}", t.minutes, tr("overlay_min"), if t.alarm { tr("plan_alarm") } else { "" });
                menu = menu.item(MenuItem::new(t.name.clone()).icon(if t.alarm { Icon::Alarm } else { Icon::Coffee }).shortcut(sub));
            }
            menu = menu.divider().group_label(tr("plan_starts_by_itself_when_the_block"));
            if let Some(t) = menu.attach(&anchor).and_then(|i| types.get(i)) {
                let uid = self.new_uid();
                self.rows.push(Row { uid, name: t.name.clone(), minutes: t.minutes, seg: true, work_ms: 0, started: false, done: false });
            }
        });
    }

    /// "Save, also as the template", Reset, Save.
    fn footer(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        let s = Theme::get(ui.ctx()).scheme;
        let today = self.target == Target::Today;
        let dirty = self.dirty();
        let busy = self.busy.load(Ordering::Relaxed);
        let can_save = dirty && !self.rows.iter().any(|r| r.name.trim().is_empty()) && !(today && self.started && self.rows.is_empty());
        let mut save = false;
        let mut reset = false;
        ui.horizontal(|ui| {
            if today {
                let tip = tr("plan_the_next_days_of_this_type");
                let label = tr!("plan_save_also_as_the_template", today_kind = self.today_kind.label());
                ui.add(Checkbox::new(&mut self.save_template).label(label.clone()).id_salt("plan-tpl")).md3_tooltip(tip, None);
                let l = ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich(label, s.on_surface)).sense(Sense::click())).md3_tooltip(tip, None);
                if l.clicked() {
                    self.save_template = !self.save_template;
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let label = if today { tr("plan_save_plan") } else { tr("plan_save_template") };
                save = widgets::button(ui, label, Some(Icon::Check), Style::Filled, Size::S, can_save && !busy).clicked();
                reset = widgets::button(ui, tr("plan_reset"), None, Style::Text, Size::S, dirty && !busy).clicked();
            });
        });
        if reset {
            self.load(&c.snap.view, c.cfg, true);
        }
        if save {
            self.save(c);
        }
    }

    fn save(&mut self, c: &Ctx<'_>) {
        let blocks: Vec<PlanBlock> = self.rows.iter().map(Row::item).collect();
        let (fresh, busy) = (self.fresh.clone(), self.busy.clone());
        busy.store(true, Ordering::Relaxed);
        match self.target {
            Target::Today => {
                let (tpl, kind) = (self.save_template, self.today_kind);
                c.run_say(move |s| {
                    let r = app::set_plan(s, blocks, tpl).map(|()| {
                        if tpl {
                            tr!("plan_plan_saved_and_made_the_template", today_kind = kind.label())
                        } else {
                            tr("plan_todays_plan_saved").to_string()
                        }
                    });
                    saved(s, &fresh, &busy, r)
                });
            }
            Target::Kind(k) => c.run_say(move |s| {
                // A fresh config: the one on screen may be stale (the agent, another save).
                let mut next = app::get_config(s);
                next.profiles.get_mut(k).plan = blocks;
                let r = app::save_config(s, next).map(|_| tr!("plan_the_template_saved", target = k.label()));
                saved(s, &fresh, &busy, r)
            }),
        }
    }
}

/// After a save: on success the screen reloads from the state and config it left.
fn saved(s: &Arc<Shared>, fresh: &Mutex<Option<(View, Config)>>, busy: &AtomicBool, r: Result<String, String>) -> Result<String, String> {
    if r.is_ok() {
        *fresh.lock().unwrap_or_else(|e| e.into_inner()) = Some((app::get_state(s).view, app::get_config(s)));
    }
    busy.store(false, Ordering::Relaxed);
    r
}
