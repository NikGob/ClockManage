//! Plain tooltip: `inverse-surface`, 4 dp corners, body-small text and an
//! optional keyboard shortcut. Replaces egui's `on_hover_text` styling.

use egui::{Color32, Frame, Label, Margin, Response, Stroke, TextWrapMode, Tooltip};

use crate::{Theme, TypeRole, tokens::shape};

/// Whether hints show on hover («Подсказки при наведении»), for every
/// tooltip of the app: plain ones and egui's `on_hover_text`.
pub fn set_enabled(ctx: &egui::Context, on: bool) {
    ctx.data_mut(|d| d.insert_temp(egui::Id::new("md3e-tooltips"), on));
    // egui's own tooltips wait this long; off, they never come. Checked
    // every frame: a new theme brings a fresh style.
    let delay = if on { egui::style::Interaction::default().tooltip_delay } else { f32::INFINITY };
    if ctx.global_style().interaction.tooltip_delay != delay {
        ctx.all_styles_mut(|s| s.interaction.tooltip_delay = delay);
    }
}

fn enabled(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(egui::Id::new("md3e-tooltips"))).unwrap_or(true)
}

/// Shows a plain tooltip when `response` is hovered. Returns the response so
/// calls chain: `tooltip(ui.add(button), "Next", Some("Ctrl+→"))`.
pub fn tooltip(response: Response, text: &str, shortcut: Option<&str>) -> Response {
    if !enabled(&response.ctx) || (text.is_empty() && shortcut.is_none()) {
        return response;
    }
    let s = Theme::get(&response.ctx).scheme;
    let frame = Frame {
        inner_margin: Margin::symmetric(8, 4),
        outer_margin: Margin::ZERO,
        corner_radius: egui::CornerRadius::same(shape::EXTRA_SMALL as u8),
        shadow: egui::epaint::Shadow::NONE,
        fill: s.inverse_surface,
        stroke: Stroke::NONE,
    };
    let style = TypeRole::BodySmall.style();
    let rich = |t: &str, c: Color32| -> egui::WidgetText { style.rich(t, c) };
    // `for_widget` + `should_show_tooltip` so disabled controls also show their tooltip.
    let mut tip = Tooltip::for_widget(&response);
    tip.popup = tip
        .popup
        .frame(frame)
        .open(Tooltip::should_show_tooltip(&response, true));
    tip.show(|ui| {
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.add(Label::new(rich(text, s.inverse_on_surface)).wrap_mode(TextWrapMode::Extend));
            if let Some(sc) = shortcut {
                ui.add(
                    Label::new(rich(sc, s.inverse_on_surface.gamma_multiply(0.7)))
                        .wrap_mode(TextWrapMode::Extend),
                );
            }
        });
    });
    response
}

/// `response.md3_tooltip("Next", Some("Ctrl+→"))`.
pub trait TooltipExt: Sized {
    fn md3_tooltip(self, text: &str, shortcut: Option<&str>) -> Self;
}

impl TooltipExt for Response {
    fn md3_tooltip(self, text: &str, shortcut: Option<&str>) -> Self {
        tooltip(self, text, shortcut)
    }
}

#[cfg(test)]
mod tests {
    use egui::{Context, Event, Id, Rect, Tooltip, pos2, vec2};

    use super::*;
    use crate::{Icon, Theme, components::{Button, IconButton}};

    #[test]
    fn disabled_widgets_show_tooltips_unless_globally_disabled() {
        let ctx = Context::default();
        let mut fonts = egui::FontDefinitions::default();
        crate::typography::install_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        crate::icons::install(&ctx);
        Theme::default().install(&ctx);

        let mut t = 0.0;
        let mut step = |events: Vec<Event>, dt: f64| {
            t += dt;
            let input = egui::RawInput {
                screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(500.0, 300.0))),
                time: Some(t),
                events,
                ..Default::default()
            };
            let mut r1 = Rect::NOTHING;
            let mut id1 = Id::NULL;
            let mut r2 = Rect::NOTHING;
            let mut id2 = Id::NULL;
            let mut out = ctx.run_ui(input, |ui| {
                let a = ui.add(IconButton::new(Icon::Add).enabled(false).tooltip("Disabled icon").id_salt("a"));
                r1 = a.rect;
                id1 = a.id;
                let b = ui.add_enabled(false, Button::new("Wait").id_salt("b")).md3_tooltip("Disabled btn", None);
                r2 = b.rect;
                id2 = b.id;
            });
            out.textures_delta.clear();
            (r1, id1, r2, id2)
        };

        let (r1, id1, r2, id2) = step(Vec::new(), 0.05);
        step(vec![Event::PointerMoved(r1.center())], 0.05);
        step(Vec::new(), 1.0);
        assert!(Tooltip::was_tooltip_open_last_frame(&ctx, id1), "disabled IconButton should open tooltip");

        step(vec![Event::PointerMoved(r2.center())], 0.05);
        step(Vec::new(), 1.0);
        assert!(Tooltip::was_tooltip_open_last_frame(&ctx, id2), "add_enabled(false) Button should open tooltip");

        set_enabled(&ctx, false);
        step(Vec::new(), 0.05);
        assert!(!Tooltip::was_tooltip_open_last_frame(&ctx, id2), "set_enabled(false) should hide tooltips");
    }
}
