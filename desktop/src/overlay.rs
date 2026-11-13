//! The card over the whole screen: "Break's over — start part 2", "Wake up", a closed block
//! asking for its line, and the passive notices (a break started, "Nope"). Passive cards let
//! clicks through and hide by themselves; the others wait for a press.

use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared, Snapshot};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{Align2, Color32, CornerRadius, Key, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};
use nikgob_md3e::components::{Button, Size, Style, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};
use serde_json::Value;

use crate::host::{Bridge, Card};
use crate::widgets::mmss;

/// The alarm pops up over whatever the user is doing: a click or Enter meant for the window
/// underneath must not press "Start part" the instant it appears.
const ARM_SEC: f64 = 0.9;

#[derive(Default)]
struct State {
    serial: u64,
    shown_at: f64,
    note: String,
    hide_at: Option<f64>,
    focus: bool,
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

    pub fn show(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        use std::sync::atomic::Ordering;
        let Some(card) = self.bridge.card() else {
            self.bridge.overlay_visible.store(false, Ordering::Relaxed);
            return;
        };
        let c = &card.card;
        let kind = s_str(c, "kind");
        // Started from elsewhere (the tray, the mini timer, the phone): the card is stale.
        if !s_bool(c, "preview") {
            let phase = &snap.view.phase;
            let stale = match kind {
                "await" => phase.kind != "await",
                "wake" | "segment" => phase.kind != "segment",
                "prep" => !phase.prep,
                _ => false,
            };
            if stale {
                self.bridge.close_card();
                self.bridge.overlay_visible.store(false, Ordering::Relaxed);
                return;
            }
        }
        {
            let now = ctx.input(|i| i.time);
            let mut st = self.state.lock().unwrap_or_else(|e| e.into_inner());
            if st.serial != card.serial {
                st.serial = card.serial;
                st.shown_at = now;
                st.note.clear();
                // A picture run never takes the focus from the user's windows.
                st.focus = !card.passive && !crate::shot::offscreen();
                st.hide_at = card.passive.then(|| now + c.get("auto_hide_ms").and_then(Value::as_f64).unwrap_or(5000.0) / 1000.0);
            }
        }
        self.bridge.overlay_visible.store(true, Ordering::Relaxed);
        let mut builder = ViewportBuilder::default()
            .with_title(tr("overlay_clockmanage_alarm"))
            .with_decorations(false)
            .with_transparent(true)
            .with_always_on_top()
            .with_taskbar(false)
            .with_resizable(false)
            .with_mouse_passthrough(card.passive)
            .with_active(!card.passive);
        // A picture run keeps it off the screen, at a laptop's size.
        builder = if crate::shot::offscreen() {
            builder.with_position(crate::shot::OFFSCREEN + egui::vec2(4000.0, 0.0)).with_inner_size([1280.0, 800.0]).with_active(false)
        } else {
            builder.with_fullscreen(true)
        };
        let (shared, bridge, state) = (self.shared.clone(), self.bridge.clone(), self.state.clone());
        ctx.show_viewport_deferred(id(), builder, move |ui, class| {
            if class == ViewportClass::EmbeddedWindow {
                return;
            }
            let Some(card) = bridge.card() else { return };
            draw(ui, &card, &shared, &bridge, &state);
        });
    }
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

fn draw(ui: &mut egui::Ui, card: &Card, shared: &Arc<Shared>, bridge: &Bridge, state: &Mutex<State>) {
    let ctx = ui.ctx().clone();
    crate::shot::catch(&ctx, id());
    let c = &card.card;
    let kind = s_str(c, "kind");
    let passive = card.passive;
    let preview = s_bool(c, "preview");
    let theme = Theme::get(&ctx);
    let s = theme.scheme;
    let now = ctx.input(|i| i.time);
    let (armed, hide_at, focus) = {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        (now >= st.shown_at + ARM_SEC, st.hide_at, std::mem::take(&mut st.focus))
    };
    if ctx.input(|i| i.viewport().close_requested()) {
        ctx.send_viewport_cmd(ViewportCommand::CancelClose);
    }
    if focus {
        ctx.send_viewport_cmd(ViewportCommand::Focus);
    }
    if let Some(at) = hide_at {
        if now >= at {
            bridge.close_card();
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64((at - now).max(0.05)));
    }
    if !armed {
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(ARM_SEC / 3.0));
    }
    // The scrim: a full one dims the screen; a passive notice leaves it as it is.
    let full = ui.max_rect();
    let scrim = if passive {
        Color32::TRANSPARENT
    } else if kind == "wake" {
        nikgob_md3e::with_opacity(s.error_container, 0.55)
    } else {
        nikgob_md3e::with_opacity(Color32::BLACK, 0.55)
    };
    ui.painter().rect_filled(full, 0.0, scrim);

    let center = kind == "nope";
    let (anchor, offset) = if passive && !center { (Align2::CENTER_TOP, egui::vec2(0.0, 48.0)) } else { (Align2::CENTER_CENTER, egui::Vec2::ZERO) };
    let width = if passive && !center { 440.0_f32 } else { 560.0 }.min(full.width() - 32.0);
    let mut act: Option<Act> = None;
    egui::Area::new(egui::Id::new("cm-overlay-card"))
        .anchor(anchor, offset)
        .interactable(!passive)
        .show(&ctx, |ui| {
            let fill = if kind == "wake" { s.error_container } else { s.surface_container_high };
            let fg = if kind == "wake" { s.on_error_container } else { s.on_surface };
            egui::Frame::new()
                .fill(fill)
                .corner_radius(CornerRadius::same(28))
                .inner_margin(egui::Margin::same(if passive { 20 } else { 32 }))
                .shadow(egui::epaint::Shadow { offset: [0, 8], blur: 32, spread: 0, color: nikgob_md3e::with_opacity(Color32::BLACK, 0.3) })
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.vertical_centered(|ui| {
                        let icon = match kind {
                            "await" | "wake" => Icon::Alarm,
                            "break" | "segment" | "ask" => Icon::Coffee,
                            "prep" => Icon::Bed,
                            "nope" => Icon::Block,
                            "access" => Icon::Lock,
                            _ => Icon::Check,
                        };
                        ui.add(icon.widget(true, if kind == "wake" { s.error } else { s.primary }, if passive { 40.0 } else { 72.0 }));
                        ui.add_space(12.0);
                        let title_role = if passive { TypeRole::TitleLarge } else { TypeRole::HeadlineMedium };
                        ui.add(egui::Label::new(title_role.style().rich(s_str(c, "title"), fg)).wrap());
                        let text = s_str(c, "text");
                        if !text.is_empty() {
                            ui.add_space(6.0);
                            ui.add(egui::Label::new(TypeRole::BodyLarge.style().rich(text, nikgob_md3e::with_opacity(fg, 0.8))).wrap());
                        }
                        if kind == "await" {
                            let ms = bridge.snapshot().filter(|sn| sn.view.phase.kind == "await").map(|sn| sn.view.phase.waiting_ms).unwrap_or(0);
                            let t = if ms > 5000 { tr!("overlay_waiting_this_doesnt_count_as_study", ms = mmss(ms)) } else { tr("overlay_the_lock_stays_on_until_you").to_string() };
                            ui.add_space(6.0);
                            ui.label(TypeRole::BodyMedium.style().rich(t, s.on_surface_variant));
                            ctx.request_repaint_after(std::time::Duration::from_secs(1));
                        }
                        let note = s_str(c, "note");
                        if !note.is_empty() {
                            ui.add_space(6.0);
                            ui.label(TypeRole::BodyMedium.style().rich(note, s.on_surface_variant));
                        }
                        if s_bool(c, "ask_note") {
                            ui.add_space(12.0);
                            let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
                            let out = TextField::new(&mut st.note, tr("overlay_what_was_boring_what_distracted_you")).outlined().request_focus(armed).show(ui);
                            if out.submitted && armed {
                                act = Some(Act::Note);
                            }
                        }
                        if !passive {
                            ui.add_space(20.0);
                            ui.horizontal_wrapped(|ui| {
                                for (a, label, icon, style, size) in actions(c, kind) {
                                    let mut b = Button::new(label).style(style).size(size);
                                    if let Some(i) = icon {
                                        b = b.icon(i);
                                    }
                                    if ui.add(b).clicked() && armed {
                                        act = Some(a);
                                    }
                                }
                            });
                        }
                        if preview {
                            ui.add_space(12.0);
                            ui.label(TypeRole::BodySmall.style().rich(tr("overlay_preview_this_is_how_the_alert"), s.on_surface_variant));
                        }
                    });
                });
        });
    // Escape only hides the card: the line still waits on the "Today" screen.
    if !passive && kind != "wake" && ctx.input(|i| i.key_pressed(Key::Escape)) {
        act = Some(Act::Hide);
    }
    let Some(a) = act else { return };
    if !preview {
        let sh = shared.clone();
        let block = c.get("block").and_then(Value::as_u64).map(|b| b as usize);
        let note = state.lock().unwrap_or_else(|e| e.into_inner()).note.trim().to_owned();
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
    bridge.close_card();
}

type Action = (Act, String, Option<Icon>, Style, Size);

fn actions(c: &Value, kind: &str) -> Vec<Action> {
    let action = |fallback: &str| {
        let a = s_str(c, "action");
        if a.is_empty() { fallback.to_owned() } else { a.to_owned() }
    };
    let mut out: Vec<Action> = vec![];
    match kind {
        // Only "I'm up" stops the alarm: no "hide", no Escape.
        "wake" => out.push((Act::EndSegment, action(tr("app_im_up")), Some(Icon::Alarm), Style::Filled, Size::L)),
        // Getting ready is over: the nap starts from "In bed", never by itself.
        "prep" => {
            out.push((Act::LayDown, action(tr("app_in_bed")), Some(Icon::Bed), Style::Filled, Size::L));
            out.push((Act::Hide, tr("overlay_a_couple_more_minutes").into(), None, Style::Text, Size::M));
        }
        "segment" => {
            out.push((Act::EndSegment, action(tr("overlay_done")), Some(Icon::Check), Style::Filled, Size::L));
            out.push((Act::Hide, tr("overlay_a_bit_longer").into(), None, Style::Text, Size::M));
        }
        "ask" => {
            for (i, t) in c.get("types").and_then(Value::as_array).into_iter().flatten().enumerate() {
                let m = t.get("minutes").and_then(Value::as_u64).unwrap_or(0);
                out.push((Act::Seg(i), format!("{} · {m} {}", s_str(t, "name"), tr("overlay_min")), None, Style::Tonal, Size::M));
            }
            out.push((Act::Hide, tr("view_break").into(), None, Style::Text, Size::M));
        }
        _ if s_bool(c, "ask_note") => {
            out.push((Act::Note, tr("overlay_save").into(), Some(Icon::Check), Style::Filled, Size::M));
            out.push((Act::Skip, tr("overlay_skip").into(), None, Style::Text, Size::M));
        }
        "await" => {
            out.push((Act::Start, action(tr("overlay_start")), Some(Icon::Play), Style::Filled, Size::L));
            // A walk that just ended by itself: ten more minutes from now.
            if s_bool(c, "extend") {
                out.push((Act::Extend, tr!("today_plus_min", min = 10), Some(Icon::Add), Style::Tonal, Size::M));
            }
            out.push((Act::Hide, tr("overlay_hide_for_a_minute").into(), None, Style::Text, Size::M));
        }
        _ => out.push((Act::Hide, tr("overlay_got_it").into(), Some(Icon::Check), Style::Filled, Size::M)),
    }
    out
}
