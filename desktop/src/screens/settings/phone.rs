//! "Телефон": syncing with the Android app (pairing by PIN, the paired phones) and the iPhone
//! web app (pairing by a QR code, its address).

use std::sync::atomic::Ordering;

use clockmanage_backend::{app, iphone};
use clockmanage_core::i18n::tr;
use clockmanage_core::{tr, Config, Ts};
use egui::{Frame, Margin, Ui};
use nikgob_md3e::components::{IconButton, Size, Style, TextField};
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{btn, copy, row, section, switch, tip, Settings};
use crate::app::Ctx;
use crate::widgets::{self, dec};

/// The iPhone's link as the screen shows it.
#[derive(Clone)]
pub struct IphoneState {
    paired: bool,
    linked: bool,
    error: Option<String>,
    pairing: Option<Pairing>,
}

#[derive(Clone)]
struct Pairing {
    code: String,
    url: String,
    qr: String,
    until: Ts,
}

fn load(s: &std::sync::Arc<clockmanage_backend::Shared>) -> IphoneState {
    let v = iphone::iphone_state(s);
    IphoneState {
        paired: v.paired,
        linked: v.linked,
        error: v.error,
        pairing: v.pairing.map(|p| Pairing { code: p.code, url: p.url, qr: p.qr, until: p.until }),
    }
}

impl Settings {
    pub(super) fn phone(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let snap = c.snap;
        let ph = &snap.meta.phone;
        let tz = snap.meta.tz_offset_min;
        let now = snap.view.now;
        let on = cfg.phone.enabled;
        let iphone = self.iphone.get(c, |s| Ok(load(s))).and_then(|g| g.as_ref().and_then(|r| r.as_ref().ok().cloned()));
        section(ui, Some(tr("phone_phone")), None, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            // Sync on or off, and how the server is doing.
            let state = if !on {
                tr("settings_off").to_string()
            } else if ph.running {
                let addr = ph.address.as_ref().map(|a| format!(" · {a}:{}", ph.port)).unwrap_or_default();
                format!("{}{addr} · {} «{}»", tr("settings_running"), tr("system_pc"), ph.pc_name)
            } else {
                format!("{}{}", tr("settings_not_running"), ph.error.as_ref().map(|e| format!(": {e}")).unwrap_or_default())
            };
            let mut flip = None;
            row(ui, tr("settings_sync_with_android"), Some(tr("settings_the_clockmanage_android_app_sees_the")), Some(&state), |ui| {
                flip = switch(ui, "phone", on, tr("settings_phone_sync"), Some(tr("settings_the_clockmanage_android_app_sees_the")), true);
            });
            if let Some(v) = flip {
                cfg.phone.enabled = v;
                self.save(c, cfg, None);
            }
            // The paired phones.
            for d in &ph.devices {
                let ago = match d.last_seen {
                    None => tr("settings_hasnt_connected_yet").to_string(),
                    Some(ts) => {
                        let min = (now - ts).max(0) / 60_000;
                        if min < 1 {
                            tr("settings_online").to_string()
                        } else if min < 60 {
                            tr!("settings_last_seen_min_ago", min = min)
                        } else {
                            format!("{} {}", tr("settings_last_seen_at"), widgets::hm(ts, tz))
                        }
                    }
                };
                let lock = match d.blocker {
                    Some(true) => tr("settings_the_phone_lock_is_on").to_string(),
                    Some(false) => format!(" · {} {}", tr("settings_the_phone_lock_is"), tr("phone_off")),
                    None => String::new(),
                };
                let mut forget = false;
                ui.horizontal(|ui| {
                    ui.add(Icon::Phone.widget(false, s.on_surface_variant, 24.0));
                    ui.add_space(4.0);
                    row(ui, &d.name, None, Some(&format!("{ago}{lock}")), |ui| forget = btn(ui, tr("settings_unpair"), None, Style::Text, true).clicked());
                });
                if forget {
                    let id = d.id.clone();
                    c.run_say(move |s| {
                        app::phone_forget(s, id)?;
                        Ok(tr("settings_phone_unpaired_pair_again_with_a").into())
                    });
                }
            }
            // The PIN a phone pairs with.
            if let Some(pin) = &ph.pin {
                Frame::new().fill(s.secondary_container).corner_radius(16).inner_margin(Margin::same(16)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.vertical_centered(|ui| {
                        ui.label(TypeRole::TitleSmall.style().rich(tr("settings_pin_for_the_phone"), s.on_secondary_container));
                        let (a, b) = pin.split_at(pin.len().min(3));
                        ui.label(TypeRole::DisplayMedium.style().rich(format!("{a} {b}"), s.on_secondary_container));
                        let until = ph.pin_until.map(|u| widgets::hm(u, tz)).unwrap_or_default();
                        widgets::text(ui, TypeRole::BodyMedium, &format!("{} {until}.", tr("settings_open_clockmanage_on_the_phone_in")), s.on_secondary_container);
                    });
                });
            }
            // The phone app this build carries.
            if on && ph.apk.available {
                let size = dec(ph.apk.size as f64 / 1_048_576.0, 1);
                let desc = format!("{} {} ({size} {}", tr("settings_this_build_includes_version"), ph.apk.name, tr("settings_mb_a_paired_phone_offers_the"));
                row(ui, tr("settings_phone_app"), None, Some(&desc), |_| {});
            }
            if on {
                let mut pair = false;
                egui::Sides::new().shrink_left().wrap().height(48.0).show(
                    ui,
                    |ui| {
                        widgets::muted(ui, tr("settings_the_phone_and_the_pc_must"));
                    },
                    |ui| pair = btn(ui, tr("settings_pair_a_phone"), Some(Icon::Add), Style::Tonal, true).clicked(),
                );
                if pair {
                    c.run(|s| app::phone_pin(s).map(|_| ()));
                }
            }
            if let Some(ip) = &iphone {
                ui.add_space(4.0);
                self.iphone_rows(ui, c, cfg, ip);
            }
        });
    }

    /// The iPhone web app: the day and, while Meals is on, the picks, through ntfy.sh. It works
    /// with Meals off too.
    fn iphone_rows(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config, ip: &IphoneState) {
        let s = Theme::get(ui.ctx()).scheme;
        let tz = c.snap.meta.tz_offset_min;
        let title = if ip.paired { tr("meals_iphone_connected") } else { tr("meals_no_iphone_yet") };
        let mut desc = tr("settings_the_day_and_meal_picks_come").to_string();
        if let Some(e) = &ip.error {
            desc += &format!(" · {e}");
        }
        let (mut pair, mut unpair) = (false, false);
        ui.horizontal(|ui| {
            ui.add(Icon::Phone.widget(false, s.on_surface_variant, 24.0));
            ui.add_space(4.0);
            row(ui, title, None, Some(&desc), |ui| {
                let label = if ip.paired { tr("meals_pair_again") } else { tr("meals_pair_an_iphone") };
                pair = btn(ui, label, Some(Icon::Add), Style::Tonal, true).clicked();
                if ip.linked {
                    unpair = btn(ui, tr("settings_unpair"), None, Style::Text, true).clicked();
                }
            });
        });
        if pair || unpair {
            let dirty = self.iphone_dirty.clone();
            c.run(move |s| {
                let r = if pair {
                    iphone::iphone_pair(s).map(|_| ())
                } else {
                    iphone::iphone_unpair(s);
                    Ok(())
                };
                dirty.store(true, Ordering::Relaxed);
                r
            });
        }
        // Pairing: the QR code, the code and the link.
        if let Some(p) = &ip.pairing {
            Frame::new().fill(s.surface_container).corner_radius(16).inner_margin(Margin::same(16)).show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.vertical_centered(|ui| {
                    ui.label(TypeRole::TitleSmall.style().rich(tr("meals_scan_with_the_iphone_camera"), s.on_surface));
                    ui.add_space(8.0);
                    ui.add(egui::Image::from_bytes(format!("bytes://cm-iphone-qr-{}.svg", p.code), p.qr.clone().into_bytes()).fit_to_exact_size(egui::vec2(220.0, 220.0)));
                    ui.add_space(8.0);
                    widgets::text(ui, TypeRole::BodyMedium, tr("meals_then_share_add_to_home_screen"), s.on_surface_variant);
                    ui.horizontal(|ui| {
                        widgets::muted(ui, tr("meals_or_type_the_code_in_the"));
                        ui.label(TypeRole::TitleLarge.style().rich(&p.code, s.on_surface));
                    });
                    widgets::muted(ui, &tr!("meals_the_code_works_until", time = widgets::hm(p.until, tz)));
                    ui.horizontal(|ui| {
                        ui.label(egui::RichText::new(&p.url).monospace().color(s.on_surface));
                        if ui.add(IconButton::new(Icon::Copy).size(Size::Xs).id_salt("cm-iphone-copy").tooltip(tr("settings_copied"))).clicked() {
                            copy(ui, c, &p.url);
                        }
                    });
                });
            });
        }
        // Where the web app lives (a fork can host its own).
        let r = btn(ui, tr("meals_web_app_address"), Some(if self.pwa_open { Icon::ExpandLess } else { Icon::ExpandMore }), Style::Text, true);
        if r.clicked() {
            self.pwa_open = !self.pwa_open;
        }
        if self.pwa_open {
            let key = "pwa";
            let buf = self.edits.entry(key.to_owned()).or_insert_with(|| cfg.iphone.pwa_url.clone());
            let out = TextField::new(buf, tr("meals_web_app_address")).outlined().id_salt("cm-pwa").show(ui);
            tip(&out.response, tr("meals_web_app_address"));
            if out.submitted || out.response.lost_focus() {
                let url = buf.trim().to_owned();
                self.edits.remove(key);
                if url != cfg.iphone.pwa_url {
                    cfg.iphone.pwa_url = url;
                    self.save(c, cfg, None);
                }
            } else if !out.response.has_focus() {
                *buf = cfg.iphone.pwa_url.clone();
            }
        }
    }
}
