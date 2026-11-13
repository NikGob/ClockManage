//! "Еда" (Meals, an optional feature): the agent's picks of restaurants and stores with their
//! dishes, "Pick now", and the settings: the diet, the delivery service and address, meal
//! times, the paired iPhone and the agent. The screen shows only while Meals is on.

mod money;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, meals, Shared};
use clockmanage_core::config::fmt_hm;
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::{Meals as MealsCfg, PickVenue, Picks};
use clockmanage_core::tr;
use clockmanage_core::Config;
use egui::{Align, CornerRadius, Layout, Sense, Ui, UiBuilder};
use nikgob_md3e::components::{tooltip, Button, ConnectedGroup, FilterChip, IconButton, InputChip, LoadingIndicator, Size, Style, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::{Ctx, Loader};
use crate::widgets;
use money::money;

/// What `meals_state` says, kept between frames.
#[derive(Clone)]
struct St {
    /// The brand name of the chosen service.
    service: String,
    services: Vec<(&'static str, &'static str)>,
    claude: Option<String>,
    picks: Option<Picks>,
    running: bool,
    error: Option<String>,
    paired: bool,
}

impl From<meals::MealsView> for St {
    fn from(v: meals::MealsView) -> Self {
        Self { service: v.service.to_owned(), services: v.services, claude: v.claude, picks: v.picks, running: v.running, error: v.error, paired: v.paired }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Picks,
    Settings,
}

/// − value + limits, like the steppers in Settings.
struct Step {
    min: f64,
    max: f64,
    step: f64,
}

const STEP_KM: Step = Step { min: 0.5, max: 15.0, step: 0.5 };
const STEP_LEAD: Step = Step { min: 5.0, max: 180.0, step: 5.0 };

/// One config save at a time: each applies its change to the newest config.
static SAVING: Mutex<()> = Mutex::new(());

#[derive(Default)]
pub struct Meals {
    state: Loader<St>,
    tab: Option<Tab>,
    /// The diet being edited (`None`: the saved one shows).
    draft: Option<String>,
    diet_saved: Arc<AtomicBool>,
    /// The address being typed (`None`: the saved one shows).
    addr: Option<String>,
    addr_saved: Arc<AtomicBool>,
    finding: Arc<AtomicBool>,
    picking: Arc<AtomicBool>,
    new_time: String,
    /// The custom agent command being typed.
    agent_cmd: Option<String>,
}

/// Ready diets: (id, name, text), built when drawn so the texts are in the current language.
fn presets() -> [(&'static str, &'static str, &'static str); 3] {
    [
        ("brain", tr("meals_max_for_the_brain"), tr("meals_goal_a_clear_steady_mind")),
        ("protein", tr("meals_brain_protein"), tr("meals_goal_plenty_of_protein_for")),
        ("light", tr("meals_brain_light"), tr("meals_goal_lose_weight_slowly_while")),
    ]
}

fn kind_name(kind: &str) -> &'static str {
    match kind {
        "breakfast" => tr("meals_breakfast"),
        "lunch" => tr("meals_lunch"),
        "dinner" => tr("meals_dinner"),
        _ => tr("meals_food_picks"),
    }
}

/// The address and the diet are set: there is something to pick.
fn ready(cfg: &Config) -> bool {
    let m = &cfg.meals;
    !m.diet.trim().is_empty() && m.lat.is_some() && m.lon.is_some()
}

/// Apply `f` to the newest config's meals and save it (on a backend thread).
fn save_now(s: &Arc<Shared>, f: impl FnOnce(&mut MealsCfg)) -> Result<(), String> {
    let _one = SAVING.lock().unwrap_or_else(|e| e.into_inner());
    let mut cfg = app::get_config(s);
    f(&mut cfg.meals);
    app::save_config(s, cfg).map(|_| ())
}

/// Save a change off the UI thread; `ok` is the snackbar on success, `done` is set then.
fn save(c: &Ctx<'_>, ok: Option<String>, done: Option<Arc<AtomicBool>>, f: impl FnOnce(&mut MealsCfg) + Send + 'static) {
    let job = move |s: &Arc<Shared>| {
        save_now(s, f)?;
        if let Some(d) = done {
            d.store(true, Ordering::Relaxed);
        }
        Ok(())
    };
    match ok {
        Some(text) => c.run_say(move |s| job(s).map(|()| text)),
        None => c.run(job),
    }
}

fn open(c: &Ctx<'_>, url: String) {
    c.run(move |_| meals::open_url(&url));
}

/// A round badge with an icon (the web's `.badge`).
fn badge(ui: &mut Ui, icon: Icon) {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, _) = ui.allocate_exact_size(egui::vec2(40.0, 40.0), Sense::hover());
    ui.painter().rect_filled(rect, CornerRadius::same(20), s.secondary_container);
    icon.widget(false, s.on_secondary_container, 20.0).paint_at(ui, egui::Rect::from_center_size(rect.center(), egui::vec2(20.0, 20.0)));
}

/// A settings row: an optional badge, the title and a wrapped description on the left, the
/// controls on the right.
fn setting(ui: &mut Ui, lead: Option<Icon>, title: Option<&str>, desc: Option<&str>, right: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.horizontal(|ui| {
        if let Some(i) = lead {
            badge(ui, i);
            ui.add_space(4.0);
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            right(ui);
            ui.with_layout(Layout::top_down(Align::Min), |ui| {
                if let Some(t) = title {
                    widgets::text(ui, TypeRole::TitleSmall, t, s.on_surface);
                }
                if let Some(d) = desc {
                    widgets::muted(ui, d);
                }
            });
        });
    });
}

/// "−  value unit  +".
fn stepper(ui: &mut Ui, id: &str, value: f64, lim: &Step, unit: &str) -> Option<f64> {
    let s = Theme::get(ui.ctx()).scheme;
    let mut out = None;
    // Right to left: + first.
    let more = ui.add(IconButton::new(Icon::Add).size(Size::Xs).enabled(value + lim.step <= lim.max).tooltip(tr("settings_more")).id_salt((id, "more")));
    ui.label(TypeRole::TitleSmall.style().rich(format!("{} {unit}", widgets::dec(value, 1)), s.on_surface));
    let less = ui.add(IconButton::new(Icon::Remove).size(Size::Xs).enabled(value - lim.step >= lim.min).tooltip(tr("settings_less")).id_salt((id, "less")));
    if more.clicked() {
        out = Some(1.0);
    }
    if less.clicked() {
        out = Some(-1.0);
    }
    out
}

fn step(v: f64, d: f64, lim: &Step) -> f64 {
    (v + d * lim.step).clamp(lim.min, lim.max)
}

impl Meals {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        if !c.snap.meta.meals {
            return;
        }
        if self.diet_saved.swap(false, Ordering::Relaxed) {
            self.draft = None;
        }
        if self.addr_saved.swap(false, Ordering::Relaxed) {
            self.addr = None;
        }
        let st = self.state.get(c, |s| Ok(St::from(meals::meals_state(s)))).and_then(|g| g.clone());
        let st = match st {
            None => {
                ui.add(LoadingIndicator::new());
                return;
            }
            Some(Err(e)) => {
                widgets::banner(ui, &e);
                return;
            }
            Some(Ok(st)) => st,
        };
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            let w = ui.available_width().min(760.0);
            ui.allocate_ui(egui::vec2(w, 0.0), |ui| {
                ui.set_width(w);
                self.body(ui, c, &st);
            });
            ui.add_space(24.0);
        });
    }

    /// Opened, or Meals or the iPhone changed: fetch the state again.
    pub fn entered(&mut self) {
        self.state.reload();
    }

    fn body(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &St) {
        // Until the address and the diet are set there is nothing to pick: open on Settings.
        let shown = self.tab.unwrap_or(if ready(c.cfg) { Tab::Picks } else { Tab::Settings });
        ui.horizontal(|ui| {
            let labels = [tr("meals_picks"), tr("main_settings")];
            ui.allocate_ui(egui::vec2(320.0, Size::S.height()), |ui| {
                let sel = usize::from(shown == Tab::Settings);
                if let Some(i) = ConnectedGroup::new("cm-meals-tab", &labels).show(ui, sel) {
                    self.tab = Some(if i == 0 { Tab::Picks } else { Tab::Settings });
                }
            });
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let busy = self.picking.load(Ordering::Relaxed);
                if ui.add(Button::new(tr("meals_pick_now")).icon(Icon::Restaurant).style(Style::Tonal).enabled(!busy)).clicked() {
                    self.picking.store(true, Ordering::Relaxed);
                    let flag = self.picking.clone();
                    c.run(move |s| {
                        let r = meals::meals_pick_now(s);
                        flag.store(false, Ordering::Relaxed);
                        r
                    });
                }
            });
        });
        ui.add_space(16.0);
        match shown {
            Tab::Picks => self.picks_tab(ui, c, st),
            Tab::Settings => self.settings_tab(ui, c, st),
        }
    }

    /// The agent is picking, or its last run failed.
    fn status(ui: &mut Ui, st: &St) {
        let s = Theme::get(ui.ctx()).scheme;
        if st.running {
            ui.horizontal(|ui| {
                ui.add(LoadingIndicator::new().size(40.0));
                widgets::muted(ui, tr("meals_the_agent_is_picking_food"));
            });
        } else if let Some(e) = &st.error {
            ui.horizontal(|ui| {
                badge(ui, Icon::Warning);
                widgets::text(ui, TypeRole::BodyMedium, e, s.error);
            });
        }
    }

    fn picks_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &St) {
        let s = Theme::get(ui.ctx()).scheme;
        let has_status = st.running || st.error.is_some();
        let Some(p) = st.picks.as_ref().filter(|p| !p.venues.is_empty()) else {
            let ok = ready(c.cfg);
            widgets::surface(ui, s.surface_container_low, |ui| {
                if has_status {
                    Self::status(ui, st);
                    ui.add_space(8.0);
                }
                let hint = if ok { tr("meals_no_picks_yet_before_each_meal") } else { tr("meals_set_the_address_first") };
                setting(ui, None, None, Some(hint), |ui| {
                    if !ok && ui.add(Button::new(tr("main_settings")).icon(Icon::Settings).style(Style::Tonal)).clicked() {
                        self.tab = Some(Tab::Settings);
                    }
                });
            });
            return;
        };
        let service = if p.service.is_empty() { st.service.clone() } else { p.service.clone() };
        let title = if p.meal.is_empty() { kind_name(&p.kind).to_owned() } else { tr!("meals_kind_at", kind = kind_name(&p.kind), time = p.meal) };
        widgets::heading(ui, &title);
        widgets::muted(ui, &tr!("meals_picked_at_tap_a_dish", time = widgets::hm(p.at, c.snap.meta.tz_offset_min), service = service));
        ui.add_space(8.0);
        if has_status {
            widgets::surface(ui, s.surface_container_low, |ui| Self::status(ui, st));
            ui.add_space(12.0);
        }
        for (store, label, icon) in [(false, tr("meals_restaurants"), Icon::Restaurant), (true, tr("meals_from_stores"), Icon::Cart)] {
            let list: Vec<&PickVenue> = p.venues.iter().filter(|v| v.store == store).collect();
            if list.is_empty() {
                continue;
            }
            ui.horizontal(|ui| {
                ui.add(icon.widget(false, s.on_surface_variant, 20.0));
                ui.label(TypeRole::TitleSmall.style().rich(label, s.on_surface_variant));
            });
            ui.add_space(8.0);
            for (i, v) in list.into_iter().enumerate() {
                ui.push_id((store, i), |ui| venue_card(ui, c, v, &service));
                ui.add_space(12.0);
            }
        }
    }

    fn settings_tab(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, st: &St) {
        let s = Theme::get(ui.ctx()).scheme;
        let m = c.cfg.meals.clone();
        let card = s.surface_container_low;

        // The diet.
        widgets::heading(ui, tr("meals_diet"));
        widgets::muted(ui, tr("meals_in_your_own_words_rules_banned"));
        ui.add_space(8.0);
        widgets::surface(ui, card, |ui| {
            let mut diet = self.draft.clone().unwrap_or_else(|| m.diet.clone());
            ui.horizontal_wrapped(|ui| {
                widgets::muted(ui, tr("meals_ready_diets"));
                for (id, name, text) in presets() {
                    if ui.add(FilterChip::new(name, diet == text).id_salt(("preset", id))).clicked() {
                        self.draft = Some(text.to_owned());
                        diet = text.to_owned();
                    }
                }
            });
            ui.add_space(8.0);
            egui::Frame::new()
                .stroke(egui::Stroke::new(1.0, s.outline))
                .corner_radius(CornerRadius::same(4))
                .inner_margin(egui::Margin::symmetric(16, 12))
                .show(ui, |ui| {
                    let edit = egui::TextEdit::multiline(&mut diet)
                        .id_salt("cm-meals-diet")
                        .frame(egui::Frame::NONE)
                        .margin(egui::Margin::ZERO)
                        .font(TypeRole::BodyLarge.font_id())
                        .text_color(s.on_surface)
                        .desired_rows(8)
                        .desired_width(f32::INFINITY)
                        .show(ui);
                    if edit.response.changed() {
                        self.draft = Some(diet.clone());
                    }
                });
            if self.draft.as_ref().is_some_and(|d| *d != m.diet) {
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add(Button::new(tr("meals_save_the_diet")).icon(Icon::Check).style(Style::Tonal)).clicked() {
                        let text = diet.trim().to_owned();
                        save(c, Some(tr("meals_the_diet_was_updated").to_owned()), Some(self.diet_saved.clone()), move |m| m.diet = text);
                    }
                    if ui.add(Button::new(tr("ui_cancel")).style(Style::Text)).clicked() {
                        self.draft = None;
                    }
                });
            }
        });
        ui.add_space(24.0);

        // Delivery: the service, the address, the distance.
        widgets::heading(ui, tr("meals_delivery"));
        ui.add_space(8.0);
        widgets::surface(ui, card, |ui| {
            widgets::text(ui, TypeRole::TitleSmall, tr("meals_delivery_service"), s.on_surface);
            ui.add_space(4.0);
            let names: Vec<&str> = st.services.iter().map(|(_, n)| *n).collect();
            let sel = st.services.iter().position(|(id, _)| *id == m.service).unwrap_or(0);
            if let Some(i) = ConnectedGroup::new("cm-meals-service", &names).show(ui, sel) {
                let id = st.services[i].0.to_owned();
                save(c, None, None, move |m| m.service = id);
            }
            ui.add_space(16.0);
            widgets::text(ui, TypeRole::TitleSmall, tr("meals_address"), s.on_surface);
            ui.add_space(4.0);
            let finding = self.finding.load(Ordering::Relaxed);
            let mut find = false;
            ui.horizontal(|ui| {
                let mut addr = self.addr.clone().unwrap_or_else(|| m.address.clone());
                let w = (ui.available_width() - 130.0).max(160.0);
                let out = TextField::new(&mut addr, tr("meals_address")).placeholder(tr("meals_street_house_city")).width(w).id_salt("cm-meals-addr").show(ui);
                if out.response.changed() {
                    self.addr = Some(addr.clone());
                }
                let b = ui.add(Button::new(tr("meals_find")).icon(Icon::Search).style(Style::Tonal).enabled(!finding));
                find = (b.clicked() || out.submitted) && !finding;
            });
            if find {
                self.find_address(c, &m);
            }
            let wh = match (m.lat, m.lon) {
                (Some(lat), Some(lon)) => tr!("meals_location_lat_lon", lat = coord(lat), lon = coord(lon)),
                _ => tr("meals_no_address_yet").to_owned(),
            };
            ui.horizontal(|ui| {
                ui.add(Icon::Pin.widget(false, s.on_surface_variant, 18.0));
                widgets::muted(ui, &wh);
            });
            ui.add_space(16.0);
            setting(ui, None, Some(tr("meals_not_farther_than")), Some(tr("meals_restaurants_farther_away_are_never_offered")), |ui| {
                if let Some(d) = stepper(ui, "max_km", m.max_km, &STEP_KM, tr("meals_km")) {
                    save(c, None, None, move |m| m.max_km = step(m.max_km, d, &STEP_KM));
                }
            });
        });
        ui.add_space(24.0);

        // Meal times and how early the agent starts.
        widgets::heading(ui, tr("meals_meal_times"));
        ui.add_space(8.0);
        widgets::surface(ui, card, |ui| {
            ui.horizontal_wrapped(|ui| {
                if m.times.is_empty() {
                    widgets::muted(ui, tr("meals_no_meal_times_the_agent_picks"));
                }
                for &t in &m.times {
                    let out = InputChip::new(fmt_hm(t)).id_salt(("time", t)).show(ui);
                    tooltip(out.response, &tr!("meals_remove_time", time = fmt_hm(t)), None);
                    if out.removed {
                        save(c, None, None, move |m| m.times.retain(|&x| x != t));
                    }
                }
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                let out = TextField::new(&mut self.new_time, "").placeholder("13:00").width(120.0).id_salt("cm-meals-time").show(ui);
                let add = ui.add(Button::new(tr("meals_add_a_time")).icon(Icon::Add).style(Style::Text)).clicked();
                if add || out.submitted {
                    match parse_time(&self.new_time) {
                        Some(t) => {
                            self.new_time.clear();
                            save(c, None, None, move |m| {
                                if !m.times.contains(&t) {
                                    m.times.push(t);
                                }
                                m.times.sort_unstable();
                            });
                        }
                        None => c.say(tr("meals_times_look_like_13_00_19_00")),
                    }
                }
            });
            ui.add_space(16.0);
            setting(ui, None, Some(tr("meals_pick_ahead")), Some(tr("meals_how_long_before_a_meal_the")), |ui| {
                if let Some(d) = stepper(ui, "lead_min", f64::from(m.lead_min), &STEP_LEAD, tr("overlay_min")) {
                    save(c, None, None, move |m| m.lead_min = step(f64::from(m.lead_min), d, &STEP_LEAD) as u32);
                }
            });
        });
        ui.add_space(24.0);

        // The paired iPhone.
        widgets::heading(ui, tr("meals_iphone"));
        ui.add_space(8.0);
        widgets::surface(ui, card, |ui| {
            let title = if st.paired { tr("meals_iphone_connected") } else { tr("meals_no_iphone_yet") };
            setting(ui, Some(Icon::Phone), Some(title), Some(tr("meals_picks_also_come_as_notifications_to")), |_| {});
        });
        ui.add_space(24.0);

        // The agent that picks.
        widgets::heading(ui, tr("meals_agent"));
        widgets::muted(ui, tr("meals_before_each_meal_clockmanage_asks_this"));
        ui.add_space(8.0);
        widgets::surface(ui, card, |ui| {
            widgets::text(ui, TypeRole::TitleSmall, tr("meals_who_picks"), s.on_surface);
            ui.add_space(4.0);
            let agents = [("claude", tr("meals_claude_code")), ("custom", tr("meals_custom_command"))];
            let names = agents.map(|a| a.1);
            let sel = usize::from(m.agent == "custom");
            if let Some(i) = ConnectedGroup::new("cm-meals-agent", &names).show(ui, sel) {
                let agent = agents[i].0.to_owned();
                save(c, None, None, move |m| m.agent = agent);
            }
            ui.add_space(12.0);
            if m.agent == "custom" {
                let mut cmd = self.agent_cmd.clone().unwrap_or_else(|| m.agent_cmd.clone());
                let out = TextField::new(&mut cmd, tr("meals_custom_command")).placeholder("codex exec --skip-git-repo-check -").id_salt("cm-meals-agent-cmd").show(ui);
                if out.response.changed() {
                    self.agent_cmd = Some(cmd.clone());
                }
                // Saved when the field is left or Enter is pressed, as the web's `change`.
                if (out.submitted || out.response.lost_focus())
                    && let Some(cmd) = self.agent_cmd.take()
                {
                    let cmd = cmd.trim().to_owned();
                    if cmd != m.agent_cmd {
                        save(c, None, None, move |m| m.agent_cmd = cmd);
                    }
                }
                ui.add_space(4.0);
                widgets::muted(ui, &tr!("meals_the_task_comes_on_stdin", url = "{mcp_url}", config = "{mcp_config}"));
            } else {
                let (icon, text) = match &st.claude {
                    Some(path) => (Icon::Check, tr!("meals_found_it_runs_on_its_own", path = path)),
                    None => (Icon::Warning, tr("meals_claude_code_isnt_found_install_it").to_owned()),
                };
                setting(ui, Some(icon), None, Some(&text), |_| {});
            }
        });
    }

    /// Find the typed address, then save it with its location (the geocoder's label as the
    /// snackbar).
    fn find_address(&mut self, c: &Ctx<'_>, m: &MealsCfg) {
        let address = self.addr.clone().unwrap_or_else(|| m.address.clone()).trim().to_owned();
        if address.is_empty() {
            return;
        }
        self.finding.store(true, Ordering::Relaxed);
        let (finding, done) = (self.finding.clone(), self.addr_saved.clone());
        c.run_say(move |s| {
            let r = meals::meals_geocode(s, &address);
            finding.store(false, Ordering::Relaxed);
            let r = r?;
            let (lat, lon) = (r["lat"].as_f64(), r["lon"].as_f64());
            let label = r["label"].as_str().unwrap_or(&address).to_owned();
            save_now(s, move |m| {
                m.address = address;
                m.lat = lat;
                m.lon = lon;
            })?;
            done.store(true, Ordering::Relaxed);
            Ok(label)
        });
    }
}

/// A restaurant or a store: its name, distance and delivery time, a link to it, the picked
/// dishes (each opens on the service) and their total.
fn venue_card(ui: &mut Ui, c: &Ctx<'_>, v: &PickVenue, service: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    widgets::surface(ui, s.surface_container, |ui| {
        // The venue's photo over the card; the badge below stands in while it loads.
        if !v.image.is_empty() {
            let w = ui.available_width();
            if crate::photos::show(ui, &v.image, egui::vec2(w, (w * 0.3).min(160.0)), 20) {
                ui.add_space(12.0);
            }
        }
        setting(ui, Some(if v.store { Icon::Cart } else { Icon::Restaurant }), Some(&v.name), Some(&tr!("meals_km_min", km = widgets::dec(v.km, 2), eta = v.eta)), |ui| {
            if ui.add(Button::new(tr!("meals_open_in_service", service = service)).icon(Icon::Open).style(Style::Tonal).size(Size::S)).clicked() {
                open(c, v.url.clone());
            }
        });
        if !v.dishes.is_empty() {
            ui.add_space(8.0);
        }
        let tip = tr!("meals_opens_the_dish_on_service", service = service);
        for (i, d) in v.dishes.iter().enumerate() {
            let slot = ui.painter().add(egui::Shape::Noop);
            let resp = ui
                .scope_builder(UiBuilder::new().id_salt(("dish", i)).sense(Sense::click()), |ui| {
                    egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.horizontal(|ui| {
                            crate::photos::show(ui, &d.image, egui::vec2(56.0, 56.0), 12);
                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.label(TypeRole::TitleSmall.style().rich(money(d.price, &d.currency), s.on_surface));
                                ui.with_layout(Layout::top_down(Align::Min), |ui| {
                                    widgets::text(ui, TypeRole::BodyLarge, &d.name, s.on_surface);
                                    if !d.why.is_empty() {
                                        widgets::muted(ui, &d.why);
                                    }
                                });
                            });
                        });
                    });
                })
                .response;
            if resp.hovered() {
                ui.painter().set(slot, egui::Shape::rect_filled(resp.rect, CornerRadius::same(12), nikgob_md3e::with_opacity(s.on_surface, 0.08)));
            }
            let resp = tooltip(resp.on_hover_cursor(egui::CursorIcon::PointingHand), &tip, None);
            if resp.clicked() {
                open(c, d.url.clone());
            }
        }
        if v.dishes.len() > 1 {
            ui.add_space(4.0);
            ui.separator();
            let total: i64 = v.dishes.iter().map(|d| d.price).sum();
            egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 4)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.label(TypeRole::TitleSmall.style().rich(money(total, &v.dishes[0].currency), s.on_surface));
                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                        widgets::muted(ui, tr("meals_total"));
                    });
                });
            });
        }
    });
}

/// A coordinate with four decimals ("55,7512" in Russian), as the web shows it.
fn coord(x: f64) -> String {
    let t = format!("{x:.4}");
    if clockmanage_core::i18n::get() == clockmanage_core::i18n::Lang::Ru { t.replace('.', ",") } else { t }
}

/// "13:00" or "13" as minutes after midnight.
fn parse_time(text: &str) -> Option<u32> {
    let t = text.trim();
    clockmanage_core::clock::parse_hm(t).or_else(|| t.parse::<u32>().ok().filter(|h| *h < 24).map(|h| h * 60))
}
