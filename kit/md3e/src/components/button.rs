//! Common buttons and icon buttons (M3 Expressive): five sizes, round or
//! square, corners that morph on press, toggles that change shape and colour.

use egui::{
    Color32, Id, LayerId, PointerButton, Rect, Response, Sense, Stroke, Ui, Vec2, Widget,
    text::LayoutJob, vec2,
};

use super::{anim, paint, paint::Radii};
use crate::{
    ColorScheme, Icon, Theme, TypeRole,
    tokens::{Elevation, shape, state},
};

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Size {
    Xs,
    #[default]
    S,
    M,
    L,
    Xl,
}

impl Size {
    pub const fn height(self) -> f32 {
        match self {
            Self::Xs => 32.0,
            Self::S => 40.0,
            Self::M => 56.0,
            Self::L => 96.0,
            Self::Xl => 136.0,
        }
    }

    /// Icon size inside a labelled button.
    pub const fn button_icon(self) -> f32 {
        match self {
            Self::Xs | Self::S => 20.0,
            Self::M => 24.0,
            Self::L => 32.0,
            Self::Xl => 40.0,
        }
    }

    /// Icon size inside an icon button.
    pub const fn icon_button_icon(self) -> f32 {
        match self {
            Self::Xs => 20.0,
            Self::S | Self::M => 24.0,
            Self::L => 32.0,
            Self::Xl => 40.0,
        }
    }

    pub const fn side_padding(self) -> f32 {
        match self {
            Self::Xs | Self::S => 16.0,
            Self::M => 24.0,
            Self::L => 48.0,
            Self::Xl => 64.0,
        }
    }

    pub const fn gap(self) -> f32 {
        match self {
            Self::Xs | Self::S | Self::M => 8.0,
            Self::L => 12.0,
            Self::Xl => 16.0,
        }
    }

    pub const fn label(self) -> TypeRole {
        match self {
            Self::Xs | Self::S => TypeRole::LabelLarge,
            Self::M => TypeRole::TitleMedium,
            Self::L => TypeRole::HeadlineSmall,
            Self::Xl => TypeRole::HeadlineLarge,
        }
    }

    pub const fn square_radius(self) -> f32 {
        match self {
            Self::Xs | Self::S => shape::MEDIUM,
            Self::M => shape::LARGE,
            Self::L | Self::Xl => shape::EXTRA_LARGE,
        }
    }

    pub const fn pressed_radius(self) -> f32 {
        match self {
            Self::Xs | Self::S => shape::SMALL,
            Self::M => shape::MEDIUM,
            Self::L | Self::Xl => shape::LARGE,
        }
    }

    pub const fn outline(self) -> f32 {
        match self {
            Self::Xs | Self::S | Self::M => 1.0,
            Self::L => 2.0,
            Self::Xl => 3.0,
        }
    }

    /// Padding between buttons of a standard button group.
    pub const fn group_gap(self) -> f32 {
        match self {
            Self::Xs => 18.0,
            Self::S => 12.0,
            _ => 8.0,
        }
    }

    /// Inner corner radius in a connected button group.
    pub const fn connected_inner(self) -> f32 {
        match self {
            Self::Xs => 4.0,
            Self::S | Self::M => 8.0,
            Self::L => 16.0,
            Self::Xl => 20.0,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Shape {
    #[default]
    Round,
    Square,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum Style {
    Elevated,
    #[default]
    Filled,
    Tonal,
    Outlined,
    Text,
    /// Icon buttons only: no container.
    Standard,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub enum IconWidth {
    Narrow,
    #[default]
    Default,
    Wide,
}

/// Container, content and border colours of a style in a toggle state.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub container: Color32,
    pub content: Color32,
    pub border: Color32,
}

impl Style {
    /// `toggle`: None for a plain button, Some(selected) for a toggle.
    pub fn colors(self, s: &ColorScheme, toggle: Option<bool>) -> Colors {
        let c = |container, content| Colors {
            container,
            content,
            border: Color32::TRANSPARENT,
        };
        match (self, toggle) {
            (Self::Elevated, Some(true)) => c(s.primary, s.on_primary),
            (Self::Elevated, _) => c(s.surface_container_low, s.primary),
            (Self::Filled, Some(false)) => c(s.surface_container, s.on_surface_variant),
            (Self::Filled, _) => c(s.primary, s.on_primary),
            (Self::Tonal, Some(true)) => c(s.secondary, s.on_secondary),
            (Self::Tonal, _) => c(s.secondary_container, s.on_secondary_container),
            (Self::Outlined, Some(true)) => c(s.inverse_surface, s.inverse_on_surface),
            (Self::Outlined, _) => Colors {
                container: Color32::TRANSPARENT,
                content: s.on_surface_variant,
                border: s.outline_variant,
            },
            (Self::Text, _) => c(Color32::TRANSPARENT, s.primary),
            (Self::Standard, Some(true)) => c(Color32::TRANSPARENT, s.primary),
            (Self::Standard, _) => c(Color32::TRANSPARENT, s.on_surface_variant),
        }
    }

    fn rest_elevation(self) -> Elevation {
        if self == Self::Elevated {
            Elevation::Level1
        } else {
            Elevation::Level0
        }
    }
}

/// Everything the shared painter needs for one frame of a button.
pub(crate) struct Visual<'a> {
    pub id: Id,
    pub rect: Rect,
    pub response: &'a Response,
    pub style: Style,
    pub size: Size,
    pub enabled: bool,
    /// Corner radii at rest (already resolved from shape/toggle/group).
    pub rest: Radii,
    /// Radii while pressed.
    pub pressed: Radii,
    pub toggle: Option<bool>,
    /// Overrides the style's container colour (e.g. vibrant toolbar items).
    pub colors: Option<Colors>,
}

/// Paints the container, state layer and focus ring; returns the content colour.
pub(crate) fn paint_container(ui: &Ui, v: &Visual<'_>) -> Color32 {
    let theme = Theme::get(ui.ctx());
    let motion = theme.motion;
    let s = &theme.scheme;
    let ctx = ui.ctx();
    let r = v.response;
    let pressed = v.enabled && r.is_pointer_button_down_on();
    let hovered = v.enabled && r.hovered();
    let focused = v.enabled && r.has_focus() && ctx.memory(|m| m.focused() == Some(r.id));

    let mut colors = v.colors.unwrap_or_else(|| v.style.colors(s, v.toggle));
    if !v.enabled {
        let has_container = colors.container.a() > 0;
        colors.container = if has_container {
            s.on_surface.gamma_multiply(state::DISABLED_CONTAINER)
        } else {
            Color32::TRANSPARENT
        };
        colors.content = s.on_surface.gamma_multiply(state::DISABLED_CONTENT);
        if colors.border.a() > 0 {
            colors.border = s.on_surface.gamma_multiply(state::DISABLED_CONTAINER);
        }
    }

    let container = anim::color(ctx, v.id.with("bg"), colors.container, motion.fast_effects);
    let content = anim::color(ctx, v.id.with("fg"), colors.content, motion.fast_effects);
    let border = anim::color(ctx, v.id.with("bd"), colors.border, motion.fast_effects);

    let morph = anim::fraction(
        ctx,
        v.id.with("press"),
        if pressed { 1.0 } else { 0.0 },
        motion.fast_spatial,
    );
    // Toggle shape changes ride the same spring through `rest`.
    // Resolve "full" (infinite) radii to the rect first: springs need
    // finite targets.
    let rest_target = v.rest.clamped(v.rect);
    let pressed_target = v.pressed.clamped(v.rect);
    let rest = Radii(
        [0, 1, 2, 3]
            .map(|i| anim::f32(ctx, v.id.with(("r", i)), rest_target.0[i], motion.fast_spatial)),
    );
    let radii = rest.lerp(pressed_target, morph.clamp(0.0, 1.2)).clamped(v.rect);

    let layer = if pressed {
        state::PRESSED
    } else if focused {
        state::FOCUS
    } else if hovered {
        state::HOVER
    } else {
        0.0
    };
    let layer = anim::fraction(ctx, v.id.with("layer"), layer, motion.fast_effects);

    let painter = ui.painter();
    let mut elevation = if v.enabled {
        v.style.rest_elevation()
    } else {
        Elevation::Level0
    };
    if hovered && elevation == Elevation::Level1 {
        elevation = Elevation::Level2;
    }
    paint::shadow(painter, v.rect, radii, elevation);
    let stroke = if border.a() > 0 {
        Stroke::new(v.size.outline(), border)
    } else {
        Stroke::NONE
    };
    paint::container(painter, v.rect, radii, container, stroke);
    paint::state_layer(painter, v.rect, radii, content, layer);
    if focused {
        paint::focus_ring(painter, v.rect, radii, s.secondary);
    }
    content
}

/// Rest radii for a shape, flipped when a toggle is selected.
pub(crate) fn rest_radius(size: Size, shape: Shape, toggle: Option<bool>) -> f32 {
    let round = matches!(
        (shape, toggle == Some(true)),
        (Shape::Round, false) | (Shape::Square, true)
    );
    if round {
        shape::FULL
    } else {
        size.square_radius()
    }
}

/// Grows the interactive area to the 48 dp minimum around a smaller visual.
pub(crate) fn hit_rect(visual: Rect) -> Rect {
    let min = crate::tokens::spacing::TARGET;
    let grow = vec2(
        ((min - visual.width()) * 0.5).max(0.0),
        ((min - visual.height()) * 0.5).max(0.0),
    );
    visual.expand2(grow)
}

/// The visuals laid out through [`hit_area`] / [`obstacle`]: last pass's and this pass's.
#[derive(Clone, Default)]
struct Visuals {
    pass: u64,
    prev: Vec<(LayerId, Id, Rect)>,
    cur: Vec<(LayerId, Id, Rect)>,
}

/// [`hit_rect`] that never overlaps a neighbour or steals its clicks.
///
/// Choice: expand small targets toward 48 dp only into available space,
/// clamping halfway to any neighbouring control in the same layer (using
/// controls already laid out this pass plus remaining controls from the
/// previous pass). Two adjacent small buttons split any gap between them and
/// never extend over each other's visual rect, regardless of layout order.
pub(crate) fn hit_area(ui: &Ui, id: Id, visual: Rect) -> Rect {
    record_visual(ui, id, visual, true)
}

/// Records a non-expanding control's visual rect so adjacent small buttons do
/// not expand their 48 dp hit areas onto it.
pub(crate) fn obstacle(ui: &Ui, id: Id, visual: Rect) {
    let _ = record_visual(ui, id, visual, false);
}

fn record_visual(ui: &Ui, id: Id, visual: Rect, expand: bool) -> Rect {
    let ctx = ui.ctx();
    let layer = ui.layer_id();
    let pass = ctx.cumulative_pass_nr();
    let key = Id::new("md3e-hit-visuals").with(ctx.viewport_id());
    let full = if expand { hit_rect(visual) } else { visual };
    let (hit, needs_repaint) = ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_default::<Visuals>(key);
        if v.pass != pass {
            v.prev = std::mem::take(&mut v.cur);
            v.pass = pass;
        }
        let had_prev = expand && v.prev.iter().any(|(l, o, _)| *l == layer && *o == id);
        let hit = if full == visual {
            full
        } else {
            let cur_others = v
                .cur
                .iter()
                .filter(|(l, o, _)| *l == layer && *o != id)
                .map(|(_, _, r)| *r);
            let prev_others = v
                .prev
                .iter()
                .filter(|(l, o, _)| {
                    *l == layer
                        && *o != id
                        && !v.cur.iter().any(|(cl, co, _)| *cl == layer && *co == *o)
                })
                .map(|(_, _, r)| *r);
            clamp_hit(visual, full, cur_others.chain(prev_others))
        };
        v.cur.push((layer, id, visual));
        (hit, expand && !had_prev && full != visual)
    });
    if needs_repaint {
        // One pass so any earlier sibling sees this rect in `prev` before pointer hits land.
        ctx.request_repaint();
    }
    hit
}

/// Cuts `hit` (grown around `visual`) back to halfway between `visual` and
/// each of `others` that lies beside it.
fn clamp_hit(visual: Rect, mut hit: Rect, others: impl Iterator<Item = Rect>) -> Rect {
    for o in others {
        // Not in the way, or overlapping the visual itself (a row, a background).
        if !o.intersects(hit) || visual.intersect(o).is_positive() {
            continue;
        }
        let gaps = [
            visual.min.x - o.max.x,
            o.min.x - visual.max.x,
            visual.min.y - o.max.y,
            o.min.y - visual.max.y,
        ];
        let mut side = 0;
        for (i, g) in gaps.iter().enumerate() {
            if *g > gaps[side] {
                side = i;
            }
        }
        let half = gaps[side].max(0.0) * 0.5;
        match side {
            0 => hit.min.x = hit.min.x.max(visual.min.x - half),
            1 => hit.max.x = hit.max.x.min(visual.max.x + half),
            2 => hit.min.y = hit.min.y.max(visual.min.y - half),
            _ => hit.max.y = hit.max.y.min(visual.max.y + half),
        }
    }
    hit
}

/// The response of a control drawn in `visual`: [`hit_area`] around it and
/// [`press`]'s senses, with the pointing hand while it is enabled.
pub(crate) fn interact(ui: &Ui, visual: Rect, id: Id, enabled: bool) -> Response {
    press(ui, hit_area(ui, id, visual), id, enabled, true)
}

#[derive(Clone, Default)]
struct Armed {
    pass: u64,
    id: Option<Id>,
}

/// The senses of a pressable control over `hit`.
///
/// Enabled, a press released over it is a click even when egui would drop
/// it: held past egui's 0.8 s click limit or moved past its 6 pt (a slow
/// frame, a shaky hand), as a browser still clicks a button pressed and
/// released on it. `hand` shows the pointing hand over it.
///
/// Disabled, uses [`Sense::hover()`] so it never reports clicks, never takes
/// focus or pressed state, and still reports hover so tooltips show.
pub(crate) fn press(ui: &Ui, hit: Rect, id: Id, enabled: bool, hand: bool) -> Response {
    use egui::response::Flags;
    if !enabled {
        return ui.interact(hit, id, Sense::hover());
    }
    let ctx = ui.ctx();
    let pass = ctx.cumulative_pass_nr();
    let (primary_down, primary_pressed, primary_released, press_origin) = ctx.input(|i| {
        (
            i.pointer.button_down(PointerButton::Primary),
            i.pointer.button_pressed(PointerButton::Primary),
            i.pointer.button_released(PointerButton::Primary),
            i.pointer.press_origin(),
        )
    });
    let mut r = ui.interact(hit, id, Sense::click_and_drag());
    let already_clicked = r.clicked();
    let drag_stopped = r.drag_stopped_by(PointerButton::Primary);
    let hovered = r.hovered();
    let contains = r.contains_pointer();
    let down_on = r.is_pointer_button_down_on();
    let same_frame = primary_pressed && press_origin.is_some_and(|p| point_over(&r, p));
    let key = Id::new("md3e-press-armed").with(ctx.viewport_id());
    let fake_click = ctx.data_mut(|d| {
        let armed = d.get_temp_mut_or_default::<Armed>(key);
        if armed.pass != pass {
            armed.pass = pass;
            if primary_pressed || (!primary_down && !primary_released) {
                armed.id = None;
            }
        }
        let was_armed = armed.id == Some(id);
        let fire = !already_clicked
            && primary_released
            && (drag_stopped || was_armed || same_frame)
            && hovered
            && contains;
        if down_on && primary_down {
            armed.id = Some(id);
        } else if was_armed && !primary_down {
            armed.id = None;
        }
        fire
    });
    if fake_click {
        r.flags.insert(Flags::FAKE_PRIMARY_CLICKED);
    }
    if hand && hovered {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

fn point_over(r: &Response, global_pos: egui::Pos2) -> bool {
    let pos = r
        .ctx
        .layer_transform_from_global(r.layer_id)
        .map_or(global_pos, |t| t * global_pos);
    r.interact_rect.contains(pos)
}

/// A labelled button with an optional leading icon.
#[must_use = "call .ui(ui) or ui.add(button)"]
pub struct Button {
    label: String,
    icon: Option<Icon>,
    size: Size,
    style: Style,
    shape: Shape,
    toggle: Option<bool>,
    enabled: bool,
    min_width: f32,
    /// Extra width (or less, if negative) from a button group.
    width_delta: f32,
    radii: Option<Radii>,
    pressed_radii: Option<Radii>,
    id_salt: Option<Id>,
    emphasized: bool,
    /// Metrics between the sizes: height, side padding, icon, label.
    metrics: Option<(f32, f32, f32, crate::TypeStyle)>,
}

impl Button {
    pub fn new(label: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            icon: None,
            size: Size::S,
            style: Style::Filled,
            shape: Shape::Round,
            toggle: None,
            enabled: true,
            min_width: 0.0,
            width_delta: 0.0,
            radii: None,
            pressed_radii: None,
            id_salt: None,
            emphasized: false,
            metrics: None,
        }
    }

    /// Its own metrics, for a button between two sizes (a 72 dp call to
    /// action): height, side padding, icon size and the label's style.
    /// Corners and gaps still come from [`Self::size`].
    pub fn metrics(mut self, height: f32, padding: f32, icon: f32, label: crate::TypeStyle) -> Self {
        self.metrics = Some((height, padding, icon, label));
        self
    }

    fn padding(&self) -> f32 {
        self.metrics.map_or(self.size.side_padding(), |m| m.1)
    }

    fn icon_side(&self) -> f32 {
        self.metrics.map_or(self.size.button_icon(), |m| m.2)
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    pub fn shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    /// Makes this a toggle button in the given state (text buttons cannot toggle).
    pub fn selected(mut self, selected: bool) -> Self {
        self.toggle = Some(selected);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn min_width(mut self, w: f32) -> Self {
        self.min_width = w;
        self
    }

    pub fn emphasized(mut self, emphasized: bool) -> Self {
        self.emphasized = emphasized;
        self
    }

    pub fn id_salt(mut self, salt: impl egui::AsId) -> Self {
        self.id_salt = Some(Id::new(salt));
        self
    }

    pub(crate) fn width_delta(mut self, d: f32) -> Self {
        self.width_delta = d;
        self
    }

    pub(crate) fn radii(mut self, rest: Radii, pressed: Radii) -> Self {
        self.radii = Some(rest);
        self.pressed_radii = Some(pressed);
        self
    }

    fn job(&self, color: Color32) -> LayoutJob {
        let role = self.size.label();
        let style = match self.metrics {
            Some(m) => m.3,
            None if self.emphasized => role.emphasized(),
            None => role.style(),
        };
        style.job(self.label.clone(), color)
    }

    /// Natural width without group adjustments (to lay a row out before
    /// drawing it).
    pub fn natural_width(&self, ui: &Ui) -> f32 {
        let galley = ui.painter().layout_job(self.job(Color32::WHITE));
        let mut w = galley.size().x + 2.0 * self.padding();
        if self.icon.is_some() {
            w += self.icon_side() + self.size.gap();
        }
        w.max(self.min_width).max(self.height())
    }
}

impl Widget for Button {
    fn ui(self, ui: &mut Ui) -> Response {
        let natural = self.natural_width(ui);
        let size = vec2(natural + self.width_delta, self.height());
        // The id before the allocation: afterwards `next_auto_id` is the
        // next widget's, whose rect would replace this button's hit area.
        let id = self
            .id_salt
            .map_or_else(|| ui.next_auto_id(), |s| ui.id().with(s));
        let (visual, _) = ui.allocate_exact_size(size, Sense::hover());
        let response = interact(ui, visual, id, self.enabled);

        if ui.is_rect_visible(visual) {
            let rest = self.radii.unwrap_or_else(|| {
                Radii::all(rest_radius(self.size, self.shape, self.toggle))
            });
            let pressed = self
                .pressed_radii
                .unwrap_or_else(|| Radii::all(self.size.pressed_radius()));
            let content = paint_container(
                ui,
                &Visual {
                    id,
                    rect: visual,
                    response: &response,
                    style: self.style,
                    size: self.size,
                    enabled: self.enabled,
                    rest,
                    pressed,
                    toggle: self.toggle,
                    colors: None,
                },
            );
            let galley = ui.painter().layout_job(self.job(content));
            let icon_w = if self.icon.is_some() {
                self.icon_side() + self.size.gap()
            } else {
                0.0
            };
            let total = icon_w + galley.size().x;
            let mut x = visual.center().x - total * 0.5;
            if let Some(icon) = self.icon {
                let s = self.icon_side();
                let r = Rect::from_min_size(egui::pos2(x, visual.center().y - s * 0.5), Vec2::splat(s));
                icon.widget(self.toggle == Some(true), content, s)
                    .paint_at(ui, r);
                x += icon_w;
            }
            let pos = egui::pos2(x, visual.center().y - galley.size().y * 0.5);
            ui.painter().galley(pos, galley, content);
        }
        let label = self.label;
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                self.enabled,
                self.toggle == Some(true),
                &label,
            )
        });
        response
    }
}

/// An icon-only button.
#[must_use = "call .ui(ui) or ui.add(button)"]
pub struct IconButton {
    icon: Icon,
    /// A different icon for the selected state (e.g. play → pause).
    selected_icon: Option<Icon>,
    size: Size,
    style: Style,
    shape: Shape,
    width: IconWidth,
    toggle: Option<bool>,
    enabled: bool,
    tooltip: Option<String>,
    width_delta: f32,
    radii: Option<Radii>,
    pressed_radii: Option<Radii>,
    colors: Option<Colors>,
    id_salt: Option<Id>,
    filled_icon: bool,
    glyph: Option<Glyph>,
}

/// Paints a button's content in place of an icon: the icon's square and
/// the content colour.
pub type Glyph = fn(&egui::Painter, Rect, Color32);

impl IconButton {
    pub fn new(icon: Icon) -> Self {
        Self {
            icon,
            selected_icon: None,
            size: Size::S,
            style: Style::Standard,
            shape: Shape::Round,
            width: IconWidth::Default,
            toggle: None,
            enabled: true,
            tooltip: None,
            width_delta: 0.0,
            radii: None,
            pressed_radii: None,
            colors: None,
            id_salt: None,
            filled_icon: false,
            glyph: None,
        }
    }

    pub fn size(mut self, size: Size) -> Self {
        self.size = size;
        self
    }

    pub fn style(mut self, style: Style) -> Self {
        self.style = style;
        self
    }

    /// Drawn content instead of the icon (the icon still names the
    /// button for screen readers when there is no tooltip).
    pub fn glyph(mut self, glyph: Glyph) -> Self {
        self.glyph = Some(glyph);
        self
    }

    pub fn shape(mut self, shape: Shape) -> Self {
        self.shape = shape;
        self
    }

    pub fn width(mut self, width: IconWidth) -> Self {
        self.width = width;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.toggle = Some(selected);
        self
    }

    pub fn selected_icon(mut self, icon: Icon) -> Self {
        self.selected_icon = Some(icon);
        self
    }

    /// Draw the filled form of the icon even when not selected.
    pub fn filled_icon(mut self, filled: bool) -> Self {
        self.filled_icon = filled;
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn tooltip(mut self, text: impl Into<String>) -> Self {
        self.tooltip = Some(text.into());
        self
    }

    pub fn colors(mut self, colors: Colors) -> Self {
        self.colors = Some(colors);
        self
    }

    pub fn id_salt(mut self, salt: impl egui::AsId) -> Self {
        self.id_salt = Some(Id::new(salt));
        self
    }

    pub(crate) fn width_delta(mut self, d: f32) -> Self {
        self.width_delta = d;
        self
    }

    pub(crate) fn radii(mut self, rest: Radii, pressed: Radii) -> Self {
        self.radii = Some(rest);
        self.pressed_radii = Some(pressed);
        self
    }

    pub(crate) fn natural_width(&self) -> f32 {
        let pad = match (self.size, self.width) {
            (Size::Xs, IconWidth::Narrow) => 4.0,
            (Size::Xs, IconWidth::Default) => 6.0,
            (Size::Xs, IconWidth::Wide) => 10.0,
            (Size::S, IconWidth::Narrow) => 4.0,
            (Size::S, IconWidth::Default) => 8.0,
            (Size::S, IconWidth::Wide) => 14.0,
            (Size::M, IconWidth::Narrow) => 12.0,
            (Size::M, IconWidth::Default) => 16.0,
            (Size::M, IconWidth::Wide) => 24.0,
            (Size::L, IconWidth::Narrow) => 16.0,
            (Size::L, IconWidth::Default) => 32.0,
            (Size::L, IconWidth::Wide) => 48.0,
            (Size::Xl, IconWidth::Narrow) => 32.0,
            (Size::Xl, IconWidth::Default) => 48.0,
            (Size::Xl, IconWidth::Wide) => 72.0,
        };
        let w = self.size.icon_button_icon() + 2.0 * pad;
        if self.width == IconWidth::Default {
            w.max(self.size.height())
        } else {
            w
        }
    }
}

impl Widget for IconButton {
    fn ui(self, ui: &mut Ui) -> Response {
        let size = vec2(self.natural_width() + self.width_delta, self.size.height());
        // The id before the allocation: afterwards `next_auto_id` is the
        // next widget's, whose rect would replace this button's hit area.
        let id = self
            .id_salt
            .map_or_else(|| ui.next_auto_id(), |s| ui.id().with(s));
        let (visual, _) = ui.allocate_exact_size(size, Sense::hover());
        let mut response = interact(ui, visual, id, self.enabled);

        if ui.is_rect_visible(visual) {
            let rest = self.radii.unwrap_or_else(|| {
                Radii::all(rest_radius(self.size, self.shape, self.toggle))
            });
            let pressed = self
                .pressed_radii
                .unwrap_or_else(|| Radii::all(self.size.pressed_radius()));
            let content = paint_container(
                ui,
                &Visual {
                    id,
                    rect: visual,
                    response: &response,
                    style: self.style,
                    size: self.size,
                    enabled: self.enabled,
                    rest,
                    pressed,
                    toggle: self.toggle,
                    colors: self.colors,
                },
            );
            let selected = self.toggle == Some(true);
            let icon = match (selected, self.selected_icon) {
                (true, Some(i)) => i,
                _ => self.icon,
            };
            let s = self.size.icon_button_icon();
            let r = Rect::from_center_size(visual.center(), Vec2::splat(s));
            match self.glyph {
                Some(glyph) => glyph(ui.painter(), r, content),
                None => icon.widget(selected || self.filled_icon, content, s).paint_at(ui, r),
            }
        }
        if let Some(tip) = &self.tooltip {
            // The kit's tooltip: on a disabled button too.
            response = super::tooltip::tooltip(response, tip, None);
        }
        let label = self.tooltip.clone().unwrap_or_else(|| self.icon.name().to_owned());
        response.widget_info(|| {
            egui::WidgetInfo::selected(
                egui::WidgetType::Button,
                self.enabled,
                self.toggle == Some(true),
                &label,
            )
        });
        response
    }
}

impl Button {
    pub(crate) fn height(&self) -> f32 {
        self.metrics.map_or(self.size.height(), |m| m.0)
    }
}

impl IconButton {
    pub(crate) fn height(&self) -> f32 {
        self.size.height()
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, CursorIcon, Event, Modifiers, PointerButton, Pos2, Rect, pos2, vec2};

    use super::*;
    use crate::components::{Checkbox, FilterChip, ListItem, Menu, MenuItem, Switch};

    fn ctx() -> Context {
        let ctx = Context::default();
        let mut fonts = egui::FontDefinitions::default();
        crate::typography::install_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        crate::icons::install(&ctx);
        Theme::default().install(&ctx);
        ctx
    }

    fn run_frame(
        ctx: &Context,
        time: f64,
        events: Vec<Event>,
        mut f: impl FnMut(&mut Ui),
    ) -> CursorIcon {
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(800.0, 600.0))),
            time: Some(time),
            events,
            ..Default::default()
        };
        let mut out = ctx.run_ui(input, |ui| f(ui));
        out.textures_delta.clear();
        out.platform_output.cursor_icon
    }

    #[test]
    fn disabled_controls_ignore_clicks_and_show_no_pointing_hand() {
        let ctx = ctx();
        let mut on = false;
        let mut checked = false;

        let step = |t: f64, events: Vec<Event>, on: &mut bool, checked: &mut bool| {
            let mut rects = [Rect::NOTHING; 5];
            let mut clicked = false;
            let cursor = run_frame(&ctx, t, events, |ui| {
                let b = ui.add(Button::new("Save").enabled(false).id_salt("b"));
                let i = ui.add(IconButton::new(Icon::Add).enabled(false).id_salt("i"));
                let s = ui.add(Switch::new(on).enabled(false).id_salt("s"));
                let c = ui.add(Checkbox::new(checked).enabled(false).id_salt("c"));
                let ch = ui.add(FilterChip::new("Chip", false).enabled(false).id_salt("ch"));
                rects = [b.rect, i.rect, s.rect, c.rect, ch.rect];
                clicked = b.clicked() || i.clicked() || s.clicked() || c.clicked() || ch.clicked();
            });
            (rects, clicked, cursor)
        };

        step(0.0, Vec::new(), &mut on, &mut checked);
        let (rects, _, _) = step(0.05, Vec::new(), &mut on, &mut checked);
        let mut t = 0.1;
        for r in rects {
            let at = r.center();
            let (_, cl, cur) = step(t, vec![Event::PointerMoved(at)], &mut on, &mut checked);
            assert!(!cl && cur != CursorIcon::PointingHand);
            t += 0.05;
            let (_, cl, cur) = step(
                t,
                vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }],
                &mut on,
                &mut checked,
            );
            assert!(!cl && cur != CursorIcon::PointingHand);
            t += 0.05;
            let (_, cl, cur) = step(
                t,
                vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }],
                &mut on,
                &mut checked,
            );
            assert!(!cl && cur != CursorIcon::PointingHand);
            t += 0.05;
        }
        assert!(!on && !checked);
    }

    #[test]
    fn enabled_controls_show_pointing_hand_on_hover() {
        let ctx = ctx();
        let mut on = false;
        let mut checked = false;
        let mut menu_open = true;

        let step = |t: f64, events: Vec<Event>, on: &mut bool, checked: &mut bool, menu_open: &mut bool| {
            let mut rects = [Rect::NOTHING; 6];
            let mut menu_rows = Vec::new();
            let cursor = run_frame(&ctx, t, events, |ui| {
                rects[0] = ui.add(Button::new("Save").id_salt("b")).rect;
                rects[1] = ui.add(IconButton::new(Icon::Add).id_salt("i")).rect;
                rects[2] = ui.add(Switch::new(on).id_salt("s")).rect;
                rects[3] = ui.add(Checkbox::new(checked).id_salt("c")).rect;
                rects[4] = ui.add(FilterChip::new("Chip", false).id_salt("ch")).rect;
                rects[5] = ListItem::new("Row").id_salt("li").show(ui).rect;
                let anchor = Rect::from_min_size(pos2(300.0, 200.0), vec2(40.0, 40.0));
                Menu::new("m").item(MenuItem::new("Pick")).popup(ui.ctx(), anchor, menu_open);
                menu_rows = Menu::row_rects(ui.ctx(), "m").unwrap_or_default();
            });
            (rects, menu_rows, cursor)
        };

        let mut menu_rows = Vec::new();
        for k in 0..20 {
            (_, menu_rows, _) = step(k as f64 * 0.05, Vec::new(), &mut on, &mut checked, &mut menu_open);
        }
        let (_, _, cur) = step(1.1, vec![Event::PointerMoved(menu_rows[0].center())], &mut on, &mut checked, &mut menu_open);
        assert_eq!(cur, CursorIcon::PointingHand);
        menu_open = false;
        let mut rects = [Rect::NOTHING; 6];
        for k in 0..20 {
            (rects, _, _) = step(1.2 + k as f64 * 0.05, Vec::new(), &mut on, &mut checked, &mut menu_open);
        }
        for (idx, r) in rects.into_iter().enumerate() {
            let (_, _, cursor) = step(2.5 + idx as f64 * 0.05, vec![Event::PointerMoved(r.center())], &mut on, &mut checked, &mut menu_open);
            assert_eq!(cursor, CursorIcon::PointingHand, "control {idx} missed PointingHand");
        }
    }

    #[test]
    fn adjacent_small_buttons_do_not_steal_visual_clicks() {
        let ctx = ctx();
        let mut t = 0.0;
        let mut run = |events: Vec<Event>| {
            t += 0.05;
            let mut r1 = Rect::NOTHING;
            let mut r2 = Rect::NOTHING;
            let mut c1 = false;
            let mut c2 = false;
            run_frame(&ctx, t, events, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 2.0;
                    let b1 = ui.add(IconButton::new(Icon::Remove).size(Size::Xs).id_salt("left"));
                    let b2 = ui.add(IconButton::new(Icon::Add).size(Size::Xs).id_salt("right"));
                    r1 = b1.rect;
                    r2 = b2.rect;
                    c1 = b1.clicked();
                    c2 = b2.clicked();
                });
            });
            (r1, r2, c1, c2)
        };
        run(Vec::new());
        let (r1, r2, _, _) = run(Vec::new());
        // Click near b1's right visual edge (which un-clamped b2 hit_rect would overlap).
        let on_b1 = pos2(r1.right() - 2.0, r1.center().y);
        run(vec![Event::PointerMoved(on_b1)]);
        run(vec![Event::PointerButton { pos: on_b1, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        let (_, _, c1, c2) = run(vec![Event::PointerButton { pos: on_b1, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        assert_eq!((c1, c2), (true, false));
        // Click near b2's left visual edge.
        let on_b2 = pos2(r2.left() + 2.0, r2.center().y);
        run(vec![Event::PointerMoved(on_b2)]);
        run(vec![Event::PointerButton { pos: on_b2, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        let (_, _, c1, c2) = run(vec![Event::PointerButton { pos: on_b2, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        assert_eq!((c1, c2), (false, true));
    }

    #[test]
    fn slow_and_laggy_clicks_and_in_bounds_jitter_register() {
        let ctx = ctx();
        let run = |time: f64, events: Vec<Event>| {
            let mut rect = Rect::NOTHING;
            let mut clicked = false;
            run_frame(&ctx, time, events, |ui| {
                let b = ui.add(Button::new("Confirm action").min_width(120.0).id_salt("slow"));
                rect = b.rect;
                clicked = b.clicked();
            });
            (rect, clicked)
        };
        run(0.0, Vec::new());
        let (rect, _) = run(0.05, Vec::new());
        let p = |pos: Pos2, pressed: bool| Event::PointerButton {
            pos,
            button: PointerButton::Primary,
            pressed,
            modifiers: Modifiers::NONE,
        };
        // 1. Slow hold (> 0.8 s) with intermediate frame.
        let at = rect.center();
        run(0.1, vec![Event::PointerMoved(at)]);
        run(0.2, vec![p(at, true)]);
        run(1.3, Vec::new());
        assert!(run(1.4, vec![p(at, false)]).1, "slow hold should click on release");

        // 2. Single > 0.8 s frame stall (no intermediate frame between press and release).
        run(2.0, vec![p(at, true)]);
        assert!(run(3.2, vec![p(at, false)]).1, "single laggy frame should still click");

        // 3. > 6 pt jitter while staying over the button.
        let p1 = pos2(rect.left() + 10.0, rect.center().y);
        let p2 = pos2(rect.right() - 10.0, rect.center().y);
        run(4.0, vec![Event::PointerMoved(p1)]);
        run(4.05, vec![p(p1, true)]);
        run(4.1, vec![Event::PointerMoved(p2)]);
        assert!(run(4.15, vec![p(p2, false)]).1, "in-bounds jitter should still click");

        // 4. Drag outside and release outside: must NOT click.
        let outside = pos2(rect.right() + 50.0, rect.center().y);
        run(5.0, vec![Event::PointerMoved(at)]);
        run(5.05, vec![p(at, true)]);
        run(5.1, vec![Event::PointerMoved(outside)]);
        assert!(!run(5.15, vec![p(outside, false)]).1, "release outside button must not click");
    }
}
