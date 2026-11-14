//! The card over the whole screen: "Break's over — start part 2", "Wake up", a closed block
//! asking for its line, and the passive notices (a break started, "Nope"). As on the web
//! (`ui/js/overlay.js`): a waiting card dims the screen and stands in its middle with its
//! doodle; a passive one is a small click-through card at the top (a break) or a bubble in
//! the middle ("Nope") that hides by itself. Cards spring in, their parts rise in a quick
//! cascade, and they leave with a short exit.

use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared, Snapshot};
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

/// The alarm pops up over whatever the user is doing: a click or Enter meant for the window
/// underneath must not press "Start part" the instant it appears.
const ARM_SEC: f64 = 0.9;
/// How long a leaving card is still drawn (its exit).
const EXIT_SEC: f64 = 0.26;

#[derive(Default)]
struct State {
    serial: u64,
    /// The card being drawn: the backend's, or the last one while it leaves.
    card: Option<Card>,
    /// Its first frame on the screen (the motion and the arm delay count from there).
    shown_at: Option<f64>,
    left_at: Option<f64>,
    note: String,
    hide_at: Option<f64>,
    doodle: Option<Doodle>,
    /// The card's height last frame: a waiting card stands in the middle of the screen.
    height: f32,
    /// Keyboard focus went to the card's first control once armed.
    focused: bool,
    /// Windows: the screen as it was when a full-screen card came, drawn under its dimming.
    backdrop: Option<egui::TextureHandle>,
}

pub struct Overlay {
    shared: Arc<Shared>,
    bridge: Arc<Bridge>,
    state: Arc<Mutex<State>>,
}

pub fn id() -> ViewportId {
    ViewportId::from_hash_of("cm-overlay")
}

fn s_str<'a>(v: &'a Value, k: &str) -> &'a str {
    v.get(k).and_then(Value::as_str).unwrap_or_default()
}

fn s_bool(v: &Value, k: &str) -> bool {
    v.get(k).and_then(Value::as_bool).unwrap_or(false)
}

impl Overlay {
    pub fn new(shared: Arc<Shared>, bridge: Arc<Bridge>) -> Self {
        Self { shared, bridge, state: Arc::default() }
    }

    /// Keeps the card's window up while there is a card (called on every pass of the main
    /// window). `screen`: the monitor the card covers, in points, when it is known.
    pub fn show(&mut self, ctx: &egui::Context, snap: &Snapshot, screen: Option<Rect>) {
        use std::sync::atomic::Ordering;
        let now = ctx.input(|i| i.time);
        let mut live = self.bridge.card();
        // Started from elsewhere (the tray, the mini timer, the phone): the card is stale.
        if let Some(card) = &live {
            let c = &card.card;
            let phase = &snap.view.phase;
            let stale = !s_bool(c, "preview")
                && match s_str(c, "kind") {
                    "await" => phase.kind != "await",
                    "wake" | "segment" => phase.kind != "segment",
                    "prep" => !phase.prep,
                    _ => false,
                };
            if stale {
                self.bridge.close_card();
                live = None;
            }
        }
        self.bridge.overlay_visible.store(live.is_some(), Ordering::Relaxed);
        let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
        match live {
            Some(card) if card.serial != st.serial => {
                // Taken before the card's window is there: a picture run keeps the user's
                // screen out of its pictures.
                let backdrop = (cfg!(windows) && !card.passive && !crate::shot::offscreen())
                    .then(crate::winshape::screen_picture)
                    .flatten()
                    .map(|img| ctx.load_texture("cm-card-backdrop", img, egui::TextureOptions::LINEAR));
                *st = State { serial: card.serial, card: Some(card), backdrop, ..State::default() };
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
                st.card = None;
                st.left_at = None;
            } else {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64(EXIT_SEC - (now - at) + 0.01));
            }
        }
        let Some(card) = st.card.clone() else { return };
        drop(st);

        let kind = s_str(&card.card, "kind");
        let passive = card.passive;
        let builder = ViewportBuilder::default()
            .with_title(tr("overlay_clockmanage_alarm"))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            // A passive card is a small window around it that lets clicks through; on Windows
            // a click-through window (a layered one) never gets a GL frame, so there it is
            // only as big as the card.
            .with_mouse_passthrough(passive && !cfg!(windows))
            // A picture run never takes the focus from the user's windows.
            .with_active(!passive && !crate::shot::offscreen());
        let size = passive.then(|| passive_layout(&ctx.layer_painter(egui::LayerId::background()), &card.card, kind, s_bool(&card.card, "preview")).size + egui::Vec2::splat(2.0 * MARGIN));
        let builder = match (window_rect(kind, size, screen), size) {
            (Some(r), _) => builder.with_position(r.min).with_inner_size(r.size()),
            (None, Some(size)) => builder.with_inner_size(size),
            (None, None) => builder.with_fullscreen(true),
        };
        let (shared, bridge, state) = (self.shared.clone(), self.bridge.clone(), self.state.clone());
        ctx.show_viewport_deferred(id(), builder, move |ui, class| {
            if class == ViewportClass::EmbeddedWindow {
                return;
            }
            draw(ui, &shared, &bridge, &state);
        });
    }
}

/// Where the card's window goes on the screen: a waiting card's over all of it, a passive
/// one's (`size`) at the top or, "Nope", in the middle.
fn window_rect(kind: &str, size: Option<egui::Vec2>, screen: Option<Rect>) -> Option<Rect> {
    // A picture run keeps it off the screen, at a laptop's size.
    if crate::shot::offscreen() {
        return Some(Rect::from_min_size(crate::shot::OFFSCREEN + egui::vec2(4000.0, 0.0), size.unwrap_or(egui::vec2(1280.0, 800.0))));
    }
    let screen = screen?;
    Some(match size {
        // Not exactly the monitor: a GL window that covers it all may be shown by the driver
        // as a full-screen surface, without its see-through parts.
        None => Rect::from_min_size(screen.min, screen.size() - egui::vec2(0.0, 1.0)),
        Some(size) if kind == "nope" => Rect::from_center_size(screen.center(), size),
        // The card stands 40 below the top (its window 24 above it).
        Some(size) => Rect::from_min_size(pos2(screen.center().x - size.x / 2.0, screen.top() + 40.0 - MARGIN), size),
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Act {
    Hide,
    Start,
    Extend,
    EndSegment,
    LayDown,
    Seg(usize),
    Note,
    Skip,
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
    let Some(card) = st.card.clone() else { return };
    let c = &card.card;
    let kind = s_str(c, "kind");
    let passive = card.passive;
    let preview = s_bool(c, "preview");
    let theme = Theme::get(&ctx);
    let (s, reduced) = (theme.scheme, theme.reduced_motion);
    let now = ctx.input(|i| i.time);

    // The first frame on the screen: the motion, the arm delay and the auto-hide start now.
    let shown_at = *st.shown_at.get_or_insert_with(|| {
        // A picture run never takes the focus from the user's windows.
        if !passive && !crate::shot::offscreen() {
            ctx.send_viewport_cmd(ViewportCommand::Focus);
        }
        now
    });
    if st.doodle.is_none() {
        let extra = match kind {
            "await" => 3600.0,
            "break" => 1800.0,
            _ => 1200.0,
        };
        let pick = card.serial.wrapping_mul(2_654_435_761) ^ (now * 1000.0) as u64;
        st.doodle = Some(Doodle::new(kind, pick, now + 0.04, extra, kind != "nope").moves(Moves::for_card(kind)));
        st.hide_at = passive.then(|| now + c.get("auto_hide_ms").and_then(Value::as_f64).unwrap_or(5000.0) / 1000.0);
    }
    let t = now - shown_at;
    let armed = t >= ARM_SEC;
    if let Some(at) = st.hide_at.filter(|_| st.left_at.is_none()) {
        if now >= at {
            st.left_at = Some(now);
            bridge.close_card();
        } else {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.02)));
        }
    }
    if !armed {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(ARM_SEC - t + 0.01));
    }
    // 0 → 1 while it leaves.
    let out = st.left_at.map(|a| ((now - a) / EXIT_SEC).clamp(0.0, 1.0) as f32);
    let leaving = out.is_some();
    if out.is_some_and(|q| q >= 1.0) {
        // Gone: the main window closes the window on its next pass.
        st.card = None;
        st.left_at = None;
        bridge.wake();
        return;
    }
    let full = ui.max_rect();

    // The scrim: a waiting card dims the whole screen (the nap alarm pulses); a passive
    // notice leaves the screen as it is.
    if !passive {
        // The whole window: Windows can't be trusted to show a GL window's see-through parts
        // (some drivers fill them black), so there the window is opaque and the screen under
        // the dimming is its picture, taken as the card came. Without one, it is opaque.
        crate::winshape::clip(ui.ctx(), tr("overlay_clockmanage_alarm"), None);
        let solid = cfg!(windows) && st.backdrop.is_none();
        if let Some(tex) = &st.backdrop {
            ui.painter().image(tex.id(), full, Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)), Color32::WHITE);
        }
        let fade_in = if reduced || solid { 1.0 } else { doodle::ease((t / 0.2).clamp(0.0, 1.0) as f32) };
        let fade_out = if solid { 1.0 } else { st.left_at.map_or(1.0, |a| 1.0 - doodle::ease(((now - a) / 0.2).clamp(0.0, 1.0) as f32)) };
        let mut scrim = s.surface.gamma_multiply(if solid { 1.0 } else { 0.9 });
        if kind == "wake" && !reduced {
            let q = ((t % 1.1) / 1.1) as f32;
            let k = 0.5 - 0.5 * (q * std::f32::consts::TAU).cos();
            scrim = lerp_color(scrim, s.error_container.gamma_multiply(if solid { 1.0 } else { 0.92 }), k);
            ctx.request_repaint();
        }
        ui.painter().rect_filled(full, 0.0, scrim.gamma_multiply(fade_in * fade_out));
    }
    if fade_needed(t, reduced) || leaving {
        ctx.request_repaint();
    }

    let mut act = None;
    let layer = egui::LayerId::new(Order::Foreground, egui::Id::new("cm-overlay-card"));
    let fast = theme.motion.fast_spatial;
    if passive && kind == "nope" {
        // "No-no-no": a bubble in the middle that pops in.
        let k = if reduced { 1.0 } else { spring_k(fast, t) };
        let (scale, dy, alpha) = match out {
            Some(q) => {
                let q = doodle::emph_accel(q);
                (1.0 - 0.3 * q, 20.0 * q, 1.0 - q)
            }
            None => (0.4 + 0.6 * k, 0.0, (k * 1.6).clamp(0.0, 1.0)),
        };
        transform_layer(&ctx, layer, full.center(), scale, dy);
        let lay = passive_layout(ui.painter(), c, kind, preview);
        egui::Area::new(layer.id).order(Order::Foreground).fixed_pos(full.min).interactable(false).fade_in(false).constrain(false).show(&ctx, |ui| {
            ui.multiply_opacity(alpha);
            bubble(ui, full, &lay, st, t, reduced);
        });
    } else if passive {
        // A break: an elevated card that drops in from the top edge.
        let slow = theme.motion.slow_spatial;
        let lay = passive_layout(ui.painter(), c, kind, preview);
        let h = lay.size.y;
        let (dy, alpha) = match out {
            Some(q) => {
                let q = doodle::emph_accel(q);
                (-0.6 * h * q, 1.0 - q)
            }
            None if reduced => (0.0, 1.0),
            None => {
                let k = spring_k(slow, t);
                (-(1.2 * h + MARGIN) * (1.0 - k), k.clamp(0.0, 1.0))
            }
        };
        transform_layer(&ctx, layer, full.center(), 1.0, dy);
        egui::Area::new(layer.id).order(Order::Foreground).fixed_pos(full.min).interactable(false).fade_in(false).constrain(false).show(&ctx, |ui| {
            ui.multiply_opacity(alpha);
            top_card(ui, full, &lay, st, t, reduced);
        });
    } else {
        // A waiting card: in the middle of the dimmed screen, springing up as it fades in.
        let (scale, dy, alpha) = match out {
            Some(q) => {
                let q = doodle::emph_accel(q);
                (1.0 - 0.04 * q, -16.0 * q, 1.0 - q)
            }
            None if reduced => (1.0, 0.0, 1.0),
            None => {
                let k = spring_k(fast, t);
                (0.9 + 0.1 * k, 32.0 * (1.0 - k), doodle::ease((t / 0.16).clamp(0.0, 1.0) as f32))
            }
        };
        transform_layer(&ctx, layer, full.center(), scale, dy);
        let w = (full.width() - 64.0).min(720.0);
        let top = full.center().y - st.height / 2.0;
        let area = egui::Area::new(layer.id)
            .order(Order::Foreground)
            .fixed_pos(pos2(full.center().x - w / 2.0, top))
            .interactable(!leaving)
            .fade_in(false)
            .constrain(false)
            .show(&ctx, |ui| {
                ui.set_width(w);
                ui.multiply_opacity(alpha);
                ui.with_layout(Layout::top_down(Align::Center), |ui| waiting_card(ui, c, kind, st, bridge, t, armed, reduced, preview)).inner
            });
        st.height = area.response.rect.height();
        act = area.inner;
        // Escape only hides the card: the line still waits on the "Today" screen.
        if kind != "wake" && !leaving && ctx.input(|i| i.key_pressed(Key::Escape)) {
            act = Some(Act::Hide);
        }
    }

    let Some(a) = act else { return };
    if !preview {
        run(a, c, st.note.trim().to_owned(), shared);
    }
    st.left_at = Some(now);
    bridge.close_card();
    ctx.request_repaint();
}

/// The card's entrance still moves at `t`.
fn fade_needed(t: f64, reduced: bool) -> bool {
    !reduced && t < 1.2
}

/// Moves and scales the card's layer around `center` (egui layers scale, they don't turn).
fn transform_layer(ctx: &egui::Context, layer: egui::LayerId, center: Pos2, scale: f32, dy: f32) {
    let t = TSTransform::new(center.to_vec2() * (1.0 - scale) + vec2(0.0, dy), scale);
    ctx.set_transform_layer(layer, t);
}

/// The waiting card's parts, top to bottom: the doodle, the title, the text, the wait, the
/// note, the line field, the buttons, the preview line. Returns what was pressed.
#[allow(clippy::too_many_arguments)]
fn waiting_card(ui: &mut Ui, c: &Value, kind: &str, st: &mut State, bridge: &Bridge, t: f64, armed: bool, reduced: bool, preview: bool) -> Option<Act> {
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
            ui.ctx().request_repaint();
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
    let first_focus = armed && !st.focused;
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
            // else "Start", else "Hide"; the nap alarm gives Enter nothing to press.
            let focus = if s_bool(c, "ask_note") {
                None
            } else {
                actions.iter().position(|a| a.0 == Act::Start).or_else(|| actions.iter().position(|a| a.0 == Act::Hide))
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

/// The room around a passive card in its window (its shadow).
const MARGIN: f32 = 24.0;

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
    let rect = Rect::from_min_size(pos2(full.center().x - lay.size.x / 2.0, full.top() + MARGIN), lay.size);
    let radii = Radii::all(28.0);
    crate::winshape::clip(ui.ctx(), tr("overlay_clockmanage_alarm"), Some((rect, 28.0)));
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
fn bubble(ui: &mut Ui, full: Rect, lay: &Passive, st: &mut State, t: f64, reduced: bool) {
    let theme = Theme::get(ui.ctx());
    let (s, fast) = (theme.scheme, theme.motion.fast_spatial);
    let rect = Rect::from_center_size(full.center(), lay.size);
    let radii = Radii::all(48.0);
    crate::winshape::clip(ui.ctx(), tr("overlay_clockmanage_alarm"), Some((rect, 48.0)));
    paint::shadow(ui.painter(), rect, radii, Elevation::Level4);
    paint::container(ui.painter(), rect, radii, s.surface_container_high.gamma_multiply(0.94), egui::Stroke::NONE);
    let rise_k = |i: usize| rise(t, i, fast, reduced);
    let cx = rect.center().x;
    let mut y = rect.top() + 24.0;
    if let Some(d) = st.doodle.as_mut() {
        let (dy, a) = rise_k(0);
        let r = Rect::from_min_size(pos2(cx - BUBBLE_ART / 2.0, y + dy), egui::Vec2::splat(BUBBLE_ART));
        let resp = ui.interact(r, egui::Id::new("cm-overlay-art"), Sense::hover());
        d.paint(ui, r, a, &resp);
    }
    y += BUBBLE_ART + 4.0;
    let parts = [Some((&lay.title, 0.0, s.on_surface)), lay.sub.as_ref().map(|g| (g, 4.0, s.on_surface_variant)), lay.prev.as_ref().map(|g| (g, 12.0, s.on_surface_variant))];
    for (i, (g, gap, color)) in parts.into_iter().flatten().enumerate() {
        let (dy, a) = rise_k(i + 1);
        y += gap;
        // Centred lines: the galley stands around its x.
        ui.painter().galley(pos2(cx, y + dy), g.clone(), color.gamma_multiply(a));
        y += g.size().y;
    }
}

/// What a press does (off the UI thread).
fn run(a: Act, c: &Value, note: String, shared: &Arc<Shared>) {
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
        _ => out.push((Act::Hide, tr("overlay_got_it").into(), Some(Icon::Check), Style::Filled, false)),
    }
    out
}
