//! The mini timer: a compact always-on-top pill with an analytically antialiased progress ring,
//! one contextual action button inside it, pixel-snapped digits, a steady full-width subtitle,
//! a subtle top-right hide button, and a true Gaussian drop shadow.
//!
//! On live Windows runs it renders in a dedicated Direct3D 11 + DirectComposition window
//! (`WS_EX_NOREDIRECTIONBITMAP`) with per-pixel premultiplied alpha, direct Win32 `HTCAPTION`
//! dragging from the pill body, direct `HTCLIENT` button clicks, click-through shadow margins,
//! and 0% CPU sleep when hidden. Linux and `--shot` offscreen captures use the transparent child
//! viewport.

use std::f32::consts::{FRAC_PI_2, FRAC_PI_4, TAU};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{Shared, Snapshot};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::emath::TSTransform;
use egui::{
    Color32, ColorImage, Order, Pos2, Rect, Sense, Stroke, TextureHandle, TextureOptions, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, pos2,
};
use nikgob_md3e::components::paint::{self, Radii};
use nikgob_md3e::components::anim;
use nikgob_md3e::typography::para_shift;
use nikgob_md3e::{Icon, Theme, TypeRole, TypeStyle, lerp_color};
use tiny_skia::{FillRule, LineCap, Paint, Path, PathBuilder, Pixmap, Stroke as SkiaStroke, Transform};

use crate::host::Bridge;
use crate::widgets::doodle::{ease, emph_decel};
use crate::widgets::mmss;

/// The window: a 336×96 pill plus 16 dp on every side for its Gaussian drop shadow.
pub(crate) const SIZE: Vec2 = Vec2::new(368.0, 128.0);
pub(crate) const PAD: f32 = 16.0;
/// The progress ring around the primary button.
const RING: f32 = 58.0;
const RING_TEX_DP: f32 = RING + 6.0;
const BUTTON: f32 = 42.0;
const PRIMARY_HIT_R: f32 = 24.0;
const MICRO_BTN: f32 = 24.0;
const MICRO_HIT: f32 = 28.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum MiniBtn {
    Primary,
    Close,
    Open,
}

#[derive(Clone, Copy, Default)]
struct NativeInput {
    hovered: bool,
    hover_btn: Option<MiniBtn>,
    pressed_btn: Option<MiniBtn>,
}

pub(crate) fn ring_center() -> Pos2 {
    pos2(PAD + 18.0 + RING * 0.5, SIZE.y * 0.5)
}

pub(crate) fn close_center() -> Pos2 {
    pos2(SIZE.x - PAD - 20.0, PAD + 20.0)
}

pub(crate) fn open_center() -> Pos2 {
    pos2(SIZE.x - PAD - 20.0, SIZE.y - PAD - 20.0)
}

/// Hit-tests the three interactive button zones inside `0..SIZE`.
pub(crate) fn hit_button(p: Pos2, has_primary: bool, open_enabled: bool) -> Option<MiniBtn> {
    if has_primary && p.distance_sq(ring_center()) <= PRIMARY_HIT_R * PRIMARY_HIT_R {
        return Some(MiniBtn::Primary);
    }
    if Rect::from_center_size(close_center(), Vec2::splat(MICRO_HIT)).contains(p) {
        return Some(MiniBtn::Close);
    }
    if open_enabled && Rect::from_center_size(open_center(), Vec2::splat(MICRO_HIT)).contains(p) {
        return Some(MiniBtn::Open);
    }
    None
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum BtnAction {
    /// Runs `clockmanage_backend::app::primary_action` (pause, resume, next part, finish segment…).
    Primary,
    /// Opens the main ClockManage window (night-start confirmation, done summary, day off).
    OpenApp,
}

#[derive(Default)]
struct PressTrack {
    pass: u64,
    id: Option<egui::Id>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct PillTexKey {
    bg: Color32,
    border: Option<Color32>,
    shadow: Color32,
    dark: bool,
    radius_q: i32,
    size_px: [u32; 2],
    ppp_bits: u32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct RingTexKey {
    shown_q: i32,
    track: Color32,
    bar: Color32,
    ppp_bits: u32,
}

#[derive(Default)]
struct State {
    open: bool,
    /// Where the user left it (outer, logical points); the top-right corner at first.
    pos: Option<Pos2>,
    /// Fixed position passed to `ViewportBuilder` while open so dragging does not feed `OuterPosition` back.
    spawn_pos: Option<Pos2>,
    /// The first frame since it was opened: it scales in from there.
    opened_at: Option<f64>,
    /// The button's last meaning; a press held across a drag or change waits for lift.
    sig: String,
    block_press: bool,
    press: PressTrack,
    /// When the button's icon last changed (it pops in), and since when the break is over.
    icon: Option<Icon>,
    icon_at: f64,
    await_at: Option<f64>,
    /// The time shown, and when each of its glyphs last changed (they tick in).
    time: String,
    ticks: Vec<Option<f64>>,
    /// The ring: shown fraction, and a glide (from, since) after a visible jump.
    frac: Option<f32>,
    glide: Option<(f32, f64)>,
    /// Cached analytically antialiased pill + Gaussian shadow texture.
    pill_tex: Option<(PillTexKey, TextureHandle)>,
    /// Cached analytically antialiased circular progress ring texture.
    ring_tex: Option<(RingTexKey, TextureHandle)>,
    /// Last mini position persisted to `window.json` (viewport path).
    saved_pos: Option<Pos2>,
    pos_moved_at: Option<f64>,
}

impl State {
    fn reset_view(&mut self) {
        self.spawn_pos = None;
        self.opened_at = None;
        self.sig.clear();
        self.block_press = false;
        self.press = PressTrack::default();
        self.icon = None;
        self.icon_at = 0.0;
        self.await_at = None;
        self.time.clear();
        self.ticks.clear();
        self.frac = None;
        self.glide = None;
    }
}

pub struct Mini {
    shared: Arc<Shared>,
    bridge: Arc<Bridge>,
    state: Arc<Mutex<State>>,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("cm-mini")
}

/// Pre-warms the native DirectComposition mini timer thread on Windows (and restores it if it
/// was open on the previous run). No-op on non-Windows.
pub fn init(bridge: Arc<Bridge>, shared: Arc<Shared>, start_open: bool) {
    #[cfg(windows)]
    win::init(bridge, shared, start_open);
    #[cfg(not(windows))]
    let _ = (bridge, shared, start_open);
}

/// Syncs the active theme to the native Windows DirectComposition mini timer.
pub fn sync_theme(theme: Theme) {
    #[cfg(windows)]
    win::sync_theme(theme);
    #[cfg(not(windows))]
    let _ = theme;
}

/// Wakes the native Windows DirectComposition mini timer when backend state updates.
pub fn sync_state() {
    #[cfg(windows)]
    win::sync_state();
}

/// Toggles the native Windows DirectComposition mini timer (`screen` hints initial placement).
pub fn toggle_native(screen: Option<Rect>) {
    #[cfg(windows)]
    win::toggle(screen);
    #[cfg(not(windows))]
    let _ = screen;
}

/// Whether the native Windows DirectComposition mini timer is currently open.
pub fn is_native_open() -> bool {
    #[cfg(windows)]
    {
        win::is_open()
    }
    #[cfg(not(windows))]
    {
        false
    }
}

impl Mini {
    pub fn new(shared: Arc<Shared>, bridge: Arc<Bridge>) -> Self {
        let mut st = State::default();
        if !crate::shot::offscreen() && !cfg!(windows) {
            st.open = crate::winstate::get().mini_open;
        }
        Self { shared, bridge, state: Arc::new(Mutex::new(st)) }
    }

    pub fn toggle(&mut self) {
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.open = !st.open;
        st.reset_view();
        if !crate::shot::offscreen() {
            crate::winstate::record_mini(st.pos, st.open);
        }
    }

    pub fn is_open(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).open
    }

    /// Keep the child viewport up while it is on (Linux and `--shot` offscreen captures).
    pub fn show(&mut self, ctx: &egui::Context, _snap: &Snapshot, screen: Option<Rect>) {
        let pos = {
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if !st.open {
                return;
            }
            if crate::shot::offscreen() {
                let p = crate::shot::OFFSCREEN + Vec2::new(2000.0, 0.0);
                st.pos = Some(p);
                st.spawn_pos = Some(p);
                p
            } else {
                let init = *st.pos.get_or_insert_with(|| {
                    if let Some(saved) = crate::winstate::saved_mini_pos(screen, SIZE) {
                        return saved;
                    }
                    let screen = screen.unwrap_or_else(|| {
                        let size = ctx.input(|i| i.viewport().monitor_size).unwrap_or(Vec2::new(1920.0, 1080.0));
                        Rect::from_min_size(Pos2::ZERO, size)
                    });
                    Pos2::new(screen.right() - SIZE.x - 16.0, screen.top() + 40.0)
                });
                *st.spawn_pos.get_or_insert(init)
            }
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
            draw_viewport(ui, &shared, &bridge, &state);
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
    soft_btn: Color32,
    soft_btn_fg: Color32,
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
        let soft_btn = lerp_color(bg, fg, 0.14);
        if wait {
            return Look {
                bg: accent,
                label: bg,
                track: bg.gamma_multiply(0.16),
                bar: bg,
                btn: bg,
                btn_fg: accent,
                soft_btn: bg.gamma_multiply(0.22),
                soft_btn_fg: bg,
                time: bg,
                tools: bg,
                hairline: false,
            };
        }
        let bar = if p.paused { fg.gamma_multiply(0.45) } else if brk { lerp_color(s.tertiary, fg, 0.85) } else { accent };
        let (btn, btn_fg) = if brk { (fg, bg) } else { (accent, bg) };
        let time = if p.paused { fg.gamma_multiply(0.7) } else { fg };
        return Look {
            bg,
            label: fg.gamma_multiply(0.76),
            track: soft,
            bar,
            btn,
            btn_fg,
            soft_btn,
            soft_btn_fg: fg,
            time,
            tools: fg,
            hairline: false,
        };
    }
    if wait {
        let (bg, fg) = (s.primary_container, s.on_primary_container);
        return Look {
            bg,
            label: fg,
            track: s.secondary_container,
            bar: s.primary,
            btn: s.primary,
            btn_fg: s.on_primary,
            soft_btn: s.secondary_container,
            soft_btn_fg: s.on_secondary_container,
            time: fg,
            tools: s.on_surface_variant,
            hairline: true,
        };
    }
    let bar = if p.paused { s.outline } else if brk { s.tertiary } else { s.primary };
    let track = if brk { s.tertiary_container } else { s.secondary_container };
    let (btn, btn_fg) = if brk { (s.tertiary, s.on_tertiary) } else { (s.primary, s.on_primary) };
    let time = if p.paused { s.on_surface_variant } else { s.on_surface };
    Look {
        bg: s.surface_container_high,
        label: s.on_surface_variant,
        track,
        bar,
        btn,
        btn_fg,
        soft_btn: s.secondary_container,
        soft_btn_fg: s.on_secondary_container,
        time,
        tools: s.on_surface_variant,
        hairline: true,
    }
}

/// Press interaction over `hit` that survives >0.8 s holds and >6 pt pointer drift while still
/// keeping `Sense::click_and_drag()` so the pill background beneath does not steal the drag.
fn mini_press(ui: &egui::Ui, hit: Rect, id: egui::Id, track: &mut PressTrack) -> egui::Response {
    use egui::{PointerButton, response::Flags};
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
    if track.pass != pass {
        track.pass = pass;
        if primary_pressed || (!primary_down && !primary_released) {
            track.id = None;
        }
    }
    let mut r = ui.interact(hit, id, Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand);
    let already_clicked = r.clicked();
    let drag_stopped = r.drag_stopped_by(PointerButton::Primary);
    let hovered = r.hovered();
    let contains = r.contains_pointer();
    let down_on = r.is_pointer_button_down_on();
    let same_frame = primary_pressed && press_origin.is_some_and(|p| {
        let pos = r.ctx.layer_transform_from_global(r.layer_id).map_or(p, |t| t * p);
        r.interact_rect.contains(pos)
    });
    let was_armed = track.id == Some(id);
    let fire = !already_clicked && primary_released && (drag_stopped || was_armed || same_frame) && hovered && contains;
    if down_on && primary_down {
        track.id = Some(id);
    } else if was_armed && !primary_down {
        track.id = None;
    }
    if fire {
        r.flags.insert(Flags::FAKE_PRIMARY_CLICKED);
    }
    r
}

struct FrameResult {
    closed: bool,
    start_drag: bool,
    radius: f32,
    has_primary: bool,
}

fn draw_viewport(ui: &mut egui::Ui, shared: &Arc<Shared>, bridge: &Bridge, state: &Mutex<State>) {
    let ctx = ui.ctx().clone();
    crate::shot::catch(&ctx, id());
    let (close, outer) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().outer_rect));
    let now = ctx.input(|i| i.time);
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let st = &mut *guard;
    if close {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
        st.open = false;
        st.reset_view();
        if !crate::shot::offscreen() {
            crate::winstate::record_mini(st.pos, false);
        }
        bridge.wake();
        return;
    }
    if let Some(r) = outer {
        if st.pos != Some(r.min) {
            st.pos = Some(r.min);
            st.pos_moved_at = Some(now);
        } else if !crate::shot::offscreen()
            && st.saved_pos != Some(r.min)
            && st.pos_moved_at.is_some_and(|at| now - at >= 0.8)
        {
            st.saved_pos = Some(r.min);
            crate::winstate::record_mini(Some(r.min), true);
        }
    }
    let Some(snap) = bridge.snapshot() else { return };
    let res = draw_contents(ui, &snap, Some(shared), bridge, st, now, None);
    if res.start_drag {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if res.closed {
        st.open = false;
        st.reset_view();
        if !crate::shot::offscreen() {
            crate::winstate::record_mini(st.pos, false);
        }
        bridge.wake();
    }
}

/// Core mini timer UI shared by the Windows DirectComposition window and the winit viewport.
fn draw_contents(
    ui: &mut egui::Ui,
    snap: &Snapshot,
    shared: Option<&Arc<Shared>>,
    bridge: &Bridge,
    st: &mut State,
    now: f64,
    native: Option<NativeInput>,
) -> FrameResult {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let (s, motion, reduced) = (theme.scheme, theme.motion, theme.reduced_motion);
    let ppp = ctx.pixels_per_point().max(1.0);
    let snap_px = |v: f32| (v * ppp).round() / ppp;

    let p = &snap.view.phase;
    let wait = p.kind == "await";
    let full = ui.max_rect();
    let pill = Rect::from_min_max(
        pos2(snap_px(full.left() + PAD), snap_px(full.top() + PAD)),
        pos2(snap_px(full.right() - PAD), snap_px(full.bottom() - PAD)),
    );
    let c = look(snap, &s);
    let fx = |name: &str, target: Color32| anim::color(&ctx, egui::Id::new(("cm-mini", name)), target, motion.default_effects);
    let (bg, fg_label, track, bar, btn, btn_fg, soft_btn, soft_btn_fg, time_c, tools_c) = (
        fx("bg", c.bg),
        fx("label", c.label),
        fx("track", c.track),
        fx("bar", c.bar),
        fx("btn", c.btn),
        fx("btn-fg", c.btn_fg),
        fx("soft-btn", c.soft_btn),
        fx("soft-btn-fg", c.soft_btn_fg),
        fx("time", c.time),
        fx("tools", c.tools),
    );
    let target_r = if wait { 44.0 } else { 28.0 };
    let radius = anim::f32(&ctx, egui::Id::new("cm-mini-radius"), target_r, motion.slow_spatial);

    // Opening: the pill scales up smoothly from 0.92 as it fades in.
    let opened = *st.opened_at.get_or_insert(now);
    let open_t = ((now - opened) / 0.36).clamp(0.0, 1.0) as f32;
    let k_in = if reduced { 1.0 } else { emph_decel(open_t) };
    let layer = egui::LayerId::new(Order::Middle, egui::Id::new("cm-mini-pill"));
    let scale = 0.92 + 0.08 * k_in;
    ctx.set_transform_layer(layer, TSTransform::new(full.center().to_vec2() * (1.0 - scale), scale));
    if !reduced && now - opened < 0.36 {
        ctx.request_repaint();
    }

    let (frac, time, label, btn_meaning) = face(snap);
    let has_primary = btn_meaning.is_some();
    let mut closed = false;
    let mut start_drag = false;

    let area = egui::Area::new(layer.id).order(Order::Middle).fixed_pos(full.min).constrain(false).fade_in(false);
    area.show(&ctx, |ui| {
        ui.set_clip_rect(full);
        ui.multiply_opacity(k_in);
        let painter = ui.painter().clone();

        // Analytically antialiased rounded pill + two-layer Gaussian shadow + crisp inset 1px rim.
        let border_col = if c.hairline {
            Some(if theme.dark { s.outline_variant.gamma_multiply(0.75) } else { s.outline.gamma_multiply(0.28) })
        } else {
            None
        };
        if let Some(tex) = ensure_pill_texture(&ctx, st, full.size(), radius, bg, border_col, s.shadow, theme.dark, ppp) {
            painter.image(tex.id(), full, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        } else {
            let radii = Radii::all(radius);
            let border = border_col.map_or(Stroke::NONE, |bc| Stroke::new(1.0, bc));
            paint::container(&painter, pill, radii, bg, border);
        }

        let (dragging, hovered, any_down, primary_pressed, primary_released) = if let Some(n) = native {
            (false, n.hovered, false, false, false)
        } else {
            // Child viewport path (Linux & --shot): egui handles dragging and double-clicks.
            let drag = ui.interact(pill, egui::Id::new("cm-mini-drag"), Sense::click_and_drag());
            if drag.drag_started() || drag.dragged() {
                start_drag = true;
            }
            let dragging = drag.drag_started() || drag.dragged();
            let (any_down, primary_pressed, primary_released) = ctx.input(|i| {
                (
                    i.pointer.any_down(),
                    i.pointer.button_pressed(egui::PointerButton::Primary),
                    i.pointer.button_released(egui::PointerButton::Primary),
                )
            });
            if dragging {
                st.block_press = true;
            }
            let cursor = if dragging { egui::CursorIcon::Grabbing } else { egui::CursorIcon::Grab };
            let drag = drag.on_hover_cursor(cursor);
            if drag.double_clicked() {
                bridge.ask_show_main();
            }
            (dragging, ui.rect_contains_pointer(pill), any_down, primary_pressed, primary_released)
        };

        // Progress ring: analytically antialiased Bezier circle & round-capped arc with M3 gap.
        let ring_c = pos2(snap_px(pill.left() + 18.0 + RING / 2.0), snap_px(pill.center().y));
        let ring = Rect::from_center_size(ring_c, Vec2::splat(RING));
        let target = frac.clamp(0.0, 1.0);
        let shown = match st.frac {
            Some(prev) if (target - prev).abs() > 0.01 && !reduced => {
                let from = st.glide.map_or(prev, |(f, at)| f + (prev - f) * ease(((now - at) / 0.6).clamp(0.0, 1.0) as f32));
                st.glide = Some((from, now));
                st.frac = Some(target);
                ctx.request_repaint();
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
        if let Some(tex) = ensure_ring_texture(&ctx, st, shown, track, bar, ppp) {
            let tex_rect = Rect::from_center_size(ring_c, Vec2::splat(RING_TEX_DP));
            painter.image(tex.id(), tex_rect, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }

        // The primary action button inside the ring.
        if let Some((icon, text, action)) = &btn_meaning {
            if st.icon != Some(*icon) {
                st.icon_at = if st.icon.is_some() { now } else { 0.0 };
                st.icon = Some(*icon);
            }
            let rect = Rect::from_center_size(ring_c, Vec2::splat(BUTTON));
            let (btn_hovered, pressed, clicked) = if let Some(n) = native {
                let h = n.hover_btn == Some(MiniBtn::Primary);
                let p = n.pressed_btn == Some(MiniBtn::Primary) && h;
                (h, p, false)
            } else {
                let resp = mini_press(ui, rect, egui::Id::new("cm-mini-primary"), &mut st.press);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text.as_str()));
                let held_on_change = any_down || (primary_released && !primary_pressed);
                if !st.sig.is_empty() && st.sig != *text && held_on_change {
                    st.block_press = true;
                }
                let allow = !st.block_press;
                if st.block_press && !any_down && !dragging {
                    st.block_press = false;
                }
                st.sig = text.clone();
                (resp.hovered(), resp.is_pointer_button_down_on(), resp.clicked() && allow)
            };
            let press = anim::fraction(&ctx, egui::Id::new("cm-mini-press"), if pressed { 1.0 } else { 0.0 }, motion.fast_spatial);
            if wait {
                st.await_at.get_or_insert(now);
            } else {
                st.await_at = None;
            }
            let (nudge_s, nudge_r) = match st.await_at {
                Some(at) if !reduced && now - at < 3.15 => {
                    let q = (((now - at) % 1.05) / 1.05) as f32;
                    if q < 0.60 {
                        ctx.request_repaint();
                    } else {
                        let rest = 1.05 * (1.0 - f64::from(q));
                        ctx.request_repaint_after(std::time::Duration::from_secs_f64(rest.max(0.02)));
                    }
                    nudge(q)
                }
                _ => (1.0, 0.0),
            };
            let (b_fill, b_fg) = match action {
                BtnAction::Primary => (btn, btn_fg),
                BtnAction::OpenApp => (soft_btn, soft_btn_fg),
            };
            let scale = (1.0 - 0.1 * press) * nudge_s;
            let b = Rect::from_center_size(rect.center(), rect.size() * scale);
            let corner = BUTTON / 2.0 + (12.0 - BUTTON / 2.0) * press.clamp(0.0, 1.0);
            paint::container(&painter, b, Radii::all(corner), b_fill, Stroke::NONE);
            let layer_k = anim::fraction(
                &ctx,
                egui::Id::new("cm-mini-btn-l"),
                if pressed { 0.10 } else if btn_hovered { 0.08 } else { 0.0 },
                motion.fast_effects,
            );
            paint::state_layer(&painter, b, Radii::all(corner), b_fg, layer_k);
            let pop = if reduced || st.icon_at == 0.0 || now - st.icon_at >= 0.6 {
                st.icon_at = 0.0;
                1.0
            } else {
                ctx.request_repaint();
                (1.0 - motion.fast_spatial.solve(1.0, 0.0, (now - st.icon_at) as f32).0).max(0.0)
            };
            let icon_base = if *action == BtnAction::OpenApp { 20.0 } else { 22.0 };
            let side = icon_base * (0.7 + 0.3 * pop) * scale;
            let img = icon.widget(*action == BtnAction::Primary, b_fg, side).rotate(nudge_r.to_radians(), Vec2::splat(0.5));
            img.paint_at(ui, Rect::from_center_size(b.center(), Vec2::splat(side)));

            if clicked {
                match action {
                    BtnAction::Primary => {
                        if let Some(sh) = shared.cloned() {
                            std::thread::spawn(move || {
                                if let Err(e) = clockmanage_backend::app::primary_action(&sh) {
                                    log::warn!("mini: {e}");
                                }
                            });
                        }
                    }
                    BtnAction::OpenApp => bridge.ask_show_main(),
                }
            }
        } else {
            if st.block_press && !any_down && !dragging {
                st.block_press = false;
            }
            st.sig.clear();
            st.icon = None;
            st.icon_at = 0.0;
        }

        // Always-visible micro hide button ("×") nestled in the top-right corner, plus a subtle
        // micro open-app button in the bottom-right corner on hover.
        let tools_k = anim::fraction(&ctx, egui::Id::new("cm-mini-tools"), if hovered { 1.0 } else { 0.0 }, motion.fast_effects).clamp(0.0, 1.0);
        let corner_x = snap_px(pill.right() - 20.0);
        let close_c = pos2(corner_x, snap_px(pill.top() + 20.0));
        let open_c = pos2(corner_x, snap_px(pill.bottom() - 20.0));

        // 1. Always-visible micro hide button (soft at rest, crisp on hover).
        {
            let hit = Rect::from_center_size(close_c, Vec2::splat(MICRO_HIT));
            let vis = Rect::from_center_size(close_c, Vec2::splat(MICRO_BTN));
            let (direct, down) = if let Some(n) = native {
                let d = n.hover_btn == Some(MiniBtn::Close);
                (d, n.pressed_btn == Some(MiniBtn::Close) && d)
            } else {
                let tip = tr("mini_hide_the_mini_timer");
                let resp = mini_press(ui, hit, egui::Id::new(("cm-mini-tool", 1usize)), &mut st.press);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
                if resp.clicked() {
                    closed = true;
                }
                (resp.hovered() && !dragging, resp.is_pointer_button_down_on())
            };
            let bg_alpha = if down { 0.18 } else if direct { 0.12 } else { 0.0 };
            let bg_k = anim::fraction(&ctx, egui::Id::new("cm-mini-close-bg"), bg_alpha, motion.fast_effects);
            paint::state_layer(&painter, vis, Radii::all(MICRO_BTN * 0.5), tools_c, bg_k);
            let icon_alpha = if direct || down { 1.0 } else { 0.45 + 0.35 * tools_k };
            Icon::Close.widget(false, tools_c.gamma_multiply(icon_alpha), 14.0).paint_at(ui, Rect::from_center_size(close_c, Vec2::splat(14.0)));
        }

        // 2. Subtle open-app micro button in the bottom-right corner (fades in on pill hover).
        {
            let hit = Rect::from_center_size(open_c, Vec2::splat(MICRO_HIT));
            let vis = Rect::from_center_size(open_c, Vec2::splat(MICRO_BTN));
            let (direct, down) = if let Some(n) = native {
                let d = n.hover_btn == Some(MiniBtn::Open);
                (d, n.pressed_btn == Some(MiniBtn::Open) && d)
            } else {
                let tip = tr("mini_open_the_app");
                let resp = mini_press(ui, hit, egui::Id::new(("cm-mini-tool", 0usize)), &mut st.press);
                resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
                if resp.clicked() && tools_k > 0.25 {
                    bridge.ask_show_main();
                }
                (resp.hovered() && !dragging && tools_k > 0.25, resp.is_pointer_button_down_on())
            };
            let show_k = if direct || down { 1.0 } else { tools_k };
            let bg_alpha = if down { 0.16 } else if direct { 0.10 } else { 0.0 };
            let bg_k = anim::fraction(&ctx, egui::Id::new("cm-mini-open-bg"), bg_alpha, motion.fast_effects);
            paint::state_layer(&painter, vis, Radii::all(MICRO_BTN * 0.5), tools_c, bg_k * show_k);
            if show_k > 0.01 {
                let icon_alpha = (if direct || down { 1.0 } else { 0.78 }) * show_k;
                Icon::Open.widget(false, tools_c.gamma_multiply(icon_alpha), 14.0).paint_at(ui, Rect::from_center_size(open_c, Vec2::splat(14.0)));
            }
        }

        // The time and subtitle: uses the full pill width while resting, yielding smoothly only on hover.
        let info_l = snap_px(ring.right() + 14.0);
        let rest_r = pill.right() - 18.0;
        let hover_r = open_c.x - MICRO_BTN * 0.5 - 8.0;
        let info_r = rest_r + (hover_r - rest_r) * tools_k;
        let time_style = if wait { TypeStyle::new(24.0, 32.0, 400, -0.5) } else { TypeStyle::new(34.0, 38.0, 400, -0.5) };
        let label_style = TypeRole::LabelMedium.emphasized();
        let block_h = time_style.line_height + 2.0 + label_style.line_height;
        let top = snap_px(pill.center().y - block_h / 2.0);
        tick_time(ui, st, &time, pos2(info_l, top), time_style, time_c, now, reduced, ppp);

        let max_w = (info_r - info_l).max(10.0);
        let fmt = label_style.text_format(fg_label);
        let shift = para_shift(&ctx, &fmt);
        let mut job = egui::text::LayoutJob::single_section(label, fmt);
        job.wrap = egui::text::TextWrapping::truncate_at_width(max_w);
        let galley = ui.painter().layout_job(job);
        let ly = snap_px(top + time_style.line_height + 2.0 + shift);
        painter.galley(pos2(info_l, ly), galley, fg_label);
    });

    FrameResult { closed, start_drag, radius, has_primary }
}

/// Tests whether logical point `p` (inside `0..SIZE`) falls inside the rounded pill (with a
/// 1 dp touch slack so grabbing edges feels natural while the shadow stays click-through).
pub(crate) fn point_in_pill(p: Pos2, radius: f32) -> bool {
    let pill = Rect::from_min_max(pos2(PAD - 1.0, PAD - 1.0), pos2(SIZE.x - PAD + 1.0, SIZE.y - PAD + 1.0));
    if !pill.contains(p) {
        return false;
    }
    let r = (radius + 1.0).clamp(0.0, pill.width().min(pill.height()) * 0.5);
    let inner = pill.shrink(r);
    let dx = (inner.left() - p.x).max(0.0).max(p.x - inner.right());
    let dy = (inner.top() - p.y).max(0.0).max(p.y - inner.bottom());
    dx * dx + dy * dy <= r * r
}

/// Analytically antialiased rounded pill card with a soft two-layer Gaussian shadow and crisp
/// inset 1px border, cached per visual key.
#[allow(clippy::too_many_arguments)]
fn ensure_pill_texture(
    ctx: &egui::Context,
    st: &mut State,
    size_dp: Vec2,
    radius_dp: f32,
    bg: Color32,
    border: Option<Color32>,
    shadow: Color32,
    dark: bool,
    ppp: f32,
) -> Option<TextureHandle> {
    let w_px = (size_dp.x * ppp).round().max(1.0) as u32;
    let h_px = (size_dp.y * ppp).round().max(1.0) as u32;
    let key = PillTexKey {
        bg,
        border,
        shadow,
        dark,
        radius_q: (radius_dp * 4.0).round() as i32,
        size_px: [w_px, h_px],
        ppp_bits: ppp.to_bits(),
    };
    if let Some((prev, handle)) = &st.pill_tex
        && *prev == key
    {
        return Some(handle.clone());
    }
    let pm = render_pill_pixmap(w_px, h_px, radius_dp, bg, border, shadow, dark, ppp)?;
    let img = ColorImage::from_rgba_premultiplied([w_px as usize, h_px as usize], pm.data());
    match &mut st.pill_tex {
        Some((prev_key, handle)) => {
            *prev_key = key;
            handle.set(img, TextureOptions::LINEAR);
            Some(handle.clone())
        }
        None => {
            let handle = ctx.load_texture("cm-mini-pill-tex", img, TextureOptions::LINEAR);
            st.pill_tex = Some((key, handle.clone()));
            Some(handle)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn render_pill_pixmap(
    w_px: u32,
    h_px: u32,
    radius_dp: f32,
    bg: Color32,
    border: Option<Color32>,
    shadow: Color32,
    dark: bool,
    ppp: f32,
) -> Option<Pixmap> {
    let mut pm = Pixmap::new(w_px, h_px)?;
    let pad_px = (PAD * ppp).round();
    let pill_w = (w_px as f32 - 2.0 * pad_px).max(4.0);
    let pill_h = (h_px as f32 - 2.0 * pad_px).max(4.0);
    let rad_px = (radius_dp * ppp).clamp(0.0, pill_w.min(pill_h) * 0.5);

    // 1. Soft Gaussian drop shadow (ambient + tight contact), punched out behind the pill.
    let blur_r = (4.0 * ppp).round().max(1.0) as usize;
    let off_y = (2.5 * ppp).round();
    let sw = w_px as usize;
    let sh = h_px as usize;
    let mut mask = Pixmap::new(w_px, h_px)?;
    let mut white = Paint::default();
    white.set_color_rgba8(255, 255, 255, 255);
    white.anti_alias = true;
    if let Some(sp) = rounded_rect_path(pad_px, pad_px + off_y, pill_w, pill_h, rad_px) {
        mask.fill_path(&sp, &white, FillRule::Winding, Transform::identity(), None);
    }
    let mut ambient: Vec<u8> = mask.pixels().iter().map(|p| p.alpha()).collect();
    let mut tmp = vec![0u8; ambient.len()];
    for _ in 0..3 {
        box_blur_h(&ambient, &mut tmp, sw, sh, blur_r);
        box_blur_v(&tmp, &mut ambient, sw, sh, blur_r);
    }

    let mut contact_mask = Pixmap::new(w_px, h_px)?;
    let contact_off = (1.0 * ppp).round();
    let contact_r = (1.5 * ppp).round().max(1.0) as usize;
    if let Some(cp) = rounded_rect_path(pad_px, pad_px + contact_off, pill_w, pill_h, rad_px) {
        contact_mask.fill_path(&cp, &white, FillRule::Winding, Transform::identity(), None);
    }
    let mut contact: Vec<u8> = contact_mask.pixels().iter().map(|p| p.alpha()).collect();
    for _ in 0..2 {
        box_blur_h(&contact, &mut tmp, sw, sh, contact_r);
        box_blur_v(&tmp, &mut contact, sw, sh, contact_r);
    }

    let [sr, sg, sb, _] = shadow.to_srgba_unmultiplied();
    let amb_op = if dark { 0.40_f32 } else { 0.22_f32 };
    let con_op = if dark { 0.28_f32 } else { 0.14_f32 };
    let dst = pm.data_mut();
    for ((&a1, &a2), px_out) in ambient.iter().zip(&contact).zip(dst.as_chunks_mut::<4>().0) {
        let alpha = (f32::from(a1) * amb_op + f32::from(a2) * con_op).round().min(255.0) as u8;
        if alpha > 0 {
            px_out[0] = ((u16::from(sr) * u16::from(alpha) + 127) / 255) as u8;
            px_out[1] = ((u16::from(sg) * u16::from(alpha) + 127) / 255) as u8;
            px_out[2] = ((u16::from(sb) * u16::from(alpha) + 127) / 255) as u8;
            px_out[3] = alpha;
        }
    }

    // 2. Pill fill with exact cubic-Bezier rounded corners.
    if let Some(pill_path) = rounded_rect_path(pad_px, pad_px, pill_w, pill_h, rad_px) {
        let [r, g, b, a] = bg.to_srgba_unmultiplied();
        let mut fill = Paint::default();
        fill.set_color_rgba8(r, g, b, a);
        fill.anti_alias = true;
        pm.fill_path(&pill_path, &fill, FillRule::Winding, Transform::identity(), None);
    }

    // 3. Inset 1px hairline border so it never bleeds outside the pill edge.
    if let Some(bc) = border {
        let half = 0.5 * ppp;
        if let Some(rim_path) = rounded_rect_path(pad_px + half, pad_px + half, (pill_w - ppp).max(1.0), (pill_h - ppp).max(1.0), (rad_px - half).max(0.0)) {
            let [r, g, b, a] = bc.to_srgba_unmultiplied();
            let mut stroke_paint = Paint::default();
            stroke_paint.set_color_rgba8(r, g, b, a);
            stroke_paint.anti_alias = true;
            let stroke = SkiaStroke { width: ppp.max(1.0), ..Default::default() };
            pm.stroke_path(&rim_path, &stroke_paint, &stroke, Transform::identity(), None);
        }
    }

    Some(pm)
}

/// Analytically antialiased circular progress ring (Bezier track + round-capped active arc).
fn ensure_ring_texture(
    ctx: &egui::Context,
    st: &mut State,
    shown: f32,
    track: Color32,
    bar: Color32,
    ppp: f32,
) -> Option<TextureHandle> {
    let key = RingTexKey {
        shown_q: (shown.clamp(0.0, 1.0) * 500.0).round() as i32,
        track,
        bar,
        ppp_bits: ppp.to_bits(),
    };
    if let Some((prev, handle)) = &st.ring_tex
        && *prev == key
    {
        return Some(handle.clone());
    }
    let side_px = (RING_TEX_DP * ppp).round().max(8.0) as u32;
    let pm = render_ring_pixmap(side_px, shown.clamp(0.0, 1.0), track, bar, ppp)?;
    let img = ColorImage::from_rgba_premultiplied([side_px as usize, side_px as usize], pm.data());
    match &mut st.ring_tex {
        Some((prev_key, handle)) => {
            *prev_key = key;
            handle.set(img, TextureOptions::LINEAR);
            Some(handle.clone())
        }
        None => {
            let handle = ctx.load_texture("cm-mini-ring-tex", img, TextureOptions::LINEAR);
            st.ring_tex = Some((key, handle.clone()));
            Some(handle)
        }
    }
}

fn render_ring_pixmap(side_px: u32, shown: f32, track: Color32, bar: Color32, ppp: f32) -> Option<Pixmap> {
    let mut pm = Pixmap::new(side_px, side_px)?;
    let c = side_px as f32 * 0.5;
    let r = (RING * 0.5 - 3.0) * ppp;
    let sw = 4.5 * ppp;
    let stroke = SkiaStroke {
        width: sw,
        line_cap: LineCap::Round,
        ..Default::default()
    };

    let paint_of = |col: Color32| {
        let [cr, cg, cb, ca] = col.to_srgba_unmultiplied();
        let mut p = Paint::default();
        p.set_color_rgba8(cr, cg, cb, ca);
        p.anti_alias = true;
        p
    };

    let start = -FRAC_PI_2;
    if shown <= 0.002 {
        if let Some(full) = circle_path(c, c, r) {
            pm.stroke_path(&full, &paint_of(track), &stroke, Transform::identity(), None);
        }
    } else if shown >= 0.998 {
        if let Some(full) = circle_path(c, c, r) {
            pm.stroke_path(&full, &paint_of(bar), &stroke, Transform::identity(), None);
        }
    } else {
        // Material 3 Expressive gap between active arc and remaining track.
        let sweep = shown * TAU;
        let gap = ((sw + 3.5 * ppp) / r.max(1.0)).clamp(0.18, 0.42);
        let t0 = start + sweep + gap;
        let t1 = start + TAU - gap;
        if t1 - t0 > 0.06
            && let Some(tp) = arc_path(c, c, r, t0, t1)
        {
            pm.stroke_path(&tp, &paint_of(track), &stroke, Transform::identity(), None);
        }
        if let Some(ap) = arc_path(c, c, r, start, start + sweep) {
            pm.stroke_path(&ap, &paint_of(bar), &stroke, Transform::identity(), None);
        }
    }
    Some(pm)
}

fn rounded_rect_path(x: f32, y: f32, w: f32, h: f32, radius: f32) -> Option<Path> {
    if w <= 0.0 || h <= 0.0 {
        return None;
    }
    let r = radius.clamp(0.0, w.min(h) * 0.5);
    const K: f32 = 0.552_284_8;
    let kr = r * K;
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.cubic_to(x + w - r + kr, y, x + w, y + r - kr, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.cubic_to(x + w, y + h - r + kr, x + w - r + kr, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.cubic_to(x + r - kr, y + h, x, y + h - r + kr, x, y + h - r);
    pb.line_to(x, y + r);
    pb.cubic_to(x, y + r - kr, x + r - kr, y, x + r, y);
    pb.close();
    pb.finish()
}

fn circle_path(cx: f32, cy: f32, r: f32) -> Option<Path> {
    arc_path_impl(cx, cy, r, -FRAC_PI_2, -FRAC_PI_2 + TAU, true)
}

fn arc_path(cx: f32, cy: f32, r: f32, a0: f32, a1: f32) -> Option<Path> {
    arc_path_impl(cx, cy, r, a0, a1, false)
}

fn arc_path_impl(cx: f32, cy: f32, r: f32, a0: f32, a1: f32, close: bool) -> Option<Path> {
    let span = a1 - a0;
    if r <= 0.5 || span.abs() < 1e-4 {
        return None;
    }
    let segs = ((span.abs() / FRAC_PI_4).ceil() as usize).max(1);
    let step = span / segs as f32;
    let k = (4.0 / 3.0) * (step * 0.25).tan();
    let mut pb = PathBuilder::new();
    pb.move_to(cx + r * a0.cos(), cy + r * a0.sin());
    for i in 0..segs {
        let t0 = a0 + step * i as f32;
        let t1 = t0 + step;
        let (s0, c0) = t0.sin_cos();
        let (s1, c1) = t1.sin_cos();
        let (x0, y0) = (cx + r * c0, cy + r * s0);
        let (x3, y3) = (cx + r * c1, cy + r * s1);
        pb.cubic_to(x0 - k * r * s0, y0 + k * r * c0, x3 + k * r * s1, y3 - k * r * c1, x3, y3);
    }
    if close {
        pb.close();
    }
    pb.finish()
}

fn box_blur_h(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 || w == 0 || h == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let win = (2 * r + 1) as u32;
    let half = win / 2;
    for y in 0..h {
        let row_s = &src[y * w..(y + 1) * w];
        let row_d = &mut dst[y * w..(y + 1) * w];
        let mut sum = 0u32;
        for &px in row_s.iter().take((r + 1).min(w)) {
            sum += u32::from(px);
        }
        for x in 0..w {
            row_d[x] = ((sum + half) / win).min(255) as u8;
            let add = x + r + 1;
            if add < w {
                sum += u32::from(row_s[add]);
            }
            if x >= r {
                sum -= u32::from(row_s[x - r]);
            }
        }
    }
}

fn box_blur_v(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize) {
    if r == 0 || w == 0 || h == 0 {
        dst.copy_from_slice(src);
        return;
    }
    let win = (2 * r + 1) as u32;
    let half = win / 2;
    for x in 0..w {
        let mut sum = 0u32;
        for y in 0..=r.min(h - 1) {
            sum += u32::from(src[y * w + x]);
        }
        for y in 0..h {
            dst[y * w + x] = ((sum + half) / win).min(255) as u8;
            let add = y + r + 1;
            if add < h {
                sum += u32::from(src[add * w + x]);
            }
            if y >= r {
                sum -= u32::from(src[(y - r) * w + x]);
            }
        }
    }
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

/// The time, glyph by glyph: a digit that changed slides down into place (a flip clock), snapped
/// to physical pixels with a consistent baseline across digits and punctuation.
#[allow(clippy::too_many_arguments)]
fn tick_time(ui: &egui::Ui, st: &mut State, time: &str, at: Pos2, style: TypeStyle, color: Color32, now: f64, reduced: bool, ppp: f32) {
    let chars: Vec<char> = time.chars().collect();
    if time != st.time {
        let old: Vec<char> = st.time.chars().collect();
        let tick = old.len() == chars.len() && chars.iter().any(char::is_ascii_digit) && !reduced;
        st.ticks = (0..chars.len()).map(|i| (tick && old.get(i) != chars.get(i)).then_some(now)).collect();
        st.time = time.to_owned();
    }
    let snap = |v: f32| (v * ppp).round() / ppp;
    let fmt = style.text_format(Color32::PLACEHOLDER);
    let shift = para_shift(ui.ctx(), &fmt);
    let mut x = snap(at.x);
    let mut moving = false;
    for (i, ch) in chars.iter().enumerate() {
        let galley = ui.painter().layout_job(egui::text::LayoutJob::single_section(ch.to_string(), fmt.clone()));
        let since = st.ticks.get(i).copied().flatten().map(|t| now - t);
        let (dy, a) = match since {
            Some(since) if since < 0.26 => {
                moving = true;
                let k = emph_decel((since / 0.26) as f32);
                (-0.36 * style.size * (1.0 - k), k)
            }
            _ => (0.0, 1.0),
        };
        let w = galley.size().x;
        let y = snap(at.y + shift + dy);
        ui.painter().galley_with_override_text_color(pos2(x, y), galley, color.gamma_multiply(a));
        x = snap(x + w + style.tracking);
    }
    if moving {
        ui.ctx().request_repaint();
    }
}

/// The ring's fill, the big text, the line under it and the button (icon, label, action).
fn face(snap: &Snapshot) -> (f32, String, String, Option<(Icon, String, BtnAction)>) {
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
                c.resume.then(|| (Icon::Play, tr("app_resume").to_string(), BtnAction::Primary))
            } else {
                Some((Icon::Pause, tr("day_pause").to_string(), BtnAction::Primary))
            };
            (frac, mmss(p.remaining_ms), label, btn)
        }
        "segment" => {
            let over = p.remaining_ms < 0;
            let (di, dt) = segment_done_btn(c, p);
            if p.stopwatch {
                let frac = if p.dur_ms > 0 { (p.elapsed_ms as f32 / p.dur_ms as f32).min(1.0) } else { 0.0 };
                return (frac, mmss(p.elapsed_ms), format!("{} · {}", p.title, tr("mini_untimed")), Some((di, dt, BtnAction::Primary)));
            }
            let frac = if over { 1.0 } else { p.elapsed_ms as f32 / p.dur_ms.max(1) as f32 };
            let time = if over { format!("+{}", mmss(-p.remaining_ms)) } else { mmss(p.remaining_ms) };
            if p.prep {
                let what = if over { tr("mini_time_to_lie_down") } else { tr("mini_getting_ready") };
                return (frac, time, format!("{} · {what}", p.title), Some((Icon::Bed, tr("app_in_bed").into(), BtnAction::Primary)));
            }
            let label = if over { format!("{} · {}", p.title, tr("mini_over")) } else { p.title.clone() };
            let (bi, bt) = if p.alarm { (Icon::Alarm, tr("app_im_up").to_string()) } else { (di, dt) };
            (frac, time, label, Some((bi, bt, BtnAction::Primary)))
        }
        "await" => {
            let time = match part_n(&p.subtitle) {
                Some(n) => format!("{} {n}", tr("mini_part")),
                None => tr("mini_next").into(),
            };
            (
                1.0,
                time,
                format!("{} · {}", tr("view_break_over"), mmss(p.waiting_ms)),
                Some((Icon::Play, tr("app_start_the_next_part").into(), BtnAction::Primary)),
            )
        }
        "lunch" => (
            0.0,
            mmss(p.elapsed_ms),
            tr("mini_lunch_press_when_youve_eaten").into(),
            Some((Icon::Play, tr("mini_done_eating_start").into(), BtnAction::Primary)),
        ),
        "done" => {
            let m = v.work_ms / 60_000;
            let label = if v.lock.blocked { tr!("mini_min_of_study_lock_on", v = m) } else { tr!("mini_min_of_study_lock_off", v = m) };
            (1.0, tr("art_done").into(), label, Some((Icon::Check, tr("mini_open_the_app").into(), BtnAction::OpenApp)))
        }
        _ => {
            // At night the day starts only from the app window, with a confirmation: offer a direct
            // Open button inside the ring instead of an empty hollow circle.
            let start = c.start_day && !c.night_start;
            let time = if start { tr("mini_start").to_string() } else { "--:--".into() };
            let label = if start {
                tr("mini_start_the_study_day").to_string()
            } else if c.start_day {
                tr("mini_night_start_the_day_in").to_string()
            } else {
                p.title.clone()
            };
            let btn = if start {
                Some((Icon::Play, tr("app_start_day").to_string(), BtnAction::Primary))
            } else {
                Some((Icon::Open, tr("mini_open_the_app").to_string(), BtnAction::OpenApp))
            };
            (0.0, time, label, btn)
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

/// Primary button on the mini timer for a running segment, matching `app::primary_action`.
fn segment_done_btn(c: &clockmanage_core::view::Can, p: &clockmanage_core::view::PhaseView) -> (Icon, String) {
    if c.back_start && !p.alarm {
        (Icon::Play, tr("today_back_start").to_string())
    } else {
        (Icon::Check, tr!("mini_done_with", p = p.title.to_lowercase()))
    }
}

#[cfg(windows)]
mod win {
    #![allow(unsafe_code)]

    use std::collections::VecDeque;
    use std::mem::size_of;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex, Once, OnceLock};
    use std::time::{Duration, Instant};

    use clockmanage_backend::Shared;
    use egui::{Pos2, Rect, ViewportId, pos2};
    use nikgob_md3e::{ColorScheme, Theme};
    use windows::Win32::Foundation::{HANDLE, HMODULE, HWND, LPARAM, LRESULT, POINT, RECT, WAIT_FAILED, WAIT_OBJECT_0, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromWindow, ValidateRect,
    };
    use windows::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows::Win32::System::Threading::{INFINITE, SetEvent, WaitForSingleObject};
    use windows::Win32::UI::Input::KeyboardAndMouse::{ReleaseCapture, SetCapture, TME_LEAVE, TME_NONCLIENT, TRACKMOUSEEVENT, TrackMouseEvent};
    use windows::Win32::UI::WindowsAndMessaging::{
        CS_DBLCLKS, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetSystemMetrics, GetWindowLongPtrW, GetWindowRect,
        HTCAPTION, HTCLIENT, HTTRANSPARENT, HWND_TOPMOST, IDC_ARROW, IDC_HAND, IDC_SIZEALL, LoadCursorW, MSG, MWMO_INPUTAVAILABLE, MsgWaitForMultipleObjectsEx, PM_REMOVE,
        PeekMessageW, QS_ALLINPUT, RegisterClassExW, SC_CLOSE, SC_KEYMENU, SC_MAXIMIZE, SC_MINIMIZE, SC_MOUSEMENU, SC_RESTORE, SC_SIZE, SM_CXSCREEN, SM_CYSCREEN, SW_HIDE,
        SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SWP_SHOWWINDOW, SetCursor, SetWindowLongPtrW, SetWindowPos, ShowWindow, TranslateMessage,
        WM_CAPTURECHANGED, WM_CLOSE, WM_CONTEXTMENU, WM_DISPLAYCHANGE, WM_DPICHANGED, WM_ENTERSIZEMOVE, WM_ERASEBKGND, WM_EXITSIZEMOVE, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
        WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCALCSIZE, WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WM_NCMOUSEMOVE, WM_NCRBUTTONDOWN, WM_NCRBUTTONUP, WM_PAINT, WM_SETCURSOR, WM_SYSCOMMAND,
        WNDCLASSEXW, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::PCWSTR;
    use windows_sys::Win32::Foundation::CloseHandle as sys_close_handle;
    use windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute;
    use windows_sys::Win32::System::Threading::CreateEventW as sys_create_event;
    use windows_sys::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForMonitor, MDT_EFFECTIVE_DPI, SetThreadDpiAwarenessContext};

    use super::{BtnAction, FrameResult, MiniBtn, NativeInput, SIZE, State, draw_contents, face, hit_button, point_in_pill};
    use crate::dcomp::{DCompDevice, DCompTarget, EguiPainter};
    use crate::host::Bridge;

    const WM_NCMOUSELEAVE_MSG: u32 = 0x02A2;
    const WM_MOUSELEAVE_MSG: u32 = 0x02A3;

    enum Cmd {
        Toggle(Option<Rect>),
        Open(Option<Rect>),
        SyncState,
    }

    struct SharedInput {
        cmds: VecDeque<Cmd>,
        theme: Option<Theme>,
        bridge: Option<Arc<Bridge>>,
        shared: Option<Arc<Shared>>,
    }

    struct Mailbox {
        input: Mutex<SharedInput>,
        wake_event: isize,
    }

    impl Drop for Mailbox {
        fn drop(&mut self) {
            if self.wake_event != 0 {
                unsafe {
                    sys_close_handle(self.wake_event as windows_sys::Win32::Foundation::HANDLE);
                }
            }
        }
    }

    impl Mailbox {
        fn wake(&self) {
            if self.wake_event != 0 {
                unsafe {
                    let _ = SetEvent(HANDLE(self.wake_event as *mut core::ffi::c_void));
                }
            }
        }
    }

    static MAILBOX: OnceLock<Arc<Mailbox>> = OnceLock::new();
    static MINI_OPEN: AtomicBool = AtomicBool::new(false);
    static CLASS_ONCE: Once = Once::new();

    fn ensure_started(bridge: Option<Arc<Bridge>>, shared: Option<Arc<Shared>>) -> Arc<Mailbox> {
        let mb = MAILBOX.get_or_init(|| {
            let evt = unsafe { sys_create_event(std::ptr::null(), 0, 0, std::ptr::null()) };
            let mb = Arc::new(Mailbox {
                input: Mutex::new(SharedInput {
                    cmds: VecDeque::new(),
                    theme: None,
                    bridge: bridge.clone(),
                    shared: shared.clone(),
                }),
                wake_event: evt as isize,
            });
            let thread_mb = mb.clone();
            std::thread::Builder::new()
                .name("cm-mini".into())
                .spawn(move || run_thread(thread_mb))
                .expect("spawn mini timer thread");
            mb
        });
        let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
        if g.bridge.is_none()
            && let Some(b) = bridge
        {
            g.bridge = Some(b);
        }
        if g.shared.is_none()
            && let Some(s) = shared
        {
            g.shared = Some(s);
        }
        mb.clone()
    }

    pub fn init(bridge: Arc<Bridge>, shared: Arc<Shared>, start_open: bool) {
        bridge.set_shared(shared.clone());
        let mb = ensure_started(Some(bridge), Some(shared));
        if start_open {
            MINI_OPEN.store(true, Ordering::Relaxed);
            {
                let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                g.cmds.push_back(Cmd::Open(None));
            }
            mb.wake();
        }
    }

    pub fn sync_theme(theme: Theme) {
        let Some(mb) = MAILBOX.get() else { return };
        let changed = {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if g.theme == Some(theme) {
                false
            } else {
                g.theme = Some(theme);
                true
            }
        };
        if changed {
            mb.wake();
        }
    }

    pub fn sync_state() {
        if !MINI_OPEN.load(Ordering::Relaxed) {
            return;
        }
        let Some(mb) = MAILBOX.get() else { return };
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            if !matches!(g.cmds.back(), Some(Cmd::SyncState)) {
                g.cmds.push_back(Cmd::SyncState);
            }
        }
        mb.wake();
    }

    pub fn toggle(screen: Option<Rect>) {
        let Some(mb) = MAILBOX.get() else { return };
        {
            let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            g.cmds.push_back(Cmd::Toggle(screen));
        }
        mb.wake();
    }

    pub fn is_open() -> bool {
        MINI_OPEN.load(Ordering::Relaxed)
    }

    pub(super) struct WindowInput {
        ppp: f32,
        pill_radius: f32,
        has_primary: bool,
        tracking_client_leave: bool,
        tracking_nc_leave: bool,
        pointer_inside: bool,
        hover_btn: Option<MiniBtn>,
        pressed_btn: Option<MiniBtn>,
        clicked_btn: Option<MiniBtn>,
        open_main: bool,
        in_size_move: bool,
        moved: bool,
        win_pos_px: [i32; 2],
        dpi_dirty: bool,
        needs_repaint: bool,
        close_requested: bool,
    }

    impl WindowInput {
        fn new() -> Self {
            Self {
                ppp: 1.0,
                pill_radius: 28.0,
                has_primary: true,
                tracking_client_leave: false,
                tracking_nc_leave: false,
                pointer_inside: false,
                hover_btn: None,
                pressed_btn: None,
                clicked_btn: None,
                open_main: false,
                in_size_move: false,
                moved: false,
                win_pos_px: [0, 0],
                dpi_dirty: false,
                needs_repaint: false,
                close_requested: false,
            }
        }

        fn has_pending_work(&self) -> bool {
            self.needs_repaint
                || self.clicked_btn.is_some()
                || self.open_main
                || self.moved
                || self.dpi_dirty
                || self.close_requested
        }

        fn reset_interaction(&mut self) {
            self.tracking_client_leave = false;
            self.tracking_nc_leave = false;
            self.pointer_inside = false;
            self.hover_btn = None;
            if self.pressed_btn.take().is_some() {
                unsafe {
                    let _ = ReleaseCapture();
                }
            }
            self.clicked_btn = None;
            self.open_main = false;
            self.in_size_move = false;
            self.moved = false;
            self.dpi_dirty = false;
            self.needs_repaint = false;
            self.close_requested = false;
        }
    }

    fn client_pos_dp(lparam: isize, ppp: f32) -> Pos2 {
        let x = ((lparam as usize & 0xFFFF) as u16 as i16) as f32;
        let y = (((lparam as usize >> 16) & 0xFFFF) as u16 as i16) as f32;
        pos2(x / ppp.max(1.0), y / ppp.max(1.0))
    }

    fn cursor_in_pill(hwnd: HWND, ppp: f32, radius: f32) -> Option<Pos2> {
        let mut cur = POINT::default();
        let mut wr = RECT::default();
        if unsafe { GetCursorPos(&mut cur).is_ok() && GetWindowRect(hwnd, &mut wr).is_ok() } {
            let local = pos2((cur.x - wr.left) as f32 / ppp.max(1.0), (cur.y - wr.top) as f32 / ppp.max(1.0));
            if point_in_pill(local, radius) {
                return Some(local);
            }
        }
        None
    }

    fn track_mouse(hwnd: HWND, flags: windows::Win32::UI::Input::KeyboardAndMouse::TRACKMOUSEEVENT_FLAGS) {
        let mut tme = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: flags,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        unsafe {
            let _ = TrackMouseEvent(&mut tme);
        }
    }

    unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
        if msg == WM_NCCALCSIZE && wparam.0 != 0 {
            return LRESULT(0);
        }
        if msg == WM_ERASEBKGND {
            return LRESULT(1);
        }
        if msg == WM_PAINT {
            unsafe {
                let _ = ValidateRect(Some(hwnd), None);
            }
            return LRESULT(0);
        }
        if msg == WM_SYSCOMMAND {
            let cmd = (wparam.0 as u32) & 0xFFF0;
            if matches!(cmd, SC_SIZE | SC_MINIMIZE | SC_MAXIMIZE | SC_RESTORE | SC_MOUSEMENU | SC_KEYMENU | SC_CLOSE) {
                return LRESULT(0);
            }
        }
        if matches!(msg, WM_NCRBUTTONDOWN | WM_NCRBUTTONUP | WM_CONTEXTMENU) {
            return LRESULT(0);
        }

        let ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *mut WindowInput;
        if ptr.is_null() {
            return unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) };
        }
        let st = unsafe { &mut *ptr };

        match msg {
            WM_CLOSE => {
                st.close_requested = true;
                LRESULT(0)
            }
            WM_NCHITTEST => {
                if st.pressed_btn.is_some() {
                    return LRESULT(HTCLIENT as isize);
                }
                let sx = ((lparam.0 as usize & 0xFFFF) as u16 as i16) as i32;
                let sy = (((lparam.0 as usize >> 16) & 0xFFFF) as u16 as i16) as i32;
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(hwnd, &mut wr) }.is_ok() {
                    let local = pos2((sx - wr.left) as f32 / st.ppp.max(1.0), (sy - wr.top) as f32 / st.ppp.max(1.0));
                    if point_in_pill(local, st.pill_radius) {
                        if hit_button(local, st.has_primary, true).is_some() {
                            return LRESULT(HTCLIENT as isize);
                        }
                        return LRESULT(HTCAPTION as isize);
                    }
                }
                LRESULT(HTTRANSPARENT as isize)
            }
            WM_SETCURSOR => {
                let hit = (lparam.0 as u32) & 0xFFFF;
                if hit == HTCLIENT {
                    let res = if st.pressed_btn.is_some() || st.hover_btn.is_some() { IDC_HAND } else { IDC_ARROW };
                    let hcur = unsafe { LoadCursorW(None, res) }.ok();
                    unsafe {
                        SetCursor(hcur);
                    }
                    return LRESULT(1);
                }
                if hit == HTCAPTION {
                    let res = if st.in_size_move { IDC_SIZEALL } else { IDC_ARROW };
                    let hcur = unsafe { LoadCursorW(None, res) }.ok();
                    unsafe {
                        SetCursor(hcur);
                    }
                    return LRESULT(1);
                }
                unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
            }
            WM_DPICHANGED => {
                let new_dpi = (wparam.0 & 0xFFFF) as u32;
                if new_dpi > 0 {
                    st.ppp = (new_dpi as f32 / 96.0).max(1.0);
                }
                st.dpi_dirty = true;
                st.needs_repaint = true;
                if lparam.0 != 0 {
                    let suggested = unsafe { &*(lparam.0 as *const RECT) };
                    let w = (SIZE.x * st.ppp).round().max(1.0) as i32;
                    let h = (SIZE.y * st.ppp).round().max(1.0) as i32;
                    unsafe {
                        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), suggested.left, suggested.top, w, h, SWP_NOACTIVATE | SWP_NOZORDER);
                    }
                }
                LRESULT(0)
            }
            WM_DISPLAYCHANGE => {
                st.dpi_dirty = true;
                st.needs_repaint = true;
                LRESULT(0)
            }
            WM_ENTERSIZEMOVE => {
                st.in_size_move = true;
                st.pressed_btn = None;
                LRESULT(0)
            }
            WM_EXITSIZEMOVE => {
                st.in_size_move = false;
                st.moved = true;
                st.needs_repaint = true;
                let cur = cursor_in_pill(hwnd, st.ppp, st.pill_radius);
                st.pointer_inside = cur.is_some();
                st.hover_btn = cur.and_then(|p| hit_button(p, st.has_primary, true));
                LRESULT(0)
            }
            WM_NCLBUTTONDBLCLK => {
                st.open_main = true;
                st.needs_repaint = true;
                LRESULT(0)
            }
            WM_NCMOUSEMOVE => {
                if !st.tracking_nc_leave {
                    track_mouse(hwnd, TME_NONCLIENT | TME_LEAVE);
                    st.tracking_nc_leave = true;
                }
                if !st.pointer_inside || st.hover_btn.is_some() {
                    st.pointer_inside = true;
                    st.hover_btn = None;
                    st.needs_repaint = true;
                }
                LRESULT(0)
            }
            WM_NCMOUSELEAVE_MSG => {
                st.tracking_nc_leave = false;
                if st.pressed_btn.is_none() && cursor_in_pill(hwnd, st.ppp, st.pill_radius).is_none() && (st.pointer_inside || st.hover_btn.is_some()) {
                    st.pointer_inside = false;
                    st.hover_btn = None;
                    st.needs_repaint = true;
                }
                LRESULT(0)
            }
            WM_MOUSEMOVE => {
                if !st.tracking_client_leave {
                    track_mouse(hwnd, TME_LEAVE);
                    st.tracking_client_leave = true;
                }
                let pos = client_pos_dp(lparam.0, st.ppp);
                let inside = point_in_pill(pos, st.pill_radius);
                let hb = hit_button(pos, st.has_primary, true);
                if st.pointer_inside != inside || st.hover_btn != hb {
                    st.pointer_inside = inside;
                    st.hover_btn = hb;
                    st.needs_repaint = true;
                }
                LRESULT(0)
            }
            WM_MOUSELEAVE_MSG => {
                st.tracking_client_leave = false;
                if st.pressed_btn.is_none() {
                    match cursor_in_pill(hwnd, st.ppp, st.pill_radius) {
                        None => {
                            if st.pointer_inside || st.hover_btn.is_some() {
                                st.pointer_inside = false;
                                st.hover_btn = None;
                                st.needs_repaint = true;
                            }
                        }
                        Some(local) => {
                            let hb = hit_button(local, st.has_primary, true);
                            if !st.pointer_inside || st.hover_btn != hb {
                                st.pointer_inside = true;
                                st.hover_btn = hb;
                                st.needs_repaint = true;
                            }
                        }
                    }
                }
                LRESULT(0)
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let pos = client_pos_dp(lparam.0, st.ppp);
                st.pointer_inside = true;
                if let Some(btn) = hit_button(pos, st.has_primary, true) {
                    unsafe {
                        SetCapture(hwnd);
                    }
                    st.pressed_btn = Some(btn);
                    st.hover_btn = Some(btn);
                    st.needs_repaint = true;
                }
                LRESULT(0)
            }
            WM_LBUTTONUP => {
                let pos = client_pos_dp(lparam.0, st.ppp);
                if let Some(pressed) = st.pressed_btn.take() {
                    unsafe {
                        let _ = ReleaseCapture();
                    }
                    let over = hit_button(pos, st.has_primary, true);
                    if over == Some(pressed) {
                        st.clicked_btn = Some(pressed);
                    }
                    st.hover_btn = over;
                    st.pointer_inside = point_in_pill(pos, st.pill_radius);
                    st.needs_repaint = true;
                }
                LRESULT(0)
            }
            WM_CAPTURECHANGED => {
                if st.pressed_btn.take().is_some() {
                    st.needs_repaint = true;
                }
                LRESULT(0)
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    fn create_mini_hwnd(input: &mut WindowInput) -> windows::core::Result<HWND> {
        let cls_name: Vec<u16> = "cm-mini-dcomp\0".encode_utf16().collect();
        let hinst: HMODULE = unsafe { GetModuleHandleW(None)? };
        CLASS_ONCE.call_once(|| {
            let wc = WNDCLASSEXW {
                cbSize: size_of::<WNDCLASSEXW>() as u32,
                style: CS_DBLCLKS,
                lpfnWndProc: Some(wndproc),
                hInstance: hinst.into(),
                lpszClassName: PCWSTR(cls_name.as_ptr()),
                ..Default::default()
            };
            unsafe {
                RegisterClassExW(&wc);
            }
        });
        let title: Vec<u16> = "ClockManage Mini Timer\0".encode_utf16().collect();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOREDIRECTIONBITMAP,
                PCWSTR(cls_name.as_ptr()),
                PCWSTR(title.as_ptr()),
                WS_POPUP,
                0,
                0,
                SIZE.x as i32,
                SIZE.y as i32,
                None,
                None,
                Some(hinst.into()),
                None,
            )?
        };
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, (input as *mut WindowInput) as isize);
        }
        const DWMWA_NCRENDERING_POLICY: u32 = 2;
        const DWMWA_TRANSITIONS_FORCEDISABLED: u32 = 3;
        const DWMWA_WINDOW_CORNER_PREFERENCE: u32 = 33;
        const DWMWA_BORDER_COLOR: u32 = 34;
        let yes: u32 = 1;
        let no_frame: u32 = 1;
        let no_round: u32 = 1;
        let no_color: u32 = 0xFFFF_FFFE;
        let raw_hwnd = hwnd.0 as windows_sys::Win32::Foundation::HWND;
        unsafe {
            DwmSetWindowAttribute(raw_hwnd, DWMWA_NCRENDERING_POLICY, (&raw const no_frame).cast(), 4);
            DwmSetWindowAttribute(raw_hwnd, DWMWA_TRANSITIONS_FORCEDISABLED, (&raw const yes).cast(), 4);
            DwmSetWindowAttribute(raw_hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, (&raw const no_round).cast(), 4);
            DwmSetWindowAttribute(raw_hwnd, DWMWA_BORDER_COLOR, (&raw const no_color).cast(), 4);
        }
        Ok(hwnd)
    }

    fn new_mini_context(theme: Theme) -> egui::Context {
        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        crate::prepare_fonts(&mut defs);
        ctx.set_fonts(defs);
        nikgob_md3e::icons::install(&ctx);
        apply_theme(&ctx, theme);
        ctx
    }

    fn apply_theme(ctx: &egui::Context, theme: Theme) {
        theme.install(ctx);
        ctx.all_styles_mut(|style| crate::text_rendering().apply_to_visuals(&mut style.visuals));
    }

    fn monitor_info_of(hwnd: HWND) -> ([i32; 4], f32) {
        let mut hmon = unsafe { MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST) };
        if hmon.0.is_null() {
            hmon = unsafe { MonitorFromWindow(HWND::default(), MONITOR_DEFAULTTOPRIMARY) };
        }
        if !hmon.0.is_null() {
            let mut mi = MONITORINFO {
                cbSize: size_of::<MONITORINFO>() as u32,
                ..Default::default()
            };
            if unsafe { GetMonitorInfoW(hmon, &mut mi) }.as_bool() {
                let rc = mi.rcWork;
                let w = rc.right - rc.left;
                let h = rc.bottom - rc.top;
                if w > 0 && h > 0 {
                    let mut dpi_x = 0u32;
                    let mut dpi_y = 0u32;
                    let sys_hmon = hmon.0 as windows_sys::Win32::Graphics::Gdi::HMONITOR;
                    let scale = if unsafe { GetDpiForMonitor(sys_hmon, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) } == 0 && dpi_x > 0 {
                        (dpi_x as f32 / 96.0).max(1.0)
                    } else {
                        1.0
                    };
                    return ([rc.left, rc.top, w, h], scale);
                }
            }
        }
        let (w, h) = unsafe { (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN)) };
        ([0, 0, w.max(1280), h.max(720)], 1.0)
    }

    fn drain_messages() {
        let mut msg = MSG::default();
        while unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
    }

    fn has_pending_cmd(mb: &Mailbox) -> bool {
        let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
        if !g.cmds.is_empty() {
            return true;
        }
        drop(g);
        let evt = HANDLE(mb.wake_event as *mut core::ffi::c_void);
        !evt.is_invalid() && unsafe { WaitForSingleObject(evt, 0) } == WAIT_OBJECT_0
    }

    fn wait_for_wake(mb: &Mailbox, input: &WindowInput, wake_on_input: bool, deadline: Option<Instant>) {
        loop {
            drain_messages();
            {
                let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if !g.cmds.is_empty() {
                    return;
                }
            }
            if wake_on_input && input.has_pending_work() {
                return;
            }
            let timeout_ms = match deadline {
                None => INFINITE,
                Some(dl) => {
                    let now = Instant::now();
                    if now >= dl {
                        return;
                    }
                    let ms = dl.saturating_duration_since(now).as_millis().min(u128::from(u32::MAX - 1));
                    (ms as u32).max(1)
                }
            };
            let evt = [HANDLE(mb.wake_event as *mut core::ffi::c_void)];
            let res = unsafe { MsgWaitForMultipleObjectsEx(Some(&evt), timeout_ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE) };
            if res == WAIT_OBJECT_0 {
                return;
            }
            if res == WAIT_FAILED {
                std::thread::sleep(Duration::from_millis(16));
                return;
            }
        }
    }

    pub(super) struct MiniWindow {
        hwnd: HWND,
        input: Box<WindowInput>,
        dev: DCompDevice,
        target: DCompTarget,
        painter: EguiPainter,
        ctx: egui::Context,
        theme: Theme,
        ppp: f32,
        win_size_px: [u32; 2],
        st: State,
        revealed: bool,
        prev_anim: bool,
    }

    impl Drop for MiniWindow {
        fn drop(&mut self) {
            unsafe {
                SetWindowLongPtrW(self.hwnd, GWLP_USERDATA, 0);
                let _ = DestroyWindow(self.hwnd);
            }
        }
    }

    impl MiniWindow {
        pub(super) fn new(theme: Theme) -> windows::core::Result<Self> {
            let mut input = Box::new(WindowInput::new());
            let hwnd = create_mini_hwnd(&mut input)?;
            let (_, ppp) = monitor_info_of(hwnd);
            input.ppp = ppp;
            let w_px = (SIZE.x * ppp).round().max(1.0) as u32;
            let h_px = (SIZE.y * ppp).round().max(1.0) as u32;
            let dev = DCompDevice::new()?;
            let mut target = DCompTarget::new(&dev, hwnd.0 as windows_sys::Win32::Foundation::HWND, w_px, h_px)?;
            let mut painter = EguiPainter::new();
            let ctx = new_mini_context(theme);
            let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
            painter.apply_textures(&dev, &mut warm.textures_delta);
            target.begin_frame(&dev, [0.0; 4]);
            let _ = target.present(&dev, false);
            Ok(Self {
                hwnd,
                input,
                dev,
                target,
                painter,
                ctx,
                theme,
                ppp,
                win_size_px: [w_px, h_px],
                st: State::default(),
                revealed: false,
                prev_anim: false,
            })
        }

        pub(super) fn set_theme(&mut self, theme: Theme) {
            if self.theme != theme {
                self.theme = theme;
                apply_theme(&self.ctx, theme);
            }
        }

        fn ensure_size(&mut self, ppp: f32) -> windows::core::Result<()> {
            let ppp = ppp.max(1.0);
            let w_px = (SIZE.x * ppp).round().max(1.0) as u32;
            let h_px = (SIZE.y * ppp).round().max(1.0) as u32;
            if (self.ppp - ppp).abs() > 1e-4 || self.win_size_px != [w_px, h_px] {
                self.ppp = ppp;
                self.input.ppp = ppp;
                self.win_size_px = [w_px, h_px];
                unsafe {
                    SetWindowPos(self.hwnd, Some(HWND_TOPMOST), 0, 0, w_px as i32, h_px as i32, SWP_NOMOVE | SWP_NOACTIVATE | SWP_FRAMECHANGED)?;
                }
                self.target.resize(&self.dev, w_px, h_px)?;
            }
            Ok(())
        }

        pub(super) fn open(&mut self, hint_screen: Option<Rect>, persist: bool) {
            self.st.open = true;
            self.st.reset_view();
            self.input.reset_interaction();
            self.revealed = false;
            self.prev_anim = false;
            let ([mx, my, mw, mh], mon_ppp) = crate::winshape::target_monitor_px().unwrap_or_else(|| monitor_info_of(self.hwnd));
            let ppp = mon_ppp.max(1.0);
            let mon_dp = hint_screen.unwrap_or_else(|| Rect::from_min_size(pos2(mx as f32 / ppp, my as f32 / ppp), egui::vec2(mw as f32 / ppp, mh as f32 / ppp)));
            let pos_dp = self
                .st
                .pos
                .or_else(|| crate::winstate::saved_mini_pos(Some(mon_dp), SIZE))
                .unwrap_or_else(|| pos2(mon_dp.right() - SIZE.x - 16.0, mon_dp.top() + 40.0));
            let pos_dp = crate::winstate::clamp_to_screen(pos_dp, SIZE, mon_dp);
            let w_px = (SIZE.x * ppp).round().max(1.0) as i32;
            let h_px = (SIZE.y * ppp).round().max(1.0) as i32;
            let px_x = (pos_dp.x * ppp).round() as i32;
            let px_y = (pos_dp.y * ppp).round() as i32;
            self.st.pos = Some(pos_dp);
            self.input.win_pos_px = [px_x, px_y];
            self.ppp = ppp;
            self.input.ppp = ppp;
            self.win_size_px = [w_px as u32, h_px as u32];
            unsafe {
                let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), px_x, px_y, w_px, h_px, SWP_NOACTIVATE | SWP_FRAMECHANGED);
            }
            let _ = self.target.resize(&self.dev, w_px as u32, h_px as u32);
            MINI_OPEN.store(true, Ordering::Relaxed);
            if persist && !crate::shot::offscreen() {
                crate::winstate::record_mini(self.st.pos, true);
            }
        }

        pub(super) fn close(&mut self, persist: bool) {
            self.st.open = false;
            self.st.reset_view();
            self.revealed = false;
            self.prev_anim = false;
            self.target.begin_frame(&self.dev, [0.0; 4]);
            let _ = self.target.present(&self.dev, false);
            self.input.reset_interaction();
            unsafe {
                let _ = ShowWindow(self.hwnd, SW_HIDE);
            }
            MINI_OPEN.store(false, Ordering::Relaxed);
            if persist && !crate::shot::offscreen() {
                crate::winstate::record_mini(self.st.pos, false);
            }
        }

        fn recreate_on_device_loss(&mut self) -> windows::core::Result<()> {
            let dev = DCompDevice::new()?;
            let [w, h] = self.win_size_px;
            let target = DCompTarget::new(&dev, self.hwnd.0 as windows_sys::Win32::Foundation::HWND, w.max(1), h.max(1))?;
            let mut painter = EguiPainter::new();
            let ctx = new_mini_context(self.theme);
            let mut warm = ctx.run_ui(egui::RawInput::default(), |_| {});
            painter.apply_textures(&dev, &mut warm.textures_delta);
            self.st.pill_tex = None;
            self.st.ring_tex = None;
            self.dev = dev;
            self.target = target;
            self.painter = painter;
            self.ctx = ctx;
            Ok(())
        }

        pub(super) fn step(
            &mut self,
            bridge: &Bridge,
            shared: &Arc<Shared>,
            now: f64,
            reveal_on_first_frame: bool,
        ) -> windows::core::Result<Option<(bool, Duration)>> {
            if !self.st.open {
                return Ok(None);
            }
            self.input.needs_repaint = false;
            if self.input.close_requested {
                self.close(true);
                bridge.wake();
                return Ok(None);
            }
            if self.input.open_main {
                self.input.open_main = false;
                bridge.ask_show_main();
            }
            if let Some(btn) = self.input.clicked_btn.take() {
                match btn {
                    MiniBtn::Close => {
                        self.close(true);
                        bridge.wake();
                        return Ok(None);
                    }
                    MiniBtn::Open => {
                        bridge.ask_show_main();
                    }
                    MiniBtn::Primary => {
                        if let Some(snap) = bridge.snapshot()
                            && let Some((_, _, action)) = face(&snap).3
                        {
                            match action {
                                BtnAction::Primary => {
                                    let sh = shared.clone();
                                    std::thread::spawn(move || {
                                        if let Err(e) = clockmanage_backend::app::primary_action(&sh) {
                                            log::warn!("mini: {e}");
                                        }
                                    });
                                }
                                BtnAction::OpenApp => bridge.ask_show_main(),
                            }
                        }
                    }
                }
            }
            if self.dev.is_device_lost() {
                self.recreate_on_device_loss()?;
            }
            if self.input.dpi_dirty {
                self.input.dpi_dirty = false;
                let (_, new_ppp) = monitor_info_of(self.hwnd);
                self.ensure_size(new_ppp)?;
            }
            if self.input.moved {
                self.input.moved = false;
                let ([mx, my, mw, mh], new_ppp) = monitor_info_of(self.hwnd);
                self.ensure_size(new_ppp)?;
                let mut wr = RECT::default();
                if unsafe { GetWindowRect(self.hwnd, &mut wr) }.is_ok() {
                    let w_px = self.win_size_px[0] as i32;
                    let h_px = self.win_size_px[1] as i32;
                    // Keep at least the pill body inside the monitor work area.
                    let pad_px = (super::PAD * self.ppp).round() as i32;
                    let min_x = mx - pad_px;
                    let max_x = (mx + mw - w_px + pad_px).max(min_x);
                    let min_y = my - pad_px;
                    let max_y = (my + mh - h_px + pad_px).max(min_y);
                    let cx = wr.left.clamp(min_x, max_x);
                    let cy = wr.top.clamp(min_y, max_y);
                    if cx != wr.left || cy != wr.top {
                        unsafe {
                            let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), cx, cy, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE);
                        }
                    }
                    self.input.win_pos_px = [cx, cy];
                    let pos_dp = pos2(cx as f32 / self.ppp, cy as f32 / self.ppp);
                    self.st.pos = Some(pos_dp);
                    if !crate::shot::offscreen() {
                        crate::winstate::record_mini(Some(pos_dp), true);
                    }
                }
            }

            let Some(snap) = bridge.snapshot() else {
                return Ok(Some((false, Duration::from_millis(100))));
            };

            let mut raw = egui::RawInput {
                viewport_id: ViewportId::ROOT,
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                time: Some(now),
                focused: false,
                system_theme: Some(if self.theme.dark { egui::Theme::Dark } else { egui::Theme::Light }),
                ..Default::default()
            };
            let vp = raw.viewports.entry(ViewportId::ROOT).or_default();
            vp.native_pixels_per_point = Some(self.ppp);
            vp.focused = Some(false);

            let native = NativeInput {
                hovered: self.input.pointer_inside,
                hover_btn: self.input.hover_btn,
                pressed_btn: self.input.pressed_btn,
            };
            let mut frame_res = FrameResult {
                closed: false,
                start_drag: false,
                radius: self.input.pill_radius,
                has_primary: self.input.has_primary,
            };
            let mut full_output = self.ctx.run_ui(raw, |ui| {
                frame_res = draw_contents(ui, &snap, Some(shared), bridge, &mut self.st, now, Some(native));
            });

            self.input.pill_radius = frame_res.radius;
            self.input.has_primary = frame_res.has_primary;

            let primitives = self.ctx.tessellate(full_output.shapes, full_output.pixels_per_point);
            self.target.begin_frame(&self.dev, [0.0; 4]);
            self.painter.apply_textures(&self.dev, &mut full_output.textures_delta);
            self.painter.paint_primitives(&self.dev, self.target.size_px(), full_output.pixels_per_point, &primitives);

            let repaint_delay = full_output.viewport_output.get(&ViewportId::ROOT).map_or(Duration::MAX, |vo| vo.repaint_delay);
            let anim_active = repaint_delay <= Duration::from_millis(16);

            if !self.revealed {
                let _ = self.target.present(&self.dev, false);
                self.revealed = true;
                if reveal_on_first_frame {
                    let [x, y] = self.input.win_pos_px;
                    let [w, h] = self.win_size_px;
                    unsafe {
                        let _ = SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w as i32, h as i32, SWP_NOACTIVATE | SWP_SHOWWINDOW | SWP_FRAMECHANGED);
                    }
                }
            } else {
                // Present frame 0 immediately with 0 ms VSync wait; pace consecutive animation frames.
                let sync = self.prev_anim && anim_active && reveal_on_first_frame;
                if !self.target.present(&self.dev, sync) && sync {
                    self.prev_anim = false;
                    return Ok(Some((false, Duration::from_millis(16))));
                }
            }
            self.prev_anim = anim_active;

            Ok(Some((anim_active, repaint_delay)))
        }

        #[cfg(test)]
        pub(super) fn hwnd(&self) -> HWND {
            self.hwnd
        }

        #[cfg(test)]
        pub(super) fn take_clicked_btn(&mut self) -> Option<MiniBtn> {
            self.input.clicked_btn.take()
        }

        #[cfg(test)]
        pub(super) fn take_open_main(&mut self) -> bool {
            std::mem::take(&mut self.input.open_main)
        }

        #[cfg(test)]
        pub(super) fn has_pending_work(&self) -> bool {
            self.input.has_pending_work()
        }

        #[cfg(test)]
        pub(super) fn wait_for_wake_test(&self, wake_on_input: bool, timeout: Duration) {
            let evt = unsafe { sys_create_event(std::ptr::null(), 0, 0, std::ptr::null()) };
            let mb = Mailbox {
                input: Mutex::new(SharedInput {
                    cmds: VecDeque::new(),
                    theme: None,
                    bridge: None,
                    shared: None,
                }),
                wake_event: evt as isize,
            };
            wait_for_wake(&mb, &self.input, wake_on_input, Some(Instant::now() + timeout));
        }
    }

    fn run_thread(mb: Arc<Mailbox>) {
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        let epoch = Instant::now();
        let initial_theme = {
            let g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
            g.theme.unwrap_or_else(|| Theme::new(ColorScheme::baseline(true), true).with_reduced_motion(nikgob_md3e::system::reduced_motion()))
        };
        let mut win = match MiniWindow::new(initial_theme) {
            Ok(w) => w,
            Err(err) => {
                log::error!("mini DComp init failed: {err:?}");
                return;
            }
        };

        let mut bridge: Option<Arc<Bridge>> = None;
        let mut shared: Option<Arc<Shared>> = None;

        loop {
            drain_messages();
            let mut cmds = VecDeque::new();
            let mut next_theme = None;
            {
                let mut g = mb.input.lock().unwrap_or_else(|e| e.into_inner());
                if let Some(t) = g.theme {
                    next_theme = Some(t);
                }
                if let Some(b) = &g.bridge {
                    bridge = Some(b.clone());
                }
                if let Some(s) = &g.shared {
                    shared = Some(s.clone());
                }
                std::mem::swap(&mut cmds, &mut g.cmds);
            }
            if let Some(t) = next_theme {
                win.set_theme(t);
            }
            for cmd in cmds {
                match cmd {
                    Cmd::Toggle(screen) => {
                        if win.st.open {
                            win.close(true);
                        } else {
                            win.open(screen, true);
                        }
                        if let Some(b) = bridge.as_ref() {
                            b.wake();
                        }
                    }
                    Cmd::Open(screen) => {
                        if !win.st.open {
                            win.open(screen, false);
                        }
                    }
                    Cmd::SyncState => {}
                }
            }

            let (Some(b), Some(sh)) = (bridge.as_ref(), shared.as_ref()) else {
                win.input.reset_interaction();
                wait_for_wake(&mb, &win.input, false, None);
                continue;
            };
            if !win.st.open {
                win.input.reset_interaction();
                wait_for_wake(&mb, &win.input, false, None);
                continue;
            }

            let now = epoch.elapsed().as_secs_f64();
            match win.step(b, sh, now, true) {
                Ok(None) => {
                    win.input.reset_interaction();
                    wait_for_wake(&mb, &win.input, false, None);
                }
                Ok(Some((true, _))) => {
                    drain_messages();
                    if has_pending_cmd(&mb) {
                        continue;
                    }
                }
                Ok(Some((false, repaint_delay))) => {
                    let deadline = if repaint_delay == Duration::MAX {
                        None
                    } else {
                        Some(Instant::now() + repaint_delay.min(Duration::from_secs(60)))
                    };
                    wait_for_wake(&mb, &win.input, true, deadline);
                }
                Err(err) => {
                    log::warn!("mini render step failed: {err:?}");
                    wait_for_wake(&mb, &win.input, false, Some(Instant::now() + Duration::from_millis(120)));
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clockmanage_core::clock::MIN;
    use clockmanage_core::config::DayKind;
    use clockmanage_core::day::{PlanBlock, QueuedSegment};
    use clockmanage_core::{Config, DayState, view};

    #[test]
    fn mini_segment_button_matches_primary_action() {
        let mut cfg = Config::default();
        cfg.week[0] = DayKind::Full;
        cfg.profiles.full.plan = vec![PlanBlock::new("Math", 45), PlanBlock::new("History", 45)];
        let now = 1_790_589_600_000;
        let mut d = DayState::new(now, &cfg);
        d.start_day(now, &cfg).unwrap();
        d.tick(now + 45 * MIN, &cfg);
        let lunch = cfg.segment_type("Обед").map(|t| t.name.clone()).unwrap_or_else(|| "Lunch".into());
        let walk = cfg.segment_type("Прогулка").map(|t| t.name.clone()).unwrap_or_else(|| "Walk".into());

        d.start_segments(now + 46 * MIN, vec![QueuedSegment::of(&cfg, &lunch, None)]).unwrap();
        let v1 = view::build(&d, &cfg, now + 47 * MIN);
        assert_eq!(segment_done_btn(&v1.can, &v1.phase), (Icon::Play, tr("today_back_start").to_string()));

        d.start_segments(now + 48 * MIN, vec![QueuedSegment::of(&cfg, &walk, None)]).unwrap();
        let v2 = view::build(&d, &cfg, now + 49 * MIN);
        assert_eq!(segment_done_btn(&v2.can, &v2.phase), (Icon::Check, tr!("mini_done_with", p = v2.phase.title.to_lowercase())));
    }

    #[test]
    fn pill_hit_test_separates_body_from_shadow_margins() {
        // Center of pill hits.
        assert!(point_in_pill(pos2(SIZE.x * 0.5, SIZE.y * 0.5), 28.0));
        // Outer shadow margin is click-through.
        assert!(!point_in_pill(pos2(4.0, SIZE.y * 0.5), 28.0));
        assert!(!point_in_pill(pos2(SIZE.x * 0.5, 4.0), 28.0));
        // Exterior of the rounded corner is click-through.
        assert!(!point_in_pill(pos2(PAD + 2.0, PAD + 2.0), 28.0));
    }

    #[test]
    fn tiny_skia_pill_and_ring_render_smooth_alpha() {
        let pm = render_pill_pixmap(SIZE.x as u32, SIZE.y as u32, 28.0, Color32::from_rgb(35, 42, 35), Some(Color32::from_rgb(80, 95, 80)), Color32::BLACK, true, 1.0)
            .expect("pill pixmap");
        // Center pixel is fully opaque fill; outer edge has smooth translucent shadow pixels.
        let center = pm.pixel(SIZE.x as u32 / 2, SIZE.y as u32 / 2).expect("center");
        assert_eq!(center.alpha(), 255);
        let corner_bg = pm.pixel(0, 0).expect("corner");
        assert_eq!(corner_bg.alpha(), 0);
        // Shadow right below bottom of pill has translucent alpha (0 < a < 255).
        let below = pm.pixel(SIZE.x as u32 / 2, SIZE.y as u32 - PAD as u32 + 4).expect("shadow");
        assert!(below.alpha() > 0 && below.alpha() < 200);

        let ring = render_ring_pixmap(64, 0.35, Color32::from_rgb(50, 70, 50), Color32::from_rgb(120, 210, 120), 1.0).expect("ring pixmap");
        assert!(ring.pixels().iter().any(|p| p.alpha() > 0 && p.alpha() < 255), "ring must have smooth anti-aliased edge pixels");
    }

    #[test]
    fn pill_drag_starts_and_micro_close_hides_without_dragging() {
        use clockmanage_backend::UpdateStatus;
        use clockmanage_backend::app::Meta;
        use clockmanage_backend::mcp_server::McpStatus;
        use clockmanage_backend::phone_server::PhoneStatus;
        use clockmanage_core::config::{SchemeVariant, ThemeMode};
        use egui::{Event, Modifiers, PointerButton, RawInput};

        let ctx = egui::Context::default();
        let mut defs = egui::FontDefinitions::default();
        crate::prepare_fonts(&mut defs);
        ctx.set_fonts(defs);
        nikgob_md3e::icons::install(&ctx);
        nikgob_md3e::Theme::new(nikgob_md3e::ColorScheme::baseline(true), true).install(&ctx);

        let cfg = Config::default();
        let day = DayState::new(0, &cfg);
        let snap = Snapshot {
            view: view::build(&day, &cfg, 0),
            meta: Meta {
                admin: false,
                version: "test",
                mcp: McpStatus::default(),
                phone: PhoneStatus::default(),
                blocker_error: None,
                blocking_applied: false,
                store_error: None,
                unmanaged_browser: None,
                sound: false,
                overlay: false,
                break_access: false,
                break_access_parts: false,
                emergency_min: 10,
                lunch_min: 30,
                segments: vec![],
                seed: "#2E7D32".into(),
                theme_mode: ThemeMode::Dark,
                variant: SchemeVariant::TonalSpot,
                mini_contrast: false,
                data_dir: String::new(),
                tz_offset_min: 0,
                tz: None,
                lang: "ru",
                update: UpdateStatus::default(),
                meals: false,
                sport: false,
            },
        };
        let bridge = Arc::new(Bridge::default());
        let mut st = State { open: true, opened_at: Some(0.0), ..State::default() };

        let mut run = |t: f64, events: Vec<Event>| -> FrameResult {
            let mut res = FrameResult { closed: false, start_drag: false, radius: 28.0, has_primary: true };
            let raw = RawInput {
                screen_rect: Some(Rect::from_min_size(Pos2::ZERO, SIZE)),
                time: Some(t),
                events,
                ..Default::default()
            };
            let mut out = ctx.run_ui(raw, |ui| {
                res = draw_contents(ui, &snap, None, &bridge, &mut st, t, None);
            });
            out.textures_delta.clear();
            res
        };

        // Warm 2 frames so widget hit boxes exist.
        let _ = run(1.0, vec![]);
        let _ = run(1.1, vec![]);

        // 1. Press and drag on pill background -> must report start_drag = true, closed = false.
        let grab = pos2(200.0, SIZE.y * 0.5);
        let _ = run(1.2, vec![Event::PointerMoved(grab)]);
        let _ = run(1.25, vec![Event::PointerButton { pos: grab, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        let moved = pos2(215.0, SIZE.y * 0.5 + 8.0);
        let r_drag = run(1.3, vec![Event::PointerMoved(moved)]);
        assert!(r_drag.start_drag, "dragging pill body must start window drag");
        assert!(!r_drag.closed);
        let _ = run(1.35, vec![Event::PointerButton { pos: moved, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);

        // 2. Click top-right micro hide button -> must report closed = true, start_drag = false.
        let close_pt = pos2(SIZE.x - PAD - 20.0, PAD + 20.0);
        let _ = run(1.5, vec![Event::PointerMoved(close_pt)]);
        let _ = run(1.55, vec![Event::PointerButton { pos: close_pt, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
        let r_close = run(1.6, vec![Event::PointerButton { pos: close_pt, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
        assert!(r_close.closed, "clicking micro hide button must close mini timer");
        assert!(!r_close.start_drag);
    }

    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn native_dcomp_mini_window_styles_hit_test_and_direct_clicks() {
        use nikgob_md3e::{ColorScheme, Theme};
        use windows::Win32::Foundation::{LPARAM, RECT, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{
            GWL_EXSTYLE, GWL_STYLE, GetWindowLongW, GetWindowRect, HTCAPTION, HTCLIENT, HTTRANSPARENT, IsWindowVisible, SendMessageW, WM_LBUTTONDOWN, WM_LBUTTONUP,
            WM_NCHITTEST, WM_NCLBUTTONDBLCLK, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        };

        let theme = Theme::new(ColorScheme::baseline(true), true);
        let mut win = win::MiniWindow::new(theme).expect("MiniWindow::new");
        let hwnd = win.hwnd();
        assert!(!unsafe { IsWindowVisible(hwnd) }.as_bool());

        let style = unsafe { GetWindowLongW(hwnd, GWL_STYLE) } as u32;
        let ex = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32;
        assert_ne!(style & WS_POPUP.0, 0);
        let want_ex = WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOREDIRECTIONBITMAP.0;
        assert_eq!(ex & want_ex, want_ex);
        assert_eq!(ex & WS_EX_LAYERED.0, 0);
        assert_eq!(ex & WS_EX_NOACTIVATE.0, 0);

        let mut wr = RECT::default();
        unsafe { GetWindowRect(hwnd, &mut wr).expect("GetWindowRect") };
        let ppp = ((wr.right - wr.left) as f32 / SIZE.x).max(1.0);
        let pack = |x: i32, y: i32| LPARAM((((y as i16 as u16) as usize) << 16 | ((x as i16 as u16) as usize)) as isize);
        let screen_pt = |dp: Pos2| pack(wr.left + (dp.x * ppp).round() as i32, wr.top + (dp.y * ppp).round() as i32);
        let client_pt = |dp: Pos2| pack((dp.x * ppp).round() as i32, (dp.y * ppp).round() as i32);

        // Pill body -> native HTCAPTION drag; buttons -> HTCLIENT; outer shadow -> HTTRANSPARENT.
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(screen_pt(pos2(200.0, SIZE.y * 0.5)))).0 }, HTCAPTION as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(screen_pt(ring_center()))).0 }, HTCLIENT as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(screen_pt(close_center()))).0 }, HTCLIENT as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(screen_pt(open_center()))).0 }, HTCLIENT as isize);
        assert_eq!(unsafe { SendMessageW(hwnd, WM_NCHITTEST, Some(WPARAM(0)), Some(pack(wr.left + 2, wr.top + 2))).0 }, HTTRANSPARENT as isize);

        // Direct Win32 button click on Close fires without waiting for egui.
        let close_lp = client_pt(close_center());
        unsafe {
            let _ = SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(0)), Some(close_lp));
            let _ = SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(close_lp));
        }
        assert_eq!(win.take_clicked_btn(), Some(MiniBtn::Close));

        // Direct Win32 button click on Primary fires immediately.
        let primary_lp = client_pt(ring_center());
        unsafe {
            let _ = SendMessageW(hwnd, WM_LBUTTONDOWN, Some(WPARAM(0)), Some(primary_lp));
            let _ = SendMessageW(hwnd, WM_LBUTTONUP, Some(WPARAM(0)), Some(primary_lp));
        }
        assert_eq!(win.take_clicked_btn(), Some(MiniBtn::Primary));

        // Double-clicking the pill body sets open_main immediately.
        unsafe {
            let _ = SendMessageW(hwnd, WM_NCLBUTTONDBLCLK, Some(WPARAM(HTCAPTION as usize)), Some(screen_pt(pos2(200.0, SIZE.y * 0.5))));
        }
        assert!(win.take_open_main());
    }

    #[cfg(windows)]
    #[test]
    #[allow(unsafe_code)]
    fn hidden_mini_does_not_spin_on_display_or_dpi_change() {
        use std::time::{Duration, Instant};

        use nikgob_md3e::{ColorScheme, Theme};
        use windows::Win32::Foundation::{LPARAM, WPARAM};
        use windows::Win32::UI::WindowsAndMessaging::{SendMessageW, WM_DISPLAYCHANGE, WM_DPICHANGED};

        let theme = Theme::new(ColorScheme::baseline(true), true);
        let mut win = win::MiniWindow::new(theme).expect("MiniWindow::new");
        let hwnd = win.hwnd();

        unsafe {
            let _ = SendMessageW(hwnd, WM_DISPLAYCHANGE, Some(WPARAM(32)), Some(LPARAM(0)));
            let _ = SendMessageW(hwnd, WM_DPICHANGED, Some(WPARAM((96 << 16) | 96)), Some(LPARAM(0)));
        }
        assert!(win.has_pending_work());

        // When hidden (`wake_on_input = false`), display/DPI dirty flags must not cause an immediate wakeup spin.
        let t0 = Instant::now();
        win.wait_for_wake_test(false, Duration::from_millis(45));
        assert!(t0.elapsed() >= Duration::from_millis(25), "hidden mini wait returned immediately ({:?})", t0.elapsed());

        // When open (`wake_on_input = true`), display/DPI dirty flags still wake immediately.
        let t1 = Instant::now();
        win.wait_for_wake_test(true, Duration::from_millis(200));
        assert!(t1.elapsed() < Duration::from_millis(50), "visible mini wait should wake on display change ({:?})", t1.elapsed());

        // Closing clears dpi_dirty alongside other pending input flags.
        win.close(false);
        assert!(!win.has_pending_work());
    }
}
