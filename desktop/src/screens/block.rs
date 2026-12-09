//! "Блокировка": the lock state with its padlock, the block list (sites, .exe apps, phone
//! apps), the Firefox restart, access in breaks and emergency access.

mod padlock;

use std::sync::{Arc, Mutex};

use clockmanage_backend::{app, Shared};
use clockmanage_core::config::{BlockList, DayKind};
use clockmanage_core::i18n::tr;
use clockmanage_core::tr;
use clockmanage_core::view::View;
use clockmanage_core::Config;
use std::collections::HashSet;

use egui::emath::TSTransform;
use egui::text::LayoutJob;
use egui::{pos2, vec2, Align, Color32, CornerRadius, Layout, Margin, Rect, Response, Sense, Ui, UiBuilder};
use nikgob_md3e::components::{anim, Button, IconButton, InputChip, LoadingIndicator, Size, Style, Switch, TextField, TooltipExt};
use nikgob_md3e::{Icon, Theme, TypeRole, TypeStyle};

use super::dialogs::EmergencyDialog;
use crate::app::{Ctx, Undo};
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
    /// The chips on screen ("list|name"): one that wasn't there pops in.
    chips: Option<HashSet<String>>,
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
    Reset {
        prev: Vec<String>,
        can_undo: bool,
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
            // Hover layers and focus rings at the edges stay whole.
            let clip = ui.clip_rect();
            ui.set_clip_rect(clip.expand2(vec2(16.0, 0.0)));
            ui.set_max_width(ui.available_width().min(READABLE));
            ui.spacing_mut().item_spacing.y = 0.0;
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
        self.chips = None;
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
                        After::Reset { prev, can_undo } => {
                            let msg = tr("blocking_default_sites_restored");
                            if can_undo {
                                c.say_undoable(
                                    msg,
                                    10.0,
                                    Undo {
                                        label: tr("blocking_undo"),
                                        run: Box::new(move |s| {
                                            let mut cfg = app::get_config(s);
                                            cfg.blocklist.sites = prev;
                                            app::save_config(s, cfg)?;
                                            Ok(tr("blocking_previous_sites_restored").to_owned())
                                        }),
                                    },
                                );
                            } else {
                                c.say(msg);
                            }
                        }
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
        // Chips that came since the last frame pop in; the first look doesn't animate.
        let mut now: HashSet<String> = HashSet::new();
        for list in [List::Sites, List::Apps, List::Phone] {
            now.extend(list.of(self.cfg(c)).iter().map(|n| chip_key(list, n)));
        }
        let before = self.chips.replace(now.clone()).unwrap_or_else(|| now.clone());
        for key in now.difference(&before) {
            anim::fraction_starts_at(ctx, egui::Id::new(("cm-block-chip", key)), 0.0);
        }

        let bl = &self.cfg(c).blocklist;
        let can_reset = bl.can_reset_sites(locked);
        let lock_blocked = locked && bl.has_custom_sites();
        let mut reset_sites = false;
        section_action(ui, tr("blocking_sites"), |ui| {
            let mut r = ui.add(
                Button::new(tr("blocking_reset_to_defaults"))
                    .icon(Icon::Refresh)
                    .style(Style::Text)
                    .size(Size::Xs)
                    .enabled(can_reset)
                    .id_salt("cm-block-reset-sites"),
            );
            if lock_blocked {
                r = r.md3_tooltip(tr("config_while_the_lock_is_on_sites"), None);
            }
            reset_sites = r.clicked() && can_reset;
        });
        if reset_sites {
            let prev = self.cfg(c).blocklist.sites.clone();
            let mut next = self.cfg(c).clone();
            next.blocklist.sites = BlockList::default_sites();
            self.save(c, ctx, next, false, After::Reset { prev, can_undo: !locked });
        }
        pad_surface(ui, fill, |ui| {
            self.list(ui, c, ctx, List::Sites, locked);
            ui.add_space(12.0);
            self.add_row(ui, c, ctx, List::Sites, tr("blocking_add_site"), tr("blocking_reddit_com_or_youtube_com_shorts"), fill);
            ui.add_space(12.0);
            let muted = s.on_surface_variant;
            let st = TypeRole::BodyMedium.style();
            let mut job = LayoutJob::default();
            job.append(&format!("{} ", tr("blocking_a_path_like")), 0.0, st.text_format(muted));
            job.append("youtube.com/shorts", 0.0, st.with_weight(700).text_format(s.on_surface));
            job.append(&format!(" {}", tr("blocking_closes_only_that_section_the_rest")), 0.0, st.text_format(muted));
            job.wrap.max_width = ui.available_width();
            ui.add(egui::Label::new(job).wrap());
            ui.add_space(12.0);
            divider(ui);
            ui.add_space(12.0);
            let mut on = self.cfg(c).restart_firefox;
            let mut changed = false;
            let firefox = &mut self.firefox;
            // The label switches it too, as the web UI's <label for>.
            let text = row(ui, tr("blocking_restart_firefox_when_the_lock_starts"), None, ICON_BTN + 8.0 + SWITCH_W, true, |ui| {
                changed = ui.add(Switch::new(&mut on).label(tr("blocking_restart_firefox_when_the_lock_starts"))).changed();
                ui.add_space(8.0);
                // A restart takes seconds: the button waits for it.
                if firefox.is_some() {
                    ui.add(LoadingIndicator::new().size(ICON_BTN));
                } else if ui.add(IconButton::new(Icon::Refresh).tooltip(tr("blocking_restart_firefox_now"))).clicked() {
                    *firefox = Some(Job::start(c, ctx, app::restart_firefox));
                }
            });
            if text.clicked() {
                on = !on;
                changed = true;
            }
            if changed {
                let mut next = self.cfg(c).clone();
                next.restart_firefox = on;
                self.save(c, ctx, next, true, After::Nothing);
            }
        });

        section(ui, tr("blocking_apps"));
        pad_surface(ui, fill, |ui| {
            self.list(ui, c, ctx, List::Apps, locked);
            ui.add_space(12.0);
            self.add_row(ui, c, ctx, List::Apps, tr("blocking_add_an_app_process_name"), "Steam.exe", fill);
            ui.add_space(12.0);
            widgets::muted(ui, tr("blocking_if_an_app_is_running_during"));
        });

        section(ui, tr("blocking_phone_apps"));
        pad_surface(ui, fill, |ui| {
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
        let motion = Theme::get(ctx).motion;
        let mut remove = None;
        // Rows of 32 dp chips, 8 apart either way, laid out here: a wrapping egui layout centres
        // each chip on a shorter line and the rows end up closer than that.
        const CHIP_H: f32 = nikgob_md3e::components::chip::HEIGHT;
        let avail = ui.available_width();
        // A chip's width: its label, the padding, the remove button.
        let widths: Vec<f32> = items.iter().map(|n| ui.painter().layout_job(TypeRole::LabelLarge.style().job(n.clone(), Color32::PLACEHOLDER)).size().x + if locked { 32.0 } else { 50.0 }).collect();
        let mut rows: Vec<Vec<usize>> = vec![];
        let mut x = f32::INFINITY;
        for (i, w) in widths.iter().enumerate() {
            if x + 8.0 + w > avail {
                rows.push(vec![]);
                x = -8.0;
            }
            x += 8.0 + w;
            if let Some(r) = rows.last_mut() {
                r.push(i);
            }
        }
        for (n, row) in rows.iter().enumerate() {
            if n > 0 {
                ui.add_space(8.0);
            }
            ui.allocate_ui_with_layout(vec2(avail, CHIP_H), Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for &i in row {
                    let name = &items[i];
                    // A new chip grows in from 80 % (the web UI's chip-in).
                    let k = anim::fraction(ctx, egui::Id::new(("cm-block-chip", chip_key(list, name))), 1.0, motion.fast_spatial);
                    let at = ui.cursor().min + vec2(widths[i] / 2.0, CHIP_H / 2.0);
                    let scale = 0.8 + 0.2 * k;
                    let t = TSTransform::new(at.to_vec2() * (1.0 - scale), scale);
                    let out = ui.with_visual_transform(t, |ui| {
                        ui.multiply_opacity(k.clamp(0.0, 1.0));
                        InputChip::new(name.clone()).removable(!locked).id_salt((list as usize, i, name)).show(ui)
                    });
                    if out.inner.removed {
                        remove = Some(i);
                    }
                }
            });
        }
        if let Some(i) = remove {
            let mut next = self.cfg(c).clone();
            let l = list.of_mut(&mut next);
            if i < l.len() {
                let name = l.remove(i);
                self.save(c, ctx, next, false, After::Removed { name });
            }
        }
    }

    /// The field and "Add" under a list; Enter adds too. A narrow window puts the button
    /// under the field.
    #[allow(clippy::too_many_arguments)]
    fn add_row(&mut self, ui: &mut Ui, c: &Ctx<'_>, ctx: &egui::Context, list: List, label: &str, hint: &str, fill: Color32) {
        let focus = self.focus == Some(list);
        if focus {
            self.focus = None;
        }
        let w = ui.available_width();
        let add_label = tr("blocking_add");
        let stacked = w - button_w(ui, add_label) - 8.0 < 200.0;
        let field_w = if stacked { w } else { w - button_w(ui, add_label) - 8.0 };
        let mut add = false;
        let layout = if stacked { Layout::top_down(Align::Max) } else { Layout::left_to_right(Align::Center) };
        // Stacked: the field, 8 apart, then the button under it.
        let field_h = nikgob_md3e::components::textfield::HEIGHT;
        let h = if stacked { field_h + 8.0 + Size::S.height() } else { field_h };
        ui.allocate_ui_with_layout(vec2(w, h), layout, |ui| {
            ui.spacing_mut().item_spacing = vec2(8.0, 8.0);
            let out = TextField::new(&mut self.inputs[list as usize], label)
                .outlined()
                .placeholder(hint)
                .background(fill)
                .width(field_w)
                .request_focus(focus)
                .id_salt(("cm-block-add", list as usize))
                .show(ui);
            add |= out.submitted;
            add |= ui.add(Button::new(add_label).icon(Icon::Add).style(Style::Tonal).id_salt(("cm-block-add-btn", list as usize))).clicked();
        });
        let val = self.inputs[list as usize].trim().to_owned();
        if add && !val.is_empty() {
            let mut next = self.cfg(c).clone();
            let before = list.of(&next).len();
            list.of_mut(&mut next).push(val.clone());
            self.save(c, ctx, next, false, After::Added { list, before, val });
        }
    }

    /// Never, between blocks or in every break. Stricter works any time; looser only outside
    /// the lock.
    fn break_access(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, ctx: &egui::Context, v: &View) {
        let s = Theme::get(ui.ctx()).scheme;
        section(ui, tr("blocking_access_in_breaks"));
        let cfg = self.cfg(c);
        // 0 never, 1 between blocks, 2 every break.
        let cur = match (cfg.break_access, cfg.break_access_parts) {
            (false, _) => 0u8,
            (true, false) => 1,
            (true, true) => 2,
        };
        let loose = v.can.edit_break_access;
        let mut d = tr("blocking_while_the_break_timer_runs_a").to_owned();
        if !loose && cur < 2 {
            d += " ";
            d += &tr!("blocking_turns_on_before_the_study_day", day_end = v.day_end);
        }
        let mut pick = None;
        setting_surface(ui, s.surface_container_low, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            ui.label(TypeRole::BodyLarge.style().rich(tr("blocking_open_blocked_things"), s.on_surface));
            ui.add_space(2.0);
            ui.label(TypeRole::BodyMedium.style().rich(&d, s.on_surface_variant));
            ui.add_space(12.0);
            pick = crate::screens::settings::segmented(
                ui,
                "break-access",
                cur,
                &[
                    (0, tr("blocking_access_none"), Some(tr("blocking_blocked_things_stay_closed_in_breaks")), true),
                    (1, tr("blocking_between_blocks"), Some(tr("blocking_only_the_break_after_a_closed")), loose || cur >= 1),
                    (2, tr("blocking_every_break"), Some(tr("blocking_the_breaks_between_parts_too")), loose || cur >= 2),
                ],
            );
        });
        if let Some(k) = pick {
            let mut next = self.cfg(c).clone();
            next.break_access = k >= 1;
            // "Never" keeps the parts choice off too, so turning access on later starts strict.
            next.break_access_parts = k == 2;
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
        let label = tr("blocking_emergency");
        let mut open = false;
        setting_surface(ui, s.surface_container_low, |ui| {
            row(ui, &format!("{} {min} {}", tr("blocking_open_everything_for"), tr("blocking_minutes")), Some(d), button_w(ui, label), false, |ui| {
                open = danger_button(ui, label, v.can.emergency).clicked() && v.can.emergency;
            });
        });
        if open {
            self.emergency_from = Some(v.emergency_count);
            self.emergency.open();
        }
    }
}

/// The chip's key among all the lists.
fn chip_key(list: List, name: &str) -> String {
    format!("{}|{name}", list as usize)
}

/// The switch's width and an icon button's, for the rows that hold them.
const SWITCH_W: f32 = nikgob_md3e::components::switch::TRACK_WIDTH;
const ICON_BTN: f32 = 40.0;

/// The width of a kit button with an icon and this label (Size::S).
fn button_w(ui: &Ui, label: &str) -> f32 {
    let text = ui.painter().layout_job(TypeRole::LabelLarge.style().job(label, Color32::PLACEHOLDER)).size().x;
    text + 2.0 * Size::S.side_padding() + Size::S.button_icon() + Size::S.gap()
}

/// "Good to know": how the lock holds on this system, browsers, Shorts.
fn good_to_know(ui: &mut Ui) {
    let s = Theme::get(ui.ctx()).scheme;
    section(ui, tr("blocking_good_to_know"));
    let first = if cfg!(target_os = "linux") { tr("blocking_quit_is_off_during_study_and") } else { tr("blocking_the_app_runs_as_administrator_it") };
    let w = ui.available_width();
    for (i, t) in [first, tr("blocking_chrome_edge_brave_and_yandex_pick"), tr("blocking_shorts_opened_by_a_click_inside")].into_iter().enumerate() {
        if i > 0 {
            ui.add_space(8.0);
        }
        // A bullet list with the lines hanging after the bullet, as the web UI's <ul>.
        let (g, shift) = para(ui, t, TypeRole::BodyMedium.style(), s.on_surface_variant, w - 20.0);
        let (rect, _) = ui.allocate_exact_size(vec2(w, g.size().y), Sense::hover());
        let (b, _) = para(ui, "•", TypeRole::BodyMedium.style(), s.on_surface_variant, 20.0);
        ui.painter().galley(pos2(rect.left() + 6.0, rect.top() + shift), b, s.on_surface_variant);
        ui.painter().galley(pos2(rect.left() + 20.0, rect.top() + shift), g, s.on_surface_variant);
    }
}

/// A section heading with the room above it (the web UI's `.section > h2`).
fn section(ui: &mut Ui, title: &str) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.add_space(24.0 + 8.0);
    ui.label(TypeRole::TitleSmall.emphasized().rich(title, s.primary));
    ui.add_space(8.0 + 4.0);
}

/// A section heading with a right-aligned action on the same line.
fn section_action(ui: &mut Ui, title: &str, action: impl FnOnce(&mut Ui)) {
    let s = Theme::get(ui.ctx()).scheme;
    ui.add_space(24.0);
    let w = ui.available_width();
    ui.allocate_ui_with_layout(vec2(w, 36.0), Layout::left_to_right(Align::Center), |ui| {
        ui.label(TypeRole::TitleSmall.emphasized().rich(title, s.primary));
        ui.with_layout(Layout::right_to_left(Align::Center), action);
    });
    ui.add_space(4.0);
}

/// A surface holding a list (the web UI's `.surface.pad`).
fn pad_surface(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(28)).inner_margin(Margin::symmetric(24, 20)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// A surface holding a setting row (the web UI's `.surface` with a `.setting`).
fn setting_surface(ui: &mut Ui, fill: Color32, add: impl FnOnce(&mut Ui)) {
    egui::Frame::new().fill(fill).corner_radius(CornerRadius::same(28)).inner_margin(Margin::symmetric(20, 16)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        add(ui);
    });
}

/// A thin line between parts of a surface.
fn divider(ui: &mut Ui) {
    let s = Theme::get(ui.ctx()).scheme;
    let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 1.0), Sense::hover());
    ui.painter().rect_filled(r, 0.0, s.outline_variant);
}

/// A paragraph wrapped at `width`, to be painted in `color`; with how much lower to paint it
/// so its glyphs sit in the middle of their lines.
fn para(ui: &Ui, text: &str, style: TypeStyle, color: Color32, width: f32) -> (std::sync::Arc<egui::Galley>, f32) {
    let format = style.text_format(color);
    let shift = nikgob_md3e::typography::para_shift(ui.ctx(), &format);
    let mut job = LayoutJob::single_section(text.to_owned(), format);
    job.wrap.max_width = width.max(1.0);
    (ui.painter().layout_job(job), shift)
}

/// A setting: its title and description on the left, wrapping, and its controls on the right
/// (`controls_w` wide), both centred on the row. Returns the text's response: a `clickable`
/// text works its switch, as a label does.
fn row(ui: &mut Ui, title: &str, desc: Option<&str>, controls_w: f32, clickable: bool, controls: impl FnOnce(&mut Ui)) -> Response {
    let s = Theme::get(ui.ctx()).scheme;
    let w = ui.available_width();
    let text_w = (w - controls_w - 16.0).max(120.0);
    let (t, t_shift) = para(ui, title, TypeRole::BodyLarge.style(), s.on_surface, text_w);
    let d = desc.filter(|d| !d.is_empty()).map(|d| para(ui, d, TypeRole::BodyMedium.style(), s.on_surface_variant, text_w));
    let text_h = t.size().y + d.as_ref().map_or(0.0, |(g, _)| 2.0 + g.size().y);
    let (rect, _) = ui.allocate_exact_size(vec2(w, text_h.max(ICON_BTN)), Sense::hover());
    let top = rect.center().y - text_h / 2.0;
    let text_rect = Rect::from_min_size(pos2(rect.left(), top), vec2(text_w, text_h));
    let resp = ui.interact(text_rect, ui.id().with(("cm-block-row", title)), if clickable { Sense::click() } else { Sense::hover() });
    let resp = if clickable { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
    let t_h = t.size().y;
    ui.painter().galley(pos2(rect.left(), top + t_shift), t, s.on_surface);
    if let Some((g, shift)) = d {
        ui.painter().galley(pos2(rect.left(), top + t_h + 2.0 + shift), g, s.on_surface_variant);
    }
    let cr = Rect::from_min_max(pos2(rect.right() - controls_w, rect.top()), rect.max);
    ui.scope_builder(UiBuilder::new().max_rect(cr).layout(Layout::right_to_left(Align::Center)), controls);
    resp
}

/// The web UI's outlined danger button: the error colour on the outline style.
fn danger_button(ui: &mut Ui, label: &str, enabled: bool) -> Response {
    let ctx = ui.ctx().clone();
    let theme = Theme::get(&ctx);
    let mut danger = theme;
    danger.scheme.on_surface_variant = theme.scheme.error;
    Theme::set(&ctx, danger);
    let r = ui.add(Button::new(label).icon(Icon::Warning).style(Style::Outlined).enabled(enabled).id_salt("cm-block-emergency"));
    Theme::set(&ctx, theme);
    r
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
    // "The lock comes back in 09:58" ends without a stop: the warnings after it start a sentence.
    if (!meta.admin || meta.blocker_error.is_some()) && p.ends_with(padlock::LEFT) {
        p.push('.');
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
