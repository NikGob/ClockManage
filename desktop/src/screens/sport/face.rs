//! The coach's face: a Material shape with eyes and a mouth. The mood picks the shape, the colours
//! and the look; while the coach works the shape keeps changing and the eyes look up. It blinks,
//! turns slowly and follows the pointer with its eyes; with reduced motion it only is. The iPhone's
//! web app draws the same one (`FACES` in `pwa/app.js`).

use std::f32::consts::{PI, TAU};
use std::sync::OnceLock;

use clockmanage_core::coach::Mood;
use egui::{vec2, Color32, Id, Pos2, Rect, Shape, Stroke, Ui, Vec2};
use nikgob_md3e::components::anim;
use nikgob_md3e::shapes::{paint::fill_shape, Cubic, MaterialShape, Morph};
use nikgob_md3e::{ColorScheme, Theme};

use crate::widgets;

/// What the face shows.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Look {
    Mood(Mood),
    /// It works.
    Thinking,
}

/// Seconds between two changes of the shape while it works.
const STEP: f64 = 1.4;

fn shape(look: Look, time: f64) -> MaterialShape {
    const WORK: [MaterialShape; 5] = [MaterialShape::Cookie9Sided, MaterialShape::Flower, MaterialShape::Cookie6Sided, MaterialShape::Sunny, MaterialShape::Clover8Leaf];
    match look {
        Look::Mood(Mood::Proud) => MaterialShape::Sunny,
        Look::Mood(Mood::Happy) => MaterialShape::Flower,
        Look::Mood(Mood::Calm) => MaterialShape::Cookie9Sided,
        Look::Mood(Mood::Worried) => MaterialShape::Cookie4Sided,
        Look::Mood(Mood::Sleepy) => MaterialShape::Circle,
        Look::Thinking => WORK[(time / STEP) as usize % WORK.len()],
    }
}

/// The shape and what is drawn on it.
fn colors(look: Look, s: &ColorScheme) -> (Color32, Color32) {
    match look {
        Look::Mood(Mood::Proud | Mood::Happy) | Look::Thinking => (s.primary, s.on_primary),
        Look::Mood(Mood::Calm) => (s.secondary, s.on_secondary),
        Look::Mood(Mood::Worried) => (s.tertiary, s.on_tertiary),
        Look::Mood(Mood::Sleepy) => (s.surface_container_highest, s.on_surface_variant),
    }
}

/// From one shape to the next. There are few pairs, and they come again and again.
fn between(from: MaterialShape, to: MaterialShape, progress: f32) -> Vec<Cubic> {
    type Pairs = std::sync::Mutex<std::collections::HashMap<(MaterialShape, MaterialShape), Morph>>;
    static PAIRS: OnceLock<Pairs> = OnceLock::new();
    if progress >= 1.0 || from == to {
        return to.polygon().cubics().to_vec();
    }
    let mut pairs = PAIRS.get_or_init(Pairs::default).lock().unwrap_or_else(|e| e.into_inner());
    pairs.entry((from, to)).or_insert_with(|| Morph::new(from.polygon(), to.polygon())).as_cubics(progress)
}

/// Points of an arc around `c`; the angles go clockwise from the right.
fn arc(c: Pos2, r: Vec2, from: f32, to: f32) -> Vec<Pos2> {
    (0..=20).map(|i| from + (to - from) * i as f32 / 20.0).map(|a| c + vec2(a.cos() * r.x, a.sin() * r.y)).collect()
}

/// Draws the face in the square `rect`.
pub fn paint(ui: &Ui, id: Id, rect: Rect, look: Look) {
    let ctx = ui.ctx();
    let theme = Theme::get(ctx);
    let (still, now) = (theme.reduced_motion, ctx.input(|i| i.time));
    let want = shape(look, if still { 0.0 } else { now });
    // The shape it had, the one it gets, and since when.
    let (from, to, since) = ctx.data_mut(|d| {
        let kept = d.get_temp_mut_or(id.with("shape"), (want, want, f64::NEG_INFINITY));
        if kept.1 != want {
            *kept = (kept.1, want, now);
        }
        *kept
    });
    let t: f32 = if still { 1.0 } else { ((now - since) / 0.5).min(1.0) as f32 };
    let (bg, fg) = colors(look, &theme.scheme);
    let bg = anim::color(ctx, id.with("bg"), bg, theme.motion.default_effects);
    let fg = anim::color(ctx, id.with("fg"), fg, theme.motion.default_effects);
    let side = rect.width();
    let turn = if still || look == Look::Mood(Mood::Sleepy) { 0.0 } else { (now * 0.12) as f32 % TAU };
    let (p, c) = (ui.painter(), rect.center());
    fill_shape(p, &between(from, to, 1.0 - (1.0 - t).powi(3)), rect, turn, bg);

    // The eyes go after the pointer, or up into the thoughts.
    let gaze = match ctx.pointer_hover_pos() {
        _ if look == Look::Thinking => vec2((now * 1.3).sin() as f32 * 0.03, -0.035),
        Some(at) if !still => (at - c) / (at - c).length().max(side) * 0.035,
        _ => Vec2::ZERO,
    } * side;
    let at = |x: f32, y: f32| c + vec2(x, y) * side;
    let line = Stroke::new(side * 0.035, fg);
    let curve = |points: Vec<Pos2>| {
        // Round ends: egui's lines are cut off square.
        for end in [points[0], points[points.len() - 1]] {
            p.circle_filled(end, line.width * 0.5, fg);
        }
        p.add(Shape::line(points, line));
    };
    // A blink every few seconds, now and then a double one.
    let beat = now % 9.0;
    let blink = |from: f64| (0.0..0.16).contains(&(beat - from));
    let open = if !still && [2.1, 2.4, 6.3].into_iter().any(blink) { 0.12 } else { 1.0 };
    let eyes = [at(-0.13, -0.05), at(0.13, -0.05)];
    match look {
        Look::Mood(Mood::Proud) => eyes.into_iter().for_each(|e| curve(arc(e + vec2(0.0, side * 0.025), vec2(0.055, 0.055) * side, PI, TAU))),
        Look::Mood(Mood::Sleepy) => eyes.into_iter().for_each(|e| curve(arc(e, vec2(0.055, 0.035) * side, 0.0, PI))),
        _ => eyes.into_iter().for_each(|e| {
            let size = vec2(0.085, 0.115 * open) * side;
            p.rect_filled(Rect::from_center_size(e + gaze, size), size.min_elem() * 0.5, fg);
        }),
    }
    match look {
        // A wide open smile.
        Look::Mood(Mood::Proud) => {
            let lip = arc(at(0.0, 0.09), vec2(0.13, 0.125) * side, 0.0, PI);
            p.add(Shape::convex_polygon(lip, fg, Stroke::NONE));
        }
        Look::Mood(Mood::Happy) => curve(arc(at(0.0, 0.07), vec2(0.13, 0.1) * side, 0.12 * PI, 0.88 * PI)),
        Look::Mood(Mood::Calm) => curve(arc(at(0.0, 0.09), vec2(0.1, 0.045) * side, 0.1 * PI, 0.9 * PI)),
        Look::Mood(Mood::Worried) => {
            curve(arc(at(0.0, 0.18), vec2(0.085, 0.05) * side, 1.1 * PI, 1.9 * PI));
            curve(vec![at(-0.2, -0.15), at(-0.1, -0.185)]);
            curve(vec![at(0.2, -0.15), at(0.1, -0.185)]);
        }
        Look::Mood(Mood::Sleepy) => _ = p.circle_filled(at(0.0, 0.13), side * 0.03, fg),
        Look::Thinking => _ = curve(vec![at(-0.05, 0.14), at(0.06, 0.125)]),
    }
    if still {
        return;
    }
    if t < 1.0 || look == Look::Thinking {
        ctx.request_repaint();
    } else if widgets::awake(ctx) {
        widgets::repaint_in(ctx, 1.0 / 30.0);
    }
}
