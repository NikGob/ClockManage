//! The mini timer: a small always-on-top pill with the ring and the one button that does what
//! the day needs now (pause, start the next part, "I'm up"), the time, what it is, and two
//! small tools (open the app, hide the mini timer) that show on hover. As on the web
//! (`ui/mini.html`): the time's digits tick one by one, the ring glides only on a visible
//! jump, the pill turns into the accent when the break is over, and a contrast variant draws
//! it in inverse colours.

use std::sync::{Arc, Mutex};

use clockmanage_backend::{Shared, Snapshot};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::emath::TSTransform;
use egui::{Color32, Order, Pos2, Rect, Sense, Shape, Stroke, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, pos2, vec2};
use nikgob_md3e::components::paint::{self, Radii};
use nikgob_md3e::components::anim;
use nikgob_md3e::{Icon, Theme, TypeRole, TypeStyle, lerp_color};

use crate::host::Bridge;
use crate::widgets::doodle::{ease, emph_decel};
use crate::widgets::mmss;

/// The window: the pill and 8 points around it for its shadow.
const SIZE: Vec2 = Vec2::new(320.0, 120.0);
const PAD: f32 = 8.0;
/// The ring around the button.
const RING: f32 = 64.0;
const BUTTON: f32 = 44.0;
const TOOL: f32 = 28.0;

#[derive(Default)]
struct State {
    open: bool,
    /// Where the user left it (outer, logical points); the top-right corner at first.
    pos: Option<Pos2>,
    /// The first frame since it was opened: it scales in from there.
    opened_at: Option<f64>,
    /// The button's last meaning, and until when clicks are ignored after it changed.
    sig: String,
    shield_until: f64,
    /// When the button's icon last changed (it pops in), and since when the break is over.
    icon: Option<Icon>,
    icon_at: f64,
    await_at: Option<f64>,
    /// The time shown, and when each of its glyphs last changed (they tick in).
    time: String,
    ticks: Vec<f64>,
    /// The ring: shown fraction, and a glide (from, since) after a visible jump.
    frac: Option<f32>,
    glide: Option<(f32, f64)>,
}

pub struct Mini {
    shared: Arc<Shared>,
    bridge: Arc<Bridge>,
    state: Arc<Mutex<State>>,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("cm-mini")
}

impl Mini {
    pub fn new(shared: Arc<Shared>, bridge: Arc<Bridge>) -> Self {
        Self { shared, bridge, state: Arc::default() }
    }

    pub fn toggle(&mut self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.open = !st.open;
        st.opened_at = None;
    }

    /// Keep the window up while it is on (called on every pass of the main window).
    pub fn show(&mut self, ctx: &egui::Context, _snap: &Snapshot) {
        let pos = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.open {
                return;
            }
            if crate::shot::offscreen() {
                st.pos = Some(crate::shot::OFFSCREEN + Vec2::new(2000.0, 0.0));
            }
            *st.pos.get_or_insert_with(|| {
                // The top-right corner of the screen the main window is on.
                let screen = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1920.0, 1080.0));
                Pos2::new(screen.x - SIZE.x - 16.0, 40.0)
            })
        };
        let builder = ViewportBuilder::default()
            .with_title(tr("mini_clockmanage_mini_timer"))
            .with_inner_size(SIZE)
            .with_position(pos)
            .with_resizable(false)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_active(false);
        let (shared, bridge, state) = (self.shared.clone(), self.bridge.clone(), self.state.clone());
        ctx.show_viewport_deferred(id(), builder, move |ui, class| {
            if class == ViewportClass::EmbeddedWindow {
                return;
            }
            draw(ui, &shared, &bridge, &state);
        });
    }
}

/// The pill's colours in a phase (the web's `mini.css`, its contrast variant included).
struct Look {
    bg: Color32,
    label: Color32,
    track: Color32,
    bar: Color32,
    btn: Color32,
    btn_fg: Color32,
    time: Color32,
    tools: Color32,
    hairline: bool,
}

fn look(snap: &Snapshot, s: &nikgob_md3e::ColorScheme) -> Look {
    let p = &snap.view.phase;
    let brk = matches!(p.kind.as_str(), "break" | "lunch_break");
    let wait = p.kind == "await";
    if snap.meta.mini_contrast {
        // Inverse colours: a dark pill in the light theme, a light one in the dark.
        let (bg, fg, accent) = (s.inverse_surface, s.inverse_on_surface, s.inverse_primary);
        let soft = fg.gamma_multiply(0.16);
        if wait {
            return Look { bg: accent, label: bg, track: bg.gamma_multiply(0.16), bar: bg, btn: bg, btn_fg: accent, time: bg, tools: bg, hairline: false };
        }
        let bar = if p.paused { fg.gamma_multiply(0.45) } else if brk { lerp_color(s.tertiary, fg, 0.85) } else { accent };
        let (btn, btn_fg) = if brk { (fg, bg) } else { (accent, bg) };
        let time = if p.paused { fg.gamma_multiply(0.7) } else { fg };
        return Look { bg, label: fg.gamma_multiply(0.72), track: soft, bar, btn, btn_fg, time, tools: fg, hairline: false };
    }
    if wait {
        let (bg, fg) = (s.primary_container, s.on_primary_container);
        return Look { bg, label: fg, track: s.secondary_container, bar: s.primary, btn: s.primary, btn_fg: s.on_primary, time: fg, tools: s.on_surface_variant, hairline: true };
    }
    let bar = if p.paused { s.outline } else if brk { s.tertiary } else { s.primary };
    let track = if brk { s.tertiary_container } else { s.secondary_container };
    let (btn, btn_fg) = if brk { (s.tertiary, s.on_tertiary) } else { (s.primary, s.on_primary) };
    let time = if p.paused { s.on_surface_variant } else { s.on_surface };
    Look { bg: s.surface_container_high, label: s.on_surface_variant, track, bar, btn, btn_fg, time, tools: s.on_surface_variant, hairline: true }
}

fn draw(ui: &mut egui::Ui, shared: &Arc<Shared>, bridge: &Bridge, state: &Mutex<State>) {
    let ctx = ui.ctx().clone();
    crate::shot::catch(&ctx, id());
    let (close, outer) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().outer_rect));
    let now = ctx.input(|i| i.time);
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let st = &mut *guard;
    if close {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        st.open = false;
        bridge.wake();
        return;
    }
    if let Some(r) = outer {
        st.pos = Some(r.min);
    }
    let Some(snap) = bridge.snapshot() else { return };
    let theme = Theme::get(&ctx);
    let (s, motion, reduced) = (theme.scheme, theme.motion, theme.reduced_motion);
    let p = &snap.view.phase;
    let wait = p.kind == "await";
    let full = ui.max_rect();
    let pill = full.shrink(PAD);
    let c = look(&snap, &s);
    let fx = |name: &str, target: Color32| anim::color(&ctx, egui::Id::new(("cm-mini", name)), target, motion.default_effects);
    let (bg, fg_label, track, bar, btn, btn_fg, time_c, tools_c) = (fx("bg", c.bg), fx("label", c.label), fx("track", c.track), fx("bar", c.bar), fx("btn", c.btn), fx("btn-fg", c.btn_fg), fx("time", c.time), fx("tools", c.tools));
    let radius = anim::f32(&ctx, egui::Id::new("cm-mini-radius"), if wait { 40.0 } else { 28.0 }, motion.slow_spatial);
    crate::winshape::clip(&ctx, tr("mini_clockmanage_mini_timer"), Some((pill, radius)));

    // Opening: the pill scales up from 0.9 as it fades in.
    let opened = *st.opened_at.get_or_insert(now);
    let k_in = if reduced { 1.0 } else { emph_decel(((now - opened) / 0.4).clamp(0.0, 1.0) as f32) };
    let layer = egui::LayerId::new(Order::Middle, egui::Id::new("cm-mini-pill"));
    let scale = 0.9 + 0.1 * k_in;
    ctx.set_transform_layer(layer, TSTransform::new(full.center().to_vec2() * (1.0 - scale), scale));
    if k_in < 1.0 {
        ctx.request_repaint();
    }

    let (frac, time, label, btn_meaning) = face(&snap);
    let area = egui::Area::new(layer.id).order(Order::Middle).fixed_pos(full.min).constrain(false).fade_in(false);
    area.show(&ctx, |ui| {
        ui.set_clip_rect(full);
        ui.multiply_opacity(k_in);
        let painter = ui.painter().clone();
        let radii = Radii::all(radius);
        // A tight two-layer shadow and a hairline: the pill stays visible on any desktop.
        painter.add(egui::epaint::Shadow { offset: [0, 2], blur: 6, spread: 0, color: Color32::from_black_alpha(48) }.as_shape(pill, egui::CornerRadius::same(radius.round() as u8)));
        let border = if c.hairline { Stroke::new(1.0, s.outline.gamma_multiply(0.45)) } else { Stroke::NONE };
        paint::container(&painter, pill, radii, bg, border);

        // Dragging anywhere but the buttons moves the window; a double click opens the app.
        let drag = ui.interact(pill, egui::Id::new("cm-mini-drag"), Sense::click_and_drag());
        if drag.drag_started() {
            ctx.send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if drag.double_clicked() {
            bridge.ask_show_main();
        }
        let hovered = ui.rect_contains_pointer(pill);

        // The ring: the track all round, the done part from the top, round-capped. Only a
        // visible jump glides (a second moves it by a hair).
        let ring = Rect::from_center_size(pos2(pill.left() + 16.0 + RING / 2.0, pill.center().y), Vec2::splat(RING));
        let target = frac.clamp(0.0, 1.0);
        let shown = match st.frac {
            Some(prev) if (target - prev).abs() > 0.01 && !reduced => {
                let from = st.glide.map_or(prev, |(f, at)| f + (prev - f) * ease(((now - at) / 0.6).clamp(0.0, 1.0) as f32));
                st.glide = Some((from, now));
                st.frac = Some(target);
                from
            }
            _ => {
                st.frac = Some(target);
                match st.glide {
                    Some((from, at)) if now - at < 0.6 => {
                        ctx.request_repaint();
                        from + (target - from) * ease(((now - at) / 0.6) as f32)
                    }
                    _ => {
                        st.glide = None;
                        target
                    }
                }
            }
        };
        let r = RING / 2.0 - 4.0;
        painter.circle_stroke(ring.center(), r, Stroke::new(5.0, track));
        if shown > 0.001 {
            let n = (shown * 90.0).ceil().max(2.0) as usize;
            let start = -std::f32::consts::FRAC_PI_2;
            let pts: Vec<Pos2> = (0..=n)
                .map(|i| {
                    let a = start + std::f32::consts::TAU * shown * i as f32 / n as f32;
                    ring.center() + vec2(a.cos(), a.sin()) * r
                })
                .collect();
            painter.circle_filled(pts[0], 2.5, bar);
            painter.circle_filled(pts[pts.len() - 1], 2.5, bar);
            painter.add(Shape::line(pts, Stroke::new(5.0, bar)));
        }

        // The one button, in the ring.
        if let Some((icon, text)) = &btn_meaning {
            if st.icon != Some(*icon) {
                st.icon_at = if st.icon.is_some() { now } else { 0.0 };
                st.icon = Some(*icon);
            }
            let rect = Rect::from_center_size(ring.center(), Vec2::splat(BUTTON));
            let resp = ui.interact(rect, egui::Id::new("cm-mini-primary"), Sense::click());
            let pressed = resp.is_pointer_button_down_on();
            let press = anim::fraction(&ctx, egui::Id::new("cm-mini-press"), if pressed { 1.0 } else { 0.0 }, motion.fast_spatial);
            // The break is over: the button nudges three times.
            if wait {
                st.await_at.get_or_insert(now);
            } else {
                st.await_at = None;
            }
            let (nudge_s, nudge_r) = match st.await_at {
                Some(at) if !reduced && now - at < 3.15 => {
                    ctx.request_repaint();
                    let q = (((now - at) % 1.05) / 1.05) as f32;
                    nudge(q)
                }
                _ => (1.0, 0.0),
            };
            let scale = (1.0 - 0.1 * press) * nudge_s;
            let b = Rect::from_center_size(rect.center(), rect.size() * scale);
            let corner = BUTTON / 2.0 + (12.0 - BUTTON / 2.0) * press.clamp(0.0, 1.0);
            paint::container(&painter, b, Radii::all(corner), btn, Stroke::NONE);
            let layer_k = anim::fraction(&ctx, egui::Id::new("cm-mini-btn-l"), if pressed { 0.10 } else if resp.hovered() { 0.08 } else { 0.0 }, motion.fast_effects);
            paint::state_layer(&painter, b, Radii::all(corner), btn_fg, layer_k);
            let pop = if reduced || st.icon_at == 0.0 { 1.0 } else { (1.0 - motion.fast_spatial.solve(1.0, 0.0, (now - st.icon_at) as f32).0).max(0.0) };
            if pop < 0.999 && !reduced {
                ctx.request_repaint();
            }
            let side = 24.0 * (0.7 + 0.3 * pop) * scale;
            let img = icon.widget(true, btn_fg, side).rotate(nudge_r.to_radians(), Vec2::splat(0.5));
            img.paint_at(ui, Rect::from_center_size(b.center(), Vec2::splat(side)));
            let resp = resp.on_hover_text(text.as_str());
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text.as_str()));
            // The button changes meaning (pause → start the next part): clicks that keep
            // coming right after it changed are ignored until they stop for a moment.
            if !st.sig.is_empty() && st.sig != *text {
                st.shield_until = now + 0.9;
            }
            st.sig = text.clone();
            if resp.clicked() {
                if now < st.shield_until {
                    st.shield_until = now + 0.7;
                } else {
                    let sh = shared.clone();
                    std::thread::spawn(move || {
                        if let Err(e) = clockmanage_backend::app::primary_action(&sh) {
                            log::warn!("mini: {e}");
                        }
                    });
                }
            }
        } else {
            st.sig.clear();
            st.icon = None;
        }

        // The tools: open the app, hide the mini timer; they show while the pointer is on it.
        let tools_k = anim::fraction(&ctx, egui::Id::new("cm-mini-tools"), if hovered { 1.0 } else { 0.0 }, motion.fast_effects);
        let tx = pill.right() - 12.0 - TOOL;
        let tool = |i: usize, icon: Icon, tip: &str| -> bool {
            let r = Rect::from_min_size(pos2(tx, pill.center().y - TOOL - 1.0 + i as f32 * (TOOL + 2.0)), Vec2::splat(TOOL));
            let resp = ui.interact(r, egui::Id::new(("cm-mini-tool", i)), Sense::click());
            let l = if resp.is_pointer_button_down_on() { 0.10 } else if resp.hovered() { 0.08 } else { 0.0 };
            let l = anim::fraction(&ctx, egui::Id::new(("cm-mini-tool-l", i)), l, motion.fast_effects);
            paint::state_layer(&painter, r, Radii::all(TOOL / 2.0), tools_c, l * tools_k);
            if tools_k > 0.01 {
                icon.widget(false, tools_c.gamma_multiply(tools_k), 18.0).paint_at(ui, Rect::from_center_size(r.center(), Vec2::splat(18.0)));
            }
            let resp = resp.on_hover_text(tip);
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
            resp.clicked()
        };
        if tool(0, Icon::Open, tr("mini_open_the_app")) {
            bridge.ask_show_main();
        }
        if tool(1, Icon::Close, tr("mini_hide_the_mini_timer")) {
            st.open = false;
            bridge.wake();
        }

        // The time and what it is.
        let info_l = ring.right() + 14.0;
        let info_r = tx - 6.0;
        let time_style = if wait { TypeStyle::new(24.0, 32.0, 400, -0.5) } else { TypeStyle::new(36.0, 40.0, 400, -0.5) };
        let label_style = TypeRole::LabelMedium.emphasized();
        let block_h = time_style.line_height + 2.0 + label_style.line_height;
        let top = pill.center().y - block_h / 2.0;
        tick_time(ui, st, &time, pos2(info_l, top), time_style, time_c, now, reduced);
        let max_w = (info_r - info_l).max(10.0);
        let mut job = egui::text::LayoutJob::single_section(label.clone(), label_style.text_format(fg_label));
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
        let galley = ui.painter().layout_job(job);
        let lr = Rect::from_min_size(pos2(info_l, top + time_style.line_height + 2.0), vec2(max_w, label_style.line_height));
        if galley.elided {
            ui.interact(lr, egui::Id::new("cm-mini-label"), Sense::hover()).on_hover_text(&label);
        }
        painter.galley(pos2(info_l, lr.center().y - galley.size().y / 2.0), galley, fg_label);
    });
}

/// The await button's nudge at `q` (0..1 of a beat): its scale and turn (degrees).
fn nudge(q: f32) -> (f32, f32) {
    let stops = [(0.0, 1.0, 0.0), (0.15, 1.12, -8.0), (0.30, 1.12, 8.0), (0.45, 1.06, 0.0), (0.60, 1.0, 0.0), (1.0, 1.0, 0.0)];
    for w in stops.windows(2) {
        let (a, b) = (w[0], w[1]);
        if q <= b.0 {
            let k = ease((q - a.0) / (b.0 - a.0));
            return (a.1 + (b.1 - a.1) * k, a.2 + (b.2 - a.2) * k);
        }
    }
    (1.0, 0.0)
}

/// The time, glyph by glyph: a digit that changed slides down into place (a flip clock).
#[allow(clippy::too_many_arguments)]
fn tick_time(ui: &egui::Ui, st: &mut State, time: &str, at: Pos2, style: TypeStyle, color: Color32, now: f64, reduced: bool) {
    let chars: Vec<char> = time.chars().collect();
    if time != st.time {
        let old: Vec<char> = st.time.chars().collect();
        let tick = old.len() == chars.len() && chars.iter().any(char::is_ascii_digit) && !reduced;
        st.ticks = (0..chars.len()).map(|i| if tick && old.get(i) != chars.get(i) { now } else { 0.0 }).collect();
        st.time = time.to_owned();
    }
    let mut x = at.x;
    let mut moving = false;
    for (i, ch) in chars.iter().enumerate() {
        let galley = ui.painter().layout_no_wrap(ch.to_string(), style.font_id(), color);
        let since = now - st.ticks.get(i).copied().unwrap_or(0.0);
        let (dy, a) = if since < 0.26 {
            moving = true;
            let k = emph_decel((since / 0.26) as f32);
            (-0.4 * style.size * (1.0 - k), k)
        } else {
            (0.0, 1.0)
        };
        let w = galley.size().x;
        let y = at.y + (style.line_height - galley.size().y) / 2.0 + dy;
        ui.painter().galley(pos2(x, y), galley, color.gamma_multiply(a));
        x += w + style.tracking;
    }
    if moving {
        ui.ctx().request_repaint();
    }
}

/// The ring's fill, the big text, the line under it and the button (icon, what it does).
fn face(snap: &Snapshot) -> (f32, String, String, Option<(Icon, String)>) {
    let v = &snap.view;
    let p = &v.phase;
    let c = &v.can;
    match p.kind.as_str() {
        "work" | "break" | "lunch_break" => {
            let frac = if p.dur_ms > 0 { p.elapsed_ms as f32 / p.dur_ms as f32 } else { 0.0 };
            let mut label = if p.kind == "work" {
                match part_of(&p.subtitle) {
                    Some((a, b)) => format!("{} · {a}/{b}", p.title),
                    None => p.title.clone(),
                }
            } else {
                p.title.clone()
            };
            if p.paused {
                label = format!("{} · {label}", tr("mini_paused"));
            }
            let btn = if p.paused || !c.pause {
                c.resume.then(|| (Icon::Play, tr("app_resume").to_string()))
            } else {
                Some((Icon::Pause, tr("day_pause").to_string()))
            };
            (frac, mmss(p.remaining_ms), label, btn)
        }
        "segment" => {
            let over = p.remaining_ms < 0;
            let done = (Icon::Check, tr!("mini_done_with", p = p.title.to_lowercase()));
            if p.stopwatch {
                let frac = if p.dur_ms > 0 { (p.elapsed_ms as f32 / p.dur_ms as f32).min(1.0) } else { 0.0 };
                return (frac, mmss(p.elapsed_ms), format!("{} · {}", p.title, tr("mini_untimed")), Some(done));
            }
            let frac = if over { 1.0 } else { p.elapsed_ms as f32 / p.dur_ms.max(1) as f32 };
            let time = if over { format!("+{}", mmss(-p.remaining_ms)) } else { mmss(p.remaining_ms) };
            if p.prep {
                let what = if over { tr("mini_time_to_lie_down") } else { tr("mini_getting_ready") };
                return (frac, time, format!("{} · {what}", p.title), Some((Icon::Bed, tr("app_in_bed").into())));
            }
            let label = if over { format!("{} · {}", p.title, tr("mini_over")) } else { p.title.clone() };
            let btn = if p.alarm { (Icon::Alarm, tr("app_im_up").to_string()) } else { done };
            (frac, time, label, Some(btn))
        }
        "await" => {
            let time = match part_n(&p.subtitle) {
                Some(n) => format!("{} {n}", tr("mini_part")),
                None => tr("mini_next").into(),
            };
            (1.0, time, format!("{} · {}", tr("view_break_over"), mmss(p.waiting_ms)), Some((Icon::Play, tr("app_start_the_next_part").into())))
        }
        "lunch" => (0.0, mmss(p.elapsed_ms), tr("mini_lunch_press_when_youve_eaten").into(), Some((Icon::Play, tr("mini_done_eating_start").into()))),
        "done" => {
            // Minutes rounded down, as everywhere; a focus lock may still hold after the day.
            let m = v.work_ms / 60_000;
            let label = if v.lock.blocked { tr!("mini_min_of_study_lock_on", v = m) } else { tr!("mini_min_of_study_lock_off", v = m) };
            (1.0, tr("art_done").into(), label, None)
        }
        _ => {
            // At night the day starts only from the app window, with a confirmation.
            let start = c.start_day && !c.night_start;
            let time = if start { tr("mini_start").to_string() } else { "--:--".into() };
            let label = if start {
                tr("mini_start_the_study_day").to_string()
            } else if c.start_day {
                tr("mini_night_start_the_day_in").to_string()
            } else {
                p.title.clone()
            };
            (0.0, time, label, start.then(|| (Icon::Play, tr("app_start_day").to_string())))
        }
    }
}

/// "2 of 3" / "2 из 3" in the subtitle.
fn part_of(sub: &str) -> Option<(u32, u32)> {
    let w: Vec<&str> = sub.split_whitespace().collect();
    w.windows(3).find_map(|x| {
        if x[1] == "из" || x[1] == "of" {
            Some((x[0].parse().ok()?, x[2].trim_end_matches(|c: char| !c.is_ascii_digit()).parse().ok()?))
        } else {
            None
        }
    })
}

/// "part 2" / "часть 2" in the subtitle.
fn part_n(sub: &str) -> Option<u32> {
    let w: Vec<&str> = sub.split_whitespace().collect();
    w.windows(2).find_map(|x| if x[0].eq_ignore_ascii_case("part") || x[0].to_lowercase() == "часть" { x[1].parse().ok() } else { None })
}
