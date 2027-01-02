//! "Еда" (Meals, an optional feature): the shopping list an agent makes for the diet, by store and
//! by food (`list`), "New list", and the settings: the list days, the marked foods, the delivery
//! address, the diet, the paired iPhone and the agent: Claude Code, the app itself with the user's
//! API key, or a command. The screen shows only while Meals is on.
//!
//! Drawn as the web screen: sections with a coloured heading over rounded surfaces of rows
//! (`.section`, `.surface`, `.setting`), the settings at most 760 wide.

mod list;
mod money;

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::meals::{self, MealsView};
use clockmanage_backend::{app, Shared};
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::{Mark, Meals as MealsCfg, Provider, OWN_SERVICE};
use clockmanage_core::tr;
use clockmanage_core::Config;
use egui::text::LayoutJob;
use egui::{Align, Color32, CornerRadius, FontFamily, FontId, Layout, Margin, Pos2, Rect, Response, Sense, Stroke, Ui, UiBuilder, Vec2};
use nikgob_md3e::components::{anim, Button, FilterChip, InputChip, LoadingIndicator, Size, Style};
use nikgob_md3e::{lerp_color, with_opacity, Icon, Theme, TypeRole, TypeStyle};

use super::log::seg::{lay, segmented, state_layer, text, Text};
use super::settings::{time_field, week::weekday};
use crate::app::{Ctx, Loader, Undo};
use crate::widgets;
use list::List;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Stores,
    Foods,
    Settings,
}

/// The settings' width (`.readable`).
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
    list: List,
    /// The next frame starts at the top.
    to_top: bool,
    /// Where the next pass scrolls to.
    offset: Option<f32>,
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
    /// What is typed and picked in the agent's settings (`agent_text`), until the config has it.
    typed: HashMap<&'static str, String>,
    /// When an AI service was picked: the page moves then.
    picked_at: f64,
    /// The user's own API key being typed: it goes to `meals_set_key` and nowhere else.
    key: String,
    key_saved: Arc<AtomicBool>,
    checking: Arc<AtomicBool>,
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

/// Opens a page in the browser. The second press of a double click opens nothing: the page is
/// already open, or the first press has moved the list and something else is under the pointer.
fn open(ui: &Ui, c: &Ctx<'_>, url: &str) {
    if !ui.input(|i| i.pointer.button_double_clicked(egui::PointerButton::Primary)) {
        let url = url.to_owned();
        c.run(move |_| meals::open_url(&url));
    }
}

// ---- pieces ----

/// What stands at the start of a row.
enum Lead {
    None,
    /// `.badge`: a tinted rounded square with an icon.
    Badge(Icon),
    /// The agent at work.
    Busy,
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

/// `.badge`: corners 14, the soft tint, an icon.
fn paint_badge(ui: &Ui, rect: Rect, icon: Icon) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.painter().rect_filled(rect, CornerRadius::same(14), lerp_color(s.surface_container_high, s.primary, 0.09));
    icon.widget(false, s.on_surface_variant, 20.0).paint_at(ui, Rect::from_center_size(rect.center(), Vec2::splat(20.0)));
}

/// `.setting`: a lead, the title and a line under it, the controls on the right, all in the
/// middle of the row; on a narrow window the controls go under the text. The controls' size is
/// known from the frame before (a new row is laid out again before it shows).
fn row(ui: &mut Ui, salt: impl std::hash::Hash + std::fmt::Debug, lead: Lead, title: Option<&str>, desc: Option<&str>, right: Option<&mut dyn FnMut(&mut Ui)>) {
    let s = Theme::get(ui.ctx()).scheme;
    let id = ui.id().with(("cm-meals-row", salt));
    let full = ui.available_width();
    let inner_w = (full - ROW_PAD.x * 2.0).max(1.0);
    let side = match lead {
        Lead::None => 0.0,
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

/// The agent's setting `id`, with `provider` picked.
fn agent_text<'a>(m: &'a mut MealsCfg, provider: &str, id: &str) -> &'a mut String {
    match id {
        "provider" => &mut m.provider,
        "model" => m.models.entry(provider.to_owned()).or_default(),
        "api-url" => &mut m.api_url,
        _ => &mut m.agent_cmd,
    }
}

/// The title of a setting and a line about it, above its field.
fn heading(ui: &mut Ui, title: &str, about: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 2.0;
        para(ui, title, T_STYLE, s.on_surface);
        para(ui, about, D_STYLE, s.on_surface_variant);
    });
}

/// `.chip` of the ready diets and the AI services: an outlined pill, filled when chosen.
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
    resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, on, label));
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
}

/// What a field takes: words, a command, or a secret shown as dots.
#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Text,
    Code,
    Secret,
}

/// `.field input`: an outlined box 40 tall, the text 14 px in from its sides.
fn field(ui: &mut Ui, salt: &str, value: &mut String, hint: &str, width: f32, kind: Kind) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 40.0), Sense::hover());
    let font = if kind == Kind::Code { FontId::new(13.0, FontFamily::Monospace) } else { TypeRole::BodyLarge.font_id() };
    let mut child = ui.new_child(UiBuilder::new().id_salt(("cm-meals-field-box", salt)).max_rect(rect).layout(Layout::left_to_right(Align::Center)));
    // Fainter than typed text, so an example never reads as a value.
    child.visuals_mut().weak_text_color = Some(with_opacity(s.on_surface_variant, 0.6));
    let hint = egui::RichText::new(hint).font(font.clone());
    let edit = egui::TextEdit::singleline(value)
        .id_salt(("cm-meals-field", salt))
        .password(kind == Kind::Secret)
        .frame(egui::Frame::new().inner_margin(Margin::symmetric(14, 0)))
        .font(font)
        .text_color(s.on_surface)
        .hint_text(hint)
        .vertical_align(Align::Center)
        .min_size(rect.size())
        .desired_width(rect.width());
    let resp = child.add(edit);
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

/// A tonal button the size of the web's (40 tall). (Without a salt of its own a `Button` loses the
/// keyboard focus in the next frame.)
fn tonal(ui: &mut Ui, label: &str, icon: Icon, enabled: bool) -> Response {
    ui.add(Button::new(label).icon(icon).style(Style::Tonal).size(Size::S).enabled(enabled).id_salt(label))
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
        if self.key_saved.swap(false, Ordering::Relaxed) {
            self.key.clear();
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
            self.offset = Some(0.0);
            crate::photos::retry(ui);
        }
        if let Some(y) = self.offset.take() {
            scroll = scroll.vertical_scroll_offset(y);
        }
        // The scroll bar keeps its own lane (`scrollbar-gutter: stable`), in the margin.
        let area = ui.available_rect_before_wrap();
        let mut ui = ui.new_child(UiBuilder::new().max_rect(area.with_max_x(area.right() + 16.0)));
        // Room above the list (below it, under zero) for a store to stay in place where there is
        // nothing to scroll; it closes, and the list glides to its end.
        let (theme, glide_id) = (Theme::get(ui.ctx()), egui::Id::new("cm-meals-glide"));
        let glide = anim::f32(ui.ctx(), glide_id, 0.0, theme.motion.default_spatial.without_bounce());
        self.list.gliding = glide != 0.0;
        let out = scroll.show(&mut ui, |ui| {
            let top = ui.min_rect().top();
            ui.add_space(glide.max(0.0));
            ui.allocate_ui_with_layout(egui::vec2(area.width(), 0.0), Layout::top_down(Align::Min), |ui| {
                ui.set_width(area.width());
                self.body(ui, c, &st);
            });
            ui.add_space((-glide).max(0.0));
            top
        });
        if let Some(shift) = self.list.shift.take() {
            let to = out.inner_rect.top() - out.inner + shift;
            let end = out.content_size.y - out.inner_rect.height();
            let past = if to < 0.0 { to } else if to > end.max(0.0) { to - end } else { 0.0 };
            if past != 0.0 && !theme.reduced_motion {
                anim::shift_f32(ui.ctx(), glide_id, -past);
            }
            self.offset = Some(to.max(0.0));
        }
    }

    /// Opened: on the list, whatever tab it was left on, with the stores' times of now.
    pub fn entered(&mut self, shared: &Arc<Shared>) {
        self.tab = None;
        self.list = List::default();
        self.to_top = true;
        self.changed();
        meals::meals_refresh(shared);
    }

    /// Meals or the iPhone changed: fetch the state again.
    pub fn changed(&mut self) {
        self.state.reload();
    }

    fn body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &MealsView) {
        // Until the address is set there is nothing to make a list from: open on Settings.
        let shown = *self.tab.get_or_insert(if ready(c.cfg) { Tab::Stores } else { Tab::Settings });
        // "New list" in the top bar (the web puts it in `ctx.setActions`).
        c.top_actions(ui, |ui| {
            let busy = self.asking.load(Ordering::Relaxed) || st.running;
            if tonal(ui, tr("meals_new_list"), Icon::Cart, !busy).clicked() && !busy {
                self.new_list(c);
            }
        });
        const TABS: [Tab; 3] = [Tab::Stores, Tab::Foods, Tab::Settings];
        let opts = [(tr("meals_stores"), None), (tr("meals_foods"), None), (tr("main_settings"), None)];
        let sel = TABS.iter().position(|t| *t == shown).unwrap_or(0);
        ui.scope(|ui| {
            ui.set_max_width(ui.available_width().min(if shown == Tab::Settings { READABLE } else { list::WIDTH }));
            ui.spacing_mut().item_spacing.y = 0.0;
            let tabs = ui.scope(|ui| segmented(ui, "meals-tab", &opts, sel));
            if let Some(i) = tabs.inner {
                self.go(c, TABS[i]);
            }
            match &st.list {
                Some(_) if shown != Tab::Settings => about_list(ui, tabs.response.rect, st),
                _ => ui.add_space(16.0),
            }
            match shown {
                Tab::Settings => {
                    self.settings_tab(ui, c, st);
                    ui.add_space(24.0);
                }
                _ => self.list_tab(ui, c, st, shown),
            }
        });
    }

    fn go(&mut self, c: &Ctx<'_>, tab: Tab) {
        self.commit_agent(c);
        self.tab = Some(tab);
        self.list = List::default();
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
            self.go(c, Tab::Stores);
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

    fn commit_agent(&mut self, c: &Ctx<'_>) {
        if !self.typed.is_empty() {
            save(c, None, None, self.typed_agent(c));
        }
    }

    /// The AI service on the screen: a picked one shows at once, the config has it a moment later.
    fn provider(&self, c: &Ctx<'_>) -> String {
        self.typed.get("provider").unwrap_or(&c.cfg.meals.provider).clone()
    }

    /// What is typed into the agent's settings, as a change of the config.
    fn typed_agent(&mut self, c: &Ctx<'_>) -> impl FnOnce(&mut MealsCfg) + Send + 'static {
        self.typed.values_mut().for_each(|t| *t = t.trim().to_owned());
        let (typed, provider) = (self.typed.clone(), self.provider(c));
        move |m| typed.into_iter().for_each(|(id, t)| *agent_text(m, &provider, id) = t)
    }

    /// The agent is at work, or its last run failed: a card of its own.
    fn status(&mut self, ui: &mut Ui, c: &Ctx<'_>, st: &MealsView) {
        let s = Theme::get(ui.ctx()).scheme;
        if st.running {
            surface(ui, |ui| row(ui, "status", Lead::Busy, Some(tr("meals_the_agent_is_making_a_new_list")), Some(tr("meals_usually_2_4_minutes_10_at")), None));
        } else if let Some(f) = &st.failed {
            let (mut again, mut fold) = (false, false);
            surface(ui, |ui| {
                let mut buttons = |ui: &mut Ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    again = tonal(ui, tr("meals_try_again"), Icon::Refresh, true).clicked();
                    if !f.details.is_empty() {
                        fold = ui.add(Button::new(tr("meals_details")).style(Style::Text).size(Size::S).id_salt("details")).clicked();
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

    fn list_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &MealsView, shown: Tab) {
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
        if st.running || st.failed.is_some() {
            ui.add_space(12.0);
            self.status(ui, c, st);
        }
        match shown {
            Tab::Foods => list::by_food(ui, c, st, list),
            _ => self.list.by_store(ui, c, st, list),
        }
        // At 1080 × 800 the ten stores fill the window to its edge.
        ui.add_space(6.0);
    }

    fn settings_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &MealsView) {
        let s = Theme::get(ui.ctx()).scheme;
        let mut m = c.cfg.meals.clone();
        let provider = self.provider(c);
        // While a save is on its way the config is behind: a text put back must be saved again.
        if SAVING.try_lock().is_ok() {
            self.typed.retain(|id, t| t != agent_text(&mut m, &provider, id));
        }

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
                    heading(ui, title, desc);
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
                    let r = field(ui, "addr", &mut addr, tr("meals_street_house_city"), w, Kind::Text);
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
                        if ui.add(Button::new(tr("ui_cancel")).style(Style::Text).size(Size::S).id_salt("cancel")).clicked() {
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
        section(ui, tr("meals_agent"), Some(tr("meals_the_agent_looks_in_the_stores")), |ui| {
            const AGENTS: [&str; 3] = ["claude", "api", "custom"];
            let opts = [(tr("meals_claude_code"), None), (tr("meals_api_key"), None), (tr("meals_custom_command"), None)];
            let sel = AGENTS.iter().position(|a| *a == m.agent).unwrap_or(0);
            let mut picked = None;
            let mut who = |ui: &mut Ui| picked = segmented(ui, "meals-agent", &opts, sel);
            row(ui, "agent", Lead::None, Some(tr("meals_who_makes_the_list")), None, Some(&mut who));
            // The second press of a double click on a service may land here.
            if let Some(i) = picked.filter(|_| ui.input(|i| i.time) - self.picked_at > 0.5) {
                self.commit_agent(c);
                save(c, None, None, move |m| m.agent = AGENTS[i].to_owned());
            }
            divider(ui);
            match AGENTS[sel] {
                "api" => self.own_model(ui, c, st),
                "custom" => col(ui, |ui| {
                    self.agent_field(ui, c, "agent-cmd", "codex exec --skip-git-repo-check -");
                    para(ui, &tr!("meals_the_task_comes_on_stdin", url = code("{mcp_url}"), config = code("{mcp_config}")), D_STYLE, s.on_surface_variant);
                }),
                _ => {
                    let (icon, text) = match &st.claude {
                        Some(path) => (Icon::Check, tr!("meals_found_it_runs_on_its_own", path = code(path))),
                        None => (Icon::Warning, tr("meals_claude_code_isnt_found_install_it").to_owned()),
                    };
                    row(ui, "claude", Lead::Badge(icon), None, Some(&text), None);
                }
            }
        });
    }

    /// The language model the app asks by itself: whose it is, which one, and the user's key.
    fn own_model(&mut self, ui: &mut Ui, c: &Ctx<'_>, st: &MealsView) {
        let provider = self.provider(c);
        let Some(&(service, saved)) = st.providers.iter().find(|(p, _)| p.id == provider) else { return };
        let own = service.id == OWN_SERVICE;
        let mut picked = None;
        col(ui, |ui| {
            heading(ui, tr("meals_ai_service"), tr("meals_clockmanage_makes_the_list_itself"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                for (p, _) in &st.providers {
                    let name = if p.id == OWN_SERVICE { tr("meals_other") } else { p.name };
                    if pill(ui, p.id, name, p.id == service.id).clicked() && p.id != service.id {
                        picked = Some(p.id);
                    }
                }
            });
        });
        if own {
            divider(ui);
            col(ui, |ui| {
                heading(ui, tr("meals_api_address"), tr("meals_any_service_that_works_like"));
                self.agent_field(ui, c, "api-url", "https://api.x.ai/v1");
            });
        }
        divider(ui);
        col(ui, |ui| {
            let about = if own { tr("meals_its_name_as_the_service").to_owned() } else { tr!("meals_leave_it_empty_for", model = code(service.model)) };
            heading(ui, tr("meals_model"), &about);
            self.agent_field(ui, c, "model", service.model);
        });
        divider(ui);
        self.own_key(ui, c, service, saved);
        if let Some(id) = picked {
            // What was typed for the other service was saved when its field was left.
            self.typed = HashMap::from([("provider", id.to_owned())]);
            self.picked_at = ui.input(|i| i.time);
            self.commit_agent(c);
            self.key.clear();
            // A key still being checked is for the other service: the field and the button are free.
            (self.checking, self.key_saved) = Default::default();
        }
    }

    /// A field of the agent's settings, saved when it is left or Enter is pressed, as the web's
    /// `change`.
    fn agent_field(&mut self, ui: &mut Ui, c: &Ctx<'_>, id: &'static str, hint: &str) {
        let provider = self.provider(c);
        let mut text = self.typed.get(id).cloned().unwrap_or_else(|| agent_text(&mut c.cfg.meals.clone(), &provider, id).clone());
        let w = ui.available_width();
        // A field of its own for each service: Undo must not bring back the model of another.
        let r = field(ui, &format!("{id} {provider}"), &mut text, hint, w, Kind::Code);
        if r.changed() {
            self.typed.insert(id, text);
        }
        if r.lost_focus() {
            self.commit_agent(c);
        }
    }

    /// The user's API key for `service`: typed, checked and saved, or removed.
    fn own_key(&mut self, ui: &mut Ui, c: &Ctx<'_>, service: &'static Provider, saved: bool) {
        let title = tr("meals_api_key");
        let own = service.id == OWN_SERVICE;
        if saved {
            let about = tr!("meals_saved_it_stays_on_this", service = if own { &c.cfg.meals.api_url } else { service.name });
            let mut remove = false;
            let mut button = |ui: &mut Ui| remove = tonal(ui, tr("meals_remove_the_key"), Icon::Delete, true).clicked();
            row(ui, "own-key", Lead::None, Some(title), Some(&about), Some(&mut button));
            if remove {
                c.run_say(|s| meals::meals_set_key(s, service, ""));
            }
            return;
        }
        let about = if own { tr("meals_it_goes_only_to_this_address").to_owned() } else { tr!("meals_it_stays_on_this_pc", service = service.name) };
        let mut create = false;
        let mut button = |ui: &mut Ui| {
            create = ui.add(Button::new(tr("meals_create_a_key")).icon(Icon::Open).style(Style::Text).size(Size::S).id_salt("create-key")).clicked();
        };
        row(ui, "own-key", Lead::None, Some(title), Some(&about), if own { None } else { Some(&mut button) });
        if create {
            open(ui, c, service.key_page);
        }
        let under = Margin { left: ROW_PAD.x as i8, right: ROW_PAD.x as i8, top: 0, bottom: ROW_PAD.y as i8 };
        egui::Frame::new().inner_margin(under).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = ROW_GAP;
            let checking = self.checking.load(Ordering::Relaxed);
            let ready = !checking && !self.key.trim().is_empty();
            let label = if checking { tr("meals_checking_the_key") } else { tr("meals_check_and_save") };
            let full = ui.available_width();
            let mut check = false;
            let mut key = |ui: &mut Ui, w: f32| {
                let r = field(ui, "own-key", &mut self.key, tr("meals_paste_the_key_here"), w, Kind::Secret);
                check |= r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
                // Undo must not bring a saved key back.
                if self.key.is_empty() && !r.has_focus() {
                    egui::text_edit::TextEditState::default().store(ui.ctx(), r.id);
                }
            };
            let pressed = if full < 480.0 {
                key(ui, full);
                tonal(ui, label, Icon::Check, ready).clicked()
            } else {
                ui.allocate_ui_with_layout(Vec2::new(full, 40.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let pressed = tonal(ui, label, Icon::Check, ready).clicked();
                    key(ui, ui.available_width().max(1.0));
                    pressed
                })
                .inner
            };
            if ready && (pressed || check) {
                self.checking.store(true, Ordering::Relaxed);
                let (key, checking, saved) = (self.key.clone(), self.checking.clone(), self.key_saved.clone());
                // The key is checked with the model and at the address on the screen.
                let typed = self.typed_agent(c);
                c.run_say(move |s| {
                    let r = save_now(s, typed).and_then(|()| meals::meals_set_key(s, service, &key));
                    checking.store(false, Ordering::Relaxed);
                    saved.store(r.is_ok(), Ordering::Relaxed);
                    r
                });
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

/// What the list is for and when it was made: beside the tabs, or under them without the room.
fn about_list(ui: &mut Ui, tabs: Rect, st: &MealsView) {
    let s = Theme::get(ui.ctx()).scheme;
    let texts = |ui: &Ui, width: f32| {
        [
            text(ui, TypeStyle::new(14.0, 20.0, 600, 0.0), &st.lines.title, s.primary, width),
            text(ui, D_STYLE, &st.lines.note, s.on_surface_variant, width),
        ]
    };
    let one_line = texts(ui, f32::INFINITY);
    let beside = tabs.width() + 24.0 + one_line[0].size().x.max(one_line[1].size().x) <= ui.available_width();
    let [title, note] = if beside { one_line } else { texts(ui, ui.available_width()) };
    let at = if beside {
        Pos2::new(tabs.right() + 24.0, tabs.center().y - 20.0)
    } else {
        ui.add_space(10.0);
        ui.allocate_exact_size(Vec2::new(ui.available_width(), title.size().y + note.size().y), Sense::hover()).0.min
    };
    title.paint(ui.painter(), at, s.primary);
    note.paint(ui.painter(), at + Vec2::new(0.0, title.size().y), s.on_surface_variant);
    ui.add_space(2.0);
}

/// The found address, with an icon before it.
fn icon_line(ui: &mut Ui, icon: Icon, t: &str, color: Color32, icon_color: Color32) {
    let g = rich(ui, t, D_STYLE, color, ui.available_width() - 26.0);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), g.size().y), Sense::hover());
    icon.widget(false, icon_color, 18.0).paint_at(ui, Rect::from_min_size(rect.min + Vec2::new(0.0, 1.0), Vec2::splat(18.0)));
    g.paint(ui.painter(), rect.min + Vec2::new(26.0, 0.0), color);
}
