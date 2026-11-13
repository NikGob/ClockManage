//! The time zone: its label, the picker at the top of Settings and the first-start dialog.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clockmanage_backend::app;
use clockmanage_core::i18n::tr;
use egui::{pos2, vec2, Align, CornerRadius, Layout, Rect, Sense, Stroke, Ui};
use nikgob_md3e::components::{Button, Dialog, Menu, MenuItem, Size, Style};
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

/// The picker: the current zone in a field like the web's `<select>`, the zones in a menu
/// (grouped, so it fits the window). `Some(offset)` once another one is picked.
pub fn picker(ui: &mut Ui, cur: i32, enabled: bool) -> Option<i32> {
    let s = Theme::get(ui.ctx()).scheme;
    let (rect, b) = ui.allocate_exact_size(vec2(148.0, 40.0), if enabled { Sense::click() } else { Sense::hover() });
    let p = ui.painter();
    let stroke = if !enabled {
        Stroke::new(1.0, s.on_surface.gamma_multiply(0.12))
    } else if b.hovered() {
        Stroke::new(1.0, s.on_surface)
    } else {
        Stroke::new(1.0, s.outline)
    };
    p.rect_stroke(rect, CornerRadius::same(4), stroke, egui::StrokeKind::Inside);
    let fg = if enabled { s.on_surface } else { s.on_surface.gamma_multiply(0.38) };
    p.text(pos2(rect.left() + 14.0, rect.center().y), egui::Align2::LEFT_CENTER, utc_label(cur), TypeRole::BodyLarge.font_id(), fg);
    let icon = Rect::from_center_size(pos2(rect.right() - 22.0, rect.center().y), vec2(20.0, 20.0));
    Icon::ExpandMore.widget(false, if enabled { s.on_surface_variant } else { fg }, 20.0).paint_at(ui, icon);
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
    pub fn show(&mut self, ctx: &egui::Context, c: &Ctx<'_>) {
        if !c.cfg.ask_time_zone || self.dismissed {
            return;
        }
        let mut open = !self.busy.load(Ordering::Relaxed);
        let mut pick = self.pick.unwrap_or(c.cfg.tz_offset_min);
        let all = offsets(pick);
        let mut save = false;
        let out = Dialog::new("cm-tz-first", tr("dialog_your_time_zone")).supporting(tr("dialog_the_day_end_the_autolock_and")).max_width(440.0).show_with(ctx, &mut open, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(20.0);
            ui.label(TypeRole::LabelMedium.emphasized().rich(tr("settings_time_zone"), s.on_surface_variant));
            ui.add_space(6.0);
            // A stepper, not a menu: menus open under a dialog.
            let i = all.iter().position(|o| *o == pick).unwrap_or(0);
            let (down, up) = super::pill(ui, "tz-first", &utc_label(pick), "", 132.0, (i > 0, utc_label(all[i.saturating_sub(1)])), (i + 1 < all.len(), utc_label(all[(i + 1).min(all.len() - 1)])));
            if down {
                pick = all[i - 1];
            } else if up {
                pick = all[i + 1];
            }
            ui.add_space(24.0);
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                save = ui.add(Button::new(tr("overlay_save")).icon(Icon::Check).style(Style::Filled).size(Size::S).id_salt("cm-tz-save")).clicked();
            });
        });
        self.pick = Some(pick);
        if out.dismissed {
            self.dismissed = true;
        }
        if save {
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
