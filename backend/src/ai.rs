//! The AI of Settings → AI at work: Claude Code or the user's own command through the MCP
//! server, or the app itself with the user's API key (`crate::agent`). What it has to do is a
//! [`Task`]: a feature asks for it, and its own MCP tools take the result.

use std::io::{Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{mpsc, Arc};
use std::time::{Duration, Instant};

use clockmanage_core::ai::{self, Ai, Provider, OWN_SERVICE, PROVIDERS};
use clockmanage_core::i18n::tr;
use clockmanage_core::mcp::COACH_TOOLS;
use clockmanage_core::{meals, tr};
use serde::Serialize;
use serde_json::{json, Value};

use crate::agent;
use crate::app::{McpBridge, Shared};

/// The longest a task may take.
pub const TIMEOUT: Duration = Duration::from_secs(600);

/// What the AI is to do.
pub struct Task {
    pub prompt: String,
    /// Who Claude Code is this time: its own system prompt is for programmers.
    pub role: &'static str,
    /// The MCP tools it may call…
    pub tools: &'static [&'static str],
    /// …and the one of them that saves what it was asked for.
    pub saves: &'static str,
    /// It may search the web, where the agent can: Claude Code does.
    pub web: bool,
    /// Its calls carry it, where a result that comes after the end must not count.
    pub run: Option<u64>,
    /// The feature that asked for it. Turned off, it stops the work.
    pub on: fn(&Shared) -> bool,
}

/// Who does it.
pub enum Agent {
    /// Claude Code or the user's own command, through the MCP server.
    Program(Command),
    /// The app itself, with the user's API key.
    Own(agent::Service),
}

/// How many tasks are being done.
static AT_WORK: AtomicUsize = AtomicUsize::new(0);

/// The user may be paying for what is being done: an update waits for its end.
pub fn at_work() -> bool {
    AT_WORK.load(Ordering::Relaxed) > 0
}

/// The agent picked in Settings, ready for `task`, or what is missing for it.
pub fn agent(shared: &Shared, task: &Task) -> Result<Agent, String> {
    let ai = shared.lock().cfg.ai.clone();
    if ai.agent == "api" {
        let key = crate::api_key::read(&shared.store.dir, &ai.provider)?;
        return Ok(Agent::Own(agent::Service::new(&ai, key)?));
    }
    let mcp = shared.mcp.status.lock().unwrap().clone();
    if !mcp.running {
        // On, but its port is taken: say that, not "turn it on".
        return Err(mcp.error.filter(|_| mcp.enabled).unwrap_or_else(|| tr("ai_turn_on_the_mcp_server").to_string()));
    }
    let url = task.run.map_or(mcp.url.clone(), |id| format!("{}/{id}", mcp.url));
    // A file of its own: two tasks may begin at the same time.
    let config = shared.store.dir.join(format!("mcp-{}.json", task.saves));
    let _ = crate::store::write_atomic(&config, &json!({ "mcpServers": { "clockmanage": { "type": "http", "url": url } } }).to_string());
    let mut command = shell(&agent_line(&ai, task, &config.display().to_string(), &url)?);
    if ai.agent != "custom" {
        // Set for all of Windows, a key would pay for the work instead of the plan.
        command.env_remove("ANTHROPIC_API_KEY");
    }
    Ok(Agent::Program(command))
}

/// How an agent ended by itself.
pub struct Ended {
    /// It says that it got through: Claude Code doesn't when the plan's limit stops it.
    pub well: bool,
    /// Its last words.
    pub said: String,
}

impl Agent {
    /// Has the task done, which takes minutes: how the agent ended, or why it was ended early.
    /// Whether the result was saved is the feature's to know.
    pub fn run(self, shared: &Arc<Shared>, task: Task) -> Result<Ended, String> {
        AT_WORK.fetch_add(1, Ordering::Relaxed);
        let ended = match self {
            Agent::Program(command) => spawn_and_wait(shared, command, &task),
            Agent::Own(service) => ask_model(shared, service, task).map(|said| Ended { well: true, said }),
        };
        AT_WORK.fetch_sub(1, Ordering::Relaxed);
        ended
    }
}

/// Claude Code on PATH, or where its installers put it.
fn find_claude() -> Option<std::path::PathBuf> {
    let names: &[&str] = if cfg!(windows) { &["claude.exe", "claude.cmd"] } else { &["claude"] };
    let mut dirs: Vec<std::path::PathBuf> = std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
    for (var, sub) in [("APPDATA", "npm"), ("USERPROFILE", ".local/bin"), ("HOME", ".local/bin"), ("HOME", ".npm-global/bin")] {
        if let Some(base) = std::env::var_os(var) {
            dirs.push(std::path::PathBuf::from(base).join(sub));
        }
    }
    dirs.iter().flat_map(|d| names.iter().map(move |n| d.join(n))).find(|p| p.is_file())
}

/// The shell line of the chosen agent. Claude Code runs on its own login (`claude`, then
/// `/login`), without the user's settings, hooks and plugins, on [`ai::CLAUDE_MODEL`], and may
/// call only the tools of the task.
fn agent_line(ai: &Ai, task: &Task, config: &str, url: &str) -> Result<String, String> {
    if ai.agent == "custom" {
        if ai.agent_cmd.trim().is_empty() {
            return Err(tr("ai_write_the_agent_command_first").to_string());
        }
        return Ok(ai.agent_cmd.replace("{mcp_config}", config).replace("{mcp_url}", url));
    }
    let claude = find_claude().ok_or(tr("meals_claude_code_isnt_found_install_it"))?;
    Ok(format!("\"{}\" {}", claude.display(), claude_flags(task, config)))
}

/// Flags for the built-in Claude Code run. Claude Code's own tools and its prompt for programmers
/// stay out: they are 34,000 tokens of every request. ToolSearch loads the app's tools when they are
/// called. No setting sources at all: started in the home folder, the app would hand it the user's
/// settings and hooks as a project's.
fn claude_flags(task: &Task, config: &str) -> String {
    let tools: Vec<String> = task.tools.iter().map(|t| format!("mcp__clockmanage__{t}")).collect();
    let (own, search) = if task.web { ("ToolSearch,WebSearch", " WebSearch") } else { ("ToolSearch", "") };
    format!(
        "-p --model {} --tools {own} --system-prompt \"{}\" --setting-sources \"\" --mcp-config \"{config}\" --strict-mcp-config --allowedTools \"{}{search}\"",
        ai::CLAUDE_MODEL,
        task.role,
        tools.join(" ")
    )
}

fn shell(line: &str) -> Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let mut c = Command::new("cmd");
        c.raw_arg(format!("/S /C \"{line}\"")).creation_flags(0x0800_0000);
        c
    }
    #[cfg(not(windows))]
    {
        let mut c = Command::new("sh");
        // A group of its own: `kill_tree` ends it as a whole.
        std::os::unix::process::CommandExt::process_group(&mut c, 0);
        c.arg("-c").arg(line);
        c
    }
}

/// Ends the shell and the agent it started.
fn kill_tree(child: &mut Child) {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        let _ = Command::new("taskkill").args(["/F", "/T", "/PID", &child.id().to_string()]).creation_flags(0x0800_0000).status();
    }
    #[cfg(not(windows))]
    unsafe {
        libc::kill(-(child.id() as i32), libc::SIGKILL);
    }
    let _ = child.kill();
    let _ = child.wait();
}

/// Waits until the agent is `done`; an error when it takes too long or its feature is turned off.
fn wait(shared: &Shared, on: fn(&Shared) -> bool, mut done: impl FnMut() -> bool) -> Result<(), String> {
    let mut left = TIMEOUT;
    while !done() {
        if left.is_zero() || !on(shared) {
            return Err(tr("meals_the_agent_took_too_long").to_string());
        }
        let step = Instant::now();
        std::thread::sleep(Duration::from_millis(500));
        // A step that took longer slept with the PC: that time isn't the agent's.
        left = left.saturating_sub(step.elapsed().min(Duration::from_secs(5)));
    }
    Ok(())
}

/// A request to the app's own MCP tools, the server running or not, for the task's `run`.
fn mcp(shared: &Arc<Shared>, run: Option<u64>, method: &str, params: Value) -> Value {
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
    let answer = clockmanage_core::mcp::handle(&request.to_string(), &McpBridge(shared.clone(), run)).unwrap_or_default();
    serde_json::from_str::<Value>(&answer).unwrap_or_default()["result"].take()
}

/// The tools with these names, as MCP lists them.
fn tools(shared: &Arc<Shared>, names: &[&str]) -> Vec<Value> {
    let mut tools: Vec<Value> = serde_json::from_value(mcp(shared, None, "tools/list", json!({}))["tools"].take()).unwrap_or_default();
    tools.retain(|t| names.iter().any(|name| t["name"] == *name));
    tools
}

fn use_tool(shared: &Arc<Shared>, run: Option<u64>, name: &str, args: Value) -> Result<String, String> {
    let mut result = mcp(shared, run, "tools/call", json!({ "name": name, "arguments": args }));
    if result["isError"] != json!(false) {
        return Err(result["content"][0]["text"].as_str().unwrap_or_default().to_string());
    }
    let answer = &mut result["structuredContent"];
    if clockmanage_core::mcp::MEAL_TOOLS.contains(&name) {
        crate::meals::hide_home(answer, shared.lock().cfg.address.country());
    }
    Ok(answer.to_string())
}

/// Has the language model of `service` do the task, with the tools of the MCP server.
fn ask_model(shared: &Arc<Shared>, service: agent::Service, task: Task) -> Result<String, String> {
    let (going, on) = (Arc::new(AtomicBool::new(true)), task.on);
    let run = {
        let (shared, going) = (shared.clone(), going.clone());
        std::thread::spawn(move || service.run(&task.prompt, &tools(&shared, task.tools), task.saves, &|name, args| use_tool(&shared, task.run, name, args), &|| going.load(Ordering::Relaxed)))
    };
    let ended = wait(shared, on, || run.is_finished());
    // A request still out there comes back to a run that is over.
    going.store(false, Ordering::Relaxed);
    ended?;
    run.join().unwrap_or_else(|_| Err(tr("ai_the_agent_ended_without_a_result").to_string()))
}

/// Runs a program with the prompt on stdin; the tail of its output when it ends by itself.
fn spawn_and_wait(shared: &Shared, mut command: Command, task: &Task) -> Result<Ended, String> {
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| tr!("meals_couldnt_start_the_agent", error = e))?;
    if let Some(mut stdin) = child.stdin.take() {
        let _ = stdin.write_all(task.prompt.as_bytes());
    }
    let read = |pipe: Option<Box<dyn Read + Send>>| {
        let (send, text) = mpsc::channel();
        std::thread::spawn(move || {
            let mut bytes = Vec::new();
            if let Some(mut p) = pipe {
                let _ = p.read_to_end(&mut bytes);
            }
            let _ = send.send(String::from_utf8_lossy(&bytes).into_owned());
        });
        text
    };
    let out = read(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = read(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let mut status = None;
    if let Err(e) = wait(shared, task.on, || { status = child.try_wait().ok().flatten(); status.is_some() }) {
        kill_tree(&mut child);
        return Err(e);
    }
    // A process the agent left behind may hold its output open: the run is over all the same.
    let text = |pipe: mpsc::Receiver<String>| pipe.recv_timeout(Duration::from_secs(3)).unwrap_or_default();
    // What the agent said last is on stdout.
    let text = format!("{}\n{}", text(err), text(out));
    let said = text.trim().chars().rev().take(300).collect::<Vec<_>>().into_iter().rev().collect();
    Ok(Ended { well: status.is_some_and(|s| s.success()), said })
}

// ---- what the windows ask for ----

/// What Settings show besides the config.
#[derive(Clone, Serialize)]
pub struct AiView {
    /// Where Claude Code was found; `None` when it isn't installed.
    pub claude: Option<String>,
    /// Every service the user's own API key can be for, and whether there is one (`crate::api_key`).
    pub providers: Vec<(&'static Provider, bool)>,
}

pub fn ai_state(s: &Shared) -> AiView {
    AiView {
        claude: find_claude().map(|p| p.display().to_string()),
        providers: PROVIDERS.iter().map(|p| (p, crate::api_key::is_saved(&s.store.dir, p.id))).collect(),
    }
}

/// Saves the user's API key for the service `p` once a model there has answered with it; an empty
/// one removes it. Returns what to say. Waits for the service: never on a UI thread.
pub fn ai_set_key(s: &Arc<Shared>, p: &Provider, key: &str) -> Result<String, String> {
    // Not the config's: another one may have been picked since.
    let ai = Ai { provider: p.id.into(), ..s.lock().cfg.ai.clone() };
    let key = key.trim();
    let done = if key.is_empty() {
        tr("meals_key_removed").to_string()
    } else {
        let service = agent::Service::new(&ai, key.to_string())?;
        // With the tools of the features that are on; a service refuses an empty list of them.
        let names: Vec<&str> = meals::AGENT_TOOLS.into_iter().chain(COACH_TOOLS).chain(["get_session_state"]).collect();
        service.check(&tools(s, &names))?;
        tr!("meals_key_saved", service = service.name)
    };
    {
        let g = s.lock();
        // The address was changed during the check: the key isn't for the new one.
        if ai.provider == OWN_SERVICE && g.cfg.ai.api_url != ai.api_url {
            return Err(tr("ai_enter_an_api_key_first").to_string());
        }
        crate::api_key::save(&s.store.dir, &ai.provider, key)?;
    }
    s.host.event(crate::UiEvent::Config);
    Ok(done)
}

#[cfg(test)]
mod tests {
    use super::{claude_flags, Task};

    #[test]
    fn claude_is_asked_for_sonnet_5_6_not_the_retired_one() {
        let task = Task { prompt: String::new(), role: "You make lists.", tools: &["get_diet", "set_shopping_list"], saves: "set_shopping_list", web: false, run: None, on: |_| true };
        let flags = claude_flags(&task, r"C:\cfg.json");
        assert!(flags.contains("--model claude-sonnet-5-6 --tools ToolSearch --system-prompt \"You make lists.\""), "{flags}");
        assert!(!flags.contains("claude-sonnet-4-5"), "{flags}");
        assert!(flags.contains(r#"--setting-sources "" "#), "{flags}");
        assert!(flags.contains(r#"--mcp-config "C:\cfg.json""#), "{flags}");
        assert!(flags.ends_with(r#"--allowedTools "mcp__clockmanage__get_diet mcp__clockmanage__set_shopping_list""#), "{flags}");
        let flags = claude_flags(&Task { web: true, ..task }, r"C:\cfg.json");
        assert!(flags.contains("--tools ToolSearch,WebSearch --system-prompt") && flags.ends_with(r#"set_shopping_list WebSearch""#), "{flags}");
    }
}
