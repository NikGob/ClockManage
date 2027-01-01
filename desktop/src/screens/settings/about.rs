//! The rest of Settings: Meals and Sport on or off, MCP for Claude, the system (language, autostart,
//! administrator rights), the data folder, the version and updates, and the author's mark.

use clockmanage_backend::app;
use clockmanage_core::config::AgentSettings;
use clockmanage_core::i18n::{tr, LangPref};
use clockmanage_core::{tr, Config};
use egui::{Id, Label, Sense, Ui};
use nikgob_md3e::components::Style;
use nikgob_md3e::{Icon, Theme, TypeRole};

use super::{badge_row, btn, code_line, field, item, row, section, segmented, sides, switch, texts, tip, Badge, Settings};
use crate::app::Ctx;
use crate::screens::Route;
use crate::widgets;

/// The MCP tools, in the order `core/src/mcp.rs` lists them; Meals and the coach of Sport add their
/// own while on.
const TOOLS: [&str; 19] = [
    "get_session_state",
    "get_today_stats",
    "get_week_stats",
    "get_plan",
    "set_plan",
    "set_template",
    "set_week_schedule",
    "set_night_start",
    "set_autolock",
    "set_time_off",
    "set_day_end",
    "set_block_note",
    "finish_block",
    "get_blocklist",
    "add_to_blocklist",
    "remove_from_blocklist",
    "start_focus_lock",
    "get_settings",
    "set_settings",
];

/// The author's mark, drawn in the theme's colours.
const NIKGOB: &str = include_str!("nikgob.svg");

impl Settings {
    /// Meals is optional: off, none of it runs, and its screen and MCP tools are hidden.
    pub(super) fn meals(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let on = cfg.meals.enabled;
        section(ui, Some(tr("main_meals")), Some(tr("settings_optional_on_the_days_you")), |ui| {
            let desc = if on { tr("settings_on_the_meals_screen_is") } else { tr("settings_off_nothing_of_it_runs") };
            let (mut flip, mut open) = (None, false);
            badge_row(ui, Badge::soft(ui, Icon::Restaurant), tr("meals_shopping_list"), None, Some(desc), |ui| {
                flip = switch(ui, "meals", on, tr("meals_shopping_list"), None, true);
                if on {
                    open = btn(ui, tr("app_open"), None, Style::Text, true).clicked();
                }
            });
            if open {
                *c.navigate = Some(Route::Meals);
            }
            if let Some(v) = flip {
                cfg.meals.enabled = v;
                self.save(c, cfg, None);
            }
        });
    }

    /// Sport is optional too: off, none of it runs and its screen is hidden.
    pub(super) fn sport(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let on = cfg.sport.enabled;
        section(ui, Some(tr("main_sport")), Some(tr("settings_optional_on_workout_days")), |ui| {
            let desc = if on { tr("settings_on_the_sport_screen_is") } else { tr("settings_off_nothing_of_it_runs") };
            let (mut flip, mut open) = (None, false);
            badge_row(ui, Badge::soft(ui, Icon::Fitness), tr("settings_workout_reminders"), None, Some(desc), |ui| {
                flip = switch(ui, "sport", on, tr("settings_workout_reminders"), None, true);
                if on {
                    open = btn(ui, tr("app_open"), None, Style::Text, true).clicked();
                }
            });
            if open {
                *c.navigate = Some(Route::Sport);
            }
            if let Some(v) = flip {
                cfg.sport.enabled = v;
                self.save(c, cfg, None);
            }
        });
    }

    pub(super) fn mcp(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let snap = c.snap;
        let m = &snap.meta.mcp;
        let locked = snap.view.lock.base;
        let url = if m.url.is_empty() { format!("http://127.0.0.1:{}/mcp", cfg.mcp_port) } else { m.url.clone() };
        let cmd = format!("claude mcp add --transport http clockmanage {url}");
        section(ui, Some(tr("settings_mcp_for_claude")), Some(tr("settings_a_local_server_for_claude_it")), |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            let state = if m.running {
                format!("{} 127.0.0.1:{}", tr("settings_running_on"), m.port)
            } else if m.enabled {
                format!("{}{}", tr("settings_mcp_not_running"), m.error.as_ref().map(|e| format!(": {e}")).unwrap_or_default())
            } else {
                tr("settings_mcp_off").to_string()
            };
            let mut tools: Vec<&str> = TOOLS.to_vec();
            if cfg.meals.enabled {
                tools.extend(clockmanage_core::mcp::MEAL_TOOLS);
            }
            if cfg.sport.coach_on() {
                tools.extend(clockmanage_core::mcp::COACH_TOOLS);
            }
            let desc = format!("{state}. {}: {}.", tr("settings_tools"), tools.join(", "));
            let mut flip = None;
            row(ui, tr("settings_local_mcp_server"), None, Some(&desc), |ui| {
                flip = switch(ui, "mcp", cfg.mcp_enabled, tr("settings_mcp_server"), Some(tr("settings_a_local_server_for_claude_it")), true);
            });
            if let Some(v) = flip {
                cfg.mcp_enabled = v;
                self.save(c, cfg, None);
            }
            // The address and the command, each with a copy button.
            item(ui, false, |ui| {
                ui.label(TypeRole::BodyLarge.style().rich(tr("settings_address"), s.on_surface));
                ui.add_space(8.0);
                code_line(ui, c, &url, tr("settings_copy_the_address"), "url");
                ui.add_space(16.0);
                ui.label(TypeRole::BodyLarge.style().rich(tr("settings_command_for_claude_code"), s.on_surface));
                ui.add_space(8.0);
                code_line(ui, c, &cmd, tr("settings_copy_the_command"), "cmd");
            });
            // The port stays the same after restarts; a saved one restarts the server.
            let mut typed = None;
            row(ui, tr("settings_port"), None, Some(tr("settings_stays_the_same_after_restarts")), |ui| {
                let key = "mcp-port".to_owned();
                let buf = self.edits.entry(key.clone()).or_insert_with(|| cfg.mcp_port.to_string());
                let out = field(ui, Id::new("cm-mcp-port"), buf, 96.0, None, true);
                if out.lost_focus() {
                    typed = Some(buf.trim().to_owned());
                    self.edits.remove(&key);
                } else if !out.has_focus() {
                    *buf = cfg.mcp_port.to_string();
                }
            });
            if let Some(t) = typed.filter(|t| *t != cfg.mcp_port.to_string()) {
                match t.parse::<u16>().ok().filter(|p| clockmanage_core::config::MCP_PORTS.contains(p)) {
                    Some(port) => {
                        cfg.mcp_port = port;
                        self.save(c, cfg, Some(tr!("settings_new_port_update_the_address_in", port = port)));
                    }
                    None => c.say(tr("settings_the_port_is_a_number_from")),
                }
            }
            // How far the agent changes settings; during the lock only a stricter one.
            let cur = cfg.agent_settings;
            let desc = match cur {
                AgentSettings::Always => tr("settings_even_during_study_the_lock_rules"),
                AgentSettings::OutsideStudy => tr("settings_only_while_no_lock_is_on"),
                AgentSettings::Never => tr("settings_it_only_tells_you_what_to"),
            };
            let can = |a: AgentSettings| !locked || a <= cur;
            let mut pick = None;
            row(ui, tr("settings_the_agent_changes_settings"), Some(tr("settings_through_mcp_the_agent_changes_almost")), Some(desc), |ui| {
                pick = segmented(
                    ui,
                    "agent",
                    cur,
                    &[
                        (AgentSettings::Always, tr("settings_agent_always"), None, can(AgentSettings::Always)),
                        (AgentSettings::OutsideStudy, tr("settings_agent_outside_study"), None, can(AgentSettings::OutsideStudy)),
                        (AgentSettings::Never, tr("settings_agent_never"), None, can(AgentSettings::Never)),
                    ],
                );
            });
            if let Some(a) = pick {
                cfg.agent_settings = a;
                self.save(c, cfg, None);
            }
        });
    }

    pub(super) fn system(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let snap = c.snap;
        let locked = snap.view.lock.base;
        let admin = snap.meta.admin;
        let linux = cfg!(target_os = "linux");
        section(ui, Some(tr("settings_theme_system")), None, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            // The language names are written in their own language.
            let lang_tip = if linux { tr("settings_auto_follows_the_system_the_language") } else { tr("settings_the_language_of_the_interface_notifications") };
            let mut lang = None;
            row(ui, tr("settings_language"), Some(lang_tip), None, |ui| {
                lang = segmented(ui, "lang", cfg.lang, &[(LangPref::Auto, tr("settings_auto"), None, true), (LangPref::Ru, "Русский", None, true), (LangPref::En, "English", None, true)]);
            });
            if let Some(l) = lang {
                // The new language arrives with the config; every window redraws in it.
                cfg.lang = l;
                self.save(c, cfg, None);
            }
            let auto_desc = if linux { tr("settings_starts_when_you_sign_in_comes_back") } else { tr("settings_starts_with_windows_comes_back_after") };
            let auto_tip = if linux { tr("settings_starts_when_you_sign_in_and_a") } else { tr("settings_starts_when_you_sign_in_to") };
            let mut auto = None;
            row(ui, tr("settings_autostart_and_self_healing"), None, Some(auto_desc), |ui| {
                auto = switch(ui, "autostart", cfg.autostart, tr("settings_autostart"), Some(auto_tip), !(locked && cfg.autostart));
            });
            if let Some(v) = auto {
                cfg.autostart = v;
                self.save(c, cfg, None);
            }
            let title = if linux { tr("settings_site_blocking") } else { tr("settings_administrator_rights") };
            let desc = if admin {
                tr("settings_yes_the_lock_works_fully")
            } else if linux {
                tr("settings_no_hosts_and_browser_policies_need")
            } else {
                tr("settings_no_hosts_browser_policies_and_closing")
            };
            row(ui, title, None, Some(desc), |ui| {
                let (icon, col) = if admin { (Icon::Shield, s.on_surface) } else { (Icon::Warning, s.error) };
                ui.add(icon.widget(true, col, 24.0));
            });
        });
    }

    pub(super) fn about(&mut self, ui: &mut Ui, c: &mut Ctx<'_>, cfg: &mut Config) {
        let snap = c.snap;
        let m = &snap.meta;
        let v = &snap.view;
        let u = c.shared.updates.status();
        let linux = cfg!(target_os = "linux");
        section(ui, Some(tr("settings_about_clockmanage")), None, |ui| {
            let s = Theme::get(ui.ctx()).scheme;
            let mut open = false;
            // The folder: on one line, cut short (the whole path in its tooltip).
            item(ui, false, |ui| {
                sides(
                    ui,
                    None,
                    |ui| {
                        texts(ui, tr("settings_data_and_log"), None, None, false);
                        let r = ui.add(Label::new(TypeRole::BodyMedium.style().rich(&m.data_dir, s.on_surface_variant)).truncate().sense(Sense::hover()));
                        tip(&r, &m.data_dir);
                    },
                    |ui| open = btn(ui, tr("app_open"), Some(Icon::Folder), Style::Text, true).clicked(),
                );
            });
            if open {
                c.run(|s| {
                    app::open_data_dir(s);
                    Ok(())
                });
            }
            row(ui, tr("settings_version"), None, Some(&format!("ClockManage {}", m.version)), |_| {});

            // Updates: the state, check or install, on or off.
            let ver = u.version.clone().unwrap_or_default();
            let fallback = || if cfg.auto_update { tr("settings_from_github_releases") } else { tr("settings_off_only_by_the_check") }.to_string();
            let state = match u.state {
                "checking" => tr("settings_checking").to_string(),
                "available" if cfg.auto_update && u.by_itself => tr!("settings_version_is_available_it_installs", version = ver),
                "available" => tr!("settings_version_is_available", version = ver),
                "downloading" => tr!("settings_downloading", version = ver),
                "ready" if cfg.auto_update && !linux => tr!("settings_version_is_downloaded_it_installs", version = ver),
                "ready" => tr!("settings_version_is_downloaded", version = ver),
                "latest" => u.checked_at.map_or_else(fallback, |t| tr!("settings_latest_version_checked_at", time = widgets::hm(t, m.tz_offset_min))),
                "error" => tr!("settings_update_failed", error = u.error.clone().unwrap_or_default()),
                _ => fallback(),
            };
            let busy = matches!(u.state, "checking" | "downloading");
            // The backend refuses a restart while a day or a lock runs: say so instead of a dead click.
            let can_restart = !v.lock.base && !v.lock.blocked && matches!(v.phase.kind.as_str(), "idle" | "done");
            let upd_tip = if linux { tr("settings_clockmanage_looks_for_a_new_version") } else { tr("settings_every_6_hours_clockmanage_looks_for") };
            let (mut flip, mut check, mut install) = (None, false, false);
            row(ui, tr("settings_automatic_updates"), Some(upd_tip), Some(&state), |ui| {
                flip = switch(ui, "auto-update", cfg.auto_update, tr("settings_automatic_updates"), Some(upd_tip), true);
                if matches!(u.state, "available" | "ready") {
                    let r = btn(ui, tr("settings_restart_and_update"), Some(Icon::Download), Style::Tonal, can_restart);
                    if !can_restart {
                        tip(&r, tr("updater_the_update_installs_after_the_study"));
                    }
                    install = r.clicked() && can_restart;
                } else {
                    check = btn(ui, tr("settings_check"), Some(Icon::Refresh), Style::Text, !busy).clicked() && !busy;
                }
            });
            if check {
                c.run(|s| {
                    app::check_update(s);
                    Ok(())
                });
            }
            if install {
                c.run(app::install_update);
            }
            if let Some(on) = flip {
                cfg.auto_update = on;
                self.save(c, cfg, None);
            }
        });
    }
}

/// The very end: the author's mark and signature.
pub fn signature(ui: &mut Ui) {
    let s = Theme::get(ui.ctx()).scheme;
    let hex = |c: egui::Color32| format!("#{:02x}{:02x}{:02x}", c.r(), c.g(), c.b());
    let (fg, bg) = (hex(s.on_surface), hex(s.surface));
    let svg = NIKGOB.replace("FGC", &fg).replace("BGC", &bg);
    ui.add_space(24.0);
    ui.vertical_centered(|ui| {
        ui.add(egui::Image::from_bytes(format!("bytes://cm-nikgob-{}-{}.svg", &fg[1..], &bg[1..]), svg.into_bytes()).fit_to_exact_size(egui::vec2(72.0, 72.0)));
        ui.add_space(8.0);
        ui.label(TypeRole::TitleSmall.style().rich("Made by NikGob", s.on_surface_variant));
    });
    ui.add_space(32.0);
}
