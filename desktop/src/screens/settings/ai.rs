//! "ИИ": who does what the app has for an AI: Claude Code, the app itself with the user's own API
//! key, or a command of the user's. A key is saved once its service has answered to it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

use clockmanage_backend::ai::{self, AiView};
use clockmanage_core::ai::{Ai, Provider, OWN_SERVICE};
use clockmanage_core::i18n::tr;
use clockmanage_core::{tr, Config};
use egui::{Align, Id, Key, Layout, Ui, Vec2};
use nikgob_md3e::components::Style;
use nikgob_md3e::{Icon, Theme};

use super::{btn, item, row, section, segmented, sides, Badge, Settings};
use crate::app::{Ctx, Loader};
use crate::screens::meals::{code, field, heading, open, para, pill, Kind, D_STYLE};
use crate::screens::Route;

#[derive(Default)]
pub(super) struct AiState {
    view: Loader<Arc<AiView>>,
    /// When a service was picked: the page moves then.
    picked_at: f64,
    /// The user's API key being typed: it goes to `ai_set_key` and nowhere else.
    key: String,
    key_saved: Arc<AtomicBool>,
    checking: Arc<AtomicBool>,
}

impl AiState {
    pub(super) fn reload(&mut self) {
        self.view.reload();
    }
}

/// The name of who does the work.
pub(crate) fn who(cfg: &Config) -> &'static str {
    match cfg.ai.agent.as_str() {
        "api" => tr("meals_api_key"),
        "custom" => tr("meals_custom_command"),
        _ => tr("meals_claude_code"),
    }
}

/// Until when Settings keeps the AI at the top of the window.
fn jump_id() -> Id {
    Id::new("cm-set-to-ai")
}

/// Opens Settings at the AI.
pub(crate) fn show_it(ui: &Ui, c: &mut Ctx<'_>) {
    // The rows above measure themselves in the first frames.
    let until = ui.input(|i| i.time) + 0.4;
    ui.data_mut(|d| d.insert_temp(jump_id(), until));
    *c.navigate = Some(Route::Settings);
}

/// The text of a field.
fn text<'a>(ai: &'a mut Ai, id: &str) -> &'a mut String {
    match id {
        "ai-model" => ai.models.entry(ai.provider.clone()).or_default(),
        "ai-url" => &mut ai.api_url,
        _ => &mut ai.agent_cmd,
    }
}

impl Settings {
    pub(super) fn ai(&mut self, ui: &mut Ui, c: &Ctx<'_>, cfg: &mut Config) {
        if self.ai.key_saved.swap(false, Ordering::Relaxed) {
            self.ai.key.clear();
        }
        let now = ui.input(|i| i.time);
        if ui.data(|d| d.get_temp::<f64>(jump_id())).is_some_and(|until| now < until) {
            ui.scroll_to_cursor_animation(Some(Align::Min), egui::style::ScrollAnimation::none());
            ui.ctx().request_repaint();
        }
        let view = self.ai.view.get(c, |s| Ok(Arc::new(ai::ai_state(s)))).and_then(|g| g.as_ref().and_then(|r| r.as_ref().ok().cloned()));
        section(ui, Some(tr("settings_ai")), Some(tr("settings_it_makes_the_shopping_lists")), |ui| {
            let agents = [("claude", tr("meals_claude_code")), ("api", tr("meals_api_key")), ("custom", tr("meals_custom_command"))];
            let mut picked = None;
            row(ui, tr("settings_who_does_the_work"), None, None, |ui| {
                picked = segmented(ui, "ai", cfg.ai.agent.as_str(), &agents.map(|(id, name)| (id, name, None, true)));
            });
            // The second press of a double click on a service may land here.
            if let Some(agent) = picked.filter(|_| now - self.ai.picked_at > 0.5) {
                cfg.ai.agent = agent.to_owned();
                self.save(c, cfg, None);
            }
            let Some(view) = view else { return };
            let s = Theme::get(ui.ctx()).scheme;
            match cfg.ai.agent.as_str() {
                "api" => self.own_model(ui, c, cfg, &view),
                "custom" => item(ui, false, |ui| {
                    ui.spacing_mut().item_spacing.y = 16.0;
                    self.ai_field(ui, c, cfg, "ai-cmd", "codex exec --skip-git-repo-check -");
                    para(ui, &tr!("meals_the_task_comes_on_stdin", url = code("{mcp_url}"), config = code("{mcp_config}")), D_STYLE, s.on_surface_variant);
                }),
                _ => {
                    let (icon, text) = match &view.claude {
                        Some(path) => (Icon::Check, tr!("meals_found_it_runs_on_its_own", path = code(path))),
                        None => (Icon::Warning, tr("meals_claude_code_isnt_found_install_it").to_owned()),
                    };
                    item(ui, false, |ui| {
                        let badge = Badge::soft(ui, icon);
                        sides(ui, Some(badge), |ui| para(ui, &text, D_STYLE, s.on_surface_variant), |_| ())
                    });
                }
            }
        });
    }

    /// The language model the app asks by itself: whose it is, which one, and the user's key.
    fn own_model(&mut self, ui: &mut Ui, c: &Ctx<'_>, cfg: &mut Config, view: &AiView) {
        let Some(&(service, saved)) = view.providers.iter().find(|(p, _)| p.id == cfg.ai.provider) else { return };
        let own = service.id == OWN_SERVICE;
        let mut picked = None;
        item(ui, false, |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            heading(ui, tr("meals_ai_service"), tr("ai_clockmanage_asks_the_service_itself"));
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = Vec2::splat(8.0);
                for (p, _) in &view.providers {
                    let name = if p.id == OWN_SERVICE { tr("meals_other") } else { p.name };
                    if pill(ui, p.id, name, p.id == service.id).clicked() && p.id != service.id {
                        picked = Some(p.id);
                    }
                }
            });
        });
        if own {
            item(ui, false, |ui| {
                ui.spacing_mut().item_spacing.y = 16.0;
                heading(ui, tr("meals_api_address"), tr("meals_any_service_that_works_like"));
                self.ai_field(ui, c, cfg, "ai-url", "https://api.x.ai/v1");
            });
        }
        item(ui, false, |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            let about = if own { tr("meals_its_name_as_the_service").to_owned() } else { tr!("meals_leave_it_empty_for", model = code(service.model)) };
            heading(ui, tr("meals_model"), &about);
            self.ai_field(ui, c, cfg, "ai-model", service.model);
        });
        if saved {
            let about = tr!("meals_saved_it_stays_on_this", service = if own { &cfg.ai.api_url } else { service.name });
            row(ui, tr("meals_api_key"), None, Some(&about), |ui| {
                if btn(ui, tr("meals_remove_the_key"), Some(Icon::Delete), Style::Tonal, true).clicked() {
                    c.run_say(|s| ai::ai_set_key(s, service, ""));
                }
            });
        } else {
            self.own_key(ui, c, cfg, service);
        }
        if let Some(id) = picked {
            cfg.ai.provider = id.to_owned();
            self.save(c, cfg, None);
            self.ai.picked_at = ui.input(|i| i.time);
            self.ai.key.clear();
            // A key still being checked is for the other service: the field and the button are free.
            (self.ai.checking, self.ai.key_saved) = Default::default();
        }
    }

    /// A field that saves when it is left or on Enter.
    fn ai_field(&mut self, ui: &mut Ui, c: &Ctx<'_>, cfg: &mut Config, id: &str, hint: &str) {
        // One for each service: Undo must not bring back the model of another.
        let key = format!("{id} {}", cfg.ai.provider);
        let saved = text(&mut cfg.ai, id).clone();
        let typed = self.edits.entry(key.clone()).or_insert_with(|| saved.clone());
        let r = field(ui, &key, typed, hint, ui.available_width(), Kind::Code);
        if r.lost_focus() {
            let typed = self.edits.remove(&key).unwrap_or_default().trim().to_owned();
            if typed != saved {
                *text(&mut cfg.ai, id) = typed;
                self.save(c, cfg, None);
            }
        } else if !r.has_focus() {
            *typed = saved;
        }
    }

    /// The user's API key for `service`, to be checked there and saved.
    fn own_key(&mut self, ui: &mut Ui, c: &Ctx<'_>, cfg: &Config, service: &'static Provider) {
        let own = service.id == OWN_SERVICE;
        let about = if own { tr("meals_it_goes_only_to_this_address").to_owned() } else { tr!("meals_it_stays_on_this_pc", service = service.name) };
        let checking = self.ai.checking.load(Ordering::Relaxed);
        let ready = !checking && !self.ai.key.trim().is_empty();
        let mut check = false;
        item(ui, false, |ui| {
            ui.spacing_mut().item_spacing.y = 16.0;
            sides(ui, None, |ui| heading(ui, tr("meals_api_key"), &about), |ui| {
                if !own && btn(ui, tr("meals_create_a_key"), Some(Icon::Open), Style::Text, true).clicked() {
                    open(ui, c, service.key_page);
                }
            });
            let mut typed = |ui: &mut Ui, width: f32| {
                let r = field(ui, "own-key", &mut self.ai.key, tr("meals_paste_the_key_here"), width, Kind::Secret);
                check |= r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                // Undo must not bring a saved key back.
                if self.ai.key.is_empty() && !r.has_focus() {
                    egui::text_edit::TextEditState::default().store(ui.ctx(), r.id);
                }
            };
            let label = if checking { tr("meals_checking_the_key") } else { tr("meals_check_and_save") };
            let button = |ui: &mut Ui| btn(ui, label, Some(Icon::Check), Style::Tonal, ready).clicked();
            let full = ui.available_width();
            check |= if full < 480.0 {
                typed(ui, full);
                button(ui)
            } else {
                // The button first from the right; the field takes the rest.
                ui.allocate_ui_with_layout(Vec2::new(full, 40.0), Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let pressed = button(ui);
                    typed(ui, ui.available_width().max(1.0));
                    pressed
                })
                .inner
            };
        });
        if ready && check {
            self.ai.checking.store(true, Ordering::Relaxed);
            let (key, checking, saved) = (self.ai.key.clone(), self.ai.checking.clone(), self.ai.key_saved.clone());
            // The key is checked with the model and at the address on the screen.
            let save = self.save_job(cfg);
            c.run_say(move |s| {
                let r = save(s).and_then(|()| ai::ai_set_key(s, service, &key));
                checking.store(false, Ordering::Relaxed);
                saved.store(r.is_ok(), Ordering::Relaxed);
                r
            });
        }
    }
}
