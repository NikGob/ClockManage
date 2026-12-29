//! Development: pictures of the app without anybody at the screen.
//!
//! `clockmanage --demo <folder> --shot <out.png> [--size 1280x800] [--steps "…;…"]` opens the
//! preview on its own data (see `demo_dir`), runs the steps, saves a picture of the main window
//! and exits. The window opens far off the screen, unfocused and without a taskbar button, so a
//! run never jumps over the user's windows (`--visible` shows it).
//!
//! Steps, separated by `;`:
//! - `wait:n` frames, `waitms:n` milliseconds;
//! - `route:today|plan|meals|block|log|settings`;
//! - `move:x,y`, `click:x,y`, `rclick:x,y`, `dblclick:x,y`, `hold:x,y,ms` (logical points),
//!   `wheel:x,y,dy`, `key:escape|enter|tab|…` (`key:ctrl+a`), `type:text`;
//! - `size:WxH` resizes the window;
//! - `snap:path.png` saves a picture of the main window and goes on; `snap_mini:path.png` and
//!   `snap_card:path.png` save the mini timer's and the full-screen card's;
//! - backend steps: `start_day`, `pause`, `resume`, `next`, `end_segment`, `back_start`,
//!   `lay_down`, `untimed` (the running segment counts up),
//!   `segment:Name[:minutes]`, `queue:Name[:minutes]`, `minutes:n` (the running segment's
//!   length), `ago:n` (the running phase and a pause started n minutes earlier),
//!   `card:await|break|block|nope` (a preview of the card), `show_card:wake|prep|
//!   segment|ask|day|gym` (the other cards, as previews: their buttons do nothing), `mini` (the
//!   mini timer on), `meals_wake` (the Meals thread on: it reads the picks saved in the
//!   folder's `meals.json`), `sport_wake` (the Sport thread on: it asks ntfy.sh for the lines of
//!   the folder's link).

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::day::Phase;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use egui::{Context, Event, Modifiers, PointerButton, Pos2, ViewportCommand, ViewportId};

use crate::screens::Route;

/// Where a picture run's windows open: far off every screen. (Not −32000: Windows parks
/// minimized windows there.)
pub const OFFSCREEN: Pos2 = Pos2::new(-16000.0, -16000.0);

fn arg(name: &str) -> Option<String> {
    std::env::args().skip_while(|a| a != name).nth(1)
}

/// A picture run keeps every window off the screen.
pub fn offscreen() -> bool {
    std::env::args().any(|a| a == "--shot") && !std::env::args().any(|a| a == "--visible")
}

/// `--size WxH` of a picture run.
pub fn window_size() -> Option<[f32; 2]> {
    let (w, h) = arg("--size")?.split_once('x').map(|(w, h)| (w.to_owned(), h.to_owned()))?;
    Some([w.parse().ok()?, h.parse().ok()?])
}

/// Pictures of the child windows asked for: the window's own frame saves it.
static CHILD: Mutex<Vec<(ViewportId, PathBuf)>> = Mutex::new(Vec::new());

/// Called by the mini timer and the card each frame: saves their picture when it came.
pub fn catch(ctx: &Context, id: ViewportId) {
    let image = ctx.input(|i| {
        i.raw.events.iter().find_map(|e| match e {
            Event::Screenshot { image, .. } => Some(image.clone()),
            _ => None,
        })
    });
    let Some(img) = image else { return };
    let mut list = CHILD.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(i) = list.iter().position(|(v, _)| *v == id) {
        let (_, path) = list.remove(i);
        save(&img, &path);
    }
}

fn save(img: &egui::ColorImage, path: &std::path::Path) {
    let [w, h] = img.size;
    let raw: Vec<u8> = img.pixels.iter().flat_map(|c| c.to_array()).collect();
    match image::RgbaImage::from_raw(w as u32, h as u32, raw) {
        Some(buf) => {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            if let Err(e) = buf.save(path) {
                eprintln!("shot: {}: {e}", path.display());
            }
        }
        None => eprintln!("shot: the picture is not {w}×{h}"),
    }
}

pub struct Shot {
    path: PathBuf,
    steps: VecDeque<String>,
    pub route: Option<Route>,
    wait: u32,
    until: Option<std::time::Instant>,
    /// Raw input to feed, one entry per frame.
    input: VecDeque<Vec<Event>>,
    /// Where the picture asked for goes (None: the final one, then exit).
    snap: Option<PathBuf>,
    requested: bool,
    frames: u32,
}

/// What a step asks of the app around it.
pub enum Ask {
    Route(Route),
    Mini,
}

impl Shot {
    pub fn from_args() -> Option<Self> {
        let path = PathBuf::from(arg("--shot")?);
        let steps = arg("--steps").unwrap_or_default().split(';').map(str::trim).filter(|s| !s.is_empty()).map(str::to_owned).collect();
        Some(Self { path, steps, route: None, wait: 30, until: None, input: VecDeque::new(), snap: None, requested: false, frames: 0 })
    }

    /// Feeds the queued synthetic events into this frame's input.
    pub fn raw_input(&mut self, raw: &mut egui::RawInput) {
        if let Some(events) = self.input.pop_front() {
            raw.events.extend(events);
        }
    }

    fn press(&mut self, pos: Pos2, b: PointerButton, times: usize) {
        self.input.push_back(vec![Event::PointerMoved(pos)]);
        for _ in 0..times {
            self.input.push_back(vec![Event::PointerButton { pos, button: b, pressed: true, modifiers: Modifiers::NONE }]);
            self.input.push_back(vec![Event::PointerButton { pos, button: b, pressed: false, modifiers: Modifiers::NONE }]);
        }
    }

    /// Once per frame of the main window, after drawing. Returns what the app should do.
    pub fn frame(&mut self, ctx: &Context, shared: &Arc<Shared>) -> Option<Ask> {
        self.frames += 1;
        ctx.request_repaint();
        let image = ctx.input(|i| {
            i.raw.events.iter().find_map(|e| match e {
                Event::Screenshot { image, .. } => Some(image.clone()),
                _ => None,
            })
        });
        if let Some(img) = image {
            match self.snap.take() {
                Some(to) => {
                    save(&img, &to);
                    self.requested = false;
                }
                None => {
                    save(&img, &self.path);
                    // Child pictures still on their way get a moment.
                    std::thread::sleep(std::time::Duration::from_millis(300));
                    std::process::exit(0);
                }
            }
        }
        if self.frames > 20_000 {
            eprintln!("shot: gave up");
            std::process::exit(2);
        }
        if let Some(until) = self.until {
            if std::time::Instant::now() < until {
                return None;
            }
            self.until = None;
        }
        if self.wait > 0 || !self.input.is_empty() || self.requested {
            self.wait = self.wait.saturating_sub(1);
            return None;
        }
        let Some(step) = self.steps.pop_front() else {
            self.requested = true;
            ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            return None;
        };
        self.wait = 4;
        let (verb, a) = step.split_once(':').unwrap_or((step.as_str(), ""));
        let n: Vec<f32> = a.split(',').filter_map(|x| x.trim().parse().ok()).collect();
        let mut ask = None;
        match verb {
            "wait" => self.wait = a.parse().unwrap_or(30),
            "waitms" => self.until = Some(std::time::Instant::now() + std::time::Duration::from_millis(a.parse().unwrap_or(400))),
            "route" => {
                let r = match a {
                    "plan" => Route::Plan,
                    "meals" => Route::Meals,
                    "sport" => Route::Sport,
                    "block" => Route::Block,
                    "log" => Route::Log,
                    "settings" => Route::Settings,
                    _ => Route::Today,
                };
                ask = Some(Ask::Route(r));
                self.wait = 30;
            }
            "move" if n.len() >= 2 => self.input.push_back(vec![Event::PointerMoved(Pos2::new(n[0], n[1]))]),
            "click" if n.len() >= 2 => self.press(Pos2::new(n[0], n[1]), PointerButton::Primary, 1),
            "dblclick" if n.len() >= 2 => self.press(Pos2::new(n[0], n[1]), PointerButton::Primary, 2),
            "rclick" if n.len() >= 2 => self.press(Pos2::new(n[0], n[1]), PointerButton::Secondary, 1),
            "hold" if n.len() >= 3 => {
                let pos = Pos2::new(n[0], n[1]);
                self.input.push_back(vec![Event::PointerMoved(pos)]);
                self.input.push_back(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: true, modifiers: Modifiers::NONE }]);
                // Held for the time asked, one frame at a time (about 60 a second).
                for _ in 0..((n[2] / 16.0) as usize).max(1) {
                    self.input.push_back(vec![]);
                }
                self.input.push_back(vec![Event::PointerButton { pos, button: PointerButton::Primary, pressed: false, modifiers: Modifiers::NONE }]);
            }
            "wheel" if n.len() >= 3 => {
                self.input.push_back(vec![Event::PointerMoved(Pos2::new(n[0], n[1]))]);
                self.input.push_back(vec![Event::MouseWheel { unit: egui::MouseWheelUnit::Point, delta: egui::vec2(0.0, n[2]), modifiers: Modifiers::NONE, phase: egui::TouchPhase::Move }]);
            }
            "key" => {
                let (modifiers, name) = match a.strip_prefix("ctrl+") {
                    Some(rest) => (Modifiers::COMMAND, rest),
                    None => (Modifiers::NONE, a),
                };
                let key = match name {
                    "escape" => Some(egui::Key::Escape),
                    "enter" => Some(egui::Key::Enter),
                    "tab" => Some(egui::Key::Tab),
                    "space" => Some(egui::Key::Space),
                    other => egui::Key::from_name(other),
                };
                if let Some(key) = key {
                    for pressed in [true, false] {
                        self.input.push_back(vec![Event::Key { key, physical_key: None, pressed, repeat: false, modifiers }]);
                    }
                }
            }
            "type" => {
                for ch in a.chars() {
                    self.input.push_back(vec![Event::Text(ch.to_string())]);
                }
            }
            "size" => {
                if let Some((w, h)) = a.split_once('x') {
                    if let (Ok(w), Ok(h)) = (w.parse::<f32>(), h.parse::<f32>()) {
                        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(w, h)));
                        self.wait = 20;
                    }
                }
            }
            "snap" => {
                self.snap = Some(PathBuf::from(a));
                self.requested = true;
                ctx.send_viewport_cmd(ViewportCommand::Screenshot(Default::default()));
            }
            "snap_mini" | "snap_card" => {
                let id = if verb == "snap_mini" { crate::mini::id() } else { crate::overlay::id() };
                let open = ctx.input(|i| i.raw.viewports.contains_key(&id)) && (verb != "snap_card" || shared.host.overlay_visible());
                // Only to a window that is open: a command to any other id makes eframe open a
                // plain window for it, on the screen.
                if open {
                    CHILD.lock().unwrap_or_else(|e| e.into_inner()).push((id, PathBuf::from(a)));
                    ctx.send_viewport_cmd_to(id, ViewportCommand::Screenshot(Default::default()));
                } else {
                    eprintln!("shot: {step}: that window isn't open");
                }
                self.wait = 20;
            }
            "mini" => {
                ask = Some(Ask::Mini);
                self.wait = 30;
            }
            _ => {
                if let Err(e) = backend_step(shared, verb, a) {
                    eprintln!("shot: {step}: {e}");
                }
                self.wait = 30;
            }
        }
        ask
    }
}

fn backend_step(s: &Arc<Shared>, verb: &str, a: &str) -> Result<(), String> {
    let mut p = a.split(':');
    let pick = |p: &mut std::str::Split<'_, char>| {
        let name = p.next().unwrap_or_default().to_owned();
        let minutes = p.next().and_then(|m| m.parse().ok());
        vec![app::SegmentPick { name, minutes, stopwatch: false }]
    };
    match verb {
        "start_day" => app::start_day(s, Some(true)),
        "pause" => app::pause(s),
        "resume" => app::resume(s),
        "next" => app::start_next(s, None),
        "end_segment" => app::end_segment(s),
        "lay_down" => app::lay_down(s),
        "untimed" => app::set_segment_mode(s, true),
        "back_start" => app::back_start(s),
        "segment" | "queue" => app::start_segments(s, pick(&mut p)),
        "minutes" => app::set_segment_minutes(s, a.parse().unwrap_or(30)).map(|_| ()),
        "card" => {
            app::preview_overlay(s, a.to_owned());
            Ok(())
        }
        // A preview starts without the Meals thread: this starts it, and it reads the saved picks.
        "meals_wake" => {
            clockmanage_backend::meals::wake(s);
            Ok(())
        }
        // The same for Sport: from now on it asks ntfy.sh for the iPhone's lines.
        "sport_wake" => {
            clockmanage_backend::sport::wake(s);
            Ok(())
        }
        // The running phase (and a pause) as if it had started `a` minutes earlier: progress on
        // the ring, a finished part, a segment over its time. The ticker moves the phase on.
        "ago" => {
            let ms = a.parse::<i64>().unwrap_or(10) * 60_000;
            s.mutate(|g, _| {
                let d = &mut g.day;
                match &mut d.phase {
                    Phase::Work { since: Some(t), .. } | Phase::Break { since: Some(t), .. } => *t -= ms,
                    Phase::Await { since, .. } | Phase::Lunch { since, .. } => *since -= ms,
                    Phase::Segment { rec, .. } => {
                        if let Some(r) = d.segments.get_mut(*rec) {
                            r.start -= ms;
                            if let Some(l) = &mut r.lay_at {
                                *l -= ms;
                            }
                        }
                    }
                    _ => {}
                }
                if let Some(p) = &mut d.pause {
                    p.since -= ms;
                }
                Ok(())
            })
        }
        "show_card" => {
            let nap = tr("config_nap");
            let lunch = tr("config_lunch");
            let card = match a {
                "wake" => serde_json::json!({"kind": "wake", "force": true, "title": tr("app_wake_up"), "text": tr!("app_is_over", name = nap), "action": tr("app_im_up")}),
                "prep" => serde_json::json!({"kind": "prep", "title": tr("app_time_to_lie_down"), "text": tr!("app_times_up_for_getting_ready_and", name = nap), "action": tr("app_in_bed")}),
                "segment" => serde_json::json!({"kind": "segment", "title": tr!("app_is_over", name = lunch), "text": tr("day_lunch_over"), "action": tr!("app_done_with", name = lunch.to_lowercase())}),
                "ask" => {
                    let types: Vec<_> = s.lock().cfg.segments.iter().map(|t| serde_json::json!({"name": t.name, "minutes": t.minutes})).collect();
                    serde_json::json!({"kind": "ask", "title": tr("app_what_now"), "text": tr("app_what_now_pick_timer"), "types": types})
                }
                "day" => serde_json::json!({"kind": "day", "title": tr("view_day_closed"), "text": tr("app_the_lock_is_off")}),
                "gym" => {
                    let cfg = s.lock().cfg.sport.clone();
                    let (title, text) = clockmanage_core::sport::reminder(&cfg, 0, -i64::from(cfg.lead_min) * 60_000);
                    serde_json::json!({"kind": "gym", "title": title, "text": text, "repeat_min": cfg.repeat_min})
                }
                other => return Err(format!("no card {other}")),
            };
            let mut card = card;
            card["passive"] = false.into();
            card["preview"] = true.into();
            s.host.show_overlay(&card, false);
            Ok(())
        }
        other => Err(format!("unknown step {other}")),
    }
}
