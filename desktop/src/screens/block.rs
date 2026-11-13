//! "Блокировка": the lock state with its padlock, the block list (sites, .exe apps, phone
//! apps), the Firefox restart, access in breaks and emergency access.

mod padlock;

use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::config::DayKind;
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use clockmanage_core::Config;
use egui::text::LayoutJob;
use egui::{Align, Color32, Layout, Ui};
use nikgob_md3e::components::{Button, IconButton, InputChip, LoadingIndicator, Style, Switch, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::dialogs::EmergencyDialog;
use crate::app::Ctx;
use crate::widgets::{self, hm, mmss};

/// The longest a line of this screen runs, as the web UI's `.readable`.
const READABLE: f32 = 760.0;

#[derive(Default)]
pub struct Block {
    /// The config as this screen last saved it (a switch shows its new state at once);
    /// `None`: the one the backend pushed last.
    cfg: Option<Config>,
    /// What the add fields hold, by [`List`].
    inputs: [String; 3],
    /// The add field to focus on the next frame (after an add).
    focus: Option<List>,
    saves: Vec<Save>,
    seq: u64,
    firefox: Option<Job<()>>,
    emergency: EmergencyDialog,
    /// Emergency accesses today when the dialog opened from here: one more means it opened.
    emergency_from: Option<usize>,
    hero: padlock::Hero,
}

/// One of the three lists on the screen.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Sites,
    Apps,
    Phone,
}

impl List {
    fn of(self, c: &Config) -> &Vec<String> {
        match self {
            List::Sites => &c.blocklist.sites,
            List::Apps => &c.blocklist.apps,
            List::Phone => &c.phone.apps,
        }
    }

    fn of_mut(self, c: &mut Config) -> &mut Vec<String> {
        match self {
            List::Sites => &mut c.blocklist.sites,
            List::Apps => &mut c.blocklist.apps,
            List::Phone => &mut c.phone.apps,
        }
    }
}

/// What to say once a save is through.
enum After {
    Nothing,
    /// The list had `before` entries: one more means `val` went in (the backend drops what
    /// isn't a site or an app name, a duplicate and system apps).
    Added {
        list: List,
        before: usize,
        val: String,
    },
    Removed {
        name: String,
    },
}

struct Save {
    job: Job<Config>,
    seq: u64,
    after: After,
}

/// A backend call on its own thread; its result is picked up by the next frame.
struct Job<T> {
    slot: Arc<Mutex<Option<Result<T, String>>>>,
}

impl<T: Send + 'static> Job<T> {
    fn start(c: &Ctx<'_>, ctx: &egui::Context, f: impl FnOnce(&Arc<Shared>) -> Result<T, String> + Send + 'static) -> Self {
        let slot: Arc<Mutex<Option<Result<T, String>>>> = Arc::default();
        let (out, shared, ctx) = (slot.clone(), c.shared.clone(), ctx.clone());
        std::thread::spawn(move || {
            let r = f(&shared);
            *out.lock().unwrap_or_else(|e| e.into_inner()) = Some(r);
            ctx.request_repaint();
        });
        Self { slot }
    }

    fn take(&self) -> Option<Result<T, String>> {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).take()
    }
}

impl Block {
    pub fn show(&mut self, ui: &mut Ui, c: &mut Ctx<'_>) {
        let ctx = ui.ctx().clone();
        self.collect(c);
        let v = c.snap.view.clone();
        // An emergency access opened from here: the backend took the phrase.
        if self.emergency_from.is_some_and(|from| v.emergency_count > from) {
            self.emergency_from = None;
            c.say(tr!("blocking_emergency_access_for_min_logged", emergency_min = c.cfg.emergency_min));
        }
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.set_max_width(ui.available_width().min(READABLE));
            self.hero.show(ui, c, &v);
            self.lists(ui, c, &ctx, &v);
            self.break_access(ui, c, &ctx, &v);
            self.emergency_section(ui, c, &v);
            good_to_know(ui);
            ui.add_space(24.0);
        });
        self.emergency.show(&ctx, c);
    }

    pub fn entered(&mut self) {
        self.cfg = None;
        self.emergency_from = None;
        // The lock may have gone on meanwhile: no click on the way back.
        self.hero = padlock::Hero::default();
    }

    pub fn config_changed(&mut self) {
        self.cfg = None;
    }

    /// The config the screen shows.
    fn cfg<'a>(&'a self, c: &'a Ctx<'_>) -> &'a Config {
        self.cfg.as_ref().unwrap_or(c.cfg)
    }

    /// Save `next`; `shown` puts it on screen before the backend answers (a switch).
    fn save(&mut self, c: &Ctx<'_>, ctx: &egui::Context, next: Config, shown: bool, after: After) {
        if shown {
            self.cfg = Some(next.clone());
        }
        self.seq += 1;
        let job = Job::start(c, ctx, move |s| app::save_config(s, next));
        self.saves.push(Save { job, seq: self.seq, after });
    }

    /// The saves and the Firefox restart that came back.
    fn collect(&mut self, c: &Ctx<'_>) {
        let mut i = 0;
        while i < self.saves.len() {
            let Some(r) = self.saves[i].job.take() else {
                i += 1;
                continue;
            };
            let Save { seq, after, .. } = self.saves.remove(i);
            let latest = seq == self.seq;
            match r {
                Ok(saved) => {
                    match after {
                        After::Nothing => {}
                        After::Added { list, before, val } => {
                            let now = list.of(&saved);
                            match now.last().filter(|_| now.len() > before) {
                                Some(last) => c.say(format!("{}: {last}", tr("blocking_added"))),
                                None => c.say(tr!("blocking_not_added_not_a_site_or", val = val)),
                            }
                            self.inputs[list as usize].clear();
                            self.focus = Some(list);
                        }
                        After::Removed { name } => c.say(format!("{}: {name}", tr("blocking_removed"))),
                    }
                    if latest {
                        self.cfg = Some(saved);
                    }
                }
                // Refused: the switch goes back, an added text stays for a fix.
                Err(e) => {
                    c.say(e);
                    if latest {
                        self.cfg = None;
                    }
                }
            }
        }
        if let Some(r) = self.firefox.as_ref().and_then(Job::take) {
            self.firefox = None;
            match r {
                Ok(()) => c.say(tr("blocking_firefox_restarted_your_tabs_will_be")),
                Err(e) => c.say(e),
            }
        }
    }

    /// Sites (with the Firefox line), apps and phone apps.
    fn lists(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, ctx: &egui::Context, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        let fill = s.surface_container_low;
        // During the lock the lists only grow.
        let locked = v.lock.base && v.lock.reason != "completed";

        section(ui, tr("blocking_sites"));
        widgets::surface(ui, fill, |ui| {
            self.list(ui, c, ctx, List::Sites, locked);
            ui.add_space(12.0);
            self.add_row(ui, c, ctx, List::Sites, tr("blocking_add_site"), tr("blocking_reddit_com_or_youtube_com_shorts"), fill);
            ui.add_space(12.0);
            let muted = s.on_surface_variant;
            let st = TypeRole::BodyMedium.style();
            let mut job = LayoutJob::default();
            job.append(&format!("{} ", tr("blocking_a_path_like")), 0.0, st.text_format(muted));
            job.append("youtube.com/shorts", 0.0, st.with_weight(700).text_format(muted));
            job.append(&format!(" {}", tr("blocking_closes_only_that_section_the_rest")), 0.0, st.text_format(muted));
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).wrap());
            ui.add_space(12.0);
            divider(ui);
            ui.add_space(4.0);
            let mut on = self.cfg(c).restart_firefox;
            let mut changed = false;
            row(
                ui,
                96.0,
                |ui| {
                    widgets::text(ui, TypeRole::BodyLarge, tr("blocking_restart_firefox_when_the_lock_starts"), s.on_surface);
                },
                |ui| {
                    changed = ui.add(Switch::new(&mut on).label(tr("blocking_restart_firefox_when_the_lock_starts"))).changed();
                    ui.add_space(8.0);
                    // A restart takes seconds: the button waits for it.
                    if self.firefox.is_some() {
                        ui.add(LoadingIndicator::new().size(40.0));
                    } else if ui.add(IconButton::new(Icon::Refresh).tooltip(tr("blocking_restart_firefox_now"))).clicked() {
                        self.firefox = Some(Job::start(c, ctx, app::restart_firefox));
                    }
                },
            );
            if changed {
                let mut next = self.cfg(c).clone();
                next.restart_firefox = on;
                self.save(c, ctx, next, true, After::Nothing);
            }
        });

        section(ui, tr("blocking_apps"));
        widgets::surface(ui, fill, |ui| {
            self.list(ui, c, ctx, List::Apps, locked);
            ui.add_space(12.0);
            self.add_row(ui, c, ctx, List::Apps, tr("blocking_add_an_app_process_name"), "Steam.exe", fill);
            ui.add_space(12.0);
            widgets::muted(ui, tr("blocking_if_an_app_is_running_during"));
        });

        section(ui, tr("blocking_phone_apps"));
        widgets::surface(ui, fill, |ui| {
            self.list(ui, c, ctx, List::Phone, locked);
            ui.add_space(12.0);
            self.add_row(ui, c, ctx, List::Phone, tr("blocking_add_android_package_name"), "com.zhiliaoapp.musically", fill);
            ui.add_space(12.0);
            widgets::muted(ui, tr("blocking_its_easier_to_pick_from_the"));
        });
    }

    /// A list as chips; outside the lock each has a remove button.
    fn list(&mut self, ui: &mut Ui, c: &Ctx<'_>, ctx: &egui::Context, list: List, locked: bool) {
        let items = list.of(self.cfg(c)).clone();
        if items.is_empty() {
            widgets::muted(ui, tr("blocking_empty"));
            return;
        }
        let mut remove = None;
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing = egui::vec2(8.0, 8.0);
            for (i, name) in items.iter().enumerate() {
                if InputChip::new(name.clone()).removable(!locked).id_salt((list as usize, i, name)).show(ui).removed {
                    remove = Some(i);
                }
            }
        });
        if let Some(i) = remove {
            let mut next = self.cfg(c).clone();
            let l = list.of_mut(&mut next);
            if i < l.len() {
                let name = l.remove(i);
                self.save(c, ctx, next, false, After::Removed { name });
            }
        }
    }

    /// The field and "Add" under a list; Enter adds too.
    #[allow(clippy::too_many_arguments)]
    fn add_row(&mut self, ui: &mut Ui, c: &Ctx<'_>, ctx: &egui::Context, list: List, label: &str, hint: &str, fill: Color32) {
        let focus = self.focus == Some(list);
        if focus {
            self.focus = None;
        }
        let mut add = false;
        ui.horizontal(|ui| {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                add |= ui.add(Button::new(tr("blocking_add")).icon(Icon::Add).style(Style::Tonal)).clicked();
                ui.add_space(8.0);
                let w = ui.available_width();
                let out = TextField::new(&mut self.inputs[list as usize], label)
                    .outlined()
                    .placeholder(hint)
                    .background(fill)
                    .width(w)
                    .request_focus(focus)
                    .id_salt(("cm-block-add", list as usize))
                    .show(ui);
                add |= out.submitted;
            });
        });
        let val = self.inputs[list as usize].trim().to_owned();
        if add && !val.is_empty() {
            let mut next = self.cfg(c).clone();
            let before = list.of(&next).len();
            list.of_mut(&mut next).push(val.clone());
            self.save(c, ctx, next, false, After::Added { list, before, val });
        }
    }

    /// Off makes the lock stricter, so it works any time; on only outside the lock.
    fn break_access(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, ctx: &egui::Context, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        section(ui, tr("blocking_access_in_breaks"));
        let mut on = self.cfg(c).break_access;
        let enabled = on || v.can.edit_break_access;
        let mut d = tr("blocking_while_the_break_timer_runs_breaks").to_owned();
        if !enabled {
            d += " ";
            d += &tr!("blocking_turns_on_before_the_study_day", day_end = v.day_end);
        }
        let mut changed = false;
        widgets::surface(ui, s.surface_container_low, |ui| {
            row(
                ui,
                60.0,
                |ui| {
                    widgets::text(ui, TypeRole::BodyLarge, tr("blocking_open_blocked_things_in_the_break"), s.on_surface);
                    widgets::muted(ui, &d);
                },
                |ui| {
                    changed = ui.add(Switch::new(&mut on).enabled(enabled).label(tr("blocking_open_blocked_things_in_the_break"))).changed();
                },
            );
        });
        if changed {
            let mut next = self.cfg(c).clone();
            next.break_access = on;
            self.save(c, ctx, next, true, After::Nothing);
        }
    }

    fn emergency_section(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        section(ui, tr("blocking_emergency_access"));
        let min = self.cfg(c).emergency_min;
        let d = if v.can.emergency {
            tr("blocking_you_have_to_type_a_long")
        } else if v.lock.base {
            tr("blocking_access_is_already_open")
        } else {
            tr("blocking_available_only_while_the_lock_is")
        };
        let mut open = false;
        widgets::surface(ui, s.surface_container_low, |ui| {
            row(
                ui,
                170.0,
                |ui| {
                    widgets::text(ui, TypeRole::BodyLarge, &format!("{} {min} {}", tr("blocking_open_everything_for"), tr("blocking_minutes")), s.on_surface);
                    widgets::muted(ui, d);
                },
                |ui| {
                    open = ui.add(Button::new(tr("blocking_emergency")).icon(Icon::Warning).style(Style::Outlined).enabled(v.can.emergency)).clicked();
                },
            );
        });
        if open {
            self.emergency_from = Some(v.emergency_count);
            self.emergency.open();
        }
    }
}

/// "Good to know": how the lock holds on this system, browsers, Shorts.
fn good_to_know(ui: &mut Ui) {
    let s = Theme::get(ui.ctx()).scheme;
    section(ui, tr("blocking_good_to_know"));
    let first = if cfg!(target_os = "linux") { tr("blocking_quit_is_off_during_study_and") } else { tr("blocking_the_app_runs_as_administrator_it") };
    for t in [first, tr("blocking_chrome_edge_brave_and_yandex_pick"), tr("blocking_shorts_opened_by_a_click_inside")] {
        ui.horizontal_top(|ui| {
            ui.add_space(4.0);
            widgets::text(ui, TypeRole::BodyMedium, "•", s.on_surface_variant);
            ui.add_space(4.0);
            ui.vertical(|ui| widgets::text(ui, TypeRole::BodyMedium, t, s.on_surface_variant));
        });
        ui.add_space(4.0);
    }
}

/// A section heading with the room above it.
fn section(ui: &mut Ui, title: &str) {
    ui.add_space(24.0);
    widgets::heading(ui, title);
    ui.add_space(8.0);
}

/// A thin line between parts of a surface.
fn divider(ui: &mut Ui) {
    let s = Theme::get(ui.ctx()).scheme;
    let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 1.0), egui::Sense::hover());
    ui.painter().rect_filled(r, 0.0, s.outline_variant);
}

/// A setting: text on the left, wrapping; its controls on the right (`controls_w` wide).
fn row(ui: &mut Ui, controls_w: f32, text: impl FnOnce(&mut Ui), controls: impl FnOnce(&mut Ui)) {
    ui.horizontal(|ui| {
        let w = (ui.available_width() - controls_w - 16.0).max(120.0);
        ui.vertical(|ui| {
            ui.set_width(w);
            text(ui);
        });
        ui.with_layout(Layout::right_to_left(Align::Center), controls);
    });
}

/// The hero's title and line: what the lock does now and until when.
fn hero_text(v: &View, c: &Ctx<'_>) -> (bool, &'static str, String) {
    let lk = &v.lock;
    let meta = &c.snap.meta;
    let tz = meta.tz_offset_min;
    let mut p;
    let h;
    if lk.blocked {
        h = tr("app_tray_lock_on");
        let focus_end = lk.focus_until.map(|f| hm(f, tz));
        p = match lk.reason.as_str() {
            "single" => tr("blocking_for_the_single_timer").to_owned(),
            "focus" => tr!("blocking_focus_lock_until_only_emergency_access", focus_end = focus_end.clone().unwrap_or_default()),
            "autolock" => tr!("blocking_autolock_holds_until_start_day", day_end = v.day_end),
            _ => tr!("blocking_lifts_when_all_blocks_are_done", day_end = v.day_end),
        };
        if let Some(f) = focus_end.filter(|_| lk.reason != "focus") {
            p += &tr!("blocking_focus_lock_until", focus_end = f);
        }
    } else if lk.base {
        h = match lk.reason.as_str() {
            "break_access" => tr("blocking_access_in_the_break"),
            "emergency" => tr("blocking_emergency_access"),
            "lunch_at_pc" => tr("view_lunch_at_the_pc"),
            _ => tr("blocking_access_open"),
        };
        // The countdown takes the marker's place: the text around it stays put.
        p = if lk.until.is_some() { tr!("blocking_the_lock_comes_back_in", lk = padlock::LEFT) } else { String::new() };
    } else {
        h = tr("blocking_no_lock_right_now");
        let off = if v.kind == DayKind::Off { tr("blocking_today_is_a_day_off_no") } else { tr("blocking_the_lock_is_off_for_this") };
        p = match lk.reason.as_str() {
            "not_started" if !v.study_day => off.to_owned(),
            "not_started" if v.after_day_end => tr!("blocking_no_lock_after", day_end = v.day_end),
            "not_started" => match v.autolock.as_ref().filter(|a| !a.on) {
                Some(a) => tr!("blocking_turns_on_at_or_with_start_day", time = a.time),
                None => tr("blocking_turns_on_with_start_day").to_owned(),
            },
            "completed" => tr("blocking_all_blocks_of_the_day_are").to_owned(),
            "day_end" => tr!("blocking_no_lock_after", day_end = v.day_end),
            "not_study_day" => off.to_owned(),
            _ => String::new(),
        };
    }
    if !meta.admin {
        p += if cfg!(target_os = "linux") { tr("blocking_warning_sites_are_not_blocked_install") } else { tr("blocking_warning_the_app_runs_without_administrator") };
    }
    if let Some(e) = &meta.blocker_error {
        p += &format!(" {}: {e}", tr("blocking_error"));
    }
    (lk.blocked, h, p)
}

/// The countdown that replaces [`padlock::LEFT`] in the hero's line.
fn left(v: &View) -> String {
    v.lock.until.map(|u| mmss(u - v.now)).unwrap_or_default()
}
