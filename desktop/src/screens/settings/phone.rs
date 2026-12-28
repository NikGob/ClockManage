//! "Телефон": syncing with the Android app (pairing by PIN, the paired phones) and the iPhone
//! web app (pairing by a QR code, its address).

use std::sync::atomic::Ordering;

use clockmanage_backend::{app, iphone};
use clockmanage_core::i18n::tr;
use clockmanage_core::{tr, Config, Ts};
use egui::{vec2, Id, Label, Sense, Ui};
use nikgob_md3e::components::Style;
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{badge_row, btn, code_line, field, item, row, section, switch, Badge, Settings};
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
                badge_row(ui, Badge::soft(ui, Icon::Phone), &d.name, None, Some(&format!("{ago}{lock}")), |ui| forget = btn(ui, tr("settings_unpair"), None, Style::Text, true).clicked());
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
                item(ui, false, |ui| {
                    ui.label(TypeRole::BodyLarge.style().rich(tr("settings_pin_for_the_phone"), s.on_surface));
                    ui.add_space(8.0);
                    let (a, b) = pin.split_at(pin.len().min(3));
                    ui.label(TypeRole::DisplayMedium.style().with_weight(500).rich(format!("{a} {b}"), s.primary));
                    ui.add_space(8.0);
                    let until = ph.pin_until.map(|u| widgets::hm(u, tz)).unwrap_or_default();
                    ui.add(Label::new(TypeRole::BodyMedium.style().rich(format!("{} {until}.", tr("settings_open_clockmanage_on_the_phone_in")), s.on_surface_variant)).wrap());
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
                row(ui, "", None, Some(tr("settings_the_phone_and_the_pc_must")), |ui| pair = btn(ui, tr("settings_pair_a_phone"), Some(Icon::Add), Style::Tonal, true).clicked());
                if pair {
                    c.run(|s| app::phone_pin(s).map(|_| ()));
                }
            }
            if let Some(ip) = &iphone {
                self.iphone_rows(ui, c, cfg, ip);
            }
        });
    }

    /// The iPhone web app: the day and, while Meals is on, the shopping list, through ntfy.sh. It works
    /// with Meals off too.
    fn iphone_rows(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config, ip: &IphoneState) {
        let s = Theme::get(ui.ctx()).scheme;
        let tz = c.snap.meta.tz_offset_min;
        let title = if ip.paired { tr("meals_iphone_connected") } else { tr("meals_no_iphone_yet") };
        let mut desc = tr("settings_the_day_and_the_shopping_list").to_string();
        if let Some(e) = &ip.error {
            desc += &format!(" · {e}");
        }
        let (mut pair, mut unpair) = (false, false);
        badge_row(ui, Badge::soft(ui, Icon::Phone), title, None, Some(&desc), |ui| {
            // Right to left: pairing last on the line, unpairing before it.
            let label = if ip.paired { tr("meals_pair_again") } else { tr("meals_pair_an_iphone") };
            pair = btn(ui, label, Some(Icon::Add), Style::Tonal, true).clicked();
            if ip.linked {
                unpair = btn(ui, tr("settings_unpair"), None, Style::Text, true).clicked();
            }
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
            item(ui, false, |ui| {
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(TypeRole::BodyLarge.style().rich(tr("meals_scan_with_the_iphone_camera"), s.on_surface));
                let qr = egui::Image::from_bytes(format!("bytes://cm-iphone-qr-{}.svg", p.code), p.qr.clone().into_bytes()).fit_to_exact_size(vec2(220.0, 220.0)).corner_radius(8);
                ui.add(qr);
                ui.add(Label::new(TypeRole::BodyMedium.style().rich(tr("meals_then_share_add_to_home_screen"), s.on_surface_variant)).wrap());
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.label(TypeRole::BodyMedium.style().rich(tr("meals_or_type_the_code_in_the"), s.on_surface_variant));
                    ui.label(TypeRole::HeadlineMedium.style().with_weight(500).rich(&p.code, s.primary));
                });
                ui.label(TypeRole::BodyMedium.style().rich(tr!("meals_the_code_works_until", time = widgets::hm(p.until, tz)), s.on_surface_variant));
                code_line(ui, c, &p.url, tr("settings_copied"), "iphone");
            });
        }
        // Where the web app lives (a fork can host its own).
        item(ui, false, |ui| {
            let icon = if self.pwa_open { Icon::ExpandLess } else { Icon::ExpandMore };
            let clicked = ui
                .horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 8.0;
                    let r = ui.add(Label::new(TypeRole::BodyLarge.style().rich(tr("meals_web_app_address"), s.on_surface)).sense(Sense::click()));
                    let (at, ir) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::click());
                    icon.widget(false, s.on_surface, 24.0).paint_at(ui, at);
                    r.union(ir).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                })
                .inner;
            if clicked {
                self.pwa_open = !self.pwa_open;
            }
            if self.pwa_open {
                ui.add_space(12.0);
                let key = "pwa";
                let buf = self.edits.entry(key.to_owned()).or_insert_with(|| cfg.iphone.pwa_url.clone());
                let out = field(ui, Id::new("cm-pwa"), buf, ui.available_width(), None, true);
                if out.lost_focus() {
                    let url = buf.trim().to_owned();
                    self.edits.remove(key);
                    if url != cfg.iphone.pwa_url {
                        cfg.iphone.pwa_url = url;
                        self.save(c, cfg, None);
                    }
                } else if !out.has_focus() {
                    *buf = cfg.iphone.pwa_url.clone();
                }
            }
        });
    }
}
