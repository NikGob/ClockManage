//! The web UI's segmented buttons (`.segmented`), one for every screen and dialog: an outlined
//! pill cut into parts, the chosen part filled. A part with an icon keeps it; one without gets a
//! check that grows in when chosen. A window too narrow for one line gets less padding first,
//! then the parts in a grid of two columns.

use egui::{pos2, vec2, Color32, Frame, Id, Label, Margin, Rect, Response, Sense, Stroke, TextWrapMode, Ui};
use nikgob_md3e::components::{anim, paint, Radii};
use nikgob_md3e::{with_opacity, Icon, Theme, TypeRole};

const H: f32 = 40.0;
const R: f32 = H / 2.0;
const CHECK: f32 = 18.0;
const ICON: f32 = 20.0;
const GAP: f32 = 8.0;

/// One part: its label, an icon (shown always), a tooltip and whether it can be picked.
#[derive(Clone, Copy)]
pub struct Part<'a> {
    pub label: &'a str,
    pub icon: Option<Icon>,
    pub tip: Option<&'a str>,
    pub enabled: bool,
}

impl<'a> Part<'a> {
    pub fn new(label: &'a str) -> Self {
        Self { label, icon: None, tip: None, enabled: true }
    }

    pub fn icon(mut self, icon: Icon) -> Self {
        self.icon = Some(icon);
        self
    }

    pub fn tip(mut self, tip: Option<&'a str>) -> Self {
        self.tip = tip.filter(|t| !t.is_empty());
        self
    }

    pub fn enabled(mut self, enabled: bool) -> Self {
        self.enabled = enabled;
        self
    }
}

/// Draws the parts; `Some(i)` when an enabled part other than the chosen one was clicked (or
/// pressed with Enter / Space while focused).
pub fn segmented(ui: &mut Ui, id: Id, parts: &[Part<'_>], selected: usize) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let (s, motion) = (theme.scheme, theme.motion);
    let style = TypeRole::LabelLarge.emphasized();
    let n = parts.len();
    if n == 0 {
        return None;
    }
    // What stands before the label: the icon, or the check sliding in on the chosen part.
    let lead: Vec<f32> = parts
        .iter()
        .enumerate()
        .map(|(i, p)| match p.icon {
            Some(_) => ICON + GAP,
            None => anim::f32(&ctx, id.with(("check", i)), if i == selected { CHECK + GAP } else { 0.0 }, motion.fast_spatial).max(0.0),
        })
        .collect();
    let texts: Vec<f32> = parts.iter().map(|p| ui.painter().layout_job(style.job(p.label, Color32::PLACEHOLDER)).size().x).collect();
    let steady: f32 = parts
        .iter()
        .enumerate()
        .map(|(i, p)| {
            texts[i]
                + match p.icon {
                    Some(_) => ICON + GAP,
                    None if i == selected => CHECK + GAP,
                    None => 0.0,
                }
        })
        .sum();
    let avail = ui.available_width().max(1.0);
    // Narrow: less padding first, then two rows of equal parts.
    let pad = ((avail - steady) / (2.0 * n as f32)).clamp(10.0, 16.0);
    let one_row = steady + 2.0 * pad * n as f32 <= avail;
    let (cols, rows) = if one_row || n == 1 { (n, 1) } else { (n.div_ceil(2), 2) };
    let grid = rows > 1;
    let cell_w = avail / cols as f32;
    let widths: Vec<f32> = (0..n)
        .map(|i| {
            if grid {
                // The last part takes the rest of the second row instead of leaving a hole.
                if i + 1 == n { avail - cell_w * (i % cols) as f32 } else { cell_w }
            } else {
                2.0 * pad + lead[i] + texts[i]
            }
        })
        .collect();
    let total_w = if grid { avail } else { widths.iter().sum() };
    let (rect, _) = ui.allocate_exact_size(vec2(total_w, H * rows as f32), Sense::hover());
    let mut picked = None;
    let mut x = rect.left();
    for (i, p) in parts.iter().enumerate() {
        let (col, row) = (i % cols, i / cols);
        if col == 0 {
            x = rect.left();
        }
        let r = Rect::from_min_size(pos2(x, rect.top() + H * row as f32), vec2(widths[i], H));
        x += widths[i];
        let sel = i == selected;
        let resp = ui.interact(r, id.with(("part", i)), if p.enabled { Sense::click() } else { Sense::hover() });
        let resp = if p.enabled { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        let fill = anim::color(&ctx, id.with(("fill", i)), if sel { s.secondary_container } else { Color32::TRANSPARENT }, motion.fast_effects);
        let fg = if !p.enabled {
            with_opacity(s.on_surface, 0.38)
        } else {
            anim::color(&ctx, id.with(("fg", i)), if sel { s.on_secondary_container } else { s.on_surface }, motion.fast_effects)
        };
        // The outer corners of the whole shape are round, the inner ones square.
        let (first_col, last_col) = (col == 0, col + 1 == cols || i + 1 == n);
        let (top, bottom) = (row == 0, row + 1 == rows);
        let corner = |a: bool, b: bool| if a && b { R } else { 0.0 };
        let radii = Radii([corner(first_col, top), corner(last_col, top), corner(last_col, bottom), corner(first_col, bottom)]);
        let painter = ui.painter().clone();
        paint::container(&painter, r, radii, fill, Stroke::NONE);
        let layer = if !p.enabled {
            0.0
        } else if resp.is_pointer_button_down_on() {
            0.10
        } else if resp.hovered() {
            0.08
        } else {
            0.0
        };
        let layer = anim::fraction(&ctx, id.with(("layer", i)), layer, motion.fast_effects);
        paint::state_layer(&painter, r, radii, fg, layer);
        let room = (r.width() - 2.0 * pad - lead[i]).max(1.0);
        let mut job = style.job(p.label, Color32::PLACEHOLDER);
        job.wrap = egui::text::TextWrapping::truncate_at_width(room);
        let g = ui.painter().layout_job(job);
        // In a grid the lead and the label stand in the middle of the cell.
        let left = if grid { r.center().x - (lead[i] + g.size().x) / 2.0 } else { r.left() + pad };
        match p.icon {
            Some(icon) => icon.widget(false, fg, ICON).paint_at(ui, Rect::from_center_size(pos2(left + ICON / 2.0, r.center().y), vec2(ICON, ICON))),
            None => {
                let k = (lead[i] / (CHECK + GAP)).clamp(0.0, 1.2);
                if k > 0.02 {
                    let c = pos2(left + CHECK / 2.0, r.center().y);
                    Icon::Check.widget(false, fg, CHECK).paint_at(ui, Rect::from_center_size(c, egui::Vec2::splat(CHECK * k)));
                }
            }
        }
        painter.galley(pos2(left + lead[i], r.center().y - g.size().y / 2.0), g, fg);
        if col > 0 {
            painter.vline(r.left(), r.y_range(), Stroke::new(1.0, s.outline));
        }
        if row > 0 {
            painter.hline(r.x_range(), r.top(), Stroke::new(1.0, s.outline));
        }
        if resp.has_focus() {
            paint::focus_ring(&painter, r, radii, s.secondary);
        }
        resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::SelectableLabel, p.enabled, sel, p.label));
        if let Some(t) = p.tip {
            tip(&resp, t);
        }
        if p.enabled && resp.clicked() && !sel {
            picked = Some(i);
        }
    }
    paint::container(ui.painter(), rect.shrink(0.5), Radii::all(R), Color32::TRANSPARENT, Stroke::new(1.0, s.outline));
    if picked.is_some() {
        ctx.request_repaint();
    }
    picked
}

/// A plain tooltip that wraps (some explain a whole setting), shown while hovered, also on a
/// part that can't be picked: it says why.
fn tip(r: &Response, text: &str) {
    if !r.ctx.data(|d| d.get_temp::<bool>(Id::new("md3e-tooltips"))).unwrap_or(true) {
        return;
    }
    let s = Theme::get(&r.ctx).scheme;
    let mut t = egui::Tooltip::for_widget(r).width(320.0);
    t.popup = t.popup.open(egui::Tooltip::should_show_tooltip(r, true));
    t.popup = t.popup.frame(Frame::new().fill(s.inverse_surface).corner_radius(4).inner_margin(Margin::symmetric(8, 4)));
    t.show(|ui| {
        ui.add(Label::new(TypeRole::BodySmall.style().rich(text, s.inverse_on_surface)).wrap_mode(TextWrapMode::Wrap));
    });
}

#[cfg(test)]
mod tests {
    use egui::{pos2, vec2, Context, Event, Modifiers, PointerButton, RawInput, Rect};

    use super::*;

    fn test_ctx() -> Context {
        let ctx = Context::default();
        let mut fonts = egui::FontDefinitions::default();
        nikgob_md3e::typography::install_fonts(&mut fonts);
        ctx.set_fonts(fonts);
        nikgob_md3e::icons::install(&ctx);
        Theme::default().install(&ctx);
        ctx
    }

    #[test]
    fn narrow_three_parts_wrap_without_empty_cell_and_ignore_disabled_clicks() {
        let ctx = test_ctx();
        let mut t = 0.0;
        let mut step = |events: Vec<Event>, width: f32| -> (Rect, Option<usize>) {
            t += 0.05;
            let mut rect = Rect::NOTHING;
            let mut picked = None;
            let mut out = ctx.run_ui(
                RawInput {
                    time: Some(t),
                    screen_rect: Some(Rect::from_min_size(pos2(0.0, 0.0), vec2(width, 300.0))),
                    events,
                    ..Default::default()
                },
                |ui| {
                    let parts = [Part::new("First long option"), Part::new("Second long option"), Part::new("Disabled option").enabled(false)];
                    picked = segmented(ui, Id::new("seg-test"), &parts, 0);
                    rect = ui.min_rect();
                },
            );
            out.textures_delta.clear();
            (rect, picked)
        };
        let (narrow, _) = step(Vec::new(), 220.0);
        assert!(narrow.height() >= H * 2.0 - 0.5, "expected two rows on narrow width, got {}", narrow.height());
        let third_right = pos2(narrow.right() - 16.0, narrow.top() + H * 1.5);
        let mut click = |at| {
            let mut r = step(vec![Event::PointerMoved(at)], 220.0).1;
            r = r.or(step(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }], 220.0).1);
            r.or(step(vec![Event::PointerButton { pos: at, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }], 220.0).1)
        };
        assert_eq!(click(third_right), None, "disabled part spanning full bottom row must not fire");
        let second = pos2(narrow.right() - 16.0, narrow.top() + H * 0.5);
        assert_eq!(click(second), Some(1), "enabled second part should register click");
    }
}
