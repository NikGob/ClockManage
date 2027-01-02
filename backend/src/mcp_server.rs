//! Local MCP endpoint: `POST http://127.0.0.1:<port>/mcp` (Streamable HTTP, JSON responses).
//!
//! Listens on loopback only. Requests carrying a foreign `Origin` or `Host` header are refused,
//! which blocks DNS-rebinding attempts from web pages in a browser.

use std::io::Read;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::Duration;

use clockmanage_core::config::MCP_PORT;
use clockmanage_core::mcp;
use serde::Serialize;
use tiny_http::{Header, Method, Request, Response, Server};

use crate::app::Shared;
use clockmanage_core::tr;

/// Cap concurrent MCP handler threads so slow tool calls (e.g. delivery search) never stall the
/// accept loop, while runaway clients cannot spawn unbounded threads. Claude Code alone sends up
/// to 10 searches at once.
const MAX_CONCURRENT: usize = 16;
const MAX_BODY_BYTES: usize = 1 << 20;

struct SlotGuard(Arc<AtomicUsize>);
impl Drop for SlotGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct McpStatus {
    pub enabled: bool,
    pub port: u16,
    pub running: bool,
    pub url: String,
    pub error: Option<String>,
}

#[derive(Default)]
pub struct McpServer {
    /// The running server, and a count of stops: a thread still waiting for its port gives up
    /// once the count moves on.
    server: Mutex<(u64, Option<Arc<Server>>)>,
    pub status: Mutex<McpStatus>,
}

/// How often a busy port is tried again.
const RETRY: Duration = Duration::from_secs(2);

/// The port a new install keeps: `MCP_PORT`, or the next free one when another program holds it
/// (ClockManage of another Windows account wants the same default). `avoid` is the phone's port,
/// which isn't bound yet at the start.
pub fn free_port(avoid: u16) -> u16 {
    (MCP_PORT..MCP_PORT + 100)
        .filter(|&p| p != avoid)
        .find(|&p| std::net::TcpListener::bind(("127.0.0.1", p)).is_ok())
        .unwrap_or(MCP_PORT)
}

fn header(name: &str, value: &str) -> Header {
    Header::from_bytes(name.as_bytes(), value.as_bytes()).expect("valid header")
}

/// No `null`: a sandboxed iframe or a data: page sends that, so it is any web page.
fn allowed_origin(origin: &str, port: u16) -> bool {
    origin == format!("http://127.0.0.1:{port}") || origin == format!("http://localhost:{port}")
}

impl McpServer {
    pub fn stop(&self) {
        let mut slot = self.server.lock().unwrap();
        slot.0 += 1;
        if let Some(s) = slot.1.take() {
            s.unblock();
        }
        drop(slot);
        self.status.lock().unwrap().running = false;
    }

    /// (Re)start on `port`. The port never moves by itself, or MCP clients would keep knocking
    /// on the old address: while another program (or the copy of the app that is closing) holds
    /// it, the status says so and the port is tried again until it is free.
    pub fn start(&self, shared: Arc<Shared>, enabled: bool, port: u16) {
        self.stop();
        let url = format!("http://127.0.0.1:{port}/mcp");
        *self.status.lock().unwrap() = McpStatus { enabled, port, url, ..Default::default() };
        if !enabled {
            return;
        }
        let run = self.server.lock().unwrap().0;
        thread::Builder::new()
            .name("mcp".into())
            .spawn(move || {
                let Some(server) = shared.mcp.bind(port, run) else { return };
                let inflight = Arc::new(AtomicUsize::new(0));
                for req in server.incoming_requests() {
                    if inflight.fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| (n < MAX_CONCURRENT).then_some(n + 1)).is_err() {
                        let _ = req.respond(Response::from_string("Service unavailable").with_status_code(503));
                        continue;
                    }
                    let guard = SlotGuard(inflight.clone());
                    let s = shared.clone();
                    thread::spawn(move || {
                        let _guard = guard;
                        handle_request(req, &s, port);
                    });
                }
            })
            .expect("spawn mcp thread");
    }

    /// `port` bound, waiting while it is busy. None once a stop came after start number `run`.
    fn bind(&self, port: u16, run: u64) -> Option<Arc<Server>> {
        loop {
            let bound = Server::http(("127.0.0.1", port));
            {
                let mut slot = self.server.lock().unwrap();
                if slot.0 != run {
                    return None;
                }
                let mut st = self.status.lock().unwrap();
                match bound {
                    Ok(s) => {
                        let s = Arc::new(s);
                        slot.1 = Some(s.clone());
                        st.running = true;
                        st.error = None;
                        return Some(s);
                    }
                    Err(e) => st.error = Some(tr!("mcp_port_is_busy", port = port, e = e)),
                }
            }
            thread::sleep(RETRY);
        }
    }
}

fn handle_request(mut req: Request, shared: &Arc<Shared>, port: u16) {
    let origin_ok = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Origin"))
        .map(|h| allowed_origin(h.value.as_str(), port))
        .unwrap_or(true);
    let host_ok = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Host"))
        .map(|h| {
            let v = h.value.as_str();
            v == format!("127.0.0.1:{port}") || v == format!("localhost:{port}")
        })
        .unwrap_or(false);
    if !origin_ok || !host_ok {
        let _ = req.respond(Response::from_string("Forbidden").with_status_code(403));
        return;
    }
    let path = req.url().split('?').next().unwrap_or("").to_string();
    // Every run of the meal agent has an address of its own: /mcp/<id>.
    let run = path.strip_prefix("/mcp/").and_then(|id| id.parse().ok());
    if path != "/mcp" && path != "/" && run.is_none() {
        let _ = req.respond(Response::from_string("Not found").with_status_code(404));
        return;
    }
    if *req.method() != Method::Post {
        let _ = req.respond(
            Response::from_string("Method not allowed").with_status_code(405).with_header(header("Allow", "POST")),
        );
        return;
    }
    // MCP clients always send JSON. A page can only POST text/plain or a form
    // without a preflight, and the preflight (OPTIONS) gets 405 above.
    let json_body = req
        .headers()
        .iter()
        .find(|h| h.field.equiv("Content-Type"))
        .is_some_and(|h| h.value.as_str().to_ascii_lowercase().starts_with("application/json"));
    if !json_body {
        let _ = req.respond(Response::from_string("Unsupported media type").with_status_code(415));
        return;
    }
    if req.body_length().is_some_and(|n| n > MAX_BODY_BYTES) {
        let _ = req.respond(Response::from_string("Payload too large").with_status_code(413));
        return;
    }
    let mut body = String::new();
    if req.as_reader().take(MAX_BODY_BYTES as u64 + 1).read_to_string(&mut body).is_err() {
        let _ = req.respond(Response::from_string("Bad request").with_status_code(400));
        return;
    }
    if body.len() > MAX_BODY_BYTES {
        let _ = req.respond(Response::from_string("Payload too large").with_status_code(413));
        return;
    }
    let host = crate::app::McpBridge(shared.clone(), run);
    match mcp::handle(&body, &host) {
        Some(json) => {
            let _ = req.respond(Response::from_string(json).with_header(header("Content-Type", "application/json")));
        }
        None => {
            let _ = req.respond(Response::empty(202));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_busy_port_is_waited_for_not_replaced() {
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = other.local_addr().unwrap().port();
        let mcp = Arc::new(McpServer::default());
        let run = mcp.server.lock().unwrap().0;
        let waiting = thread::spawn({
            let mcp = mcp.clone();
            move || mcp.bind(port, run).is_some()
        });
        thread::sleep(Duration::from_millis(300));
        assert!(mcp.status.lock().unwrap().error.is_some());
        drop(other);
        assert!(waiting.join().unwrap());
        let st = mcp.status.lock().unwrap().clone();
        assert!(st.running && st.error.is_none());

        // A stop ends the wait: the old port is given up, not taken later.
        let other = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = other.local_addr().unwrap().port();
        mcp.stop();
        let run = mcp.server.lock().unwrap().0;
        let waiting = thread::spawn({
            let mcp = mcp.clone();
            move || mcp.bind(port, run).is_some()
        });
        thread::sleep(Duration::from_millis(300));
        mcp.stop();
        assert!(!waiting.join().unwrap());
        drop(other);
    }

    #[test]
    fn a_new_install_skips_a_held_port() {
        let first = free_port(0);
        let _held = std::net::TcpListener::bind(("127.0.0.1", first)).unwrap();
        let next = free_port(0);
        assert!(next > first);
        assert!(free_port(next) > next);
    }
}
