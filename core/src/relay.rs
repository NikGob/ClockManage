//! The iPhone web app and the PC talk through public services (no account, no server of our own):
//! the PC through ntfy.sh topics, the phone through an address the PC tells it
//! (`backend/src/inbox.rs`), because ntfy.sh takes no messages from web pages of other sites.
//! Every message is AES-256-GCM sealed with a key only the two of them know.
//!
//! Pairing: the PC shows a short code (and a QR with it). Both sides derive a topic and a key
//! from the code; the PC posts the long-term link there, sealed with the code key.

use aes_gcm::aead::{Aead, KeyInit};
use aes_gcm::{Aes256Gcm, Nonce};
use hmac::{Hmac, Mac};
use rand_core::{OsRng, RngCore};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;

use crate::webpush::{b64, unb64};

pub const NTFY: &str = "https://ntfy.sh";
/// ntfy.sh caps a message at 4096 bytes, and a day at 250 messages; a part with its prefix stays below.
const PART: usize = 4000;
const CODE_ABC: &[u8] = b"23456789ABCDEFGHJKLMNPQRSTUVWXYZ";

/// A paired web app: where each side sends to, and the key that seals it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub key: String,
    /// Phone → PC: the address the page posts to, empty until the PC has one. Its push
    /// subscription, picks asked for, diet edits.
    pub up: String,
    /// What the service there needs to go on from where the PC left off.
    pub up_id: String,
    /// PC → phone: an ntfy.sh topic. The day, the picks and the diet.
    pub down: String,
}

fn random(n: usize) -> Vec<u8> {
    let mut v = vec![0u8; n];
    OsRng.fill_bytes(&mut v);
    v
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// An ntfy.sh topic nobody can guess.
pub fn new_topic() -> String {
    format!("cm{}", hex(&random(16)))
}

pub fn new_link() -> Link {
    Link { key: b64(&random(32)), down: new_topic(), ..Link::default() }
}

/// Eight characters without look-alikes (0/O, 1/I), shown as ABCD-EFGH.
pub fn pair_code() -> String {
    let code: String = random(8).iter().map(|b| CODE_ABC[(*b as usize) % CODE_ABC.len()] as char).collect();
    format!("{}-{}", &code[..4], &code[4..])
}

fn normalize(code: &str) -> String {
    code.chars().filter(char::is_ascii_alphanumeric).map(|c| c.to_ascii_uppercase()).collect()
}

pub fn pair_topic(code: &str) -> String {
    let h = Sha256::digest(format!("clockmanage-pair:{}", normalize(code)));
    format!("cm{}", hex(&h[..16]))
}

pub fn pair_key(code: &str) -> Vec<u8> {
    Sha256::digest(format!("clockmanage-key:{}", normalize(code))).to_vec()
}

/// base64url(nonce ‖ ciphertext).
pub fn seal(key: &[u8], plain: &[u8]) -> String {
    let nonce = random(12);
    let ct = Aes256Gcm::new_from_slice(key).expect("32-byte key").encrypt(Nonce::from_slice(&nonce), plain).expect("aes-gcm");
    b64(&[nonce, ct].concat())
}

pub fn open(key: &[u8], sealed: &str) -> Result<Vec<u8>, String> {
    let raw = unb64(sealed)?;
    if raw.len() < 28 || key.len() != 32 {
        return Err("bad message".into());
    }
    Aes256Gcm::new_from_slice(key)
        .map_err(|e| e.to_string())?
        .decrypt(Nonce::from_slice(&raw[..12]), &raw[12..])
        .map_err(|_| "bad message".to_string())
}

/// One sealed message as the bodies to send: `id:i/n:part`.
pub fn parts(sealed: &str) -> Vec<String> {
    let id = hex(&random(4));
    let chunks: Vec<&str> = sealed.as_bytes().chunks(PART).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
    let n = chunks.len();
    chunks.iter().enumerate().map(|(i, c)| format!("{id}:{i}/{n}:{c}")).collect()
}

/// Puts sealed messages together from bodies that come one by one.
#[derive(Default, Serialize, Deserialize)]
pub struct Parts {
    /// Those with parts still missing: (id, its parts).
    open: Vec<(String, Vec<Option<String>>)>,
    /// The ids of the last whole ones.
    done: Vec<String>,
}

impl Parts {
    /// Takes one body: the sealed message, when that was its last missing part. A part that comes
    /// again is left out, and so is anything that isn't a part.
    pub fn add(&mut self, body: &str) -> Option<String> {
        let mut it = body.splitn(3, ':');
        let (id, pos, part) = (it.next()?, it.next()?, it.next()?);
        let (i, n) = pos.split_once('/')?;
        let (i, n) = (i.parse::<usize>().ok()?, n.parse::<usize>().ok()?);
        if i >= n || n > 64 || self.done.iter().any(|d| d == id) {
            return None;
        }
        let at = match self.open.iter().position(|(o, parts)| o == id && parts.len() == n) {
            Some(at) => at,
            None => {
                // A message cut short would wait forever: only the last few do.
                if self.open.len() == 8 {
                    self.open.remove(0);
                }
                self.open.push((id.to_string(), vec![None; n]));
                self.open.len() - 1
            }
        };
        self.open[at].1[i] = Some(part.to_string());
        if self.open[at].1.iter().any(Option::is_none) {
            return None;
        }
        let (id, parts) = self.open.remove(at);
        if self.done.len() == 64 {
            self.done.remove(0);
        }
        self.done.push(id);
        Some(parts.into_iter().flatten().collect())
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

/// Constant-time byte slice equality (tokens, PINs, MACs).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && bool::from(a.ct_eq(b))
}

/// 32-byte AES-256-GCM / HMAC key derived from a paired Android device token.
pub fn lan_key(token: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"clockmanage-lan-v1:");
    h.update(token.as_bytes());
    h.finalize().into()
}

/// 32-byte AES-256-GCM key derived from the 6-digit pairing PIN (protects the token during pairing).
pub fn pair_lan_key(pin: &str) -> [u8; 32] {
    let mut h = Sha256::new();
    h.update(b"clockmanage-pair-lan-v1:");
    h.update(pin.trim().as_bytes());
    h.finalize().into()
}

/// Android pairing v2: the PC's one-off P-256 key for the open PIN. Both sides mix an ECDH
/// secret into the key, so a recording of the pairing can't be opened by trying every PIN.
pub struct PairKey {
    secret: p256::SecretKey,
    /// The public point, uncompressed SEC1, base64url.
    pub public: String,
}

impl PairKey {
    pub fn new() -> Self {
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        let secret = p256::SecretKey::random(&mut OsRng);
        let public = b64(secret.public_key().to_encoded_point(false).as_bytes());
        Self { secret, public }
    }

    /// The AES-256-GCM key of this pairing with the phone's public point `phone` (base64url)
    /// and the PIN typed there. `None` for a point that isn't on the curve.
    pub fn shared(&self, phone: &str, pin: &str) -> Option<[u8; 32]> {
        let peer = p256::PublicKey::from_sec1_bytes(&unb64(phone).ok()?).ok()?;
        let z = p256::ecdh::diffie_hellman(self.secret.to_nonzero_scalar(), peer.as_affine());
        Some(pair_v2_key(z.raw_secret_bytes(), &unb64(&self.public).ok()?, &unb64(phone).ok()?, pin))
    }
}

impl Default for PairKey {
    fn default() -> Self {
        Self::new()
    }
}

/// HKDF-SHA256 of the ECDH secret, salted with both public points (PC's first) and bound to the
/// PIN. The phone derives the same (`LanCrypto.pairV2Key` in `Net.kt`).
pub fn pair_v2_key(z: &[u8], pc_public: &[u8], phone_public: &[u8], pin: &str) -> [u8; 32] {
    let salt = [pc_public, phone_public].concat();
    let info = format!("clockmanage-pair-v2:{}", pin.trim());
    let mut out = [0u8; 32];
    hkdf::Hkdf::<Sha256>::new(Some(&salt), z).expand(info.as_bytes(), &mut out).expect("hkdf length");
    out
}

/// Hex HMAC-SHA256 authenticating a LAN request without sending the raw token over Wi-Fi.
pub fn lan_mac(key: &[u8; 32], method: &str, path: &str, ts_sec: i64, body: &[u8]) -> String {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("hmac key");
    mac.update(method.as_bytes());
    mac.update(b"\n");
    mac.update(path.as_bytes());
    mac.update(b"\n");
    mac.update(ts_sec.to_string().as_bytes());
    mac.update(b"\n");
    mac.update(&Sha256::digest(body));
    hex(&mac.finalize().into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seal_open_round_trip() {
        let key = unb64(&new_link().key).unwrap();
        let s = seal(&key, "диета: без сахара".as_bytes());
        assert_eq!(open(&key, &s).unwrap(), "диета: без сахара".as_bytes());
        assert!(open(&random(32), &s).is_err());
    }

    #[test]
    fn lan_crypto_round_trip_and_mac() {
        let key = lan_key("abcdef0123456789");
        let s = seal(&key, br#"{"action":"emergency","phrase":"secret"}"#);
        assert_eq!(open(&key, &s).unwrap(), br#"{"action":"emergency","phrase":"secret"}"#);
        let m1 = lan_mac(&key, "POST", "/api/action", 1_700_000_000, s.as_bytes());
        let m2 = lan_mac(&key, "POST", "/api/action", 1_700_000_000, s.as_bytes());
        let m3 = lan_mac(&key, "POST", "/api/action", 1_700_000_001, s.as_bytes());
        assert!(ct_eq(m1.as_bytes(), m2.as_bytes()));
        assert!(!ct_eq(m1.as_bytes(), m3.as_bytes()));
        assert_eq!(sha256_hex(b"hello").len(), 64);
    }

    #[test]
    fn pair_v2_both_sides_derive_one_key_bound_to_the_pin() {
        use p256::elliptic_curve::sec1::ToEncodedPoint;
        let pc = PairKey::new();
        // The phone's side, as Net.kt does it: its own key, ECDH with the PC's point.
        let phone = p256::SecretKey::random(&mut OsRng);
        let phone_pub = phone.public_key().to_encoded_point(false);
        let pc_point = p256::PublicKey::from_sec1_bytes(&unb64(&pc.public).unwrap()).unwrap();
        let z = p256::ecdh::diffie_hellman(phone.to_nonzero_scalar(), pc_point.as_affine());
        let on_phone = pair_v2_key(z.raw_secret_bytes(), &unb64(&pc.public).unwrap(), phone_pub.as_bytes(), "123456");
        let phone_b64 = b64(phone_pub.as_bytes());
        assert_eq!(pc.shared(&phone_b64, "123456"), Some(on_phone));
        assert_ne!(pc.shared(&phone_b64, "123457"), Some(on_phone));
        assert_eq!(pc.shared("bm90IGEgcG9pbnQ", "123456"), None);
    }

    #[test]
    fn code_topic_ignores_case_and_dash() {
        let c = pair_code();
        assert_eq!(c.len(), 9);
        assert_eq!(pair_topic(&c), pair_topic(&c.to_lowercase().replace('-', "")));
        assert_eq!(pair_key(&c).len(), 32);
        assert!(pair_topic(&c).starts_with("cm") && pair_topic(&c).len() == 34);
    }

    #[test]
    fn long_message_splits_and_joins() {
        let key = unb64(&new_link().key).unwrap();
        let s = seal(&key, "x".repeat(10_000).as_bytes());
        let p = parts(&s);
        assert_eq!(p.len(), 4);
        // Out of order, with another message, junk and a repeated part in between.
        let mut all = Parts::default();
        let other = parts("short").remove(0);
        for body in [&p[1], "junk", "id:1/1:beyond the end", &p[3], &p[0], &p[1]] {
            assert_eq!(all.add(body), None);
        }
        assert_eq!(all.add(&other).as_deref(), Some("short"));
        assert_eq!(all.add(&p[2]), Some(s));
        // The service repeats what it saw no ack for.
        assert!(p.iter().chain([&other]).all(|body| all.add(body).is_none()));
    }
}
