//! The timer's dial — the ring with the time in it — and the presses under it, drawn as the web
//! UI and the phone draw them.

use std::f32::consts::{PI, TAU};
use std::time::Duration;

use egui::epaint::text::VariationCoords;
use egui::epaint::{PathShape, PathStroke};
use egui::text::LayoutJob;
use egui::{Align, Color32, FontId, Id, Pos2, Rect, Sense, Shape, Stroke, TextFormat, Ui, Vec2};
use clockmanage_core::i18n::tr;
use nikgob_md3e::components::{anim, Menu, MenuItem};
use nikgob_md3e::{Animated, Icon, Theme, TypeStyle};

use super::btn::{self, Big, Look, Spec};

/// The ring's state between frames: the progress shown and the wave's height ease towards
/// theirs, the wave's phase moves only while it runs.
#[derive(Clone, Copy, Default)]
struct RingState {
    shown: f32,
    amp: f32,
    phase: f32,
    last: f64,
    init: bool,
}

/// The ring (Material 3 Expressive's wavy circular progress): the part done is a wave that
/// travels while the timer runs and flattens when it stands, the rest a flat track after a gap
/// on both sides. Measures as the web's 200-unit dial: radius 88, stroke 7, 22 waves.
pub fn ring(ui: &Ui, rect: Rect, frac: f32, running: bool, wave: Color32, track: Color32) {
    let ctx = ui.ctx();
    let id = Id::new("cm-today-ring");
    let now = ctx.input(|i| i.time);
    let reduced = Theme::get(ctx).reduced_motion;
    // A window behind others keeps its wave still (and the GPU idle), as the web UI does.
    let awake = ctx.input(|i| i.viewport().focused.unwrap_or(true));
    let frac = frac.clamp(0.0, 1.0);
    let target_amp = if running && !reduced { 1.0 } else { 0.0 };
    let mut st: RingState = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    if !st.init {
        st = RingState { shown: frac, amp: target_amp, phase: 0.0, last: now, init: true };
    }
    let dt = ((now - st.last) * 1000.0).clamp(0.0, 64.0) as f32;
    st.last = now;
    let k = if reduced { 1.0 } else { 1.0 - 0.001_f32.powf(dt / 600.0) };
    let diff = frac - st.shown;
    st.shown += diff * if diff.abs() > 0.5 { 1.0 } else { k };
    st.amp += (target_amp - st.amp) * k;
    if !reduced && awake {
        st.phase = (st.phase + dt * 0.0022) % (TAU / 6.0);
    }
    ctx.data_mut(|d| d.insert_temp(id, st));

    let unit = rect.width() / 200.0;
    let c = rect.center();
    let r = 88.0 * unit;
    let sw = 7.0 * unit;
    let p = st.shown;
    let painter = ui.painter();
    let at = |a: f32, rr: f32| Pos2::new(c.x + rr * a.sin(), c.y - rr * a.cos());
    let line = |pts: Vec<Pos2>, color: Color32| {
        let (first, last) = (pts[0], pts[pts.len() - 1]);
        painter.add(Shape::Path(PathShape::line(pts, PathStroke::new(sw, color))));
        painter.circle_filled(first, sw * 0.5, color);
        painter.circle_filled(last, sw * 0.5, color);
    };
    // The track: flat, after the part done, with a gap on both sides.
    let gap = if p > 0.001 && p < 0.999 { 0.09 } else { 0.0 };
    let (a0, a1) = (p * TAU + gap, TAU - gap);
    if a1 - a0 > 6.2 {
        painter.circle_stroke(c, r, Stroke::new(sw, track));
    } else if a1 - a0 > 0.01 {
        let n = ((a1 - a0) / (PI / 180.0)).ceil().max(2.0) as usize;
        line((0..=n).map(|i| at(a0 + (a1 - a0) * i as f32 / n as f32, r)).collect(), track);
    }
    if p > 0.001 {
        let end = p * TAU;
        let n = ((end / (PI / 180.0)).ceil() as usize).max(8);
        let amp = st.amp * 1.9 * unit;
        let pts = (0..=n)
            .map(|i| {
                let a = end * i as f32 / n as f32;
                // The wave tapers at both ends, so the round caps stay on the track.
                let taper = (a / 0.35).min((end - a) / 0.35).min(1.0);
                at(a, r + amp * taper * (a * 22.0 - st.phase * 6.0).sin())
            })
            .collect();
        line(pts, wave);
    }
    let moving = (frac - st.shown).abs() > 0.0005 || (target_amp - st.amp).abs() > 0.01 || (target_amp > 0.0 && awake);
    if moving {
        // 30 frames a second are plenty for the wave.
        ctx.request_repaint_after(Duration::from_millis(33));
    }
}

/// What the dial says: the state in small capitals over the time.
pub struct Face<'a> {
    pub state: &'a str,
    pub big: &'a str,
    /// The plan's hours ("5 ч 30 мин") instead of a time: a smaller line.
    pub small: bool,
    pub color: Color32,
    pub big_color: Color32,
    /// Paused: the time is dimmer.
    pub big_alpha: f32,
    /// Over its time: the time breathes.
    pub pulse: bool,
}

/// The time's digits that changed slide in from above (the web's `digit` tick).
#[derive(Clone, Default)]
struct Ticks {
    text: String,
    /// When each character last changed.
    at: Vec<f64>,
}

pub fn face(ui: &Ui, rect: Rect, f: &Face<'_>) {
    let ctx = ui.ctx();
    let now = ctx.input(|i| i.time);
    let reduced = Theme::get(ctx).reduced_motion;
    let scale = (rect.width() / 340.0).clamp(0.6, 1.0);
    let (size, lh) = if f.small { (44.0 * scale, 52.0 * scale) } else { (76.0 * scale, 80.0 * scale) };
    let state_style = TypeStyle::new(12.0, 16.0, 600, 0.8);
    let total = 16.0 + 4.0 + lh;
    let top = rect.center().y - total * 0.5;
    let painter = ui.painter();
    if !f.state.is_empty() {
        let g = painter.layout_job(state_style.job(f.state.to_uppercase(), f.color.gamma_multiply(0.8)));
        painter.galley(Pos2::new(rect.center().x - g.size().x * 0.5, top + 8.0 - g.size().y * 0.5), g, f.color);
    }
    // Light digits in the display cut (weight 300), tight like the web's display face.
    let pulse = if f.pulse && !reduced { 1.0 + 0.04 * (0.5 - 0.5 * ((now as f32) * TAU / 2.6).cos()) } else { 1.0 };
    let color = f.big_color.gamma_multiply(f.big_alpha);
    let fmt = TextFormat {
        font_id: FontId::new(size * pulse, nikgob_md3e::typography::family_for(300, size)),
        coords: VariationCoords::new([(b"wght", 300.0), (b"opsz", 36.0)]),
        color,
        valign: Align::Center,
        ..Default::default()
    };
    let spacing = -1.5 * scale;
    let id = Id::new("cm-today-digits");
    let mut ticks: Ticks = ctx.data(|d| d.get_temp(id)).unwrap_or_default();
    let chars: Vec<char> = f.big.chars().collect();
    if ticks.text != f.big {
        let old: Vec<char> = ticks.text.chars().collect();
        // Only a running time ticks digit by digit; anything else just shows.
        let same_shape = old.len() == chars.len() && chars.first().is_some_and(char::is_ascii_digit);
        ticks.at = (0..chars.len()).map(|i| if same_shape && old[i] != chars[i] { now } else if same_shape { ticks.at.get(i).copied().unwrap_or(-10.0) } else { -10.0 }).collect();
        ticks.text = f.big.to_owned();
    }
    let cy = top + 20.0 + lh * 0.5;
    let glyphs: Vec<_> = chars.iter().map(|ch| painter.layout_job(LayoutJob::single_section(ch.to_string(), fmt.clone()))).collect();
    let total_w: f32 = glyphs.iter().map(|g| g.size().x).sum::<f32>() + spacing * glyphs.len().saturating_sub(1) as f32;
    let mut x = rect.center().x - total_w * 0.5;
    let mut animating = false;
    for (i, g) in glyphs.into_iter().enumerate() {
        let w = g.size().x;
        let t = ((now - ticks.at.get(i).copied().unwrap_or(-10.0)) / 0.32) as f32;
        let (dy, a) = if t < 1.0 && !reduced {
            animating = true;
            // cubic-bezier(.05, .7, .1, 1), roughly: fast in, long settle.
            let e = 1.0 - (1.0 - t.max(0.0)).powi(4);
            (-0.35 * g.size().y * (1.0 - e), e)
        } else {
            (0.0, 1.0)
        };
        let h = g.size().y;
        painter.galley_with_override_text_color(Pos2::new(x, cy - h * 0.5 + dy), g, color.gamma_multiply(a));
        x += w + spacing;
    }
    ctx.data_mut(|d| d.insert_temp(id, ticks));
    if animating || (f.pulse && !reduced) {
        ctx.request_repaint();
    }
}

/// Where a press goes: the big one(s) on top, a row under them, the rest in "⋯".
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Slot {
    Main,
    Row,
    More,
}

/// One press under the dial.
pub struct Ctl {
    /// Stays the same while the button does (pause ↔ resume is one button).
    pub key: String,
    pub label: String,
    pub icon: Icon,
    pub look: Look,
    /// The size of a main press (the row and the menu have their own).
    pub big: Big,
    pub slot: Slot,
}

const GAP: f32 = 12.0;
/// At most this many presses in the row; the rest go to "⋯".
const ROW_MAX: usize = 3;

/// The presses laid out: rows of main ones (indices, row width), the row with its button size
/// and widths, and what went to "⋯".
struct Lay {
    mains: Vec<(Vec<usize>, f32)>,
    row: Vec<usize>,
    row_big: Big,
    row_w: Vec<f32>,
    more: Vec<usize>,
}

fn lay(ui: &Ui, items: &[Ctl], width: f32) -> Lay {
    let mut mains: Vec<(Vec<usize>, f32)> = vec![];
    for (i, c) in items.iter().enumerate().filter(|(_, c)| c.slot == Slot::Main) {
        let w = btn::width(ui, &c.label, true, c.big, c.look).min(width);
        match mains.last_mut() {
            Some((row, rw)) if *rw + GAP + w <= width => {
                row.push(i);
                *rw += GAP + w;
            }
            _ => mains.push((vec![i], w)),
        }
    }
    let mut row: Vec<usize> = items.iter().enumerate().filter(|(_, c)| c.slot == Slot::Row).map(|(i, _)| i).collect();
    let mut more: Vec<usize> = items.iter().enumerate().filter(|(_, c)| c.slot == Slot::More).map(|(i, _)| i).collect();
    while row.len() > ROW_MAX {
        if let Some(i) = row.pop() {
            more.insert(0, i);
        }
    }
    // The row at the large size, then the medium one; what still doesn't fit moves to "⋯".
    loop {
        for big in [Big::Lg, Big::M] {
            let natural: Vec<f32> = row.iter().map(|&i| btn::width(ui, &items[i].label, true, big, items[i].look)).collect();
            let more_w = if more.is_empty() { 0.0 } else { big.height() + GAP };
            let gaps = GAP * row.len().saturating_sub(1) as f32;
            let room = width - more_w - gaps;
            let widest = natural.iter().copied().fold(0.0, f32::max);
            // Equal widths read as one group; natural ones when equal ones would be too wide.
            if widest * row.len() as f32 <= room {
                return Lay { mains, row_w: vec![widest; row.len()], row, row_big: big, more };
            }
            if natural.iter().sum::<f32>() <= room {
                return Lay { mains, row_w: natural, row, row_big: big, more };
            }
        }
        match row.pop() {
            Some(i) => more.insert(0, i),
            None => return Lay { mains, row, row_big: Big::Lg, row_w: vec![], more },
        }
    }
}

/// How tall the presses are in `width`.
pub fn height(ui: &Ui, items: &[Ctl], width: f32) -> f32 {
    let l = lay(ui, items, width);
    let mut hs: Vec<f32> = l.mains.iter().map(|(r, _)| r.iter().map(|&i| items[i].big.height()).fold(0.0, f32::max)).collect();
    if !l.row.is_empty() || !l.more.is_empty() {
        hs.push(l.row_big.height());
    }
    hs.iter().sum::<f32>() + GAP * hs.len().saturating_sub(1) as f32
}

/// The presses, centred: the main ones, one row under them, the rare ones in a "⋯" menu at its
/// end. `card`: the coloured card's background and text, whose pair the buttons take.
/// `shaking`: when a button was last shaken off (a click too soon after the buttons changed).
/// Returns the index clicked or picked.
pub fn controls(ui: &mut Ui, items: &[Ctl], card: Option<(Color32, Color32)>, shaking: &dyn Fn(&str) -> Option<f64>) -> Option<usize> {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let now = ctx.input(|i| i.time);
    let pass = ctx.cumulative_pass_nr();
    let width = ui.available_width();
    let l = lay(ui, items, width);
    let h = height(ui, items, width);
    let (area, _) = ui.allocate_exact_size(Vec2::new(width, h), Sense::hover());
    let base = Id::new("cm-today-ctl");
    // A press anywhere: the others lean away a little.
    let down_before: bool = ctx.data(|d| d.get_temp(base.with("down"))).unwrap_or(false);
    let mut down_now = false;
    let mut clicked = None;
    // Springs in when it wasn't there the frame before, leans away from a pressed neighbour,
    // shakes off a click that came too soon: (scale, opacity, sideways).
    let motion = |id: Id, key: &str| -> (f32, f32, f32) {
        let seen = id.with("seen");
        let fresh = ctx.data(|d| d.get_temp::<u64>(seen)).is_none_or(|p| p + 1 < pass);
        ctx.data_mut(|d| d.insert_temp(seen, pass));
        let enter = id.with("enter");
        if fresh {
            ctx.data_mut(|d| d.remove::<Animated<f32>>(enter));
            anim::fraction_starts_at(&ctx, enter, 0.0);
        }
        let e = anim::fraction(&ctx, enter, 1.0, theme.motion.fast_spatial);
        let pressed_here = ctx.read_response(id).is_some_and(|r| r.is_pointer_button_down_on());
        let lean = anim::fraction(&ctx, id.with("lean"), if down_before && !pressed_here { 1.0 } else { 0.0 }, theme.motion.fast_spatial);
        let dx = shaking(key).map_or(0.0, |t| {
            let t = ((now - t) / 0.24) as f32;
            if (0.0..1.0).contains(&t) {
                ctx.request_repaint();
                -4.0 * (t * TAU).sin()
            } else {
                0.0
            }
        });
        ((0.7 + 0.3 * e) * (1.0 - 0.03 * lean), e, dx)
    };
    let mut y = area.top();
    for (row, rw) in &l.mains {
        let rh = row.iter().map(|&i| items[i].big.height()).fold(0.0, f32::max);
        let mut x = area.center().x - rw * 0.5;
        for &i in row {
            let c = &items[i];
            let w = btn::width(ui, &c.label, true, c.big, c.look).min(width);
            let rect = Rect::from_min_size(Pos2::new(x, y + (rh - c.big.height()) * 0.5), Vec2::new(w, c.big.height()));
            x += w + GAP;
            let id = base.with(&c.key);
            let (scale, alpha, dx) = motion(id, &c.key);
            let mut spec = Spec::new(id, &c.label, c.big, c.look, btn::colors(c.look, &theme.scheme, card)).icon(c.icon);
            (spec.scale, spec.alpha, spec.dx) = (scale, alpha, dx);
            let r = btn::paint(ui, rect, spec);
            down_now |= r.is_pointer_button_down_on();
            if r.clicked() {
                clicked = Some(i);
            }
        }
        y += rh + GAP;
    }
    if !l.row.is_empty() || !l.more.is_empty() {
        let big = l.row_big;
        let more_w = if l.more.is_empty() { 0.0 } else { big.height() };
        let n = l.row.len() + usize::from(!l.more.is_empty());
        let total = l.row_w.iter().sum::<f32>() + more_w + GAP * n.saturating_sub(1) as f32;
        let mut x = area.center().x - total * 0.5;
        for (k, &i) in l.row.iter().enumerate() {
            let c = &items[i];
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::new(l.row_w[k], big.height()));
            x += l.row_w[k] + GAP;
            let id = base.with(&c.key);
            let (scale, alpha, dx) = motion(id, &c.key);
            let mut spec = Spec::new(id, &c.label, big, c.look, btn::colors(c.look, &theme.scheme, card)).icon(c.icon);
            (spec.scale, spec.alpha, spec.dx) = (scale, alpha, dx);
            let r = btn::paint(ui, rect, spec);
            down_now |= r.is_pointer_button_down_on();
            if r.clicked() {
                clicked = Some(i);
            }
        }
        if !l.more.is_empty() {
            // "⋯": a round button as tall as the row; its menu holds the rare presses.
            let rect = Rect::from_min_size(Pos2::new(x, y), Vec2::splat(big.height()));
            let id = base.with("more");
            let label = tr("today_more");
            let (scale, alpha, _) = motion(id, "more");
            let mut spec = Spec::new(id, "", big, Look::Outlined, btn::colors(Look::Outlined, &theme.scheme, card)).icon(Icon::MoreHoriz);
            (spec.scale, spec.alpha) = (scale, alpha);
            let r = btn::paint(ui, rect, spec).on_hover_text(label);
            r.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
            down_now |= r.is_pointer_button_down_on();
            let mut menu = Menu::new(base.with("more-menu")).align_right(true);
            for &i in &l.more {
                menu = menu.item(MenuItem::new(items[i].label.clone()).icon(items[i].icon));
            }
            if let Some(k) = menu.attach(&r) {
                clicked = l.more.get(k).copied();
            }
        }
    }
    ctx.data_mut(|d| d.insert_temp(base.with("down"), down_now));
    clicked
}
