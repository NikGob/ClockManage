//! The agent inside the app: it asks a language model with the user's own API key and runs the
//! tools of the app that the model calls. No other program is needed, and the MCP server may be off.
//!
//! Every service is asked in its own dialect ([`Api`]). The conversation is a list of messages the
//! way the service writes them, and it only grows: an answer goes back exactly as it came, because
//! models refuse a conversation without their own thoughts and signatures, and a start that stays
//! the same is read from the service's cache for a small part of the price.

use std::sync::OnceLock;
use std::thread;
use std::time::Duration;

use clockmanage_core::ai::{self, Ai, OWN_SERVICE};
use clockmanage_core::i18n::tr;
use clockmanage_core::meals::short;
use clockmanage_core::tr;
use reqwest::blocking::Client;
use reqwest::{redirect, Url};
use serde_json::{json, Value};

/// The longest answer, the model's thinking included. The one with the whole list has about 7,000.
const MAX_ANSWER: u32 = 32_000;
/// A run that has read and written more than this is stopped: it is the user's money. A list takes
/// under a million, most of it read from the cache.
const MAX_TOKENS: u64 = 3_000_000;
const ANSWER_TIME: Duration = Duration::from_secs(300);
/// Seconds to wait before a request is sent again, unless the service says how many.
const WAITS: [u64; 5] = [2, 5, 10, 20, 40];
/// How many tools run at once.
const AT_ONCE: usize = 10;

/// Runs a tool: its answer as JSON, or what is wrong.
pub type Tool<'a> = dyn Fn(&str, Value) -> Result<String, String> + Sync + 'a;

#[derive(Clone, Copy)]
enum Api {
    /// Anthropic's Messages.
    Messages,
    /// OpenAI's Responses: its newest models call tools only here.
    Responses,
    /// OpenAI's older Chat Completions, which every other service offers.
    Chat,
}

/// Where to ask which model, and with whose key.
pub struct Service {
    id: &'static str,
    /// The brand name, or the host of the user's own service.
    pub name: String,
    url: String,
    model: String,
    key: String,
    /// The same in every request of a run.
    session: String,
}

/// What a model said.
struct Answer {
    /// Its messages for the conversation, unchanged.
    said: Vec<Value>,
    calls: Vec<Call>,
    text: String,
    /// Why it stopped, in the words of the service.
    stop: String,
    tokens: u64,
}

struct Call {
    id: String,
    name: String,
    /// `None`: what the model wrote isn't JSON.
    args: Option<Value>,
}

/// Why there is no answer.
struct Refusal {
    text: String,
    /// Asking again may help, after this many seconds if the service named them.
    again: bool,
    after: Option<u64>,
}

/// A client of its own: with a redirect the key would go wherever the address leads. `http:` is only
/// a program on this PC, asked directly: a proxy would get the key and the diet unencrypted.
fn client(url: &str) -> &'static Client {
    static CLIENTS: [OnceLock<Client>; 2] = [OnceLock::new(), OnceLock::new()];
    let here = url.starts_with("http:");
    CLIENTS[usize::from(here)].get_or_init(|| {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let client = Client::builder()
            .user_agent(crate::meals::USER_AGENT)
            .redirect(redirect::Policy::none())
            .connect_timeout(Duration::from_secs(20))
            .tcp_keepalive(Duration::from_secs(30))
            .timeout(ANSWER_TIME);
        let client = if here { client.no_proxy() } else { client };
        client.build().expect("http client")
    })
}

/// A login in an address (`https://me:password@…`): settings are no place for a password.
pub fn has_login(address: &str) -> bool {
    address.contains('@')
}

/// The host and the base address of the user's own service. Without encryption only on this PC:
/// anyone on the way could read the key.
fn own_address(typed: &str) -> Option<(String, String)> {
    let base = typed.trim().trim_end_matches('/').trim_end_matches("/chat/completions");
    let url = Url::parse(base).ok()?;
    let host = url.host_str()?;
    let here = ["localhost", "127.0.0.1", "[::1]"].contains(&host);
    (!has_login(typed) && (url.scheme() == "https" || url.scheme() == "http" && here)).then(|| (host.to_owned(), url.as_str().trim_end_matches('/').to_owned()))
}

impl Service {
    /// The service picked in Settings, or what is missing there.
    pub fn new(ai: &Ai, key: String) -> Result<Self, String> {
        let p = ai::provider(&ai.provider);
        let model = ai.models.get(p.id).map_or(p.model, String::as_str);
        let (name, url) = if p.id != OWN_SERVICE {
            (p.name.to_owned(), p.url.to_owned())
        } else if ai.api_url.is_empty() || model.is_empty() {
            return Err(tr("ai_write_the_address_and_the_model").to_owned());
        } else {
            own_address(&ai.api_url).ok_or(tr("meals_the_address_starts_with_https"))?
        };
        if !key.chars().all(|c| c.is_ascii_graphic()) {
            return Err(tr!("meals_service_doesnt_accept_this_api_key", service = name));
        }
        Ok(Self { id: p.id, name, url, model: model.to_owned(), key, session: format!("{:032x}", rand::random::<u128>()) })
    }

    fn api(&self) -> Api {
        match self.id {
            "anthropic" => Api::Messages,
            "openai" => Api::Responses,
            _ => Api::Chat,
        }
    }

    /// One small question with everything a run sends: when it is answered, the key, the model and
    /// the tools are all right.
    pub fn check(&self, tools: &[Value]) -> Result<(), String> {
        self.send(&self.body(&[user("Reply with OK.")], tools)).map(drop).map_err(|no| no.text)
    }

    /// The conversation so far and the tools (as MCP lists them) in the dialect of the service.
    fn body(&self, talk: &[Value], tools: &[Value]) -> Value {
        let tool = |t: &Value| {
            let mut schema = t["inputSchema"].clone();
            if let Some(schema) = schema.as_object_mut() {
                // Not every service knows this one; the tools leave out what they don't know anyway.
                schema.remove("additionalProperties");
                // Gemini refuses an empty list of properties, the others want one.
                if self.id == "gemini" && schema["properties"] == json!({}) {
                    schema.remove("properties");
                }
            }
            match self.api() {
                Api::Messages => json!({ "name": t["name"], "description": t["description"], "input_schema": schema }),
                Api::Responses => json!({ "type": "function", "name": t["name"], "description": t["description"], "parameters": schema, "strict": false }),
                Api::Chat => json!({ "type": "function", "function": { "name": t["name"], "description": t["description"], "parameters": schema } }),
            }
        };
        let tools: Vec<Value> = tools.iter().map(tool).collect();
        match self.api() {
            Api::Messages => json!({ "model": self.model, "max_tokens": MAX_ANSWER, "cache_control": { "type": "ephemeral" }, "tools": tools, "messages": talk }),
            // Nothing is stored at OpenAI: a model's thoughts come sealed and go back with the rest.
            Api::Responses => json!({ "model": self.model, "max_output_tokens": MAX_ANSWER, "store": false, "tools": tools, "input": talk }),
            Api::Chat => {
                let mut body = json!({ "model": self.model, "tools": tools, "messages": talk });
                if self.id != OWN_SERVICE {
                    body["max_tokens"] = json!(MAX_ANSWER);
                }
                if self.id == "openrouter" {
                    // It keeps to the provider that has the conversation in its cache.
                    body["session_id"] = json!(self.session);
                    if self.model.contains("anthropic/") {
                        // Claude caches only when asked to; other models do by themselves.
                        body["cache_control"] = json!({ "type": "ephemeral" });
                    }
                }
                body
            }
        }
    }

    fn send(&self, body: &Value) -> Result<Answer, Refusal> {
        let post = |path: &str| client(&self.url).post(format!("{}/{path}", self.url));
        let request = match self.api() {
            Api::Messages => post("messages").header("x-api-key", &self.key).header("anthropic-version", "2026-10-21"),
            Api::Responses => post("responses").bearer_auth(&self.key),
            Api::Chat => post("chat/completions").bearer_auth(&self.key),
        };
        let no_answer = |error: String| tr!("meals_service_didnt_answer", service = self.name, error = error);
        let cut_off = |e: reqwest::Error| Refusal { text: no_answer(e.without_url().to_string()), again: true, after: None };
        let res = request.json(body).send().map_err(cut_off)?;
        let status = res.status();
        let after = res.headers().get("retry-after").and_then(|s| s.to_str().ok()?.parse().ok());
        let body: Value = serde_json::from_str(&res.text().map_err(cut_off)?).unwrap_or_default();

        // Gemini puts an error into an array, OpenRouter may send one with the status 200.
        let said = body.get(0).unwrap_or(&body);
        let error = [&said["error"], &said["choices"][0]["error"]].into_iter().find(|e| !e.is_null());
        if status.is_success() && error.is_none() {
            return self.read(&body).ok_or_else(|| Refusal { text: no_answer(status.as_u16().to_string()), again: false, after: None });
        }
        let code = match error.and_then(|e| e["code"].as_u64()) {
            Some(code) if status.is_success() => code,
            None if status.is_success() => 500,
            _ => status.as_u16().into(),
        };
        let message = error.and_then(|e| e["message"].as_str().or(e.as_str())).or(said["message"].as_str()).or(said["detail"].as_str());
        // Gemini and xAI answer 400 to a wrong key. What they say of it may have a part of the key.
        let bad_key = code == 401 || code == 400 && message.is_some_and(|m| m.to_lowercase().contains("api key"));
        let text = match message {
            _ if bad_key => tr!("meals_service_doesnt_accept_this_api_key", service = self.name),
            // The text is saved, shown and pushed to the iPhone, and Google writes the key of a suspended user into it.
            Some(message) => format!("{}: {}", self.name, short(&message.replace(&self.key, "…"), 300)),
            None => no_answer(code.to_string()),
        };
        // OpenRouter answers 402 while other requests hold the money, Groq 400 when the model wrote
        // a call that isn't JSON.
        let passing = code == 402 && after.is_some() || error.is_some_and(|e| !e["failed_generation"].is_null());
        Err(Refusal { text, again: passing || matches!(code, 408 | 429 | 500..), after })
    }

    /// `None` when this isn't an answer of a model at all.
    fn read(&self, body: &Value) -> Option<Answer> {
        let text = |v: &Value| v.as_str().unwrap_or_default().to_owned();
        // The arguments come as a string of JSON; without any it may be empty.
        let written = |v: &Value| match v {
            Value::String(s) if s.trim().is_empty() => Some(json!({})),
            Value::String(s) => serde_json::from_str(s).ok(),
            args => Some(args.clone()),
        };
        let list = |v: &Value| v.as_array().cloned().unwrap_or_default();
        let of_type = |items: &[Value], kind: &str| items.iter().filter(|i| i["type"] == kind).cloned().collect::<Vec<_>>();
        let usage = &body["usage"];
        Some(match self.api() {
            Api::Messages => {
                let blocks = body["content"].as_array()?;
                Answer {
                    said: vec![json!({ "role": "assistant", "content": blocks })],
                    calls: of_type(blocks, "tool_use").iter().map(|c| Call { id: text(&c["id"]), name: text(&c["name"]), args: Some(c["input"].clone()) }).collect(),
                    text: of_type(blocks, "text").iter().map(|b| text(&b["text"])).collect(),
                    stop: text(&body["stop_reason"]),
                    tokens: ["input_tokens", "cache_creation_input_tokens", "cache_read_input_tokens", "output_tokens"].iter().filter_map(|k| usage[*k].as_u64()).sum(),
                }
            }
            Api::Responses => {
                let items = body["output"].as_array()?;
                Answer {
                    said: items.clone(),
                    calls: of_type(items, "function_call").iter().map(|c| Call { id: text(&c["call_id"]), name: text(&c["name"]), args: written(&c["arguments"]) }).collect(),
                    text: of_type(items, "message").iter().flat_map(|m| list(&m["content"])).map(|part| text(&part["text"])).collect(),
                    stop: text(&body["incomplete_details"]["reason"]),
                    tokens: usage["total_tokens"].as_u64().unwrap_or(0),
                }
            }
            Api::Chat => {
                let choice = &body["choices"][0];
                let message = Some(&choice["message"]).filter(|m| m.is_object())?;
                Answer {
                    said: vec![message.clone()],
                    calls: list(&message["tool_calls"]).iter().map(|c| Call { id: text(&c["id"]), name: text(&c["function"]["name"]), args: written(&c["function"]["arguments"]) }).collect(),
                    // A string; from Mistral's thinking models a list of parts.
                    text: list(&message["content"]).iter().map(|part| text(&part["text"])).collect::<String>() + &text(&message["content"]),
                    stop: text(&choice["finish_reason"]),
                    tokens: usage["total_tokens"].as_u64().unwrap_or(0),
                }
            }
        })
    }

    /// The messages that answer the calls of a model.
    fn results(&self, calls: &[Call], results: Vec<Result<String, String>>) -> Vec<Value> {
        let results = calls.iter().zip(results).map(|(call, result)| (&call.id, result.is_err(), result.unwrap_or_else(|e| format!("Error: {e}"))));
        match self.api() {
            // All of them in one message.
            Api::Messages => {
                let results: Vec<Value> = results.map(|(id, failed, text)| json!({ "type": "tool_result", "tool_use_id": id, "content": text, "is_error": failed })).collect();
                vec![json!({ "role": "user", "content": results })]
            }
            Api::Responses => results.map(|(id, _, text)| json!({ "type": "function_call_output", "call_id": id, "output": text })).collect(),
            Api::Chat => results.map(|(id, _, text)| json!({ "role": "tool", "tool_call_id": id, "content": text })).collect(),
        }
    }

    /// Sends the conversation, again and again while the service is busy or can't be reached.
    fn ask(&self, talk: &[Value], tools: &[Value], on: &dyn Fn() -> bool) -> Result<Answer, String> {
        let body = self.body(talk, tools);
        let mut waits = WAITS.into_iter();
        loop {
            let no = match self.send(&body) {
                Ok(answer) => return Ok(answer),
                Err(no) => no,
            };
            match waits.next().map(|wait| no.after.unwrap_or(wait)) {
                Some(wait) if no.again && wait <= 60 => thread::sleep(Duration::from_secs(wait)),
                _ => return Err(no.text),
            }
            if !on() {
                return Err(no.text);
            }
        }
    }

    /// Gives the model the `prompt` and the `tools` until the one that `saves` has done so: its last
    /// words, or why the run ended early. It goes on only while `on`.
    pub fn run(&self, prompt: &str, tools: &[Value], saves: &str, tool: &Tool, on: &dyn Fn() -> bool) -> Result<String, String> {
        let mut talk = vec![user(prompt)];
        let (mut tokens, mut saved, mut told) = (0, false, false);
        while on() {
            let answer = self.ask(&talk, tools, on)?;
            tokens += answer.tokens;
            if tokens > MAX_TOKENS {
                return Err(tr("meals_the_agent_used_too_many_tokens").to_owned());
            }
            // Cut off at the longest answer: its last call may lack the end.
            if ["max_tokens", "max_output_tokens", "length"].contains(&answer.stop.as_str()) {
                return Err(tr("ai_the_answer_got_cut_off_it").to_owned());
            }
            let nothing = answer.text.trim().is_empty() && answer.calls.is_empty();
            if nothing && (saved || told) {
                return Ok(answer.stop);
            }
            // An empty message in the conversation would be refused.
            if !nothing {
                talk.extend(answer.said);
            }
            if !answer.calls.is_empty() {
                told = false;
                let results = use_tools(&answer.calls, tools, saves, tool, on);
                saved |= answer.calls.iter().zip(&results).any(|(call, result)| call.name == saves && result.is_ok());
                talk.extend(self.results(&answer.calls, results));
            } else if saved || told {
                return Ok(short(&answer.text, 300));
            } else {
                told = true;
                talk.push(user(&format!("Nobody reads what you write here, and nothing is saved yet. Go on with the tools until {saves} has saved it.")));
            }
        }
        Ok(String::new())
    }
}

fn user(text: &str) -> Value {
    json!({ "role": "user", "content": text })
}

/// Runs the calls of one answer, while `on`: searches side by side, as each takes a second or two, the
/// one that `saves` alone and in its turn, as the next one may correct it. Only the `tools` the model
/// was given: what it reads on a page must not talk it into anything else.
fn use_tools(calls: &[Call], tools: &[Value], saves: &str, tool: &Tool, on: &dyn Fn() -> bool) -> Vec<Result<String, String>> {
    let one = |call: &Call| match &call.args {
        _ if !tools.iter().any(|t| t["name"] == call.name.as_str()) => Err(format!("There is no tool {}.", call.name)),
        None => Err("The arguments are not valid JSON.".to_owned()),
        Some(args) => tool(&call.name, args.clone()),
    };
    let batch = |calls: &[Call]| {
        thread::scope(|s| {
            let running: Vec<_> = calls.iter().map(|call| s.spawn(move || one(call))).collect();
            running.into_iter().map(|r| r.join().unwrap_or_else(|_| Err("The tool failed.".to_owned()))).collect::<Vec<_>>()
        })
    };
    let alone = |call: &Call| call.name == saves;
    let batches = calls.chunk_by(|a, b| !alone(a) && !alone(b)).flat_map(|calls| calls.chunks(AT_ONCE));
    batches.take_while(|_| on()).flat_map(batch).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;
    use tiny_http::{Header, Response, Server};

    /// The tool that ends a run.
    const SAVES: &str = "set_shopping_list";

    /// What a service was asked: the path, the headers and the body.
    type Asked = (String, String, Value);

    /// A service that gives these answers (status, one header, body) and tells what it was asked.
    fn fake(id: &'static str, answers: Vec<(u16, &'static str, String)>) -> (Service, thread::JoinHandle<Vec<Asked>>) {
        let server = Server::http("127.0.0.1:0").unwrap();
        let url = format!("http://{}/v1", server.server_addr().to_ip().unwrap());
        let asked = thread::spawn(move || {
            let answer = |(status, header, text): (u16, &str, String)| {
                let mut req = server.recv().unwrap();
                let mut body = String::new();
                req.as_reader().read_to_string(&mut body).unwrap();
                let headers = req.headers().iter().map(|h| format!("{}: {}\n", h.field.as_str().as_str().to_lowercase(), h.value)).collect();
                let asked = (req.url().to_owned(), headers, serde_json::from_str(&body).unwrap());
                let mut response = Response::from_string(text).with_status_code(status);
                if let Ok(header) = header.parse::<Header>() {
                    response.add_header(header);
                }
                req.respond(response).unwrap();
                asked
            };
            answers.into_iter().map(answer).collect()
        });
        (Service { id, name: "Fake".into(), url, model: "some-model".into(), key: "made-up-key".into(), session: "run-1".into() }, asked)
    }

    fn ok(body: Value) -> (u16, &'static str, String) {
        (200, "", body.to_string())
    }

    fn tools() -> Vec<Value> {
        let tool = |name: &str, properties: Value| json!({ "name": name, "description": "d", "inputSchema": { "type": "object", "properties": properties, "additionalProperties": false }, "annotations": { "readOnlyHint": true } });
        vec![tool("get_diet", json!({})), tool("food_search", json!({ "query": { "type": "string" } })), tool("set_shopping_list", json!({ "groups": { "type": "array" } }))]
    }

    /// Answers the way the documentation of each service shows them: two calls at once, the list, a word.
    fn answers(id: &str) -> Vec<Value> {
        let calls = [vec![("c1", "get_diet", json!({})), ("c2", "food_search", json!({ "query": "losos" }))], vec![("c3", "set_shopping_list", json!({ "groups": [] }))], vec![]];
        let answer = |calls: &Vec<(&str, &str, Value)>| match id {
            "anthropic" => {
                let mut content = vec![json!({ "type": "thinking", "thinking": "", "signature": "signed" })];
                content.extend(calls.iter().map(|(id, name, args)| json!({ "type": "tool_use", "id": id, "name": name, "input": args })));
                if calls.is_empty() {
                    content.push(json!({ "type": "text", "text": "Saved." }));
                }
                let stop = if calls.is_empty() { "end_turn" } else { "tool_use" };
                json!({ "type": "message", "role": "assistant", "content": content, "stop_reason": stop, "usage": { "input_tokens": 5, "cache_read_input_tokens": 990, "cache_creation_input_tokens": 0, "output_tokens": 5 } })
            }
            "openai" => {
                let mut output = vec![json!({ "type": "reasoning", "id": "rs_1", "summary": [], "encrypted_content": "sealed" })];
                output.extend(calls.iter().map(|(id, name, args)| json!({ "type": "function_call", "id": "fc_1", "call_id": id, "name": name, "arguments": args.to_string(), "status": "completed" })));
                if calls.is_empty() {
                    output.push(json!({ "type": "message", "role": "assistant", "phase": "final_answer", "content": [{ "type": "output_text", "text": "Saved.", "annotations": [] }] }));
                }
                json!({ "object": "response", "status": "completed", "error": null, "incomplete_details": null, "output": output, "usage": { "total_tokens": 1000 } })
            }
            _ => {
                let mut message = json!({ "role": "assistant", "content": null, "reasoning_content": "thoughts" });
                if calls.is_empty() {
                    message["content"] = json!("Saved.");
                } else {
                    // Without arguments some models write nothing at all.
                    let args = |a: &Value| if *a == json!({}) { String::new() } else { a.to_string() };
                    message["tool_calls"] = calls.iter().map(|(id, name, a)| json!({ "id": id, "type": "function", "extra_content": { "google": { "thought_signature": "signed" } }, "function": { "name": name, "arguments": args(a) } })).collect();
                }
                json!({ "choices": [{ "index": 0, "message": message, "finish_reason": if calls.is_empty() { "stop" } else { "tool_calls" } }], "usage": { "total_tokens": 1000 } })
            }
        };
        calls.iter().map(answer).collect()
    }

    #[test]
    fn a_list_is_made_through_every_api() {
        let done = |id: &str| match id {
            "anthropic" => json!([{ "role": "user", "content": [
                { "type": "tool_result", "tool_use_id": "c1", "content": "{\"diet\":\"fish\"}", "is_error": false },
                { "type": "tool_result", "tool_use_id": "c2", "content": "Error: no such store", "is_error": true }] }]),
            "openai" => json!([{ "type": "function_call_output", "call_id": "c1", "output": "{\"diet\":\"fish\"}" }, { "type": "function_call_output", "call_id": "c2", "output": "Error: no such store" }]),
            _ => json!([{ "role": "tool", "tool_call_id": "c1", "content": "{\"diet\":\"fish\"}" }, { "role": "tool", "tool_call_id": "c2", "content": "Error: no such store" }]),
        };
        for (id, path, key, talk) in [
            ("anthropic", "/v1/messages", "x-api-key: made-up-key\n", "messages"),
            ("openai", "/v1/responses", "authorization: Bearer made-up-key\n", "input"),
            ("gemini", "/v1/chat/completions", "authorization: Bearer made-up-key\n", "messages"),
            ("deepseek", "/v1/chat/completions", "authorization: Bearer made-up-key\n", "messages"),
            ("openrouter", "/v1/chat/completions", "authorization: Bearer made-up-key\n", "messages"),
            (OWN_SERVICE, "/v1/chat/completions", "authorization: Bearer made-up-key\n", "messages"),
        ] {
            let (service, asked) = fake(id, answers(id).into_iter().map(ok).collect());
            let used = Mutex::new(vec![]);
            let tool = |name: &str, args: Value| {
                used.lock().unwrap().push(format!("{name} {args}"));
                match name {
                    "get_diet" => Ok(json!({ "diet": "fish" }).to_string()),
                    "food_search" => Err("no such store".into()),
                    _ => Ok("{}".into()),
                }
            };
            assert_eq!(service.run("Make a list", &tools(), SAVES, &tool, &|| true), Ok("Saved.".into()), "{id}");
            let mut used = used.into_inner().unwrap();
            used[..2].sort();
            assert_eq!(used, [r#"food_search {"query":"losos"}"#, "get_diet {}", r#"set_shopping_list {"groups":[]}"#], "{id}");

            let asked = asked.join().unwrap();
            assert!(asked.iter().all(|(p, headers, body)| p == path && headers.contains(key) && body["model"] == "some-model"), "{id}: {asked:?}");
            // Each request is the one before it with the answer as it came and the results.
            let said = &answers(id)[0];
            let said = match id {
                "anthropic" => json!([{ "role": "assistant", "content": said["content"] }]),
                "openai" => said["output"].clone(),
                _ => json!([said["choices"][0]["message"]]),
            };
            let all = [json!([{ "role": "user", "content": "Make a list" }]), said, done(id)];
            let all: Vec<Value> = all.iter().flat_map(|part| part.as_array().unwrap().clone()).collect();
            assert_eq!(asked[1].2[talk], json!(all), "{id}");
            assert_eq!(asked[2].2[talk].as_array().unwrap()[..all.len()], all[..], "{id}");
            // A tool as each of them wants it.
            let tool = &asked[0].2["tools"][0];
            let none = if id == "gemini" { json!({ "type": "object" }) } else { json!({ "type": "object", "properties": {} }) };
            let expected = match id {
                "anthropic" => json!({ "name": "get_diet", "description": "d", "input_schema": none }),
                "openai" => json!({ "type": "function", "name": "get_diet", "description": "d", "parameters": none, "strict": false }),
                _ => json!({ "type": "function", "function": { "name": "get_diet", "description": "d", "parameters": none } }),
            };
            assert_eq!(*tool, expected, "{id}");
            // OpenAI's models without reasoning refuse a request that names it.
            assert_eq!(asked[0].2.get("include"), None, "{id}");
        }
    }

    #[test]
    fn a_refusal_says_whose_it_is_and_what_to_do() {
        // Written after the answer came: another test may switch the language in between.
        let refused = || tr!("meals_service_doesnt_accept_this_api_key", service = "Fake");
        let silent = |status: u16| tr!("meals_service_didnt_answer", service = "Fake", error = status);
        let cases: [(u16, &str, &str, &dyn Fn() -> String); 11] = [
            (401, "", r#"{ "error": { "message": "Incorrect API key provided: made-****-key", "code": "invalid_api_key" } }"#, &refused),
            // Mistral, Gemini and xAI, as they answered to a made-up key.
            (401, "", r#"{"detail":"Invalid API Key"}"#, &refused),
            (400, "", "[{\n  \"error\": { \"code\": 400, \"message\": \"Please pass a valid API key\", \"status\": \"INVALID_ARGUMENT\" }\n}]", &refused),
            (400, "", r#"{"code":"invalid-argument","error":"Incorrect API key provided. You can obtain an API key from https://console.x.ai."}"#, &refused),
            (404, "", r#"{ "error": { "message": "The model does not exist", "code": "model_not_found" } }"#, &|| "Fake: The model does not exist".into()),
            (403, "", r#"{ "error": { "message": "Consumer 'api_key:made-up-key' has been suspended." } }"#, &|| "Fake: Consumer 'api_key:…' has been suspended.".into()),
            // OpenRouter answers 200 when the provider behind it refused.
            (200, "", r#"{ "error": { "code": 402, "message": "Insufficient credits" } }"#, &|| "Fake: Insufficient credits".into()),
            (200, "", r#"{ "choices": [{ "error": { "code": 502, "message": "Provider returned error" } }] }"#, &|| "Fake: Provider returned error".into()),
            (529, "", "", &|| silent(529)),
            // Not an API at all.
            (200, "", "<html>Welcome</html>", &|| silent(200)),
            // The key goes nowhere else: one answer is all this service gives.
            (307, "location: /elsewhere", "", &|| silent(307)),
        ];
        for (status, header, body, text) in cases {
            let (service, asked) = fake("deepseek", vec![(status, header, body.to_owned())]);
            assert_eq!(service.check(&tools()), Err(text()), "{status} {body}");
            assert_eq!(asked.join().unwrap().len(), 1);
        }
        let (service, _asked) = fake("deepseek", vec![ok(answers("deepseek").remove(2))]);
        assert_eq!(service.check(&tools()), Ok(()));
    }

    #[test]
    fn a_busy_service_is_asked_again() {
        let busy = || (429, "retry-after: 0", r#"{ "error": { "message": "Slow down" } }"#.to_owned());
        let word = answers("deepseek").remove(2);
        let (service, asked) = fake("deepseek", vec![busy(), busy(), ok(word)]);
        assert_eq!(service.ask(&[user("Hello")], &[], &|| true).map(|a| a.text), Ok("Saved.".into()));
        assert_eq!(asked.join().unwrap().len(), 3);
        // Five times at most, and never when it wants an hour or the run is over.
        let (service, _asked) = fake("deepseek", (0..6).map(|_| busy()).collect());
        assert_eq!(service.ask(&[user("Hello")], &[], &|| true).err(), Some("Fake: Slow down".into()));
        let (service, _asked) = fake("deepseek", vec![(429, "retry-after: 3600", String::new())]);
        assert!(service.ask(&[user("Hello")], &[], &|| true).is_err());
        let (service, _asked) = fake("deepseek", vec![busy(), ok(answers("deepseek").remove(2))]);
        assert!(service.ask(&[user("Hello")], &[], &|| false).is_err());
        // OpenRouter while other requests hold the money, Groq when the model wrote a call that isn't JSON.
        let held = r#"{ "error": { "code": 402, "message": "Retry after in-flight requests settle" } }"#;
        let no_json = r#"{ "error": { "message": "Failed to call a function", "failed_generation": "{'query'" } }"#;
        for (status, body) in [(402, held), (400, no_json)] {
            let (service, asked) = fake("openrouter", vec![(status, "retry-after: 0", body.to_owned()), ok(answers("openrouter").remove(2))]);
            assert_eq!(service.ask(&[user("Hello")], &[], &|| true).map(|a| a.text), Ok("Saved.".into()));
            assert_eq!(asked.join().unwrap().len(), 2);
        }
    }

    #[test]
    fn an_answer_with_nothing_in_it_doesnt_end_the_run() {
        let blank = |id: &str| match id {
            "anthropic" => json!({ "type": "message", "role": "assistant", "content": [{ "type": "thinking", "thinking": "", "signature": "signed" }, { "type": "text", "text": "\n\n" }], "stop_reason": "end_turn", "usage": { "output_tokens": 2 } }),
            _ => json!({ "choices": [{ "index": 0, "message": { "role": "assistant", "content": "" }, "finish_reason": "insufficient_system_resource" }] }),
        };
        for id in ["anthropic", "deepseek"] {
            // Before the first call, and once more after the results.
            let mut all = answers(id);
            all.insert(1, blank(id));
            all.insert(0, blank(id));
            let (service, asked) = fake(id, all.into_iter().map(ok).collect());
            assert_eq!(service.run("Make a list", &tools(), SAVES, &|_, _| Ok("{}".into()), &|| true), Ok("Saved.".into()), "{id}");
            // It isn't sent back: the word that a list is still missing follows the results.
            let asked = asked.join().unwrap();
            let talk = asked[3].2["messages"].as_array().unwrap();
            assert_eq!(talk.len(), asked[2].2["messages"].as_array().unwrap().len() + 1, "{id}");
            assert!(talk.last().unwrap()["content"].as_str().unwrap().contains("set_shopping_list"), "{id}");
            // Two in a row are the end.
            let (service, _asked) = fake(id, vec![ok(blank(id)), ok(blank(id))]);
            assert!(service.run("Make a list", &tools(), SAVES, &|_, _| Ok("{}".into()), &|| true).is_ok(), "{id}");
        }
    }

    #[test]
    fn the_words_of_a_model_may_come_in_parts() {
        let content = json!([{ "type": "thinking", "thinking": [{ "type": "text", "text": "Hm." }] }, { "type": "text", "text": "Sav" }, { "type": "text", "text": "ed." }]);
        let (service, _asked) = fake(OWN_SERVICE, vec![ok(json!({ "choices": [{ "message": { "role": "assistant", "content": content }, "finish_reason": "stop" }] }))]);
        assert_eq!(service.ask(&[user("Hello")], &[], &|| true).map(|a| a.text), Ok("Saved.".into()));
    }

    #[test]
    fn a_model_that_only_talks_is_told_once_that_nobody_reads_it() {
        let word = answers("anthropic").remove(2);
        let (service, asked) = fake("anthropic", vec![ok(word.clone()), ok(word)]);
        assert_eq!(service.run("Make a list", &tools(), SAVES, &|_, _| Ok(String::new()), &|| true), Ok("Saved.".into()));
        let asked = asked.join().unwrap();
        assert!(asked[1].2["messages"][2]["content"].as_str().unwrap().contains("set_shopping_list"), "{asked:?}");
    }

    #[test]
    fn the_model_uses_only_the_tools_it_was_given_and_only_while_the_run_goes_on() {
        let call = |name: &str, args: &str| Call { id: String::new(), name: name.into(), args: serde_json::from_str(args).ok() };
        let calls = [call("set_settings", "{}"), call("food_search", "{\"query\":"), call("get_diet", "{}")];
        let results = use_tools(&calls, &tools(), SAVES, &|name, _| Ok(name.to_owned()), &|| true);
        assert_eq!(results, [Err("There is no tool set_settings.".into()), Err("The arguments are not valid JSON.".into()), Ok("get_diet".into())]);
        // Of very many calls none begins after the end.
        let (on, many) = (Mutex::new(0..2), Vec::from_iter((0..500).map(|_| call("get_diet", "{}"))));
        assert_eq!(use_tools(&many, &tools(), SAVES, &|_, _| Ok(String::new()), &|| on.lock().unwrap().next().is_some()).len(), 2 * AT_ONCE);

        let on = Mutex::new([true, false].into_iter());
        let (service, _asked) = fake("anthropic", vec![ok(answers("anthropic").remove(1))]);
        let never = |name: &str, _: Value| panic!("{name} after the end");
        assert_eq!(service.run("Make a list", &tools(), SAVES, &never, &|| on.lock().unwrap().next().unwrap_or(false)), Ok(String::new()));
    }

    #[test]
    fn a_list_is_saved_alone_and_in_its_turn() {
        let call = |name: &str, n: u64| Call { id: String::new(), name: name.into(), args: Some(json!(n)) };
        let calls = [call("food_search", 1), call("food_search", 2), call("set_shopping_list", 3), call("set_shopping_list", 4)];
        let begun_and_done = Mutex::new(vec![]);
        let tool = |_: &str, n: Value| {
            begun_and_done.lock().unwrap().push(n.as_u64().unwrap());
            thread::sleep(Duration::from_millis(50));
            begun_and_done.lock().unwrap().push(n.as_u64().unwrap());
            Ok(String::new())
        };
        use_tools(&calls, &tools(), SAVES, &tool, &|| true);
        assert_eq!(begun_and_done.into_inner().unwrap()[4..], [3, 3, 4, 4]);
    }

    #[test]
    fn an_answer_that_was_cut_off_says_so() {
        let mut cut = answers("deepseek").remove(1);
        cut["choices"][0]["finish_reason"] = json!("length");
        let (service, _asked) = fake("deepseek", vec![ok(cut)]);
        let never = |name: &str, _: Value| panic!("{name} without its end");
        assert_eq!(service.run("Make a list", &tools(), SAVES, &never, &|| true), Err(tr("ai_the_answer_got_cut_off_it").to_owned()));
    }

    #[test]
    fn a_service_of_ones_own_needs_a_model_and_an_address_nobody_listens_to() {
        let own = |url: &str, model: &str| {
            let mut ai = Ai { provider: OWN_SERVICE.into(), api_url: url.into(), models: [(OWN_SERVICE.to_owned(), model.to_owned()), ("openai".to_owned(), "gpt".to_owned())].into(), ..Ai::default() };
            ai.normalize();
            Service::new(&ai, "any".into()).map(|s| (s.name, s.url))
        };
        let there = |host: &str, url: &str| Ok((host.to_owned(), url.to_owned()));
        assert_eq!(own("https://api.x.ai/v1/", "grok"), there("api.x.ai", "https://api.x.ai/v1"));
        assert_eq!(own("https://api.groq.com/openai/v1/chat/completions", "llama"), there("api.groq.com", "https://api.groq.com/openai/v1"));
        assert_eq!(own("HTTP://LocalHost:11434/v1", "qwen"), there("localhost", "http://localhost:11434/v1"));
        let unsafe_address = || Err(tr("meals_the_address_starts_with_https").to_owned());
        for url in ["http://api.x.ai/v1", "http://localhost.example.org/v1", "api.x.ai/v1", "localhost:11434/v1", "file:///C:/key", "https://me:secret@api.x.ai/v1", "https://token@api.x.ai/v1"] {
            assert_eq!(own(url, "grok"), unsafe_address(), "{url}");
        }
        for (url, model) in [("", "grok"), ("https://api.x.ai/v1", "")] {
            assert_eq!(own(url, model), Err(tr("ai_write_the_address_and_the_model").to_owned()));
        }
        // What can't be a key isn't sent anywhere.
        let key = |key: &str| Service::new(&Ai::default(), key.into()).map(|s| (s.name, s.model)).ok();
        assert_eq!(key("made-up-key"), Some(("Anthropic".into(), ai::CLAUDE_MODEL.into())));
        assert_eq!((key("two words"), key("ключ")), (None, None));
    }
}
