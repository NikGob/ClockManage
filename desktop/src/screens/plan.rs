//! "План дня": today's plan and the templates of the Full / Light / Off days. Blocks and
//! planned segments in a list: names, lengths in steps, up / down, remove; during a running
//! study day the worked time can't be cut.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::config::DayKind;
use clockmanage_core::day::{ItemKind, Mode, PlanBlock};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use clockmanage_core::Config;
use egui::emath::TSTransform;
use egui::text::{LayoutJob, TextWrapping};
use egui::{pos2, vec2, Align, Color32, CornerRadius, Id, Layout, Margin, Rect, Sense, Stroke, Ui, UiBuilder};
use nikgob_md3e::components::checkbox::{BOX as CHECK_BOX, SIZE as CHECKBOX};
use nikgob_md3e::components::{anim, paint, Button, Checkbox, Dialog, IconButton, Menu, MenuItem, Radii, Size, Style, TooltipExt};
use nikgob_md3e::{over, with_opacity, Icon, Theme, TypeRole, TypeStyle};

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

/// A row's parts, as the web UI's `.prow` grid: the name (at least [`NAME_MIN`]), the stepper
/// (− value +) and the tools (up, down, remove), [`GAP`] apart.
const ICON_BTN: f32 = 40.0;
const VALUE_W: f32 = 150.0;
const STEPPER_W: f32 = ICON_BTN * 2.0 + VALUE_W + 8.0;
const TOOLS_W: f32 = ICON_BTN * 3.0;
const NAME_MIN: f32 = 140.0;
const GAP: f32 = 12.0;
const LINE_H: f32 = 48.0;
/// A removed row fades out this long before it leaves the list.
const REMOVE_SECS: f64 = 0.15;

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
pub fn open_template(ctx: &egui::Context, kind: DayKind) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new(TAB_KEY), kind));
}

/// "1.5 h", "45 min", "2 h".
fn hours_label(min: u32) -> String {
    if min.is_multiple_of(60) {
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

/// One line of text cut with "…" at `max_w`, laid out to be painted in any colour.
fn line(ui: &Ui, text: &str, style: TypeStyle, max_w: f32) -> Arc<egui::Galley> {
    let mut job = style.job(text, Color32::PLACEHOLDER);
    job.wrap = TextWrapping::truncate_at_width(max_w.max(1.0));
    ui.painter().layout_job(job)
}

/// The width a kit button of this label takes (Size::S): the label, its padding, an icon.
fn button_w(ui: &Ui, label: &str, icon: bool) -> f32 {
    let w = line(ui, label, TypeRole::LabelLarge.style(), f32::INFINITY).size().x + 2.0 * Size::S.side_padding();
    (w + if icon { Size::S.button_icon() + Size::S.gap() } else { 0.0 }).max(Size::S.height())
}

/// The web UI's segmented buttons: one outlined pill split in parts, the chosen part filled,
/// with a check that grows in. A window too narrow for one line gets them in a grid of two
/// columns. Returns the part clicked, if it isn't the chosen one.
fn segmented(ui: &mut Ui, id: Id, parts: &[(String, String)], selected: usize) -> Option<usize> {
    const H: f32 = 40.0;
    const R: f32 = H / 2.0;
    const CHECK: f32 = 18.0;
    const SLOT: f32 = CHECK + 8.0;
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let (s, motion) = (theme.scheme, theme.motion);
    let style = TypeRole::LabelLarge.emphasized();
    let n = parts.len();
    let slots: Vec<f32> = (0..n).map(|i| anim::f32(&ctx, id.with(("check", i)), if i == selected { SLOT } else { 0.0 }, motion.fast_spatial).max(0.0)).collect();
    let texts: Vec<f32> = parts.iter().map(|(l, _)| line(ui, l, style, f32::INFINITY).size().x).collect();
    let text_sum: f32 = texts.iter().sum();
    // Narrow: less padding first, then two rows of equal parts.
    let avail = ui.available_width();
    let pad = ((avail - text_sum - SLOT) / (2.0 * n as f32)).clamp(10.0, 16.0);
    let one_row = text_sum + SLOT + 2.0 * pad * n as f32 <= avail;
    let (cols, rows) = if one_row { (n, 1) } else { (n.div_ceil(2), 2) };
    let cell_w = avail / cols as f32;
    let widths: Vec<f32> = (0..n).map(|i| if one_row { 2.0 * pad + slots[i] + texts[i] } else { cell_w }).collect();
    let total_w = if one_row { widths.iter().sum() } else { avail };
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, H * rows as f32), Sense::hover());
    let mut picked = None;
    let mut x = rect.left();
    for (i, (label, tip)) in parts.iter().enumerate() {
        let (col, row) = (i % cols, i / cols);
        if col == 0 {
            x = rect.left();
        }
        let r = Rect::from_min_size(pos2(x, rect.top() + H * row as f32), vec2(widths[i], H));
        x += widths[i];
        let sel = i == selected;
        let resp = ui.interact(r, id.with(("part", i)), Sense::click());
        let fill = anim::color(&ctx, id.with(("fill", i)), if sel { s.secondary_container } else { Color32::TRANSPARENT }, motion.fast_effects);
        let fg = anim::color(&ctx, id.with(("fg", i)), if sel { s.on_secondary_container } else { s.on_surface }, motion.fast_effects);
        // The outer corners of the whole shape are round, the inner ones square.
        let (first_col, last_col) = (col == 0, col + 1 == cols || i + 1 == n);
        let (top, bottom) = (row == 0, row + 1 == rows);
        let corner = |a: bool, b: bool| if a && b { R } else { 0.0 };
        let radii = Radii([corner(first_col, top), corner(last_col, top), corner(last_col, bottom), corner(first_col, bottom)]);
        let painter = ui.painter();
        paint::container(painter, r, radii, fill, Stroke::NONE);
        let layer = if resp.is_pointer_button_down_on() {
            0.10
        } else if resp.hovered() {
            0.08
        } else {
            0.0
        };
        let layer = anim::fraction(&ctx, id.with(("layer", i)), layer, motion.fast_effects);
        paint::state_layer(painter, r, radii, fg, layer);
        let g = line(ui, label, style, r.width() - 2.0 * pad - slots[i]);
        // In a grid the check and the label stand in the middle of the cell.
        let left = if one_row { r.left() + pad } else { r.center().x - (slots[i] + g.size().x) / 2.0 };
        let k = (slots[i] / SLOT).clamp(0.0, 1.2);
        if k > 0.02 {
            let c = pos2(left + CHECK / 2.0, r.center().y);
            Icon::Check.widget(false, fg, CHECK).paint_at(ui, Rect::from_center_size(c, egui::Vec2::splat(CHECK * k)));
        }
        ui.painter().galley(pos2(left + slots[i], r.center().y - g.size().y / 2.0), g, fg);
        if col > 0 {
            ui.painter().vline(r.left(), r.y_range(), Stroke::new(1.0, s.outline));
        }
        if row > 0 {
            ui.painter().hline(r.x_range(), r.top(), Stroke::new(1.0, s.outline));
        }
        if resp.has_focus() {
            paint::focus_ring(ui.painter(), r, radii, s.secondary);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, true, sel, label));
        if resp.md3_tooltip(tip, None).clicked() && !sel {
            picked = Some(i);
        }
    }
    paint::container(ui.painter(), rect.shrink(0.5), Radii::all(R), Color32::TRANSPARENT, Stroke::new(1.0, s.outline));
    picked
}

/// The row's name as the web UI has it: a line under the text, dashed while it can't change.
#[allow(clippy::too_many_arguments)]
fn name_field(ui: &mut Ui, id: Id, text: &mut String, width: f32, enabled: bool, italic: bool, hint: &str, limit: usize, focus: bool) {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(vec2(width, LINE_H), Sense::hover());
    let style = TypeStyle { size: 18.0, line_height: 24.0, tracking: 0.0, ..TypeRole::BodyLarge.style() };
    let color = if enabled { s.on_surface } else { s.on_surface_variant };
    let inner = Rect::from_min_max(pos2(rect.left() + 4.0, rect.top()), pos2(rect.right() - 4.0, rect.bottom() - 2.0));
    let mut layouter = |ui: &Ui, buf: &dyn egui::TextBuffer, _wrap: f32| {
        let mut f = style.text_format(color);
        f.line_height = None;
        f.italics = italic;
        ui.painter().layout_job(LayoutJob::single_section(buf.as_str().to_owned(), f))
    };
    let mut hint_text = egui::RichText::new(hint).font(style.font_id()).color(with_opacity(s.on_surface_variant, 0.7));
    if italic {
        hint_text = hint_text.italics();
    }
    let mut child = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::left_to_right(Align::Center)));
    let resp = egui::TextEdit::singleline(text)
        .id(id)
        .frame(egui::Frame::NONE)
        .margin(Margin::ZERO)
        .desired_width(inner.width())
        .vertical_align(Align::Center)
        .char_limit(limit)
        .interactive(enabled)
        .hint_text(hint_text)
        .layouter(&mut layouter)
        .show(&mut child)
        .response
        .response;
    if focus {
        resp.request_focus();
    }
    let focused = resp.has_focus();
    let y = rect.bottom() - if focused { 1.0 } else { 0.5 };
    let (a, b) = (pos2(rect.left(), y), pos2(rect.right(), y));
    if !enabled {
        ui.painter().extend(egui::Shape::dashed_line(&[a, b], Stroke::new(1.0, s.outline), 3.0, 3.0));
    } else if focused {
        ui.painter().line_segment([a, b], Stroke::new(2.0, s.primary));
    } else {
        ui.painter().line_segment([a, b], Stroke::new(1.0, s.outline));
    }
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

/// The animations of a row, by its uid: they live in egui's memory.
fn row_id(uid: u64, what: &str) -> Id {
    Id::new(("cm-plan-row", uid, what))
}

#[derive(Clone, Copy)]
enum RowAct {
    Minus,
    Plus,
    Up,
    Down,
    Remove,
}

/// What a row may do and shows, worked out before it is drawn.
struct RowView {
    index: usize,
    count: usize,
    tpl: bool,
    seg_min: u32,
    min: u32,
    focus: bool,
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
    /// The row fading out before it goes, and since when.
    removing: Option<(u64, f64)>,
    /// Where each row was in the list last frame, and how tall: rows that move slide there.
    tops: HashMap<u64, (f32, f32)>,
    /// The rows changed places: the next frame slides them from where they were.
    flip: bool,
    /// The row last moved up or down: it slides over the others.
    lifted: Option<u64>,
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
            // Hover layers and focus rings at the edges stay whole.
            let clip = ui.clip_rect();
            ui.set_clip_rect(clip.expand2(vec2(16.0, 0.0)));
            ui.set_max_width(ui.available_width().min(760.0));
            ui.spacing_mut().item_spacing.y = 0.0;
            self.tabs(ui, c);
            ui.add_space(16.0);
            if self.locked && self.target == Target::Today {
                self.lock_note(ui);
                ui.add_space(12.0);
            }
            self.hint(ui);
            ui.add_space(16.0);
            self.rows_ui(ui);
            ui.add_space(12.0);
            self.add_buttons(ui, c);
            ui.add_space(16.0);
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
        self.removing = None;
        self.tops.clear();
        self.flip = false;
    }

    fn new_uid(&mut self) -> u64 {
        self.next_uid += 1;
        self.next_uid
    }

    /// A new row at the end: it slides in.
    fn push(&mut self, ctx: &egui::Context, row: Row) {
        anim::fraction_starts_at(ctx, row_id(row.uid, "in"), 0.0);
        self.rows.push(row);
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
        let mut targets = vec![Target::Today];
        let mut parts = vec![(tr("main_today").to_owned(), tr("plan_plan_for_today_only").to_owned())];
        for k in DayKind::ALL {
            targets.push(Target::Kind(k));
            parts.push((k.label().to_owned(), tr!("plan_template_every_day_starts_like_this", k = k.label().to_lowercase())));
        }
        let selected = targets.iter().position(|t| *t == self.target).unwrap_or(0);
        if let Some(t) = segmented(ui, Id::new("cm-plan-tabs"), &parts, selected).map(|i| targets[i]) {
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
                    ui.spacing_mut().item_spacing = vec2(12.0, 0.0);
                    ui.add(Icon::Lock.widget(false, s.on_secondary_container, 20.0));
                    ui.vertical(|ui| {
                        ui.label(TypeRole::TitleSmall.emphasized().rich(tr("plan_a_study_day_is_running"), s.on_secondary_container));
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
        let ctx = ui.ctx().clone();
        let theme = Theme::get(&ctx);
        let (motion, reduced) = (theme.motion, theme.reduced_motion);
        let now = ctx.input(|i| i.time);
        // A removed row fades out first; the rows under it slide up after.
        if let Some((uid, at)) = self.removing {
            if reduced || now - at >= REMOVE_SECS {
                self.rows.retain(|r| r.uid != uid);
                self.removing = None;
                self.flip = true;
            } else {
                ctx.request_repaint();
            }
        }
        let tpl = self.target != Target::Today;
        if self.rows.is_empty() {
            widgets::muted(ui, if self.target == Target::Kind(DayKind::Off) { tr("plan_no_plan_on_a_day_off") } else { tr("plan_empty_add_the_first_block_e") });
            self.tops.clear();
            return;
        }
        let list_top = ui.cursor().top();
        let slide = motion.default_spatial.without_bounce();
        let mut tops = HashMap::new();
        let n = self.rows.len();
        let mut act = None;
        for i in 0..n {
            if i > 0 {
                ui.add_space(8.0);
            }
            let view = RowView { index: i, count: n, tpl, seg_min: self.seg, min: self.min_for(&self.rows[i]), focus: self.focus == Some(self.rows[i].uid) };
            let uid = self.rows[i].uid;
            // Moved rows slide from where they were (the web UI's FLIP).
            let top = ui.cursor().top() - list_top;
            let dy_id = row_id(uid, "dy");
            if let Some((prev, _)) = self.tops.get(&uid).filter(|(prev, _)| self.flip && !reduced && (prev - top).abs() > 0.5) {
                anim::shift_f32(&ctx, dy_id, prev - top);
            }
            let dy = anim::f32(&ctx, dy_id, 0.0, slide);
            // A new row comes in from a little above; a removed one shrinks away.
            let appear = anim::fraction(&ctx, row_id(uid, "in"), 1.0, motion.default_spatial);
            let gone = match self.removing {
                Some((u, at)) if u == uid => ((now - at) / REMOVE_SECS).clamp(0.0, 1.0) as f32,
                _ => 0.0,
            };
            let height = self.tops.get(&uid).map_or(72.0, |t| t.1);
            let scale = (0.96 + 0.04 * appear.min(1.0)) * (1.0 - 0.04 * gone);
            let lift = dy - 12.0 * (1.0 - appear);
            let center = pos2(ui.cursor().left() + ui.available_width() / 2.0, ui.cursor().top() + height / 2.0);
            let transform = TSTransform::new(center.to_vec2() * (1.0 - scale) + vec2(0.0, lift), scale);
            // The row moved by a click rides over the other one, lifted by a shadow that settles
            // as it lands.
            let lifted = (self.lifted == Some(uid)).then(|| (dy.abs() / 24.0).min(1.0)).filter(|k| *k > 0.01);
            let row = &mut self.rows[i];
            let mut draw = |ui: &mut Ui| {
                ui.with_visual_transform(transform, |ui| {
                    ui.multiply_opacity(appear.clamp(0.0, 1.0) * (1.0 - gone));
                    if let Some(k) = lifted {
                        let r = Rect::from_min_size(ui.cursor().min, vec2(ui.available_width(), height));
                        let shadow = egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha((46.0 * k) as u8) };
                        ui.painter().add(shadow.as_shape(r, CornerRadius::same(16)));
                    }
                    row_ui(ui, row, &view)
                })
            };
            let inner = if lifted.is_some() {
                // Painted over the rows drawn after it: a layer just above this one.
                let layer = egui::LayerId::new(ui.layer_id().order, Id::new("cm-plan-lifted"));
                ctx.set_sublayer(ui.layer_id(), layer);
                ui.scope_builder(UiBuilder::new().layer_id(layer), draw).inner
            } else {
                draw(ui)
            };
            tops.insert(uid, (top, inner.response.rect.height()));
            if view.focus {
                self.focus = None;
            }
            if let Some(a) = inner.inner {
                act = Some((i, a));
            }
        }
        self.tops = tops;
        self.flip = false;
        let Some((i, a)) = act else { return };
        let min = self.min_for(&self.rows[i]);
        let r = &mut self.rows[i];
        match a {
            RowAct::Plus | RowAct::Minus => {
                r.minutes = match (a, r.seg) {
                    (RowAct::Plus, true) => (r.minutes + SEG_STEP).min(MAX_SEG),
                    (RowAct::Plus, false) => (r.minutes + STEP).min(MAX_BLOCK),
                    (_, true) => r.minutes.saturating_sub(SEG_STEP).max(SEG_STEP),
                    (_, false) => r.minutes.saturating_sub(STEP).max(min),
                };
                // The value pops (the web UI's bump).
                if !reduced {
                    anim::snap_f32(&ctx, row_id(r.uid, "bump"), 0.86);
                }
            }
            RowAct::Up => {
                self.lifted = Some(r.uid);
                self.rows.swap(i - 1, i);
                self.flip = true;
            }
            RowAct::Down => {
                self.lifted = Some(r.uid);
                self.rows.swap(i, i + 1);
                self.flip = true;
            }
            RowAct::Remove => {
                if self.removing.is_none() {
                    self.removing = Some((r.uid, now));
                }
            }
        }
    }

    /// "Add block" and "Add segment" (a menu of the segment types).
    fn add_buttons(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        let ctx = ui.ctx().clone();
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = vec2(12.0, 8.0);
            if widgets::button(ui, tr("plan_add_block"), Some(Icon::Add), Style::Outlined, Size::S, true).clicked() {
                let uid = self.new_uid();
                self.push(&ctx, Row { uid, name: String::new(), minutes: 90, seg: false, work_ms: 0, started: false, done: false });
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
                let row = Row { uid, name: t.name.clone(), minutes: t.minutes, seg: true, work_ms: 0, started: false, done: false };
                self.push(&ctx, row);
            }
        });
    }

    /// "Save, also as the template", Reset, Save: one line, or the buttons under the box
    /// when they don't fit.
    fn footer(&mut self, ui: &mut Ui, c: &Ctx<'_>) {
        let s = Theme::get(ui.ctx()).scheme;
        let today = self.target == Target::Today;
        let dirty = self.dirty();
        let busy = self.busy.load(Ordering::Relaxed);
        let can_save = dirty && !self.rows.iter().any(|r| r.name.trim().is_empty()) && !(today && self.started && self.rows.is_empty());
        let save_label = if today { tr("plan_save_plan") } else { tr("plan_save_template") };
        let label = tr!("plan_save_also_as_the_template", today_kind = self.today_kind.label());
        let tip = tr("plan_the_next_days_of_this_type");
        let buttons_w = button_w(ui, tr("plan_reset"), false) + GAP + button_w(ui, save_label, true);
        let label_w = line(ui, &label, TypeRole::BodyMedium.style(), f32::INFINITY).size().x;
        let w = ui.available_width();
        let one_line = !today || CHECKBOX + label_w + 2.0 * GAP + buttons_w <= w;
        let mut save = false;
        let mut reset = false;
        if today {
            ui.allocate_ui_with_layout(vec2(w, LINE_H), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                // The box lines up with the rows above (its hover circle reaches out past them).
                ui.add_space(-(CHECKBOX - CHECK_BOX) / 2.0);
                ui.add(Checkbox::new(&mut self.save_template).label(label.clone()).id_salt("plan-tpl")).md3_tooltip(tip, None);
                let text = if one_line { TypeRole::BodyMedium.style().rich(&label, s.on_surface) } else { TypeRole::BodyMedium.style().rich_para(&label, s.on_surface).into() };
                let l = ui.add(egui::Label::new(text).wrap().sense(Sense::click())).md3_tooltip(tip, None);
                if l.clicked() {
                    self.save_template = !self.save_template;
                }
                if one_line {
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.spacing_mut().item_spacing.x = GAP;
                        save = widgets::button(ui, save_label, Some(Icon::Check), Style::Filled, Size::S, can_save && !busy).clicked();
                        reset = widgets::button(ui, tr("plan_reset"), None, Style::Text, Size::S, dirty && !busy).clicked();
                    });
                }
            });
        }
        if !one_line || !today {
            if today {
                ui.add_space(8.0);
            }
            ui.allocate_ui_with_layout(vec2(w, LINE_H), Layout::right_to_left(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = GAP;
                save = widgets::button(ui, save_label, Some(Icon::Check), Style::Filled, Size::S, can_save && !busy).clicked();
                reset = widgets::button(ui, tr("plan_reset"), None, Style::Text, Size::S, dirty && !busy).clicked();
            });
        }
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

/// One row: the name, the stepper and the tools on a line while they fit (the web UI's grid),
/// wrapping onto more lines in a narrow window; a started block's progress under them.
fn row_ui(ui: &mut Ui, r: &mut Row, v: &RowView) -> Option<RowAct> {
    let s = Theme::get(ui.ctx()).scheme;
    // A planned segment: a light tint of the tertiary colour, as on Today.
    let fill = if r.seg { over(s.surface, s.tertiary_container, 0.28) } else { s.surface_container_low };
    let mut act = None;
    egui::Frame::new()
        .fill(fill)
        .corner_radius(CornerRadius::same(16))
        .inner_margin(Margin { left: 16, right: 12, top: 12, bottom: 12 })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = vec2(GAP, GAP);
            let w = ui.available_width();
            // A planned segment that already ran (or runs) keeps its name and length.
            let taken = r.seg && !v.tpl && r.started;
            let name_on = if r.seg { !taken } else { v.tpl || !(r.started && !r.noise()) };
            let label = format!("{} {}", if r.seg { tr("config_segment") } else { tr("plan_block_name") }, v.index + 1);
            let limit = if r.seg { 24 } else { 40 };
            let name = |ui: &mut Ui, r: &mut Row, width: f32| name_field(ui, Id::new(("plan-name", r.uid)), &mut r.name, width, name_on, r.seg, &label, limit, v.focus);
            let band = |ui: &mut Ui, layout: Layout, add: &mut dyn FnMut(&mut Ui)| {
                ui.allocate_ui_with_layout(vec2(w, LINE_H), layout, |ui| add(ui));
            };
            let tools_band = |ui: &mut Ui, add: &mut dyn FnMut(&mut Ui)| {
                ui.allocate_ui_with_layout(vec2(w, ICON_BTN), Layout::right_to_left(Align::Center), |ui| add(ui));
            };
            let ltr = Layout::left_to_right(Align::Center);
            if w >= NAME_MIN + STEPPER_W + TOOLS_W + 2.0 * GAP {
                // name · stepper · tools
                band(ui, ltr, &mut |ui| {
                    name(ui, r, w - STEPPER_W - TOOLS_W - 2.0 * GAP);
                    stepper(ui, r, v, taken, &mut act);
                    tools(ui, r, v, taken, &mut act);
                });
            } else if w >= NAME_MIN + STEPPER_W + GAP {
                // name · stepper / tools on the right
                band(ui, ltr, &mut |ui| {
                    name(ui, r, w - STEPPER_W - GAP);
                    stepper(ui, r, v, taken, &mut act);
                });
                tools_band(ui, &mut |ui| tools_rtl(ui, r, v, taken, &mut act));
            } else {
                // name / stepper · tools (or each on its own line)
                band(ui, ltr, &mut |ui| name(ui, r, w));
                if w >= STEPPER_W + TOOLS_W + GAP {
                    band(ui, ltr, &mut |ui| {
                        stepper(ui, r, v, taken, &mut act);
                        ui.add_space(ui.available_width() - TOOLS_W);
                        tools(ui, r, v, taken, &mut act);
                    });
                } else {
                    band(ui, ltr, &mut |ui| stepper(ui, r, v, taken, &mut act));
                    tools_band(ui, &mut |ui| tools_rtl(ui, r, v, taken, &mut act));
                }
            }
            // A started block: how much of it is worked.
            if !r.seg && r.started && !v.tpl {
                progress(ui, r, w);
            }
        });
    act
}

/// − value +: the length and what it runs in (a segment: "segment · not study").
fn stepper(ui: &mut Ui, r: &Row, v: &RowView, taken: bool, act: &mut Option<RowAct>) {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let s = theme.scheme;
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        let unit = tr("overlay_min");
        let (less_on, more_on, step) = if r.seg {
            (r.minutes > SEG_STEP && !taken, r.minutes + SEG_STEP <= MAX_SEG && !taken, SEG_STEP)
        } else {
            (r.minutes > v.min, r.minutes + STEP <= MAX_BLOCK, STEP)
        };
        let less = ui.add(IconButton::new(Icon::Remove).enabled(less_on).tooltip(format!("{} {step} {unit}", tr("plan_less_by"))).id_salt(("plan-less", r.uid)));
        let (big, small) = if r.seg {
            let small = if taken {
                if r.done { tr("plan_done") } else { tr("stats_running") }
            } else {
                tr("plan_segment_not_study")
            };
            (format!("{} {unit}", r.minutes), small.to_string())
        } else {
            let p = parts(r.minutes, v.seg_min).iter().map(u32::to_string).collect::<Vec<_>>().join(" + ");
            (hours_label(r.minutes), format!("{p} {unit}"))
        };
        let (rect, _) = ui.allocate_exact_size(vec2(VALUE_W, ICON_BTN), Sense::hover());
        let bump = anim::f32(&ctx, row_id(r.uid, "bump"), 1.0, theme.motion.fast_spatial);
        let value = TypeStyle { size: 18.0, line_height: 24.0, weight: 400, tracking: 0.0 };
        let g = nikgob_md3e::typography::scale_galley(&line(ui, &big, value, VALUE_W), bump);
        ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, rect.top() + 12.0 - g.size().y / 2.0), g, s.on_surface);
        let g = line(ui, &small, TypeRole::BodySmall.style(), VALUE_W);
        ui.painter().galley(pos2(rect.center().x - g.size().x / 2.0, rect.top() + 32.0 - g.size().y / 2.0), g, s.on_surface_variant);
        let more = ui.add(IconButton::new(Icon::Add).enabled(more_on).tooltip(format!("{} {step} {unit}", tr("plan_more_by"))).id_salt(("plan-more", r.uid)));
        if less.clicked() {
            *act = Some(RowAct::Minus);
        }
        if more.clicked() {
            *act = Some(RowAct::Plus);
        }
    });
}

/// Up, down, remove.
fn tools(ui: &mut Ui, r: &Row, v: &RowView, taken: bool, act: &mut Option<RowAct>) {
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        for a in [RowAct::Up, RowAct::Down, RowAct::Remove] {
            tool(ui, r, v, taken, a, act);
        }
    });
}

/// [`tools`] in a right-to-left line.
fn tools_rtl(ui: &mut Ui, r: &Row, v: &RowView, taken: bool, act: &mut Option<RowAct>) {
    ui.spacing_mut().item_spacing.x = 0.0;
    for a in [RowAct::Remove, RowAct::Down, RowAct::Up] {
        tool(ui, r, v, taken, a, act);
    }
}

fn tool(ui: &mut Ui, r: &Row, v: &RowView, taken: bool, a: RowAct, act: &mut Option<RowAct>) {
    let can_remove = r.seg || v.tpl || !r.touched() || r.noise();
    let (icon, on, tip, salt) = match a {
        RowAct::Up => (Icon::Up, v.index > 0, tr("plan_up"), "plan-up"),
        RowAct::Down => (Icon::Down, v.index + 1 < v.count, tr("plan_down"), "plan-down"),
        _ => (Icon::Delete, can_remove, if taken { tr("plan_it_leaves_the_plan_but_stays") } else { tr("plan_remove") }, "plan-del"),
    };
    if ui.add(IconButton::new(icon).enabled(on).tooltip(tip).id_salt((salt, r.uid))).clicked() {
        *act = Some(a);
    }
}

/// The worked part of a started block: a thin bar and "58 of 90 min".
fn progress(ui: &mut Ui, r: &Row, w: f32) {
    let s = Theme::get(ui.ctx()).scheme;
    let done = r.done_min();
    let text = format!("{done} {} {} {}{}", tr("dialog_of"), r.minutes, tr("overlay_min"), if r.done { tr("plan_suffix_done") } else { "" });
    let g = line(ui, &text, TypeRole::BodySmall.style(), w * 0.6);
    let (rect, _) = ui.allocate_exact_size(vec2(w, 16.0), Sense::hover());
    let bar = Rect::from_min_max(pos2(rect.left(), rect.center().y - 2.0), pos2(rect.right() - g.size().x - GAP, rect.center().y + 2.0));
    // The web UI's track: a little of the primary colour in the highest container.
    ui.painter().rect_filled(bar, CornerRadius::same(2), over(s.surface_container_highest, s.primary, 0.16));
    let f = (done as f32 / r.minutes.max(1) as f32).clamp(0.0, 1.0);
    if f > 0.0 {
        let fill = Rect::from_min_max(bar.min, pos2(bar.left() + bar.width() * f, bar.bottom()));
        ui.painter().rect_filled(fill, CornerRadius::same(2), s.primary);
    }
    ui.painter().galley(pos2(rect.right() - g.size().x, rect.center().y - g.size().y / 2.0), g, s.on_surface_variant);
}

/// After a save: on success the screen reloads from the state and config it left.
fn saved(s: &Arc<Shared>, fresh: &Mutex<Option<(View, Config)>>, busy: &AtomicBool, r: Result<String, String>) -> Result<String, String> {
    if r.is_ok() {
        *fresh.lock().unwrap_or_else(|e| e.into_inner()) = Some((app::get_state(s).view, app::get_config(s)));
    }
    busy.store(false, Ordering::Relaxed);
    r
}
