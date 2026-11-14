//! Hand-drawn doodles, as the web UI draws them (`ui/js/doodles.js`): ink strokes drawn on,
//! flat fills that pop or fade in under them, parts that move (a ringing clock, steam over a
//! cup, a wagging finger), a "boil" of jittered frames at 12 fps while it draws, and once it
//! rests a slow float. A click squashes it and boils it again.
//!
//! The pictures are the web's SVG paths on its 240×240 grid, parsed once; everything after
//! that is a function of the clock, so a late frame lands where it should be.

use std::sync::OnceLock;

use clockmanage_core::i18n::tr;
use egui::epaint::{Mesh, Vertex, WHITE_UV};
use egui::{Color32, Pos2, Rect, Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2};
use nikgob_md3e::{ColorScheme, Spring, Theme, lerp_color};

/// The grid every path is drawn on.
const GRID: f32 = 240.0;
/// Jittered frames of the boil.
const VARIANTS: usize = 6;
/// The boil's frame time (about 12 fps: alive, still hand-made).
const BOIL_MS: f64 = 83.0;
/// How far a boiling frame moves a point, and the resting frame (its hand-made wobble).
const JITTER: f32 = 1.5;
const REST_JITTER: f32 = 0.55;

/// Moving parts that only move in some places (the web's art classes).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Moves(u8);

impl Moves {
    pub const NONE: Self = Self(0);
    /// An alarm clock rings in short bursts.
    pub const RINGING: Self = Self(1);
    /// Steam rises over a cup or a bowl.
    pub const STEAMING: Self = Self(2);
    /// A padlock's shackle snaps shut.
    pub const LOCKING: Self = Self(4);
    /// "No-no-no": the finger wags from the wrist.
    pub const WAGGING: Self = Self(8);
    /// The pencil scribbles, the tea steams.
    pub const WRITING: Self = Self(16);
    /// The hammock rocks and the z's float up for as long as it rests.
    pub const RESTING: Self = Self(32);

    fn has(self, m: Self) -> bool {
        self.0 & m.0 != 0
    }

    /// The moves a moment's doodle makes on the full-screen card.
    pub fn for_card(kind: &str) -> Self {
        match kind {
            "await" | "wake" => Self::RINGING,
            "break" | "segment" => Self::STEAMING,
            "access" => Self::LOCKING,
            "nope" => Self::WAGGING,
            _ => Self::NONE,
        }
    }
}

impl std::ops::BitOr for Moves {
    type Output = Self;
    fn bitor(self, o: Self) -> Self {
        Self(self.0 | o.0)
    }
}

/// Colours for a doodle drawn on a coloured card (the web's `.hero .doodle`): ink in the
/// card's text colour, fills mixed into its background.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ink {
    pub fg: Color32,
    pub bg: Color32,
    pub tertiary: Color32,
}

impl Ink {
    fn tint(&self, t: Tint) -> Color32 {
        match t {
            Tint::P => lerp_color(self.bg, self.fg, 0.22),
            Tint::T => lerp_color(self.bg, self.tertiary, 0.40),
            Tint::S => lerp_color(self.bg, self.fg, 0.14),
            Tint::Bg => self.bg,
            Tint::Sun => lerp_color(self.bg, Color32::from_rgb(0xf5, 0xc0, 0x4a), 0.75),
        }
    }
}

/// A doodle being shown: which picture, since when, and how it moves.
#[derive(Clone, Debug)]
pub struct Doodle {
    art: usize,
    moves: Moves,
    /// A card's own colours; the theme's surface colours without.
    ink: Option<Ink>,
    /// When it started drawing on (seconds, egui's clock).
    start: f64,
    /// When the moving parts started (again, after a poke).
    parts: f64,
    /// Boil until then; afterwards the drawing rests and floats.
    boil_until: f64,
    jitter: bool,
    poke: Option<f64>,
}

impl Doodle {
    /// The picture for a moment (`await`, `break`, `nope`, `idle`, `empty`, …); moments with
    /// several pictures take one by `pick` (any number: a card's serial, the day).
    /// `extra_ms`: how long it boils after it is drawn; `jitter` false never boils.
    pub fn new(kind: &str, pick: u64, now: f64, extra_ms: f32, jitter: bool) -> Self {
        let set = set_for(kind);
        let art = set[(pick % set.len() as u64) as usize] as usize;
        let draw = f64::from(arts()[art].draw_ms);
        Self {
            art,
            moves: Moves::NONE,
            ink: None,
            start: now,
            parts: now,
            boil_until: now + (draw + f64::from(extra_ms)) / 1000.0,
            jitter,
            poke: None,
        }
    }

    #[must_use]
    pub fn moves(mut self, moves: Moves) -> Self {
        self.moves = moves;
        self
    }

    /// Draw it in a card's colours from now on (they may change every frame).
    pub fn set_ink(&mut self, ink: Ink) {
        self.ink = Some(ink);
    }

    /// The picture's name in the interface language (for screen readers).
    pub fn label(&self) -> String {
        (arts()[self.art].label)()
    }

    /// Takes `side`×`side` and draws it there; a click wiggles it.
    pub fn show(&mut self, ui: &mut Ui, side: f32) -> Response {
        let (rect, resp) = ui.allocate_exact_size(Vec2::splat(side), Sense::click());
        self.paint(ui, rect, 1.0, &resp);
        let label = self.label();
        resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &label));
        resp
    }

    /// Draws it into `rect` at `opacity`; `resp` (its click) pokes it.
    pub fn paint(&mut self, ui: &Ui, rect: Rect, opacity: f32, resp: &Response) {
        let now = ui.input(|i| i.time);
        let reduced = Theme::get(ui.ctx()).reduced_motion;
        // On the press, like the web's `pointerdown`, not on the release.
        if resp.sense.senses_click() && resp.hovered() && ui.input(|i| i.pointer.primary_pressed()) && !reduced {
            self.poke = Some(now);
            self.parts = now;
            if self.jitter {
                self.boil_until = self.boil_until.max(now + 0.7);
            }
        }
        // The web's `.doodle { cursor: pointer }`.
        if resp.sense.senses_click() && resp.hovered() {
            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
        }
        let busy = self.paint_at(ui.painter(), rect, opacity, now, reduced);
        if busy {
            ui.ctx().request_repaint();
        } else if !reduced && ui.input(|i| i.focused) {
            // At rest it only floats: a calm frame rate is plenty.
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(33));
        }
    }

    /// Paints the frame at `now`; true while something moves faster than the float.
    pub fn paint_at(&self, painter: &egui::Painter, rect: Rect, opacity: f32, now: f64, reduced: bool) -> bool {
        let art = &arts()[self.art];
        let s = Theme::get(painter.ctx()).scheme;
        let t = ((now - self.start) * 1000.0) as f32;
        let tp = ((now - self.parts) * 1000.0) as f32;
        let boiling = self.jitter && !reduced && now < self.boil_until;
        let frame = if boiling { 1 + ((now - self.start) * 1000.0 / BOIL_MS) as usize % VARIANTS } else { 0 };

        // The whole drawing: the float at rest, the squash of a poke (around its foot).
        let k = rect.width() / GRID;
        let foot = pos2(rect.center().x, rect.top() + rect.height() * 0.9);
        let mut whole = Affine::IDENTITY;
        let mut busy = boiling || t < art.draw_ms + 50.0;
        if !reduced {
            if let Some(p) = self.poke.map(|p| ((now - p) * 1000.0) as f32).filter(|p| *p < 640.0) {
                let q = p / 640.0;
                let [sx, sy] = keyframes(q, &[(0.0, [1.0, 1.0]), (0.25, [1.06, 0.92]), (0.55, [0.97, 1.04]), (1.0, [1.0, 1.0])], ease);
                whole = Affine::about(foot, Affine::scale(sx, sy));
                busy = true;
            } else if !boiling && t >= art.draw_ms {
                let since = (now - self.boil_until.max(self.start + f64::from(art.draw_ms) / 1000.0)).max(0.0) as f32;
                let q = (since % 5.2) / 5.2;
                let [dy, rot, sc] = keyframes(q, &[(0.0, [0.0, 0.0, 1.0]), (0.5, [-5.0, -0.6, 1.012]), (1.0, [0.0, 0.0, 1.0])], sine);
                whole = Affine::translate(vec2(0.0, dy)).then(Affine::about(foot, Affine::rotate(rot.to_radians()).then(Affine::scale(sc, sc))));
            }
        }
        let to_screen = Affine::scale(k, k).then(Affine::translate(rect.min.to_vec2())).then(whole);

        for over in [false, true] {
            for e in art.elems.iter().filter(|e| e.over == over) {
                let (g, g_alpha, g_busy) = group_motion(e, self.moves, tp, reduced);
                busy |= g_busy;
                let alpha = opacity * g_alpha;
                if alpha <= 0.002 {
                    continue;
                }
                let subs = if e.over { &e.clean } else { &e.frames[frame] };
                match e.look {
                    Look::Ink { width, draw } => {
                        let f = match draw {
                            Some((delay, dur)) if !reduced => ease(((t - delay) / dur).clamp(0.0, 1.0)),
                            _ => 1.0,
                        };
                        if f <= 0.0 {
                            continue;
                        }
                        let m = g.then(to_screen);
                        let color = self.ink.map_or(s.on_surface, |k| k.fg).gamma_multiply(alpha);
                        stroke(painter, subs, &m, f, width * k, color);
                    }
                    Look::Fill { tint, delay, fade } => {
                        let p = if reduced { 1.0 } else { ((t - delay) / if fade { 420.0 } else { 460.0 }).clamp(0.0, 1.0) };
                        if p <= 0.0 {
                            continue;
                        }
                        let (a, sc) = if fade { (ease(p), 1.0) } else { let q = emph_decel(p); (q, 0.94 + 0.06 * q) };
                        let m = Affine::about(e.center, Affine::scale(sc, sc)).then(g).then(to_screen);
                        let color = self.ink.map_or_else(|| tint_color(&s, tint), |k| k.tint(tint)).gamma_multiply(alpha * a);
                        for sub in subs {
                            fill(painter, &sub.outline(), &m, color);
                        }
                    }
                }
            }
        }
        busy
    }
}

/// A picture's motion length: the latest draw-on or pop end (ms).
fn draw_ms(elems: &[Elem]) -> f32 {
    elems.iter().map(|e| match e.look {
        Look::Ink { draw: Some((d, dur)), .. } => d + dur,
        Look::Ink { draw: None, .. } => 520.0,
        Look::Fill { delay, .. } => delay + 520.0,
    }).fold(0.0, f32::max)
}

// ---- motion of the moving parts ----

/// The group's transform (grid units), opacity, and whether it is moving now.
fn group_motion(e: &Elem, moves: Moves, t: f32, reduced: bool) -> (Affine, f32, bool) {
    let id = Affine::IDENTITY;
    // `delay` ms, then `dur` ms `n` times (0: forever); the phase 0..1 while it runs.
    let run = |delay: f32, dur: f32, n: u32| -> Option<f32> {
        if reduced || t < delay || (n > 0 && t >= delay + dur * n as f32) {
            return None;
        }
        Some(((t - delay) / dur).fract())
    };
    let rot = |o: (f32, f32), deg: f32| Affine::about(pos2(o.0, o.1), Affine::rotate(deg.to_radians()));
    match e.group {
        G::No => (id, 1.0, false),
        G::Shake if moves.has(Moves::RINGING) => match run(1300.0, 1050.0, 3) {
            Some(q) => {
                let [deg, dy] = keyframes(q, &[
                    (0.0, [0.0, 0.0]), (0.05, [-7.0, -2.0]), (0.10, [7.0, -2.0]), (0.15, [-7.0, -2.0]), (0.20, [7.0, 0.0]),
                    (0.25, [-6.0, 0.0]), (0.30, [6.0, 0.0]), (0.35, [-5.0, 0.0]), (0.40, [5.0, 0.0]), (0.45, [-3.0, 0.0]),
                    (0.55, [2.0, 0.0]), (0.70, [0.0, 0.0]), (1.0, [0.0, 0.0]),
                ], linear);
                (rot((120.0, 140.0), deg).then(Affine::translate(vec2(0.0, dy))), 1.0, true)
            }
            None => (id, 1.0, false),
        },
        G::Waves if moves.has(Moves::RINGING) => waves(run(1300.0, 1050.0, 3), (120.0, 132.0)),
        G::Steam if moves.has(Moves::STEAMING) || moves.has(Moves::WRITING) => {
            let delay = if moves.has(Moves::STEAMING) { 1400.0 } else { 1900.0 };
            match run(delay, 2800.0, 1) {
                Some(q) => {
                    let [dy, a] = keyframes(q, &[(0.0, [0.0, 1.0]), (0.6, [-10.0, 0.25]), (1.0, [0.0, 1.0])], ease);
                    (Affine::translate(vec2(0.0, dy)), a, true)
                }
                None => (id, 1.0, false),
            }
        }
        G::Shackle if moves.has(Moves::LOCKING) => {
            if reduced {
                return (id, 1.0, false);
            }
            let p = ((t - 900.0) / 1000.0).max(0.0);
            let (x, v) = Spring::new(0.6, 800.0).solve(1.0, 0.0, p);
            (Affine::translate(vec2(0.0, -22.0 * x)), 1.0, x.abs() > 0.002 || v.abs() > 0.05)
        }
        G::Pencil if moves.has(Moves::WRITING) => match run(1600.0, 1600.0, 1) {
            Some(q) => {
                let [dx, dy, deg] = keyframes(q, &[
                    (0.0, [0.0, 0.0, 0.0]), (0.2, [-6.0, 3.0, -4.0]), (0.4, [4.0, -2.0, 3.0]), (0.6, [-3.0, 2.0, -2.0]), (0.8, [2.0, 0.0, 1.0]), (1.0, [0.0, 0.0, 0.0]),
                ], ease);
                (rot((128.0, 148.0), deg).then(Affine::translate(vec2(dx, dy))), 1.0, true)
            }
            None => (id, 1.0, false),
        },
        G::Sway if moves.has(Moves::RESTING) => match run(1300.0, 2600.0, 2) {
            Some(q) => {
                let [deg] = keyframes(q, &[(0.0, [0.0]), (0.3, [2.5]), (0.7, [-2.0]), (1.0, [0.0])], sine);
                (rot((120.0, 98.0), deg), 1.0, true)
            }
            None => (id, 1.0, false),
        },
        G::Wag if moves.has(Moves::WAGGING) => match run(720.0, 1500.0, 1) {
            Some(q) => {
                let [deg] = keyframes(q, &[(0.0, [0.0]), (0.14, [-13.0]), (0.36, [12.0]), (0.58, [-9.0]), (0.78, [5.0]), (0.92, [0.0]), (1.0, [0.0])], sine);
                (rot((114.0, 222.0), deg), 1.0, true)
            }
            None => (id, 1.0, false),
        },
        G::ArcsL | G::ArcsR => {
            if reduced {
                return (id, 0.5, false);
            }
            if !moves.has(Moves::WAGGING) {
                return (id, 0.0, false);
            }
            match run(720.0, 1500.0, 1) {
                Some(q) => {
                    let stops: &[(f32, [f32; 1])] = if e.group == G::ArcsL {
                        &[(0.0, [0.0]), (0.06, [0.0]), (0.14, [1.0]), (0.28, [0.0]), (0.5, [0.0]), (0.58, [0.6]), (0.7, [0.0]), (1.0, [0.0])]
                    } else {
                        &[(0.0, [0.0]), (0.28, [0.0]), (0.36, [1.0]), (0.48, [0.0]), (0.7, [0.0]), (0.78, [0.5]), (0.9, [0.0]), (1.0, [0.0])]
                    };
                    (id, keyframes(q, stops, ease)[0], true)
                }
                None => (id, 0.0, false),
            }
        }
        // Always on while it plays (the web's `.doodle.play`).
        G::Arms => match run(1100.0, 1200.0, 2) {
            Some(q) => {
                let [dy, sx, sy] = keyframes(q, &[(0.0, [0.0, 1.0, 1.0]), (0.5, [-7.0, 1.04, 1.1]), (1.0, [0.0, 1.0, 1.0])], ease);
                (Affine::about(pos2(120.0, 112.0), Affine::scale(sx, sy)).then(Affine::translate(vec2(0.0, dy))), 1.0, true)
            }
            None => (id, 1.0, false),
        },
        G::Reach => waves(run(1100.0, 1200.0, 2), (120.0, 60.0)),
        G::Bubbles => match run(1400.0, 1600.0, 1) {
            Some(q) => {
                let [dy, a] = keyframes(q, &[(0.0, [0.0, 1.0]), (0.7, [-40.0, 0.0]), (0.71, [0.0, 0.0]), (1.0, [0.0, 1.0])], ease);
                (Affine::translate(vec2(0.0, dy)), a, true)
            }
            None => (id, 1.0, false),
        },
        G::Z(i) if moves.has(Moves::RESTING) => {
            let delay = [2000.0, 3400.0, 4800.0][usize::from(i.min(2))];
            match run(delay, 4200.0, 0) {
                Some(q) => {
                    let [dx, dy, deg, sc, a] = keyframes(q, &[
                        (0.0, [0.0, 0.0, 0.0, 1.0, 1.0]), (0.25, [4.0, -6.0, 6.0, 1.08, 1.0]), (0.5, [6.0, -12.0, 0.0, 1.16, 0.6]),
                        (0.75, [8.0, -18.0, -6.0, 1.24, 0.0]), (0.76, [-4.0, 6.0, -10.0, 0.6, 0.0]), (1.0, [0.0, 0.0, 0.0, 1.0, 1.0]),
                    ], linear);
                    let m = Affine::about(e.center, Affine::rotate(deg.to_radians()).then(Affine::scale(sc, sc)));
                    (m.then(Affine::translate(vec2(dx, dy))), a, true)
                }
                None => (id, 1.0, false),
            }
        }
        _ => (id, 1.0, false),
    }
}

/// Motion lines that pulse out and back (the clock's, the stretch's).
fn waves(q: Option<f32>, origin: (f32, f32)) -> (Affine, f32, bool) {
    match q {
        Some(q) => {
            let [a, sc] = keyframes(q, &[(0.0, [1.0, 1.0]), (0.2, [0.5, 1.08]), (0.4, [1.0, 1.14]), (0.7, [1.0, 1.0]), (1.0, [1.0, 1.0])], linear);
            (Affine::about(pos2(origin.0, origin.1), Affine::scale(sc, sc)), a, true)
        }
        None => (Affine::IDENTITY, 1.0, false),
    }
}

/// The value at `q` (0..1) between keyframe stops, each segment eased by `f`.
fn keyframes<const N: usize>(q: f32, stops: &[(f32, [f32; N])], f: fn(f32) -> f32) -> [f32; N] {
    let mut prev = stops[0];
    for &next in stops {
        if q <= next.0 {
            let span = next.0 - prev.0;
            let k = if span > 0.0 { f(((q - prev.0) / span).clamp(0.0, 1.0)) } else { 1.0 };
            let mut out = [0.0; N];
            for i in 0..N {
                out[i] = prev.1[i] + (next.1[i] - prev.1[i]) * k;
            }
            return out;
        }
        prev = next;
    }
    prev.1
}

/// CSS `cubic-bezier(x1, y1, x2, y2)` at `x`.
fn bezier(x1: f32, y1: f32, x2: f32, y2: f32, x: f32) -> f32 {
    let curve = |a: f32, b: f32, t: f32| 3.0 * a * t * (1.0 - t) * (1.0 - t) + 3.0 * b * t * t * (1.0 - t) + t * t * t;
    let (mut lo, mut hi) = (0.0_f32, 1.0_f32);
    let mut t = x;
    for _ in 0..24 {
        let v = curve(x1, x2, t);
        if (v - x).abs() < 1e-5 {
            break;
        }
        if v < x { lo = t } else { hi = t }
        t = (lo + hi) * 0.5;
    }
    curve(y1, y2, t)
}

/// The web's `--ease` (M3 standard).
pub fn ease(x: f32) -> f32 {
    bezier(0.2, 0.0, 0.0, 1.0, x)
}

/// M3 emphasized decelerate.
pub fn emph_decel(x: f32) -> f32 {
    bezier(0.05, 0.7, 0.1, 1.0, x)
}

/// M3 emphasized accelerate (things leaving).
pub fn emph_accel(x: f32) -> f32 {
    bezier(0.3, 0.0, 0.8, 0.15, x)
}

/// A swing that slows at both ends (a pendulum, a float).
fn sine(x: f32) -> f32 {
    bezier(0.45, 0.0, 0.55, 1.0, x)
}

fn linear(x: f32) -> f32 {
    x
}

// ---- painting ----

fn tint_color(s: &ColorScheme, t: Tint) -> Color32 {
    // Soft tints, so the ink always reads on top (a "fidelity" scheme's containers can be as
    // dark as the seed colour itself).
    let base = s.surface_container_lowest;
    match t {
        Tint::P => lerp_color(base, s.primary, 0.36),
        Tint::T => lerp_color(base, s.tertiary, 0.36),
        Tint::S => s.secondary_container,
        Tint::Bg => base,
        Tint::Sun => lerp_color(base, Color32::from_rgb(0xf5, 0xc0, 0x4a), 0.7),
    }
}

/// Ink along the paths, drawn on up to `f` of their length, with round ends and joins.
fn stroke(painter: &egui::Painter, subs: &[Sub], m: &Affine, f: f32, width: f32, color: Color32) {
    let total: f32 = subs.iter().flat_map(|s| &s.runs).map(|r| run_len(r)).sum();
    let mut left = total * f;
    let r = width * 0.5;
    for run in subs.iter().flat_map(|s| &s.runs) {
        if left <= 0.0 {
            break;
        }
        let mut pts: Vec<Pos2> = Vec::with_capacity(run.len());
        pts.push(m.apply(run[0]));
        for w in run.windows(2) {
            let d = w[0].distance(w[1]);
            if d <= left {
                pts.push(m.apply(w[1]));
                left -= d;
            } else {
                pts.push(m.apply(w[0] + (w[1] - w[0]) * (left / d.max(1e-6))));
                left = 0.0;
                break;
            }
        }
        if pts.len() >= 2 {
            painter.circle_filled(pts[0], r, color);
            painter.circle_filled(pts[pts.len() - 1], r, color);
            painter.add(Shape::line(pts, Stroke::new(width, color)));
        }
    }
}

fn run_len(run: &[Pos2]) -> f32 {
    run.windows(2).map(|w| w[0].distance(w[1])).sum()
}

/// A flat (possibly concave) fill with a one-pixel soft edge.
fn fill(painter: &egui::Painter, outline: &[Pos2], m: &Affine, color: Color32) {
    let mut pts: Vec<Pos2> = Vec::with_capacity(outline.len());
    for p in outline.iter().map(|p| m.apply(*p)) {
        if pts.last().is_none_or(|l: &Pos2| l.distance_sq(p) > 1e-4) {
            pts.push(p);
        }
    }
    while pts.len() > 1 && pts[0].distance_sq(pts[pts.len() - 1]) <= 1e-4 {
        pts.pop();
    }
    let n = pts.len();
    if n < 3 || color.a() == 0 {
        return;
    }
    let raw: Vec<[f32; 2]> = pts.iter().map(|p| [p.x, p.y]).collect();
    let tris = nikgob_md3e::shapes::triangulate::triangulate(&raw);
    let feather = 1.0 / painter.ctx().pixels_per_point();
    let area: f32 = (0..n).map(|i| { let (a, b) = (pts[i], pts[(i + 1) % n]); a.x * b.y - b.x * a.y }).sum();
    let outward = if area >= 0.0 { 1.0 } else { -1.0 };
    let normal = |a: Pos2, b: Pos2| {
        let d = b - a;
        let l = d.length();
        if l > 0.0 { vec2(d.y, -d.x) / l * outward } else { Vec2::ZERO }
    };
    let mut mesh = Mesh::default();
    let mut outer = Vec::with_capacity(n);
    for i in 0..n {
        let nm = normal(pts[(i + n - 1) % n], pts[i]) + normal(pts[i], pts[(i + 1) % n]);
        let off = nm * (2.0 / nm.length_sq().max(0.25)) * feather * 0.5;
        mesh.vertices.push(Vertex { pos: pts[i] - off, uv: WHITE_UV, color });
        outer.push(pts[i] + off);
    }
    for p in outer {
        mesh.vertices.push(Vertex { pos: p, uv: WHITE_UV, color: Color32::TRANSPARENT });
    }
    for [a, b, c] in tris {
        mesh.add_triangle(a, b, c);
    }
    let n = n as u32;
    for i in 0..n {
        let j = (i + 1) % n;
        mesh.add_triangle(i, j, n + j);
        mesh.add_triangle(i, n + j, n + i);
    }
    painter.add(Shape::mesh(mesh));
}

/// A 2D affine map: (x, y) → (a·x + c·y + e, b·x + d·y + f).
#[derive(Clone, Copy, Debug)]
struct Affine([f32; 6]);

impl Affine {
    const IDENTITY: Self = Self([1.0, 0.0, 0.0, 1.0, 0.0, 0.0]);

    fn translate(v: Vec2) -> Self {
        Self([1.0, 0.0, 0.0, 1.0, v.x, v.y])
    }

    fn scale(sx: f32, sy: f32) -> Self {
        Self([sx, 0.0, 0.0, sy, 0.0, 0.0])
    }

    fn rotate(rad: f32) -> Self {
        let (s, c) = rad.sin_cos();
        Self([c, s, -s, c, 0.0, 0.0])
    }

    /// `m` around `o` instead of the origin.
    fn about(o: Pos2, m: Self) -> Self {
        Self::translate(-o.to_vec2()).then(m).then(Self::translate(o.to_vec2()))
    }

    /// This map, then `next`.
    fn then(self, next: Self) -> Self {
        let [a, b, c, d, e, f] = self.0;
        let [a2, b2, c2, d2, e2, f2] = next.0;
        Self([a2 * a + c2 * b, b2 * a + d2 * b, a2 * c + c2 * d, b2 * c + d2 * d, a2 * e + c2 * f + e2, b2 * e + d2 * f + f2])
    }

    fn apply(&self, p: Pos2) -> Pos2 {
        let [a, b, c, d, e, f] = self.0;
        pos2(a * p.x + c * p.y + e, b * p.x + d * p.y + f)
    }
}

// ---- the pictures ----

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tint {
    P,
    T,
    S,
    Bg,
    Sun,
}

/// The moving part an element belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum G {
    No,
    Shake,
    Waves,
    Steam,
    Shackle,
    Pencil,
    Sway,
    Wag,
    ArcsL,
    ArcsR,
    Arms,
    Reach,
    Bubbles,
    Z(u8),
}

#[derive(Clone, Copy, Debug)]
enum Look {
    /// Ink of this width; drawn on after `delay` ms over `dur` ms, or there from the start.
    Ink { width: f32, draw: Option<(f32, f32)> },
    /// A fill that pops (or only fades) in after `delay` ms.
    Fill { tint: Tint, delay: f32, fade: bool },
}

/// One flattened subpath: its runs (a line, a curve) in grid units.
#[derive(Clone, Debug)]
struct Sub {
    runs: Vec<Vec<Pos2>>,
}

impl Sub {
    /// The outline as one polygon (for a fill).
    fn outline(&self) -> Vec<Pos2> {
        let mut out: Vec<Pos2> = vec![];
        for r in &self.runs {
            for &p in r {
                if out.last().is_none_or(|l| l.distance_sq(p) > 1e-6) {
                    out.push(p);
                }
            }
        }
        out
    }
}

struct Elem {
    look: Look,
    group: G,
    /// Over the boiling layer: never jittered (the z's of a nap).
    over: bool,
    /// The exact frame, the resting frame and the boil's frames.
    clean: Vec<Sub>,
    frames: Vec<Vec<Sub>>,
    /// The middle of its bounds (a pop scales around it, a z rocks around it).
    center: Pos2,
}

struct Art {
    label: fn() -> String,
    elems: Vec<Elem>,
    draw_ms: f32,
}

/// A path segment with its control points (grid units).
#[derive(Clone, Copy, Debug)]
enum Seg {
    Line(Pos2),
    Quad(Pos2, Pos2),
    Cubic(Pos2, Pos2, Pos2),
}

#[derive(Clone, Debug)]
struct RawSub {
    start: Pos2,
    segs: Vec<Seg>,
    closed: bool,
}

/// Parses the absolute commands the doodles use: M L H V Q C Z.
fn parse(d: &str) -> Vec<RawSub> {
    let mut tokens: Vec<Result<char, f32>> = vec![];
    let b = d.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i] as char;
        if c.is_ascii_alphabetic() {
            tokens.push(Ok(c));
            i += 1;
        } else if c == '-' || c == '.' || c.is_ascii_digit() {
            let st = i;
            i += 1;
            while i < b.len() && ((b[i] as char).is_ascii_digit() || b[i] == b'.') {
                i += 1;
            }
            tokens.push(Err(d[st..i].parse().unwrap_or(0.0)));
        } else {
            i += 1;
        }
    }
    let mut out: Vec<RawSub> = vec![];
    let mut cur = Pos2::ZERO;
    let mut cmd = 'M';
    let mut k = 0;
    let num = |k: &mut usize| -> f32 {
        let v = match tokens.get(*k) {
            Some(Err(v)) => *v,
            _ => 0.0,
        };
        *k += 1;
        v
    };
    while k < tokens.len() {
        if let Ok(c) = tokens[k] {
            cmd = c;
            k += 1;
            if c == 'Z' || c == 'z' {
                if let Some(s) = out.last_mut() {
                    s.closed = true;
                    cur = s.start;
                }
                continue;
            }
        }
        let p = |k: &mut usize| {
            let x = num(k);
            let y = num(k);
            pos2(x, y)
        };
        match cmd {
            'M' => {
                cur = p(&mut k);
                out.push(RawSub { start: cur, segs: vec![], closed: false });
                cmd = 'L';
            }
            'L' => {
                cur = p(&mut k);
                push(&mut out, cur, Seg::Line(cur));
            }
            'H' => {
                cur = pos2(num(&mut k), cur.y);
                push(&mut out, cur, Seg::Line(cur));
            }
            'V' => {
                cur = pos2(cur.x, num(&mut k));
                push(&mut out, cur, Seg::Line(cur));
            }
            'Q' => {
                let c1 = p(&mut k);
                cur = p(&mut k);
                push(&mut out, cur, Seg::Quad(c1, cur));
            }
            'C' => {
                let c1 = p(&mut k);
                let c2 = p(&mut k);
                cur = p(&mut k);
                push(&mut out, cur, Seg::Cubic(c1, c2, cur));
            }
            _ => k += 1,
        }
    }
    out
}

fn push(out: &mut Vec<RawSub>, at: Pos2, seg: Seg) {
    if out.is_empty() {
        out.push(RawSub { start: at, segs: vec![], closed: false });
    }
    if let Some(s) = out.last_mut() {
        s.segs.push(seg);
    }
}

/// Deterministic hash noise in -1..1 (the web's).
fn noise(a: u32, b: u32, c: u32) -> f32 {
    let mut h = a.wrapping_mul(374_761_393).wrapping_add(b.wrapping_mul(668_265_263)).wrapping_add(c.wrapping_mul(2_147_483_647));
    h = (h ^ (h >> 13)).wrapping_mul(1_274_126_177);
    h ^= h >> 16;
    (h as f32 / u32::MAX as f32) * 2.0 - 1.0
}

/// Every point moved a little (a boil frame, the resting wobble).
fn jittered(subs: &[RawSub], seed: u32, frame: u32, amp: f32) -> Vec<RawSub> {
    let mut i = 0u32;
    let mut j = |p: Pos2| {
        let q = pos2(p.x + noise(seed, i, frame) * amp, p.y + noise(seed, i + 1, frame) * amp);
        i += 2;
        q
    };
    subs.iter()
        .map(|s| RawSub {
            start: j(s.start),
            segs: s
                .segs
                .iter()
                .map(|g| match *g {
                    Seg::Line(p) => Seg::Line(j(p)),
                    Seg::Quad(c, p) => Seg::Quad(j(c), j(p)),
                    Seg::Cubic(a, b, p) => Seg::Cubic(j(a), j(b), j(p)),
                })
                .collect(),
            closed: s.closed,
        })
        .collect()
}

fn flatten(subs: &[RawSub]) -> Vec<Sub> {
    subs.iter()
        .map(|s| {
            let mut runs = vec![];
            let mut cur = s.start;
            for g in &s.segs {
                let run: Vec<Pos2> = match *g {
                    Seg::Line(p) => vec![cur, p],
                    Seg::Quad(c, p) => {
                        let n = steps(cur.distance(c) + c.distance(p));
                        (0..=n).map(|k| {
                            let t = k as f32 / n as f32;
                            let u = 1.0 - t;
                            pos2(u * u * cur.x + 2.0 * u * t * c.x + t * t * p.x, u * u * cur.y + 2.0 * u * t * c.y + t * t * p.y)
                        }).collect()
                    }
                    Seg::Cubic(a, b, p) => {
                        let n = steps(cur.distance(a) + a.distance(b) + b.distance(p));
                        (0..=n).map(|k| {
                            let t = k as f32 / n as f32;
                            let u = 1.0 - t;
                            let (w0, w1, w2, w3) = (u * u * u, 3.0 * u * u * t, 3.0 * u * t * t, t * t * t);
                            pos2(w0 * cur.x + w1 * a.x + w2 * b.x + w3 * p.x, w0 * cur.y + w1 * a.y + w2 * b.y + w3 * p.y)
                        }).collect()
                    }
                };
                cur = *run.last().unwrap_or(&cur);
                runs.push(run);
            }
            if s.closed && cur.distance(s.start) > 0.01 {
                runs.push(vec![cur, s.start]);
            }
            Sub { runs }
        })
        .collect()
}

fn steps(len: f32) -> usize {
    ((len / 3.0).ceil() as usize).clamp(4, 40)
}

/// Builds a picture the way the web writes it.
struct B {
    elems: Vec<Elem>,
    group: G,
    over: bool,
    seed: u32,
    shift: f32,
}

impl B {
    fn new() -> Self {
        Self { elems: vec![], group: G::No, over: false, seed: 0, shift: 0.0 }
    }

    fn add(&mut self, d: &str, look: Look) {
        let mut raw = parse(d);
        if self.shift != 0.0 {
            let dx = self.shift;
            let mv = |p: Pos2| pos2(p.x + dx, p.y);
            for s in &mut raw {
                s.start = mv(s.start);
                for g in &mut s.segs {
                    *g = match *g {
                        Seg::Line(p) => Seg::Line(mv(p)),
                        Seg::Quad(c, p) => Seg::Quad(mv(c), mv(p)),
                        Seg::Cubic(a, b, p) => Seg::Cubic(mv(a), mv(b), mv(p)),
                    };
                }
            }
        }
        self.seed += 1;
        let clean = flatten(&raw);
        let mut frames = vec![flatten(&jittered(&raw, self.seed, 99, REST_JITTER))];
        for v in 0..VARIANTS as u32 {
            frames.push(flatten(&jittered(&raw, self.seed, v + 1, JITTER)));
        }
        let pts = clean.iter().flat_map(|s| s.runs.iter().flatten());
        let (mut lo, mut hi) = (pos2(f32::MAX, f32::MAX), pos2(f32::MIN, f32::MIN));
        for p in pts {
            lo = lo.min(*p);
            hi = hi.max(*p);
        }
        let center = if lo.x <= hi.x { Rect::from_min_max(lo, hi).center() } else { pos2(120.0, 120.0) };
        self.elems.push(Elem { look, group: self.group, over: self.over, clean, frames, center });
    }

    /// Ink, 5 units, drawn on.
    fn s(&mut self, d: &str, delay: f32, dur: f32) {
        self.add(d, Look::Ink { width: 5.0, draw: Some((delay, dur)) });
    }

    /// Thin ink, drawn on.
    fn t(&mut self, d: &str, delay: f32, dur: f32) {
        self.add(d, Look::Ink { width: 3.5, draw: Some((delay, dur)) });
    }

    /// Thin ink that is just there.
    fn still(&mut self, d: &str) {
        self.add(d, Look::Ink { width: 3.5, draw: None });
    }

    fn fill(&mut self, d: &str, tint: Tint, delay: f32) {
        self.add(d, Look::Fill { tint, delay, fade: false });
    }

    /// A fill that only fades in (stays exactly under its outline).
    fn fade(&mut self, d: &str, tint: Tint, delay: f32) {
        self.add(d, Look::Fill { tint, delay, fade: true });
    }

    fn group(&mut self, g: G, f: impl FnOnce(&mut Self)) {
        let was = self.group;
        self.group = g;
        f(self);
        self.group = was;
    }

    fn sparkle(&mut self, x: f32, y: f32, r: f32, tint: Tint, delay: f32) {
        let q = r * 0.18;
        let d = format!(
            "M{x} {} Q{} {} {} {y} Q{} {} {x} {} Q{} {} {} {y} Q{} {} {x} {} Z",
            y - r, x + q, y - q, x + r, x + q, y + q, y + r, x - q, y + q, x - r, x - q, y - q, y - r
        );
        self.fill(&d, tint, delay);
    }

    /// Rays and sparkles around a stamp, a flag, a cup.
    fn burst(&mut self, delay: f32) {
        let n = 10;
        for i in 0..n {
            let a = i as f32 / n as f32 * std::f32::consts::TAU + 0.2;
            let r1 = 96.0 + (i % 2) as f32 * 6.0;
            let r2 = r1 + 16.0 + (i % 3) as f32 * 4.0;
            let d = format!("M{:.1} {:.1} L{:.1} {:.1}", 120.0 + a.cos() * r1, 120.0 + a.sin() * r1, 120.0 + a.cos() * r2, 120.0 + a.sin() * r2);
            self.t(&d, delay + i as f32 * 40.0, 220.0);
        }
        self.sparkle(28.0, 46.0, 12.0, Tint::T, delay + 120.0);
        self.sparkle(212.0, 62.0, 9.0, Tint::P, delay + 200.0);
        self.sparkle(204.0, 206.0, 13.0, Tint::T, delay + 280.0);
        self.sparkle(32.0, 196.0, 8.0, Tint::P, delay + 360.0);
    }

    fn done(self, label: fn() -> String) -> Art {
        let draw_ms = draw_ms(&self.elems);
        Art { label, elems: self.elems, draw_ms }
    }
}

/// A circle of quadratic curves (no arcs: a jittered arc flag would break it).
fn blob(cx: f32, cy: f32, r: f32) -> String {
    format!("M{} {cy} Q{} {} {cx} {} Q{} {} {} {cy} Q{} {} {cx} {} Q{} {} {} {cy} Z", cx - r, cx - r, cy - r, cy - r, cx + r, cy - r, cx + r, cx + r, cy + r, cy + r, cx - r, cy + r, cx - r)
}

fn alarm_clock() -> Art {
    let mut b = B::new();
    b.group(G::Shake, |b| {
        b.fill("M60 64 C46 78 46 98 62 108 L98 72 C88 58 72 54 60 64 Z", Tint::P, 80.0);
        b.fill("M180 64 C194 78 194 98 178 108 L142 72 C152 58 168 54 180 64 Z", Tint::P, 120.0);
        b.s("M58 62 C44 76 44 98 60 108 L96 72 C86 58 70 54 58 62 Z", 0.0, 500.0);
        b.s("M182 62 C196 76 196 98 180 108 L144 72 C154 58 170 54 182 62 Z", 60.0, 500.0);
        b.s("M120 46 L120 30", 380.0, 200.0);
        b.s("M113 24 C113 18 127 18 127 24 C127 31 113 31 113 24 Z", 420.0, 260.0);
        b.fill("M122 62 C164 60 196 94 194 134 C196 176 162 206 120 204 C78 206 46 174 48 132 C46 92 80 60 122 62 Z", Tint::Bg, 200.0);
        b.s("M120 60 C162 58 194 92 192 132 C194 174 160 204 118 202 C76 204 44 172 46 130 C44 90 78 58 124 60", 120.0, 900.0);
        b.t("M120 78 L120 88", 700.0, 150.0);
        b.t("M176 132 L166 132", 740.0, 150.0);
        b.t("M120 186 L120 176", 780.0, 150.0);
        b.t("M64 132 L74 132", 820.0, 150.0);
        b.s("M120 134 L120 98", 900.0, 260.0);
        b.s("M120 134 L144 148", 960.0, 240.0);
        b.s("M76 190 L60 212", 600.0, 220.0);
        b.s("M164 190 L180 212", 640.0, 220.0);
    });
    b.group(G::Waves, |b| {
        b.t("M30 116 Q20 132 30 148", 1100.0, 260.0);
        b.t("M14 104 Q0 132 14 160", 1180.0, 300.0);
        b.t("M210 116 Q220 132 210 148", 1140.0, 260.0);
        b.t("M226 104 Q240 132 226 160", 1220.0, 300.0);
    });
    b.done(|| tr("art_alarm_ringing").to_string())
}

fn tea_cup() -> Art {
    let mut b = B::new();
    b.fill("M74 110 L80 160 Q82 170 98 170 L142 170 Q158 170 160 160 L166 110 Z", Tint::P, 200.0);
    b.s("M52 180 Q120 200 188 180", 0.0, 420.0);
    b.s("M70 104 L78 160 Q80 172 96 172 L144 172 Q160 172 162 160 L170 104", 120.0, 700.0);
    b.t("M70 104 Q120 116 170 104 Q120 94 70 104 Z", 300.0, 500.0);
    b.s("M168 118 Q198 114 194 138 Q190 158 160 152", 520.0, 420.0);
    b.group(G::Steam, |b| {
        b.t("M100 88 Q92 74 102 62 Q112 50 104 36", 800.0, 500.0);
        b.t("M122 86 Q114 70 124 58 Q134 46 126 32", 900.0, 500.0);
        b.t("M144 88 Q136 74 146 62 Q156 50 148 38", 1000.0, 500.0);
    });
    b.done(|| tr("art_a_cup_of_tea").to_string())
}

fn check_stamp() -> Art {
    let mut b = B::new();
    b.fill("M124 44 C168 42 200 76 198 122 C200 166 166 198 122 196 C78 198 44 164 46 120 C44 78 78 44 124 44 Z", Tint::P, 60.0);
    b.s("M120 40 C166 38 200 74 200 120 C202 166 164 200 120 200 C74 202 40 166 40 120 C38 76 76 40 126 42", 0.0, 800.0);
    b.add("M80 122 L108 150 L162 88", Look::Ink { width: 11.0, draw: Some((650.0, 420.0)) });
    b.burst(900.0);
    b.done(|| tr("art_done").to_string())
}

fn finish_flag() -> Art {
    let mut b = B::new();
    b.fill("M82 48 Q112 34 136 50 Q160 66 186 52 V114 Q160 128 136 112 Q112 96 82 110 Z", Tint::P, 300.0);
    b.s("M78 210 L78 36", 0.0, 500.0);
    b.s("M78 44 Q110 30 134 46 Q158 62 186 48 L186 112 Q158 126 134 110 Q110 94 78 108", 200.0, 800.0);
    b.t("M56 212 Q80 204 104 212", 500.0, 300.0);
    b.burst(1000.0);
    b.done(|| tr("view_day_closed").to_string())
}

fn padlock() -> Art {
    let mut b = B::new();
    b.fill("M74 116 H166 Q174 116 174 124 V188 Q174 196 166 196 H74 Q66 196 66 188 V124 Q66 116 74 116 Z", Tint::P, 200.0);
    b.group(G::Shackle, |b| b.s("M92 112 V84 Q92 54 120 54 Q148 54 148 84 V112", 0.0, 600.0));
    b.s("M72 112 H168 Q176 112 176 120 V188 Q176 196 168 196 H72 Q64 196 64 188 V120 Q64 112 72 112 Z", 200.0, 800.0);
    b.t("M114 146 C114 138 126 138 126 146 C126 154 114 154 114 146 Z", 800.0, 300.0);
    b.s("M120 154 L120 170", 950.0, 200.0);
    b.done(|| tr("art_lock").to_string())
}

fn empty_book() -> Art {
    let mut b = B::new();
    b.fill("M44 72 Q82 58 118 78 V186 Q82 166 44 180 Z", Tint::S, 200.0);
    b.s("M40 70 Q80 54 120 76 Q160 54 200 70 L200 182 Q160 166 120 188 Q80 166 40 182 Z", 0.0, 1000.0);
    b.s("M120 76 L120 188", 600.0, 400.0);
    b.t("M140 96 Q160 88 180 94", 900.0, 250.0);
    b.t("M140 116 Q160 108 180 114", 1000.0, 250.0);
    b.t("M140 136 Q156 130 170 134", 1100.0, 250.0);
    b.done(|| tr("art_empty_log").to_string())
}

fn notebook() -> Art {
    // A desk: an open planner, a pencil mid-word and a mug of tea.
    let mut b = B::new();
    b.t("M6 206 Q120 214 234 206", 0.0, 500.0);
    b.fade("M20 84 Q54 70 88 88 V186 Q54 170 20 182 Z", Tint::S, 260.0);
    b.s("M16 82 Q54 66 90 86 Q126 66 164 82 L164 186 Q126 170 90 190 Q54 170 16 186 Z", 100.0, 900.0);
    b.s("M90 86 L90 190", 600.0, 300.0);
    b.t("M28 104 L38 104 L38 114 L28 114 Z", 800.0, 200.0);
    b.t("M30 108 L33 112 L41 100", 1000.0, 180.0);
    b.t("M46 110 Q62 106 80 110", 900.0, 220.0);
    b.t("M28 128 L38 128 L38 138 L28 138 Z", 900.0, 200.0);
    b.t("M30 132 L33 136 L41 124", 1100.0, 180.0);
    b.t("M46 134 Q60 130 76 134", 1000.0, 220.0);
    b.t("M28 152 L38 152 L38 162 L28 162 Z", 1000.0, 200.0);
    b.t("M46 158 Q58 154 72 158", 1100.0, 220.0);
    b.t("M102 106 Q126 100 152 106", 1100.0, 260.0);
    b.t("M102 128 Q124 122 148 128", 1200.0, 260.0);
    b.t("M102 150 Q112 146 124 149", 1300.0, 200.0);
    b.group(G::Pencil, |b| {
        b.fade("M130 130 L168 92 L182 106 L144 144 Z", Tint::P, 1200.0);
        b.s("M126 150 L130 130 L168 92 L182 106 L144 144 Z", 1150.0, 500.0);
        b.t("M126 150 L136 140", 1450.0, 160.0);
        b.t("M160 100 L174 114", 1500.0, 160.0);
    });
    b.fade("M180 138 L184 186 Q185 194 194 194 L212 194 Q221 194 222 186 L226 138 Z", Tint::P, 700.0);
    b.s("M178 136 L182 186 Q183 196 194 196 L212 196 Q223 196 224 186 L228 136", 500.0, 600.0);
    b.t("M178 136 Q203 144 228 136", 800.0, 260.0);
    b.s("M226 150 Q240 150 238 164 Q236 178 222 176", 900.0, 300.0);
    b.group(G::Steam, |b| {
        b.t("M196 124 Q190 112 198 102 Q206 92 200 82", 1300.0, 420.0);
        b.t("M212 122 Q206 110 214 100 Q222 90 216 80", 1400.0, 420.0);
    });
    b.sparkle(44.0, 40.0, 10.0, Tint::T, 1600.0);
    b.sparkle(126.0, 32.0, 7.0, Tint::P, 1700.0);
    b.done(|| tr("art_notebook_pencil_and_tea").to_string())
}

fn hammock() -> Art {
    // A day off: someone dozing in a hammock under the sun.
    let mut b = B::new();
    b.fill("M180 46 Q180 28 198 28 Q216 28 216 46 Q216 64 198 64 Q180 64 180 46 Z", Tint::Sun, 700.0);
    b.s("M178 46 Q178 26 198 26 Q218 26 218 46 Q218 66 198 66 Q178 66 178 46 Z", 600.0, 500.0);
    for i in 0..8 {
        let a = i as f32 / 8.0 * std::f32::consts::TAU;
        let p = |r: f32| format!("{:.1} {:.1}", 198.0 + a.cos() * r, 46.0 + a.sin() * r);
        b.t(&format!("M{} L{}", p(24.0), p(32.0)), 900.0 + i as f32 * 50.0, 160.0);
    }
    b.t("M8 214 Q120 222 232 214", 0.0, 500.0);
    b.s("M40 214 L50 92", 100.0, 400.0);
    b.s("M200 214 L190 96", 160.0, 400.0);
    b.t("M28 214 L52 214", 300.0, 200.0);
    b.t("M188 214 L212 214", 340.0, 200.0);
    b.group(G::Sway, |b| {
        b.t("M50 100 L76 136", 500.0, 220.0);
        b.t("M190 104 L164 136", 540.0, 220.0);
        b.fill("M94 124 Q94 113 105 113 Q116 113 116 124 Q116 135 105 135 Q94 135 94 124 Z", Tint::Bg, 700.0);
        b.s("M92 124 Q92 111 105 111 Q118 111 118 124 Q118 137 105 137 Q92 137 92 124 Z", 650.0, 400.0);
        b.t("M99 123 Q103 127 107 123", 1050.0, 160.0);
        b.fade("M76 136 Q120 186 164 136 Q120 156 76 136 Z", Tint::P, 800.0);
        b.s("M74 136 Q120 188 166 136 Q120 158 74 136 Z", 700.0, 600.0);
        b.t("M150 140 Q156 128 164 132", 1000.0, 200.0);
    });
    b.over = true;
    for (i, (x, y, k, d)) in [(120.0, 98.0, 8.0, 1300.0), (134.0, 80.0, 11.0, 1450.0), (152.0, 58.0, 14.0, 1600.0)].into_iter().enumerate() {
        b.group(G::Z(i as u8), |b| b.t(&format!("M{x} {y} L{} {y} L{x} {} L{} {}", x + k, y + k, x + k, y + k), d, 260.0));
    }
    b.over = false;
    b.done(|| tr("art_day_off_hammock_and_sun").to_string())
}

fn bowl() -> Art {
    let mut b = B::new();
    b.fill("M56 124 Q60 188 120 190 Q180 188 184 124 Z", Tint::P, 200.0);
    b.s("M50 122 L190 122 Q186 190 120 192 Q54 190 50 122 Z", 0.0, 800.0);
    b.s("M92 196 L148 196", 500.0, 250.0);
    b.s("M146 116 L196 40", 700.0, 350.0);
    b.s("M160 118 L206 50", 780.0, 350.0);
    b.group(G::Steam, |b| {
        b.t("M88 108 Q80 94 90 82 Q100 70 92 56", 900.0, 500.0);
        b.t("M112 106 Q104 90 114 78 Q124 66 116 52", 1000.0, 500.0);
    });
    b.done(|| tr("config_lunch").to_string())
}

/// An arc around the wagging hand's wrist at radius `r` between `a0`..`a1` degrees from
/// vertical: farther out than any point of the hand, so the swing never crosses it.
fn wrist_arc(r: f32, a0: f32, a1: f32) -> String {
    let (wx, wy) = (114.0_f32, 222.0_f32);
    let pt = |rr: f32, a: f32| {
        let t = a.to_radians();
        (wx + rr * t.sin(), wy - rr * t.cos())
    };
    let (x0, y0) = pt(r, a0);
    let (x1, y1) = pt(r, a1);
    let (cx, cy) = pt(r / ((a1 - a0) / 2.0).to_radians().cos(), (a0 + a1) / 2.0);
    format!("M{x0:.1} {y0:.1} Q{cx:.1} {cy:.1} {x1:.1} {y1:.1}")
}

fn finger_wag() -> Art {
    // One closed silhouette (finger and fist), drawn around x=128 and shifted left so the
    // swing is centred.
    let hand = "M98 134 L98 58 Q98 42 110 42 Q122 42 122 58 L122 120 Q126 112 136 113 Q146 114 147 124 \
        Q151 116 160 118 Q169 121 169 131 Q177 128 180 137 Q182 144 180 152 L178 178 \
        Q174 206 140 208 Q106 209 96 188 L90 160 Q88 146 98 134 Z";
    let cuff = "M110 204 L108 228 L154 228 L152 202";
    let mut b = B::new();
    b.group(G::Wag, |b| {
        b.shift = -14.0;
        b.fade(&format!("{cuff} Z"), Tint::S, 260.0);
        b.s(cuff, 380.0, 320.0);
        b.fade(hand, Tint::P, 160.0);
        b.s(hand, 0.0, 620.0);
        b.t("M104 56 Q110 51 116 56", 520.0, 160.0);
        b.t("M147 124 L148 144", 560.0, 160.0);
        b.t("M169 131 L169 150", 600.0, 160.0);
        b.t("M92 164 Q106 176 128 168 Q140 162 136 150", 620.0, 260.0);
        b.shift = 0.0;
    });
    b.group(G::ArcsL, |b| {
        b.still(&wrist_arc(194.0, -35.0, -24.0));
        b.still(&wrist_arc(208.0, -32.0, -26.0));
    });
    b.group(G::ArcsR, |b| {
        b.still(&wrist_arc(194.0, 12.0, 23.0));
        b.still(&wrist_arc(208.0, 15.0, 21.0));
    });
    b.done(|| tr("art_nope_a_wagging_finger").to_string())
}

fn stretch() -> Art {
    let mut b = B::new();
    b.fill("M106 108 Q120 100 134 108 L131 164 L109 164 Z", Tint::P, 300.0);
    b.s(&blob(120.0, 76.0, 20.0), 0.0, 500.0);
    b.s("M120 96 L120 164", 300.0, 300.0);
    b.group(G::Arms, |b| {
        b.s("M110 112 Q92 84 80 52", 500.0, 350.0);
        b.s("M130 112 Q148 84 160 52", 560.0, 350.0);
        b.t("M80 52 L72 44 M80 52 L84 42", 820.0, 200.0);
        b.t("M160 52 L168 44 M160 52 L156 42", 860.0, 200.0);
    });
    b.s("M120 164 L102 214", 650.0, 300.0);
    b.s("M120 164 L138 214", 700.0, 300.0);
    b.t("M76 218 Q120 226 164 218", 900.0, 300.0);
    b.group(G::Reach, |b| {
        b.t("M58 70 Q48 56 58 42", 1100.0, 250.0);
        b.t("M182 70 Q192 56 182 42", 1150.0, 250.0);
    });
    b.done(|| tr("art_stretch").to_string())
}

fn water_glass() -> Art {
    let mut b = B::new();
    b.fill("M92 112 Q106 104 120 112 Q134 120 148 112 L141 198 Q140 204 134 204 L106 204 Q100 204 99 198 Z", Tint::P, 300.0);
    b.s("M84 58 L96 200 Q98 210 108 210 L132 210 Q142 210 144 200 L156 58", 0.0, 800.0);
    b.t("M84 58 Q120 66 156 58", 200.0, 300.0);
    b.t("M92 112 Q106 104 120 112 Q134 120 148 112", 600.0, 400.0);
    b.s("M138 36 L126 160", 800.0, 300.0);
    b.s("M138 36 L166 26", 950.0, 200.0);
    b.group(G::Bubbles, |b| {
        b.t(&blob(112.0, 170.0, 5.0), 1100.0, 200.0);
        b.t(&blob(128.0, 148.0, 4.0), 1200.0, 200.0);
        b.t(&blob(116.0, 132.0, 3.0), 1300.0, 200.0);
    });
    b.done(|| tr("art_a_glass_of_water").to_string())
}

fn trophy() -> Art {
    let mut b = B::new();
    b.fill("M88 56 L152 56 L148 104 Q144 132 120 136 Q96 132 92 104 Z", Tint::P, 300.0);
    b.fill("M92 176 L148 176 L148 198 L92 198 Z", Tint::S, 500.0);
    b.s("M86 54 L154 54 L150 104 Q146 134 120 138 Q94 134 90 104 Z", 0.0, 800.0);
    b.s("M88 66 Q62 66 66 88 Q70 104 92 104", 400.0, 400.0);
    b.s("M152 66 Q178 66 174 88 Q170 104 148 104", 450.0, 400.0);
    b.s("M112 138 L110 164 L130 164 L128 138", 700.0, 300.0);
    b.s("M104 164 L136 164 L140 176 L100 176 Z", 800.0, 300.0);
    b.s("M92 176 L148 176 L148 198 L92 198 Z", 900.0, 400.0);
    b.fill("M120 76 Q122 88 132 90 Q122 92 120 104 Q118 92 108 90 Q118 88 120 76 Z", Tint::T, 1200.0);
    b.burst(1300.0);
    b.done(|| tr("art_trophy").to_string())
}

#[derive(Clone, Copy)]
#[repr(u8)]
enum A {
    Alarm,
    Tea,
    Check,
    Flag,
    Padlock,
    Book,
    Notebook,
    Hammock,
    Bowl,
    Finger,
    Stretch,
    Glass,
    Trophy,
}

fn arts() -> &'static [Art] {
    static ARTS: OnceLock<Vec<Art>> = OnceLock::new();
    ARTS.get_or_init(|| {
        vec![
            alarm_clock(),
            tea_cup(),
            check_stamp(),
            finish_flag(),
            padlock(),
            empty_book(),
            notebook(),
            hammock(),
            bowl(),
            finger_wag(),
            stretch(),
            water_glass(),
            trophy(),
        ]
    })
}

/// The pictures of a moment (the web's `DOODLES`).
fn set_for(kind: &str) -> &'static [A] {
    match kind {
        "nope" => &[A::Finger],
        "break" => &[A::Tea, A::Stretch, A::Glass],
        "block" => &[A::Check, A::Trophy],
        "day" => &[A::Flag, A::Trophy],
        "access" | "lock" => &[A::Padlock],
        "empty" => &[A::Book],
        "idle" => &[A::Notebook],
        "rest" => &[A::Hammock],
        "lunch" => &[A::Bowl],
        "segment" => &[A::Bowl, A::Stretch, A::Tea],
        "prep" => &[A::Hammock, A::Tea],
        "ask" => &[A::Tea, A::Notebook],
        _ => &[A::Alarm],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_picture_parses_into_something_drawn() {
        for a in arts() {
            assert!(!a.elems.is_empty());
            assert!(a.draw_ms > 500.0 && a.draw_ms < 3000.0, "{}", a.draw_ms);
            for e in &a.elems {
                assert!(e.clean.iter().any(|s| !s.runs.is_empty()));
                assert_eq!(e.frames.len(), VARIANTS + 1);
                for p in e.clean.iter().flat_map(|s| s.runs.iter().flatten()) {
                    assert!((-20.0..=260.0).contains(&p.x) && (-20.0..=260.0).contains(&p.y), "{p:?}");
                }
            }
        }
    }

    #[test]
    fn paths_parse_like_svg() {
        let s = parse("M10 20 H30 V40 L50 60 Q60 70 80 90 C1 2 3 4 5 6 Z M1 1 L2 2");
        assert_eq!(s.len(), 2);
        assert!(s[0].closed && !s[1].closed);
        assert_eq!(s[0].segs.len(), 5);
        assert!(matches!(s[0].segs[1], Seg::Line(p) if p == pos2(30.0, 40.0)));
    }

    #[test]
    fn keyframes_ease_between_stops() {
        let v = keyframes(0.5, &[(0.0, [0.0]), (1.0, [10.0])], linear);
        assert!((v[0] - 5.0).abs() < 1e-4);
        assert!((ease(1.0) - 1.0).abs() < 1e-3 && ease(0.0).abs() < 1e-3);
        let m = Affine::about(pos2(10.0, 0.0), Affine::rotate(std::f32::consts::PI));
        let p = m.apply(pos2(20.0, 0.0));
        assert!((p.x - 0.0).abs() < 1e-3 && p.y.abs() < 1e-3);
    }
}
