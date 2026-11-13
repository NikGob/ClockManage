//! The mini timer: a small always-on-top window with the ring, the time and the one button
//! that does what the day needs now (pause, start the next part, "I'm up").

use std::sync::{Arc, Mutex};

use clockmanage_backend::{Shared, Snapshot};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{CornerRadius, Pos2, Rect, Sense, Vec2, ViewportBuilder, ViewportClass, ViewportCommand, ViewportId};
use nikgob_md3e::components::{IconButton, Size, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::host::Bridge;
use crate::widgets::mmss;

const SIZE: Vec2 = Vec2::new(300.0, 96.0);

#[derive(Default)]
struct State {
    open: bool,
    /// Where the user left it (outer, logical points); the top-right corner at first.
    pos: Option<Pos2>,
    /// The button's last meaning, and until when clicks are ignored after it changed.
    sig: String,
    shield_until: f64,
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
                Pos2::new(screen.x - SIZE.x - 24.0, 48.0)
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

fn draw(ui: &mut egui::Ui, shared: &Arc<Shared>, bridge: &Bridge, state: &Mutex<State>) {
    let ctx = ui.ctx().clone();
    crate::shot::catch(&ctx, id());
    let (close, outer) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().outer_rect));
    {
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        if close {
            ctx.send_viewport_cmd(ViewportCommand::CancelClose);
            st.open = false;
            bridge.wake();
            return;
        }
        if let Some(r) = outer {
            st.pos = Some(r.min);
        }
    }
    let Some(snap) = bridge.snapshot() else { return };
    let theme = Theme::get(&ctx);
    let s = theme.scheme;
    let v = &snap.view;
    let p = &v.phase;
    let full = ui.max_rect();
    let bg = if snap.meta.mini_contrast { s.inverse_surface } else { s.surface_container_high };
    let fg = if snap.meta.mini_contrast { s.inverse_on_surface } else { s.on_surface };
    let muted = nikgob_md3e::with_opacity(fg, 0.72);
    ui.painter().rect_filled(full.shrink(1.0), CornerRadius::same(28), bg);

    // Dragging anywhere but the buttons moves the window; a double click opens the app.
    let drag = ui.interact(full, ui.id().with("drag"), Sense::click_and_drag());
    if drag.drag_started() {
        ctx.send_viewport_cmd(ViewportCommand::StartDrag);
    }
    if drag.double_clicked() {
        bridge.ask_show_main();
    }

    let (frac, time, label, btn) = face(&snap);
    let accent = match p.kind.as_str() {
        _ if p.paused => s.outline,
        "segment" if p.remaining_ms < 0 && !p.stopwatch => s.error,
        "break" | "lunch_break" | "segment" => s.tertiary,
        "await" => s.primary,
        _ => s.primary,
    };

    // The ring with the button inside.
    let ring = Rect::from_center_size(Pos2::new(full.left() + 16.0 + 32.0, full.center().y), Vec2::splat(64.0));
    let painter = ui.painter();
    let stroke = 5.0;
    painter.circle_stroke(ring.center(), 28.0, egui::Stroke::new(stroke, nikgob_md3e::with_opacity(fg, 0.14)));
    let f = frac.clamp(0.0, 1.0);
    if f > 0.0 {
        let n = (f * 96.0).ceil().max(2.0) as usize;
        let start = -std::f32::consts::FRAC_PI_2;
        let pts: Vec<Pos2> = (0..=n)
            .map(|k| {
                let a = start + std::f32::consts::TAU * f * k as f32 / n as f32;
                ring.center() + Vec2::new(a.cos(), a.sin()) * 28.0
            })
            .collect();
        painter.add(egui::Shape::line(pts, egui::Stroke::new(stroke, accent)));
    }
    if let Some((icon, text)) = &btn {
        let r = Rect::from_center_size(ring.center(), Vec2::splat(44.0));
        let now = ctx.input(|i| i.time);
        let resp = ui.put(r, IconButton::new(*icon).style(Style::Filled).size(Size::S).tooltip(text.clone()).id_salt("mini-primary"));
        let mut st = state.lock().unwrap_or_else(|e| e.into_inner());
        // The button changes meaning (pause → start the next part): clicks that keep coming
        // right after it changed are ignored until they stop for a moment.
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
        state.lock().unwrap_or_else(|e| e.into_inner()).sig.clear();
    }

    // The time and what it is.
    let text_rect = Rect::from_min_max(Pos2::new(ring.right() + 14.0, full.top() + 14.0), Pos2::new(full.right() - 52.0, full.bottom() - 14.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(text_rect), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        ui.add(egui::Label::new(TypeRole::HeadlineMedium.style().rich(&time, fg)).selectable(false).truncate());
        ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich(&label, muted)).selectable(false).truncate()).on_hover_text(&label);
    });

    // Open the app, hide the mini timer.
    let tools = Rect::from_min_max(Pos2::new(full.right() - 48.0, full.top() + 8.0), Pos2::new(full.right() - 8.0, full.bottom() - 8.0));
    ui.scope_builder(egui::UiBuilder::new().max_rect(tools), |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        if ui.add(IconButton::new(Icon::Open).size(Size::Xs).tooltip(tr("mini_open_the_app"))).clicked() {
            bridge.ask_show_main();
        }
        if ui.add(IconButton::new(Icon::Close).size(Size::Xs).tooltip(tr("mini_hide_the_mini_timer"))).clicked() {
            state.lock().unwrap_or_else(|e| e.into_inner()).open = false;
            bridge.wake();
        }
    });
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
