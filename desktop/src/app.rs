//! The main window, laid out as the web UI's: the navigation rail (a bar along the bottom of
//! a narrow window) with one indicator that slides between destinations, the screen's title
//! and its actions, the problem banner, the screen (rising in on a change), snackbars, and
//! the theme from the settings. It also keeps the mini timer and the full-screen card (child
//! windows) up.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockmanage_backend::{Shared, Snapshot, UiEvent};
use clockmanage_core::config::{SchemeVariant as CfgVariant, ThemeMode};
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::{Align, Layout, Rect, Sense, Ui, UiBuilder, pos2, vec2};
use nikgob_md3e::components::paint::{self, Radii};
use nikgob_md3e::components::{SnackbarHost, SnackbarItem, anim};
use nikgob_md3e::{ColorScheme, Contrast, SchemeVariant, Theme, TypeRole};

use crate::host::Bridge;
use crate::screens::{self, Route};

/// What a screen may ask for while it draws.
pub struct Ctx<'a> {
    pub shared: &'a Arc<Shared>,
    pub snap: &'a Snapshot,
    pub cfg: &'a Config,
    pub jobs: &'a Jobs,
    pub navigate: &'a mut Option<Route>,
    pub bridge: &'a Arc<Bridge>,
    /// The right end of the title bar: the screen's own actions (the web's top actions).
    pub top: Rect,
}

impl Ctx<'_> {
    /// Draws the screen's actions at the right of the title bar, right to left (the first
    /// one added stands rightmost), centred on its line. For the screens (Today's mini timer,
    /// the log's export, Meals' "pick now"), as the web puts them.
    #[allow(dead_code)]
    pub fn top_actions<R>(&self, ui: &mut Ui, add: impl FnOnce(&mut Ui) -> R) -> R {
        let mut child = ui.new_child(UiBuilder::new().max_rect(self.top).layout(Layout::right_to_left(Align::Center)).id_salt("cm-top-actions"));
        child.set_clip_rect(self.top.expand(4.0));
        child.spacing_mut().item_spacing.x = 8.0;
        add(&mut child)
    }

    /// Run a backend call off the UI thread; an error comes back as a snackbar.
    pub fn run(&self, f: impl FnOnce(&Arc<Shared>) -> Result<(), String> + Send + 'static) {
        self.jobs.run(self.shared, move |s| f(s).map(|()| None));
    }

    /// Like [`Self::run`], with a snackbar on success too.
    pub fn run_say(&self, f: impl FnOnce(&Arc<Shared>) -> Result<String, String> + Send + 'static) {
        self.jobs.run(self.shared, move |s| f(s).map(Some));
    }

    pub fn say(&self, text: impl Into<String>) {
        self.jobs.say(text.into());
    }
}

/// Backend calls on their own threads, and the snackbars they leave.
pub struct Jobs {
    tx: mpsc::Sender<String>,
    rx: mpsc::Receiver<String>,
    ctx: egui::Context,
}

impl Jobs {
    fn new(ctx: &egui::Context) -> Self {
        let (tx, rx) = mpsc::channel();
        Self { tx, rx, ctx: ctx.clone() }
    }

    pub fn run(&self, shared: &Arc<Shared>, f: impl FnOnce(&Arc<Shared>) -> Result<Option<String>, String> + Send + 'static) {
        let (tx, ctx, shared) = (self.tx.clone(), self.ctx.clone(), shared.clone());
        std::thread::spawn(move || {
            match f(&shared) {
                Ok(Some(text)) | Err(text) => {
                    let _ = tx.send(text);
                }
                Ok(None) => {}
            }
            ctx.request_repaint();
        });
    }

    pub fn say(&self, text: String) {
        let _ = self.tx.send(text);
        self.ctx.request_repaint();
    }
}

/// Load something off the UI thread once (or again with [`Loader::reload`]).
pub struct Loader<T> {
    slot: Arc<Mutex<Option<Result<T, String>>>>,
    asked: bool,
}

impl<T> Default for Loader<T> {
    fn default() -> Self {
        Self { slot: Arc::default(), asked: false }
    }
}

impl<T: Send + 'static> Loader<T> {
    /// The value once loaded (`None` while it loads). Starts the load on the first call.
    pub fn get(&mut self, c: &Ctx<'_>, load: impl FnOnce(&Arc<Shared>) -> Result<T, String> + Send + 'static) -> Option<std::sync::MutexGuard<'_, Option<Result<T, String>>>> {
        if !self.asked {
            self.asked = true;
            let (slot, shared, ctx) = (self.slot.clone(), c.shared.clone(), c.jobs.ctx.clone());
            std::thread::spawn(move || {
                let v = load(&shared);
                *slot.lock().unwrap_or_else(|e| e.into_inner()) = Some(v);
                ctx.request_repaint();
            });
        }
        let g = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        g.is_some().then_some(g)
    }

    /// Load again on the next [`Loader::get`] (the old value stays until then).
    pub fn reload(&mut self) {
        self.asked = false;
    }
}

/// Where a window started hidden waits off the screen (see `run`). Not −32000: Windows parks
/// minimized windows there.
pub const PARKED: egui::Pos2 = crate::shot::OFFSCREEN;

pub struct App {
    shared: Arc<Shared>,
    bridge: Arc<Bridge>,
    snap: Option<Snapshot>,
    cfg: Config,
    route: Route,
    screens: screens::Screens,
    jobs: Jobs,
    snacks: Vec<(u64, String)>,
    snack_id: u64,
    theme_key: Option<(String, ThemeMode, CfgVariant, bool, bool)>,
    /// The system's "animation effects" switch, read every few seconds.
    reduced: (f64, bool),
    /// The navigation indicator: where it slides from and to, and since when.
    ind: Option<(Rect, Rect, f64)>,
    /// When the current screen came (it rises in) and the window's title last set.
    route_at: f64,
    title: String,
    titlebar: crate::titlebar::TitleBar,
    hidden: bool,
    /// Started hidden, the window is off the screen until it is first shown.
    parked: bool,
    mini: crate::mini::Mini,
    overlay: crate::overlay::Overlay,
    tz_dialog: crate::screens::settings::TimeZoneDialog,
    shot: Option<crate::shot::Shot>,
    /// The primary monitor (points) and when it was looked up.
    screen: Option<(f64, Option<Rect>)>,
    /// The last backend state seen ([`Bridge::version`]).
    version: u64,
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, shared: Arc<Shared>, bridge: Arc<Bridge>, hidden: bool, mut shot: Option<crate::shot::Shot>) -> Self {
        let route = shot.as_mut().and_then(|s| s.route.take()).unwrap_or(Route::Today);
        bridge.attach(&cc.egui_ctx);
        let cfg = shared.lock().cfg.clone();
        let snap = Some(shared.snapshot());
        Self {
            jobs: Jobs::new(&cc.egui_ctx),
            mini: crate::mini::Mini::new(shared.clone(), bridge.clone()),
            overlay: crate::overlay::Overlay::new(shared.clone(), bridge.clone()),
            shared,
            bridge,
            snap,
            cfg,
            route,
            screens: screens::Screens::default(),
            snacks: vec![],
            snack_id: 0,
            theme_key: None,
            reduced: (f64::NEG_INFINITY, false),
            ind: None,
            route_at: f64::NEG_INFINITY,
            title: String::new(),
            titlebar: crate::titlebar::TitleBar::default(),
            hidden,
            parked: hidden && shot.is_none(),
            shot,
            tz_dialog: Default::default(),
            screen: None,
            version: 0,
        }
    }

    /// The theme from the settings: the seed colour, light or dark, the scheme.
    fn sync_theme(&mut self, ctx: &egui::Context) {
        let a = &self.cfg.appearance;
        let dark = match a.mode {
            ThemeMode::Dark => true,
            ThemeMode::Light => false,
            ThemeMode::System => ctx.system_theme().is_none_or(|t| t == egui::Theme::Dark),
        };
        let now = ctx.input(|i| i.time);
        if now - self.reduced.0 > 5.0 {
            self.reduced = (now, nikgob_md3e::system::reduced_motion());
        }
        let key = (a.seed.clone(), a.mode, a.variant, dark, self.reduced.1);
        if self.theme_key.as_ref() == Some(&key) {
            return;
        }
        self.theme_key = Some(key);
        let theme = theme_of(&self.cfg, dark).with_reduced_motion(self.reduced.1);
        theme.install(ctx);
    }

    /// The primary monitor in points (the card covers it), looked up every few seconds.
    fn screen(&mut self, ctx: &egui::Context, frame: &eframe::Frame) -> Option<Rect> {
        let now = ctx.input(|i| i.time);
        if self.screen.is_none_or(|(at, _)| now - at > 3.0) {
            let rect = frame.winit_window().and_then(|w| {
                let m = w.primary_monitor().or_else(|| w.current_monitor())?;
                let k = m.scale_factor() as f32;
                let (p, z) = (m.position(), m.size());
                Some(Rect::from_min_size(egui::pos2(p.x as f32 / k, p.y as f32 / k), egui::vec2(z.width as f32 / k, z.height as f32 / k)))
            });
            self.screen = Some((now, rect));
        }
        self.screen.and_then(|(_, r)| r)
    }

    /// Opens a screen: it rises in, the indicator slides to it.
    fn go(&mut self, route: Route, now: f64) {
        if route != self.route {
            self.route = route;
            self.route_at = now;
            self.screens.entered(route);
        }
    }

    fn snack(&mut self, text: String) {
        self.snack_id += 1;
        self.snacks.push((self.snack_id, text));
    }
}

/// The colours for the settings' appearance.
pub fn theme_of(cfg: &Config, dark: bool) -> Theme {
    let a = &cfg.appearance;
    let seed = u32::from_str_radix(a.seed.trim().trim_start_matches('#'), 16).unwrap_or(0x6750A4);
    Theme::new(scheme_of(seed, a.variant, dark), dark)
}

/// The scheme a seed colour (`0xRRGGBB`) makes in a variant.
pub fn scheme_of(seed: u32, variant: CfgVariant, dark: bool) -> ColorScheme {
    let variant = match variant {
        CfgVariant::Fidelity => SchemeVariant::Fidelity,
        CfgVariant::TonalSpot => SchemeVariant::TonalSpot,
        CfgVariant::Vibrant => SchemeVariant::Vibrant,
    };
    ColorScheme::from_seed(seed | 0xFF00_0000, variant, dark, Contrast::Standard)
}

impl eframe::App for App {
    /// The mini timer and the card are see-through around their shapes.
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }

    fn raw_input_hook(&mut self, _ctx: &egui::Context, raw: &mut egui::RawInput) {
        if let Some(s) = &mut self.shot {
            s.raw_input(raw);
        }
    }

    fn logic(&mut self, ctx: &egui::Context, frame: &mut eframe::Frame) {
        let version = self.bridge.version();
        if version != self.version {
            self.version = version;
            if let Some(s) = self.bridge.snapshot() {
                self.snap = Some(s);
            }
            // The child windows draw from the same state: they repaint only when asked.
            ctx.request_repaint_of(crate::mini::id());
            ctx.request_repaint_of(crate::overlay::id());
        }
        for ev in self.bridge.take_events() {
            match ev {
                UiEvent::Config => {
                    self.cfg = self.shared.lock().cfg.clone();
                    self.screens.config_changed();
                }
                UiEvent::Meals => self.screens.meals_changed(),
                UiEvent::Iphone => self.screens.iphone_changed(),
                UiEvent::Agent { title, text } => self.snack(format!("{title}: {text}")),
            }
        }
        while let Ok(t) = self.jobs.rx.try_recv() {
            self.snack(t);
        }
        // Closing hides the window: the app lives in the tray.
        let (close, minimized) = ctx.input(|i| (i.viewport().close_requested(), i.viewport().minimized.unwrap_or(false)));
        if close {
            ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
        }
        let toggle = self.bridge.take_toggle_main();
        if self.bridge.take_show_main() || (toggle && (self.hidden || minimized)) {
            self.hidden = false;
            if std::mem::take(&mut self.parked) {
                let size = frame.winit_window().map(|w| {
                    let (z, k) = (w.outer_size(), w.scale_factor() as f32);
                    egui::vec2(z.width as f32 / k, z.height as f32 / k)
                });
                if let (Some(screen), Some(size)) = (self.screen(ctx, frame), size) {
                    ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition((screen.center() - size / 2.0).max(screen.min)));
                }
            }
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else if toggle {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
        }
        // eframe shows the window after its first frame even when it started hidden.
        if self.hidden
            && let Some(w) = frame.winit_window()
            && w.is_visible() == Some(true)
        {
            w.set_visible(false);
        } else if self.hidden && ctx.cumulative_pass_nr() < 4 {
            // The next frame at once, not in a second: that one finds the window shown.
            ctx.request_repaint();
        }
        self.bridge.main_visible.store(!self.hidden && !minimized, Ordering::Relaxed);
        if self.bridge.take_toggle_mini() {
            self.mini.toggle();
        }
        self.sync_theme(ctx);
        // The child windows live while this one runs, shown or hidden.
        let screen = self.screen(ctx, frame);
        if let Some(snap) = &self.snap {
            self.mini.show(ctx, snap);
            self.overlay.show(ctx, snap, screen);
        }
        // The timer's seconds: the backend wakes us on every change; a slow tick keeps
        // animations honest when nothing else does.
        ctx.request_repaint_after(Duration::from_secs(1));
        if let Some(s) = &mut self.shot {
            match s.frame(ctx, &self.shared) {
                Some(crate::shot::Ask::Route(r)) => self.go(r, ctx.input(|i| i.time)),
                Some(crate::shot::Ask::Mini) => self.mini.toggle(),
                None => {}
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let theme = Theme::get(&ctx);
        let (s, motion, reduced) = (theme.scheme, theme.motion, theme.reduced_motion);
        let full = ui.max_rect();
        // Always opaque: the clear colour is see-through (for the mini timer and the card), so
        // a frame that paints nothing here would leave the window see-through until the next.
        ui.painter().rect_filled(full, 0.0, s.surface);
        if self.hidden {
            return;
        }
        let Some(snap) = self.snap.clone() else { return };
        let now = ctx.input(|i| i.time);
        self.titlebar.sync(&ctx, frame, self.cfg.appearance.mode);

        // The window's title says what runs (the taskbar shows it).
        let p = &snap.view.phase;
        let title = if matches!(p.kind.as_str(), "work" | "break") { format!("{} — ClockManage", p.title) } else { "ClockManage".to_owned() };
        if title != self.title {
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(title.clone()));
            self.title = title;
        }

        // Destinations: Meals only while it is on.
        let mut routes = vec![Route::Today, Route::Plan];
        if snap.meta.meals {
            routes.push(Route::Meals);
        }
        routes.extend([Route::Block, Route::Log, Route::Settings]);
        if !snap.meta.meals && self.route == Route::Meals {
            self.go(Route::Settings, now);
        }
        // A narrow window has the destinations in a bar along the bottom.
        let narrow = full.width() < 600.0;
        let (nav, main) = if narrow {
            let h = 80.0;
            (Rect::from_min_max(pos2(full.left(), full.bottom() - h), full.max), Rect::from_min_max(full.min, pos2(full.right(), full.bottom() - h)))
        } else {
            let w = 96.0;
            (Rect::from_min_max(full.min, pos2(full.left() + w, full.bottom())), Rect::from_min_max(pos2(full.left() + w, full.top()), full.max))
        };
        let mut navigate = self.nav(ui, nav, narrow, &routes, &snap);

        // The title bar: the screen's title, its actions on the right.
        let (pad_l, pad_r) = if narrow { (16.0, 16.0) } else { (16.0, 24.0) };
        let bar = Rect::from_min_size(main.min, vec2(main.width(), 64.0));
        let title = self.route.title();
        let galley = ui.painter().layout_no_wrap(title.clone(), TypeRole::TitleLarge.font_id(), s.on_surface);
        let title_w = galley.size().x;
        ui.painter().galley(pos2(bar.left() + pad_l, bar.center().y - galley.size().y / 2.0), galley, s.on_surface);
        let top = Rect::from_min_max(pos2(bar.left() + pad_l + title_w + 12.0, bar.top() + 8.0), pos2(bar.right() - pad_r, bar.bottom() - 8.0));
        let mut y = bar.bottom();

        // The problems the user must know about (no admin rights, a blocker error).
        let mut problems = vec![];
        if !snap.meta.admin && snap.view.lock.base {
            problems.push(if cfg!(target_os = "linux") { tr("main_sites_are_not_blocked_the_appimage") } else { tr("main_clockmanage_runs_without_administrator_right") }.to_string());
        }
        if let Some(e) = &snap.meta.blocker_error {
            problems.push(e.clone());
        }
        if !problems.is_empty() {
            let r = Rect::from_min_max(pos2(main.left() + pad_l, y), pos2(main.right() - pad_r, main.bottom()));
            let h = ui.scope_builder(UiBuilder::new().max_rect(r), |ui| crate::widgets::banner(ui, &problems.join(" "))).response.rect.height();
            y += h + 8.0;
        }

        // The screen. A new one rises and fades in on the slow spatial spring.
        // The web keeps a scroll bar's width free on the right (`scrollbar-gutter: stable`).
        let gutter = if narrow { 0.0 } else { 16.0 };
        let area = Rect::from_min_max(pos2(main.left() + pad_l, y), pos2(main.right() - pad_r - gutter, main.bottom()));
        let t = (now - self.route_at) as f32;
        let (dy, alpha) = if reduced || t > 1.2 {
            (0.0, 1.0)
        } else {
            ctx.request_repaint();
            let k = 1.0 - motion.slow_spatial.solve(1.0, 0.0, t.max(0.0)).0;
            (14.0 * (1.0 - k), crate::widgets::doodle::ease((t / 0.36).clamp(0.0, 1.0)))
        };
        ui.scope_builder(UiBuilder::new().max_rect(area.translate(vec2(0.0, dy))).id_salt(("cm-screen", self.route as u8)), |ui| {
            ui.set_clip_rect(area.expand2(vec2(pad_l, 0.0)).intersect(main));
            ui.multiply_opacity(alpha);
            let mut c = Ctx { shared: &self.shared, snap: &snap, cfg: &self.cfg, jobs: &self.jobs, navigate: &mut navigate, bridge: &self.bridge, top };
            self.screens.show(self.route, ui, &mut c);
            // The first start asks which clock the day goes by.
            self.tz_dialog.show(ui.ctx(), &c);
        });
        if let Some(r) = navigate {
            self.go(r, now);
        }

        // Snackbars over the bottom of the screen.
        let items: Vec<SnackbarItem<'_>> = self.snacks.iter().map(|(id, t)| SnackbarItem::new(*id, t).longer(if t.len() > 80 { 7.0 } else { 0.0 })).collect();
        let ev = SnackbarHost::new("cm-snacks").max_visible(2).show(&ctx, main, 24.0, &items);
        self.snacks.retain(|(id, _)| !ev.dismissed.contains(id));
    }
}

impl App {
    /// The destinations: a rail on the left, or a bar along the bottom of a narrow window.
    /// One indicator slides between them, stretching over both on its way like a drop.
    fn nav(&mut self, ui: &mut Ui, rect: Rect, narrow: bool, routes: &[Route], snap: &Snapshot) -> Option<Route> {
        let ctx = ui.ctx().clone();
        let theme = Theme::get(&ctx);
        let (s, motion, reduced) = (theme.scheme, theme.motion, theme.reduced_motion);
        let now = ctx.input(|i| i.time);
        if narrow {
            ui.painter().rect_filled(rect, 0.0, s.surface_container);
        }
        // Each destination: its pill (56×32) and the label under it.
        let dests: Vec<(Rect, Rect)> = routes
            .iter()
            .enumerate()
            .map(|(i, _)| {
                if narrow {
                    let w = rect.width() / routes.len() as f32;
                    let cell = Rect::from_min_size(pos2(rect.left() + w * i as f32, rect.top() + 12.0), vec2(w, 52.0));
                    (Rect::from_center_size(pos2(cell.center().x, cell.top() + 16.0), vec2(56.0, 32.0)), cell)
                } else {
                    let top = rect.top() + 16.0 + 64.0 * i as f32;
                    let cell = Rect::from_min_size(pos2(rect.left() + 8.0, top), vec2(80.0, 56.0));
                    (Rect::from_center_size(pos2(rect.center().x, top + 16.0), vec2(56.0, 32.0)), cell)
                }
            })
            .collect();
        let current = routes.iter().position(|r| *r == self.route);

        // The indicator.
        if let Some(i) = current {
            let to = dests[i].0;
            let ind = match self.ind {
                Some((_, prev_to, _)) if prev_to == to => self.ind.expect("set"),
                Some((from, prev_to, at)) if !reduced && now - self.route_at < 0.05 => {
                    // Where it is now is where the new slide starts.
                    let cur = slide(from, prev_to, ((now - at) / 0.46) as f32);
                    (cur, to, now)
                }
                _ => (to, to, now),
            };
            self.ind = Some(ind);
            let q = ((now - ind.2) / 0.46) as f32;
            let r = slide(ind.0, ind.1, q);
            if q < 1.0 {
                ctx.request_repaint();
            }
            paint::container(ui.painter(), r, Radii::all(16.0), s.secondary_container, egui::Stroke::NONE);
        }

        let mut clicked = None;
        for (i, route) in routes.iter().enumerate() {
            let (pill, cell) = dests[i];
            let id = egui::Id::new(("cm-nav", *route as u8));
            let resp = ui.interact(cell, id, Sense::click());
            let sel = current == Some(i);
            let pressed = resp.is_pointer_button_down_on();
            let layer = anim::fraction(&ctx, id.with("l"), if pressed { 0.12 } else if resp.hovered() { 0.08 } else { 0.0 }, motion.fast_effects);
            let press = anim::fraction(&ctx, id.with("p"), if pressed { 1.0 } else { 0.0 }, motion.fast_spatial);
            let content = if sel { s.on_secondary_container } else { s.on_surface_variant };
            let pill_r = Rect::from_center_size(pill.center(), pill.size() * (1.0 - 0.06 * press));
            paint::state_layer(ui.painter(), pill_r, Radii::all(16.0), content, layer);
            // The current one's icon fills and pops in.
            let pop = if sel && !reduced && now - self.route_at < 0.6 {
                ctx.request_repaint();
                0.7 + 0.3 * (1.0 - motion.fast_spatial.solve(1.0, 0.0, (now - self.route_at) as f32).0)
            } else {
                1.0
            };
            let side = 24.0 * pop * (1.0 - 0.06 * press);
            route.icon().widget(sel, content, side).paint_at(ui, Rect::from_center_size(pill.center(), egui::Vec2::splat(side)));
            // The timer waits for a click: a dot on "Today".
            if *route == Route::Today && snap.view.phase.kind == "await" {
                ui.painter().circle_filled(pos2(pill.right() - 4.0, pill.top() + 6.0), 4.0, s.error);
            }
            let label = route.label();
            let style = if narrow { nikgob_md3e::TypeStyle::new(11.0, 16.0, 600, 0.2) } else { TypeRole::LabelMedium.emphasized() };
            let color = if sel { s.on_surface } else { s.on_surface_variant };
            let mut job = egui::text::LayoutJob::single_section(label.clone(), style.text_format(color));
            job.wrap = egui::text::TextWrapping::truncate_at_width(cell.width() - 4.0);
            let g = ui.painter().layout_job(job);
            // The label is there to read: a tooltip only when it had to be cut.
            let resp = if g.elided { resp.on_hover_text(&label) } else { resp };
            ui.painter().galley(pos2(pill.center().x - g.size().x / 2.0, pill.bottom() + 4.0), g, color);
            resp.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, true, sel, &label));
            if resp.clicked() {
                clicked = Some(*route);
            }
        }
        clicked
    }
}

/// The indicator on its way from `a` to `b` at `q` (0..1 of the slide): eased, and midway
/// stretched over both destinations before it settles on the new one.
fn slide(a: Rect, b: Rect, q: f32) -> Rect {
    if q >= 1.0 || a == b {
        return b;
    }
    let p = crate::widgets::doodle::ease(q.clamp(0.0, 1.0));
    let mid = a.union(b);
    let lerp = |x: Rect, y: Rect, t: f32| Rect::from_min_max(x.min.lerp(y.min, t), x.max.lerp(y.max, t));
    if p < 0.4 { lerp(a, mid, p / 0.4) } else { lerp(mid, b, (p - 0.4) / 0.6) }
}
