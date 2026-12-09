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
    /// Give this button keyboard focus on this pass (only set once on open).
    pub focus: bool,
}

impl<'a> Spec<'a> {
    pub fn new(id: Id, label: &'a str, big: Big, look: Look, colors: Colors) -> Self {
        Self { id, label, icon: None, big, look, colors, enabled: true, hold: None, scale: 1.0, alpha: 1.0, dx: 0.0, focus: false }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }

    pub fn focus(mut self, focus: bool) -> Self {
        self.focus = focus;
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

/// The pointer is inside `r`'s hit rect right now (in `r`'s layer coordinates).
pub(crate) fn pointer_over(r: &Response) -> bool {
    let Some(pos) = r.ctx.input(|i| i.pointer.latest_pos()) else {
        return false;
    };
    let pos = r.ctx.layer_transform_from_global(r.layer_id).map_or(pos, |t| t * pos);
    r.interact_rect.contains(pos)
}

/// An interactive button/chip hit region that survives egui's 0.8 s click timeout and 6 pt
/// drag threshold (as HTML buttons do): a primary press released over the same rect clicks.
pub(crate) fn click_interact(ui: &mut Ui, rect: Rect, id: Id) -> Response {
    let mut r = ui.interact(rect, id, Sense::click_and_drag());
    if !r.clicked() && r.drag_stopped_by(egui::PointerButton::Primary) && pointer_over(&r) {
        r.flags.insert(egui::response::Flags::FAKE_PRIMARY_CLICKED);
    }
    if r.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
    }
    r
}

/// Draws the button in `rect` and senses clicks on it.
pub fn paint(ui: &mut Ui, rect: Rect, spec: Spec<'_>) -> Response {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let (s, motion) = (theme.scheme, theme.motion);
    // A click sense drops the press after 0.8 s (`max_click_duration`) or 6 pt drift. Both hold
    // buttons and plain presses use click_and_drag; plain presses fall back to release-over-rect.
    let response = if !spec.enabled {
        ui.interact(rect, spec.id, Sense::hover())
    } else if spec.hold.is_some() {
        let r = ui.interact(rect, spec.id, Sense::click_and_drag());
        if r.hovered() {
            ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        r
    } else {
        click_interact(ui, rect, spec.id)
    };
    if spec.enabled && spec.focus {
        response.request_focus();
    }
    let (enabled, label) = (spec.enabled, spec.label.to_owned());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, enabled, &label));
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let pressed = spec.enabled && response.is_pointer_button_down_on();
    let hovered = spec.enabled && response.hovered();
    let focused = spec.enabled && response.has_focus() && ctx.memory(|m| m.focused() == Some(response.id));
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
        if pressed { state::PRESSED } else if focused { state::FOCUS } else if hovered { state::HOVER } else { 0.0 },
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
    if focused {
        paint::focus_ring(painter, r, radii, fade(s.secondary));
    }

    // Icon and label, centred together.
    // The kit's one-line job keeps the text in the middle of its line box.
    // Scale the quads: a font size that moves every frame fills the atlas and the timer's
    // digits, which share it, come out overwritten.
    let job = spec.big.text().job(spec.label.to_owned(), fade(content));
    let laid = ui.painter().layout_job(job);
    let galley = if (k - 1.0).abs() > 1e-3 { nikgob_md3e::typography::scale_galley(&laid, k) } else { laid };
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
/// go early, the fill runs back. As the web's `holdButton`: the pointer pressed on it, or Space /
/// Enter pressed (not one already held) while it has the focus; letting go, leaving it or losing
/// the focus cancels. The fill follows the clock, so a slow frame doesn't slow the hold down.
pub fn hold(ui: &mut Ui, rect: Rect, mut spec: Spec<'_>, secs: f32, fill: Color32) -> bool {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let key = spec.id.with("hold-since");
    let back = spec.id.with("hold-back");
    // Filled, and the press that filled it not let go yet: it doesn't start over.
    let latch = spec.id.with("hold-done");
    let since: Option<f64> = ctx.data(|d| d.get_temp(key));
    let motion = Theme::get(&ctx).motion;
    let k = match since {
        Some(t) => ((now - t) as f32 / secs.max(0.1)).clamp(0.0, 1.0),
        None => anim::fraction(&ctx, back, 0.0, motion.fast_effects),
    };
    spec.hold = Some((k, fill));
    let enabled = spec.enabled;
    let resp = paint(ui, rect, spec);
    let focus = resp.has_focus();
    let (key_down, key_new) = ctx.input(|i| {
        let down = i.key_down(egui::Key::Space) || i.key_down(egui::Key::Enter);
        let fresh = i.events.iter().any(|e| {
            matches!(e, egui::Event::Key { key: egui::Key::Space | egui::Key::Enter, pressed: true, repeat: false, .. })
        });
        (down, fresh)
    });
    // Leaving the button cancels, the same as letting go. The drag id keeps the press
    // past the 0.8 s click timeout, which used to reset a 3 s hold every time.
    let pointer = resp.is_pointer_button_down_on() && resp.contains_pointer();
    let latched = ctx.data(|d| d.get_temp::<bool>(latch)).unwrap_or(false);
    if latched && !pointer && !(focus && key_down) {
        ctx.data_mut(|d| d.remove::<bool>(latch));
    }
    let down = enabled
        && !latched
        && match since {
            None => pointer || (focus && key_new),
            Some(_) => pointer || (focus && key_down),
        };
    let mut done = false;
    match (down, since) {
        (true, None) => {
            ctx.data_mut(|d| d.insert_temp(key, now));
        }
        (true, Some(t)) if now - t >= f64::from(secs.max(0.1)) => {
            done = true;
            ctx.data_mut(|d| {
                d.remove::<f64>(key);
                d.insert_temp(latch, true);
            });
            anim::snap_f32(&ctx, back, 0.0);
        }
        (false, Some(_)) => {
            ctx.data_mut(|d| {
                d.remove::<f64>(key);
                d.remove::<nikgob_md3e::Animated<f32>>(back);
            });
            // The fill runs back from where it got to.
            anim::fraction_starts_at(&ctx, back, k);
            ctx.request_repaint();
        }
        _ => {}
    }
    if down {
        ctx.request_repaint();
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Event, Key, Modifiers, PointerButton, RawInput};

    fn test_ctx() -> egui::Context {
        let ctx = egui::Context::default();
        let mut fonts = egui::FontDefinitions::default();
        nikgob_md3e::typography::install_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        ctx
    }

    /// Pointer stays down from the first frame until `release`.
    fn frame(ctx: &egui::Context, t: f64, down: bool, release: bool) -> bool {
        let pos = Pos2::new(140.0, 120.0);
        let mut events = vec![Event::PointerMoved(pos)];
        if down {
            events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Default::default() });
        }
        if release {
            events.push(Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Default::default() });
        }
        let mut done = false;
        let mut out = ctx.run_ui(
            RawInput {
                time: Some(t),
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))),
                events,
                ..Default::default()
            },
            |ui| {
                let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(160.0, 40.0));
                let spec = Spec::new(Id::new("hold-test"), "close", Big::M, Look::Tonal, colors(Look::Tonal, &ColorScheme::default(), None));
                done = hold(ui, rect, spec, 3.0, Color32::WHITE);
            },
        );
        out.textures_delta.clear();
        done
    }

    #[test]
    fn hold_survives_the_click_timeout() {
        let ctx = test_ctx();
        assert!(!frame(&ctx, -0.1, false, false));
        assert!(!frame(&ctx, 0.0, true, false));
        // egui forgets a click after 0.8 s. The fill must still be going, not reset.
        assert!(!frame(&ctx, 1.2, false, false));
        assert!(!frame(&ctx, 2.4, false, false));
        assert!(frame(&ctx, 3.0, false, false));
    }

    #[test]
    fn hold_released_early_requests_shrink_back_repaint() {
        let ctx = test_ctx();
        assert!(!frame(&ctx, -0.1, false, false));
        assert!(!frame(&ctx, 0.0, true, false));
        assert!(!frame(&ctx, 1.5, false, true));
        assert!(ctx.has_requested_repaint());
        let id = Id::new("hold-test");
        let back: f32 = anim::peek_f32(&ctx, id.with("hold-back")).unwrap_or(0.0);
        assert!(back > 0.4 && back < 0.6, "back={back}");
        assert!(!frame(&ctx, 3.5, false, false));
    }

    #[test]
    fn hold_finishes_once_per_press() {
        let ctx = test_ctx();
        assert!(!frame(&ctx, -0.1, false, false));
        assert!(!frame(&ctx, 0.0, true, false));
        assert!(frame(&ctx, 3.0, false, false));
        // Still held: it doesn't fill again.
        assert!(!frame(&ctx, 6.5, false, false));
        assert!(!frame(&ctx, 6.6, false, true));
    }

    #[test]
    fn hold_ignores_key_repeat_and_supports_one_shot_focus() {
        let ctx = test_ctx();
        let run = |t: f64, focus_once: bool, events: Vec<Event>| -> bool {
            let mut done = false;
            let mut out = ctx.run_ui(
                RawInput { time: Some(t), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), events, ..Default::default() },
                |ui| {
                    let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(160.0, 40.0));
                    let spec = Spec::new(Id::new("hold-key"), "close", Big::M, Look::Tonal, colors(Look::Tonal, &ColorScheme::default(), None)).focus(focus_once);
                    done = hold(ui, rect, spec, 2.0, Color32::WHITE);
                },
            );
            out.textures_delta.clear();
            done
        };
        let key = |pressed, repeat| Event::Key { key: Key::Space, physical_key: None, pressed, repeat, modifiers: Modifiers::NONE };
        assert!(!run(0.0, true, vec![]));
        assert!(ctx.memory(|m| m.has_focus(Id::new("hold-key"))));
        // A repeat event alone must not start a hold; a fresh press starts and completes it.
        assert!(!run(0.1, false, vec![key(true, true)]));
        assert!(!run(0.2, false, vec![key(true, false)]));
        assert!(!run(1.2, false, vec![key(true, true)]));
        assert!(run(2.2, false, vec![]));
        // Still holding Space with OS key repeats must not re-trigger.
        assert!(!run(4.5, false, vec![key(true, true)]));
    }

    /// A dialog scales in from 0.85 to 1.0 around the middle of the screen: pressing mid scale-in
    /// lands where the button is drawn and holds through to completion.
    #[test]
    fn hold_works_mid_scale_in_animation() {
        let ctx = test_ctx();
        let pivot = Pos2::new(200.0, 150.0);
        let xform = |scale: f32| {
            egui::emath::TSTransform::from_translation(pivot.to_vec2()) * egui::emath::TSTransform::from_scaling(scale) * egui::emath::TSTransform::from_translation(-pivot.to_vec2())
        };
        let rect = Rect::from_min_size(Pos2::new(240.0, 200.0), Vec2::new(120.0, 40.0));
        let run = |t_s: f64, scale: f32, events: Vec<Event>| -> bool {
            let mut done = false;
            let mut out = ctx.run_ui(
                RawInput { time: Some(t_s), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), events, ..Default::default() },
                |ui| {
                    let area = egui::Area::new(Id::new("hold-dialog")).order(egui::Order::Foreground).fixed_pos(Pos2::ZERO).show(ui.ctx(), |ui| {
                        let (_, _) = ui.allocate_exact_size(Vec2::new(400.0, 300.0), Sense::hover());
                        let spec = Spec::new(Id::new("hold-scaled"), "close", Big::M, Look::Tonal, colors(Look::Tonal, &ColorScheme::default(), None));
                        done = hold(ui, rect, spec, 1.5, Color32::WHITE);
                    });
                    ui.ctx().set_transform_layer(area.response.layer_id, xform(scale));
                },
            );
            out.textures_delta.clear();
            done
        };
        assert!(!run(0.0, 0.85, vec![]));
        let pos = xform(0.88) * rect.center();
        assert!(!run(0.03, 0.88, vec![Event::PointerMoved(pos)]));
        assert!(!run(0.05, 0.90, vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]));
        assert!(!run(0.15, 0.96, vec![]));
        assert!(!run(0.30, 1.00, vec![]));
        assert!(!run(1.00, 1.00, vec![]));
        assert!(run(1.56, 1.00, vec![]));
    }

    #[test]
    fn slow_click_over_button_still_clicks() {
        let ctx = test_ctx();
        let rect = Rect::from_min_size(Pos2::new(100.0, 100.0), Vec2::new(160.0, 40.0));
        let p0 = rect.center();
        let p1 = p0 + Vec2::new(12.0, 0.0);
        let run = |t: f64, events: Vec<Event>| -> bool {
            let mut clicked = false;
            let mut out = ctx.run_ui(
                RawInput { time: Some(t), screen_rect: Some(Rect::from_min_size(Pos2::ZERO, Vec2::new(400.0, 300.0))), events, ..Default::default() },
                |ui| {
                    let spec = Spec::new(Id::new("slow-click"), "skip", Big::M, Look::Tonal, colors(Look::Tonal, &ColorScheme::default(), None));
                    clicked = paint(ui, rect, spec).clicked();
                },
            );
            out.textures_delta.clear();
            clicked
        };
        assert!(!run(0.0, vec![Event::PointerMoved(p0)]));
        assert!(!run(0.1, vec![Event::PointerButton { pos: p0, button: PointerButton::Primary, pressed: true, modifiers: Default::default() }]));
        assert!(!run(1.2, vec![Event::PointerMoved(p1)]));
        assert!(run(1.3, vec![Event::PointerButton { pos: p1, button: PointerButton::Primary, pressed: false, modifiers: Default::default() }]));
    }
}
