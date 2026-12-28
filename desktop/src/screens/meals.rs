//! "Еда" (Meals, an optional feature): the shopping list an agent makes for the diet, store by
//! store, with a ⋯ menu that steers the next one, "New list", and the settings: the list days,
//! the marked foods, the delivery address, the diet, the paired iPhone and the agent. The screen
//! shows only while Meals is on.
//!
//! Drawn as the web screen: sections with a coloured heading over rounded surfaces of rows
//! (`.section`, `.surface`, `.setting`), at most 760 wide.

mod money;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::meals::{self, MealsView};
use clockmanage_backend::{app, Shared};
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::{has, Group, GroceryList, Item, Mark, Meals as MealsCfg, Store};
use clockmanage_core::tr;
use clockmanage_core::Config;
use egui::text::LayoutJob;
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2, WidgetInfo, WidgetType};
use nikgob_md3e::components::{anim, tooltip, Button, FilterChip, InputChip, LoadingIndicator, Menu, MenuItem, Size, Style};
use nikgob_md3e::{lerp_color, with_opacity, Icon, Theme, TypeRole, TypeStyle};

use super::log::seg::{lay, segmented, state_layer, text, Text};
use super::settings::{time_field, week::weekday};
use crate::app::{Ctx, Loader, Undo};
use crate::widgets;
use money::money;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    List,
    Settings,
}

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
    /// What `meals_state` says, kept between frames.
    state: Loader<Arc<MealsView>>,
    /// Chosen at the first look: a saved address never switches it.
    tab: Option<Tab>,
    /// The next frame starts at the top.
    to_top: bool,
    /// What the agent printed before it failed shows.
    details: bool,
    /// The diet being edited (`None`: the saved one shows).
    draft: Option<String>,
    diet_saved: Arc<AtomicBool>,
    /// The address being typed (`None`: the saved one shows).
    addr: Option<String>,
    addr_saved: Arc<AtomicBool>,
    finding: Arc<AtomicBool>,
    asking: Arc<AtomicBool>,
    /// The list time being typed (`time_field`).
    edits: HashMap<String, String>,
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

/// The address is set: there are stores to make a list from.
fn ready(cfg: &Config) -> bool {
    cfg.meals.location().is_some()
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

// ---- pieces ----

/// What stands at the start of a row.
enum Lead<'a> {
    None,
    /// `.badge`: a tinted rounded square with an icon.
    Badge(Icon),
    /// The agent at work.
    Busy,
    /// A store's photo, a little larger; a badge stands in until it loads.
    Photo(&'a str),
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
    card(ui, egui::Frame::new().fill(s.surface_container_low), add);
}

fn card(ui: &mut Ui, frame: egui::Frame, add: impl FnOnce(&mut Ui)) {
    frame.corner_radius(CornerRadius::same(28)).show(ui, |ui| {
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

/// `.badge`: corners 14, the soft tint, an icon.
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
    let side = match lead {
        Lead::None => 0.0,
        Lead::Photo(_) => 48.0,
        _ => 40.0,
    };
    let lead_w = if side > 0.0 { side + ROW_GAP } else { 0.0 };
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
    let head_h = text_h.max(side);
    let h = if stack { head_h + 12.0 + right_size.y } else { head_h.max(right_size.y) };
    let (rect, _) = ui.allocate_exact_size(Vec2::new(full, h + ROW_PAD.y * 2.0), Sense::hover());
    let inner = rect.shrink2(ROW_PAD);
    let head_cy = if stack { inner.top() + head_h / 2.0 } else { inner.center().y };
    let lead_rect = Rect::from_min_size(Pos2::new(inner.left(), head_cy - side / 2.0), Vec2::splat(side));
    match lead {
        Lead::None => {}
        Lead::Badge(icon) => paint_badge(ui, lead_rect, icon),
        Lead::Busy => {
            // In a child: `put` would move this row's cursor back up to the indicator.
            ui.new_child(UiBuilder::new().id_salt(("busy", id)).max_rect(lead_rect)).add(LoadingIndicator::new().size(40.0));
        }
        Lead::Photo(url) => {
            let mut child = ui.new_child(UiBuilder::new().max_rect(lead_rect));
            if !crate::photos::show(&mut child, url, Vec2::splat(side), 12) {
                paint_badge(ui, lead_rect, Icon::Cart);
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

/// A round icon button, `(its size, the icon's)`.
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
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, tip));
    let resp = if enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    tooltip(resp, tip, None)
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
        let st = self.state.get(c, |s| Ok(Arc::new(meals::meals_state(s)))).and_then(|g| g.clone());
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
        let mut scroll = egui::ScrollArea::vertical().id_salt("cm-meals").auto_shrink([false, false]);
        if std::mem::take(&mut self.to_top) {
            scroll = scroll.vertical_scroll_offset(0.0);
            crate::photos::retry(ui);
        }
        scroll.show(ui, |ui| {
            // The scroll bar keeps its own lane (`scrollbar-gutter: stable`).
            let w = (ui.available_width() - 16.0).min(READABLE);
            ui.allocate_ui_with_layout(egui::vec2(w, 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(w);
                self.body(ui, c, &st);
            });
            ui.add_space(24.0);
        });
    }

    /// Opened: on the list, whatever tab it was left on.
    pub fn entered(&mut self) {
        self.tab = None;
        self.to_top = true;
        self.changed();
    }

    /// Meals or the iPhone changed: fetch the state again.
    pub fn changed(&mut self) {
        self.state.reload();
    }

    fn body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &MealsView) {
        // Until the address is set there is nothing to make a list from: open on Settings.
        let shown = *self.tab.get_or_insert(if ready(c.cfg) { Tab::List } else { Tab::Settings });
        // "New list" in the top bar (the web puts it in `ctx.setActions`).
        c.top_actions(ui, |ui| {
            let busy = self.asking.load(Ordering::Relaxed) || st.running;
            if tonal(ui, tr("meals_new_list"), Icon::Cart, !busy).clicked() && !busy {
                self.new_list(c);
            }
        });
        let opts = [(tr("meals_shopping_list"), None), (tr("main_settings"), None)];
        if let Some(i) = segmented(ui, "meals-tab", &opts, usize::from(shown == Tab::Settings)) {
            self.go(c, if i == 0 { Tab::List } else { Tab::Settings });
        }
        ui.add_space(16.0);
        match shown {
            Tab::List => self.list_tab(ui, c, st),
            Tab::Settings => self.settings_tab(ui, c, st),
        }
    }

    fn go(&mut self, c: &Ctx<'_>, tab: Tab) {
        self.commit_agent_cmd(c);
        self.tab = Some(tab);
        self.to_top = true;
    }

    /// The diet on the screen, while it isn't the saved one.
    fn unsaved_diet(&self, c: &Ctx<'_>) -> Option<String> {
        self.draft.clone().filter(|d| *d != c.cfg.meals.diet)
    }

    /// Has the agent make a new list, and shows that it is at work.
    fn new_list(&mut self, c: &Ctx<'_>) {
        // The agent reads the saved diet: a list by another one than on the screen would be a surprise.
        if let Some(text) = self.unsaved_diet(c) {
            let saved = self.diet_saved.clone();
            let run = move |s: &Arc<Shared>| {
                save_now(s, |m| m.diet = text.trim().to_owned())?;
                saved.store(true, Ordering::Relaxed);
                Ok(tr("meals_the_diet_was_updated").to_owned())
            };
            c.say_undoable(tr("meals_the_diet_has_changes_that"), 10.0, Undo { label: tr("meals_save_the_diet"), run: Box::new(run) });
            return;
        }
        if ready(c.cfg) {
            self.go(c, Tab::List);
        }
        self.details = false;
        self.asking.store(true, Ordering::Relaxed);
        let flag = self.asking.clone();
        c.run(move |s| {
            let r = meals::meals_new_list(s);
            flag.store(false, Ordering::Relaxed);
            r
        });
    }

    fn commit_agent_cmd(&mut self, c: &Ctx<'_>) {
        if let Some(cmd) = self.agent_cmd.take() {
            let cmd = cmd.trim().to_owned();
            if cmd != c.cfg.meals.agent_cmd {
                save(c, None, None, move |m| m.agent_cmd = cmd);
            }
        }
    }

    /// The agent is at work, or its last run failed: a card of its own.
    fn status(&mut self, ui: &mut Ui, c: &Ctx<'_>, st: &MealsView) {
        let s = Theme::get(ui.ctx()).scheme;
        if st.running {
            surface(ui, |ui| row(ui, "status", Lead::Busy, Some(tr("meals_the_agent_is_making_a_new_list")), Some(tr("meals_usually_1_3_minutes_10_at")), None));
        } else if let Some(f) = &st.failed {
            let (mut again, mut fold) = (false, false);
            surface(ui, |ui| {
                let mut buttons = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    again = tonal(ui, tr("meals_try_again"), Icon::Refresh, true).clicked();
                    if !f.details.is_empty() {
                        fold = ui.add(Button::new(tr("meals_details")).style(Style::Text).size(Size::S)).clicked();
                    }
                };
                row(ui, "status", Lead::Badge(Icon::Warning), Some(&st.lines.failed), Some(&f.text), Some(&mut buttons));
                if self.details && !f.details.is_empty() {
                    divider(ui);
                    col(ui, |ui| para(ui, &code(&f.details), D_STYLE, s.on_surface_variant));
                }
            });
            if fold {
                self.details = !self.details;
            }
            if again {
                self.new_list(c);
            }
        } else {
            return;
        }
        ui.add_space(16.0);
    }

    fn list_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &MealsView) {
        let s = Theme::get(ui.ctx()).scheme;
        let Some(list) = &st.list else {
            let ok = ready(c.cfg);
            let hint = if ok { st.lines.note.as_str() } else { tr("meals_set_the_address_first") };
            // A run that failed for the very reason the hint gives says it once.
            if st.running || st.failed.as_ref().is_some_and(|f| f.text != hint) {
                self.status(ui, c, st);
            }
            if st.running {
                return;
            }
            let mut go = false;
            surface(ui, |ui| {
                let mut button = |ui: &mut Ui| go = tonal(ui, tr("main_settings"), Icon::Settings, true).clicked();
                row(ui, "hint", Lead::None, None, Some(hint), if ok { None } else { Some(&mut button) });
            });
            if go {
                self.go(c, Tab::Settings);
            }
            return;
        };
        self.status(ui, c, st);
        widgets::text(ui, TypeRole::TitleSmall, &st.lines.title, s.primary);
        ui.add_space(4.0);
        para(ui, &st.lines.note, D_STYLE, s.on_surface_variant);
        let mut how = tr!("meals_press_a_product_to_open_it", service = list.service);
        if list.stores.len() > 1 {
            how = format!("{how} {}", tr("meals_choose_where_to_buy_the"));
        }
        para(ui, &how, D_STYLE, s.on_surface_variant);
        ui.add_space(4.0);
        for (icon, line, color, icon_color) in [
            (Icon::History, &st.lines.new, s.on_surface, s.primary),
            (Icon::Eco, &st.lines.season, s.on_surface, s.primary),
            (Icon::Home, &st.lines.skipped, s.on_surface_variant, s.on_surface_variant),
        ] {
            if !line.is_empty() {
                icon_line(ui, icon, line, color, icon_color);
            }
        }
        for (i, store) in list.stores.iter().enumerate() {
            ui.add_space(12.0);
            ui.push_id(i, |ui| store_card(ui, c, st, list, store, i == 0 && !store.to_try));
        }
    }

    fn settings_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &MealsView) {
        let s = Theme::get(ui.ctx()).scheme;
        let m = c.cfg.meals.clone();

        // The list: its days, its time and the marked foods.
        section(ui, tr("meals_shopping_list"), Some(tr("meals_the_agent_picks_what_your_diet")), |ui| {
            let mut day = None;
            let mut chip = |ui: &mut Ui, i: usize| {
                if ui.add(FilterChip::new(weekday(i), m.list_days[i]).id_salt(("cm-list-day", i))).clicked() {
                    day = Some(i);
                }
            };
            if ui.available_width() >= 660.0 {
                let mut days = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    (0..7).rev().for_each(|i| chip(ui, i));
                };
                row(ui, "days", Lead::None, Some(tr("meals_comes_on")), None, Some(&mut days));
            } else {
                col(ui, |ui| {
                    ui.label(T_STYLE.rich(tr("meals_comes_on"), s.on_surface));
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                        (0..7).for_each(|i| chip(ui, i));
                    });
                });
            }
            if let Some(i) = day {
                save(c, None, None, move |m| m.list_days[i] = !m.list_days[i]);
            }
            divider(ui);
            let mut time = None;
            let mut when = |ui: &mut Ui| time = time_field(ui, &mut self.edits, "meals-list", m.list_min, true);
            row(ui, "when", Lead::None, Some(tr("meals_when")), Some(tr("meals_when_the_study_day_closes_on")), Some(&mut when));
            if let Some(t) = time {
                save(c, None, None, move |m| m.list_min = t);
            }
            for (title, desc, foods, mark) in [
                (tr("meals_on_every_list"), tr("meals_they_stay_from_list_to"), &st.pins, Mark::Pin),
                (tr("meals_not_for_me"), tr("meals_never_offered_again"), &st.never, Mark::Never),
            ] {
                divider(ui);
                col(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.spacing_mut().item_spacing.y = 2.0;
                        para(ui, title, T_STYLE, s.on_surface);
                        para(ui, desc, D_STYLE, s.on_surface_variant);
                    });
                    if foods.is_empty() {
                        return;
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                        for food in foods {
                            if InputChip::new(food).id_salt((title, food)).show(ui).removed {
                                let food = food.clone();
                                c.run(move |s| meals::meals_mark(s, &food, mark, false));
                            }
                        }
                    });
                });
            }
        });
        ui.add_space(24.0);

        // Delivery: the service (once there are two) and the address.
        section(ui, tr("meals_delivery"), None, |ui| {
            if st.services.len() > 1 {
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
            }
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
                let place = if m.place.is_empty() { &m.address } else { &m.place };
                let wh = if m.location().is_some() { tr!("meals_found", place = place) } else { tr("meals_no_address_yet").to_owned() };
                icon_line(ui, Icon::Pin, &wh, s.on_surface_variant, s.on_surface_variant);
            });
        });
        ui.add_space(24.0);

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
                if self.unsaved_diet(c).is_some() {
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

        // The paired iPhone.
        section(ui, tr("meals_iphone"), None, |ui| {
            let title = if st.paired { tr("meals_iphone_connected") } else { tr("meals_no_iphone_yet") };
            row(ui, "iphone", Lead::Badge(Icon::Phone), Some(title), Some(tr("meals_new_lists_also_come_as")), None);
        });
        ui.add_space(24.0);

        // The agent that makes the list.
        section(ui, tr("meals_agent"), Some(tr("meals_clockmanage_asks_this_agent_to")), |ui| {
            let opts = [(tr("meals_claude_code"), None), (tr("meals_custom_command"), None)];
            let custom = m.agent == "custom";
            let mut picked = None;
            let mut who = |ui: &mut Ui| picked = segmented(ui, "meals-agent", &opts, usize::from(custom));
            row(ui, "agent", Lead::None, Some(tr("meals_who_makes_the_list")), None, Some(&mut who));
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
            let place = label.clone();
            save_now(s, move |m| {
                m.address = address;
                m.place = place;
                m.lat = lat;
                m.lon = lon;
            })?;
            done.store(true, Ordering::Relaxed);
            Ok(label)
        });
    }
}

/// A line about the list, or the found address, with an icon before it.
fn icon_line(ui: &mut Ui, icon: Icon, t: &str, color: Color32, icon_color: Color32) {
    let g = rich(ui, t, D_STYLE, color, ui.available_width() - 26.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), g.size().y), Sense::hover());
    icon.widget(false, icon_color, 18.0).paint_at(ui, Rect::from_min_size(rect.min + Vec2::new(0.0, 1.0), Vec2::splat(18.0)));
    g.paint(ui.painter(), rect.min + Vec2::new(26.0, 0.0), color);
}

/// A store: its photo, name, distance and delivery time, a link to it, and its products. The main
/// store's stand under what the diet asks for; the others' name it themselves, and the store to
/// try has an outline instead of a fill.
fn store_card(ui: &mut Ui, c: &Ctx<'_>, st: &MealsView, list: &GroceryList, store: &Store, main: bool) {
    let s = Theme::get(ui.ctx()).scheme;
    let frame = if store.to_try { egui::Frame::new().stroke(Stroke::new(1.0, s.outline_variant)) } else { egui::Frame::new().fill(s.surface_container_low) };
    card(ui, frame, |ui| {
        let title = if store.to_try { tr!("meals_a_store_to_try", store = store.name) } else { store.name.clone() };
        let km = widgets::dec(store.km, 1);
        let mut facts = if store.eta.is_empty() { tr!("meals_km_away", km = km) } else { tr!("meals_km_min", km = km, eta = store.eta) };
        if main {
            facts += &format!(" · {}", tr("meals_main_store"));
        }
        let mut go = false;
        let mut button = |ui: &mut Ui| go = ui.add(Button::new(tr("meals_open_store")).icon(Icon::Open).style(Style::Text).size(Size::S)).clicked();
        row(ui, "store", Lead::Photo(&store.image), Some(&title), Some(&facts), Some(&mut button));
        if go {
            open(c, store.url.clone());
        }
        if !main {
            for (i, item) in store.items.iter().enumerate() {
                divider(ui);
                product_row(ui, c, st, store, item, false, i + 1 == store.items.len());
            }
            return;
        }
        let last = store.items.last();
        for g in &list.groups {
            for (i, item) in store.items.iter().filter(|i| i.group == g.name).enumerate() {
                divider(ui);
                if i == 0 {
                    group_heading(ui, g);
                }
                product_row(ui, c, st, store, item, true, last.is_some_and(|l| std::ptr::eq(l, item)));
            }
        }
    });
}

/// "Berries · every day · for memory": what the rows under it are for.
fn group_heading(ui: &mut Ui, g: &Group) {
    let s = Theme::get(ui.ctx()).scheme;
    let mut job = LayoutJob::default();
    job.append(&g.name, 0.0, TypeStyle::new(14.0, 20.0, 600, 0.0).text_format(s.primary));
    if !g.why.is_empty() {
        job.append(&format!(" · {}", g.why), 0.0, D_STYLE.text_format(s.on_surface_variant));
    }
    job.wrap.max_width = ui.available_width() - ROW_PAD.x * 2.0;
    let t = lay(ui, job, D_STYLE);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 14.0 + t.size().y + 2.0), Sense::hover());
    t.paint(ui.painter(), rect.min + Vec2::new(ROW_PAD.x, 14.0), s.on_surface_variant);
}

/// A product: its photo, the food with its tag, the store's name for it and the price, how many
/// to buy and ⋯. The row opens it on the service.
fn product_row(ui: &mut Ui, c: &Ctx<'_>, st: &MealsView, store: &Store, item: &Item, grouped: bool, last: bool) {
    let s = Theme::get(ui.ctx()).scheme;
    const PIC: f32 = 40.0;
    const MORE: f32 = 32.0;
    let (have, pinned) = (has(&st.have, &item.name), has(&st.pins, &item.name));
    let dim = if have { 0.45 } else { 1.0 };
    let tag = if have {
        Some((tr("meals_at_home"), false))
    } else if pinned {
        Some((tr("meals_every_list"), false))
    } else {
        // Everything from a store to try is new.
        (item.new && !store.to_try).then_some((tr("meals_new"), true))
    };
    let price = money(item.pack.price, &item.pack.currency);
    let price = if item.pack.by_weight { tr!("meals_per_kg", price = price) } else { price };
    let line = if grouped { format!("{} · {price}", item.pack.title) } else { format!("{} · {} · {price}", item.group, item.pack.title) };

    let full = ui.available_width();
    let amount = text(ui, TypeStyle::new(14.0, 20.0, 500, 0.0), format!("×{}", item.amount), s.on_surface, f32::INFINITY);
    let text_w = (full - ROW_PAD.x * 2.0 - PIC - ROW_GAP * 2.0 - amount.size().x - 8.0 - MORE).max(40.0);
    let tag = tag.map(|(label, filled)| (text(ui, TypeStyle::new(11.0, 16.0, 500, 0.3), label, if filled { s.on_secondary_container } else { s.on_surface_variant }, f32::INFINITY), filled));
    let tag_w = tag.as_ref().map_or(0.0, |(t, _)| t.size().x + 12.0 + 8.0);
    let name = text(ui, TypeStyle::new(16.0, 24.0, 600, 0.0), &item.name, s.on_surface, (text_w - tag_w).max(40.0));
    let line = text(ui, D_STYLE, line, s.on_surface_variant, text_w);
    let text_h = name.size().y + line.size().y;
    let (rect, resp) = ui.allocate_exact_size(Vec2::new(full, text_h.max(PIC) + 12.0), Sense::click());
    resp.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, &item.name));
    let radius = if last { CornerRadius { nw: 0, ne: 0, sw: 28, se: 28 } } else { CornerRadius::ZERO };
    state_layer(ui, &resp, rect, radius, s.on_surface);
    let inner = rect.shrink2(Vec2::new(ROW_PAD.x, 6.0));

    let pic = Rect::from_min_size(Pos2::new(inner.left(), inner.center().y - PIC / 2.0), Vec2::splat(PIC));
    let mut child = ui.new_child(UiBuilder::new().id_salt(("pic", &item.name)).max_rect(pic));
    child.multiply_opacity(dim);
    if !crate::photos::show(&mut child, &item.pack.image, Vec2::splat(PIC), 10) {
        ui.painter().rect_filled(pic, CornerRadius::same(10), s.surface_container_highest);
    }
    let (x, y) = (pic.right() + ROW_GAP, inner.center().y - text_h / 2.0);
    name.paint(&child.painter().with_clip_rect(ui.clip_rect()), Pos2::new(x, y), s.on_surface);
    line.paint(ui.painter(), Pos2::new(x, y + name.size().y), s.on_surface_variant);
    if let Some((label, filled)) = &tag {
        let at = Rect::from_min_size(Pos2::new(x + name.size().x + 8.0, y + 2.0), Vec2::new(label.size().x + 12.0, 20.0));
        if *filled {
            ui.painter().rect_filled(at, CornerRadius::same(6), s.secondary_container);
        } else {
            ui.painter().rect_stroke(at, CornerRadius::same(6), Stroke::new(1.0, s.outline), egui::StrokeKind::Inside);
        }
        label.paint(ui.painter(), at.min + Vec2::new(6.0, 2.0), s.on_surface);
    }
    let more = Rect::from_min_size(Pos2::new(inner.right() - MORE, inner.center().y - MORE / 2.0), Vec2::splat(MORE));
    amount.paint(ui.painter(), Pos2::new(more.left() - 8.0 - amount.size().x, inner.center().y - amount.size().y / 2.0), s.on_surface);
    let mut child = ui.new_child(UiBuilder::new().id_salt(("more", &item.name)).max_rect(more));
    let dots = round_icon(&mut child, "more", Icon::MoreHoriz, (MORE, 20.0), true, s.on_surface_variant, tr("today_more"));
    if resp.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        open(c, item.pack.url.clone());
    }
    product_menu(c, item, (have, pinned), &dots);
}

/// The ⋯ menu of a product: what the next lists do with this food.
fn product_menu(c: &Ctx<'_>, item: &Item, (have, pinned): (bool, bool), dots: &Response) {
    let another = MenuItem::new(tr("meals_find_another_in_this_store")).icon(Icon::Search);
    let another = if item.others.is_empty() { another.sub(tr("meals_nothing_like_it_here")).enabled(false) } else { another };
    let picked = Menu::new(("cm-meals-more", dots.id))
        .item(MenuItem::new(tr("meals_i_have_it")).sub(tr("meals_skip_it_on_the_next_list")).icon(Icon::Home).selected(have))
        .item(MenuItem::new(tr("meals_on_every_list")).sub(tr("meals_keep_it_from_list_to")).icon(Icon::PushPin).selected(pinned))
        .item(MenuItem::new(tr("meals_not_for_me")).sub(tr("meals_never_offer_it_again")).icon(Icon::Block))
        .item(another)
        .align_right(true)
        .attach(dots);
    let food = item.name.clone();
    match picked {
        Some(0) => c.run(move |s| meals::meals_mark(s, &food, Mark::Have, !have)),
        Some(1) => c.run(move |s| meals::meals_mark(s, &food, Mark::Pin, !pinned)),
        Some(2) => {
            let back = food.clone();
            let undo = move |s: &Arc<Shared>| {
                meals::meals_mark(s, &back, Mark::Never, false)?;
                // "Not for me" ended the other marks: they come back with it.
                for (mark, on) in [(Mark::Have, have), (Mark::Pin, pinned)] {
                    if on {
                        meals::meals_mark(s, &back, mark, true)?;
                    }
                }
                Ok(tr!("meals_is_back_on_the_list", name = back))
            };
            let never = move |s: &Arc<Shared>| meals::meals_mark(s, &food, Mark::Never, true).map(|()| tr!("meals_wont_be_offered_again", name = food));
            c.run_undoable(never, 10.0, Undo { label: tr("blocking_undo"), run: Box::new(undo) });
        }
        Some(_) => c.run_say(move |s| meals::meals_another(s, &food).map(|title| tr!("meals_swapped_for", title = title))),
        None => {}
    }
}
