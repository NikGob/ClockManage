//! The time zone: its label, the picker at the top of Settings and the first-start dialog.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clockmanage_backend::app;
use clockmanage_core::i18n::tr;
use egui::{Context, Ui};
use nikgob_md3e::components::{Button, Dialog, DialogAction, IconButton, Menu, MenuItem, Size, Style};
use nikgob_md3e::{Icon, Theme, TypeRole};

use crate::app::Ctx;

/// "UTC+03:00" for an offset in minutes.
pub fn utc_label(min: i32) -> String {
    let a = min.unsigned_abs();
    format!("UTC{}{:02}:{:02}", if min < 0 { '−' } else { '+' }, a / 60, a % 60)
}

/// Every half hour from UTC−12 to UTC+14, and `cur` (an odd one like +05:45).
fn offsets(cur: i32) -> Vec<i32> {
    let mut v: Vec<i32> = (0..=(840 + 720) / 30).map(|i| -720 + i * 30).collect();
    if !v.contains(&cur) {
        v.push(cur);
        v.sort_unstable();
    }
    v
}

/// The picker: the current zone on a button, the zones in a menu (grouped, so it fits the
/// window). `Some(offset)` once another one is picked.
pub fn picker(ui: &mut Ui, cur: i32, enabled: bool) -> Option<i32> {
    let b = ui.add(Button::new(utc_label(cur)).icon(Icon::ExpandMore).style(Style::Outlined).size(Size::S).enabled(enabled).id_salt("cm-tz"));
    if !enabled {
        return None;
    }
    let all = offsets(cur);
    let mut menu = Menu::new("cm-tz-menu");
    for group in all.chunks(11) {
        let (first, last) = (group[0], group[group.len() - 1]);
        let mut sub = Menu::new(("cm-tz-sub", first));
        for &o in group {
            sub = sub.item(MenuItem::new(utc_label(o)).selected(o == cur));
        }
        let label = format!("{} … {}", utc_label(first), utc_label(last));
        menu = menu.item(MenuItem::new(label).selected(group.contains(&cur)).submenu(sub));
    }
    let picked = menu.attach(&b)?;
    all.get(picked).copied().filter(|o| *o != cur)
}

/// The first start: which clock the day goes by. The system's zone is picked already.
#[derive(Default)]
pub struct TimeZoneDialog {
    pick: Option<i32>,
    dismissed: bool,
    busy: Arc<AtomicBool>,
}

impl TimeZoneDialog {
    pub fn show(&mut self, ctx: &Context, c: &Ctx<'_>) {
        if !c.cfg.ask_time_zone || self.dismissed {
            return;
        }
        let mut open = !self.busy.load(Ordering::Relaxed);
        let mut pick = self.pick.unwrap_or(c.cfg.tz_offset_min);
        let all = offsets(pick);
        let out = Dialog::new("cm-tz-first", tr("dialog_your_time_zone"))
            .icon(Icon::Schedule)
            .supporting(tr("dialog_the_day_end_the_autolock_and"))
            .action_with(DialogAction::new(tr("overlay_save")))
            .show_with(ctx, &mut open, |ui| {
                let s = Theme::get(ui.ctx()).scheme;
                ui.add_space(16.0);
                ui.label(TypeRole::LabelLarge.style().rich(tr("settings_time_zone"), s.on_surface_variant));
                ui.add_space(4.0);
                // A stepper, not a menu: menus open under a dialog.
                let i = all.iter().position(|o| *o == pick).unwrap_or(0);
                ui.horizontal(|ui| {
                    if ui.add(IconButton::new(Icon::Remove).style(Style::Tonal).size(Size::S).enabled(i > 0).id_salt("cm-tz-down")).clicked() {
                        pick = all[i - 1];
                    }
                    ui.add_sized([128.0, 40.0], egui::Label::new(TypeRole::TitleMedium.style().rich(utc_label(pick), s.on_surface)));
                    if ui.add(IconButton::new(Icon::Add).style(Style::Tonal).size(Size::S).enabled(i + 1 < all.len()).id_salt("cm-tz-up")).clicked() {
                        pick = all[i + 1];
                    }
                });
            });
        self.pick = Some(pick);
        if out.dismissed {
            self.dismissed = true;
        }
        if out.action == Some(0) {
            let mut cfg = c.cfg.clone();
            cfg.tz_offset_min = pick;
            cfg.ask_time_zone = false;
            let busy = self.busy.clone();
            busy.store(true, Ordering::Relaxed);
            c.run(move |s| {
                // Saved, the config stops asking; refused, the dialog comes back with the error.
                let r = app::save_config(s, cfg).map(|_| ());
                if r.is_err() {
                    busy.store(false, Ordering::Relaxed);
                }
                r
            });
        }
    }
}
