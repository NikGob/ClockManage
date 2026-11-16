//! Buttons in the colours they are given, the way the web UI draws them: on a coloured timer card
//! the buttons take the card's own pair of colours, dialogs have a red "open" and press-and-hold
//! buttons. Pill-shaped, the corners square up and the button sinks a little while pressed.

use egui::{Color32, Id, Pos2, Rect, Response, Sense, Stroke, Ui, Vec2};
use nikgob_md3e::components::{anim, paint, Radii};
use nikgob_md3e::tokens::state;
use nikgob_md3e::{lerp_color, ColorScheme, Icon, Theme, TypeStyle};

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Filled,
    Tonal,
    Outlined,
    Text,
}

/// The web UI's button sizes: `.btn.xl` 72, `.btn.lg` 56, `.btn` 40.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Big {
    Xl,
    Lg,
    M,
}

impl Big {
    pub fn height(self) -> f32 {
        match self {
            Big::Xl => 72.0,
            Big::Lg => 56.0,
            Big::M => 40.0,
        }
    }

    fn pad(self, look: Look) -> f32 {
        match (look, self) {
            (Look::Text, _) => 12.0,
            (_, Big::Xl) => 36.0,
            (_, Big::Lg) => 28.0,
            (_, Big::M) => 24.0,
        }
    }

    fn icon(self) -> f32 {
        match self {
            Big::Xl => 28.0,
            Big::Lg => 24.0,
            Big::M => 20.0,
        }
    }

    fn text(self) -> TypeStyle {
        match self {
            Big::Xl => TypeStyle::new(20.0, 28.0, 600, 0.0),
            Big::Lg => TypeStyle::new(16.0, 24.0, 600, 0.1),
            Big::M => TypeStyle::new(14.0, 20.0, 600, 0.1),
        }
    }

    /// The corners while pressed.
    fn pressed(self) -> f32 {
        match self {
            Big::Xl => 24.0,
            Big::Lg => 16.0,
            Big::M => 12.0,
        }
    }
}

/// Container, content and outline.
#[derive(Clone, Copy, Debug)]
pub struct Colors {
    pub container: Color32,
    pub content: Color32,
    pub border: Color32,
}

/// The colours of a look: on the scheme, or on a coloured card (`card`: its background and text).
pub fn colors(look: Look, s: &ColorScheme, card: Option<(Color32, Color32)>) -> Colors {
    let c = |container, content, border| Colors { container, content, border };
    match (card, look) {
        (Some((bg, fg)), Look::Filled) => c(fg, bg, Color32::TRANSPARENT),
        (Some((bg, fg)), Look::Tonal) => c(lerp_color(bg, fg, 0.14), fg, Color32::TRANSPARENT),
        (Some((bg, fg)), Look::Outlined) => c(Color32::TRANSPARENT, fg, lerp_color(bg, fg, 0.45)),
        (Some((_, fg)), Look::Text) => c(Color32::TRANSPARENT, fg, Color32::TRANSPARENT),
        (None, Look::Filled) => c(s.primary, s.on_primary, Color32::TRANSPARENT),
        (None, Look::Tonal) => c(s.secondary_container, s.on_secondary_container, Color32::TRANSPARENT),
        (None, Look::Outlined) => c(Color32::TRANSPARENT, s.primary, s.outline_variant),
        (None, Look::Text) => c(Color32::TRANSPARENT, s.primary, Color32::TRANSPARENT),
    }
}

/// The red filled button of a dialog that opens the lock.
pub fn danger(s: &ColorScheme) -> Colors {
    Colors { container: s.error, content: s.on_error, border: Color32::TRANSPARENT }
}

/// One button to draw.
pub struct Spec<'a> {
    pub id: Id,
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub big: Big,
    pub look: Look,
    pub colors: Colors,
    pub enabled: bool,
    /// Press and hold: how far the fill went (0..1), drawn over the button.
    pub hold: Option<(f32, Color32)>,
    /// Extra scale (springing in, leaning away from a pressed neighbour) and opacity.
    pub scale: f32,
    pub alpha: f32,
    /// A sideways shake (a click that came too soon after the buttons changed).
    pub dx: f32,
}

impl<'a> Spec<'a> {
    pub fn new(id: Id, label: &'a str, big: Big, look: Look, colors: Colors) -> Self {
        Self { id, label, icon: None, big, look, colors, enabled: true, hold: None, scale: 1.0, alpha: 1.0, dx: 0.0 }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// The width a button takes.
pub fn width(ui: &Ui, label: &str, icon: bool, big: Big, look: Look) -> f32 {
    let g = ui.painter().layout_job(big.text().job(label.to_owned(), Color32::WHITE));
    let margin = if look == Look::Text { 4.0 } else { 8.0 };
    let w = g.size().x + 2.0 * big.pad(look) + if icon { big.icon() + 8.0 - margin } else { 0.0 };
    w.max(if look == Look::Text { 48.0 } else { 64.0 })
}

/// Draws the button in `rect` and senses clicks on it.
pub fn paint(ui: &mut Ui, rect: Rect, spec: Spec<'_>) -> Response {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let (s, motion) = (theme.scheme, theme.motion);
    let response = ui.interact(rect, spec.id, if spec.enabled { Sense::click() } else { Sense::hover() });
    let (enabled, label) = (spec.enabled, spec.label.to_owned());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let pressed = spec.enabled && response.is_pointer_button_down_on();
    let hovered = spec.enabled && response.hovered();
    let mut col = spec.colors;
    if !spec.enabled {
        col.container = if col.container.a() > 0 { s.on_surface.gamma_multiply(state::DISABLED_CONTAINER) } else { Color32::TRANSPARENT };
        col.content = s.on_surface.gamma_multiply(state::DISABLED_CONTENT);
        if col.border.a() > 0 {
            col.border = s.on_surface.gamma_multiply(state::DISABLED_CONTAINER);
        }
    }
    let container = anim::color(&ctx, spec.id.with("bg"), col.container, motion.default_effects);
    let content = anim::color(&ctx, spec.id.with("fg"), col.content, motion.default_effects);
    let border = anim::color(&ctx, spec.id.with("bd"), col.border, motion.default_effects);
    let morph = anim::fraction(&ctx, spec.id.with("press"), if pressed { 1.0 } else { 0.0 }, motion.fast_spatial);
    let layer = anim::fraction(
        &ctx,
        spec.id.with("layer"),
        if pressed { state::PRESSED } else if hovered { state::HOVER } else { 0.0 },
        motion.fast_effects,
    );

    // Sinks to 94 % while pressed, the corners square up.
    let k = spec.scale * (1.0 - 0.06 * morph.clamp(0.0, 1.2));
    let r = Rect::from_center_size(rect.center() + Vec2::new(spec.dx, 0.0), rect.size() * k);
    let full = r.height() * 0.5;
    let radii = Radii::all(full + (spec.big.pressed() * k - full) * morph.clamp(0.0, 1.0));
    let a = spec.alpha.clamp(0.0, 1.0);
    let fade = |c: Color32| if a < 1.0 { c.gamma_multiply(a) } else { c };
    let painter = ui.painter();
    let stroke = if border.a() > 0 { Stroke::new(1.0, fade(border)) } else { Stroke::NONE };
    paint::container(painter, r, radii, fade(container), stroke);
    if let Some((f, color)) = spec.hold {
        if f > 0.0 {
            let clip = Rect::from_min_max(r.min, Pos2::new(r.left() + r.width() * f.clamp(0.0, 1.0), r.bottom()));
            paint::container(&painter.with_clip_rect(clip.intersect(painter.clip_rect())), r, radii, fade(color.gamma_multiply(0.22)), Stroke::NONE);
        }
    }
    paint::state_layer(painter, r, radii, fade(content), layer);

    // Icon and label, centred together.
    // The kit's one-line job keeps the text in the middle of its line box.
    let mut job = spec.big.text().job(spec.label.to_owned(), fade(content));
    if (k - 1.0).abs() > 1e-3 {
        job.first_row_min_height *= k;
        for s in &mut job.sections {
            s.format.font_id.size *= k;
            s.format.extra_letter_spacing *= k;
            s.format.line_height = s.format.line_height.map(|h| h * k);
        }
    }
    let galley = ui.painter().layout_job(job);
    // The web's `.btn .icon { margin-left: -8px }` (−4 on a text button) and 8 between: the
    // icon sits in the padding, the whole a little left of centre.
    // An icon alone (a round "⋯") sits right in the middle.
    let alone = spec.label.is_empty();
    let margin = if spec.look == Look::Text || alone { if alone { 0.0 } else { 4.0 } } else { 8.0 };
    let icon_w = spec.icon.map_or(0.0, |_| (spec.big.icon() + if alone { 0.0 } else { 8.0 }) * k);
    let total = icon_w + galley.size().x;
    let mut x = r.center().x - total * 0.5 - if spec.icon.is_some() { margin * 0.5 * k } else { 0.0 };
    if let Some(icon) = spec.icon {
        // The icon shrinks a little while pressed.
        let size = spec.big.icon() * k * (1.0 - 0.18 * morph.clamp(0.0, 1.0));
        let box_w = spec.big.icon() * k;
        let ir = Rect::from_center_size(Pos2::new(x + box_w * 0.5, r.center().y), Vec2::splat(size));
        icon.widget(true, fade(content), size).paint_at(ui, ir);
        x += icon_w;
    }
    ui.painter().galley(Pos2::new(x, r.center().y - galley.size().y * 0.5), galley, fade(content));
    response
}

/// A row of buttons at the right end (a dialog's actions); returns the index clicked. `grow`
/// puts the first button at the left end instead ("Вернуть 22:00 … Отмена Сохранить").
pub fn actions(ui: &mut Ui, items: Vec<Spec<'_>>, grow_first: bool) -> Option<usize> {
    let gap = 8.0;
    let widths: Vec<f32> = items.iter().map(|b| width(ui, b.label, b.icon.is_some(), b.big, b.look)).collect();
    let h = items.iter().map(|b| b.big.height()).fold(0.0, f32::max);
    let avail = ui.available_width();
    let (row, _) = ui.allocate_exact_size(Vec2::new(avail, h), Sense::hover());
    let mut clicked = None;
    let mut x = row.right();
    let n = items.len();
    let mut placed: Vec<(usize, Rect)> = vec![];
    for i in (0..n).rev() {
        let w = widths[i];
        let left = if grow_first && i == 0 { row.left() } else { x - w };
        placed.push((i, Rect::from_min_size(Pos2::new(left, row.center().y - items[i].big.height() * 0.5), Vec2::new(w, items[i].big.height()))));
        x = left - gap;
    }
    for (spec, (i, rect)) in items.into_iter().rev().zip(placed) {
        if paint(ui, rect, spec).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Press and hold for `secs` (a start at night, closing a block early): true once it filled. Let
/// go early, the fill runs back.
pub fn hold(ui: &mut Ui, rect: Rect, mut spec: Spec<'_>, secs: f32, fill: Color32) -> bool {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let key = spec.id.with("hold-since");
    let back = spec.id.with("hold-back");
    let since: Option<f64> = ctx.data(|d| d.get_temp(key));
    let motion = Theme::get(&ctx).motion;
    let k = match since {
        Some(t) => ((now - t) as f32 / secs.max(0.1)).clamp(0.0, 1.0),
        None => anim::fraction(&ctx, back, 0.0, motion.fast_effects),
    };
    spec.hold = Some((k, fill));
    let enabled = spec.enabled;
    let resp = paint(ui, rect, spec);
    let keys = resp.has_focus() && ctx.input(|i| i.key_down(egui::Key::Space) || i.key_down(egui::Key::Enter));
    let down = enabled && (resp.is_pointer_button_down_on() || keys);
    let mut done = false;
    match (down, since) {
        (true, None) => {
            ctx.data_mut(|d| d.insert_temp(key, now));
        }
        (true, Some(_)) if k >= 1.0 => {
            done = true;
            ctx.data_mut(|d| d.remove::<f64>(key));
            anim::snap_f32(&ctx, back, 0.0);
        }
        (false, Some(_)) => {
            ctx.data_mut(|d| d.remove::<f64>(key));
            anim::snap_f32(&ctx, back, k);
        }
        _ => {}
    }
    if down {
        ctx.request_repaint();
    }
    done
}
