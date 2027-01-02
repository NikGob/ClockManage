//! Cards above the desktop: "Break's over — start part 2", "Wake up", a closed block
//! asking for its line, and passive notices (a break started, "Nope"). On live Windows runs
//! these go through `passive` and `waiting` (dedicated Direct3D 11 + DirectComposition windows),
//! so this viewport is only opened on Linux or during `--shot` offscreen captures. Passive
//! notices hide by themselves.

use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, sport, Shared, Snapshot};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::emath::TSTransform;
use egui::{Align, Align2, Color32, Key, Layout, Order, Pos2, Rect, Sense, Ui, UiBuilder, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId, pos2, vec2};
use nikgob_md3e::components::paint::{self, Radii};
use nikgob_md3e::components::{Button, Size, Style, TextField};
use nikgob_md3e::tokens::Elevation;
use nikgob_md3e::{Icon, Spring, Theme, TypeRole, TypeStyle, lerp_color};
use serde_json::Value;

use crate::host::{Bridge, Card};
use crate::widgets::doodle::{self, Doodle, Moves};
use crate::widgets::mmss;

/// A press already down when the card appears must not land on its button. A new press
/// after that works at once: a 900 ms dead button is what "Перерыв" felt like.
/// How long a leaving card is still drawn (its exit).
pub(crate) const EXIT_SEC: f64 = 0.26;

#[derive(Default)]
pub(crate) struct State {
    pub(crate) serial: u64,
    /// The card being drawn: the backend's, or the last one while it leaves.
    pub(crate) card: Option<Card>,
    /// Its first frame on the screen (the motion and the arm delay count from there).
    pub(crate) shown_at: Option<f64>,
    /// At least one complete frame has been painted and queued for display.
    pub(crate) revealed: bool,
    pub(crate) left_at: Option<f64>,
    pub(crate) note: String,
    pub(crate) hide_at: Option<f64>,
    pub(crate) doodle: Option<Doodle>,
    /// The card's height last frame: a waiting card stands in the middle of the screen.
    pub(crate) height: f32,
    /// Keyboard focus went to the card's first control once armed.
    pub(crate) focused: bool,
    /// A press (or Enter) was already down when this card appeared. Clicks wait for it to lift.
    pub(crate) block_press: bool,
    /// The card last drawn was passive.
    pub(crate) was_passive: bool,
    /// Focus went to this waiting card once it was on the monitor.
    pub(crate) window_focused: bool,
    /// Target monitor bounds (physical px) for Windows overlay configuration on frame 1.
    pub(crate) target_px: Option<[i32; 4]>,
    /// Card serial this overlay was raised for directly in `draw()`.
    pub(crate) raised_for: u64,
}

impl State {
    pub(crate) fn reset(&mut self) {
        self.card = None;
        self.shown_at = None;
        self.revealed = false;
        self.left_at = None;
        self.note.clear();
        self.hide_at = None;
        self.doodle = None;
        self.height = 0.0;
        self.focused = false;
        self.block_press = false;
        self.window_focused = false;
        self.target_px = None;
        self.raised_for = 0;
    }

    pub(crate) fn apply_card(&mut self, card: Card, now: f64) {
        let same = self.left_at.is_none()
            && self.card.as_ref().is_some_and(|old| {
                old.passive == card.passive
                    && s_str(&old.card, "kind") == s_str(&card.card, "kind")
                    && !s_bool(&card.card, "preview")
                    && !s_bool(&old.card, "preview")
            });
        if same {
            // A reminder of the card already up: new words and a fresh auto-hide deadline,
            // not a new window or entrance.
            let next_hide = card.passive.then(|| now + auto_hide_sec(&card.card));
            if let Some(cur) = self.card.as_mut() {
                cur.card = card.card;
                cur.serial = card.serial;
            }
            self.serial = card.serial;
            if let Some(at) = next_hide {
                self.hide_at = Some(at);
            }
        } else {
            let was_passive = self.was_passive;
            // Already revealed on the monitor: keep showing and paint over it rather than
            // flashing hidden/shown between cards.
            let shown_at = self.shown_at.filter(|_| self.revealed).map(|_| now);
            let revealed = shown_at.is_some();
            let window_focused = self.window_focused && revealed && !card.passive;
            *self = Self { serial: card.serial, card: Some(card), was_passive, shown_at, revealed, window_focused, ..Self::default() };
        }
    }
}

pub struct Overlay {
    shared: Arc<Shared>,
    bridge: Arc<Bridge>,
    state: Arc<Mutex<State>>,
    /// On Windows one persistent viewport stays registered (hidden when idle) so a minimized
    /// or hidden main window never drops child viewport output.
    window: bool,
    passthrough: bool,
    /// Card serial the window was last raised for. Raising every frame enumerates every
    /// top-level window and stalls the click.
    raised_for: u64,
    target_px: Option<[i32; 4]>,
    target_scale: f32,
    target_serial: u64,
    last_rect: (Pos2, egui::Vec2),
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("cm-overlay")
}

pub(crate) fn s_str<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

pub(crate) fn s_bool(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

pub(crate) fn auto_hide_sec(c: &Value) -> f64 {
    c.get("auto_hide_ms").and_then(Value::as_f64).unwrap_or(5000.0) / 1000.0
}

pub(crate) fn is_stale(c: &Value, snap: &Snapshot) -> bool {
    let phase = &snap.view.phase;
    !s_bool(c, "preview")
        && match s_str(c, "kind") {
            "await" => phase.kind != "await",
            "wake" | "segment" => phase.kind != "segment",
            "prep" => !phase.prep,
            "gym" => !snap.meta.sport,
            _ => false,
        }
}

impl Overlay {
    pub fn new(shared: Arc<Shared>, bridge: Arc<Bridge>) -> Self {
        Self {
            shared,
            bridge,
            state: Arc::default(),
            window: false,
            passthrough: false,
            raised_for: 0,
            target_px: None,
            target_scale: 1.0,
            target_serial: 0,
            last_rect: (crate::app::PARKED, vec2(1280.0, 800.0)),
        }
    }

    #[allow(dead_code)]
    pub fn is_showing(&self) -> bool {
        self.state.lock().unwrap_or_else(|e| e.into_inner()).card.is_some()
    }

    /// True only when the card shown reads live timer state (`waiting_ms` on `"await"`).
    #[allow(dead_code)]
    pub fn needs_snapshot(&self) -> bool {
        self.state
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .card
            .as_ref()
            .is_some_and(|c| s_str(&c.card, "kind") == "await")
    }

    /// The card's window has been drawn and revealed.
    #[allow(dead_code)]
    pub fn on_screen(&self) -> bool {
        let st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        st.card.is_none() || st.revealed
    }

    /// Keeps the card's window up while there is a card (called on every pass of the main
    /// window). `screen`: the monitor the card covers, in points, when it is known.
    pub fn show(&mut self, ctx: &egui::Context, snap: &Snapshot, screen: Option<Rect>) {
        use std::sync::atomic::Ordering;
        // No native viewports: embedding would plant an empty window in the main one.
        if ctx.embed_viewports() {
            return;
        }
        let now = ctx.input(|i| i.time);
        let mut live = self.bridge.card();
        // Started from elsewhere (the tray, the mini timer, the phone): the card is stale.
        if let Some(card) = &live
            && is_stale(&card.card, snap)
        {
            self.bridge.close_card();
            live = None;
        }
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match live {
            Some(card) if card.serial != st.serial => {
                st.apply_card(card, now);
                ctx.request_repaint_of(id());
            }
            Some(_) => {}
            None => {
                if st.card.is_some() && st.left_at.is_none() {
                    st.left_at = Some(now);
                    ctx.request_repaint_of(id());
                }
            }
        }
        if let Some(at) = st.left_at {
            if now - at >= EXIT_SEC || st.shown_at.is_none() {
                st.reset();
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(EXIT_SEC - (now - at) + 0.01));
            }
        }
        let showing = st.card.is_some();
        self.bridge.overlay_visible.store(showing, Ordering::Relaxed);
        let shot = crate::shot::offscreen();
        // On Windows keep one persistent hidden viewport once ROOT runs (except offscreen shots).
        // Elsewhere open only while a card is shown so Wayland never sees an unmapped window.
        if !showing && (!cfg!(windows) || (!self.window && shot)) {
            drop(st);
            if cfg!(windows) && !shot {
                crate::winshape::configure_overlay(tr("overlay_clockmanage_alarm"), crate::winshape::OverlayMode::Hidden, None);
            }
            self.target_serial = 0;
            self.raised_for = 0;
            return;
        }
        self.window = true;
        let passive = st.card.as_ref().is_some_and(|c| c.passive);
        let serial = st.card.as_ref().map(|c| c.serial).unwrap_or(0);
        let revealed = st.revealed;
        if st.raised_for == serial && serial != 0 {
            self.raised_for = serial;
        }
        let need_first_frame = showing && !revealed;

        let (pos, size) = if shot {
            (crate::shot::OFFSCREEN + egui::vec2(4000.0, 0.0), egui::vec2(1280.0, 800.0))
        } else if cfg!(windows) {
            if showing {
                if self.target_px.is_none() || self.target_serial != serial {
                    if let Some((px, scale)) = crate::winshape::target_monitor_px() {
                        self.target_px = Some(px);
                        self.target_scale = scale;
                        self.target_serial = serial;
                    }
                }
                if let Some([x, y, w, h]) = self.target_px {
                    let s = self.target_scale.max(1.0);
                    self.last_rect = (pos2(x as f32 / s, y as f32 / s), vec2(w as f32 / s, h as f32 / s));
                }
            } else {
                self.target_serial = 0;
            }
            self.last_rect
        } else {
            if let Some(r) = monitor_rect(ctx, screen) {
                self.last_rect = (r.min, r.size());
            }
            self.last_rect
        };

        let title = tr("overlay_clockmanage_alarm");
        if cfg!(windows) && !shot {
            st.target_px = self.target_px;
            let mode = if !showing {
                crate::winshape::OverlayMode::Hidden
            } else if passive {
                crate::winshape::OverlayMode::Passive
            } else {
                crate::winshape::OverlayMode::Waiting
            };
            crate::winshape::configure_overlay(title, mode, self.target_px);
        }

        // Never use winit MousePassthrough(true) on Windows (WS_EX_LAYERED hides WGL output).
        if !cfg!(windows) {
            let pass = showing && passive;
            if pass != self.passthrough {
                ctx.send_viewport_cmd_to(id(), ViewportCommand::MousePassthrough(pass));
                self.passthrough = pass;
            }
        }
        let visible = if cfg!(windows) { showing && (revealed || shot) } else { showing };
        if visible && !passive && !shot && !st.window_focused {
            st.window_focused = true;
            ctx.send_viewport_cmd_to(id(), ViewportCommand::Focus);
        }
        drop(st);

        // Fields that recreate a window stay fixed. Changing transparent / active / taskbar
        // between a break notice and a waiting card was opening a new empty window each time.
        let builder = ViewportBuilder::default()
            .with_title(title)
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_active(false)
            .with_visible(visible)
            .with_position(pos)
            .with_inner_size(size);
        let (shared, bridge, state) = (self.shared.clone(), self.bridge.clone(), self.state.clone());
        ctx.show_viewport_deferred(id(), builder, move |ui, class| {
            if class == ViewportClass::EmbeddedWindow {
                return;
            }
            draw(ui, &shared, &bridge, &state);
        });
        if cfg!(windows) && !shot {
            if visible && self.raised_for != serial {
                let mode = if passive { crate::winshape::OverlayMode::Passive } else { crate::winshape::OverlayMode::Waiting };
                crate::winshape::place_and_raise(title, mode, self.target_px, !passive);
                self.raised_for = serial;
            } else if !showing {
                self.raised_for = 0;
            }
        }
        if need_first_frame {
            ctx.request_repaint_of(id());
        }
    }
}

/// The monitor the card covers, in points. The main window's monitor when it can name one;
/// otherwise the primary, scaled out of pixels. Never a fullscreen fallback: that was a black
/// window over the whole screen when the monitor could not be named.
#[cfg_attr(windows, allow(dead_code))]
fn monitor_rect(ctx: &egui::Context, screen: Option<Rect>) -> Option<Rect> {
    if let Some(s) = screen.filter(|r| r.width() > 100.0 && r.height() > 100.0) {
        return Some(s);
    }
    ctx.input(|i| i.viewport().monitor_size).map(|sz| Rect::from_min_size(Pos2::ZERO, sz))
}


#[derive(Clone, Copy, PartialEq)]
pub(crate) enum Act {
    Hide,
    Start,
    Extend,
    EndSegment,
    LayDown,
    Seg(usize),
    Note,
    Skip,
    /// Sport's reminder: on the way, remind again later, or not today.
    Gym(sport::Act),
}

/// A spring's way from 0 to 1 (with its overshoot) `t` seconds after it set off.
fn spring_k(spring: Spring, t: f64) -> f32 {
    if t <= 0.0 {
        return 0.0;
    }
    1.0 - spring.solve(1.0, 0.0, t as f32).0
}

/// The web's `rise-in` for the card's `i`-th part: down by `dy` and how opaque.
fn rise(t: f64, i: usize, spring: Spring, reduced: bool) -> (f32, f32) {
    if reduced {
        return (0.0, 1.0);
    }
    let k = spring_k(spring, t - 0.04 - 0.045 * i as f64);
    (14.0 * (1.0 - k), k.clamp(0.0, 1.0))
}

fn draw(ui: &mut Ui, shared: &Arc<Shared>, bridge: &Bridge, state: &Mutex<State>) {
    let ctx = ui.ctx().clone();
    crate::shot::catch(&ctx, id());
    if ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    }
    let mut guard = state.lock().unwrap_or_else(|e| e.into_inner());
    let st = &mut *guard;
    let Some(card) = st.card.clone() else {
        return;
    };
    let c = &card.card;
    let kind = s_str(c, "kind");
    let passive = card.passive;
    st.was_passive = passive;
    let preview = s_bool(c, "preview");
    let theme = Theme::get(&ctx);
    let reduced = theme.reduced_motion;
    let now = ctx.input(|i| i.time);

    // Ensure the HWND is subclassed/styled before its first visible frame even if it was just created.
    if cfg!(windows) && !st.revealed && !crate::shot::offscreen() {
        let mode = if passive { crate::winshape::OverlayMode::Passive } else { crate::winshape::OverlayMode::Waiting };
        crate::winshape::configure_overlay(tr("overlay_clockmanage_alarm"), mode, st.target_px);
    }

    let (t, armed) = ensure_card_started(st, &ctx, &card, now);
    if st.left_at.is_none() && bridge.snapshot().is_some_and(|sn| is_stale(c, &sn)) {
        st.left_at = Some(now);
        bridge.close_card();
    }
    if let Some(at) = st.hide_at.filter(|_| st.left_at.is_none()) {
        if now >= at {
            st.left_at = Some(now);
            bridge.close_card();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.02)));
        }
    }
    // 0 → 1 while it leaves.
    let out = st.left_at.map(|a| ((now - a) / EXIT_SEC).clamp(0.0, 1.0) as f32);
    let leaving = out.is_some();
    if out.is_some_and(|q| q >= 1.0) {
        if cfg!(windows) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(false));
            ctx.request_repaint_of(egui::ViewportId::ROOT);
        }
        st.reset();
        bridge.overlay_visible.store(false, std::sync::atomic::Ordering::Relaxed);
        bridge.wake();
        return;
    }
    let full = ui.max_rect();

    let mut act = None;
    if passive && kind == "nope" {
        let layer = egui::LayerId::new(Order::Foreground, egui::Id::new("cm-overlay-card"));
        if needs_anim_repaint(t, reduced, leaving, true, kind) {
            ctx.request_repaint();
        }
        // The web's bubble: it grows from scale .4 with a slight tilt and fades in.
        let (scale, dy, alpha, angle) = if reduced {
            (1.0, 0.0, 1.0, 0.0)
        } else if let Some(q) = out {
            let q = doodle::emph_accel(q);
            (1.0 - 0.3 * q, 20.0 * q, 1.0 - q, 0.0)
        } else {
            let p = bubble_spring(t);
            (0.4 + 0.6 * p, 0.0, p.clamp(0.0, 1.0), -8.0_f32.to_radians() * (1.0 - p))
        };
        transform_layer(&ctx, layer, full.center(), scale, dy);
        let lay = passive_layout(ui.painter(), c, kind, preview);
        egui::Area::new(layer.id).order(Order::Foreground).fixed_pos(full.min).interactable(false).fade_in(false).constrain(false).show(&ctx, |ui| {
            ui.multiply_opacity(alpha);
            bubble(ui, full, &lay, st, t, reduced, angle);
        });
    } else if passive {
        let layer = egui::LayerId::new(Order::Foreground, egui::Id::new("cm-overlay-card"));
        if needs_anim_repaint(t, reduced, leaving, true, kind) {
            ctx.request_repaint();
        }
        // A break: an elevated card that drops in from the top edge.
        let lay = passive_layout(ui.painter(), c, kind, preview);
        let slow = theme.motion.slow_spatial;
        let h = lay.size.y;
        let (dy, alpha) = if reduced {
            (0.0, 1.0)
        } else {
            match out {
                Some(q) => {
                    let q = doodle::emph_accel(q);
                    (-0.6 * h * q, 1.0 - q)
                }
                None => {
                    let k = spring_k(slow, t);
                    (-(1.2 * h + MARGIN) * (1.0 - k), k.clamp(0.0, 1.0))
                }
            }
        };
        transform_layer(&ctx, layer, full.center(), 1.0, dy);
        egui::Area::new(layer.id).order(Order::Foreground).fixed_pos(full.min).interactable(false).fade_in(false).constrain(false).show(&ctx, |ui| {
            ui.multiply_opacity(alpha);
            top_card(ui, full, &lay, st, t, reduced);
        });
    } else {
        act = draw_waiting_content(ui, st, &card, bridge, now, t, armed, out);
    }

    if !st.revealed && !ctx.will_discard() {
        st.revealed = true;
        if cfg!(windows) {
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            if !crate::shot::offscreen() {
                let mode = if passive {
                    crate::winshape::OverlayMode::Passive
                } else {
                    st.window_focused = true;
                    ctx.send_viewport_cmd(ViewportCommand::Focus);
                    crate::winshape::OverlayMode::Waiting
                };
                crate::winshape::place_and_raise(tr("overlay_clockmanage_alarm"), mode, st.target_px, !passive);
                st.raised_for = card.serial;
            }
        }
        ctx.request_repaint_of(egui::ViewportId::ROOT);
    }

    let Some(a) = act else { return };
    if !preview {
        run(a, c, st.note.trim().to_owned(), shared);
    }
    st.left_at = Some(now);
    bridge.close_card();
    ctx.request_repaint();
}

/// Initializes per-card timing, doodle art and press-arming guard on the first frame.
pub(crate) fn ensure_card_started(st: &mut State, ctx: &egui::Context, card: &Card, now: f64) -> (f64, bool) {
    let c = &card.card;
    let kind = s_str(c, "kind");
    let passive = card.passive;
    let first = st.shown_at.is_none();
    let shown_at = *st.shown_at.get_or_insert(now);
    if st.doodle.is_none() {
        let extra = match kind {
            "await" => 3600.0,
            "break" => 1800.0,
            _ => 1200.0,
        };
        let pick = card.serial.wrapping_mul(2_654_435_761) ^ (now * 1000.0) as u64;
        st.doodle = Some(Doodle::new(kind, pick, now + 0.04, extra, kind != "nope").moves(Moves::for_card(kind)));
        st.hide_at = passive.then(|| now + auto_hide_sec(c));
    }
    let t = now - shown_at;
    let held = ctx.input(|i| i.pointer.any_down() || i.key_down(Key::Enter));
    if first {
        st.block_press = held;
    }
    if st.block_press && !held {
        st.block_press = false;
    }
    (t, !st.block_press)
}

/// Renders the full-monitor translucent scrim and centered waiting card (`await`, `wake`,
/// `segment`, `prep`, `ask`, `day`, closed-block note) and returns any triggered action.
#[allow(clippy::too_many_arguments)]
pub(crate) fn draw_waiting_content(
    ui: &mut Ui,
    st: &mut State,
    card: &Card,
    bridge: &Bridge,
    now: f64,
    t: f64,
    armed: bool,
    out: Option<f32>,
) -> Option<Act> {
    let ctx = ui.ctx().clone();
    let c = &card.card;
    let kind = s_str(c, "kind");
    let preview = s_bool(c, "preview");
    let theme = Theme::get(&ctx);
    let (s, reduced) = (theme.scheme, theme.reduced_motion);
    let full = ui.max_rect();

    // Full-screen translucent scrim for waiting cards, fading in/out over 200 ms (and pulsing on wake).
    let scrim = waiting_scrim(&s, kind, t, st.left_at, now, reduced);
    if scrim.a() > 0 {
        ui.painter().rect_filled(full, 0.0, scrim);
    }
    let leaving = out.is_some();
    if needs_anim_repaint(t, reduced, leaving, false, kind) {
        ctx.request_repaint();
    }

    // A waiting card: covers the full monitor, centered without clipping.
    let (scale, dy, alpha) = match out {
        Some(q) => {
            let q = doodle::emph_accel(q);
            (1.0 - 0.04 * q, -16.0 * q, 1.0 - q)
        }
        None if reduced => (1.0, 0.0, 1.0),
        None => {
            let k = spring_k(theme.motion.fast_spatial, t);
            (0.9 + 0.1 * k, 32.0 * (1.0 - k), doodle::ease((t / 0.16).clamp(0.0, 1.0) as f32))
        }
    };
    let layer = egui::LayerId::new(Order::Foreground, egui::Id::new("cm-overlay-card"));
    transform_layer(&ctx, layer, full.center(), scale, dy);
    let w = (full.width() - 64.0).min(720.0);
    let prev_height = st.height;
    let top = full.center().y - prev_height / 2.0;
    let area = egui::Area::new(layer.id)
        .order(Order::Foreground)
        .fixed_pos(pos2(full.center().x - w / 2.0, top))
        .interactable(!leaving)
        .fade_in(false)
        .constrain(false)
        .show(&ctx, |ui| {
            ui.set_width(w);
            ui.multiply_opacity(alpha);
            ui.with_layout(Layout::top_down(Align::Center), |ui| waiting_card(ui, c, kind, st, bridge, t, armed, reduced, preview, prev_height > 0.0)).inner
        });
    st.height = area.response.rect.height();
    if prev_height == 0.0 && st.height > 0.0 {
        ctx.request_discard("center waiting card");
    }
    let mut act = area.inner;
    // Escape only hides the card: the line still waits on the "Today" screen.
    if kind != "wake" && !leaving && ctx.input(|i| i.key_pressed(Key::Escape)) {
        act = Some(Act::Hide);
    }
    act
}

/// Translucent full-screen scrim for waiting cards (`90%` `surface` fading in/out over 200 ms;
/// `wake` pulses to `92%` `error_container`), matching `ui/css/overlay.css`.
pub(crate) fn waiting_scrim(s: &nikgob_md3e::ColorScheme, kind: &str, t: f64, left_at: Option<f64>, now: f64, reduced: bool) -> Color32 {
    let fade_in = if reduced { 1.0 } else { doodle::ease((t / 0.2).clamp(0.0, 1.0) as f32) };
    let fade_out = left_at.map_or(1.0, |a| 1.0 - doodle::ease(((now - a) / 0.2).clamp(0.0, 1.0) as f32));
    let mut scrim = s.surface.gamma_multiply(0.9);
    if kind == "wake" && !reduced {
        let q = ((t % 1.1) / 1.1) as f32;
        let k = 0.5 - 0.5 * (q * std::f32::consts::TAU).cos();
        scrim = lerp_color(scrim, s.error_container.gamma_multiply(0.92), k);
    }
    scrim.gamma_multiply(fade_in * fade_out)
}

/// The card's entrance still moves at `t`.
fn fade_needed(t: f64, reduced: bool) -> bool {
    !reduced && t < 1.2
}

/// Whether the overlay needs another monitor-VSync animation frame.
pub(crate) fn needs_anim_repaint(t: f64, reduced: bool, leaving: bool, passive: bool, kind: &str) -> bool {
    fade_needed(t, reduced) || leaving || (!passive && kind == "wake" && !reduced)
}

/// Moves and scales the card's layer around `center` (egui layers scale, they don't turn).
fn transform_layer(ctx: &egui::Context, layer: egui::LayerId, center: Pos2, scale: f32, dy: f32) {
    let t = TSTransform::new(center.to_vec2() * (1.0 - scale) + vec2(0.0, dy), scale);
    ctx.set_transform_layer(layer, t);
}

/// The waiting card's parts, top to bottom: the doodle, the title, the text, the wait, the
/// note, the line field, the buttons, the preview line. Returns what was pressed.
#[allow(clippy::too_many_arguments)]
fn waiting_card(ui: &mut Ui, c: &Value, kind: &str, st: &mut State, bridge: &Bridge, t: f64, armed: bool, reduced: bool, preview: bool, can_focus: bool) -> Option<Act> {
    let s = Theme::get(ui.ctx()).scheme;
    let fast = Theme::get(ui.ctx()).motion.fast_spatial;
    ui.spacing_mut().item_spacing.y = 12.0;
    let w = ui.available_width();
    let mut i = 0;
    let mut next = || {
        let k = rise(t, i, fast, reduced);
        i += 1;
        k
    };
    let mut act = None;

    // The art, then the title (the nap alarm's shakes).
    let k = next();
    part(ui, k, |ui| {
        if let Some(d) = st.doodle.as_mut() {
            let resp = d.show(ui, 260.0);
            let _ = resp;
        }
        ui.add_space(4.0);
    });
    let title = s_str(c, "title");
    let k = next();
    part(ui, k, |ui| {
        let style = TypeRole::DisplayLarge.style();
        if kind == "wake" && !reduced {
            // Shakes: a short wobble every 1.1 s.
            let galley = ui.painter().layout(title.to_owned(), style.font_id(), s.on_surface, w);
            let (rect, _) = ui.allocate_exact_size(vec2(w, galley.size().y.max(style.line_height)), Sense::hover());
            let q = ((t % 1.1) / 1.1) as f32;
            let deg = match q {
                q if q < 0.1 => -3.0 * q / 0.1,
                q if q < 0.2 => -3.0 + 6.0 * (q - 0.1) / 0.1,
                q if q < 0.3 => 3.0 * (1.0 - (q - 0.2) / 0.1),
                _ => 0.0,
            };
            let pos = rect.center() - galley.size() / 2.0;
            let shape = egui::epaint::TextShape::new(pos, galley, s.on_surface).with_angle_and_anchor(deg.to_radians(), Align2::CENTER_CENTER);
            ui.painter().add(shape);
        } else {
            ui.add(egui::Label::new(style.rich_para(title, s.on_surface)).wrap());
        }
    });
    let text = s_str(c, "text");
    if !text.is_empty() {
        let k = next();
        part(ui, k, |ui| {
            ui.add(egui::Label::new(TypeRole::TitleLarge.style().rich_para(text, s.on_surface_variant)).wrap());
        });
    }
    if kind == "await" {
        let ms = bridge.snapshot().filter(|sn| sn.view.phase.kind == "await").map(|sn| sn.view.phase.waiting_ms).unwrap_or(0);
        let line = if ms > 5000 { tr!("overlay_waiting_this_doesnt_count_as_study", ms = mmss(ms)) } else { tr("overlay_the_lock_stays_on_until_you").to_string() };
        let k = next();
        part(ui, k, |ui| {
            ui.add(egui::Label::new(TypeRole::LabelLarge.emphasized().rich_para(line, s.error)).wrap());
        });
        ui.ctx().request_repaint_after(std::time::Duration::from_millis(500));
    }
    let note = s_str(c, "note");
    if !note.is_empty() {
        let k = next();
        part(ui, k, |ui| {
            ui.add_space(8.0);
            egui::Frame::new()
                .fill(s.secondary_container)
                .corner_radius(16)
                .inner_margin(egui::Margin::symmetric(20, 12))
                .show(ui, |ui| {
                    ui.set_max_width(520.0_f32.min(w) - 40.0);
                    ui.add(egui::Label::new(TypeRole::BodyLarge.style().rich_para(note, s.on_secondary_container)).wrap());
                });
        });
    }
    let first_focus = armed && can_focus && !st.focused;
    if s_bool(c, "ask_note") {
        let k = next();
        part(ui, k, |ui| {
            let out = TextField::new(&mut st.note, tr("overlay_what_was_boring_what_distracted_you"))
                .outlined()
                .width(520.0_f32.min(w))
                .request_focus(first_focus)
                .id_salt("cm-overlay-note")
                .show(ui);
            if out.submitted && armed {
                act = Some(Act::Note);
            }
        });
    }
    let actions = actions(c, kind);
    if !actions.is_empty() {
        let k = next();
        part(ui, k, |ui| {
            ui.add_space(8.0);
            // The first control takes the keyboard once armed (the web's): the line field,
            // else "Start" ("I'm going"), else "Hide"; the nap alarm gives Enter nothing to press.
            let focus = if s_bool(c, "ask_note") {
                None
            } else {
                actions.iter().position(|a| matches!(a.0, Act::Start | Act::Gym(sport::Act::Going))).or_else(|| actions.iter().position(|a| a.0 == Act::Hide))
            };
            if let Some(a) = button_rows(ui, &actions, w, first_focus.then_some(focus).flatten()) {
                if armed {
                    act = Some(a);
                }
            }
        });
    }
    if first_focus {
        st.focused = true;
    }
    if preview {
        let k = next();
        part(ui, k, |ui| {
            ui.label(TypeRole::LabelMedium.emphasized().rich(tr("overlay_preview_this_is_how_the_alert"), s.on_surface_variant));
        });
    }
    act
}

/// One part of a card, risen by `k.0` and as opaque as `k.1`: drawn where it will stand, in
/// the same column, with the room it takes kept in the column.
fn part<R>(ui: &mut Ui, k: (f32, f32), add: impl FnOnce(&mut Ui) -> R) -> R {
    let (dy, alpha) = k;
    let avail = ui.available_rect_before_wrap();
    let rect = Rect::from_min_size(avail.min + vec2(0.0, dy), vec2(avail.width(), avail.height().max(1.0)));
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect).layout(*ui.layout()));
    child.spacing_mut().item_spacing.y = 0.0;
    child.multiply_opacity(alpha);
    let r = add(&mut child);
    let h = child.min_rect().height();
    ui.allocate_exact_size(vec2(avail.width(), h), Sense::hover());
    r
}

/// The buttons in centred rows (wrapping when they don't fit). Returns the one pressed;
/// `focus`: the index that takes the keyboard now.
fn button_rows(ui: &mut Ui, actions: &[Action], w: f32, focus: Option<usize>) -> Option<Act> {
    let buttons: Vec<Button> = actions.iter().enumerate().map(|(i, a)| button(a, i)).collect();
    let widths: Vec<f32> = buttons.iter().map(|b| b.natural_width(ui)).collect();
    let heights: Vec<f32> = actions.iter().map(|a| if a.4 { 72.0 } else { 56.0 }).collect();
    let gap = 12.0;
    // Greedy rows.
    let mut rows: Vec<Vec<usize>> = vec![vec![]];
    let mut row_w = 0.0;
    for (i, bw) in widths.iter().enumerate() {
        let cur = rows.last_mut().expect("a row");
        if !cur.is_empty() && row_w + gap + bw > w {
            rows.push(vec![i]);
            row_w = *bw;
        } else {
            row_w += if cur.is_empty() { *bw } else { gap + bw };
            cur.push(i);
        }
    }
    let top = ui.cursor().min.y;
    let center = ui.available_rect_before_wrap().center().x;
    let mut y = top;
    let mut pressed = None;
    let mut buttons: Vec<Option<Button>> = buttons.into_iter().map(Some).collect();
    for row in &rows {
        let rw: f32 = row.iter().map(|&i| widths[i]).sum::<f32>() + gap * (row.len().saturating_sub(1)) as f32;
        let rh = row.iter().map(|&i| heights[i]).fold(0.0, f32::max);
        let mut x = center - rw / 2.0;
        for &i in row {
            let rect = Rect::from_min_size(pos2(x, y + (rh - heights[i]) / 2.0), vec2(widths[i], heights[i]));
            if let Some(b) = buttons[i].take() {
                let resp = ui.place(rect, b);
                if focus == Some(i) {
                    resp.request_focus();
                }
                if resp.clicked() {
                    pressed = Some(actions[i].0);
                }
            }
            x += widths[i] + gap;
        }
        y += rh + gap;
    }
    let total = (y - gap - top).max(0.0);
    ui.allocate_exact_size(vec2(ui.available_width(), total), Sense::hover());
    // `put` moved the cursor; the column goes on under the rows.
    pressed
}

/// The room around a passive card in its window: its shadow, and the spring that grows
/// a little past the card.
const MARGIN: f32 = 40.0;

/// Room around a passive card for its shadow, and for the spring that grows past the card.
fn passive_pad() -> f32 {
    MARGIN
}

/// The web's `--spring-fast` sampled across the 620 ms the "Nope" bubble takes to pop in.
/// Values past 1 are the spring's overshoot.
fn bubble_spring(t: f64) -> f32 {
    const SAMPLE: [f32; 37] = [
        0.0, 0.033, 0.118, 0.235, 0.367, 0.503, 0.631, 0.748, 0.847, 0.929, 0.992, 1.038, 1.069, 1.087, 1.094, 1.094, 1.087, 1.077, 1.065, 1.052, 1.04, 1.028, 1.018, 1.01, 1.003, 0.998, 0.994, 0.992, 0.991, 0.991, 0.991, 0.992, 0.993, 0.995, 0.996, 0.997, 1.0,
    ];
    let u = (t / 0.620).clamp(0.0, 1.0) as f32;
    let x = u * (SAMPLE.len() - 1) as f32;
    let i = (x.floor() as usize).min(SAMPLE.len() - 2);
    SAMPLE[i] + (SAMPLE[i + 1] - SAMPLE[i]) * (x - i as f32)
}

/// Where `p` goes when the card turns by `angle` around `c`.
fn turned(p: Pos2, c: Pos2, angle: f32) -> Pos2 {
    if angle.abs() < 0.0005 {
        return p;
    }
    let (s, co) = angle.sin_cos();
    pos2(c.x + (p.x - c.x) * co - (p.y - c.y) * s, c.y + (p.x - c.x) * s + (p.y - c.y) * co)
}

/// A passive card laid out: its texts (placeholder colour: the alpha comes when painted),
/// its size, and for a break's card the height of its first row.
struct Passive {
    title: Arc<egui::Galley>,
    sub: Option<Arc<egui::Galley>>,
    prev: Option<Arc<egui::Galley>>,
    size: egui::Vec2,
    row1: f32,
}

/// The art's side on a break's card and in "Nope"'s bubble.
const TOP_ART: f32 = 112.0;
const BUBBLE_ART: f32 = 200.0;

fn passive_layout(painter: &egui::Painter, c: &Value, kind: &str, preview: bool) -> Passive {
    let nope = kind == "nope";
    let max_text = if nope { 480.0 } else { 640.0 - 16.0 - TOP_ART - 20.0 - 32.0 };
    let lay = |text: &str, style: TypeStyle| {
        let mut job = egui::text::LayoutJob::simple(text.to_owned(), style.font_id(), Color32::PLACEHOLDER, max_text);
        if nope {
            job.halign = Align::Center;
        }
        if let Some(sec) = job.sections.first_mut() {
            sec.format.line_height = Some(style.line_height);
            sec.format.extra_letter_spacing = style.tracking;
        }
        painter.layout_job(job)
    };
    let text = s_str(c, "text");
    let (title, sub) = if nope {
        (lay(s_str(c, "title"), TypeRole::DisplayMedium.style()), (!text.is_empty()).then(|| lay(text, TypeStyle::new(18.0, 24.0, 400, 0.0))))
    } else {
        (lay(s_str(c, "title"), TypeRole::HeadlineLarge.style()), (!text.is_empty()).then(|| lay(text, TypeRole::BodyLarge.style())))
    };
    let prev = preview.then(|| lay(tr("overlay_preview_this_is_how_the_alert"), TypeRole::LabelMedium.emphasized()));
    let widest = [Some(&title), sub.as_ref(), prev.as_ref()].into_iter().flatten().map(|g| g.size().x).fold(0.0, f32::max);
    if nope {
        // The web's bubble: 24 / 40 / 28 padding, 4 between the parts, 8 more over the
        // preview line.
        let h = 24.0
            + BUBBLE_ART
            + 4.0
            + title.size().y
            + sub.as_ref().map_or(0.0, |g| 4.0 + g.size().y)
            + prev.as_ref().map_or(0.0, |g| 12.0 + g.size().y)
            + 28.0;
        return Passive { size: vec2(widest.max(BUBBLE_ART) + 80.0, h), row1: 0.0, title, sub, prev };
    }
    // The web's grid: the art over two rows, the title at the bottom of the first, the text
    // at the top of the second; 16 / 32 / 16 padding.
    let row1 = title.size().y.max(TOP_ART / 2.0 - 2.0);
    let below = sub.as_ref().map_or(0.0, |g| g.size().y) + prev.as_ref().map_or(0.0, |g| g.size().y + 4.0);
    let row2 = below.max(TOP_ART / 2.0 - 2.0);
    Passive { size: vec2(16.0 + TOP_ART + 20.0 + widest + 32.0, 32.0 + row1 + 4.0 + row2), row1, title, sub, prev }
}

/// A break's card at the top of its window: the doodle on the left over two rows, the title
/// above the middle, the text under it.
fn top_card(ui: &mut Ui, full: Rect, lay: &Passive, st: &mut State, t: f64, reduced: bool) {
    let theme = Theme::get(ui.ctx());
    let (s, fast) = (theme.scheme, theme.motion.fast_spatial);
    let rect = Rect::from_min_size(pos2(full.center().x - lay.size.x / 2.0, full.top() + passive_pad()), lay.size);
    let radii = Radii::all(28.0);
    paint::shadow(ui.painter(), rect, radii, Elevation::Level3);
    paint::container(ui.painter(), rect, radii, s.surface_container_high, egui::Stroke::NONE);
    let rise_k = |i: usize| rise(t, i, fast, reduced);
    let mid = rect.top() + 16.0 + lay.row1 + 2.0;
    let x = rect.left() + 16.0 + TOP_ART + 20.0;
    if let Some(d) = st.doodle.as_mut() {
        let (dy, a) = rise_k(0);
        let r = Rect::from_min_size(pos2(rect.left() + 16.0, rect.center().y - TOP_ART / 2.0 + dy), egui::Vec2::splat(TOP_ART));
        let resp = ui.interact(r, egui::Id::new("cm-overlay-art"), Sense::hover());
        d.paint(ui, r, a, &resp);
    }
    let (dy, a) = rise_k(1);
    ui.painter().galley(pos2(x, mid - 2.0 - lay.title.size().y + dy), lay.title.clone(), s.on_surface.gamma_multiply(a));
    let mut y = mid + 2.0;
    if let Some(g) = &lay.sub {
        let (dy, a) = rise_k(2);
        ui.painter().galley(pos2(x, y + dy), g.clone(), s.on_surface_variant.gamma_multiply(a));
        y += g.size().y + 4.0;
    }
    if let Some(g) = &lay.prev {
        let (dy, a) = rise_k(3);
        ui.painter().galley(pos2(x, y + dy), g.clone(), s.on_surface_variant.gamma_multiply(a));
    }
}

/// "Nope": the doodle, a big title and the text in a round bubble in the middle.
fn bubble(ui: &mut Ui, full: Rect, lay: &Passive, st: &mut State, t: f64, reduced: bool, angle: f32) {
    let theme = Theme::get(ui.ctx());
    let (s, fast) = (theme.scheme, theme.motion.fast_spatial);
    let rect = Rect::from_center_size(full.center(), lay.size);
    let radii = Radii::all(48.0);
    let fill = s.surface_container_high.gamma_multiply(0.94);
    let center = rect.center();
    if angle.abs() < 0.0005 {
        paint::shadow(ui.painter(), rect, radii, Elevation::Level4);
        paint::container(ui.painter(), rect, radii, fill, egui::Stroke::NONE);
    } else {
        let mut shade = egui::epaint::RectShape::filled(rect.expand(4.0), egui::CornerRadius::same(52), Color32::from_black_alpha(36));
        shade.blur_width = 18.0;
        shade.angle = angle;
        ui.painter().add(shade);
        let mut body = egui::epaint::RectShape::filled(rect, egui::CornerRadius::same(48), fill);
        body.angle = angle;
        ui.painter().add(body);
    }
    let rise_k = |i: usize| rise(t, i, fast, reduced);
    let cx = rect.center().x;
    let mut y = rect.top() + 24.0;
    if let Some(d) = st.doodle.as_mut() {
        let (dy, a) = rise_k(0);
        let r = Rect::from_min_size(pos2(cx - BUBBLE_ART / 2.0, y + dy), egui::Vec2::splat(BUBBLE_ART));
        let resp = ui.interact(r, egui::Id::new("cm-overlay-art"), Sense::hover());
        d.turn(angle, center);
        d.paint(ui, r, a, &resp);
    }
    y += BUBBLE_ART + 4.0;
    let parts = [Some((&lay.title, 0.0, s.on_surface)), lay.sub.as_ref().map(|g| (g, 4.0, s.on_surface_variant)), lay.prev.as_ref().map(|g| (g, 12.0, s.on_surface_variant))];
    for (i, (g, gap, color)) in parts.into_iter().flatten().enumerate() {
        let (dy, a) = rise_k(i + 1);
        y += gap;
        let at = pos2(cx, y + dy);
        let color = color.gamma_multiply(a);
        if angle.abs() < 0.0005 {
            // Centred lines: the galley stands around its x.
            ui.painter().galley(at, g.clone(), color);
        } else {
            ui.painter().add(egui::epaint::TextShape::new(turned(at, center, angle), g.clone(), color).with_angle(angle));
        }
        y += g.size().y;
    }
}

/// What a press does (off the UI thread).
pub(crate) fn run(a: Act, c: &Value, note: String, shared: &Arc<Shared>) {
    let sh = shared.clone();
    let block = c.get("block").and_then(Value::as_u64).map(|b| b as usize);
    let seg = |i: usize| c.get("types").and_then(Value::as_array).and_then(|t| t.get(i)).map(|t| s_str(t, "name").to_owned());
    let job: Option<Box<dyn FnOnce() -> Result<(), String> + Send>> = match a {
        Act::Hide => None,
        Act::Start => Some(Box::new(move || app::start_next(&sh, Some("await".into())))),
        Act::Extend => Some(Box::new(move || app::extend_ended(&sh, 10))),
        Act::EndSegment => Some(Box::new(move || app::end_segment(&sh))),
        Act::LayDown => Some(Box::new(move || app::lay_down(&sh))),
        Act::Seg(i) => seg(i).map(|name| -> Box<dyn FnOnce() -> Result<(), String> + Send> {
            Box::new(move || app::start_segments(&sh, vec![app::SegmentPick { name, minutes: None, stopwatch: false }]))
        }),
        Act::Note | Act::Skip => block.map(|b| -> Box<dyn FnOnce() -> Result<(), String> + Send> {
            let note = (a == Act::Note && !note.is_empty()).then_some(note);
            Box::new(move || app::set_block_note(&sh, b, note))
        }),
        Act::Gym(said) => Some(Box::new(move || {
            sport::sport_act(&sh, said);
            Ok(())
        })),
    };
    if let Some(job) = job {
        std::thread::spawn(move || {
            if let Err(e) = job() {
                log::warn!("overlay: {e}");
            }
        });
    }
}

/// What it does, its label, icon, style, and whether it is the big 72 dp call to action.
type Action = (Act, String, Option<Icon>, Style, bool);

fn button(a: &Action, i: usize) -> Button {
    let mut b = Button::new(a.1.clone()).style(a.3).size(Size::M).id_salt(("cm-overlay-act", i));
    if a.4 {
        // The web's `.btn.xl`: 72 tall, 20 px semibold label, 28 px icon.
        b = b.metrics(72.0, 36.0, 28.0, TypeStyle::new(20.0, 28.0, 600, 0.0));
    }
    if let Some(icon) = a.2 {
        b = b.icon(icon);
    }
    b
}

fn actions(c: &Value, kind: &str) -> Vec<Action> {
    let action = |fallback: &str| {
        let a = s_str(c, "action");
        if a.is_empty() { fallback.to_owned() } else { a.to_owned() }
    };
    let mut out: Vec<Action> = vec![];
    match kind {
        // Only "I'm up" stops the alarm: no "hide", no Escape.
        "wake" => out.push((Act::EndSegment, action(tr("app_im_up")), Some(Icon::Alarm), Style::Filled, true)),
        // Getting ready is over: the nap starts from "In bed", never by itself.
        "prep" => {
            out.push((Act::LayDown, action(tr("app_in_bed")), Some(Icon::Bed), Style::Filled, true));
            out.push((Act::Hide, tr("overlay_a_couple_more_minutes").into(), None, Style::Text, false));
        }
        "segment" => {
            out.push((Act::EndSegment, action(tr("overlay_done")), Some(Icon::Check), Style::Filled, true));
            out.push((Act::Hide, tr("overlay_a_bit_longer").into(), None, Style::Text, false));
        }
        "ask" => {
            for (i, t) in c.get("types").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let m = t.get("minutes").and_then(Value::as_u64).unwrap_or(0);
                out.push((Act::Seg(i), format!("{} · {m} {}", s_str(t, "name"), tr("overlay_min")), None, Style::Tonal, false));
            }
            out.push((Act::Hide, tr("view_break").into(), None, Style::Text, false));
        }
        _ if s_bool(c, "ask_note") => {
            out.push((Act::Note, tr("overlay_save").into(), Some(Icon::Check), Style::Filled, false));
            out.push((Act::Skip, tr("overlay_skip").into(), None, Style::Text, false));
        }
        "await" => {
            out.push((Act::Start, action(tr("overlay_start")), Some(Icon::Play), Style::Filled, true));
            // A walk that just ended by itself: ten more minutes from now.
            if s_bool(c, "extend") {
                out.push((Act::Extend, tr!("today_plus_min", min = 10), Some(Icon::Add), Style::Tonal, false));
            }
            out.push((Act::Hide, tr("overlay_hide_for_a_minute").into(), None, Style::Text, false));
        }
        // The next reminder comes by itself; it stops at the gym, or for today with "Skip today".
        "gym" => {
            out.push((Act::Gym(sport::Act::Going), tr("sport_im_going").into(), Some(Icon::Run), Style::Filled, true));
            out.push(match c.get("repeat_min").and_then(Value::as_u64) {
                Some(min) => (Act::Gym(sport::Act::Later), tr!("sport_in_min", min = min), None, Style::Text, false),
                None => (Act::Hide, tr("overlay_got_it").into(), None, Style::Text, false),
            });
            out.push((Act::Gym(sport::Act::Skip), tr("sport_skip_today").into(), None, Style::Text, false));
        }
        _ => out.push((Act::Hide, tr("overlay_got_it").into(), Some(Icon::Check), Style::Filled, false)),
    }
    out
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn nope_card(serial: u64, title: &str, auto_hide_ms: u64) -> Card {
        Card {
            card: json!({
                "kind": "nope",
                "title": title,
                "auto_hide_ms": auto_hide_ms,
            }),
            passive: true,
            serial,
        }
    }

    #[test]
    fn live_same_passive_card_refreshes_words_and_auto_hide_deadline() {
        let mut st = State::default();
        st.apply_card(nope_card(1, "Telegram", 5000), 10.0);
        st.shown_at = Some(10.0);
        st.revealed = true;
        st.hide_at = Some(15.0);

        st.apply_card(nope_card(2, "Discord", 4000), 14.8);
        assert_eq!(st.serial, 2);
        assert_eq!(st.shown_at, Some(10.0));
        assert!(st.revealed);
        assert!(st.left_at.is_none());
        assert_eq!(st.hide_at, Some(18.8));
        assert_eq!(s_str(&st.card.as_ref().unwrap().card, "title"), "Discord");
    }

    #[test]
    fn passive_card_arriving_mid_exit_clears_left_at_and_restarts_fresh() {
        let mut st = State::default();
        st.apply_card(nope_card(1, "Telegram", 5000), 10.0);
        st.shown_at = Some(10.0);
        st.revealed = true;
        st.left_at = Some(15.0);

        st.apply_card(nope_card(2, "Discord", 5000), 15.1);
        assert_eq!(st.serial, 2);
        assert!(st.left_at.is_none());
        assert_eq!(st.shown_at, Some(15.1));
        assert!(st.revealed);
        assert!(st.hide_at.is_none());
        assert_eq!(s_str(&st.card.as_ref().unwrap().card, "title"), "Discord");
    }

    #[test]
    fn waiting_scrim_is_90pct_translucent_and_fades_cleanly() {
        use nikgob_md3e::{ColorScheme, Contrast, SchemeVariant};

        let s = ColorScheme::for_app(0xFF2E_7D32, SchemeVariant::TonalSpot, false, Contrast::Standard);
        assert_eq!(waiting_scrim(&s, "await", 0.0, None, 10.0, false).a(), 0);
        assert_eq!(waiting_scrim(&s, "await", 0.2, None, 10.2, false), s.surface.gamma_multiply(0.9));
        assert!(waiting_scrim(&s, "await", 0.2, None, 10.2, false).a() < 240);
        assert_eq!(waiting_scrim(&s, "await", 0.5, Some(10.5), 10.7, false).a(), 0);
        assert_eq!(waiting_scrim(&s, "wake", 0.55, None, 10.55, false), s.error_container.gamma_multiply(0.92));
        assert_eq!(waiting_scrim(&s, "await", 0.0, None, 10.0, true), s.surface.gamma_multiply(0.9));
    }

    #[test]
    fn overlay_anim_repaints_only_while_animating_or_waking() {
        assert!(needs_anim_repaint(0.1, false, false, false, "await"));
        assert!(!needs_anim_repaint(1.2, false, false, false, "await"));
        assert!(needs_anim_repaint(3.5, false, false, false, "wake"));
        assert!(!needs_anim_repaint(0.1, true, false, false, "wake"));
        assert!(needs_anim_repaint(1.5, false, true, false, "await"));
    }

    #[test]
    fn revealed_waiting_card_switch_resets_raised_for_new_serial() {
        let mut st = State::default();
        let c1 = Card { card: json!({"kind": "await", "title": "A"}), passive: false, serial: 10 };
        let c2 = Card { card: json!({"kind": "segment", "title": "B"}), passive: false, serial: 11 };
        st.apply_card(c1, 1.0);
        st.shown_at = Some(1.0);
        st.revealed = true;
        st.raised_for = 10;

        st.apply_card(c2, 2.0);
        assert!(st.revealed);
        assert_eq!(st.raised_for, 0);
    }
}
