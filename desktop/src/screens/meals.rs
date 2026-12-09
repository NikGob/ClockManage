//! "Еда" (Meals, an optional feature): the agent's picks of restaurants and stores with their
//! dishes, "Pick now", and the settings: the diet, the delivery service and address, meal
//! times, the paired iPhone and the agent. The screen shows only while Meals is on.
//!
//! Drawn as the web screen: sections with a coloured heading over rounded surfaces of rows
//! (`.section`, `.surface`, `.setting`), at most 760 wide.

mod money;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, meals, Shared};
use clockmanage_core::config::fmt_hm;
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::{Meals as MealsCfg, PickDish, PickVenue, Picks};
use clockmanage_core::tr;
use clockmanage_core::Config;
use egui::text::LayoutJob;
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2};
use nikgob_md3e::components::{anim, tooltip, Button, LoadingIndicator, Size, Style};
use nikgob_md3e::{lerp_color, with_opacity, Icon, Theme, TypeRole, TypeStyle};

use super::log::seg::{lay, segmented, state_layer, text, Text};
use crate::app::{Ctx, Loader};
use crate::widgets;
use money::money;

/// What `meals_state` says, kept between frames.
#[derive(Clone)]
struct St {
    /// The brand name of the chosen service.
    service: String,
    services: Vec<(&'static str, &'static str)>,
    claude: Option<String>,
    picks: Option<Picks>,
    running: bool,
    error: Option<String>,
    paired: bool,
}

impl From<meals::MealsView> for St {
    fn from(v: meals::MealsView) -> Self {
        Self { service: v.service.to_owned(), services: v.services, claude: v.claude, picks: v.picks, running: v.running, error: v.error, paired: v.paired }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Picks,
    Settings,
}

/// − value + limits, like the steppers in Settings.
struct Step {
    min: f64,
    max: f64,
    step: f64,
}

const STEP_KM: Step = Step { min: 0.5, max: 15.0, step: 0.5 };
const STEP_LEAD: Step = Step { min: 5.0, max: 180.0, step: 5.0 };

/// The column's width (`.readable`).
const READABLE: f32 = 760.0;
/// A row's padding inside a surface (`.setting { padding: 16px 20px }`) and its gaps.
const ROW_PAD: Vec2 = Vec2::new(20.0, 16.0);
const ROW_GAP: f32 = 16.0;
/// Narrower than this, a row's controls go under its text.
const MIN_TEXT: f32 = 140.0;
/// `.setting .t` and `.d`: 16/24 and 14/20 without letter spacing.
const T_STYLE: TypeStyle = TypeStyle::new(16.0, 24.0, 400, 0.0);
const D_STYLE: TypeStyle = TypeStyle::new(14.0, 20.0, 400, 0.0);
/// Marks a stretch of a description to show as code (a path, a placeholder).
const CODE_ON: char = '\u{1}';
const CODE_OFF: char = '\u{2}';

/// One config save at a time: each applies its change to the newest config.
static SAVING: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub struct Meals {
    state: Loader<St>,
    tab: Option<Tab>,
    /// The diet being edited (`None`: the saved one shows).
    draft: Option<String>,
    diet_saved: Arc<AtomicBool>,
    /// The address being typed (`None`: the saved one shows).
    addr: Option<String>,
    addr_saved: Arc<AtomicBool>,
    finding: Arc<AtomicBool>,
    picking: Arc<AtomicBool>,
    new_time: String,
    /// The custom agent command being typed.
    agent_cmd: Option<String>,
}

/// Ready diets: (id, name, text), built when drawn so the texts are in the current language.
fn presets() -> [(&'static str, &'static str, &'static str); 3] {
    [
        ("brain", tr("meals_max_for_the_brain"), tr("meals_goal_a_clear_steady_mind")),
        ("protein", tr("meals_brain_protein"), tr("meals_goal_plenty_of_protein_for")),
        ("light", tr("meals_brain_light"), tr("meals_goal_lose_weight_slowly_while")),
    ]
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "breakfast" => tr("meals_breakfast"),
        "lunch" => tr("meals_lunch"),
        "dinner" => tr("meals_dinner"),
        _ => tr("meals_food_picks"),
    }
}

/// The address and the diet are set: there is something to pick.
fn ready(cfg: &Config) -> bool {
    let m = &cfg.meals;
    !m.diet.trim().is_empty() && m.lat.is_some() && m.lon.is_some()
}

/// Apply `f` to the newest config's meals and save it (on a backend thread).
fn save_now(s: &Arc<Shared>, f: impl FnOnce(&mut MealsCfg)) -> Result<(), String> {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = app::get_config(s);
    f(&mut cfg.meals);
    app::save_config(s, cfg).map(|_| ())
}

/// Save a change off the UI thread; `ok` is the snackbar on success, `done` is set then.
fn save(c: &Ctx<'_>, ok: Option<String>, done: Option<Arc<AtomicBool>>, f: impl FnOnce(&mut MealsCfg) + Send + 'static) {
    let job = move |s: &Arc<Shared>| {
        save_now(s, f)?;
        if let Some(d) = done {
            d.store(true, Ordering::Relaxed);
        }
        Ok(())
    };
    match ok {
        Some(text) => c.run_say(move |s| job(s).map(|()| text)),
        None => c.run(job),
    }
}

fn open(c: &Ctx<'_>, url: String) {
    c.run(move |_| meals::open_url(&url));
}

fn step(v: f64, d: f64, lim: &Step) -> f64 {
    (v + d * lim.step).clamp(lim.min, lim.max)
}

// ---- pieces ----

/// What stands at the start of a row.
enum Lead<'a> {
    None,
    /// `.badge`: a tinted rounded square with an icon.
    Badge(Icon),
    /// The agent at work.
    Busy,
    /// A venue's photo; the badge stands in until it loads.
    Photo(&'a str, Icon),
}

/// `.section`: a heading in the primary colour, a line under it, then its surface.
fn section(ui: &mut Ui, title: &str, desc: Option<&str>, add: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    // `h2 { padding: 8px 0 }`, the section's 4 px gaps; `.section-d { margin: -4px 0 4px }`
    // pulls the line under it up against the heading.
    ui.add_space(8.0);
    widgets::text(ui, TypeRole::TitleSmall, title, s.primary);
    match desc {
        Some(d) => {
            ui.add_space(8.0);
            para(ui, d, D_STYLE, s.on_surface_variant);
            ui.add_space(4.0 + 4.0);
        }
        None => ui.add_space(8.0 + 4.0),
    }
    surface(ui, add);
}

/// A rounded surface whose rows bring their own padding (`.surface`).
fn surface(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    egui::Frame::new().fill(s.surface_container_low).corner_radius(CornerRadius::same(28)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        add(ui);
    });
}

/// The line between two rows of a surface (`.setting + .setting`).
fn divider(ui: &mut Ui) {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 1.0), Sense::hover());
    ui.painter().hline(rect.x_range(), rect.center().y, Stroke::new(1.0, s.outline_variant));
}

/// A wrapped paragraph in `style`; `CODE_ON`…`CODE_OFF` stretches show as code.
fn para(ui: &mut Ui, t: &str, style: TypeStyle, color: Color32) {
    let g = rich(ui, t, style, color, ui.available_width());
    let (rect, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    g.paint(ui.painter(), rect.min, color);
}

/// `t` laid out at `width`, its code stretches in a monospace face.
fn rich(ui: &Ui, t: &str, style: TypeStyle, color: Color32, width: f32) -> Text {
    let s = Theme::get(ui.ctx()).scheme;
    let mut job = LayoutJob::default();
    // The markers come in pairs: the parts between them alternate text, code, text…
    let mut code = false;
    for part in t.split([CODE_ON, CODE_OFF]) {
        if !part.is_empty() {
            let mut f = style.text_format(color);
            if code {
                f.font_id = FontId::new(13.0, FontFamily::Monospace);
                f.color = s.on_surface;
                f.extra_letter_spacing = 0.0;
            }
            job.append(part, 0.0, f);
        }
        code = !code;
    }
    job.wrap.max_width = width;
    lay(ui, job, style)
}

fn code(t: &str) -> String {
    format!("{CODE_ON}{t}{CODE_OFF}")
}

/// `.badge`: 40 × 40, corners 14, the soft tint, an icon.
fn paint_badge(ui: &Ui, rect: Rect, icon: Icon) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.painter().rect_filled(rect, CornerRadius::same(14), lerp_color(s.surface_container_high, s.primary, 0.09));
    icon.widget(false, s.on_surface_variant, 20.0).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(20.0)));
}

/// `.setting`: a lead, the title and a line under it, the controls on the right, all in the
/// middle of the row; on a narrow window the controls go under the text. The controls' size is
/// known from the frame before (a new row is laid out again before it shows).
fn row(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, lead: Lead<'_>, title: Option<&str>, desc: Option<&str>, right: Option<&mut dyn FnMut(&mut Ui)>) {
    let s = Theme::get(ui.ctx()).scheme;
    let id = ui.id().with(("cm-meals-row", salt));
    let full = ui.available_width();
    let inner_w = (full - ROW_PAD.x * 2.0).max(1.0);
    let lead_w = if matches!(lead, Lead::None) { 0.0 } else { 40.0 + ROW_GAP };
    let right_size: Vec2 = if right.is_some() { ui.data(|d| d.get_temp(id)).unwrap_or(Vec2::new(0.0, 40.0)) } else { Vec2::ZERO };
    let stack = right.is_some() && right_size.x > 0.0 && (inner_w - lead_w - right_size.x - ROW_GAP < MIN_TEXT);
    let text_w = if stack || right.is_none() {
        (inner_w - lead_w).max(1.0)
    } else {
        (inner_w - lead_w - right_size.x - ROW_GAP).max(1.0)
    };
    let t = title.map(|t| text(ui, T_STYLE, t, s.on_surface, text_w));
    let d = desc.map(|d| rich(ui, d, D_STYLE, s.on_surface_variant, text_w));
    let text_h = t.as_ref().map_or(0.0, |g| g.size().y) + d.as_ref().map_or(0.0, |g| g.size().y) + if t.is_some() && d.is_some() { 2.0 } else { 0.0 };
    let lead_h = if matches!(lead, Lead::None) { 0.0 } else { 40.0 };
    let head_h = text_h.max(lead_h);
    let h = if stack { head_h + 12.0 + right_size.y } else { head_h.max(right_size.y) };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full, h + ROW_PAD.y * 2.0), Sense::hover());
    let inner = rect.shrink2(ROW_PAD);
    let head_cy = if stack { inner.top() + head_h / 2.0 } else { inner.center().y };
    let lead_rect = Rect::from_min_size(Pos2::new(inner.left(), head_cy - 20.0), Vec2::splat(40.0));
    match lead {
        Lead::None => {}
        Lead::Badge(icon) => paint_badge(ui, lead_rect, icon),
        Lead::Busy => {
            // In a child: `put` would move this row's cursor back up to the indicator.
            ui.new_child(UiBuilder::new().id_salt(("busy", id)).max_rect(lead_rect)).add(LoadingIndicator::new().size(40.0));
        }
        Lead::Photo(url, icon) => {
            let mut child = ui.new_child(UiBuilder::new().max_rect(lead_rect));
            if !crate::photos::show(&mut child, url, Vec2::splat(40.0), 12) {
                paint_badge(ui, lead_rect, icon);
            }
        }
    }
    let mut y = head_cy - text_h / 2.0;
    let x = inner.left() + lead_w;
    if let Some(t) = &t {
        t.paint(ui.painter(), Pos2::new(x, y), s.on_surface);
        y += t.size().y + 2.0;
    }
    if let Some(d) = &d {
        d.paint(ui.painter(), Pos2::new(x, y), s.on_surface_variant);
    }
    if let Some(right) = right {
        // Full `inner` width so widgets like `segmented` know the real room on the first pass.
        let (y0, y1) = if stack {
            let top = inner.top() + head_h + 12.0;
            (top, top + right_size.y)
        } else {
            (inner.center().y - right_size.y / 2.0, inner.center().y + right_size.y / 2.0)
        };
        let area = Rect::from_min_max(Pos2::new(inner.left(), y0), Pos2::new(inner.right(), y1));
        let mut child = ui.new_child(UiBuilder::new().id_salt(("right", id)).max_rect(area).layout(Layout::right_to_left(Align::Center)));
        right(&mut child);
        let used = child.min_rect().size().max(Vec2::new(0.0, 1.0));
        if (used - right_size).length() > 0.5 {
            ui.data_mut(|d| d.insert_temp(id, used));
            ui.ctx().request_discard("a meals row measured its controls");
        }
    }
}

/// `.setting.col`: the row's padding around content stacked with 16 px gaps.
fn col(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().inner_margin(Margin::symmetric(ROW_PAD.x as i8, ROW_PAD.y as i8)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = ROW_GAP;
        add(ui);
    });
}

/// A round icon button, `(its size, the icon's)`: the stepper's (36, 20), the time chip's (32, 18).
fn round_icon(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, icon: Icon, (size, icon_size): (f32, f32), enabled: bool, color: Color32, tip: &str) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(size), Sense::hover());
    let id = ui.id().with(("cm-meals-ib", salt));
    let resp = ui.interact(rect, id, if enabled { Sense::click() } else { Sense::hover() });
    let fg = if enabled { color } else { with_opacity(s.on_surface, 0.38) };
    if enabled {
        state_layer(ui, &resp, rect, CornerRadius::same((size / 2.0) as u8), fg);
    }
    icon.widget(false, fg, icon_size).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(icon_size)));
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    tooltip(resp, tip, None)
}

/// `.num-step`: − value unit + in a pill; `Some(±1)` after a click.
fn stepper(ui: &mut Ui, salt: &str, value: f64, lim: &Step, unit: &str) -> Option<f64> {
    let s = Theme::get(ui.ctx()).scheme;
    // The number and its smaller unit on one baseline.
    let format = |style: TypeStyle, color| egui::TextFormat { line_height: None, valign: Align::BOTTOM, ..style.text_format(color) };
    let mut job = LayoutJob::default();
    job.append(&widgets::dec(value, 1), 0.0, format(T_STYLE, s.on_surface));
    if !unit.is_empty() {
        job.append(&format!(" {unit}"), 0.0, format(TypeStyle::new(12.0, 16.0, 400, 0.0), s.on_surface_variant));
    }
    let g = ui.painter().layout_job(job);
    let value_w = g.size().x.max(68.0);
    let size = Vec2::new(2.0 + 36.0 + 2.0 + value_w + 2.0 + 36.0 + 2.0, 40.0);
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(20), s.surface_container_highest);
    let mut out = None;
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(2.0)).layout(Layout::left_to_right(Align::Center)));
    child.spacing_mut().item_spacing.x = 2.0;
    let can_less = value - lim.step >= lim.min - 1e-9;
    if round_icon(&mut child, (salt, "less"), Icon::Remove, (36.0, 20.0), can_less, s.on_surface_variant, tr("settings_less")).clicked() && can_less {
        out = Some(-1.0);
    }
    let (vr, _) = child.allocate_exact_size(Vec2::new(value_w, 36.0), Sense::hover());
    child.painter().galley(vr.center() - g.size() / 2.0, g, s.on_surface);
    let can_more = value + lim.step <= lim.max + 1e-9;
    if round_icon(&mut child, (salt, "more"), Icon::Add, (36.0, 20.0), can_more, s.on_surface_variant, tr("settings_more")).clicked() && can_more {
        out = Some(1.0);
    }
    out
}

/// `.chip` of the ready diets: an outlined pill, filled when chosen.
fn pill(ui: &mut Ui, salt: &str, label: &str, on: bool) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let t = text(ui, TypeRole::LabelLarge.style(), label, s.on_surface, f32::INFINITY);
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(t.size().x + 28.0, 32.0), Sense::click());
    let k = anim::fraction(ui.ctx(), ui.id().with(("cm-meals-pill", salt)), if on { 1.0 } else { 0.0 }, Theme::get(ui.ctx()).motion.fast_effects).clamp(0.0, 1.0);
    let fg = lerp_color(s.on_surface, s.on_secondary_container, k);
    let r = CornerRadius::same(16);
    if k > 0.0 {
        ui.painter().rect_filled(rect, r, with_opacity(s.secondary_container, k));
    }
    if k < 1.0 {
        ui.painter().rect_stroke(rect, r, Stroke::new(1.0, with_opacity(s.outline_variant, 1.0 - k)), egui::StrokeKind::Inside);
    }
    state_layer(ui, &resp, rect, r, fg);
    t.paint(ui.painter(), Pos2::new(rect.left() + 14.0, rect.center().y - t.size().y / 2.0), fg);
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// `.time-chip`: "13:00 ×" on the tonal fill; true when × was clicked.
fn time_chip(ui: &mut Ui, t: u32) -> bool {
    let s = Theme::get(ui.ctx()).scheme;
    let label = text(ui, TypeStyle::new(16.0, 24.0, 500, 0.0), fmt_hm(t), s.on_secondary_container, f32::INFINITY);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(14.0 + label.size().x + 2.0 + 32.0 + 2.0, 36.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(18), s.secondary_container);
    label.paint(ui.painter(), Pos2::new(rect.left() + 14.0, rect.center().y - label.size().y / 2.0), s.on_secondary_container);
    let x = Rect::from_min_size(Pos2::new(rect.right() - 34.0, rect.top() + 2.0), Vec2::splat(32.0));
    let mut child = ui.new_child(UiBuilder::new().max_rect(x));
    round_icon(&mut child, ("untime", t), Icon::Close, (32.0, 18.0), true, s.on_secondary_container, &tr!("meals_remove_time", time = fmt_hm(t))).clicked()
}

/// `.field input`: an outlined box 40 tall, the text 14 px in from its sides.
fn field(ui: &mut Ui, salt: &str, value: &mut String, hint: &str, width: f32, mono: bool) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
    let font = if mono { FontId::new(13.0, FontFamily::Monospace) } else { TypeRole::BodyLarge.font_id() };
    // Fainter than typed text, so an example never reads as a value.
    let hint = egui::RichText::new(hint).font(font.clone()).color(with_opacity(s.on_surface_variant, 0.6));
    let edit = egui::TextEdit::singleline(value)
        .id_salt(("cm-meals-field", salt))
        .frame(egui::Frame::new().inner_margin(Margin::symmetric(14, 0)))
        .font(font)
        .text_color(s.on_surface)
        .hint_text(hint)
        .vertical_align(Align::Center)
        .min_size(rect.size())
        .desired_width(rect.width());
    let resp = ui.new_child(UiBuilder::new().id_salt(("cm-meals-field-box", salt)).max_rect(rect)).add(edit);
    outline(ui, rect, &resp);
    resp
}

/// The diet's `textarea rows="8"`: 16/24 text 12 × 14 in from an outline, scrolling past eight
/// lines.
fn diet_box(ui: &mut Ui, diet: &mut String) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    const LINE: TypeStyle = TypeStyle::new(16.0, 24.0, 400, 0.0);
    let height = 8.0 * LINE.line_height + 24.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), height), Sense::hover());
    let mut child = ui.new_child(UiBuilder::new().id_salt("cm-meals-diet-box").max_rect(rect));
    // Lines 24 tall, their letters at the top of each: a little more room above makes up for it.
    let shift = nikgob_md3e::typography::para_shift(ui.ctx(), &LINE.text_format(s.on_surface));
    let mut layouter = |ui: &Ui, text: &dyn egui::TextBuffer, wrap: f32| {
        let mut job = LayoutJob::single_section(text.as_str().to_owned(), LINE.text_format(s.on_surface));
        job.wrap.max_width = wrap;
        ui.painter().layout_job(job)
    };
    let out = egui::ScrollArea::vertical().id_salt("cm-meals-diet-scroll").max_height(height).auto_shrink([false, false]).show(&mut child, |ui| {
        egui::TextEdit::multiline(diet)
            .id_salt("cm-meals-diet")
            .frame(egui::Frame::new().inner_margin(Margin { left: 14, right: 14, top: (12.0 + shift) as i8, bottom: (12.0 - shift) as i8 }))
            .layouter(&mut layouter)
            .desired_rows(8)
            .desired_width(f32::INFINITY)
            .min_size(Vec2::new(rect.width(), height))
            .show(ui)
            .response
            .response
    });
    outline(ui, rect, &out.inner);
    out.inner
}

/// The field's border: outline, darker on hover, primary and thicker with focus.
fn outline(ui: &Ui, rect: Rect, resp: &Response) {
    let s = Theme::get(ui.ctx()).scheme;
    let (w, c) = if resp.has_focus() {
        (2.0, s.primary)
    } else if resp.hovered() {
        (1.0, s.on_surface)
    } else {
        (1.0, s.outline)
    };
    ui.painter().rect_stroke(rect, CornerRadius::same(4), Stroke::new(w, c), egui::StrokeKind::Inside);
}

/// A tonal button the size of the web's (40 tall).
fn tonal(ui: &mut Ui, label: &str, icon: Icon, enabled: bool) -> Response {
    ui.add(Button::new(label).icon(icon).style(Style::Tonal).size(Size::S).enabled(enabled))
}

impl Meals {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        if !c.snap.meta.meals {
            return;
        }
        if self.diet_saved.swap(false, Ordering::Relaxed) {
            self.draft = None;
        }
        if self.addr_saved.swap(false, Ordering::Relaxed) {
            self.addr = None;
        }
        let st = self.state.get(c, |s| Ok(St::from(meals::meals_state(s)))).and_then(|g| g.clone());
        let st = match st {
            None => {
                ui.add(LoadingIndicator::new());
                return;
            }
            Some(Err(e)) => {
                widgets::banner(ui, &e);
                return;
            }
            Some(Ok(st)) => st,
        };
        egui::ScrollArea::vertical().id_salt("cm-meals").auto_shrink([false, false]).show(ui, |ui| {
            // The scroll bar keeps its own lane (`scrollbar-gutter: stable`).
            let w = (ui.available_width() - 16.0).min(READABLE);
            ui.allocate_ui_with_layout(egui::vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                self.body(ui, c, &st);
            });
            ui.add_space(24.0);
        });
    }

    /// Opened, or Meals or the iPhone changed: fetch the state again.
    pub fn entered(&mut self) {
        self.state.reload();
    }

    fn body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &St) {
        // "Pick now" in the top bar (the web puts it in `ctx.setActions`).
        c.top_actions(ui, |ui| {
            let busy = self.picking.load(Ordering::Relaxed) || st.running;
            if tonal(ui, tr("meals_pick_now"), Icon::Restaurant, !busy).clicked() && !busy {
                self.picking.store(true, Ordering::Relaxed);
                let flag = self.picking.clone();
                c.run(move |s| {
                    let r = meals::meals_pick_now(s);
                    flag.store(false, Ordering::Relaxed);
                    r
                });
            }
        });
        // Until the address and the diet are set there is nothing to pick: open on Settings.
        let shown = self.tab.unwrap_or(if ready(c.cfg) { Tab::Picks } else { Tab::Settings });
        let opts = [(tr("meals_picks"), None), (tr("main_settings"), None)];
        if let Some(i) = segmented(ui, "meals-tab", &opts, usize::from(shown == Tab::Settings)) {
            let next = if i == 0 { Tab::Picks } else { Tab::Settings };
            if shown == Tab::Settings && next != Tab::Settings {
                self.commit_agent_cmd(c);
            }
            self.tab = Some(next);
        }
        ui.add_space(16.0);
        match shown {
            Tab::Picks => self.picks_tab(ui, c, st),
            Tab::Settings => self.settings_tab(ui, c, st),
        }
    }

    fn commit_agent_cmd(&mut self, c: &Ctx<'_>) {
        if let Some(cmd) = self.agent_cmd.take() {
            let cmd = cmd.trim().to_owned();
            if cmd != c.cfg.meals.agent_cmd {
                save(c, None, None, move |m| m.agent_cmd = cmd);
            }
        }
    }

    /// The agent is picking, or its last run failed: a row of its own.
    fn status(ui: &mut Ui, st: &St) -> bool {
        if st.running {
            row(ui, "status", Lead::Busy, None, Some(tr("meals_the_agent_is_picking_food")), None);
        } else if let Some(e) = &st.error {
            row(ui, "status", Lead::Badge(Icon::Warning), None, Some(e), None);
        } else {
            return false;
        }
        true
    }

    fn picks_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &St) {
        let s = Theme::get(ui.ctx()).scheme;
        let Some(p) = st.picks.as_ref().filter(|p| !p.venues.is_empty()) else {
            let ok = ready(c.cfg);
            surface(ui, |ui| {
                let hint = if ok { tr("meals_no_picks_yet_before_each_meal") } else { tr("meals_set_the_address_first") };
                // A run that failed for the very reason the hint gives says it once.
                if st.error.as_deref() != Some(hint) && Self::status(ui, st) {
                    divider(ui);
                }
                let mut go = false;
                let mut button = |ui: &mut Ui| {
                    go = tonal(ui, tr("main_settings"), Icon::Settings, true).clicked();
                };
                row(ui, "hint", Lead::None, None, Some(hint), if ok { None } else { Some(&mut button) });
                if go {
                    self.tab = Some(Tab::Settings);
                }
            });
            return;
        };
        let service = if p.service.is_empty() { st.service.clone() } else { p.service.clone() };
        let title = if p.meal.is_empty() { kind_name(&p.kind).to_owned() } else { tr!("meals_kind_at", kind = kind_name(&p.kind), time = p.meal) };
        // The section's heading and line, then the picks in groups.
        ui.add_space(8.0);
        widgets::text(ui, TypeRole::TitleSmall, &title, s.primary);
        ui.add_space(8.0);
        para(ui, &tr!("meals_picked_at_tap_a_dish", time = widgets::hm(p.at, c.snap.meta.tz_offset_min), service = service), D_STYLE, s.on_surface_variant);
        if st.running || st.error.is_some() {
            ui.add_space(8.0);
            surface(ui, |ui| {
                Self::status(ui, st);
            });
        }
        for (store, label, icon) in [(false, tr("meals_restaurants"), Icon::Restaurant), (true, tr("meals_from_stores"), Icon::Cart)] {
            let list: Vec<&PickVenue> = p.venues.iter().filter(|v| v.store == store).collect();
            if list.is_empty() {
                continue;
            }
            // `.meal-sub`: 16 over, 8 under, 4 in.
            ui.add_space(16.0);
            ui.horizontal(|ui| {
                ui.add_space(4.0);
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.add(icon.widget(false, s.primary, 24.0));
                ui.label(TypeRole::TitleMedium.style().rich(label, s.on_surface));
            });
            ui.add_space(8.0);
            for (i, v) in list.into_iter().enumerate() {
                ui.push_id((store, i), |ui| venue_card(ui, c, v, &service));
                ui.add_space(12.0);
            }
        }
    }

    fn settings_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &St) {
        let s = Theme::get(ui.ctx()).scheme;
        let m = c.cfg.meals.clone();

        // The diet.
        section(ui, tr("meals_diet"), Some(tr("meals_in_your_own_words_rules_banned")), |ui| {
            col(ui, |ui| {
                let mut diet = self.draft.clone().unwrap_or_else(|| m.diet.clone());
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(12.0, 8.0);
                    // The label in the middle of the chips' line.
                    ui.set_row_height(32.0);
                    ui.label(D_STYLE.rich(tr("meals_ready_diets"), s.on_surface_variant));
                    for (id, name, text) in presets() {
                        if pill(ui, id, name, diet == text).clicked() {
                            self.draft = Some(text.to_owned());
                            diet = text.to_owned();
                        }
                    }
                });
                let out = diet_box(ui, &mut diet);
                if out.changed() {
                    self.draft = Some(diet.clone());
                }
                if self.draft.as_ref().is_some_and(|d| *d != m.diet) {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 12.0;
                        if tonal(ui, tr("meals_save_the_diet"), Icon::Check, true).clicked() {
                            let text = diet.trim().to_owned();
                            save(c, Some(tr("meals_the_diet_was_updated").to_owned()), Some(self.diet_saved.clone()), move |m| m.diet = text);
                        }
                        if ui.add(Button::new(tr("ui_cancel")).style(Style::Text).size(Size::S)).clicked() {
                            self.draft = None;
                        }
                    });
                }
            });
        });
        ui.add_space(24.0);

        // Delivery: the service, the address, the distance.
        section(ui, tr("meals_delivery"), None, |ui| {
            let names: Vec<(&str, Option<&str>)> = st.services.iter().map(|(_, n)| (*n, None)).collect();
            let sel = st.services.iter().position(|(id, _)| *id == m.service).unwrap_or(0);
            let mut picked = None;
            let mut services = |ui: &mut Ui| picked = segmented(ui, "meals-service", &names, sel);
            row(ui, "service", Lead::None, Some(tr("meals_delivery_service")), None, Some(&mut services));
            if let Some(i) = picked {
                let id = st.services[i].0.to_owned();
                save(c, None, None, move |m| m.service = id);
            }
            divider(ui);
            col(ui, |ui| {
                ui.label(T_STYLE.rich(tr("meals_address"), s.on_surface));
                let finding = self.finding.load(Ordering::Relaxed);
                let mut find = false;
                // The button first from the right; the field takes the rest.
                ui.allocate_ui_with_layout(Vec2::new(ui.available_width(), 40.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let clicked = tonal(ui, tr("meals_find"), Icon::Search, !finding).clicked() && !finding;
                    let mut addr = self.addr.clone().unwrap_or_else(|| m.address.clone());
                    let w = ui.available_width().max(1.0);
                    let r = field(ui, "addr", &mut addr, tr("meals_street_house_city"), w, false);
                    if r.changed() {
                        self.addr = Some(addr.clone());
                    }
                    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    find = (clicked || entered) && !finding;
                });
                if find {
                    self.find_address(c, &m);
                }
                let wh = match (m.lat, m.lon) {
                    (Some(lat), Some(lon)) => tr!("meals_location_lat_lon", lat = coord(lat), lon = coord(lon)),
                    _ => tr("meals_no_address_yet").to_owned(),
                };
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    ui.add(Icon::Pin.widget(false, s.on_surface_variant, 18.0));
                    ui.label(D_STYLE.rich(wh, s.on_surface_variant));
                });
            });
            divider(ui);
            let mut km = |ui: &mut Ui| {
                if let Some(d) = stepper(ui, "max_km", m.max_km, &STEP_KM, tr("meals_km")) {
                    save(c, None, None, move |m| m.max_km = step(m.max_km, d, &STEP_KM));
                }
            };
            row(ui, "max_km", Lead::None, Some(tr("meals_not_farther_than")), Some(tr("meals_restaurants_farther_away_are_never_offered")), Some(&mut km));
        });
        ui.add_space(24.0);

        // Meal times and how early the agent starts.
        section(ui, tr("meals_meal_times"), None, |ui| {
            col(ui, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(12.0, 8.0);
                    ui.set_row_height(36.0);
                    if m.times.is_empty() {
                        ui.label(D_STYLE.rich(tr("meals_no_meal_times_the_agent_picks"), s.on_surface_variant));
                    }
                    for &t in &m.times {
                        if time_chip(ui, t) {
                            save(c, None, None, move |m| m.times.retain(|&x| x != t));
                        }
                    }
                });
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let r = field(ui, "time", &mut self.new_time, "13:00", 130.0, false);
                    let entered = r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                    let add = ui.add(Button::new(tr("meals_add_a_time")).icon(Icon::Add).style(Style::Text).size(Size::S)).clicked();
                    if add || entered {
                        match parse_time(&self.new_time) {
                            Some(t) => {
                                self.new_time.clear();
                                save(c, None, None, move |m| {
                                    if !m.times.contains(&t) {
                                        m.times.push(t);
                                    }
                                    m.times.sort_unstable();
                                });
                            }
                            None => c.say(tr("meals_times_look_like_13_00_19_00")),
                        }
                    }
                });
            });
            divider(ui);
            let mut lead = |ui: &mut Ui| {
                if let Some(d) = stepper(ui, "lead_min", f64::from(m.lead_min), &STEP_LEAD, tr("overlay_min")) {
                    save(c, None, None, move |m| m.lead_min = step(f64::from(m.lead_min), d, &STEP_LEAD) as u32);
                }
            };
            row(ui, "lead", Lead::None, Some(tr("meals_pick_ahead")), Some(tr("meals_how_long_before_a_meal_the")), Some(&mut lead));
        });
        ui.add_space(24.0);

        // The paired iPhone.
        section(ui, tr("meals_iphone"), None, |ui| {
            let title = if st.paired { tr("meals_iphone_connected") } else { tr("meals_no_iphone_yet") };
            row(ui, "iphone", Lead::Badge(Icon::Phone), Some(title), Some(tr("meals_picks_also_come_as_notifications_to")), None);
        });
        ui.add_space(24.0);

        // The agent that picks.
        section(ui, tr("meals_agent"), Some(tr("meals_before_each_meal_clockmanage_asks_this")), |ui| {
            let opts = [(tr("meals_claude_code"), None), (tr("meals_custom_command"), None)];
            let custom = m.agent == "custom";
            let mut picked = None;
            let mut who = |ui: &mut Ui| picked = segmented(ui, "meals-agent", &opts, usize::from(custom));
            row(ui, "agent", Lead::None, Some(tr("meals_who_picks")), None, Some(&mut who));
            if let Some(i) = picked {
                if i == 0 {
                    self.commit_agent_cmd(c);
                }
                let agent = if i == 1 { "custom" } else { "claude" }.to_owned();
                save(c, None, None, move |m| m.agent = agent);
            }
            divider(ui);
            if custom {
                col(ui, |ui| {
                    let mut cmd = self.agent_cmd.clone().unwrap_or_else(|| m.agent_cmd.clone());
                    let w = ui.available_width();
                    let r = field(ui, "agent-cmd", &mut cmd, "codex exec --skip-git-repo-check -", w, true);
                    if r.changed() {
                        self.agent_cmd = Some(cmd.clone());
                    }
                    // Saved when the field is left or Enter is pressed, as the web's `change`.
                    if r.lost_focus() {
                        self.commit_agent_cmd(c);
                    }
                    para(ui, &tr!("meals_the_task_comes_on_stdin", url = code("{mcp_url}"), config = code("{mcp_config}")), D_STYLE, s.on_surface_variant);
                });
            } else {
                let (icon, text) = match &st.claude {
                    Some(path) => (Icon::Check, tr!("meals_found_it_runs_on_its_own", path = code(path))),
                    None => (Icon::Warning, tr("meals_claude_code_isnt_found_install_it").to_owned()),
                };
                row(ui, "claude", Lead::Badge(icon), None, Some(&text), None);
            }
        });
    }

    /// Find the typed address, then save it with its location (the geocoder's label as the
    /// snackbar).
    fn find_address(&mut self, c: &Ctx<'_>, m: &MealsCfg) {
        let address = self.addr.clone().unwrap_or_else(|| m.address.clone()).trim().to_owned();
        if address.is_empty() {
            return;
        }
        self.finding.store(true, Ordering::Relaxed);
        let (finding, done) = (self.finding.clone(), self.addr_saved.clone());
        c.run_say(move |s| {
            let r = meals::meals_geocode(s, &address);
            finding.store(false, Ordering::Relaxed);
            let r = r?;
            let (lat, lon) = (r["lat"].as_f64(), r["lon"].as_f64());
            let label = r["label"].as_str().unwrap_or(&address).to_owned();
            save_now(s, move |m| {
                m.address = address;
                m.lat = lat;
                m.lon = lon;
            })?;
            done.store(true, Ordering::Relaxed);
            Ok(label)
        });
    }
}

/// A restaurant or a store: its photo or badge, name, distance and delivery time, a link to
/// it; the picked dishes (each opens on the service) and their total (`.meal-venue`).
fn venue_card(ui: &mut Ui, c: &Ctx<'_>, v: &PickVenue, service: &str) {
    surface(ui, |ui| {
        let icon = if v.store { Icon::Cart } else { Icon::Restaurant };
        let lead = if v.image.is_empty() { Lead::Badge(icon) } else { Lead::Photo(&v.image, icon) };
        let label = tr!("meals_open_in_service", service = service);
        let mut go = false;
        let mut button = |ui: &mut Ui| go = tonal(ui, &label, Icon::Open, true).clicked();
        row(ui, "venue", lead, Some(&v.name), Some(&tr!("meals_km_min", km = widgets::dec(v.km, 2), eta = v.eta)), Some(&mut button));
        if go {
            open(c, v.url.clone());
        }
        let tip = tr!("meals_opens_the_dish_on_service", service = service);
        let total = v.dishes.len() > 1;
        for (i, d) in v.dishes.iter().enumerate() {
            let last = i + 1 == v.dishes.len() && !total;
            if dish_row(ui, i, d, last, &tip).clicked() {
                open(c, d.url.clone());
            }
        }
        if total {
            divider(ui);
            let s = Theme::get(ui.ctx()).scheme;
            let sum: i64 = v.dishes.iter().map(|d| d.price).sum();
            let price = money(sum, &v.dishes[0].currency);
            let mut right = |ui: &mut Ui| {
                ui.label(TypeStyle::new(14.0, 20.0, 600, 0.0).rich(price.clone(), s.on_surface));
            };
            row(ui, "total", Lead::None, None, Some(tr("meals_total")), Some(&mut right));
        }
    });
}

/// `.setting.dish`: a clickable row — the photo, the name and why it fits, the price.
fn dish_row(ui: &mut Ui, i: usize, d: &PickDish, last: bool, tip: &str) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let full = ui.available_width();
    let inner_w = full - ROW_PAD.x * 2.0;
    let price = text(ui, TypeStyle::new(14.0, 20.0, 500, 0.0), money(d.price, &d.currency), s.primary, f32::INFINITY);
    let pic_w = if d.image.is_empty() { 0.0 } else { 48.0 + ROW_GAP };
    let text_w = (inner_w - pic_w - price.size().x - ROW_GAP).max(40.0);
    let name = text(ui, T_STYLE, &d.name, s.on_surface, text_w);
    let why = (!d.why.is_empty()).then(|| text(ui, D_STYLE, &d.why, s.on_surface_variant, text_w));
    let text_h = name.size().y + why.as_ref().map_or(0.0, |w| 2.0 + w.size().y);
    let h = text_h.max(if d.image.is_empty() { 0.0 } else { 48.0 }) + ROW_PAD.y * 2.0;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(full, h), Sense::click());
    let radius = if last { CornerRadius { nw: 0, ne: 0, sw: 28, se: 28 } } else { CornerRadius::ZERO };
    state_layer(ui, &resp, rect, radius, s.on_surface);
    let inner = rect.shrink2(ROW_PAD);
    if !d.image.is_empty() {
        let pr = Rect::from_min_size(Pos2::new(inner.left(), inner.center().y - 24.0), Vec2::splat(48.0));
        let mut child = ui.new_child(UiBuilder::new().id_salt(("dish-pic", i)).max_rect(pr));
        if !crate::photos::show(&mut child, &d.image, Vec2::splat(48.0), 10) {
            ui.painter().rect_filled(pr, CornerRadius::same(10), s.surface_container_highest);
        }
    }
    let x = inner.left() + pic_w;
    let mut y = inner.center().y - text_h / 2.0;
    name.paint(ui.painter(), Pos2::new(x, y), s.on_surface);
    y += name.size().y + 2.0;
    if let Some(w) = why {
        w.paint(ui.painter(), Pos2::new(x, y), s.on_surface_variant);
    }
    price.paint(ui.painter(), Pos2::new(inner.right() - price.size().x, inner.center().y - price.size().y / 2.0), s.primary);
    tooltip(resp.on_hover_cursor(egui::CursorIcon::PointingHand), tip, None)
}

/// A coordinate with four decimals ("55,7512" in Russian), as the web shows it.
fn coord(x: f64) -> String {
    let t = format!("{x:.4}");
    if clockmanage_core::i18n::get() == clockmanage_core::i18n::Lang::Ru { t.replace('.', ",") } else { t }
}

/// "13:00" or "13" as minutes after midnight.
fn parse_time(text: &str) -> Option<u32> {
    let t = text.trim();
    clockmanage_core::clock::parse_hm(t).or_else(|| t.parse::<u32>().ok().filter(|h| *h < 24).map(|h| h * 60))
}
