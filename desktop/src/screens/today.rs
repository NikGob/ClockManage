//! "Сегодня": the timer in its ring, what to press now, the lock, and today's plan. Laid out as
//! the web UI's Today: the timer card on the left (its colour tells the phase), the plan beside
//! it; one column in a narrow window.

pub(super) mod art;
pub(crate) mod btn;
pub(super) mod dial;

use clockmanage_backend::app;
use clockmanage_core::clock::MIN;
use clockmanage_core::config::DayKind;
use clockmanage_core::day::{ItemKind, Mode, BREAK_EXTEND_MIN};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use egui::epaint::PathShape;
use egui::text::LayoutJob;
use egui::{Align, Color32, Id, Layout, Margin, Pos2, Rect, Sense, Shape, Stroke, Ui, UiBuilder, Vec2};
use nikgob_md3e::components::{anim, paint, Menu, MenuItem, Radii, TextField, TooltipExt};
use nikgob_md3e::typography::para_shift;
use nikgob_md3e::{lerp_color, ColorScheme, Icon, Theme, TypeRole, TypeStyle};

use self::btn::{Big, Look, Spec};
use self::dial::{Ctl, Slot};
use super::dialogs::{DayEndDialog, EmergencyDialog, SegmentDialog, SingleDialog};
use super::Route;
use crate::app::{Ctx, Undo};
use crate::widgets::{dur, hm, mmss};

/// From this content width the plan stands beside the timer (the web's 920 px window).
pub(super) const WIDE: f32 = 780.0;
pub(super) const GAP: f32 = 16.0;

#[derive(Default)]
pub struct Today {
    segment: SegmentDialog,
    emergency: EmergencyDialog,
    day_end: DayEndDialog,
    single: SingleDialog,
    finish_open: bool,
    finish_was_open: bool,
    night_open: bool,
    night_was_open: bool,
    /// The emergency count when the dialog was opened: when it grows, the access opened.
    emergency_from: Option<usize>,
    note: String,
    note_for: Option<usize>,
    /// The buttons under the dial as last drawn; a release of a press that was already down over
    /// them when they changed is ignored briefly, and the button it hit shakes.
    ctl_sig: String,
    ctl_changed_at: f64,
    last_press_at: f64,
    shield_until: f64,
    shaken: Option<(String, f64)>,
    /// The phase title as last drawn, and when it changed (the new one slides in).
    title: String,
    title_at: f64,
    /// Which blocks were done the frame before, and when each was just done (its row flashes).
    done_before: Vec<bool>,
    done_at: Vec<f64>,
    /// The screen was drawn before: a block already done when it opens isn't "just done".
    drawn: bool,
}

/// One press on the timer card.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Act {
    StartDay,
    Single,
    Pause,
    Resume,
    StartNext,
    Segment,
    EndSegment,
    BackStart,
    LayDown,
    Less,
    More,
    Extend,
    Mode,
    Undo,
    Finish,
    StopSingle,
    ExtendBreak,
}

/// The timer card's colours by phase, as in the web UI: waiting — primary, a break — tertiary,
/// a segment — tertiary (red past its time), done — secondary.
#[derive(Clone, Copy)]
struct Look2 {
    bg: Color32,
    fg: Color32,
    /// Its buttons take the card's own pair of colours.
    colored: bool,
    /// The lock line keeps the card's text colour even when access is open.
    inherit: bool,
    /// The ring's wave in the text colour (on a coloured card the accent can vanish).
    wave_fg: bool,
    radius: f32,
    over: bool,
}

fn card_look(v: &View, s: &ColorScheme) -> Look2 {
    let p = &v.phase;
    let over = p.kind == "segment" && p.remaining_ms < 0 && !p.stopwatch;
    let l = |bg, fg, colored, inherit, wave_fg| Look2 { bg, fg, colored, inherit, wave_fg, radius: 28.0, over };
    if over {
        return l(s.error_container, s.on_error_container, false, true, true);
    }
    match p.kind.as_str() {
        "await" => Look2 { radius: 48.0, ..l(s.primary_container, s.on_primary_container, true, true, false) },
        "break" => l(s.tertiary_container, s.on_tertiary_container, true, true, true),
        "lunch_break" => l(s.tertiary_container, s.on_tertiary_container, true, false, true),
        "segment" => l(s.tertiary_container, s.on_tertiary_container, true, true, true),
        "done" => l(s.secondary_container, s.on_secondary_container, true, false, false),
        _ => l(s.surface_container, s.on_surface, false, false, false),
    }
}

/// The web's `--tint-strong` / `--tint-soft`: primary over surface-container-high.
fn tint(s: &ColorScheme, k: f32) -> Color32 {
    lerp_color(s.surface_container_high, s.primary, k)
}

/// A linear progress bar's track (`--track`).
fn track(s: &ColorScheme) -> Color32 {
    lerp_color(s.surface_container_highest, s.primary, 0.16)
}

/// Text that wraps in `width`, every line centred; returns its height.
pub(super) fn centered(ui: &mut Ui, text: &str, style: TypeStyle, color: Color32, alpha: f32, dy: f32) {
    if text.is_empty() {
        return;
    }
    let w = ui.available_width();
    let fmt = style.text_format(color.gamma_multiply(alpha));
    let shift = para_shift(ui.ctx(), &fmt);
    let mut job = LayoutJob::single_section(text.to_owned(), fmt);
    job.wrap.max_width = w;
    job.halign = Align::Center;
    let g = ui.painter().layout_job(job);
    let (rect, _) = ui.allocate_exact_size(Vec2::new(w, g.size().y), Sense::hover());
    ui.painter().galley(Pos2::new(rect.center().x, rect.top() + dy + shift), g, color);
}

/// A thin progress bar (4 dp, round ends) whose fill follows `frac`.
pub(super) fn linear(ui: &mut Ui, id: Id, frac: f32, width: f32) {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 4.0), Sense::hover());
    linear_at(ui, rect, id, frac, &s);
}

fn linear_at(ui: &Ui, rect: Rect, id: Id, frac: f32, s: &ColorScheme) {
    let f = anim::fraction(ui.ctx(), id, frac.clamp(0.0, 1.0), Theme::get(ui.ctx()).motion.slow_effects);
    let p = ui.painter();
    p.rect_filled(rect, 2.0, track(s));
    if f > 0.001 {
        p.with_clip_rect(Rect::from_min_max(rect.min, Pos2::new(rect.left() + rect.width() * f, rect.bottom()))).rect_filled(rect, 2.0, s.primary);
    }
}

fn month_short(m: u32) -> &'static str {
    match m {
        1 => tr("log_jan"),
        2 => tr("log_feb"),
        3 => tr("log_mar"),
        4 => tr("log_apr"),
        5 => tr("log_may"),
        6 => tr("log_jun"),
        7 => tr("log_jul"),
        8 => tr("log_aug"),
        9 => tr("log_sep"),
        10 => tr("log_oct"),
        11 => tr("log_nov"),
        _ => tr("log_dec"),
    }
}

/// A piece of the lock line's second line: text, or the day end as a quiet button.
enum Piece {
    Text(String),
    DayEnd(String),
}

impl Today {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let v = c.snap.view.clone();
        let ctx = ui.ctx().clone();
        let (now, pressed) = ctx.input(|i| (i.time, i.pointer.any_pressed()));
        if pressed {
            self.last_press_at = now;
        }
        if self.emergency_from.is_some_and(|from| v.emergency_count > from) {
            self.emergency_from = None;
            c.say(tr!("blocking_emergency_access_for_min_logged", emergency_min = c.cfg.emergency_min));
        }
        self.mini_button(ui, c);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width();
            if w >= WIDE {
                // The web's grid: 1.25fr for the timer, 1fr (at least 300) for the plan.
                let side_w = ((w - GAP) / 2.25).max(300.0);
                let hero_w = w - GAP - side_w;
                ui.horizontal_top(|ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    let col = Layout::top_down(Align::Min);
                    ui.allocate_ui_with_layout(Vec2::new(hero_w, 0.0), col, |ui| {
                        ui.set_width(hero_w);
                        self.hero(ui, c, &v);
                    });
                    ui.add_space(GAP);
                    ui.allocate_ui_with_layout(Vec2::new(side_w, 0.0), col, |ui| {
                        ui.set_width(side_w);
                        self.side(ui, c, &v);
                    });
                });
            } else {
                self.hero(ui, c, &v);
                ui.add_space(GAP);
                self.side(ui, c, &v);
            }
            ui.add_space(24.0);
        });
        self.segment.show(&ctx, c);
        self.emergency.show(&ctx, c);
        self.day_end.show(&ctx, c);
        self.single.show(&ctx, c);
        self.finish_dialog(&ctx, c, &v);
        self.night_dialog(&ctx, c, &v);
        self.drawn = true;
    }

    /// "Мини-таймер" in the title row, at its right end (the web's top-bar action of Today).
    /// Reflects whether the floating mini timer is currently open.
    fn mini_button(&self, ui: &mut Ui, c: &Ctx<'_>) {
        let open = c.bridge.mini_open.load(std::sync::atomic::Ordering::Relaxed);
        let label = tr("app_mini_timer");
        let look = if open { Look::Filled } else { Look::Tonal };
        let w = btn::width(ui, label, true, Big::M, look);
        let s = Theme::get(ui.ctx()).scheme;
        c.top_actions(ui, |ui| {
            let (rect, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
            let spec = Spec::new(Id::new("cm-today-mini-btn"), label, Big::M, look, btn::colors(look, &s, None)).icon(Icon::Pip);
            if btn::paint(ui, rect, spec).clicked() {
                c.bridge.ask_toggle_mini();
            }
        });
    }

    fn hero(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let ctx = ui.ctx().clone();
        let theme = Theme::get(&ctx);
        let (s, motion) = (theme.scheme, theme.motion);
        let look = card_look(v, &s);
        let id = Id::new("cm-today-hero");
        let bg = anim::color(&ctx, id.with("bg"), look.bg, motion.default_effects);
        let fg = anim::color(&ctx, id.with("fg"), look.fg, motion.default_effects);
        let radius = anim::f32(&ctx, id.with("r"), look.radius, motion.slow_spatial);
        let now = ctx.input(|i| i.time);
        let back = ui.painter().add(Shape::Noop);
        let glow = ui.painter().add(Shape::Noop);
        let p = &v.phase;
        let frame = egui::Frame::new().inner_margin(Margin { left: 24, right: 24, top: 20, bottom: 28 });
        let resp = frame.show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing = Vec2::ZERO;
            let top = ui.cursor().top();
            self.lock_line(ui, c, v, fg, look);
            ui.add_space(20.0);

            // The dial: the ring and the time, or a picture between timers.
            let d = ui.available_width().min(340.0);
            let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), d), Sense::hover());
            let dial_rect = Rect::from_center_size(row.center(), Vec2::splat(d));
            let (frac, running, big, small, state) = dial_of(v);
            match art_of(v) {
                // In the card's colours as they change, like the web's `currentColor`.
                Some(a) => art::show(ui, dial_rect, a, crate::widgets::doodle::Ink { fg, bg, tertiary: s.tertiary }),
                None => {
                    let wave = if p.paused { s.outline } else if look.wave_fg { fg } else { s.primary };
                    let track = lerp_color(bg, fg, if look.wave_fg { 0.16 } else { 0.12 });
                    dial::ring(ui, dial_rect, frac, running && !p.paused, wave, track);
                    dial::face(
                        ui,
                        dial_rect,
                        &dial::Face {
                            state: &state,
                            big: &big,
                            small,
                            color: fg,
                            big_color: if look.over { s.error } else { fg },
                            big_alpha: if p.paused { 0.55 } else { 1.0 },
                            pulse: look.over,
                        },
                    );
                }
            }
            ui.add_space(16.0);

            // The phase's title (it slides in when it changes) and the line under it.
            let (title, sub) = titles(v);
            if title != self.title {
                if !self.title.is_empty() {
                    self.title_at = now;
                }
                self.title = title.clone();
            }
            let t = ((now - self.title_at) / 0.4) as f32;
            let minimized = ctx.input(|i| i.viewport().minimized == Some(true));
            let (alpha, dy) = if t < 1.0 && !theme.reduced_motion && !minimized {
                ctx.request_repaint();
                let e = 1.0 - (1.0 - t.max(0.0)).powi(4);
                (e, 10.0 * (1.0 - e))
            } else {
                (1.0, 0.0)
            };
            centered(ui, &title, TypeRole::HeadlineMedium.style(), fg, alpha, dy);
            if !sub.is_empty() {
                ui.add_space(2.0);
                centered(ui, &sub, TypeRole::BodyLarge.style(), fg, 0.8, 0.0);
            }

            // The presses, at the bottom of a card at least 520 tall.
            let items = controls(v);
            let ctls: Vec<Ctl> = items.iter().map(|(_, c)| Ctl { key: c.key.clone(), label: c.label.clone(), icon: c.icon, look: c.look, big: c.big, slot: c.slot }).collect();
            let h = dial::height(ui, &ctls, ui.available_width());
            let used = ui.cursor().top() - top;
            ui.add_space((520.0 - 48.0 - used - h).max(16.0));
            let ctl_rect = Rect::from_min_size(ui.cursor().min, Vec2::new(ui.available_width(), h));
            let sig = ctls.iter().map(|c| format!("{}:{}:{:?}:{:?}:{:?}", c.key, c.label, c.look, c.big, c.slot)).collect::<Vec<_>>().join("|");
            let down_over = !self.ctl_sig.is_empty() && sig != self.ctl_sig && ui.input(|i| i.pointer.any_down()) && ui.rect_contains_pointer(ctl_rect);
            self.note_controls(sig, now, down_over);
            let shaken = self.shaken.clone();
            let card = look.colored.then_some((look.bg, look.fg));
            if let Some(i) = dial::controls(ui, &ctls, card, &|k| shaken.as_ref().filter(|(key, _)| key == k).map(|(_, t)| *t)) {
                let pointer_release = ui.input(|i| i.pointer.any_released());
                if self.take_control_click(items[i].0, &ctls[i].key, now, pointer_release) {
                    self.act(items[i].0, c, v);
                }
            }
        });
        let rect = resp.response.rect;
        ui.painter().set(back, Shape::Path(PathShape::convex_polygon(paint::rounded_rect_points(rect, Radii::all(radius)), bg, Stroke::NONE)));
        if look.over && !theme.reduced_motion && crate::widgets::awake(&ctx) {
            // Over its time the card breathes red (pauses when unfocused, like CSS `.still`).
            let k = 0.5 - 0.5 * ((now as f32) * std::f32::consts::TAU / 2.6).cos();
            let inner = rect.shrink(3.0);
            ui.painter().set(glow, Shape::Path(PathShape::closed_line(paint::rounded_rect_points(inner, Radii::all(radius - 3.0)), Stroke::new(6.0, s.error.gamma_multiply(0.35 * k)))));
            crate::widgets::repaint_in(&ctx, 1.0 / 30.0);
        }
    }

    fn note_controls(&mut self, sig: String, now: f64, down_over_controls: bool) {
        if sig != self.ctl_sig {
            // Only shield if a pointer press was already down directly over the buttons as they
            // changed, so a first click on a newly appeared button always registers.
            if !self.ctl_sig.is_empty() {
                self.ctl_changed_at = now;
                if down_over_controls {
                    self.shield_until = now + 0.5;
                }
            }
            self.ctl_sig = sig;
        }
    }

    fn take_control_click(&mut self, act: Act, key: &str, now: f64, pointer_release: bool) -> bool {
        // Skipping a break is always allowed (Undo brings the break back); otherwise block only
        // a stale pointer press that began before the buttons changed, never extending lockout.
        let skip = matches!(act, Act::StartNext);
        let stale_press = pointer_release && self.last_press_at <= self.ctl_changed_at;
        if !skip && now < self.shield_until && stale_press {
            self.shaken = Some((key.to_owned(), now));
            false
        } else {
            self.shield_until = 0.0;
            true
        }
    }

    fn act(&mut self, a: Act, c: &mut Ctx<'_>, v: &View) {
        let p = &v.phase;
        match a {
            Act::StartDay if v.can.night_start => self.night_open = true,
            Act::StartDay => c.run(|s| app::start_day(s, None)),
            Act::Single => self.single.open(),
            Act::Pause => c.run(app::pause),
            Act::Resume => c.run(app::resume),
            Act::StartNext => {
                let expect = p.kind.clone();
                // Skipping a break is one click; "Вернуть перерыв" takes it back for a while.
                let said = match p.kind.as_str() {
                    "break" => Some(tr("today_break_skipped")),
                    "lunch_break" => Some(tr("today_lunch_ended_early")),
                    _ => None,
                };
                match said {
                    Some(text) => c.run_undoable(
                        move |s| app::start_next(s, Some(expect)).map(|()| text.to_owned()),
                        10.0,
                        Undo {
                            label: tr("today_cancel"),
                            run: Box::new(|s| app::undo_skip(s).map(|()| tr("today_the_break_goes_on").to_owned())),
                        },
                    ),
                    None => c.run(move |s| app::start_next(s, Some(expect))),
                }
            }
            Act::Segment => self.segment.open(),
            Act::EndSegment => c.run(app::end_segment),
            Act::BackStart => c.run(app::back_start),
            Act::LayDown => {
                let text = format!("{}: {}{}", p.title, tr("today_lay_down_countdown_started"), if p.alarm { tr("today_alarm_at_the_end") } else { "" });
                c.run_say(move |s| app::lay_down(s).map(|()| text));
            }
            Act::Less | Act::More => {
                let minutes = if a == Act::More { p.minutes + 10 } else { p.minutes.saturating_sub(5) };
                let (name, from, tz) = (p.title.clone(), p.ends_at.unwrap_or(v.now) - i64::from(p.minutes) * MIN, c.snap.meta.tz_offset_min);
                c.run_say(move |s| {
                    let got = app::set_segment_minutes(s, minutes)?;
                    Ok(tr!("today_segment_until", name = name, time = hm(from + i64::from(got) * MIN, tz)))
                });
            }
            Act::Extend => c.run(|s| app::extend_ended(s, 10)),
            Act::ExtendBreak => {
                let text = tr!("day_the_break_is_longer", min = BREAK_EXTEND_MIN);
                c.run_say(move |s| app::extend_break(s).map(|()| text));
            }
            Act::Mode => {
                let stopwatch = !p.stopwatch;
                c.run_say(move |s| {
                    app::set_segment_mode(s, stopwatch)?;
                    Ok(if stopwatch { tr("today_untimed_a_stopwatch_no_end_reminders") } else { tr("today_counting_down_again") }.to_string())
                });
            }
            Act::Undo => c.run_say(|s| app::undo_skip(s).map(|()| tr("today_the_break_goes_on").to_owned())),
            Act::Finish => self.finish_open = true,
            Act::StopSingle => c.run(app::stop_single),
        }
    }

    /// "Блокировка включена / до 22:00 ▾ или до конца плана", an open access counting down, and
    /// the emergency button in the corner.
    fn lock_line(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View, fg: Color32, look: Look2) {
        let theme = Theme::get(ui.ctx());
        let s = theme.scheme;
        let lk = &v.lock;
        let tz = c.snap.meta.tz_offset_min;
        let left = lk.until.map(|u| mmss(u - v.now)).unwrap_or_default();
        let end = end_label(v);
        let end_btn = |label: String| if v.can.set_day_end { Piece::DayEnd(label) } else { Piece::Text(label) };
        let off_text = match (v.kind, v.time_off) {
            (DayKind::Off, Some(t)) => tr!("today_time_off_until_no_lock", to = format!("{} {}", t.to.format("%-d"), month_short(chrono_month(&t.to)))),
            (DayKind::Off, None) => tr("today_day_off_no_lock").to_owned(),
            _ => tr!("today_day_without_a_lock", kind = v.kind.label()),
        };
        let mut open = false;
        let mut when: Vec<Piece> = vec![];
        let (icon, mut text) = match lk.reason.as_str() {
            "study" => {
                when.push(end_btn(format!("{} {end}", tr("today_until"))));
                when.push(Piece::Text(format!(" {}", tr("today_or_until_the_plan_is_done"))));
                (Icon::Lock, tr("app_tray_lock_on").to_owned())
            }
            "single" => (Icon::Lock, tr("today_locked_for_the_timer").to_owned()),
            "focus" => {
                if let Some(f) = lk.focus_until {
                    when.push(Piece::Text(format!("{} {}", tr("today_until"), hm(f, tz))));
                }
                (Icon::Lock, tr("app_focus_lock").to_owned())
            }
            "autolock" => {
                when.push(Piece::Text(tr("today_until_start_day").to_owned()));
                (Icon::Lock, tr("app_autolock_on").to_owned())
            }
            "break_access" | "emergency" | "lunch_at_pc" | "segment_access" => {
                open = true;
                if !left.is_empty() {
                    when.push(Piece::Text(left.clone()));
                }
                let t = match lk.reason.as_str() {
                    "break_access" => tr("today_break_access_open").to_owned(),
                    "emergency" => tr("blocking_emergency_access").to_owned(),
                    "lunch_at_pc" => tr("today_lunch_at_the_pc_access_open").to_owned(),
                    _ => format!("{} — {}", v.phase.title, tr("today_access_open")),
                };
                (Icon::LockOpen, t)
            }
            "not_started" => {
                let t = if v.study_day && v.after_day_end {
                    tr!("today_no_lock_after", v = end)
                } else if v.study_day && v.autolock.as_ref().is_some_and(|a| !a.on) {
                    let al = v.autolock.as_ref().unwrap();
                    let mut s_line = tr!("today_the_lock_turns_on_at_or_with_start", time = al.time.clone());
                    let left_ms = al.at - v.now;
                    if left_ms > 0 && left_ms <= 3 * 60 * MIN {
                        s_line.push_str(&format!(" ({})", tr!("today_in_dur", dur = dur(left_ms))));
                    }
                    s_line
                } else if v.study_day {
                    tr("today_the_lock_turns_on_with_start").to_owned()
                } else {
                    off_text.clone()
                };
                if v.study_day && !v.after_day_end {
                    when.push(Piece::Text(format!("{} ", tr("today_and_holds"))));
                    when.push(end_btn(format!("{} {end}", tr("today_until"))));
                }
                (Icon::LockOpen, t)
            }
            "completed" => (Icon::LockOpen, tr("today_all_blocks_done_the_lock_is").to_owned()),
            "day_end" => {
                if v.started && v.can.extend_day_end {
                    when.push(end_btn(tr("today_bring_the_lock_back").to_owned()));
                }
                (Icon::LockOpen, tr!("today_no_lock_after", v = end))
            }
            "not_study_day" => (Icon::LockOpen, off_text.clone()),
            _ => (Icon::LockOpen, String::new()),
        };
        if let Some(f) = lk.focus_until.filter(|_| matches!(lk.reason.as_str(), "study" | "single" | "autolock")) {
            when.push(Piece::Text(format!(" · {} {}", tr("today_focus_until"), hm(f, tz))));
        }
        if !c.snap.meta.admin && lk.base {
            text += if cfg!(target_os = "linux") { tr("today_sites_are_not_blocked") } else { tr("today_no_administrator_rights") };
            open = true;
        }
        let emergency = lk.base && !matches!(lk.reason.as_str(), "emergency" | "break_access") && v.can.emergency;
        let end_access = lk.reason == "emergency";
        let color = if open && !look.inherit { s.error } else { fg };

        // Icon · text (and the line under it) · the button in the corner.
        let id = Id::new("cm-today-lockline");
        let w = ui.available_width();
        let close_label = tr("today_close_access");
        let sos_id = id.with("sos");
        let sos_label = tr("today_emergency");
        let sos_style = TypeStyle::new(13.0, 20.0, 600, 0.0);
        let sos_k = if emergency {
            let active = ui.ctx().read_response(sos_id).is_some_and(|r| r.hovered() || r.has_focus());
            anim::fraction(ui.ctx(), sos_id.with("open"), if active { 1.0 } else { 0.0 }, theme.motion.fast_spatial).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let sos_w = if emergency {
            let g = ui.painter().layout_job(sos_style.job(sos_label.to_owned(), Color32::WHITE));
            32.0 + (g.size().x + 6.0 + 14.0 + 2.0) * sos_k
        } else {
            0.0
        };
        let corner_w = if end_access { btn::width(ui, close_label, false, Big::M, Look::Text) + 8.0 } else if emergency { sos_w + 8.0 } else { 0.0 };
        let text_h: f32 = ui.ctx().data(|d| d.get_temp(id.with("h"))).unwrap_or(20.0);
        let row_h = text_h.max(40.0);
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, row_h), Sense::hover());
        let text_rect = Rect::from_min_size(Pos2::new(row.left() + 28.0, row.top() + (row_h - text_h) * 0.5), Vec2::new((w - 28.0 - corner_w).max(40.0), text_h + 200.0));
        let mut child = ui.new_child(UiBuilder::new().max_rect(text_rect).layout(Layout::top_down(Align::Min)));
        child.spacing_mut().item_spacing = Vec2::ZERO;
        let head = TypeStyle::new(14.0, 20.0, 600, 0.1);
        child.add(egui::Label::new(head.rich(&text, color)).wrap());
        if !when.is_empty() {
            let body = TypeStyle::new(14.0, 20.0, 400, 0.25);
            let soft = color.gamma_multiply(0.8);
            child.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::ZERO;
                for piece in &when {
                    match piece {
                        Piece::Text(t) => {
                            ui.add(egui::Label::new(body.rich(t, soft)).wrap());
                        }
                        Piece::DayEnd(t) => {
                            let r = when_button(ui, t, soft, body);
                            let tip = tr("today_todays_day_end_later_or_earlier");
                            let r = r.md3_tooltip(tip, None);
                            self.day_end_menu(&r, c, v, "cm-dayend-lock");
                        }
                    }
                }
            });
        }
        let measured = child.min_rect().height();
        if (measured - text_h).abs() > 0.5 {
            ui.ctx().data_mut(|d| d.insert_temp(id.with("h"), measured));
            ui.ctx().request_repaint();
        }
        let icon_rect = Rect::from_center_size(Pos2::new(row.left() + 10.0, row.center().y), Vec2::splat(20.0));
        icon.widget(true, color, 20.0).paint_at(ui, icon_rect);
        if end_access {
            let bw = corner_w - 8.0;
            let r = Rect::from_min_size(Pos2::new(row.right() - bw, row.center().y - 20.0), Vec2::new(bw, 40.0));
            let spec = Spec::new(id.with("close"), close_label, Big::M, Look::Text, btn::colors(Look::Text, &s, look.colored.then_some((look.bg, look.fg))));
            if btn::paint(ui, r, spec).clicked() {
                c.run(app::end_access);
            }
        } else if emergency && sos(ui, sos_id, Pos2::new(row.right(), row.top() + 4.0), &s, sos_k, &sos_style, sos_label) {
            self.emergency.open();
            self.emergency_from = Some(v.emergency_count);
        }
    }

    fn side(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        // A pause during the lock: what stays closed.
        if let Some(p) = v.pause.as_ref().filter(|_| v.lock.base) {
            card(ui, s.surface_container_low, Margin::symmetric(20, 16), |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.add(Icon::Pause.widget(true, s.on_surface, 24.0));
                    ui.vertical(|ui| {
                        ui.label(TypeRole::TitleMedium.style().rich(format!("{} {}", tr("mini_paused"), dur(p.paused_ms)), s.on_surface));
                        let note = match (c.snap.meta.break_access && v.lock.focus_until.is_none(), c.snap.meta.break_access_parts) {
                            (true, true) => tr("today_on_a_pause_blocked_things_stay"),
                            (true, false) => tr("today_blocked_things_stay_closed_on_a"),
                            (false, _) => tr("today_blocked_things_stay_closed_during_a"),
                        };
                        ui.add(egui::Label::new(TypeRole::BodyMedium.style().rich_para(note, s.on_surface_variant)).wrap());
                    });
                });
            });
            ui.add_space(GAP);
        }
        // The line for a closed block, when the card was dismissed.
        if let Some(pn) = &v.pending_note {
            if self.note_for != Some(pn.block) {
                self.note_for = Some(pn.block);
                self.note.clear();
            }
            let block = pn.block;
            card(ui, s.surface_container_low, Margin::symmetric(20, 16), |ui| {
                ui.label(TypeRole::TitleMedium.style().rich(tr!("today_closed", name = pn.name), s.on_surface));
                ui.add_space(12.0);
                let out = TextField::new(&mut self.note, tr("today_what_was_boring_what_distracted_you")).outlined().id_salt("cm-note").show(ui);
                ui.add_space(12.0);
                let save_l = tr("overlay_save");
                let skip_l = tr("overlay_skip");
                let ws = btn::width(ui, save_l, true, Big::M, Look::Tonal);
                let wk = btn::width(ui, skip_l, false, Big::M, Look::Text);
                let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
                let save = btn::paint(ui, Rect::from_min_size(row.min, Vec2::new(ws, 40.0)), Spec::new(Id::new("cm-note-save"), save_l, Big::M, Look::Tonal, btn::colors(Look::Tonal, &s, None)).icon(Icon::Check)).clicked() || out.submitted;
                let skip = btn::paint(ui, Rect::from_min_size(row.min + Vec2::new(ws + 12.0, 0.0), Vec2::new(wk, 40.0)), Spec::new(Id::new("cm-note-skip"), skip_l, Big::M, Look::Text, btn::colors(Look::Text, &s, None))).clicked();
                if save || skip {
                    let note = (save && !self.note.trim().is_empty()).then(|| self.note.trim().to_owned());
                    if note.is_some() {
                        c.run_say(move |s| app::set_block_note(s, block, note).map(|()| tr("today_line_saved_to_the_block").to_owned()));
                    } else {
                        c.run(move |s| app::set_block_note(s, block, None));
                    }
                }
            });
            ui.add_space(GAP);
        } else {
            self.note_for = None;
        }
        self.plan_card(ui, c, v);
    }

    fn plan_card(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let theme = Theme::get(ui.ctx());
        let s = theme.scheme;
        let now = ui.input(|i| i.time);
        card(ui, s.surface_container_low, Margin { left: 8, right: 8, top: 20, bottom: 12 }, |ui| {
            // The head: title, today's kind, "Изменить"; the study done; the day end.
            let head = ui.available_width() - 32.0;
            ui.horizontal(|ui| {
                ui.add_space(16.0);
                ui.vertical(|ui| {
                    ui.set_width(head);
                    ui.spacing_mut().item_spacing = Vec2::ZERO;
                    self.plan_head(ui, c, v, head);
                    if !v.blocks.is_empty() {
                        ui.add_space(8.0);
                        ui.label(TypeStyle::new(14.0, 20.0, 600, 0.1).rich(tr!("today_of_of_study", work_ms = dur(v.work_ms), planned_ms = dur(v.planned_ms)), s.on_surface_variant));
                        ui.add_space(8.0);
                        let f = if v.planned_ms > 0 { v.work_ms as f32 / v.planned_ms as f32 } else { 0.0 };
                        linear(ui, Id::new("cm-plan-total"), f, head);
                    }
                    ui.add_space(12.0);
                    self.day_end_row(ui, c, v, head);
                });
            });
            ui.add_space(12.0);
            if v.blocks.is_empty() {
                ui.horizontal(|ui| {
                    ui.add_space(16.0);
                    ui.vertical(|ui| {
                        ui.add_space(8.0);
                        ui.label(TypeRole::BodyMedium.style().rich(tr("today_todays_plan_is_empty"), s.on_surface_variant));
                        ui.add_space(12.0);
                        let l = tr("today_make_a_plan");
                        let w = btn::width(ui, l, true, Big::M, Look::Tonal);
                        let (r, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
                        if btn::paint(ui, r, Spec::new(Id::new("cm-make-plan"), l, Big::M, Look::Tonal, btn::colors(Look::Tonal, &s, None)).icon(Icon::Add)).clicked() {
                            *c.navigate = Some(Route::Plan);
                        }
                        ui.add_space(12.0);
                    });
                });
            }
            // Blocks that were just done flash once.
            self.done_before.resize(v.blocks.len(), false);
            self.done_at.resize(v.blocks.len(), -10.0);
            for (i, b) in v.blocks.iter().enumerate() {
                if b.done && !self.done_before[i] && self.drawn {
                    self.done_at[i] = now;
                }
                self.done_before[i] = b.done;
                block_row(ui, i, b, now - self.done_at[i], &s);
            }
        });
    }

    /// "План дня" · the kind chip · "Изменить", the chip and the button at the right end.
    fn plan_head(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View, w: f32) {
        let s = Theme::get(ui.ctx()).scheme;
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, 40.0), Sense::hover());
        let edit = tr("today_edit");
        let ew = btn::width(ui, edit, false, Big::M, Look::Text);
        let er = Rect::from_min_size(Pos2::new(row.right() - ew, row.top()), Vec2::new(ew, 40.0));
        if btn::paint(ui, er, Spec::new(Id::new("cm-plan-edit"), edit, Big::M, Look::Text, btn::colors(Look::Text, &s, None))).clicked() {
            *c.navigate = Some(Route::Plan);
        }
        let chip_w = kind_chip_width(ui, v.kind);
        let cr = Rect::from_min_size(Pos2::new(er.left() - 8.0 - chip_w, row.center().y - 16.0), Vec2::new(chip_w, 32.0));
        let chip = kind_chip(ui, cr, v.kind);
        let tip = if v.can.lighter_kind { tr("today_todays_day_type_its_own_plan") } else { tr("today_during_study_the_day_can_only") };
        let chip = chip.md3_tooltip(tip, None);
        let mut menu = Menu::new("cm-kind").group_label(tr("today_day_type"));
        for k in DayKind::ALL {
            let lighter = rank(k) < rank(v.kind);
            let p = c.cfg.profile(k);
            let sub = study_time(&p.plan) + if p.block { "" } else { tr("log_no_lock") };
            menu = menu.item(MenuItem::new(k.label()).icon(kind_icon(k)).shortcut(sub).selected(k == v.kind).enabled(!lighter || v.can.lighter_kind));
        }
        if let Some(i) = menu.attach(&chip) {
            let kind = DayKind::ALL[i];
            if kind != v.kind {
                c.run_say(move |s| {
                    app::set_day_kind(s, kind)?;
                    Ok(tr!("today_today_is_a_day", kind = kind.label().to_lowercase()))
                });
            }
        }
        // The title takes what is left, cut short when it doesn't fit.
        let style = TypeRole::TitleLarge.style();
        let mut job = LayoutJob::single_section(tr("main_day_plan").to_owned(), style.text_format(s.on_surface));
        job.wrap.max_width = (cr.left() - 8.0 - row.left()).max(20.0);
        job.wrap.max_rows = 1;
        job.wrap.break_anywhere = true;
        let g = ui.painter().layout_job(job);
        ui.painter().galley(Pos2::new(row.left(), row.center().y - g.size().y * 0.5), g, s.on_surface);
    }

    /// "⏰ Конец дня 22:00 · обычно 23:00 / План влезает…" and "Изменить".
    fn day_end_row(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View, w: f32) {
        let s = Theme::get(ui.ctx()).scheme;
        let change = tr("today_change");
        let bw = if v.can.set_day_end { btn::width(ui, change, false, Big::M, Look::Text) } else { 0.0 };
        let text_w = (w - 32.0 - bw - 8.0).max(60.0);
        let body = TypeStyle::new(14.0, 20.0, 400, 0.25);
        let strong = TypeStyle::new(14.0, 20.0, 600, 0.25);
        let mut job = LayoutJob::default();
        job.append(&format!("{} ", tr("dialog_day_end")), 0.0, body.text_format(s.on_surface_variant));
        job.append(&end_label(v), 0.0, strong.text_format(s.on_surface));
        if v.day_end_changed {
            job.append(&format!(" · {} {}", tr("today_usually"), v.day_end_base), 0.0, body.text_format(s.on_surface_variant));
        }
        let f = &v.forecast;
        if v.mode == Mode::Plan && !v.completed && f.work_left_ms > 0 && !v.after_day_end {
            let (t, col) = if f.fits { (tr!("today_the_plan_fits_to_spare", margin_ms = dur(f.margin_ms)), s.primary) } else { (tr!("today_the_plan_is_too_long", f = dur(-f.margin_ms)), s.error) };
            let eta = tr!("today_finish_around", time = hm(f.finish_at, c.snap.meta.tz_offset_min));
            job.append(&format!("\n{t} · {eta}"), 0.0, body.text_format(col));
        }
        job.wrap.max_width = text_w;
        let g = ui.painter().layout_job(job);
        let h = g.size().y.max(40.0);
        let (row, _) = ui.allocate_exact_size(Vec2::new(w, h), Sense::hover());
        Icon::Alarm.widget(false, s.on_surface_variant, 24.0).paint_at(ui, Rect::from_center_size(Pos2::new(row.left() + 12.0, row.center().y), Vec2::splat(24.0)));
        let shift = para_shift(ui.ctx(), &body.text_format(s.on_surface));
        ui.painter().galley(Pos2::new(row.left() + 32.0, row.center().y - g.size().y * 0.5 + shift), g, s.on_surface);
        if v.can.set_day_end {
            let r = Rect::from_min_size(Pos2::new(row.right() - bw, row.center().y - 20.0), Vec2::new(bw, 40.0));
            let b = btn::paint(ui, r, Spec::new(Id::new("cm-dayend-change"), change, Big::M, Look::Text, btn::colors(Look::Text, &s, None)));
            self.day_end_menu(&b, c, v, "cm-dayend-plan");
        }
    }

    /// "до 22:30 / до 23:00 / до 00:00 ночи / Другое время…" for today's day end.
    fn day_end_menu(&mut self, anchor: &egui::Response, c: &mut Ctx<'_>, v: &View, id: &str) {
        const MAX: u32 = 26 * 60;
        let mut opts: Vec<u32> = vec![];
        if v.can.extend_day_end {
            let base = v.day_end_min.max(v.now_min);
            for add in [30, 60, 120] {
                let m = (base + add).div_ceil(5) * 5;
                if m <= MAX && m > v.day_end_min && !opts.contains(&m) {
                    opts.push(m);
                }
            }
        }
        let hhmm = |m: u32| format!("{:02}:{:02}", m / 60 % 24, m % 60);
        let night = |m: u32| if m >= 1440 { tr("settings_night") } else { "" };
        let plus = |d: u32| {
            let mut t = String::from("+");
            if d >= 60 {
                t += &format!("{} {}", d / 60, tr("ui_h"));
            }
            if d % 60 > 0 {
                t += &format!("{}{} {}", if d >= 60 { " " } else { "" }, d % 60, tr("overlay_min"));
            }
            t
        };
        let title = if v.after_day_end { tr("today_bring_the_lock_back_until") } else { tr("today_todays_day_end") };
        let mut menu = Menu::new(id).group_label(title);
        for &m in &opts {
            menu = menu.item(MenuItem::new(format!("{} {}{}", tr("today_until"), hhmm(m), night(m))).icon(Icon::Schedule).shortcut(plus(m - v.day_end_min)));
        }
        menu = menu.item(MenuItem::new(tr("today_other_time")).icon(Icon::Edit));
        if let Some(i) = menu.attach(anchor) {
            if let Some(&m) = opts.get(i) {
                let text = tr!("today_studying_today_until", choice = hhmm(m)) + night(m);
                c.run_say(move |s| {
                    app::extend_day_end(s, m)?;
                    Ok(text)
                });
            } else {
                self.day_end.open(v);
            }
        }
    }

    /// Closing a block early, on the minutes worked: the numbers first, then a 3-second hold.
    fn finish_dialog(&mut self, ctx: &egui::Context, c: &mut Ctx<'_>, v: &View) {
        let i = v.phase.block.or(v.blocks.iter().position(|b| b.current));
        let Some((i, b)) = i.and_then(|i| v.blocks.get(i).map(|b| (i, b))) else {
            self.finish_open = false;
            self.finish_was_open = false;
            return;
        };
        let theme = Theme::get(ctx);
        let s = theme.scheme;
        // Whole minutes, rounded down: the backend closes on exactly this.
        let to = (b.work_ms / MIN).max(1);
        let cut = (i64::from(b.minutes) - to).max(0);
        let name = b.name.clone();
        let next = next_after(v, i);
        let just_opened = self.finish_open && !self.finish_was_open;
        let mut open = self.finish_open;
        let enabled = open;
        let mut done = false;
        let mut cancel = false;
        let out = nikgob_md3e::components::Dialog::new("cm-finish", format!("{}{}{}", tr("dialog_close"), name, tr("dialog_now"))).show_with(ctx, &mut open, |ui| {
            ui.add_space(16.0);
            let body_l = TypeRole::BodyLarge.style();
            let mut job = LayoutJob::default();
            job.append(&format!("{} ", tr("dialog_worked")), 0.0, body_l.text_format(s.on_surface));
            job.append(&format!("{} {} {} {}", crate::widgets::dec(b.work_ms as f64 / MIN as f64, 1), tr("dialog_of"), b.minutes, tr("overlay_min")), 0.0, body_l.with_weight(600).text_format(s.on_surface));
            job.append(".", 0.0, body_l.text_format(s.on_surface));
            wrapped(ui, job);
            ui.add_space(12.0);
            let body = TypeRole::BodyMedium.style();
            let mut job = LayoutJob::default();
            job.append(&tr!("dialog_the_blocks_plan_becomes_min", to = to), 0.0, body.text_format(s.on_surface_variant));
            if cut > 0 {
                job.append(" — ", 0.0, body.text_format(s.on_surface_variant));
                job.append(&format!("{cut} {}", tr("overlay_min")), 0.0, body.with_weight(600).text_format(s.on_surface_variant));
                job.append(&format!(" {}", tr("dialog_not_worked_leave_the_plan")), 0.0, body.text_format(s.on_surface_variant));
            }
            job.append(&format!(". {next}. {}", tr("dialog_this_goes_to_the_log")), 0.0, body.text_format(s.on_surface_variant));
            wrapped(ui, job);
            ui.add_space(24.0);
            let (no, hold) = (tr("dialog_no_keep_working"), tr("dialog_hold_3_s_close"));
            let (wn, wh) = (btn::width(ui, no, false, Big::M, Look::Text), btn::width(ui, hold, true, Big::M, Look::Tonal));
            let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
            let hr = Rect::from_min_size(Pos2::new(row.right() - wh, row.top()), Vec2::new(wh, 40.0));
            let nr = Rect::from_min_size(Pos2::new(hr.left() - 8.0 - wn, row.top()), Vec2::new(wn, 40.0));
            cancel = btn::paint(ui, nr, Spec::new(Id::new("cm-finish-no"), no, Big::M, Look::Text, btn::colors(Look::Text, &s, None)).enabled(enabled)).clicked();
            done = btn::hold(ui, hr, Spec::new(Id::new("cm-finish-hold"), hold, Big::M, Look::Tonal, btn::colors(Look::Tonal, &s, None)).icon(Icon::Check).enabled(enabled).focus(just_opened), 3.0, s.primary);
        });
        if just_opened {
            ctx.request_repaint();
        }
        if self.finish_open && done {
            let n = name.clone();
            c.run_say(move |s| {
                app::finish_block(s, Some(n))?;
                Ok(tr("today_block_closed_at_the_time_worked").to_owned())
            });
        }
        if done || cancel || out.dismissed {
            open = false;
        }
        self.finish_open = open;
        self.finish_was_open = open;
    }

    /// A start at night takes a hold, so one stray click doesn't start the day.
    fn night_dialog(&mut self, ctx: &egui::Context, c: &mut Ctx<'_>, v: &View) {
        let s = Theme::get(ctx).scheme;
        let just_opened = self.night_open && !self.night_was_open;
        let mut open = self.night_open;
        let enabled = open;
        let mut done = false;
        let mut cancel = false;
        let sec = v.night_hold_sec.max(1);
        let out = nikgob_md3e::components::Dialog::new("cm-night", tr("dialog_start_the_day_at_night")).supporting(tr("dialog_its_night_now_the_study")).show_with(ctx, &mut open, |ui| {
            ui.add_space(24.0);
            let (no, hold) = (tr("ui_cancel"), tr!("dialog_hold_s_start", s = sec));
            let (wn, wh) = (btn::width(ui, no, false, Big::M, Look::Text), btn::width(ui, &hold, true, Big::M, Look::Tonal));
            let (row, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 40.0), Sense::hover());
            let hr = Rect::from_min_size(Pos2::new(row.right() - wh, row.top()), Vec2::new(wh, 40.0));
            let nr = Rect::from_min_size(Pos2::new(hr.left() - 8.0 - wn, row.top()), Vec2::new(wn, 40.0));
            cancel = btn::paint(ui, nr, Spec::new(Id::new("cm-night-no"), no, Big::M, Look::Text, btn::colors(Look::Text, &s, None)).enabled(enabled)).clicked();
            done = btn::hold(ui, hr, Spec::new(Id::new("cm-night-hold"), &hold, Big::M, Look::Tonal, btn::colors(Look::Tonal, &s, None)).icon(Icon::Play).enabled(enabled).focus(just_opened), sec as f32, s.primary);
        });
        if just_opened {
            ctx.request_repaint();
        }
        if self.night_open && done {
            c.run(|s| app::start_day(s, Some(true)));
        }
        if done || cancel || out.dismissed {
            open = false;
        }
        self.night_open = open;
        self.night_was_open = open;
    }
}

/// A paragraph laid out from `job`, wrapped to the width.
fn wrapped(ui: &mut Ui, mut job: LayoutJob) {
    job.wrap.max_width = ui.available_width();
    let shift = job.sections.first().map_or(0.0, |s| para_shift(ui.ctx(), &s.format));
    let g = ui.painter().layout_job(job);
    let (r, _) = ui.allocate_exact_size(g.size(), Sense::hover());
    ui.painter().galley(r.min + Vec2::new(0.0, shift), g, Color32::PLACEHOLDER);
}

/// A rounded surface (the web's `.surface`: 28 corners) with its own padding.
fn card(ui: &mut Ui, fill: Color32, margin: Margin, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(fill).corner_radius(egui::CornerRadius::same(28)).inner_margin(margin).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing = Vec2::ZERO;
        add(ui);
    });
}

/// The day end inside the lock line: reads as text with a dotted underline, opens the menu.
fn when_button(ui: &mut Ui, text: &str, color: Color32, style: TypeStyle) -> egui::Response {
    let g = ui.painter().layout_job(style.job(text.to_owned(), color));
    let size = Vec2::new(g.size().x + 2.0 + 18.0, 20.0);
    let id = ui.next_auto_id();
    let (rect, _) = ui.allocate_exact_size(size, Sense::hover());
    let mut hit = rect.expand2(Vec2::new(((48.0 - size.x) * 0.5).max(0.0), ((48.0 - size.y) * 0.5).max(0.0)));
    hit.max.x = hit.max.x.min(ui.max_rect().right());
    let resp = btn::click_interact(ui, hit, id);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, text));
    let focused = resp.has_focus() && ui.ctx().memory(|m| m.focused() == Some(id));
    let pill = rect.expand2(Vec2::new(4.0, 2.0));
    let p = ui.painter();
    if resp.hovered() || focused {
        p.rect_filled(pill, 8.0, color.gamma_multiply(0.1));
    }
    if focused {
        paint::focus_ring(p, pill, Radii::all(8.0), Theme::get(ui.ctx()).scheme.secondary);
    }
    let base = rect.left_center();
    let gw = g.size().x;
    p.galley(Pos2::new(base.x, rect.center().y - g.size().y * 0.5), g, color);
    // A dotted underline 4 px under the text.
    let y = rect.bottom() + 2.0;
    let mut x = base.x;
    while x < base.x + gw {
        p.circle_filled(Pos2::new(x + 0.5, y), 0.6, color.gamma_multiply(0.55));
        x += 3.0;
    }
    let open = ui.ctx().data(|d| d.get_temp::<bool>(resp.id.with("md3e-menu-open"))).unwrap_or(false);
    caret(ui, Pos2::new(rect.right() - 9.0, rect.center().y), resp.id, open, color.gamma_multiply(0.7));
    resp
}

/// The small triangle of a control that opens a menu: it turns over while the menu is open.
fn caret(ui: &Ui, center: Pos2, id: Id, open: bool, color: Color32) {
    let theme = Theme::get(ui.ctx());
    let k = anim::fraction(ui.ctx(), id.with("caret"), if open { 1.0 } else { 0.0 }, theme.motion.fast_spatial);
    Icon::Expand.widget(false, color, 18.0).rotate(std::f32::consts::PI * k, Vec2::splat(0.5)).paint_at(ui, Rect::from_center_size(center, Vec2::splat(18.0)));
}

/// The emergency button in the corner: a quiet icon that unfolds into a labelled red pill under
/// hover or focus. `right_top`: its top-right corner. True when clicked.
fn sos(ui: &mut Ui, id: Id, right_top: Pos2, s: &ColorScheme, k: f32, style: &TypeStyle, label: &str) -> bool {
    let rest = lerp_color(s.on_surface_variant, s.error, 0.7).gamma_multiply(0.7);
    let content = lerp_color(rest, s.on_error_container, k);
    let g = ui.painter().layout_job(style.job(label.to_owned(), content.gamma_multiply(k)));
    let w = 32.0 + (g.size().x + 6.0 + 14.0 + 2.0) * k;
    let rect = Rect::from_min_max(Pos2::new(right_top.x - w, right_top.y), Pos2::new(right_top.x, right_top.y + 32.0));
    let hit = rect.expand2(Vec2::new(((48.0 - w) * 0.5).max(0.0), 8.0));
    let resp = btn::click_interact(ui, hit, id);
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, label));
    if k > 0.01 {
        ui.painter().rect_filled(rect, 16.0, s.error_container.gamma_multiply(k));
    }
    Icon::Warning.widget(true, content, 20.0).paint_at(ui, Rect::from_center_size(Pos2::new(rect.left() + 6.0 + 2.0 * k + 10.0, rect.center().y), Vec2::splat(20.0)));
    if k > 0.05 {
        ui.painter().with_clip_rect(rect).galley(Pos2::new(rect.left() + 8.0 + 20.0 + 6.0, rect.center().y - g.size().y * 0.5), g, content);
    }
    if resp.has_focus() && ui.ctx().memory(|m| m.focused() == Some(id)) {
        paint::focus_ring(ui.painter(), rect, Radii::all(16.0), s.secondary);
    }
    resp.clicked()
}

fn kind_icon(k: DayKind) -> Icon {
    match k {
        DayKind::Full => Icon::Bolt,
        DayKind::Light => Icon::Eco,
        DayKind::Off => Icon::Weekend,
    }
}

fn chip_style() -> TypeStyle {
    TypeStyle::new(13.0, 20.0, 600, 0.1)
}

fn kind_chip_width(ui: &Ui, k: DayKind) -> f32 {
    let g = ui.painter().layout_job(chip_style().job(k.label().to_owned(), Color32::WHITE));
    10.0 + 18.0 + 6.0 + g.size().x + 6.0 + 18.0 + 6.0
}

/// Today's kind next to the plan's title: its icon, its name and a caret; it opens the kinds.
fn kind_chip(ui: &mut Ui, rect: Rect, k: DayKind) -> egui::Response {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let s = theme.scheme;
    let id = Id::new("cm-kind-chip");
    let hit = rect.expand2(Vec2::new(((48.0 - rect.width()) * 0.5).max(0.0), ((48.0 - rect.height()) * 0.5).max(0.0)));
    let resp = btn::click_interact(ui, hit, id);
    let open = ctx.data(|d| d.get_temp::<bool>(id.with("md3e-menu-open"))).unwrap_or(false);
    let (bg, fg, icon_c, border) = match k {
        DayKind::Full => (tint(&s, 0.22), s.on_surface, s.primary, Color32::TRANSPARENT),
        DayKind::Light => (tint(&s, 0.09), s.on_surface, s.on_surface, Color32::TRANSPARENT),
        DayKind::Off => (Color32::TRANSPARENT, s.on_surface_variant, s.on_surface_variant, s.outline_variant),
    };
    let bg = anim::color(&ctx, id.with("bg"), bg, theme.motion.default_effects);
    let r = anim::f32(&ctx, id.with("r"), if open { 16.0 } else { 8.0 }, theme.motion.fast_spatial);
    let press = anim::fraction(&ctx, id.with("press"), if resp.is_pointer_button_down_on() { 1.0 } else { 0.0 }, theme.motion.fast_spatial);
    let rr = Rect::from_center_size(rect.center(), rect.size() * (1.0 - 0.05 * press));
    paint::container(ui.painter(), rr, Radii::all(r), bg, if border.a() > 0 { Stroke::new(1.0, border) } else { Stroke::NONE });
    paint::state_layer(ui.painter(), rr, Radii::all(r), fg, if resp.hovered() { 0.08 } else { 0.0 });
    if resp.has_focus() && ctx.memory(|m| m.focused() == Some(id)) {
        paint::focus_ring(ui.painter(), rr, Radii::all(r), s.secondary);
    }
    let mut x = rr.left() + 10.0;
    kind_icon(k).widget(true, icon_c, 18.0).paint_at(ui, Rect::from_min_size(Pos2::new(x, rr.center().y - 9.0), Vec2::splat(18.0)));
    x += 18.0 + 6.0;
    let g = ui.painter().layout_job(chip_style().job(k.label().to_owned(), fg));
    let gw = g.size().x;
    ui.painter().galley(Pos2::new(x, rr.center().y - g.size().y * 0.5), g, fg);
    x += gw + 6.0;
    caret(ui, Pos2::new(x + 9.0, rr.center().y), id, open, fg.gamma_multiply(0.75));
    resp
}

/// One row of today's plan: status, name, "45 из 90 мин · часть 2/2", and a bar under it.
fn block_row(ui: &mut Ui, i: usize, b: &clockmanage_core::view::BlockView, since_done: f64, s: &ColorScheme) {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let brk = b.kind == ItemKind::Break;
    let bar = !brk;
    let h = 12.0 + 24.0 + if bar { 8.0 } else { 0.0 } + 12.0;
    let (rect, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), h), Sense::hover());
    let id = Id::new(("cm-block", i));
    let flash = (since_done / 1.2) as f32;
    let mut fill = if b.current { tint(s, 0.22) } else { Color32::TRANSPARENT };
    if (0.0..1.0).contains(&flash) && !theme.reduced_motion && ctx.input(|i| i.viewport().minimized != Some(true)) {
        fill = lerp_color(s.primary_container, fill, flash);
        ctx.request_repaint();
    }
    let fill = anim::color(&ctx, id.with("bg"), fill, theme.motion.default_effects);
    if fill.a() > 0 {
        ui.painter().rect_filled(rect, 16.0, fill);
    }
    let line_y = rect.top() + 12.0 + 12.0;
    // The status: ✓, a coffee cup for a segment, a ring (filled for the current block).
    let st = Pos2::new(rect.left() + 16.0 + 12.0, line_y);
    let st_col = if brk { s.tertiary } else if b.done { s.primary } else { s.on_surface_variant };
    if b.done || brk {
        let icon = if b.done { Icon::Check } else { Icon::Coffee };
        icon.widget(true, st_col, 20.0).paint_at(ui, Rect::from_center_size(st, Vec2::splat(20.0)));
    } else if b.current {
        ui.painter().circle_filled(st, 6.0, st_col);
    } else {
        ui.painter().circle_stroke(st, 5.0, Stroke::new(2.0, st_col));
    }
    let name_x = rect.left() + 16.0 + 24.0 + 16.0;
    let right = rect.right() - 16.0;
    let meta = if brk {
        let st = if b.done {
            if b.started { tr("plan_done") } else { tr("today_skipped") }
        } else if b.started {
            tr("stats_running")
        } else if b.queued {
            tr("today_queued")
        } else {
            tr("today_segment")
        };
        format!("{} {} · {}", b.minutes, tr("overlay_min"), st)
    } else {
        let st = if b.done { tr("today_done").to_string() } else { format!("{} {}/{}", tr("today_part"), (b.parts_done + 1).min(b.parts), b.parts) };
        format!("{} {} {} {} · {}", b.work_ms / MIN, tr("dialog_of"), b.minutes, tr("overlay_min"), st)
    };
    let quiet = brk || b.done;
    let meta_col = if b.current { s.on_surface.gamma_multiply(0.85) } else { s.on_surface_variant };
    let mg = ui.painter().layout_job(TypeStyle::new(14.0, 20.0, 400, 0.25).job(meta, meta_col));
    let mw = mg.size().x;
    ui.painter().galley(Pos2::new(right - mw, line_y - mg.size().y * 0.5), mg, meta_col);
    let name_col = if quiet { s.on_surface_variant } else { s.on_surface };
    let name_max_w = (right - mw - 16.0 - name_x).max(20.0);
    let mut job = LayoutJob::single_section(b.name.clone(), TypeStyle::new(16.0, 24.0, if brk { 500 } else { 600 }, 0.15).text_format(name_col));
    job.wrap = egui::text::TextWrapping::truncate_at_width(name_max_w);
    let ng = ui.painter().layout_job(job);
    let name_pos = Pos2::new(name_x, line_y - ng.size().y * 0.5);
    if ng.elided {
        let nr = Rect::from_min_size(Pos2::new(name_x, rect.top() + 8.0), Vec2::new(name_max_w, 30.0));
        ui.interact(nr, id.with("name-tip"), Sense::hover()).md3_tooltip(&b.name, None);
    }
    ui.painter().galley(name_pos, ng, name_col);
    if bar {
        let r = Rect::from_min_max(Pos2::new(name_x, line_y + 12.0 + 4.0), Pos2::new(right, line_y + 12.0 + 8.0));
        let f = b.work_ms as f32 / (f64::from(b.minutes.max(1)) * 60_000.0) as f32;
        linear_at(ui, r, id.with("bar"), f, s);
    }
}

fn chrono_month(d: &clockmanage_core::chrono::NaiveDate) -> u32 {
    clockmanage_core::chrono::Datelike::month(d)
}

fn rank(k: DayKind) -> u8 {
    match k {
        DayKind::Off => 0,
        DayKind::Light => 1,
        DayKind::Full => 2,
    }
}

/// The study time of a profile's plan: "5 ч 30 мин" (segments like lunch aren't study).
fn study_time(plan: &[clockmanage_core::day::PlanBlock]) -> String {
    if plan.is_empty() {
        return tr("ui_no_plan").into();
    }
    let total: u32 = plan.iter().filter(|b| b.kind.is_study()).map(|b| b.minutes).sum();
    dur(i64::from(total) * MIN)
}

pub fn end_label(v: &View) -> String {
    format!("{}{}", v.day_end, if v.day_end_next_day { tr("settings_night") } else { "" })
}

/// What comes after closing block `i`: the end of the day, a planned segment or the break.
fn next_after(v: &View, i: usize) -> String {
    if !v.blocks.iter().enumerate().any(|(j, x)| j != i && !x.done && x.kind != ItemKind::Break) {
        return tr("dialog_next_the_end_of_the_day").to_owned();
    }
    match v.blocks.iter().enumerate().find(|(j, x)| *j > i && !x.done) {
        Some((_, n)) if n.kind == ItemKind::Break => tr!("dialog_next_name", name = n.name),
        _ => tr("dialog_next_the_break_between_blocks").to_owned(),
    }
}

/// The picture in the dial between timers (the web shows it instead of the ring).
fn art_of(v: &View) -> Option<art::Art> {
    match v.phase.kind.as_str() {
        "await" => Some(art::Art::Await),
        "lunch" => Some(art::Art::Lunch),
        // A flag or a trophy: one per day, not a new one each time the screen opens.
        "done" => Some(art::Art::Day(v.date.bytes().fold(0u8, |a, b| a.wrapping_add(b)) % 2 == 1)),
        "idle" if !v.started && v.mode != Mode::Single => Some(if v.study_day { art::Art::Idle } else { art::Art::Rest }),
        _ => None,
    }
}

/// (fraction of the ring, the wave moves, the big text, a smaller big text, the line over it).
fn dial_of(v: &View) -> (f32, bool, String, bool, String) {
    let p = &v.phase;
    match p.kind.as_str() {
        "work" | "break" | "lunch_break" => {
            let frac = if p.dur_ms > 0 { p.elapsed_ms as f32 / p.dur_ms as f32 } else { 0.0 };
            let state = if p.paused { tr("today_paused") } else if p.kind == "work" { tr("log_work") } else { tr("log_break") };
            (frac, p.running, mmss(p.remaining_ms), false, state.into())
        }
        "segment" => {
            let over = p.remaining_ms < 0;
            if p.stopwatch {
                // Untimed: counts up; the ring fills to the usual length and stays full.
                let frac = if p.dur_ms > 0 { (p.elapsed_ms as f32 / p.dur_ms as f32).min(1.0) } else { 0.0 };
                let state = if over { tr("today_untimed_longer_than_usual") } else { tr("mini_untimed") };
                return (frac, true, mmss(p.elapsed_ms), false, state.into());
            }
            let frac = if over { 1.0 } else { p.elapsed_ms as f32 / p.dur_ms.max(1) as f32 };
            let big = if over { format!("+{}", mmss(-p.remaining_ms)) } else { mmss(p.remaining_ms) };
            let state = if p.prep {
                if over { tr("mini_time_to_lie_down") } else { tr("mini_getting_ready") }
            } else if over {
                tr("mini_over")
            } else if p.alarm {
                tr("today_nap_alarm")
            } else {
                tr("today_segment")
            };
            (frac, !over, big, false, state.into())
        }
        _ => {
            let big = if v.planned_ms > 0 { dur(v.planned_ms) } else { "—".into() };
            let state = if v.mode == Mode::Single { "" } else { tr("today_planned") };
            (0.0, false, big, true, state.into())
        }
    }
}

/// The phase's title and the line under it.
fn titles(v: &View) -> (String, String) {
    let p = &v.phase;
    match p.kind.as_str() {
        "await" => (p.title.clone(), format!("{} · {} {}", p.subtitle, tr("today_waiting"), mmss(p.waiting_ms))),
        "lunch" => (p.title.clone(), format!("{} {}", tr("today_lunch_without_a_timer"), mmss(p.elapsed_ms))),
        "done" => (p.title.clone(), tr!("today_of_study", work_ms = dur(v.work_ms))),
        "idle" => {
            let title = if v.started {
                p.title.clone()
            } else if v.study_day {
                tr("today_ready_to_start").into()
            } else if v.time_off.is_some() && v.kind == DayKind::Off {
                tr("settings_time_off").into()
            } else {
                tr("config_day_off").into()
            };
            let sub = if v.started {
                String::new()
            } else if v.blocks.is_empty() {
                tr("today_add_blocks_to_the_plan").into()
            } else {
                let names = v.blocks.iter().filter(|b| b.kind != ItemKind::Break).map(|b| b.name.clone()).collect::<Vec<_>>().join(" · ");
                format!("{} · {}", tr!("today_planned_of_study", planned_ms = dur(v.planned_ms)), names)
            };
            (title, sub)
        }
        _ => (p.title.clone(), p.subtitle.clone()),
    }
}

/// One press: what it does, how it looks and where it goes.
struct Press {
    key: String,
    label: String,
    icon: Icon,
    look: Look,
    big: Big,
    slot: Slot,
}

/// The presses the phase offers: the main one on top, the everyday ones in a row under it, the
/// rare ones (close the block, a stopwatch, a queue behind a walk) in "⋯".
fn controls(v: &View) -> Vec<(Act, Press)> {
    let p = &v.phase;
    let c = &v.can;
    let mut out: Vec<(Act, Press)> = vec![];
    let mut b = |a: Act, label: String, look: Look, big: Big, icon: Icon, slot: Slot| {
        // Pause and resume are one button whose icon and label change.
        let key = if matches!(a, Act::Pause | Act::Resume) { "toggle".to_owned() } else { format!("{a:?}:{label}") };
        out.push((a, Press { key, label, icon, look, big, slot }));
    };
    let (main, row, more) = (Slot::Main, Slot::Row, Slot::More);
    match p.kind.as_str() {
        "idle" => {
            if c.start_day {
                b(Act::StartDay, tr("app_start_day").into(), Look::Filled, Big::Xl, Icon::Play, main);
            }
            if c.single {
                let (look, slot) = if c.start_day { (Look::Tonal, row) } else { (Look::Filled, main) };
                b(Act::Single, tr("dialog_single_timer").into(), look, Big::Lg, Icon::Timer, slot);
            }
        }
        "work" => {
            if c.resume {
                b(Act::Resume, tr("app_resume").into(), Look::Filled, Big::Xl, Icon::Play, main);
            } else if c.pause {
                b(Act::Pause, tr("day_pause").into(), Look::Filled, Big::Xl, Icon::Pause, main);
            }
            if c.undo_skip {
                b(Act::Undo, tr("today_bring_the_break_back").into(), Look::Tonal, Big::Lg, Icon::Refresh, row);
            }
            // A walk in the next break: it starts instead of the break after this part.
            if c.segment {
                b(Act::Segment, tr("today_segment_after_this_part").into(), Look::Tonal, Big::Lg, Icon::Add, row);
            }
        }
        "break" => {
            // Paused, the break goes on from the big button; running, the big one starts the part.
            if c.resume {
                b(Act::Resume, tr("today_resume_the_break").into(), Look::Filled, Big::Xl, Icon::Play, main);
                b(Act::StartNext, tr("today_start_now").into(), Look::Tonal, Big::Lg, Icon::Skip, row);
            } else {
                b(Act::StartNext, tr("today_start_now").into(), Look::Filled, Big::Xl, Icon::Skip, main);
                if c.pause {
                    b(Act::Pause, tr("day_pause").into(), Look::Tonal, Big::Lg, Icon::Pause, row);
                }
            }
            if c.extend_break {
                b(Act::ExtendBreak, tr!("today_plus_min", min = BREAK_EXTEND_MIN), Look::Tonal, Big::Lg, Icon::Add, row);
            }
            if c.segment {
                b(Act::Segment, tr("config_segment").into(), Look::Tonal, Big::Lg, Icon::Restaurant, row);
            }
        }
        "lunch_break" => b(Act::StartNext, tr("today_end_lunch_early").into(), Look::Tonal, Big::Lg, Icon::Skip, main),
        "await" => {
            b(Act::StartNext, start_label(p), Look::Filled, Big::Xl, Icon::Play, main);
            if c.extend_ended {
                b(Act::Extend, tr!("today_plus_min", min = 10), Look::Tonal, Big::Lg, Icon::Add, row);
            }
            if c.segment {
                b(Act::Segment, tr("config_segment").into(), Look::Tonal, Big::Lg, Icon::Restaurant, row);
            }
        }
        "segment" => {
            if c.lay_down {
                // Getting ready: the countdown and the alarm start only from "Лёг".
                b(Act::LayDown, tr("app_in_bed").into(), Look::Filled, Big::Xl, Icon::Bed, main);
                b(Act::EndSegment, if p.alarm { tr("today_skip_the_nap") } else { tr("today_cancel") }.into(), Look::Tonal, Big::Lg, Icon::Close, row);
            } else if c.back_start && !p.alarm {
                // Back early: the segment ends and the next part starts, one press.
                b(Act::BackStart, tr("today_back_start").into(), Look::Filled, Big::Xl, Icon::Play, main);
            } else {
                let label = if p.alarm { tr("app_im_up").to_string() } else { tr!("mini_done_with", p = p.title.to_lowercase()) };
                b(Act::EndSegment, label, Look::Filled, Big::Xl, if p.alarm { Icon::Alarm } else { Icon::Check }, main);
            }
            // The row: its length, shorter and longer.
            if c.segment_minutes && p.minutes > 5 {
                b(Act::Less, tr!("today_minus_min", min = 5), Look::Tonal, Big::Lg, Icon::Remove, row);
            }
            if c.segment_minutes && p.minutes < p.max_min {
                b(Act::More, tr!("today_plus_min", min = 10), Look::Tonal, Big::Lg, Icon::Add, row);
            }
            if c.back_start && !p.alarm && !c.lay_down {
                // Back without starting: the timer waits for the part.
                b(Act::EndSegment, tr("today_done_dont_start").into(), Look::Tonal, Big::Lg, Icon::Check, more);
            }
            if c.segment {
                b(Act::Segment, tr("dialog_queue").into(), Look::Tonal, Big::Lg, Icon::Add, if c.segment_minutes { more } else { row });
            }
            if c.segment_mode {
                b(Act::Mode, if p.stopwatch { tr("dialog_timed") } else { tr("dialog_untimed") }.into(), Look::Tonal, Big::Lg, if p.stopwatch { Icon::Schedule } else { Icon::Timer }, more);
            }
        }
        "lunch" => b(Act::StartNext, tr("mini_done_eating_start").into(), Look::Filled, Big::Xl, Icon::Play, main),
        "done" => {
            if c.single {
                b(Act::Single, tr("dialog_single_timer").into(), Look::Tonal, Big::Lg, Icon::Timer, main);
            }
        }
        _ => {}
    }
    if c.stop_single {
        b(Act::StopSingle, tr("today_stop").into(), Look::Outlined, Big::Lg, Icon::Stop, row);
    }
    // Rare on purpose: in "⋯", behind a hold-to-confirm dialog.
    if c.finish_block {
        b(Act::Finish, tr("today_close_block").into(), Look::Text, Big::Lg, Icon::Check, more);
    }
    out
}

/// "Начать Математику" for a block's first part, "Начать часть 2" after it.
fn start_label(p: &clockmanage_core::view::PhaseView) -> String {
    let parts: Vec<&str> = p.subtitle.split(' ').collect();
    // "Математика · часть 2 из 2" / "Math · part 2 of 2"
    let n = parts.iter().position(|w| *w == "часть" || *w == "part").and_then(|i| parts.get(i + 1)).and_then(|n| n.parse::<u32>().ok());
    match n {
        Some(1) => tr!("today_start", p = p.subtitle.split(" · ").next().unwrap_or_default()),
        Some(m) => tr!("today_start_part", m = m),
        None => tr("overlay_start").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn first_click_registers_when_no_pointer_was_down() {
        let mut t = Today::default();
        t.note_controls("work".into(), 1.0, false);
        t.note_controls("break".into(), 2.0, false);
        t.last_press_at = 2.05;
        assert!(t.take_control_click(Act::Pause, "toggle", 2.1, true));
    }

    #[test]
    fn shield_blocks_stale_press_without_extending_and_never_blocks_skip() {
        let mut t = Today::default();
        t.note_controls("work".into(), 1.0, false);
        t.last_press_at = 1.9;
        t.note_controls("lunch".into(), 2.0, true);
        // Stale release at 2.1 is blocked and does not extend shield_until past 2.5.
        assert!(!t.take_control_click(Act::Pause, "toggle", 2.1, true));
        assert!((t.shield_until - 2.5).abs() < 1e-6);
        assert!(!t.take_control_click(Act::Pause, "toggle", 2.4, true));
        assert!((t.shield_until - 2.5).abs() < 1e-6);
        // Skip-break always goes through even during the shield window.
        assert!(t.take_control_click(Act::StartNext, "StartNext:skip", 2.2, true));
        // A fresh press after the transition registers right away.
        t.note_controls("segment".into(), 3.0, true);
        t.last_press_at = 3.05;
        assert!(t.take_control_click(Act::EndSegment, "EndSegment:done", 3.1, true));
    }

    #[test]
    fn lunch_controls_distinguish_back_start_from_end_without_starting() {
        use clockmanage_core::day::{PlanBlock, QueuedSegment};
        use clockmanage_core::{view, Config, DayState};

        let mut cfg = Config::default();
        cfg.week[0] = DayKind::Full;
        cfg.profiles.full.plan = vec![PlanBlock::new("Math", 45), PlanBlock::new("History", 45)];
        let now = 1_790_589_600_000; // Monday 2026-09-28 10:00:00Z
        let mut d = DayState::new(now, &cfg);
        d.start_day(now, &cfg).unwrap();
        d.tick(now + 45 * MIN, &cfg);

        // Single lunch: main button ends and starts next block; "⋯" offers ending without starting.
        let lunch = cfg.segment_type("Обед").map(|t| t.name.clone()).unwrap_or_else(|| "Lunch".into());
        let walk = cfg.segment_type("Прогулка").map(|t| t.name.clone()).unwrap_or_else(|| "Walk".into());
        d.start_segments(now + 46 * MIN, vec![QueuedSegment::of(&cfg, &lunch, None)]).unwrap();
        let v1 = view::build(&d, &cfg, now + 47 * MIN);
        let ctls1 = controls(&v1);
        assert!(ctls1.iter().any(|(a, p)| *a == Act::BackStart && p.slot == Slot::Main && p.label == tr("today_back_start")));
        assert!(ctls1.iter().any(|(a, p)| *a == Act::EndSegment && p.slot == Slot::More && p.label == tr("today_done_dont_start")));

        // Queued walk behind lunch: main button advances to the walk with "Done with <segment>".
        d.start_segments(now + 48 * MIN, vec![QueuedSegment::of(&cfg, &walk, None)]).unwrap();
        let v2 = view::build(&d, &cfg, now + 49 * MIN);
        let ctls2 = controls(&v2);
        let expected = tr!("mini_done_with", p = v2.phase.title.to_lowercase());
        assert!(ctls2.iter().any(|(a, p)| *a == Act::EndSegment && p.slot == Slot::Main && p.label == expected));
        assert!(!ctls2.iter().any(|(a, _)| *a == Act::BackStart));
    }
}
