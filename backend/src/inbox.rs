//! What the iPhone web app sends: ntfy.sh, which carries the other way, takes no messages from web
//! pages of other sites. So the PC has an address of its own at Mozilla's push service, the one
//! behind Firefox's notifications, and listens there as a Firefox does: one WebSocket, no account.
//! A PC that can't reach it gets an address at another public ntfy server. The page posts to
//! whichever it was told; the message comes down the line at once, or waits at the service while
//! the PC is off. Both see only sealed bytes (`clockmanage_core::relay`).

use std::io::{ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clockmanage_core::webpush::unb64;
use rustls::{ClientConfig, ClientConnection, StreamOwned};
use rustls_platform_verifier::ConfigVerifierExt;
use serde_json::{json, Value};
use tungstenite::{Error, Message, WebSocket};

const PUSH: &str = "push.services.mozilla.com";
/// For a PC that can't reach Mozilla's, as in most homes in Russia. Open to anyone, no account;
/// it keeps a message for 12 hours.
const NTFY: &str = "ntfy.adminforge.de";
/// How long to wait for a step of connecting.
const TIMEOUT: Duration = Duration::from_secs(10);
/// A service says something every 5 minutes at least. After a minute of silence it is asked whether
/// the line is alive (the PC may have slept or changed networks); no word for 15 s more: it isn't.
const QUIET: Duration = Duration::from_secs(60);
const DEAD: Duration = Duration::from_secs(75);

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

type Tls = StreamOwned<ClientConnection, TcpStream>;

// shortcut: straight to the service, a proxy set in HTTPS_PROXY (reqwest takes it) isn't used;
// add CONNECT when someone whose only way out is a proxy asks for it.
fn dial(host: &'static str) -> Result<Tls, String> {
    let mut sock = Err(format!("{host}: no address"));
    for addr in (host, 443).to_socket_addrs().map_err(err)? {
        sock = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(err);
        if sock.is_ok() {
            break;
        }
    }
    let sock = sock?;
    sock.set_read_timeout(Some(TIMEOUT)).map_err(err)?;
    sock.set_write_timeout(Some(TIMEOUT)).map_err(err)?;
    // TLS as reqwest has it: ring, and the system's own check of the certificate.
    let _ = rustls::crypto::ring::default_provider().install_default();
    let tls = ClientConfig::with_platform_verifier().map_err(err)?;
    let conn = ClientConnection::new(Arc::new(tls), host.try_into().expect("a host name")).map_err(err)?;
    Ok(StreamOwned::new(conn, sock))
}

/// An open line to the service that keeps this PC's messages.
pub struct Inbox<S = Tls> {
    ws: WebSocket<S>,
    /// Where the page posts to.
    pub address: String,
    /// What the service needs to go on from here: who this PC is (Mozilla's), or the last message
    /// it took (ntfy).
    pub id: String,
    heard: Instant,
}

impl Inbox {
    /// Opens the line to where `address` is (Mozilla's when it is empty), going on from `id`. If
    /// that fails and `other` allows it, the other service is tried, with a new address there.
    pub fn open(address: &str, id: &str, other: bool) -> Result<Self, String> {
        let push = |address, id| Inbox::push(dial(PUSH)?, address, id);
        let ntfy = |topic: &str, id| Inbox::ntfy(dial(NTFY)?, topic, id);
        let topic = address.strip_prefix(&format!("https://{NTFY}/"));
        let opened = match topic {
            Some(topic) => ntfy(topic, id),
            None => push(address, id),
        };
        let inbox = match opened {
            Err(_) if other && topic.is_some() => push("", "")?,
            Err(_) if other => ntfy(&format!("cm{:032x}", rand::random::<u128>()), "")?,
            opened => opened?,
        };
        inbox.ws.get_ref().sock.set_nonblocking(true).map_err(err)?;
        Ok(inbox)
    }
}

impl<S: Read + Write> Inbox<S> {
    fn new(stream: S, url: String, address: String, id: &str) -> Result<Self, String> {
        let (ws, _) = tungstenite::client(url, stream).map_err(err)?;
        Ok(Self { ws, address, id: id.into(), heard: Instant::now() })
    }

    fn ntfy(stream: S, topic: &str, id: &str) -> Result<Self, String> {
        let since = if id.is_empty() { "all" } else { id };
        Self::new(stream, format!("wss://{NTFY}/{topic}/ws?since={since}"), format!("https://{NTFY}/{topic}"), id)
    }

    fn push(stream: S, address: &str, id: &str) -> Result<Self, String> {
        let mut inbox = Self::new(stream, format!("wss://{PUSH}/"), address.into(), id)?;
        inbox.say(json!({ "messageType": "hello", "use_webpush": true, "uaid": id }))?;
        inbox.id = inbox.answer("uaid")?;
        if inbox.id != id {
            let hex = format!("{:032x}", rand::random::<u128>());
            let uuid = [&hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..]].join("-");
            inbox.say(json!({ "messageType": "register", "channelID": uuid }))?;
            inbox.address = inbox.answer("pushEndpoint")?;
        }
        Ok(inbox)
    }

    fn say(&mut self, v: Value) -> Result<(), String> {
        self.ws.send(Message::text(v.to_string())).map_err(err)
    }

    /// The answer to what was just said: its `field`. Nothing else can come before it: messages
    /// wait for the end of the greeting, and a new id has none.
    fn answer(&mut self, field: &str) -> Result<String, String> {
        loop {
            if let Message::Text(t) = self.ws.read().map_err(err)? {
                let v: Value = serde_json::from_str(&t).map_err(err)?;
                return v[field].as_str().filter(|_| v["status"] == 200).map(str::to_string).ok_or_else(|| format!("{} {}", v["messageType"], v["status"]));
            }
        }
    }

    /// Hands over what came since the last look, without waiting for more. An error means that
    /// the line is gone: open another one, with the address and the id of this one.
    pub fn take(&mut self, mut each: impl FnMut(&str)) -> Result<(), String> {
        loop {
            match self.ws.read() {
                Ok(Message::Text(t)) => {
                    let v: Value = serde_json::from_str(&t).map_err(err)?;
                    if let (Some(id), Some(body)) = (v["id"].as_str(), v["message"].as_str()) {
                        each(body);
                        self.id = id.into();
                    } else if v["messageType"] == "notification" {
                        if let Some(body) = v["data"].as_str().and_then(|d| unb64(d).ok()).and_then(|b| String::from_utf8(b).ok()) {
                            each(&body);
                        }
                        // Until then the service holds back the messages it keeps, and repeats
                        // this one on the next line.
                        self.say(json!({ "messageType": "ack", "updates": [{ "channelID": v["channelID"], "version": v["version"], "code": 100 }] }))?;
                    }
                }
                Ok(Message::Close(_)) => return Err("closed".into()),
                Ok(_) => {} // a ping; the answer goes out with the next read
                Err(Error::Io(e)) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => return Err(err(e)),
            }
            self.heard = Instant::now();
        }
        let silent = self.heard.elapsed();
        if silent > DEAD {
            return Err("silent".into());
        }
        if silent > QUIET {
            self.ws.send(Message::Ping(Default::default())).map_err(err)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use clockmanage_core::webpush::b64;
    use std::net::TcpListener;
    use std::thread::JoinHandle;
    use tungstenite::handshake::server::Request;

    type Service = WebSocket<TcpStream>;
    type Opened = Result<Inbox<TcpStream>, String>;

    fn hear(s: &mut Service) -> Value {
        serde_json::from_str(s.read().unwrap().to_text().unwrap()).unwrap()
    }

    fn tell(s: &mut Service, v: Value) {
        s.send(Message::text(v.to_string())).unwrap();
    }

    fn message(s: &mut Service, version: &str, body: &str) {
        tell(s, json!({ "messageType": "notification", "channelID": "c", "version": version, "data": b64(body.as_bytes()), "headers": { "encoding": "aes128gcm" } }));
    }

    /// Opens a line to a service played by `service`, which is told the path asked for.
    fn open(line: impl FnOnce(TcpStream) -> Opened, service: impl FnOnce(&mut Service, &str) + Send + 'static) -> (Opened, JoinHandle<()>) {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let sock = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let nonblocking = sock.try_clone().unwrap();
        let played = std::thread::spawn(move || {
            let mut path = String::new();
            let look = |r: &Request, answer| {
                path = r.uri().to_string();
                Ok(answer)
            };
            let mut s = tungstenite::accept_hdr(listener.accept().unwrap().0, look).unwrap();
            service(&mut s, &path);
        });
        let opened = line(sock);
        nonblocking.set_nonblocking(true).unwrap();
        (opened, played)
    }

    /// The whole life of a line: its address and id in the end, and what it took until the
    /// service hung up.
    fn life(line: impl FnOnce(TcpStream) -> Opened, service: impl FnOnce(&mut Service, &str) + Send + 'static) -> (String, String, Vec<String>) {
        let (opened, played) = open(line, service);
        let mut inbox = opened.unwrap();
        let mut got = Vec::new();
        while inbox.take(|body| got.push(body.to_string())).is_ok() {
            std::thread::sleep(Duration::from_millis(5));
        }
        played.join().unwrap();
        (inbox.address, inbox.id, got)
    }

    #[test]
    fn a_new_pc_gets_an_address_and_acknowledges_what_comes() {
        let (address, id, got) = life(|s| Inbox::push(s, "", ""), |s, _| {
            let hello = hear(s);
            assert_eq!((hello["messageType"].as_str(), hello["uaid"].as_str()), (Some("hello"), Some("")));
            tell(s, json!({ "messageType": "hello", "status": 200, "uaid": "me", "use_webpush": true, "broadcasts": {} }));
            let register = hear(s);
            assert_eq!(register["messageType"], "register");
            // The service takes a lower-case UUID with dashes only.
            let channel = register["channelID"].as_str().unwrap();
            assert_eq!(channel.split('-').map(str::len).collect::<Vec<_>>(), [8, 4, 4, 4, 12]);
            assert_eq!(channel, channel.to_lowercase());
            tell(s, json!({ "messageType": "register", "channelID": channel, "status": 200, "pushEndpoint": "https://push/1" }));
            message(s, "v1", "a:0/1:first");
            s.send(Message::Ping(Default::default())).unwrap();
            message(s, "v2", "b:0/1:второе");
            for version in ["v1", "v2"] {
                let ack = loop {
                    let m = s.read().unwrap();
                    if m.is_text() {
                        break serde_json::from_str::<Value>(m.to_text().unwrap()).unwrap();
                    }
                    assert!(m.is_pong());
                };
                assert_eq!(ack, json!({ "messageType": "ack", "updates": [{ "channelID": "c", "version": version, "code": 100 }] }));
            }
        });
        assert_eq!((address.as_str(), id.as_str()), ("https://push/1", "me"));
        assert_eq!(got, ["a:0/1:first", "b:0/1:второе"]);
    }

    #[test]
    fn a_known_pc_keeps_its_address_and_gets_what_waited() {
        let (address, id, got) = life(|s| Inbox::push(s, "https://push/1", "me"), |s, _| {
            assert_eq!(hear(s)["uaid"], "me");
            tell(s, json!({ "messageType": "hello", "status": 200, "uaid": "me" }));
            message(s, "v3", "c:0/1:waited");
            assert_eq!(hear(s)["updates"][0]["version"], "v3");
        });
        assert_eq!((address.as_str(), id.as_str()), ("https://push/1", "me"));
        assert_eq!(got, ["c:0/1:waited"]);
    }

    #[test]
    fn a_forgotten_pc_gets_another_address() {
        let (address, id, _) = life(|s| Inbox::push(s, "https://push/1", "me"), |s, _| {
            hear(s);
            tell(s, json!({ "messageType": "hello", "status": 200, "uaid": "another" }));
            hear(s);
            tell(s, json!({ "messageType": "register", "status": 200, "pushEndpoint": "https://push/2" }));
        });
        assert_eq!((address.as_str(), id.as_str()), ("https://push/2", "another"));
    }

    #[test]
    fn a_refusal_is_an_error() {
        let (opened, _) = open(|s| Inbox::push(s, "", ""), |s, _| {
            hear(s);
            tell(s, json!({ "messageType": "hello", "status": 503, "uaid": "me" }));
        });
        assert!(opened.is_err_and(|e| e.contains("503")));
    }

    #[test]
    fn ntfy_goes_on_after_the_last_message() {
        let (address, id, got) = life(|s| Inbox::ntfy(s, "cm1", "m1"), |s, path| {
            assert_eq!(path, "/cm1/ws?since=m1");
            tell(s, json!({ "id": "x", "time": 1, "event": "open", "topic": "cm1" }));
            tell(s, json!({ "id": "m2", "time": 2, "event": "message", "topic": "cm1", "message": "a:0/1:first" }));
        });
        assert_eq!((address, id.as_str()), (format!("https://{NTFY}/cm1"), "m2"));
        assert_eq!(got, ["a:0/1:first"]);
        life(|s| Inbox::ntfy(s, "cm1", ""), |_, path| assert_eq!(path, "/cm1/ws?since=all"));
    }

    #[test]
    fn a_quiet_line_is_asked_and_a_silent_one_given_up() {
        let (opened, played) = open(|s| Inbox::ntfy(s, "cm1", ""), |s, _| {
            assert!(s.read().unwrap().is_ping());
            while s.read().is_ok() {} // each read answers the ping before
        });
        let mut inbox = opened.unwrap();
        let now = Instant::now();
        inbox.heard = now - QUIET - Duration::from_secs(1);
        while inbox.heard < now {
            inbox.take(|_| ()).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
        inbox.heard = now - DEAD - Duration::from_secs(1);
        assert!(inbox.take(|_| ()).is_err());
        drop(inbox);
        played.join().unwrap();
    }
}
