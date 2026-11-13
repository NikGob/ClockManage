//! The main window: the navigation rail, the screens, snackbars, the theme from the settings.
//! It also keeps the mini timer and the full-screen card (child windows) up.

use std::sync::atomic::Ordering;
use std::sync::mpsc;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use clockmanage_backend::{Shared, Snapshot, UiEvent};
use clockmanage_core::config::{SchemeVariant as CfgVariant, ThemeMode};
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::{Rect, UiBuilder};
use nikgob_md3e::components::{NavRail, RailItem, SnackbarHost, SnackbarItem};
use nikgob_md3e::{ColorScheme, Contrast, Icon, SchemeVariant, Theme, TypeRole};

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
}

impl Ctx<'_> {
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
    theme_key: Option<(String, ThemeMode, CfgVariant, bool)>,
    titlebar: crate::titlebar::TitleBar,
    hidden: bool,
    mini: crate::mini::Mini,
    overlay: crate::overlay::Overlay,
    tz_dialog: crate::screens::settings::TimeZoneDialog,
    shot: Option<crate::shot::Shot>,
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
            titlebar: crate::titlebar::TitleBar::default(),
            hidden,
            shot,
            tz_dialog: Default::default(),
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
        let key = (a.seed.clone(), a.mode, a.variant, dark);
        if self.theme_key.as_ref() == Some(&key) {
            return;
        }
        self.theme_key = Some(key);
        let theme = theme_of(&self.cfg, dark);
        theme.install(ctx);
    }

    fn snack(&mut self, text: String) {
        self.snack_id += 1;
        self.snacks.push((self.snack_id, text));
    }
}

/// The colours for the settings' appearance.
pub fn theme_of(cfg: &Config, dark: bool) -> Theme {
    let a = &cfg.appearance;
    let seed = u32::from_str_radix(a.seed.trim().trim_start_matches('#'), 16).unwrap_or(0x6750A4) | 0xFF00_0000;
    let variant = match a.variant {
        CfgVariant::Fidelity => SchemeVariant::Fidelity,
        CfgVariant::TonalSpot => SchemeVariant::TonalSpot,
        CfgVariant::Vibrant => SchemeVariant::Vibrant,
    };
    Theme::new(ColorScheme::from_seed(seed, variant, dark, Contrast::Standard), dark)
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

    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        if let Some(s) = self.bridge.snapshot() {
            self.snap = Some(s);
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
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(true));
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        } else if toggle {
            ctx.send_viewport_cmd(egui::ViewportCommand::Visible(false));
            self.hidden = true;
        }
        self.bridge.main_visible.store(!self.hidden && !minimized, Ordering::Relaxed);
        if self.bridge.take_toggle_mini() {
            self.mini.toggle();
        }
        self.sync_theme(ctx);
        // The child windows live while this one runs, shown or hidden.
        if let Some(snap) = &self.snap {
            self.mini.show(ctx, snap);
            self.overlay.show(ctx, snap);
        }
        // The timer's seconds: the backend wakes us on every change; a slow tick keeps
        // animations honest when nothing else does.
        ctx.request_repaint_after(Duration::from_secs(1));
        if let Some(s) = &mut self.shot {
            match s.frame(ctx, &self.shared) {
                Some(crate::shot::Ask::Route(r)) => {
                    self.route = r;
                    self.screens.entered(r);
                }
                Some(crate::shot::Ask::Mini) => self.mini.toggle(),
                None => {}
            }
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if self.hidden {
            return;
        }
        let Some(snap) = self.snap.clone() else { return };
        let ctx = ui.ctx().clone();
        let theme = Theme::get(&ctx);
        let s = theme.scheme;
        self.titlebar.sync(&ctx, frame, self.cfg.appearance.mode);
        ui.painter().rect_filled(ui.max_rect(), 0.0, s.surface);

        let full = ui.max_rect();
        let rail_w = nikgob_md3e::components::rail::COLLAPSED_WIDTH;
        let rail_rect = Rect::from_min_max(full.min, egui::pos2(full.left() + rail_w, full.bottom()));
        let content = Rect::from_min_max(egui::pos2(full.left() + rail_w, full.top()), full.max);

        // Destinations: Meals only while it is on.
        let mut routes = vec![Route::Today, Route::Plan];
        if snap.meta.meals {
            routes.push(Route::Meals);
        }
        routes.extend([Route::Block, Route::Log]);
        if !snap.meta.meals && self.route == Route::Meals {
            self.route = Route::Today;
        }
        let labels: Vec<String> = routes.iter().map(|r| r.label()).collect();
        let items: Vec<RailItem<'_>> = routes
            .iter()
            .zip(&labels)
            .map(|(r, l)| RailItem { icon: r.icon(), label: l, badge: (*r == Route::Today && snap.view.phase.kind == "await").then_some(0) })
            .collect();
        let settings_label = Route::Settings.label();
        let bottom = [RailItem { icon: Icon::Settings, label: &settings_label, badge: None }];
        let rail = ui
            .scope_builder(UiBuilder::new().max_rect(rail_rect), |ui| {
                ui.set_clip_rect(rail_rect);
                NavRail {
                    id: egui::Id::new("cm-rail"),
                    expansion: 0.0,
                    fab: None,
                    items: &items,
                    bottom: &bottom,
                    selected: routes.iter().position(|r| *r == self.route),
                    bottom_selected: (self.route == Route::Settings).then_some(0),
                }
                .show(ui)
            })
            .inner;
        let mut navigate = rail.clicked.map(|i| routes[i]).or(rail.bottom_clicked.map(|_| Route::Settings));

        ui.scope_builder(UiBuilder::new().max_rect(content.shrink2(egui::vec2(24.0, 0.0))), |ui| {
            // The screen's title, and the problems the user must know about (no admin rights).
            ui.add_space(20.0);
            ui.label(TypeRole::HeadlineSmall.style().rich(self.route.title(), s.on_surface));
            let mut problems = vec![];
            if !snap.meta.admin && snap.view.lock.base {
                problems.push(if cfg!(target_os = "linux") { tr("main_sites_are_not_blocked_the_appimage") } else { tr("main_clockmanage_runs_without_administrator_right") }.to_string());
            }
            if let Some(e) = &snap.meta.blocker_error {
                problems.push(e.clone());
            }
            if !problems.is_empty() {
                crate::widgets::banner(ui, &problems.join(" "));
            }
            ui.add_space(12.0);
            let mut c = Ctx { shared: &self.shared, snap: &snap, cfg: &self.cfg, jobs: &self.jobs, navigate: &mut navigate, bridge: &self.bridge };
            self.screens.show(self.route, ui, &mut c);
            // The first start asks which clock the day goes by.
            self.tz_dialog.show(ui.ctx(), &c);
        });
        if let Some(r) = navigate {
            if r != self.route {
                self.route = r;
                self.screens.entered(r);
            }
        }

        // Snackbars over the bottom of the content.
        let items: Vec<SnackbarItem<'_>> = self.snacks.iter().map(|(id, t)| SnackbarItem::new(*id, t).longer(if t.len() > 80 { 7.0 } else { 0.0 })).collect();
        let ev = SnackbarHost::new("cm-snacks").max_visible(2).show(&ctx, content, 16.0, &items);
        self.snacks.retain(|(id, _)| !ev.dismissed.contains(id));
    }
}
