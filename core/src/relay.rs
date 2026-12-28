//! The iPhone web app and the PC talk through public ntfy.sh topics (no account, no server of
//! our own): every message is AES-256-GCM sealed with a key only the two of them know.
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

/// A paired web app: two topics and the key that seals what goes through them.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Link {
    pub key: String,
    /// Phone → PC: its push subscription, diet edits.
    pub up: String,
    /// PC → phone: the current diet.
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

pub fn new_link() -> Link {
    Link { key: b64(&random(32)), up: format!("cm{}", hex(&random(16))), down: format!("cm{}", hex(&random(16))) }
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

/// One sealed message as ntfy bodies: `id:i/n:part`.
pub fn parts(sealed: &str) -> Vec<String> {
    let id = hex(&random(4));
    let chunks: Vec<&str> = sealed.as_bytes().chunks(PART).map(|c| std::str::from_utf8(c).unwrap_or_default()).collect();
    let n = chunks.len();
    chunks.iter().enumerate().map(|(i, c)| format!("{id}:{i}/{n}:{c}")).collect()
}

/// Whole sealed messages out of ntfy bodies (in the order they arrived), with the time of
/// their last part; incomplete ones are skipped.
pub fn assemble(bodies: &[(i64, String)]) -> Vec<(i64, String)> {
    let mut groups: Vec<(String, usize, Vec<Option<String>>, i64)> = Vec::new();
    for (time, body) in bodies {
        let mut it = body.splitn(3, ':');
        let (Some(id), Some(pos), Some(part)) = (it.next(), it.next(), it.next()) else { continue };
        let Some((i, n)) = pos.split_once('/').and_then(|(i, n)| Some((i.parse::<usize>().ok()?, n.parse::<usize>().ok()?))) else { continue };
        if n == 0 || i >= n || n > 64 {
            continue;
        }
        let g = match groups.iter().position(|g| g.0 == id && g.1 == n) {
            Some(g) => g,
            None => {
                groups.push((id.to_string(), n, vec![None; n], 0));
                groups.len() - 1
            }
        };
        groups[g].2[i] = Some(part.to_string());
        groups[g].3 = groups[g].3.max(*time);
    }
    let mut done: Vec<(i64, String)> = groups
        .into_iter()
        .filter(|g| g.2.iter().all(Option::is_some))
        .map(|g| (g.3, g.2.into_iter().flatten().collect()))
        .collect();
    done.sort_by_key(|d| d.0);
    done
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
        assert!(p.len() == 4 && p.iter().all(|part| part.len() <= 4096));
        let mut bodies: Vec<(i64, String)> = p.iter().enumerate().map(|(i, b)| (10 + i as i64, b.clone())).collect();
        bodies.insert(1, (5, "junk".into()));
        bodies.swap(2, 3);
        let whole = assemble(&bodies);
        assert_eq!(whole, vec![(13, s.clone())]);
        assert!(assemble(&bodies[..2]).is_empty());
    }
}
