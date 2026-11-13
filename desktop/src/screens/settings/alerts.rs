//! "Звук и оповещения": the sounds, the cards on top of the screen, the ring's repeat, and
//! buttons that play each sound and show each card.

use clockmanage_backend::app;
use clockmanage_core::i18n::tr;
use clockmanage_core::Config;
use egui::Ui;
use nikgob_md3e::components::Style;
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{btn, row, section, stepper, switch, tip, Settings, Step};
use crate::app::Ctx;

impl Settings {
    pub(super) fn alerts(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        section(ui, Some(tr("settings_sound_and_alerts")), None, |ui| {
            let mut sound = None;
            row(ui, tr("settings_sound"), None, Some(tr("settings_end_of_work_a_break_and")), |ui| {
                sound = switch(ui, "sound", cfg.sound, tr("settings_sound"), Some(tr("settings_a_ring_at_the_end_of")), true);
            });
            if let Some(on) = sound {
                cfg.sound = on;
                self.save(c, cfg, None);
            }
            let mut overlay = None;
            row(ui, tr("settings_cards_on_top_of_the_screen"), None, Some(tr("settings_alarm_break_nope")), |ui| {
                overlay = switch(ui, "overlay", cfg.overlay, tr("settings_cards_on_top_of_the_screen"), Some(tr("settings_a_hand_drawn_card_on_top")), true);
            });
            if let Some(on) = overlay {
                cfg.overlay = on;
                self.save(c, cfg, None);
            }
            let mut every = None;
            row(ui, tr("settings_repeat_the_ring_every"), Some(tr("settings_while_the_timer_waits_for_start")), None, |ui| {
                every = stepper(ui, "reminder", cfg.reminder_sec, &Step { min: 15, max: 600, step: 15, unit: tr("settings_s"), ceil: u32::MAX });
            });
            if let Some(n) = every {
                cfg.reminder_sec = n;
                self.save(c, cfg, None);
            }

            let s = Theme::get(ui.ctx()).scheme;
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([140.0, 40.0], egui::Label::new(TypeRole::BodyLarge.style().rich(tr("settings_test"), s.on_surface)));
                let sounds = [
                    ("alarm", tr("settings_ring"), Icon::Alarm, tr("settings_end_of_break_ring")),
                    ("break", tr("view_break"), Icon::Coffee, tr("settings_end_of_work_signal")),
                    ("done", tr("day_block"), Icon::Check, tr("settings_block_closed")),
                ];
                for (kind, label, icon, hint) in sounds {
                    let r = btn(ui, label, Some(icon), Style::Tonal, true);
                    tip(&r, hint);
                    if r.clicked() {
                        c.run(move |_| {
                            app::test_sound(kind.to_owned());
                            Ok(())
                        });
                    }
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_sized([140.0, 40.0], egui::Label::new(TypeRole::BodyLarge.style().rich(tr("settings_show_the_card"), s.on_surface)));
                let cards = [("await", tr("settings_ring")), ("break", tr("view_break")), ("block", tr("day_block")), ("nope", tr("app_nope"))];
                for (kind, label) in cards {
                    if btn(ui, label, None, Style::Outlined, true).clicked() {
                        c.run(move |s| {
                            app::preview_overlay(s, kind.to_owned());
                            Ok(())
                        });
                    }
                }
            });
        });
    }
}
