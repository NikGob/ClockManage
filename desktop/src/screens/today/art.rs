//! Hand-drawn pictures in the dial, the web UI's doodles: an alarm clock ringing when a break is
//! over, a bowl at lunch, a desk with a planner before the day, a hammock on a day off, a flag or
//! a trophy when the day is done. SVG in the card's own colours (ink in its text colour, soft
//! fills mixed into its background), with the web's crunchy hand-drawn texture. They pop in,
//! play their one-shot motion (the clock rings, the z's rise), then float; a click pokes them.

use std::f32::consts::TAU;
use std::fmt::Write;

use egui::epaint::{Mesh, Vertex};
use egui::load::TexturePoll;
use egui::{emath::Rot2, Color32, Id, Pos2, Rect, Sense, Shape, Ui, Vec2};
use nikgob_md3e::{lerp_color, Theme};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Art {
    /// The break is over: an alarm clock rings.
    Await,
    Lunch,
    /// The day is done: a finish flag (false) or a trophy (true).
    Day(bool),
    /// Before the day starts: a planner, a pencil and tea.
    Idle,
    /// A day off: a hammock under the sun.
    Rest,
}

/// The card's colours the picture is drawn in.
#[derive(Clone, Copy, PartialEq)]
pub struct Ink {
    pub fg: Color32,
    pub bg: Color32,
    pub tertiary: Color32,
}

#[derive(Clone, Copy, PartialEq)]
enum Motion {
    Still,
    /// The ringing clock: shakes about its foot.
    Shake,
    /// The sound waves beside it swell.
    Waves,
    /// One of the z's over the sleeper, rising in turn.
    Zzz(u8),
}

struct Layer {
    body: String,
    filtered: bool,
    motion: Motion,
}

fn hex(c: Color32) -> String {
    format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b())
}

/// The fills, as the web UI mixes them on its timer card.
struct Pal {
    ink: String,
    p: String,
    t: String,
    s: String,
    bg: String,
    sun: String,
}

impl Pal {
    fn of(k: Ink) -> Self {
        Self {
            ink: hex(k.fg),
            p: hex(lerp_color(k.bg, k.fg, 0.22)),
            t: hex(lerp_color(k.bg, k.tertiary, 0.40)),
            s: hex(lerp_color(k.bg, k.fg, 0.14)),
            bg: hex(k.bg),
            sun: hex(lerp_color(k.bg, Color32::from_rgb(0xf5, 0xc0, 0x4a), 0.75)),
        }
    }
}

/// Paths of one layer: ink strokes (thick or thin) and flat fills.
struct Draw<'a> {
    pal: &'a Pal,
    out: String,
}

impl Draw<'_> {
    fn s(&mut self, d: &str) -> &mut Self {
        let _ = write!(self.out, r#"<path d="{d}" fill="none" stroke="{}" stroke-width="5" stroke-linecap="round" stroke-linejoin="round"/>"#, self.pal.ink);
        self
    }
    fn thin(&mut self, d: &str) -> &mut Self {
        let _ = write!(self.out, r#"<path d="{d}" fill="none" stroke="{}" stroke-width="3.5" stroke-linecap="round" stroke-linejoin="round"/>"#, self.pal.ink);
        self
    }
    fn fill(&mut self, d: &str, color: &str) -> &mut Self {
        let _ = write!(self.out, r#"<path d="{d}" fill="{color}"/>"#);
        self
    }
    fn sparkle(&mut self, x: f32, y: f32, r: f32, color: &str) -> &mut Self {
        let k = r * 0.18;
        let d = format!(
            "M{x} {} Q{} {} {} {y} Q{} {} {x} {} Q{} {} {} {y} Q{} {} {x} {} Z",
            y - r,
            x + k,
            y - k,
            x + r,
            x + k,
            y + k,
            y + r,
            x - k,
            y + k,
            x - r,
            x - k,
            y - k,
            y - r
        );
        self.fill(&d, color)
    }
    /// Rays and sparkles around a finished thing.
    fn burst(&mut self) -> &mut Self {
        for i in 0..10 {
            let a = i as f32 / 10.0 * TAU + 0.2;
            let r1 = 96.0 + (i % 2) as f32 * 6.0;
            let r2 = r1 + 16.0 + (i % 3) as f32 * 4.0;
            let d = format!("M{:.1} {:.1} L{:.1} {:.1}", 120.0 + a.cos() * r1, 120.0 + a.sin() * r1, 120.0 + a.cos() * r2, 120.0 + a.sin() * r2);
            self.thin(&d);
        }
        let (t, p) = (self.pal.t.clone(), self.pal.p.clone());
        self.sparkle(28.0, 46.0, 12.0, &t).sparkle(212.0, 62.0, 9.0, &p).sparkle(204.0, 206.0, 13.0, &t).sparkle(32.0, 196.0, 8.0, &p)
    }
    fn take(&mut self) -> String {
        std::mem::take(&mut self.out)
    }
}

fn layers(art: Art, pal: &Pal) -> Vec<Layer> {
    let mut d = Draw { pal, out: String::new() };
    let (p, t, s, bg, sun) = (pal.p.clone(), pal.t.clone(), pal.s.clone(), pal.bg.clone(), pal.sun.clone());
    let layer = |body: String, motion: Motion| Layer { body, filtered: !matches!(motion, Motion::Zzz(_)), motion };
    match art {
        Art::Await => {
            d.fill("M60 64 C46 78 46 98 62 108 L98 72 C88 58 72 54 60 64 Z", &p)
                .fill("M180 64 C194 78 194 98 178 108 L142 72 C152 58 168 54 180 64 Z", &p)
                .s("M58 62 C44 76 44 98 60 108 L96 72 C86 58 70 54 58 62 Z")
                .s("M182 62 C196 76 196 98 180 108 L144 72 C154 58 170 54 182 62 Z")
                .s("M120 46 L120 30")
                .s("M113 24 C113 18 127 18 127 24 C127 31 113 31 113 24 Z")
                .fill("M122 62 C164 60 196 94 194 134 C196 176 162 206 120 204 C78 206 46 174 48 132 C46 92 80 60 122 62 Z", &bg)
                .s("M120 60 C162 58 194 92 192 132 C194 174 160 204 118 202 C76 204 44 172 46 130 C44 90 78 58 124 60")
                .thin("M120 78 L120 88")
                .thin("M176 132 L166 132")
                .thin("M120 186 L120 176")
                .thin("M64 132 L74 132")
                .s("M120 134 L120 98")
                .s("M120 134 L144 148")
                .s("M76 190 L60 212")
                .s("M164 190 L180 212");
            let clock = d.take();
            d.thin("M30 116 Q20 132 30 148").thin("M14 104 Q0 132 14 160").thin("M210 116 Q220 132 210 148").thin("M226 104 Q240 132 226 160");
            vec![layer(clock, Motion::Shake), layer(d.take(), Motion::Waves)]
        }
        Art::Lunch => {
            d.fill("M56 124 Q60 188 120 190 Q180 188 184 124 Z", &p)
                .s("M50 122 L190 122 Q186 190 120 192 Q54 190 50 122 Z")
                .s("M92 196 L148 196")
                .s("M146 116 L196 40")
                .s("M160 118 L206 50")
                .thin("M88 108 Q80 94 90 82 Q100 70 92 56")
                .thin("M112 106 Q104 90 114 78 Q124 66 116 52");
            vec![layer(d.take(), Motion::Still)]
        }
        Art::Day(false) => {
            d.fill("M82 48 Q112 34 136 50 Q160 66 186 52 V114 Q160 128 136 112 Q112 96 82 110 Z", &p)
                .s("M78 210 L78 36")
                .s("M78 44 Q110 30 134 46 Q158 62 186 48 L186 112 Q158 126 134 110 Q110 94 78 108")
                .thin("M56 212 Q80 204 104 212")
                .burst();
            vec![layer(d.take(), Motion::Still)]
        }
        Art::Day(true) => {
            d.fill("M88 56 L152 56 L148 104 Q144 132 120 136 Q96 132 92 104 Z", &p)
                .fill("M92 176 L148 176 L148 198 L92 198 Z", &s)
                .s("M86 54 L154 54 L150 104 Q146 134 120 138 Q94 134 90 104 Z")
                .s("M88 66 Q62 66 66 88 Q70 104 92 104")
                .s("M152 66 Q178 66 174 88 Q170 104 148 104")
                .s("M112 138 L110 164 L130 164 L128 138")
                .s("M104 164 L136 164 L140 176 L100 176 Z")
                .s("M92 176 L148 176 L148 198 L92 198 Z")
                .fill("M120 76 Q122 88 132 90 Q122 92 120 104 Q118 92 108 90 Q118 88 120 76 Z", &t)
                .burst();
            vec![layer(d.take(), Motion::Still)]
        }
        Art::Idle => {
            d.thin("M6 206 Q120 214 234 206")
                .fill("M20 84 Q54 70 88 88 V186 Q54 170 20 182 Z", &s)
                .s("M16 82 Q54 66 90 86 Q126 66 164 82 L164 186 Q126 170 90 190 Q54 170 16 186 Z")
                .s("M90 86 L90 190")
                .thin("M28 104 L38 104 L38 114 L28 114 Z")
                .thin("M30 108 L33 112 L41 100")
                .thin("M46 110 Q62 106 80 110")
                .thin("M28 128 L38 128 L38 138 L28 138 Z")
                .thin("M30 132 L33 136 L41 124")
                .thin("M46 134 Q60 130 76 134")
                .thin("M28 152 L38 152 L38 162 L28 162 Z")
                .thin("M46 158 Q58 154 72 158")
                .thin("M102 106 Q126 100 152 106")
                .thin("M102 128 Q124 122 148 128")
                .thin("M102 150 Q112 146 124 149")
                .fill("M130 130 L168 92 L182 106 L144 144 Z", &p)
                .s("M126 150 L130 130 L168 92 L182 106 L144 144 Z")
                .thin("M126 150 L136 140")
                .thin("M160 100 L174 114")
                .fill("M180 138 L184 186 Q185 194 194 194 L212 194 Q221 194 222 186 L226 138 Z", &p)
                .s("M178 136 L182 186 Q183 196 194 196 L212 196 Q223 196 224 186 L228 136")
                .thin("M178 136 Q203 144 228 136")
                .s("M226 150 Q240 150 238 164 Q236 178 222 176")
                .thin("M196 124 Q190 112 198 102 Q206 92 200 82")
                .thin("M212 122 Q206 110 214 100 Q222 90 216 80")
                .sparkle(44.0, 40.0, 10.0, &t)
                .sparkle(126.0, 32.0, 7.0, &p);
            vec![layer(d.take(), Motion::Still)]
        }
        Art::Rest => {
            d.fill("M180 46 Q180 28 198 28 Q216 28 216 46 Q216 64 198 64 Q180 64 180 46 Z", &sun).s("M178 46 Q178 26 198 26 Q218 26 218 46 Q218 66 198 66 Q178 66 178 46 Z");
            for i in 0..8 {
                let a = i as f32 / 8.0 * TAU;
                let pt = |r: f32| format!("{:.1} {:.1}", 198.0 + a.cos() * r, 46.0 + a.sin() * r);
                d.thin(&format!("M{} L{}", pt(24.0), pt(32.0)));
            }
            d.thin("M8 214 Q120 222 232 214")
                .s("M40 214 L50 92")
                .s("M200 214 L190 96")
                .thin("M28 214 L52 214")
                .thin("M188 214 L212 214")
                .thin("M50 100 L76 136")
                .thin("M190 104 L164 136")
                .fill("M94 124 Q94 113 105 113 Q116 113 116 124 Q116 135 105 135 Q94 135 94 124 Z", &bg)
                .s("M92 124 Q92 111 105 111 Q118 111 118 124 Q118 137 105 137 Q92 137 92 124 Z")
                .thin("M99 123 Q103 127 107 123")
                .fill("M76 136 Q120 186 164 136 Q120 156 76 136 Z", &p)
                .s("M74 136 Q120 188 166 136 Q120 158 74 136 Z")
                .thin("M150 140 Q156 128 164 132");
            let mut out = vec![layer(d.take(), Motion::Still)];
            for (i, (x, y, k)) in [(120.0, 98.0, 8.0), (134.0, 80.0, 11.0), (152.0, 58.0, 14.0)].into_iter().enumerate() {
                d.thin(&format!("M{x} {y} L{} {y} L{x} {} L{} {}", x + k, y + k, x + k, y + k));
                out.push(layer(d.take(), Motion::Zzz(i as u8)));
            }
            out
        }
    }
}

fn svg(body: &str, filtered: bool) -> String {
    let (open, close) = if filtered { (r#"<g filter="url(#c)">"#, "</g>") } else { ("<g>", "</g>") };
    format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 240 240" width="240" height="240"><defs><filter id="c" x="-8%" y="-8%" width="116%" height="116%" color-interpolation-filters="sRGB"><feTurbulence type="fractalNoise" baseFrequency="0.045" numOctaves="1" seed="1"/><feDisplacementMap in="SourceGraphic" scale="3.2" xChannelSelector="R" yChannelSelector="G"/></filter></defs>{open}{body}{close}</svg>"#
    )
}

/// Keyframes, linearly between them: (time 0..1, value).
fn keys(t: f32, k: &[(f32, f32)]) -> f32 {
    for w in k.windows(2) {
        let ((t0, v0), (t1, v1)) = (w[0], w[1]);
        if t <= t1 {
            return v0 + (v1 - v0) * ((t - t0) / (t1 - t0).max(1e-4)).clamp(0.0, 1.0);
        }
    }
    k.last().map_or(0.0, |x| x.1)
}

/// What one layer does at `t` seconds after the picture came: (offset in 240-units, turn in
/// degrees about `origin`, scale, opacity).
fn motion(m: Motion, t: f32) -> (Vec2, f32, f32, Pos2, f32) {
    match m {
        Motion::Still => (Vec2::ZERO, 0.0, 1.0, Pos2::new(120.0, 120.0), 1.0),
        Motion::Shake => {
            // Three bursts of the hammer, from 1.3 s.
            let u = (t - 1.3) / 1.05;
            if !(0.0..3.0).contains(&u) {
                return (Vec2::ZERO, 0.0, 1.0, Pos2::new(120.0, 140.0), 1.0);
            }
            let f = u.fract();
            let a = keys(f, &[(0.0, 0.0), (0.05, -7.0), (0.10, 7.0), (0.15, -7.0), (0.20, 7.0), (0.25, -6.0), (0.30, 6.0), (0.35, -5.0), (0.40, 5.0), (0.45, -3.0), (0.55, 2.0), (0.70, 0.0), (1.0, 0.0)]);
            let dy = keys(f, &[(0.0, 0.0), (0.05, -2.0), (0.15, -2.0), (0.20, 0.0), (1.0, 0.0)]);
            (Vec2::new(0.0, dy), a, 1.0, Pos2::new(120.0, 140.0), 1.0)
        }
        Motion::Waves => {
            let u = (t - 1.3) / 1.05;
            if !(0.0..3.0).contains(&u) {
                return (Vec2::ZERO, 0.0, 1.0, Pos2::new(120.0, 132.0), 1.0);
            }
            let f = u.fract();
            let s = keys(f, &[(0.0, 1.0), (0.2, 1.08), (0.4, 1.14), (0.7, 1.0), (1.0, 1.0)]);
            let o = keys(f, &[(0.0, 1.0), (0.2, 0.5), (0.4, 1.0), (1.0, 1.0)]);
            (Vec2::ZERO, 0.0, s, Pos2::new(120.0, 132.0), o)
        }
        Motion::Zzz(i) => {
            // Each z drifts up, grows and melts away, then comes back from below; a third of a
            // loop apart, from 2 s.
            let origins = [Pos2::new(124.0, 102.0), Pos2::new(139.5, 85.5), Pos2::new(159.0, 65.0)];
            let delay = [2.0, 3.4, 4.8][usize::from(i)];
            let o = origins[usize::from(i)];
            if t < delay {
                return (Vec2::ZERO, 0.0, 1.0, o, 1.0);
            }
            let f = ((t - delay) / 4.2).fract();
            let x = keys(f, &[(0.0, 0.0), (0.25, 4.0), (0.5, 6.0), (0.75, 8.0), (0.76, -4.0), (1.0, 0.0)]);
            let y = keys(f, &[(0.0, 0.0), (0.25, -6.0), (0.5, -12.0), (0.75, -18.0), (0.76, 6.0), (1.0, 0.0)]);
            let r = keys(f, &[(0.0, 0.0), (0.25, 6.0), (0.5, 0.0), (0.75, -6.0), (0.76, -10.0), (1.0, 0.0)]);
            let s = keys(f, &[(0.0, 1.0), (0.25, 1.08), (0.5, 1.16), (0.75, 1.24), (0.76, 0.6), (1.0, 1.0)]);
            let a = keys(f, &[(0.0, 1.0), (0.25, 1.0), (0.5, 0.6), (0.75, 0.0), (0.76, 0.0), (1.0, 1.0)]);
            (Vec2::new(x, y), r, s, o, a)
        }
    }
}

/// When the picture came (and was last poked), kept between frames.
#[derive(Clone, Copy)]
struct Shown {
    art: Art,
    since: f64,
    poke: f64,
}

/// Draws `art` filling `rect` (the dial's box).
pub fn show(ui: &mut Ui, rect: Rect, art: Art, ink: Ink) {
    let ctx = ui.ctx().clone();
    let now = ctx.input(|i| i.time);
    let reduced = Theme::get(&ctx).reduced_motion;
    let id = Id::new("cm-today-art");
    let mut st: Shown = ctx.data(|d| d.get_temp(id)).unwrap_or(Shown { art, since: now, poke: -10.0 });
    if st.art != art {
        st = Shown { art, since: now, poke: -10.0 };
    }
    // A click pokes it: a squash, and its motion plays again.
    let box_rect = Rect::from_center_size(rect.center(), rect.size() * 0.92);
    let resp = ui.interact(box_rect, id.with("poke"), Sense::click());
    if resp.clicked() && !reduced {
        st.poke = now;
        st.since = now - 1.3_f64.min(now - st.since);
    }
    ctx.data_mut(|d| d.insert_temp(id, st));

    let pal = Pal::of(ink);
    let key = format!("{art:?}-{}-{}-{}", pal.ink, pal.bg, pal.t).replace(['#', '(', ')', ' '], "");
    let t = (now - st.since) as f32;
    // Comes in: from 94 % and transparent (the web's `pop`).
    let pop = if reduced { 1.0 } else { (t / 0.46).clamp(0.0, 1.0) };
    let pop_e = 1.0 - (1.0 - pop).powi(4);
    // At rest: a slow float and breath about its foot.
    let fl = if reduced || t < 2.0 { 0.0 } else { 0.5 - 0.5 * (((t - 2.0) / 5.2) * TAU).cos() };
    // Poked: a squash and a stretch.
    let pk = ((now - st.poke) / 0.64) as f32;
    let (sx, sy) = if (0.0..1.0).contains(&pk) {
        (keys(pk, &[(0.0, 1.0), (0.25, 1.06), (0.55, 0.97), (1.0, 1.0)]), keys(pk, &[(0.0, 1.0), (0.25, 0.92), (0.55, 1.04), (1.0, 1.0)]))
    } else {
        (1.0, 1.0)
    };
    let whole_scale = (0.94 + 0.06 * pop_e) * (1.0 + 0.012 * fl);
    let whole_rot = (-0.6 * fl).to_radians();
    let whole_dy = -5.0 * fl;
    let unit = box_rect.width() / 240.0;
    // Foot of the picture: what it floats and squashes about.
    let foot = Pos2::new(box_rect.center().x, box_rect.top() + box_rect.height() * 0.9);
    let size_px = box_rect.size();
    let mut animating = !reduced;
    for (i, l) in layers(art, &pal).into_iter().enumerate() {
        let uri = format!("bytes://cm-art-{key}-{i}.svg");
        let img = egui::Image::from_bytes(uri, svg(&l.body, l.filtered).into_bytes()).fit_to_exact_size(size_px);
        let Ok(TexturePoll::Ready { texture }) = img.load_for_size(&ctx, size_px) else {
            animating = true;
            continue;
        };
        let (off, deg, s, origin, alpha) = if reduced { (Vec2::ZERO, 0.0, 1.0, Pos2::new(120.0, 120.0), 1.0) } else { motion(l.motion, t) };
        let mut mesh = Mesh::with_texture(texture.id);
        let tint = Color32::WHITE.gamma_multiply(alpha * pop);
        let corners = [Pos2::new(0.0, 0.0), Pos2::new(240.0, 0.0), Pos2::new(240.0, 240.0), Pos2::new(0.0, 240.0)];
        let uvs = [Pos2::new(0.0, 0.0), Pos2::new(1.0, 0.0), Pos2::new(1.0, 1.0), Pos2::new(0.0, 1.0)];
        let rot = Rot2::from_angle(deg.to_radians());
        let whole = Rot2::from_angle(whole_rot);
        for (c, uv) in corners.into_iter().zip(uvs) {
            // The layer's own motion, in the picture's 240 units…
            let p = origin + rot * ((c - origin) * s) + off;
            // …then the picture in the dial: placed, squashed and floating about its foot.
            let on = box_rect.min + p.to_vec2() * unit;
            let v = on - foot;
            let v = whole * Vec2::new(v.x * sx * whole_scale, v.y * sy * whole_scale);
            mesh.vertices.push(Vertex { pos: foot + v + Vec2::new(0.0, whole_dy), uv, color: tint });
        }
        mesh.add_triangle(0, 1, 2);
        mesh.add_triangle(0, 2, 3);
        ui.painter().add(Shape::mesh(mesh));
    }
    if animating {
        ctx.request_repaint_after(std::time::Duration::from_millis(33));
    }
}
