//! The AI the app works with (Settings → AI): Claude Code, the app itself with the user's own API
//! key, or a command of the user's. It makes the shopping lists (`crate::meals`), looks for races
//! and judges the training (`crate::sport`). `backend/src/ai.rs` runs it.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::i18n::tr;

/// What Claude Code is asked to use, by its full id: an alias or the default of an older version may
/// name a retired model (`claude-sonnet-4-5-20250929` until 2026-11-30), and the run dies of a 404.
pub const CLAUDE_MODEL: &str = "claude-sonnet-5-6";
/// The command of 0.5 builds, before the agent picker: a config holding it means Claude Code.
const OLD_DEFAULT_AGENT: &str = "claude -p --mcp-config \"{mcp_config}\" --strict-mcp-config --allowedTools \"mcp__clockmanage__get_diet mcp__clockmanage__wolt_search mcp__clockmanage__wolt_menu mcp__clockmanage__set_meal_options\"";

/// A language model service the app can ask with the user's own API key.
#[derive(Debug, Serialize)]
pub struct Provider {
    pub id: &'static str,
    /// The brand name.
    pub name: &'static str,
    /// Where its API is.
    pub url: &'static str,
    /// What it is asked for unless the user names another one.
    pub model: &'static str,
    /// The page where a key is created.
    pub key_page: &'static str,
}

/// The id of a service of the user's own choice: they give its address and the model.
pub const OWN_SERVICE: &str = "other";

/// The services a key can be for. How each of them is asked is in the app (`backend/src/agent.rs`).
/// The models are the middle ones: good with tools, not the dearest.
pub static PROVIDERS: [Provider; 6] = [
    Provider { id: "anthropic", name: "Anthropic", url: "https://api.anthropic.com/v1", model: CLAUDE_MODEL, key_page: "https://platform.claude.com/keys/api-keys" },
    Provider { id: "openai", name: "OpenAI", url: "https://api.openai.com/v1", model: "gpt-6.2-sol", key_page: "https://platform.openai.com/settings/organization/api-keys" },
    Provider { id: "gemini", name: "Google Gemini", url: "https://generativelanguage.googleapis.com/v1beta/openai", model: "gemini-helium", key_page: "https://aistudio.google.com/apikey" },
    Provider { id: "deepseek", name: "DeepSeek", url: "https://api.deepseek.com", model: "deepseek-flash", key_page: "https://platform.deepseek.com/api_keys" },
    Provider { id: "openrouter", name: "OpenRouter", url: "https://openrouter.ai/api/v1", model: "anthropic/claude-sonnet-5.6", key_page: "https://openrouter.ai/settings/keys" },
    Provider { id: OWN_SERVICE, name: "", url: "", model: "", key_page: "" },
];

/// The service of an id of `PROVIDERS`.
pub fn provider(id: &str) -> &'static Provider {
    PROVIDERS.iter().find(|p| p.id == id).unwrap_or(&PROVIDERS[0])
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Ai {
    /// Who does the work: "claude" (Claude Code, found by itself), "api" (the app itself asks a
    /// language model, with the user's key to `provider`) or "custom" (`agent_cmd`).
    pub agent: String,
    /// Whose API key it is: an id of `PROVIDERS`.
    pub provider: String,
    /// The model to ask, for each service the user named one for; the others get that of `PROVIDERS`.
    pub models: BTreeMap<String, String>,
    /// The address of the user's own service (`OWN_SERVICE`).
    pub api_url: String,
    /// The custom agent's shell command: the prompt comes on stdin, `{mcp_url}` is the MCP
    /// address and `{mcp_config}` a Claude-style config file.
    pub agent_cmd: String,
}

impl Default for Ai {
    fn default() -> Self {
        Self { agent: "claude".into(), provider: PROVIDERS[0].id.into(), models: BTreeMap::new(), api_url: String::new(), agent_cmd: String::new() }
    }
}

impl Ai {
    pub fn normalize(&mut self) {
        if self.agent_cmd == OLD_DEFAULT_AGENT {
            self.agent_cmd.clear();
        }
        if !["api", "custom"].contains(&self.agent.as_str()) {
            self.agent = "claude".into();
        }
        self.provider = provider(&self.provider).id.into();
        self.models.retain(|_, model| !model.is_empty());
    }
}

/// Why the agent ended with nothing saved, if it is something the user can put right. What Claude
/// Code prints about itself, and a raw API 404 of a retired model, are said in words.
pub fn gave_up(output: &str) -> Option<&'static str> {
    if output.contains("not_found_error") && output.contains("model") {
        Some(tr("meals_claudes_model_is_no_longer_available"))
    } else if output.contains("unknown option '--tools'") {
        Some(tr("meals_this_claude_code_is_too_old"))
    } else if output.contains("Please run /login") {
        Some(tr("ai_claude_code_isnt_logged_in"))
    } else if output.contains("hit your") && output.contains("limit") {
        Some(tr("ai_the_limit_of_your_claude_plan"))
    } else {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_old_default_command_means_claude_code() {
        let mut a = Ai { agent: String::new(), agent_cmd: OLD_DEFAULT_AGENT.into(), ..Ai::default() };
        a.normalize();
        assert_eq!((a.agent.as_str(), a.agent_cmd.as_str()), ("claude", ""));
        let mut a = Ai { agent: "custom".into(), agent_cmd: "codex exec -".into(), ..Ai::default() };
        a.normalize();
        assert_eq!((a.agent.as_str(), a.agent_cmd.as_str()), ("custom", "codex exec -"));
    }

    #[test]
    fn a_key_is_for_a_service_the_app_knows() {
        let mut a = Ai { agent: "api".into(), provider: "nobody".into(), ..Ai::default() };
        a.normalize();
        assert_eq!((a.agent.as_str(), a.provider.as_str()), ("api", "anthropic"));
        a.provider = OWN_SERVICE.into();
        a.models = [("openai", "gpt"), ("other", "")].map(|(id, model)| (id.to_owned(), model.to_owned())).into();
        a.normalize();
        assert_eq!((a.provider.as_str(), a.models.into_iter().collect::<Vec<_>>()), ("other", vec![("openai".into(), "gpt".into())]));
    }

    #[test]
    fn what_claude_code_ends_with_is_said_in_words() {
        let raw = r#"API Error 404 {"type":"error","error":{"type":"not_found_error","message":"model: claude-sonnet-4-5-20250929"}}"#;
        assert_eq!(gave_up(raw), Some("Модель Claude больше недоступна. Обновите Claude Code и попробуйте ещё раз."));
        assert_eq!(gave_up("stopped"), None);
        assert!(gave_up("You've hit your session limit · resets 3pm").unwrap().contains("Лимит"));
        assert!(gave_up("error: unknown option '--tools'").unwrap().contains("claude update"));
        assert!(gave_up("Not logged in · Please run /login").unwrap().contains("API-ключ"));
    }
}
