// The iPhone side of ClockManage: pair with the PC through ntfy.sh, show the day (the timer and
// the plan) the PC sends, while Meals is on show the shopping list, ask for a new one, mark its
// products and edit the diet, and while Sport is on show the workout, the coach's words and the
// races; the PC's news come as pushes. Pages under a bottom bar, like the Android app; nothing here
// blocks anything. What it sends goes to the address the PC tells it
// (backend/src/inbox.rs): ntfy.sh takes no messages from web pages of other sites.
// Same sealing as core/src/relay.rs: AES-256-GCM, base64url(nonce ‖ ct).
const NTFY = 'https://ntfy.sh';
const PART = 3000;
const MIN = 60000;
// The PC's language once a day message told it (as on Android), the iPhone's before that.
let lang = load().lang || (/^(ru|uk|be)\b/i.test(navigator.language || '') ? 'ru' : 'en');
let LOCALE = lang === 'en' ? 'en-GB' : 'ru-RU';
let texts = {};

function tr(key, args) {
  let s = texts[key] ?? key;
  for (const [k, v] of Object.entries(args || {})) s = s.split(`{${k}}`).join(String(v));
  return s;
}

const esc = (s) => String(s ?? '').replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
const app = document.getElementById('app');
const nav = document.getElementById('nav');

// Material icons (Apache-2.0), the same family as the desktop app.
const ICON = {
  restaurant: 'M11 9H9V2H7v7H5V2H3v7c0 2.12 1.66 3.84 3.75 3.97V22h2.5v-9.03C11.34 12.84 13 11.12 13 9V2h-2v7zm5-3v8h2.5v8H21V2c-2.76 0-5 2.24-5 4z',
  cart: 'M7 18c-1.1 0-1.99.9-1.99 2S5.9 22 7 22s2-.9 2-2-.9-2-2-2zM1 2v2h2l3.6 7.59-1.35 2.45c-.16.28-.25.61-.25.96 0 1.1.9 2 2 2h12v-2H7.42c-.14 0-.25-.11-.25-.25l.03-.12.9-1.63h7.45c.75 0 1.41-.41 1.75-1.03l3.58-6.49A1.003 1.003 0 0020 4H5.21l-.94-2H1zm16 16c-1.1 0-1.99.9-1.99 2s.89 2 1.99 2 2-.9 2-2-.9-2-2-2z',
  coffee: 'M20 3H4v10c0 2.21 1.79 4 4 4h6c2.21 0 4-1.79 4-4v-3h2c1.11 0 2-.9 2-2V5c0-1.11-.89-2-2-2zm0 5h-2V5h2v3zM4 19h16v2H4z',
  leaf: 'M6.05 8.05c-2.73 2.73-2.73 7.15-.02 9.88 1.47-3.4 4.09-6.24 7.36-7.93-2.77 2.34-4.71 5.61-5.39 9.32 2.6 1.23 5.8.78 7.95-1.37C19.43 14.47 20 4 20 4S9.53 4.57 6.05 8.05z',
  open: 'M19 19H5V5h7V3H5c-1.11 0-2 .9-2 2v14c0 1.1.89 2 2 2h14c1.1 0 2-.9 2-2v-7h-2v7zM14 3v2h3.59l-9.83 9.83 1.41 1.41L19 6.41V10h2V3h-7z',
  chev: 'M10 6L8.59 7.41 13.17 12l-4.58 4.59L10 18l6-6z',
  more: 'M6 10c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm12 0c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2zm-6 0c-1.1 0-2 .9-2 2s.9 2 2 2 2-.9 2-2-.9-2-2-2z',
  home: 'M10 20v-6h4v6h5v-8h3L12 3 2 12h3v8z',
  pushpin: 'M16 9V4h1c.55 0 1-.45 1-1s-.45-1-1-1H7c-.55 0-1 .45-1 1s.45 1 1 1h1v5c0 1.66-1.34 3-3 3v2h5.97v7l1 1 1-1v-7H19v-2c-1.66 0-3-1.34-3-3z',
  block: 'M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zM4 12c0-4.42 3.58-8 8-8 1.85 0 3.55.63 4.9 1.69L5.69 16.9C4.63 15.55 4 13.85 4 12zm8 8c-1.85 0-3.55-.63-4.9-1.69L18.31 7.1C19.37 8.45 20 10.15 20 12c0 4.42-3.58 8-8 8z',
  search: 'M15.5 14h-.79l-.28-.27C15.41 12.59 16 11.11 16 9.5 16 5.91 13.09 3 9.5 3S3 5.91 3 9.5 5.91 16 9.5 16c1.61 0 3.09-.59 4.23-1.57l.27.28v.79l5 4.99L20.49 19l-4.99-5zm-6 0C7.01 14 5 11.99 5 9.5S7.01 5 9.5 5 14 7.01 14 9.5 11.99 14 9.5 14z',
  warning: 'M1 21h22L12 2 1 21zm12-3h-2v-2h2v2zm0-4h-2v-4h2v4z',
  timer: 'M15 1H9v2h6V1zm-4 13h2V8h-2v6zm8.03-6.61l1.42-1.42c-.43-.51-.9-.99-1.41-1.41l-1.42 1.42C16.07 4.74 14.12 4 12 4c-4.97 0-9 4.03-9 9s4.02 9 9 9 9-4.03 9-9c0-2.12-.74-4.07-1.97-5.61zM12 20c-3.87 0-7-3.13-7-7s3.13-7 7-7 7 3.13 7 7-3.13 7-7 7z',
  list: 'M3 13h2v-2H3v2zm0 4h2v-2H3v2zm0-8h2V7H3v2zm4 4h14v-2H7v2zm0 4h14v-2H7v2zM7 7v2h14V7H7z',
  settings: 'M19.14 12.94c.04-.3.06-.61.06-.94 0-.32-.02-.64-.07-.94l2.03-1.58a.49.49 0 00.12-.61l-1.92-3.32a.488.488 0 00-.59-.22l-2.39.96c-.5-.38-1.03-.7-1.62-.94l-.36-2.54a.484.484 0 00-.48-.41h-3.84c-.24 0-.43.17-.47.41l-.36 2.54c-.59.24-1.13.57-1.62.94l-2.39-.96c-.22-.08-.47 0-.59.22L2.74 8.87c-.12.21-.08.47.12.61l2.03 1.58c-.05.3-.09.63-.09.94s.02.64.07.94l-2.03 1.58a.49.49 0 00-.12.61l1.92 3.32c.12.22.37.29.59.22l2.39-.96c.5.38 1.03.7 1.62.94l.36 2.54c.05.24.24.41.48.41h3.84c.24 0 .44-.17.47-.41l.36-2.54c.59-.24 1.13-.56 1.62-.94l2.39.96c.22.08.47 0 .59-.22l1.92-3.32c.12-.22.07-.47-.12-.61l-2.01-1.58zM12 15.6c-1.98 0-3.6-1.62-3.6-3.6s1.62-3.6 3.6-3.6 3.6 1.62 3.6 3.6-1.62 3.6-3.6 3.6z',
  check: 'M9 16.17L4.83 12l-1.42 1.41L9 19 21 7l-1.41-1.41z',
  bell: 'M12 22c1.1 0 2-.9 2-2h-4c0 1.1.89 2 2 2zm6-6v-5c0-3.07-1.64-5.64-4.5-6.32V4c0-.83-.67-1.5-1.5-1.5s-1.5.67-1.5 1.5v.68C7.63 5.36 6 7.92 6 11v5l-2 2v1h16v-1l-2-2z',
  computer: 'M20 18c1.1 0 1.99-.9 1.99-2L22 6c0-1.1-.9-2-2-2H4c-1.1 0-2 .9-2 2v10c0 1.1.9 2 2 2H0v2h24v-2h-4zM4 6h16v10H4V6z',
  refresh: 'M17.65 6.35C16.2 4.9 14.21 4 12 4c-4.42 0-7.99 3.58-7.99 8s3.57 8 7.99 8c3.73 0 6.84-2.55 7.73-6h-2.08c-.82 2.33-3.04 4-5.65 4-3.31 0-6-2.69-6-6s2.69-6 6-6c1.66 0 3.14.69 4.22 1.78L13 11h7V4l-2.35 2.35z',
  fitness: 'M20.57 14.86L22 13.43 20.57 12 17 15.57 8.43 7 12 3.43 10.57 2 9.14 3.43 7.71 2 5.57 4.14 4.14 2.71 2.71 4.14l1.43 1.43L2 7.71l1.43 1.43L2 10.57 3.43 12 7 8.43 15.57 17 12 20.57 13.43 22l1.43-1.43L16.29 22l2.14-2.14 1.43 1.43 1.43-1.43-1.43-1.43L22 16.29z',
  run: 'M13.49 5.48c1.1 0 2-.9 2-2s-.9-2-2-2-2 .9-2 2 .9 2 2 2zm-3.6 13.9l1-4.4 2.1 2v6h2v-7.5l-2.1-2 .6-3c1.3 1.5 3.3 2.5 5.5 2.5v-2c-1.9 0-3.5-1-4.3-2.4l-1-1.6c-.4-.6-1-1-1.7-1-.3 0-.5.1-.8.1l-5.2 2.2v4.7h2v-3.4l1.8-.7-1.6 8.1-4.9-1-.4 2 7 1.4z',
  close: 'M19 6.41L17.59 5 12 10.59 6.41 5 5 6.41 10.59 12 5 17.59 6.41 19 12 13.41 17.59 19 19 17.59 13.41 12z',
  pin: 'M12 2C8.13 2 5 5.13 5 9c0 5.25 7 13 7 13s7-7.75 7-13c0-3.87-3.13-7-7-7zm0 9.5c-1.38 0-2.5-1.12-2.5-2.5s1.12-2.5 2.5-2.5 2.5 1.12 2.5 2.5-1.12 2.5-2.5 2.5z',
  spark: 'M19 9l1.25-2.75L23 5l-2.75-1.25L19 1l-1.25 2.75L15 5l2.75 1.25L19 9zm-7.5.5L9 4 6.5 9.5 1 12l5.5 2.5L9 20l2.5-5.5L17 12l-5.5-2.5zM19 15l-1.25 2.75L15 19l2.75 1.25L19 23l1.25-2.75L23 19l-2.75-1.25L19 15z',
  arrow: 'M12 4l-1.41 1.41L16.17 11H4v2h12.17l-5.58 5.59L12 20l8-8z',
  copy: 'M16 1H4c-1.1 0-2 .9-2 2v14h2V3h12V1zm3 4H8c-1.1 0-2 .9-2 2v14c0 1.1.9 2 2 2h11c1.1 0 2-.9 2-2V7c0-1.1-.9-2-2-2zm0 16H8V7h11v14z',
};
const icon = (name, cls = '') => `<svg viewBox="0 0 24 24" class="${cls}" aria-hidden="true"><path d="${ICON[name]}"/></svg>`;

function toast(text) {
  const el = document.getElementById('toast');
  el.textContent = text;
  el.style.display = 'block';
  clearTimeout(toast.t);
  toast.t = setTimeout(() => { el.style.display = 'none'; }, 4000);
}

// ---- storage ----
function load() {
  try { return JSON.parse(localStorage.getItem('cm') || '{}'); } catch { return {}; }
}
function store(patch) {
  const next = { ...load(), ...patch };
  try { localStorage.setItem('cm', JSON.stringify(next)); } catch { /* private mode */ }
  return next;
}

async function setLang(l) {
  const next = l === 'ru' ? 'ru' : 'en';
  try { texts = await (await fetch(`locales/${next}.json`)).json(); } catch { /* keys stay visible */ }
  // Only now: pages built for `lang` while its texts are on the way would keep the old ones.
  lang = next;
  LOCALE = lang === 'en' ? 'en-GB' : 'ru-RU';
  document.documentElement.lang = lang;
}

// ---- crypto ----
const b64 = (bytes) => btoa(String.fromCharCode(...new Uint8Array(bytes))).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
function unb64(s) {
  const t = s.replace(/-/g, '+').replace(/_/g, '/');
  return Uint8Array.from(atob(t + '='.repeat((4 - (t.length % 4)) % 4)), (c) => c.charCodeAt(0));
}
const hex = (bytes) => [...new Uint8Array(bytes)].map((b) => b.toString(16).padStart(2, '0')).join('');
const sha256 = (text) => crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
const normalize = (code) => code.replace(/[^0-9a-z]/gi, '').toUpperCase();
const pairTopic = async (code) => `cm${hex(await sha256(`clockmanage-pair:${normalize(code)}`)).slice(0, 32)}`;
const pairKey = async (code) => sha256(`clockmanage-key:${normalize(code)}`);
const aes = (raw) => crypto.subtle.importKey('raw', raw, 'AES-GCM', false, ['encrypt', 'decrypt']);

async function seal(raw, obj) {
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = await crypto.subtle.encrypt({ name: 'AES-GCM', iv }, await aes(raw), new TextEncoder().encode(JSON.stringify(obj)));
  const out = new Uint8Array(12 + ct.byteLength);
  out.set(iv);
  out.set(new Uint8Array(ct), 12);
  return b64(out);
}

async function open(raw, sealed) {
  const b = unb64(sealed);
  const plain = await crypto.subtle.decrypt({ name: 'AES-GCM', iv: b.slice(0, 12) }, await aes(raw), b.slice(12));
  return JSON.parse(new TextDecoder().decode(plain));
}

// ---- to the PC ----
/** Seals a message and sends it to the PC's address; it waits there while the PC is off. `at` is
 *  when it was written (now, unless `msg` says): of a kind the PC takes nothing older than it has.
 *  When it was sent (s): a phone's clock is as good as the relay's, see `pcNow`. */
async function send(msg) {
  const { link } = load();
  // No address yet, or (404, 410) one the service has dropped: the PC's next day brings a new one.
  const gone = () => new Error(tr('pwa_clockmanage_on_the_pc_has'));
  if (!link.up.startsWith('https:')) throw gone();
  const timed = { at: pcNow(), ...msg };
  const sealed = await seal(unb64(link.key), timed);
  // Mozilla's service takes only bodies that say they are Web Push (what is inside it neither checks
  // nor can read), an ntfy server may refuse just those.
  const headers = link.up.includes('.mozilla.com/') ? { TTL: '604800', 'Content-Encoding': 'aes128gcm' } : {};
  const id = hex(crypto.getRandomValues(new Uint8Array(4)));
  const n = Math.ceil(sealed.length / PART);
  for (let i = 0; i < n; i++) {
    const res = await fetch(link.up, { method: 'POST', headers, body: `${id}:${i}/${n}:${sealed.slice(i * PART, (i + 1) * PART)}` });
    if (res.status === 404 || res.status === 410) throw gone();
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
  }
  // The PC moved meanwhile and may have missed it there.
  const { link: now } = load();
  if (now?.key === link.key && now.up !== link.up) await send(timed);
  return Date.now() / 1000;
}

// ---- ntfy ----
/** Adds one ntfy message (a part `id:i/n:body`) to `groups`; the whole sealed text once every part is in. */
function addPart(groups, m) {
  if (m?.event !== 'message') return null;
  const [id, pos, ...rest] = m.message.split(':');
  const [i, n] = (pos || '').split('/').map(Number);
  if (!rest.length || !(n > 0) || !(i < n)) return null;
  const k = `${id}/${n}`;
  const g = groups.get(k) || { parts: [], time: 0, n };
  g.parts[i] = rest.join(':');
  g.time = Math.max(g.time, m.time);
  groups.set(k, g);
  if (g.parts.filter((p) => p !== undefined).length < n) return null;
  groups.delete(k);
  return { time: g.time, sealed: g.parts.join('') };
}

/** Whole sealed messages of a topic, oldest first: [{ time, sealed }]. */
async function poll(topic) {
  const res = await fetch(`${NTFY}/${topic}/json?poll=1&since=12h`);
  const groups = new Map();
  const out = [];
  for (const l of (await res.text()).split('\n').filter(Boolean)) {
    let m = null;
    try { m = JSON.parse(l); } catch { /* a broken line */ }
    const whole = addPart(groups, m);
    if (whole) out.push(whole);
  }
  return out.sort((a, b) => a.time - b.time);
}

// ---- the day the PC sent ----
// Every time in it is the PC's clock, projected forward ("nobody presses anything"): the page
// walks the timeline by itself, as the Android app does offline.

/** The PC's clock now. Phones and PCs set their clocks from the net: a small gap is noise of
 *  ntfy's whole seconds and is left out. */
function pcNow() {
  const off = load().day?.offset || 0;
  return Date.now() + (Math.abs(off) < 5000 ? 0 : off);
}

const entryAt = (day, now) => day.timeline.find((e) => e.until == null || now < e.until) || day.timeline[day.timeline.length - 1] || null;
const segEnd = (e) => e.from + e.dur_ms;
function remaining(e, now) {
  if (e.paused) return Math.max(0, e.dur_ms - e.elapsed_ms);
  if (e.until != null) return Math.max(0, e.until - now);
  return e.kind === 'segment' ? segEnd(e) - now : 0;
}
function elapsed(e, now) {
  if (e.paused) return e.elapsed_ms;
  if (e.until != null) return Math.min(e.dur_ms, Math.max(0, now - e.from));
  return Math.max(0, now - e.from);
}
/** Work of block `i` at `now`: the running block grows while its part runs. */
function work(e, i, now) {
  const base = e?.blocks_work_ms?.[i] || 0;
  return e && e.kind === 'work' && e.block === i ? base + elapsed(e, now) : base;
}
const isBreak = (b) => b.kind === 'break';

function mmss(ms) {
  const s = Math.ceil(Math.max(0, ms) / 1000);
  const p = (n) => String(n).padStart(2, '0');
  return s >= 3600 ? `${Math.floor(s / 3600)}:${p(Math.floor(s / 60) % 60)}:${p(s % 60)}` : `${p(Math.floor(s / 60))}:${p(s % 60)}`;
}
function dur(ms) {
  const m = Math.floor((Math.max(0, ms) + 30000) / MIN);
  const h = Math.floor(m / 60);
  const r = m % 60;
  return h === 0 ? tr('ui_min', { r }) : r === 0 ? tr('app_h', { h }) : tr('ui_h_min', { h, r });
}
function hours(min) {
  if (min % 60 === 0) return tr('android_h', { v: min / 60 });
  if (min < 60) return tr('ui_minutes_label', { min });
  return tr('android_h_min', { v: Math.floor(min / 60), v2: min % 60 });
}
const clockAt = (ts) => new Date(ts).toLocaleTimeString(LOCALE, { hour: '2-digit', minute: '2-digit' });

// ---- the PC's colours ----
const ROLES = {
  surface: '--surface', 'on-surface': '--on-surface', 'on-surface-variant': '--muted', 'surface-container': '--card', 'surface-container-high': '--card-high',
  'surface-container-highest': '--card-highest', primary: '--primary', 'on-primary': '--on-primary', 'primary-container': '--container',
  'on-primary-container': '--on-container', 'secondary-container': '--secondary', 'on-secondary-container': '--on-secondary',
  'tertiary-container': '--tertiary', 'on-tertiary-container': '--on-tertiary', error: '--error', outline: '--outline', 'outline-variant': '--outline-variant',
};
const COLOR = /^(#[0-9a-f]{3,8}|rgba?\([\d.,\s%]+\))$/i;

/** The PC's scheme, as the Android app takes it: light, dark, or both following the iPhone. */
function applyTheme(theme) {
  let el = document.getElementById('pc-theme');
  if (!theme?.light || !theme?.dark) { el?.remove(); return; }
  const vars = (roles) => Object.entries(ROLES).filter(([r]) => COLOR.test(String(roles[r] || '').trim())).map(([r, v]) => `${v}: ${roles[r].trim()};`).join(' ');
  const css = theme.mode === 'dark' ? `:root { ${vars(theme.dark)} color-scheme: dark; }`
    : theme.mode === 'light' ? `:root { ${vars(theme.light)} color-scheme: light; }`
      : `:root { ${vars(theme.light)} } @media (prefers-color-scheme: dark) { :root { ${vars(theme.dark)} } }`;
  if (!el) {
    el = document.createElement('style');
    el.id = 'pc-theme';
    document.head.append(el);
  }
  if (el.textContent !== css) el.textContent = css;
}

// ---- the ring ----

/** The timer in a wavy ring, like the Android app's Dial: the part done waves while it runs. */
class Dial {
  constructor(el) {
    this.el = el;
    this.canvas = el.querySelector('canvas');
    this.ctx = this.canvas.getContext('2d');
    this.target = -1;
    this.shown = 0;
    this.amp = 0;
    this.targetAmp = 0;
    this.phase = 0;
    this.last = 0;
    this.arc = '#000';
    this.track = '#000';
    this.calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  }

  progress(fraction, running) {
    this.target = fraction;
    this.targetAmp = running && fraction >= 0 ? 1 : 0;
  }

  /** The arc's colour and the track's (drawn faint). */
  colors(arc, track) {
    this.arc = arc;
    this.track = track;
  }

  draw(t) {
    const dt = this.last ? Math.min(64, t - this.last) : 16;
    this.last = t;
    const k = this.calm ? 1 : 1 - 0.001 ** (dt / 600);
    const goal = Math.min(1, Math.max(0, this.target));
    this.shown += (goal - this.shown) * (Math.abs(goal - this.shown) > 0.5 ? 1 : k);
    this.amp += ((this.calm ? 0 : this.targetAmp) - this.amp) * k;
    if (!this.calm) this.phase += dt * 0.0022;

    const css = this.canvas.clientWidth;
    if (!css) return;
    const ratio = window.devicePixelRatio || 1;
    if (this.canvas.width !== Math.round(css * ratio)) {
      this.canvas.width = Math.round(css * ratio);
      this.canvas.height = Math.round(css * ratio);
    }
    const c = this.ctx;
    const size = this.canvas.width;
    const cx = size / 2;
    const stroke = size * 0.035;
    const r = size / 2 - stroke;
    c.clearRect(0, 0, size, size);
    c.lineWidth = stroke;
    c.lineCap = 'round';
    c.lineJoin = 'round';

    // The track: flat, after the part done, with a gap on both sides.
    const p = this.target < 0 ? 0 : this.shown;
    const gap = p > 0.001 && p < 0.999 ? 0.09 : 0;
    const a0 = p * 2 * Math.PI + gap;
    const a1 = 2 * Math.PI - gap;
    if (a1 - a0 > 0.01) {
      c.strokeStyle = this.track;
      c.globalAlpha = 0.14;
      c.beginPath();
      c.arc(cx, cx, r, a0 - Math.PI / 2, a1 - Math.PI / 2);
      c.stroke();
      c.globalAlpha = 1;
    }
    // The part done: a wave tapered at both ends, so the round caps stay on the track.
    if (p > 0.001) {
      const end = p * 2 * Math.PI;
      const steps = Math.max(8, Math.ceil(end / (Math.PI / 90)));
      const waveH = (r * 1.9 / 88) * this.amp;
      c.strokeStyle = this.arc;
      c.beginPath();
      for (let i = 0; i <= steps; i++) {
        const a = (i / steps) * end;
        const taper = Math.min(1, a / 0.35, (end - a) / 0.35);
        const rr = r + waveH * taper * Math.sin(a * 22 - this.phase * 6);
        const x = cx + rr * Math.sin(a);
        const y = cx - rr * Math.cos(a);
        if (i === 0) c.moveTo(x, y); else c.lineTo(x, y);
      }
      c.stroke();
    }
  }
}

// ---- the coach's face ----
// The same one as on the PC (desktop/src/screens/sport/face.rs): a shape that turns slowly, with eyes
// and a mouth. While the coach works the shape keeps changing and the eyes look up.

/** The Material shapes of `kit/shapes`: how many equal parts, and the distance of the outline from
 *  the middle along half a part, from its tip. The side is 1. */
const SHAPES = {
  sunny: [8, [0.494, 0.488, 0.47, 0.452, 0.437, 0.424, 0.419]],
  flower: [8, [0.5, 0.492, 0.469, 0.44, 0.404, 0.368, 0.34]],
  cookie9: [9, [0.487, 0.485, 0.479, 0.47, 0.457, 0.447, 0.444]],
  cookie6: [6, [0.477, 0.476, 0.47, 0.461, 0.449, 0.436, 0.431]],
  cookie4: [4, [0.5, 0.494, 0.478, 0.449, 0.408, 0.375, 0.366]],
  clover: [8, [0.485, 0.484, 0.479, 0.471, 0.46, 0.446, 0.429]],
  circle: [1, [0.5, 0.5]],
};
const WORK = ['cookie9', 'flower', 'cookie6', 'sunny', 'clover'];
const FACES = {
  proud: ['sunny', '--primary', '--on-primary'], happy: ['flower', '--primary', '--on-primary'], calm: ['cookie9', '--container', '--on-container'],
  worried: ['cookie4', '--tertiary', '--on-tertiary'], sleepy: ['circle', '--card-highest', '--muted'], thinking: [null, '--primary', '--on-primary'],
};

/** How far the outline of `shape` is from the middle at `turn` (1: once around), smooth between the
 *  distances above. */
function outline(shape, turn) {
  const [parts, r] = SHAPES[shape];
  const last = r.length - 1;
  const part = (turn * parts) % 1;
  const x = Math.min(part, 1 - part) * 2 * last;
  const i = Math.min(Math.floor(x), last - 1);
  const f = x - i;
  const [a, b, c, d] = [i - 1, i, i + 1, i + 2].map((k) => r[k > last ? 2 * last - k : Math.abs(k)]);
  return b + 0.5 * f * (c - a + f * (2 * a - 5 * b + 4 * c - d + f * (3 * (b - c) + d - a)));
}

class Face {
  constructor() {
    this.canvas = document.createElement('canvas');
    this.canvas.setAttribute('role', 'img');
    this.calm = matchMedia('(prefers-reduced-motion: reduce)').matches;
  }

  /** Puts the face into the page with this mood, or `thinking`. */
  show(box, mood) {
    this.mood = mood;
    this.canvas.setAttribute('aria-label', tr('coach_ai_coach'));
    if (this.canvas.parentNode !== box) box.append(this.canvas);
    const css = getComputedStyle(box);
    [this.bg, this.fg] = FACES[mood].slice(1).map((role) => css.getPropertyValue(role).trim());
  }

  draw(t) {
    const size = Math.round(this.canvas.clientWidth * (window.devicePixelRatio || 1));
    if (!size) return;
    if (this.canvas.width !== size) this.canvas.width = this.canvas.height = size;
    const { mood, calm } = this;
    const want = FACES[mood][0] || WORK[calm ? 0 : Math.floor(t / 1400) % WORK.length];
    if (want !== this.to) [this.from, this.to, this.since] = [this.to || want, want, t];
    const k = calm ? 1 : 1 - (1 - Math.min(1, (t - this.since) / 500)) ** 3;
    const c = this.canvas.getContext('2d');
    c.setTransform(size, 0, 0, size, size / 2, size / 2); // the side is 1, the middle 0
    c.clearRect(-0.5, -0.5, 1, 1);
    c.fillStyle = this.bg;
    c.beginPath();
    for (let i = 0; i < 360; i++) {
      const r = outline(this.from, i / 360) * (1 - k) + outline(this.to, i / 360) * k;
      const a = (i / 180) * Math.PI + (calm || mood === 'sleepy' ? 0 : t * 0.00012);
      c.lineTo(r * Math.cos(a), r * Math.sin(a));
    }
    c.fill();

    c.fillStyle = this.fg;
    c.strokeStyle = this.fg;
    c.lineCap = 'round';
    const line = (x0, y0, x1, y1, width = 0.035) => { c.lineWidth = width; c.beginPath(); c.moveTo(x0, y0); c.lineTo(x1, y1); c.stroke(); };
    const arc = (x, y, rx, ry, from, to) => { c.lineWidth = 0.035; c.beginPath(); c.ellipse(x, y, rx, ry, 0, from * Math.PI, to * Math.PI); };
    const beat = (t / 1000) % 9;
    const shut = !calm && [2.1, 2.4, 6.3].some((from) => beat >= from && beat < from + 0.16);
    const [gx, gy] = mood === 'thinking' ? [calm ? 0 : Math.sin(t * 0.0013) * 0.03, -0.035] : [0, 0];
    for (const side of [-0.13, 0.13]) {
      const [x, y] = [side + gx, gy - 0.05];
      if (mood === 'proud') { arc(side, -0.025, 0.055, 0.055, 1, 2); c.stroke(); }
      else if (mood === 'sleepy') { arc(side, -0.05, 0.055, 0.035, 0, 1); c.stroke(); }
      else if (shut) line(x - 0.035, y, x + 0.035, y, 0.014);
      else line(x, y - 0.015, x, y + 0.015, 0.085);
    }
    if (mood === 'proud') { arc(0, 0.09, 0.13, 0.125, 0, 1); c.fill(); }
    else if (mood === 'sleepy') { arc(0, 0.13, 0.03, 0.03, 0, 2); c.fill(); }
    else if (mood === 'thinking') line(-0.05, 0.14, 0.06, 0.125);
    else {
      if (mood === 'worried') { line(-0.2, -0.15, -0.1, -0.185); line(0.2, -0.15, 0.1, -0.185); }
      arc(...{ happy: [0, 0.07, 0.13, 0.1, 0.12, 0.88], calm: [0, 0.09, 0.1, 0.045, 0.1, 0.9], worried: [0, 0.18, 0.085, 0.05, 1.1, 1.9] }[mood]);
      c.stroke();
    }
  }
}

// ---- pages ----
const standalone = () => navigator.standalone === true || matchMedia('(display-mode: standalone)').matches;
const presets = () => [
  ['brain', tr('meals_max_for_the_brain'), tr('meals_goal_a_clear_steady_mind')],
  ['protein', tr('meals_brain_protein'), tr('meals_goal_plenty_of_protein_for')],
  ['light', tr('meals_brain_light'), tr('meals_goal_lose_weight_slowly_while')],
];

/** The pages under the bar: Meals and Sport only while they are on on the PC. A PC that sends no day (older
 *  than the pages) paired the iPhone from Meals, so it has Meals on. */
function tabs(s) {
  const meals = s.day ? s.day.meals === true : true;
  return [
    ['today', 'timer', tr('main_today')],
    ['plan', 'list', tr('main_plan')],
    ...(meals ? [['meals', 'restaurant', tr('main_meals')]] : []),
    ...(s.day?.sport ? [['sport', 'fitness', tr('main_sport')]] : []),
    ['settings', 'settings', tr('main_settings')],
  ];
}

let shell = null; // { ids, pages: { id: element }, dial, track }
let tab = load().tab || 'today';
let picksNow = null; // the shopping list as the PC sent it, in a message still named `picks`; `since`: when, `marks`: those sent after it

/** Builds the bar and the pages (again when the tabs or the language change). */
function build(s) {
  const list = tabs(s);
  const ids = list.map(([id]) => id);
  if (!ids.includes(tab)) tab = 'today';
  app.innerHTML = `<div id="pages">${ids.map((id) => `<section class="page" data-page="${id}"></section>`).join('')}</div>`;
  nav.innerHTML = list.map(([id, ic, label]) => `<button data-tab="${id}" aria-label="${esc(label)}"><span class="pill">${icon(ic)}</span><span>${esc(label)}</span></button>`).join('');
  nav.hidden = false;
  const pages = Object.fromEntries(ids.map((id) => [id, app.querySelector(`[data-page="${id}"]`)]));
  pages.today.innerHTML = `<h1>${tr('main_today')}</h1><div class="status" id="status"><i></i><span></span></div>
    <div class="hero" id="hero"><div class="dial" id="dial"><canvas></canvas><div class="face"><div class="state"></div><div class="time"></div></div></div>
      <div class="title"></div><div class="sub"></div></div>`;
  if (pages.meals) {
    pages.meals.innerHTML = `<h1>${tr('main_meals')}</h1><div class="list"></div><div class="diet"></div>`;
    pages.meals.querySelector('.list').onclick = pressed;
  }
  shell = { ids, key: `${ids.join()}|${lang}`, pages, dial: new Dial(pages.today.querySelector('#dial')), track: app.querySelector('#pages'), shownKind: null, planKey: '' };
  nav.querySelectorAll('[data-tab]').forEach((b) => { b.onclick = () => select(b.dataset.tab); });
  swipe(shell.track);
  select(tab, true);
  renderAll(s);
}

function select(id, first = false) {
  const changed = id !== tab;
  tab = id;
  store({ tab });
  const i = shell.ids.indexOf(id);
  shell.track.style.transform = `translateX(${-i * 100}%)`;
  nav.querySelectorAll('[data-tab]').forEach((b) => {
    const on = b.dataset.tab === id;
    b.classList.toggle('on', on);
    b.setAttribute('aria-current', on ? 'page' : 'false');
    if (on && changed && !first) {
      b.classList.remove('grow');
      void b.offsetWidth; // restart the animation
      b.classList.add('grow');
    }
  });
}

/** A horizontal swipe moves to the next or the previous page; scrolling up and down stays the page's. */
function swipe(track) {
  let x0 = 0, y0 = 0, t0 = 0, dx = 0, way = null;
  track.addEventListener('touchstart', (e) => {
    if (e.touches.length !== 1) return;
    x0 = e.touches[0].clientX; y0 = e.touches[0].clientY; t0 = Date.now(); dx = 0; way = null;
    // The rest of the touch goes to what it began on, also once a message has taken that off the page.
    e.target.addEventListener('touchmove', move, { passive: true });
    e.target.addEventListener('touchend', end);
    e.target.addEventListener('touchcancel', end);
  }, { passive: true });
  const move = (e) => {
    const ddx = e.touches[0].clientX - x0;
    const ddy = e.touches[0].clientY - y0;
    if (!way && Math.hypot(ddx, ddy) > 10) way = Math.abs(ddx) > Math.abs(ddy) * 1.2 && !e.target.closest('textarea, input') ? 'x' : 'y';
    if (way !== 'x') return;
    const i = shell.ids.indexOf(tab);
    // Past the first or the last page it only gives a little.
    dx = (i === 0 && ddx > 0) || (i === shell.ids.length - 1 && ddx < 0) ? ddx / 4 : ddx;
    track.classList.add('drag');
    track.style.transform = `translateX(calc(${-i * 100}% + ${dx}px))`;
  };
  const end = () => {
    if (way !== 'x') return;
    way = null;
    track.classList.remove('drag');
    const i = shell.ids.indexOf(tab);
    const fast = Math.abs(dx) / Math.max(1, Date.now() - t0) > 0.5;
    const go = Math.abs(dx) > track.clientWidth * 0.25 || (fast && Math.abs(dx) > 30) ? (dx < 0 ? 1 : -1) : 0;
    const next = shell.ids[Math.min(shell.ids.length - 1, Math.max(0, i + go))];
    if (next !== tab) select(next); else select(tab, true);
  };
}

function renderAll(s) {
  applyTheme(s.day?.theme);
  shell.shownKind = null;
  shell.planKey = '';
  tick(s);
  renderMeals(s);
  renderSettings(s);
}

// Today, Plan and Sport move every second, a wait on Meals ends by itself; the rest only when something comes.
function tick(s = load()) {
  if (!shell) return;
  renderToday(s);
  renderPlan(s);
  renderSport(s);
  if (shell.waits) renderList(s);
}

function statusLine(s) {
  const el = shell.pages.today.querySelector('#status');
  const at = s.day?.at;
  el.classList.toggle('old', !at || Date.now() - at > 11 * 3600000);
  el.querySelector('span').textContent = at ? tr('pwa_updated_at', { time: clockAt(at), pc: s.day.pc || s.pc || '' }) : tr('pwa_connected_to', { pc: s.pc || '' });
}

/** The hero's colour by the phase, as on Android: waiting — primary, a break or a segment — tertiary, done — secondary. */
function paintHero(hero, e) {
  const cls = { await: 'await', break: 'rest', lunch_break: 'rest', segment: 'rest', done: 'done' }[e?.kind] || '';
  hero.className = `hero ${cls}`;
  // The colours the card is going to (its own colour is still on the way while it fades).
  const css = getComputedStyle(hero);
  const fg = css.getPropertyValue('--fg').trim();
  const arc = e?.paused ? css.getPropertyValue('--outline').trim() : cls ? fg : css.getPropertyValue('--primary').trim();
  shell.dial.colors(arc, fg);
}

function renderToday(s) {
  const page = shell.pages.today;
  const hero = page.querySelector('#hero');
  statusLine(s);
  const day = s.day?.day;
  const face = page.querySelector('.face');
  const [stateEl, timeEl] = [face.querySelector('.state'), face.querySelector('.time')];
  if (!day) {
    if (shell.shownKind !== 'none') { paintHero(hero, null); shell.shownKind = 'none'; }
    stateEl.textContent = '';
    timeEl.textContent = '';
    shell.dial.progress(-1, false);
    hero.querySelector('.title').textContent = tr('android_main_waiting_for_data_from_the_pc');
    hero.querySelector('.sub').textContent = tr('pwa_the_timer_and_the_plan_show');
    return;
  }
  const now = pcNow();
  const e = entryAt(day, now);
  const kind = `${e?.kind}${e?.paused}`;
  if (kind !== shell.shownKind) {
    paintHero(hero, e);
    if (shell.shownKind && shell.shownKind !== 'none') {
      shell.dial.el.classList.remove('spring');
      void shell.dial.el.offsetWidth;
      shell.dial.el.classList.add('spring');
    }
    shell.shownKind = kind;
  }
  let fraction = -1, running = false, scale = 1, over = false, state, time;
  switch (e?.kind) {
    case 'work': case 'break': case 'lunch_break':
      state = e.paused ? tr('today_paused') : e.kind === 'work' ? tr('log_work') : tr('log_break');
      time = mmss(remaining(e, now));
      fraction = elapsed(e, now) / Math.max(1, e.dur_ms);
      running = !e.paused;
      break;
    case 'await': state = tr('pwa_waiting_for_you'); time = mmss(elapsed(e, now)); scale = 0.8; break;
    case 'segment': {
      const left = remaining(e, now);
      if (e.stopwatch) {
        state = left < 0 ? tr('today_untimed_longer_than_usual') : tr('mini_untimed');
        time = mmss(elapsed(e, now));
      } else {
        state = e.prep ? (left < 0 ? tr('mini_time_to_lie_down') : tr('mini_getting_ready')) : left < 0 ? tr('mini_over') : e.alarm ? tr('today_nap_alarm') : tr('today_segment');
        time = left < 0 ? `+${mmss(-left)}` : mmss(left);
        over = left < 0;
        if (!e.prep) {
          fraction = (now - e.from) / Math.max(1, e.dur_ms);
          running = !over;
        }
      }
      break;
    }
    case 'lunch': state = tr('log_lunch'); time = mmss(elapsed(e, now)); scale = 0.8; break;
    case 'done': state = tr('today_done'); time = '✓'; fraction = 1; scale = 0.9; break;
    default:
      state = tr('today_planned');
      time = dur(day.blocks.filter((b) => !isBreak(b)).reduce((n, b) => n + b.minutes, 0) * MIN);
      scale = 0.5;
  }
  stateEl.textContent = state;
  timeEl.textContent = time;
  // An hour and more ("1:05:00") takes a smaller size so it stays inside the ring.
  const w = shell.dial.el.clientWidth || 300;
  timeEl.style.fontSize = `${w * 0.22 * (time.length > 6 ? scale * 0.78 : scale)}px`;
  timeEl.classList.toggle('over', over);
  shell.dial.progress(fraction, running);
  hero.querySelector('.title').textContent = e?.title || '';
  hero.querySelector('.sub').textContent = e?.subtitle || '';
}

/** A plan row's mark, as on the PC: done ✓, current ●, a segment ☕, still to do ○. */
function mark(b) {
  if (b.done) return `<span class="mark ok">${icon('check')}</span>`;
  if (isBreak(b)) return `<span class="mark">${icon('coffee')}</span>`;
  return '<span class="mark"><i></i></span>';
}

function renderPlan(s) {
  const page = shell.pages.plan;
  const day = s.day?.day;
  if (!day) {
    if (shell.planKey !== 'none') {
      shell.planKey = 'none';
      page.innerHTML = `<h1>${tr('main_day_plan')}</h1><div class="note">${esc(tr('pwa_the_timer_and_the_plan_show'))}</div>`;
    }
    return;
  }
  const now = pcNow();
  const e = entryAt(day, now);
  const current = e?.block ?? -1;
  const key = `${day.version}|${current}|${lang}`;
  const studyMin = day.blocks.filter((b) => !isBreak(b)).reduce((n, b) => n + b.minutes, 0);
  if (shell.planKey !== key) {
    shell.planKey = key;
    const rows = day.blocks.map((b, i) => {
      const nowRow = i === current && !b.done;
      return `<div class="rowi${nowRow ? ' now' : ''}${isBreak(b) ? ' seg' : ''}" data-i="${i}">${mark(b)}
        <div class="grow"><div class="name">${esc(b.name)}</div><div class="meta"></div>${isBreak(b) ? '' : '<div class="bar"><i></i></div>'}</div></div>`;
    }).join('');
    page.innerHTML = `<h1>${tr('main_day_plan')}</h1>
      ${studyMin > 0 ? '<div class="total"></div><div class="bar"><i></i></div>' : ''}
      <div class="rows">${rows || `<div class="empty">${esc(tr('pwa_todays_plan_is_empty_make'))}</div>`}</div>`;
  }
  const total = page.querySelector('.total');
  if (total) {
    const done = day.blocks.reduce((n, _, i) => n + work(e, i, now), 0);
    total.textContent = tr('android_main_of_of_study', { work: dur(done), study_min: hours(studyMin) });
    page.querySelector('.total + .bar i').style.width = `${Math.min(100, (done / Math.max(1, studyMin * MIN)) * 100)}%`;
  }
  page.querySelectorAll('.rowi').forEach((row) => {
    const i = Number(row.dataset.i);
    const b = day.blocks[i];
    const meta = row.querySelector('.meta');
    if (isBreak(b)) {
      meta.textContent = tr('android_main_min', { minutes: b.minutes }) + (b.done ? tr('plan_done') : b.started ? tr('stats_running') : tr('android_main_segment_not_study'));
      return;
    }
    const w = work(e, i, now);
    meta.textContent = tr('android_main_of_min', { w: Math.floor(w / MIN), minutes: b.minutes }) + (b.done ? tr('plan_suffix_done') : '');
    row.querySelector('.bar i').style.width = `${Math.min(100, (w / Math.max(1, b.minutes * MIN)) * 100)}%`;
  });
}

// ---- Meals ----

/** A price in minor units of its currency (ISO 4217: cents, kopecks; yen have none), the same
 *  as `money` in ui/js/views/meals.js: 1390 EUR → 13,90 €, 54900 RUB → 549 ₽, 980 JPY → ¥980. */
function money(minor, currency) {
  const plain = () => (minor / 100).toLocaleString(LOCALE) + (currency ? ` ${currency}` : '');
  if (!currency) return plain();
  for (const currencyDisplay of ['narrowSymbol', 'symbol']) {
    try {
      const digits = new Intl.NumberFormat('en', { style: 'currency', currency }).resolvedOptions().maximumFractionDigits;
      const v = minor / 10 ** digits;
      const shown = Number.isInteger(v) ? 0 : digits;
      return new Intl.NumberFormat(LOCALE, { style: 'currency', currency, currencyDisplay, minimumFractionDigits: shown, maximumFractionDigits: shown }).format(v);
    } catch { /* an old Safari without narrowSymbol, or an unknown code */ }
  }
  return plain();
}

async function cached(name) {
  try {
    const r = await (await caches.open('cm')).match(name);
    return r ? await r.json() : null;
  } catch { return null; }
}

/** Takes the PC's word `p`, with the marks sent since on top, and keeps both for the next start. */
async function keepPicks(p, marks = []) {
  picksNow = { ...p, marks: marks.filter((m) => m.time >= (p.since || 0)) };
  try {
    await (await caches.open('cm')).put('picks.json', new Response(JSON.stringify(picksNow), { headers: { 'Content-Type': 'application/json' } }));
  } catch { /* storage may be unavailable */ }
}

/** Whether the worker left this note (sw.js); it is read once. */
async function left(note) {
  try { return await (await caches.open('cm')).delete(note); } catch { return false; }
}

let unrolled = null; // the store that is open in the list
const unfolded = new Set(); // the foods whose ⋯ is open
const asked = new Map(); // food: when another product was asked for
const sending = []; // the marks on their way to the PC, the first pressed first
let lastSent = Promise.resolve(); // done when the last of them is through or has failed

/** Whether the list asked for here is still being made: neither a newer list nor a newer failure has
 *  come in 10 minutes. The PC's clock and the phone's are never compared with each other. */
function waiting({ pending }) {
  return !!pending && Date.now() - pending.at < 10 * MIN
    && !(picksNow?.venues.length && picksNow.at > pending.list) && !(picksNow?.failed_at > pending.failed);
}

/** What ⋯ folds out under a product: the marks that steer the next lists, and another product (the
 *  copy a push left, the one without groups, may not know whether there is one). */
function actsHtml(d) {
  const food = esc(d.name);
  const toggle = (act, ic, label, sub) => `<button data-act="${act}" data-food="${food}" aria-pressed="${!!d[act]}">${icon(ic)}<span>${label}<small>${sub}</small></span></button>`;
  return `<div class="acts" role="group" aria-label="${food}">${
    toggle('have', 'home', tr('meals_i_have_it'), tr('meals_skip_it_on_the_next_list'))}${
    toggle('pin', 'pushpin', tr('meals_on_every_list'), tr('meals_keep_it_from_list_to'))}${
    toggle('never', 'block', tr('meals_not_for_me'), tr('meals_never_offer_it_again'))
  }${d.another || picksNow.groups ? `<button data-act="another" data-food="${food}"${d.another && !asked.has(d.name) ? '' : ' disabled'}>${icon('search')}<span>${tr('meals_find_another_in_this_store')}${d.another ? '' : `<small>${tr('meals_nothing_like_it_here')}</small>`}</span></button>` : ''}</div>`;
}

/** A product's photo, with a leaf on what is in season. */
const shot = (d) => `<span class="shot">${d.image ? `<img src="${esc(d.image)}" alt="" loading="lazy">` : ''}${d.season ? icon('leaf') : ''}</span>`;
const times = (d) => (d.amount > 1 ? `&nbsp;<span class="amt">×${esc(d.amount)}</span>` : '');
const off = (d) => (d.have || d.never ? ' off' : '');
const tag = (text) => ` <span class="tag">${text}</span>`;
const pictured = (v) => v.dishes.some((d) => d.image); // the list of a push has no pictures

/** A product of the open store: the food and how much of it, the store's name for it and the price.
 *  A press opens it on the service. */
function dishHtml(d, v, marks) {
  const price = d.price == null ? '' : money(d.price, d.currency); // the push of a long list has none
  const line = [d.group === d.name ? '' : d.group, d.title || d.why, d.by_weight ? tr('meals_per_kg', { price }) : price].filter(Boolean).join(' · ');
  const mark = d.never ? tr('meals_not_for_me') : d.have ? tr('meals_at_home') : d.pin ? tr('meals_every_list') : d.season ? tr('meals_in_season') : '';
  const more = unfolded.has(d.name);
  const url = d.url || v.url; // nor has it links
  return `<div class="item${off(d)}"><a${url ? ` href="${esc(url)}"` : ''}>${pictured(v) ? shot(d) : ''}
      <div class="grow"><div><span class="iname">${esc(d.name)}</span>${times(d)}${mark ? tag(mark) : ''}</div>${line ? `<div class="muted">${esc(line)}</div>` : ''}</div></a>${
    marks ? `<button class="more" data-act="more" data-food="${esc(d.name)}" aria-expanded="${more}" aria-label="${esc(`${tr('today_more')}: ${d.name}`)}">${icon('more')}</button>` : ''}</div>${marks && more ? actsHtml(d) : ''}`;
}

/** A store: folded, its products as photos and names; a press opens it in place. The main one can
 *  be ordered from without that. */
function venueHtml(v, main, marks) {
  const open = v.name === unrolled;
  const facts = [v.eta && tr('meals_eta_min', { eta: v.eta.replace('-', '–') }), open && v.km && tr('meals_km_away', { km: Number(v.km).toLocaleString(LOCALE) }), v.kind].filter(Boolean).join(' · ');
  const names = v.dishes.map((d) => `<span class="${off(d)}">${esc(d.name)}${times(d)}</span>`).join(', ');
  const link = (look) => (v.url ? `<a class="btn ${look}" href="${esc(v.url)}">${icon('open')}${tr('meals_open_store')}</a>` : '');
  return `<article class="store${main ? ' main' : ''}${open ? ' open' : ''}">
      <button class="fold" data-act="store" data-store="${esc(v.name)}" aria-expanded="${open}">
        <span class="who">${open && v.image ? `<img class="photo" src="${esc(v.image)}" alt="">` : ''}<span class="grow"><span class="vname">${esc(v.name)}</span>${v.to_try || facts ? `<span class="muted">${v.to_try ? tag(tr('meals_to_try')) : ''} ${esc(facts)}</span>` : ''}</span>${icon('chev', 'chev')}</span>
        ${open ? '' : `<span class="foods">${pictured(v) ? `<span class="shots">${v.dishes.map((d) => `<span class="${off(d)}">${shot(d)}</span>`).join('')}</span>` : ''}<span class="names">${names}</span></span>`}</button>
      ${open ? link('') + v.dishes.map((d) => `<div class="prod">${dishHtml(d, v, marks)}</div>`).join('') : main ? link(unrolled ? 'tonal' : '') : ''}
    </article>`;
}

/** The shopping list, or why there is none. 0.7.0, the version before the shopping list, sends
 *  restaurants too: they are left out. It has no main store and takes no marks. */
function listHtml(p, wait) {
  const stores = p?.venues.filter((v) => v.store !== false) || [];
  if (!stores.length) return wait ? '' : `<h2>${tr('meals_shopping_list')}</h2><div class="card muted">${esc(p?.note || tr('meals_no_list_yet'))}</div>`;
  const old = p.note === undefined;
  if (!stores.some((v) => v.name === unrolled)) unrolled = null;
  const surface = (list, main) => `<div class="stores">${list.map((v) => venueHtml(v, main, !old)).join('')}</div>`;
  const part = (title, why, list, main) => (list.length ? `<h3 class="part"><b>${title}</b> · ${why}</h3>${surface(list, main)}` : '');
  const [first, ...rest] = stores;
  return `<h2>${esc(p.title || tr('meals_shopping_list'))}</h2><p class="line muted">${esc(p.note ?? tr('meals_made', { made: clockAt(p.at) }))}</p>${
    old ? surface(stores)
      : part(p.covers_diet ? tr('meals_all_in_one_order') : tr('meals_the_main_store'), p.covers_diet ? tr('meals_covers_the_whole_diet') : tr('meals_most_of_the_diet_in_one'), [first], true)
        + part(tr('meals_special_shops'), tr('meals_for_a_change_soonest_first'), rest.filter((v) => v.special))
        + part(tr('meals_everyday_stores'), tr('meals_a_small_order_soonest_first'), rest.filter((v) => !v.special))}${
    p.skipped ? `<p class="line muted">${esc(p.skipped)}</p>` : ''}`;
}

/** Add to the Home Screen first, then allow notifications: the lists and the PC's news come as pushes. */
function notifyStep(s, why) {
  if (!standalone()) return `<div class="card"><p><b>${tr('pwa_add_to_the_home_screen')}</b></p><p class="muted">${tr('pwa_notifications_only_work_from_the')}</p></div>`;
  if (!s.subscribed || Notification.permission !== 'granted') return `<div class="card"><p>${why}</p><div class="row"><button class="btn" data-allow>${icon('bell')}${tr('pwa_allow_notifications')}</button></div></div>`;
  return '';
}

/** Makes `el` look like `next` by changing only what differs: the pictures don't blink at every press,
 *  and a finger or VoiceOver on a button doesn't lose it. */
function morph(el, next) {
  const was = [...el.childNodes];
  const now = [...next.childNodes];
  now.forEach((n, i) => {
    const o = was[i];
    if (!o) el.append(n);
    else if (o.nodeName !== n.nodeName) o.replaceWith(n);
    else if (!n.attributes) o.data = n.data;
    else {
      for (const { name } of [...o.attributes]) if (!n.hasAttribute(name)) o.removeAttribute(name);
      for (const { name, value } of n.attributes) if (o.getAttribute(name) !== value) o.setAttribute(name, value);
      morph(o, n);
    }
  });
  was.slice(now.length).forEach((o) => o.remove());
}

/** The list and what stands above it. It is drawn while the diet is open under it too: that card
 *  stays where it is on the screen, or `held`, the button that was pressed. */
function renderList(s = load(), held = null) {
  const page = shell?.pages.meals;
  if (!page) return;
  asked.forEach((at, food) => { if (Date.now() - at > MIN) asked.delete(food); });
  const wait = waiting(s);
  if (s.pending && !wait) store({ pending: null }); // over for good
  shell.waits = wait || asked.size > 0;
  const p = marked();
  // A part of its own for each: one that comes or goes doesn't shift the others (see `morph`).
  const html = [
    notifyStep(s, tr('pwa_new_shopping_lists_from_the_pc')),
    `<div class="row"><button class="btn tonal" data-act="new"${wait ? ' disabled' : ''}>${icon('cart')}${tr('meals_new_list')}</button></div>`,
    `<p class="line muted" role="status">${wait ? tr('pwa_making_a_list_a_notification_comes') : ''}</p>`,
    p?.failed && !wait ? `<div class="card"><div class="setting"><span class="badge">${icon('warning')}</span><div class="grow"><div class="t">${esc(p.failed)}</div><div class="muted">${esc(p.failed_text)}</div></div></div></div>` : '',
    listHtml(p, wait),
  ].map((part) => `<div>${part}</div>`).join('');
  if (html === shell.list) return;
  shell.list = html;
  const next = document.createElement('template');
  next.innerHTML = html;
  const still = held || page.querySelector('details[open]');
  const top = still?.getBoundingClientRect().top;
  morph(page.querySelector('.list'), next.content);
  if (still) page.scrollTop += still.getBoundingClientRect().top - top;
}

/** A press in the list part. */
function pressed({ target }) {
  const button = target.closest('button:enabled');
  const { act, food, store: name } = button?.dataset || {};
  if (button?.matches('[data-allow]')) subscribe();
  else if (act === 'new') askForList();
  else if (act === 'store') {
    unrolled = unrolled === name ? null : name;
    renderList(undefined, button);
  } else if (act === 'more') {
    if (!unfolded.delete(food)) unfolded.add(food);
    renderList();
  } else if (act === 'another') {
    asked.set(food, Date.now());
    renderList();
    tell({ t: 'another', name: food }).then((time) => { if (!time && asked.delete(food)) renderList(); });
  } else if (act) setMark(food, act, button.getAttribute('aria-pressed') === 'false');
}

/** Sends a change to the PC and says how it went; the time of it, 0 when it didn't go. */
async function tell(msg) {
  try {
    const time = await send(msg);
    toast(tr('pwa_sent_to_the_pc_it_applies'));
    return time;
  } catch (e) {
    toast(tr('pwa_couldnt_send', { error: e.message }));
    return 0;
  }
}

/** Asks the PC for a new list. What the page knows by now is what the answer has to be newer than. */
async function askForList() {
  // The PC goes by the saved diet: a list by another one than on the screen would be a surprise.
  const diet = shell.pages.meals.querySelector('#diet');
  if (diet.value.trim() !== (load().diet?.text || '').trim()) return toast(tr('meals_the_diet_has_changes_that'));
  renderList(store({ pending: { at: Date.now(), list: picksNow?.at || 0, failed: picksNow?.failed_at || 0 } }));
  try {
    // 0.7.0 picks food for a meal and has to be told which.
    await send({ t: 'pick', kind: 'dinner' });
  } catch (e) {
    renderList(store({ pending: null }));
    toast(tr('pwa_couldnt_send', { error: e.message }));
  }
}

/** The list with a mark put on a food or taken off, by the PC's rules (`Groceries::mark` in
 *  core/src/meals.rs). */
function withMark(p, { name, mark, on }) {
  const flags = { ...(on && (mark === 'never' ? { have: false, pin: false } : { never: false })), [mark]: on };
  let { pins_full } = p;
  const venues = p.venues.map((v) => ({ ...v, dishes: v.dishes.map((d) => {
    if (d.name !== name) return d;
    if (d.pin && flags.pin === false) pins_full = ''; // there is a place again
    return { ...d, ...flags };
  }) }));
  return { ...p, venues, pins_full };
}

/** The list with the marks the PC's last message doesn't know of yet. */
const marked = () => [...(picksNow?.marks || []), ...sending].reduce(withMark, picksNow);

/** Marks a food, or takes the mark off: here at once, on the PC when it reads the message. */
async function setMark(name, mark, on) {
  const { pins_full } = marked();
  if (on && mark === 'pin' && pins_full) return toast(pins_full);
  const msg = { t: 'mark', name, mark, on };
  sending.push(msg);
  renderList();
  // One after another: the PC takes them in the order they reach the relay.
  const time = await (lastSent = lastSent.then(() => tell(msg)));
  sending.shift();
  if (time) keepPicks(picksNow, [...(picksNow.marks || []), { ...msg, time }]);
  renderList();
}

function renderMeals(s) {
  const page = shell.pages.meals;
  if (!page) return;
  renderList(s);
  // Don't redraw under the user's fingers while they edit the diet.
  if (page.querySelector('details[open]')) return;
  const diet = s.diet?.text || '';
  const preset = presets().find(([, , text]) => text === diet);
  page.querySelector('.diet').innerHTML = `<h2>${tr('meals_diet')}</h2>
    <details class="card"><summary><span>${preset ? esc(preset[1]) : tr('pwa_your_own_diet')}</span>${icon('chev', 'chev')}</summary>
      <div class="chips">${presets().map(([id, name, text]) => `<button class="chip ${text === diet ? 'on' : ''}" data-preset="${id}">${esc(name)}</button>`).join('')}</div>
      <textarea id="diet" rows="10">${esc(diet)}</textarea>
      <div class="row"><button class="btn" id="save">${tr('meals_save_the_diet')}</button></div></details>`;
  page.querySelectorAll('[data-preset]').forEach((b) => { b.onclick = () => {
    page.querySelector('#diet').value = presets().find(([id]) => id === b.dataset.preset)[2];
    page.querySelectorAll('[data-preset]').forEach((c) => c.classList.toggle('on', c === b));
    toast(tr('meals_press_save_the_diet_to_keep'));
  }; });
  page.querySelector('#save').onclick = async () => {
    const text = page.querySelector('#diet').value.trim();
    const at = pcNow();
    if (!await tell({ t: 'diet', text, at })) return;
    const { diet: had, edit } = load();
    // One saved after this one may have got through first.
    if (!(edit?.at > at)) store({ diet: { text, at: pcNow() }, edit: { text, at, over: edit?.over ?? had?.text } });
  };
}

// ---- Sport ----
// The PC sends today's workout with the day; the buttons send it back what the user says.

const GUIDE = 'https://github.com/NikGob/ClockManage/blob/main/docs/sport.md';
const EFFORTS = () => [[2, tr('sport_easy')], [4, tr('sport_normal')], [7, tr('sport_hard')], [10, tr('sport_all_out')]];

/** Where today's workout stands. The PC may sleep by then and send nothing new: the clock moves on
 *  what it said last. */
function sportState(sp, now) {
  const { state, starts, until, ends } = sp.now;
  if (new Date(starts).toDateString() !== new Date(now).toDateString()) return 'old';
  if (!['planned', 'soon', 'window', 'late', 'missed'].includes(state)) return state;
  return now < starts - sp.lead_min * MIN ? 'planned' : now < starts ? 'soon' : now < until ? 'window' : now < ends ? 'late' : 'missed';
}

/** When one may come: "18:30–20:30", or "18:30". */
const sportTime = ({ starts, until }) => clockAt(starts) + (until > starts ? `–${clockAt(until)}` : '');

/** The card in that state: its colours, ring, words and buttons. */
function sportHero(sp, state, now) {
  const { starts, until, ends, visit, next, done } = sp.now;
  const { place, lead_min, repeat_min } = sp;
  const time = sportTime(sp.now);
  const title = `${place} · ${time}`;
  const there = (cls) => ['there', 'pin', tr('sport_im_there'), cls];
  const skip = ['skip', '', tr('sport_skip_today'), 'text'];
  const nextDay = () => tr('sport_next_workout', { day: new Date(`${next}T12:00`).toLocaleDateString(LOCALE, { weekday: 'long' }), time });
  switch (state) {
    case 'old': return { label: '', time: '', title: tr('android_main_waiting_for_data_from_the_pc'), sub: '', acts: [there('tonal')] };
    case 'planned': return { label: tr('main_today'), time: clockAt(starts), title: tr('sport_place_today', { place, time }), sub: tr('sport_a_reminder_comes_at', { time: clockAt(starts - lead_min * MIN) }), acts: [there('tonal'), skip] };
    case 'soon':
    case 'window': {
      const [from, to, label] = state === 'soon' ? [starts - lead_min * MIN, starts, tr('sport_starts_in')] : [starts, until, tr('sport_time_left')];
      const again = repeat_min ? `. ${tr('sport_a_reminder_comes_every', { min: repeat_min })}` : '';
      return { cls: 'await', ring: (now - from) / (to - from), label, time: mmss(to - now), title: tr('sport_time_to_go'), sub: title + again, acts: [['going', 'run', tr('sport_im_going'), ''], there('tonal'), skip] };
    }
    case 'going': return { cls: 'await', label: tr('sport_on_the_way'), time: clockAt(starts), title, sub: repeat_min ? tr('sport_reminders_wait_for_30_minutes') : '', acts: [there(''), skip] };
    case 'late': return { cls: 'late', label: tr('sport_late_by'), time: mmss(now - until), title, sub: tr('sport_no_arrival_yet_still_going'), acts: [['going', 'run', tr('sport_on_my_way'), ''], there('tonal'), skip] };
    case 'gym': return { cls: 'rest', ring: (now - visit.from) / (ends - until), label: tr('sport_at_the_gym'), time: mmss(now - visit.from), title: tr('sport_place_since', { place, time: clockAt(visit.from) }), sub: visit.start === 'iphone' ? tr('sport_the_iphone_said_you_arrived') : tr('sport_you_checked_in_by_hand'), acts: [['done', 'check', tr('sport_im_done'), ''], ['not_there', '', tr('sport_im_not_there'), 'text']] };
    case 'done': return { cls: 'done', label: tr('art_done'), time: clockAt(visit.to), title: tr('sport_workout_done', { time: dur(visit.to - visit.from) }), sub: tr('sport_from_to_of_this_week', { from: clockAt(visit.from), to: clockAt(visit.to), done, goal: sp.goal }), acts: [], effort: true };
    case 'skipped': return { label: tr('sport_skipped'), time: '–', title: tr('sport_skipped_today'), sub: nextDay(), acts: [['undo', 'refresh', tr('blocking_undo'), 'tonal']] };
    case 'missed': return { label: tr('main_today'), time: clockAt(starts), title: tr('sport_the_workout_time_is_over'), sub: nextDay(), acts: [there('text')] };
    default: return { label: '', time: '–', title: tr('sport_rest_day'), sub: nextDay(), acts: [there('tonal')] };
  }
}

// "Running", while the coach is on on the PC: what it says and the races one can still enter.
let sportTab = 'today'; // or 'running'
let wish = null; // what was asked of the coach here: when, and the message it had sent last by then

/** The coach as the PC sent it last (`for_phone` in core/src/coach.rs); null while it is off. The PC
 *  repeats it every 10 hours and the relay keeps it for 12: an older one may have been followed by a
 *  "sold out" that is lost, so its races don't show. Neither do those whose places nobody checked
 *  lately, and no work takes that long. */
function coachNow(s, now) {
  if (!s.day.sport.coach) return null;
  const coach = s.coach || { races: [] };
  const today = new Date(now).toLocaleDateString('sv');
  const ahead = coach.races.map((r, i) => ({ ...r, drawn: (i % 4) + 1 })).filter((r) => r.date > today && (r.until || r.date) >= today);
  const races = Date.now() - coach.since < 12 * 60 * MIN ? ahead.filter((r) => now - r.checked < coach.fresh) : [];
  return { ...coach, at: 0, since: 0, at_work: now - coach.at < 15 * MIN ? coach.at_work : null, races, unchecked: coach.unchecked || ahead.length > races.length, waits: !!wish };
}

/** Its headline, the words under it and the face to them. */
function coachSays({ at_work, word }) {
  if (at_work === 'word') return { title: tr('coach_im_looking_at_your_training'), text: tr('coach_it_takes_about_a_minute'), mood: 'thinking' };
  const { headline, text, mood } = word || { headline: tr('coach_hi_im_your_coach'), text: tr('coach_ask_me_how_it_goes'), mood: 'happy' };
  return { title: headline, text, mood: at_work ? 'thinking' : mood, next: word?.next };
}

const dayMonth = (at) => new Date(at).toLocaleDateString(LOCALE, { day: 'numeric', month: 'short' }).replace('.', '');
/** "1–2 May 2027". */
function raceDays({ date, last_day }) {
  const [from, to] = [date, last_day || date].map((day) => new Date(`${day}T12:00`));
  const first = date === (last_day || date) ? '' : from.getMonth() === to.getMonth() ? `${from.getDate()}–` : `${dayMonth(from)} – `;
  return `${first}${dayMonth(to)} ${to.getFullYear()}`;
}

/** "12:40", with the day when it isn't today. */
const moment = (at) => `${new Date(at).toDateString() === new Date().toDateString() ? '' : `${dayMonth(at)}, `}${clockAt(at)}`;

function raceHtml(r, picked) {
  const names = { '10k': tr('races_10_km'), half: tr('races_half_marathon'), marathon: tr('races_marathon') };
  const until = r.until ? `${tr('coach_entries_until', { day: dayMonth(`${r.until}T12:00`) })} · ` : '';
  return `<a class="race" href="${esc(r.page)}" target="_blank" rel="noopener">
    <span class="pic" style="background-image: url(race-${r.drawn}.svg)">${r.photo ? `<img src="${esc(r.photo)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}
      <span class="when">${esc(raceDays(r))}</span>${picked ? `<span class="pick">${icon('spark')}${tr('coach_coachs_pick')}</span>` : ''}</span>
    <b>${esc(r.name)}</b><span class="fact">${icon('pin')}${esc(r.place)}</span><span class="fact">${icon('run')}${r.distances.map((d) => names[d]).join(', ')}</span>
    <small>${esc(until + tr('coach_checked_on_the_organisers_site', { time: moment(r.checked) }))}</small></a>`;
}

function runningHtml(coach) {
  const { at_work, word, races, unchecked, looked, home, near, waits } = coach;
  const { title, text, next } = coachSays(coach);
  const pick = next && races.find((r) => r.page === word.race);
  const step = (ic, label, what) => `<div class="step">${icon(ic)}<span><b>${label}</b>${esc(what)}</span></div>`;
  const ask = (job, ic, label) => `<button class="btn tonal" data-ask="${job}"${at_work || waits ? ' disabled' : ''}>${icon(ic)}${label}</button>`;
  const empty = unchecked ? [tr('coach_places_unchecked'), tr('pwa_coach_the_pc_checks_them')]
    : looked ? [tr('coach_no_races_found_that_surely'), tr('pwa_coach_allow_more_kilometres')] : [tr('coach_no_races_yet'), tr('coach_press_find_races')];
  return `<div class="coach"></div>
    <div class="says"><div class="title">${esc(title)}</div><p>${esc(text)}</p>
      ${next ? step('arrow', tr('coach_next_step'), next) : ''}${pick ? step('run', tr('coach_coachs_pick'), `${pick.name} · ${raceDays(pick)}`) : ''}
      ${at_work === 'word' ? '' : `<div class="row">${ask('word', 'spark', word ? tr('coach_ask_again') : tr('coach_ask_the_coach'))}${word ? `<span class="muted">${esc(tr('coach_said_by_an_ai', { time: moment(word.at) }))}</span>` : ''}</div>`}</div>
    ${coach.failed && !at_work ? `<div class="line error">${icon('warning')}<span>${esc(`${tr('coach_the_coach_couldnt_do_it')}: ${coach.failed}`)}</span></div>` : ''}
    <div class="races-top"><h2>${tr('coach_races')}</h2>${ask('races', 'search', tr('coach_find_races'))}</div>
    ${near ? `<div class="near">${icon('pin')}<span>${esc(near)}</span></div>` : ''}
    <div class="muted">${at_work === 'races' ? tr('coach_looking_for_races_it_takes') : looked ? esc(tr('coach_last_search', { time: moment(looked) })) : ''}</div>
    ${races.length ? `<div class="races">${races.map((r) => raceHtml(r, r === pick)).join('')}</div><p class="muted">${tr('pwa_coach_only_races_with_places')}</p>`
    : at_work === 'races' || !home ? '' : `<div class="card"><b>${empty[0]}</b><div class="muted">${empty[1]}</div></div>`}`;
}

/** The coach on Sport's "Today": its face and headline; a press opens "Running". */
function briefHtml(coach) {
  const { title, next } = coachSays(coach);
  return `<button class="card brief" data-sub="running"><span class="coach"></span><span><b>${esc(title)}</b>${next ? `<span class="muted">${esc(next)}</span>` : ''}
    ${coach.races.length ? `<span class="left">${tr('coach_races_with_places_left', { n: coach.races.length })}</span>` : ''}</span>${icon('chev', 'chev')}</button>`;
}

/** The months, the newest first: in each of their weeks the days with a workout, filled when the
 *  goal was met; this week has a frame. The first week alone says nothing more than the card above. */
function monthsHtml(months, goal) {
  if (months.flatMap((m) => m.weeks).length < 2) return '';
  const rows = months.toReversed().map(({ first, weeks, going, met, of }) => {
    const name = new Date(`${first}T12:00`).toLocaleDateString(LOCALE, { month: 'short' }).replace('.', '');
    const result = of ? tr('sport_met_of', { met, of }) : '–';
    const days = weeks.map((n, i) => `<i class="${n >= goal ? 'met' : n ? 'some' : ''}${going && i === weeks.length - 1 ? ' now' : ''}">${n}</i>`).join('');
    return `<div class="month" role="img" aria-label="${name}: ${weeks.join(', ')}. ${tr('sport_goal_met')}: ${result}"><b>${name}</b>${days}<span>${result}</span></div>`;
  });
  return `<h2>${tr('sport_workouts_by_week')}</h2><div class="card months"><div class="muted">${tr('sport_goal_met')}</div>${rows.join('')}</div>`;
}

function sportHtml(sp, h, coach) {
  const marks = { done: ['check', tr('art_done')], skipped: ['close', tr('sport_skipped')], planned: ['fitness', sportTime(sp.now)] };
  const week = sp.now.week.map((mark, i) => {
    const day = esc(new Date(2024, 0, 1 + i).toLocaleDateString(LOCALE, { weekday: 'short' }));
    const [ic, says] = marks[mark] || [];
    return `<div class="wd ${mark}${i === sp.now.today ? ' now' : ''}" role="img" aria-label="${day} ${says || ''}"><span>${day}</span>${ic ? icon(ic) : '<i></i>'}</div>`;
  }).join('');
  const chosen = sp.now.visit?.effort;
  const effort = EFFORTS().map(([v, label]) => `<button class="chip${chosen === v ? ' on' : ''}" aria-pressed="${chosen === v}" data-effort="${v}">${label}</button>`).join('');
  const steps = [tr('sport_step_new'), tr('sport_step_run'), tr('pwa_sport_step_paste'), tr('pwa_sport_step_leave')];
  return `<div class="hero compact ${h.cls || ''}" id="sport-hero"><div class="dial" id="sdial"><canvas></canvas><div class="face"><div class="state"></div><div class="time"></div></div></div>
      <div class="title">${esc(h.title)}</div><div class="sub">${esc(h.sub)}</div>
      ${h.acts.length ? `<div class="row center">${h.acts.map(([act, ic, label, cls]) => `<button class="btn ${cls}" data-act="${act}">${ic ? icon(ic) : ''}${label}</button>`).join('')}</div>` : ''}
      ${h.effort ? `<div class="effort" role="group" aria-labelledby="effort-q"><div id="effort-q">${tr('sport_how_hard_was_it')}</div><div class="row">${effort}</div></div>` : ''}</div>
    <h2>${tr('sport_this_week')}</h2>
    <div class="card"><div class="wk">${week}</div>
      <div class="week-foot"><span>${tr('sport_workouts_of', { done: sp.now.done, goal: sp.goal })}</span>${sp.now.streak ? `<span>${tr('sport_weeks_in_a_row', { n: sp.now.streak })}</span>` : ''}</div></div>
    ${coach ? briefHtml(coach) : ''}
    ${monthsHtml(sp.now.months || [], sp.goal)}
    <h2>${tr('sport_iphone_arrival_and_departure')}</h2>
    <div class="card"><p>${tr('sport_two_automations_tell_the_pc')}</p>
      <ol class="steps">${steps.map((step) => `<li>${step}</li>`).join('')}</ol>
      <div class="row"><button class="btn" data-copy="arrive">${icon('copy')}${tr('pwa_sport_arrival_link')}</button><button class="btn tonal" data-copy="leave">${icon('copy')}${tr('pwa_sport_departure_link')}</button></div>
      <div class="row"><a class="btn text" href="${GUIDE}" target="_blank" rel="noopener">${icon('open')}${tr('sport_step_by_step_guide')}</a></div></div>`;
}

function renderSport(s) {
  const page = shell.pages.sport;
  const sp = s.day?.sport;
  if (!page || !sp) return;
  const now = pcNow();
  const state = sportState(sp, now);
  const h = sportHero(sp, state, now);
  if (wish && wish.since !== s.coach?.since) wish = null;
  if (wish && Date.now() - wish.at > 2 * MIN) {
    wish = null;
    toast(tr('android_net_the_pc_doesnt_answer'));
  }
  const coach = coachNow(s, now);
  const running = coach && sportTab === 'running';
  // All that the page shows, and the day that "12:40" is of: it is built again when any of it changes.
  const key = JSON.stringify([running ? 'running' : state, sp, coach, new Date().toDateString()]);
  if (shell.sportKey !== key) {
    shell.sportKey = key;
    const subs = [['today', tr('main_today')], ['running', tr('sport_running')]];
    const sub = ([id, label]) => `<button class="chip${running === (id === 'running') ? ' on' : ''}" aria-pressed="${running === (id === 'running')}" data-sub="${id}">${label}</button>`;
    const next = document.createElement('template');
    next.innerHTML = `<h1>${tr('main_sport')}</h1>${coach ? `<div class="chips subs">${subs.map(sub).join('')}</div>` : ''}<div>${running ? runningHtml(coach) : sportHtml(sp, h, coach)}</div>`;
    morph(page, next.content);
    shell.sportDial = running ? null : new Dial(page.querySelector('#sdial'));
    page.querySelectorAll('[data-sub]').forEach((b) => { b.onclick = () => { sportTab = b.dataset.sub; page.scrollTop = 0; renderSport(load()); }; });
    page.querySelectorAll('[data-ask]').forEach((b) => { b.onclick = () => {
      wish = { at: Date.now(), since: load().coach?.since };
      say({ t: 'coach', ask: b.dataset.ask }).then((sent) => { if (!sent) wish = null; });
      renderSport(load());
    }; });
    page.querySelectorAll('.pic img').forEach((img) => {
      img.onerror = () => img.remove();
      // A logo or an advertising strip is no photo, as on the PC (desktop/src/photos.rs).
      img.onload = () => { const [w, h] = [img.naturalWidth, img.naturalHeight]; if (w < 300 || h < 180 || w / h < 0.6 || w / h >= 2.6) img.remove(); else img.classList.add('in'); };
      if (img.complete && img.naturalWidth) img.onload();
    });
    const say = async (msg) => {
      try {
        await send({ t: 'sport', ...msg });
        toast(tr('pwa_sport_sent_the_page_changes'));
        return true;
      } catch (e) { toast(tr('pwa_couldnt_send', { error: e.message })); }
    };
    page.querySelectorAll('[data-act]').forEach((b) => { b.onclick = () => say({ act: b.dataset.act }); });
    page.querySelectorAll('[data-effort]').forEach((b) => { b.onclick = () => say({ from: sp.now.visit.from, effort: Number(b.dataset.effort) }); });
    page.querySelectorAll('[data-copy]').forEach((b) => { b.onclick = () => navigator.clipboard.writeText(sp.link + b.dataset.copy).then(() => toast(tr('settings_copied')), (e) => toast(e.message)); });
  }
  if (coach) (shell.face ||= new Face()).show(page.querySelector('.coach'), coachSays(coach).mood);
  if (running) return;
  const css = getComputedStyle(page.querySelector('#sport-hero'));
  const fg = css.getPropertyValue('--fg').trim();
  shell.sportDial.colors(h.cls ? fg : css.getPropertyValue('--primary').trim(), fg);
  shell.sportDial.progress(h.ring ?? -1, h.ring != null);
  page.querySelector('#sdial .state').textContent = h.label;
  const time = page.querySelector('#sdial .time');
  time.textContent = h.time;
  time.style.fontSize = `${(shell.sportDial.el.clientWidth || 220) * (h.time.length > 6 ? 0.17 : 0.22)}px`;
  time.classList.toggle('over', state === 'late');
}

// ---- Settings ----

function renderSettings(s) {
  const page = shell.pages.settings;
  const on = standalone() && s.subscribed && window.Notification?.permission === 'granted';
  const updated = s.day?.at ? tr('pwa_updated_at', { time: clockAt(s.day.at), pc: s.day.pc || s.pc || '' }) : tr('android_main_waiting_for_data_from_the_pc');
  page.innerHTML = `<h1>${tr('main_settings')}</h1>
    <div class="card">
      <div class="setting"><span class="badge">${icon('computer')}</span>
        <div class="grow"><div class="t">${esc(tr('pwa_connected_to', { pc: s.pc || '' }))}</div><div class="muted">${esc(updated)}</div></div></div>
      <div class="setting"><span class="badge">${icon('bell')}</span>
        <div class="grow"><div class="t">${tr('pwa_notifications')}</div>${on ? '' : `<div class="muted">${standalone() ? tr('pwa_the_end_of_breaks_and_segments') : tr('pwa_notifications_only_work_from_the')}</div>`}</div>
        ${on ? `<span class="chipon">${tr('pwa_notifications_are_on')}</span>` : standalone() ? `<button class="btn tonal" data-allow>${tr('pwa_allow_notifications')}</button>` : ''}</div>
    </div>
    <div class="row"><button class="btn text" id="repair">${icon('refresh')}${tr('meals_pair_again')}</button></div>`;
  page.querySelector('[data-allow]')?.addEventListener('click', subscribe);
  page.querySelector('#repair').onclick = () => {
    live?.close();
    localStorage.removeItem('cm');
    shell = null;
    pairScreen();
  };
}

// ---- pairing ----

function pairScreen(code = '', error = '') {
  nav.hidden = true;
  app.innerHTML = `<div class="single"><div class="brand"><img src="apple-touch-icon.png" alt=""><h1>ClockManage</h1></div>
    <h2>${tr('pwa_connect_to_clockmanage')}</h2>
    <div class="card"><p>${tr('pwa_on_the_pc_open_clockmanage_settings')}</p>
      <input id="code" class="code" value="${esc(code)}" placeholder="ABCD-EFGH" autocomplete="off" autocapitalize="characters" aria-label="${tr('pwa_pairing_code')}">
      <div class="row"><button class="btn" id="connect">${tr('pwa_connect')}</button></div>
      ${error ? `<p class="error">${esc(error)}</p>` : ''}</div></div>`;
  document.getElementById('connect').onclick = () => connect(document.getElementById('code').value);
}

async function connect(code) {
  if (!normalize(code)) return;
  app.querySelector('#connect').textContent = tr('pwa_waiting_for_the_pc');
  try {
    const topic = await pairTopic(code);
    const key = await pairKey(code);
    for (let tries = 0; tries < 20; tries++) {
      for (const m of (await poll(topic)).reverse()) {
        try {
          const link = await open(key, m.sealed);
          store({ link: { up: link.up, down: link.down, key: link.key }, vapid: link.vapid, pc: link.pc, subscribed: false });
          return render();
        } catch { /* someone else's message */ }
      }
      await new Promise((r) => setTimeout(r, 3000));
    }
    pairScreen(code, tr('pwa_the_code_didnt_work_check_it'));
  } catch (e) {
    pairScreen(code, tr('pwa_couldnt_send', { error: e.message }));
  }
}

async function sendSub(subscription) {
  const sub = subscription.toJSON();
  await send({ t: 'sub', sub: { endpoint: sub.endpoint, p256dh: sub.keys.p256dh, auth: sub.keys.auth } });
}

async function subscribe() {
  // The permission prompt must come straight from the tap.
  const perm = await Notification.requestPermission();
  if (perm !== 'granted') return toast(tr('pwa_notifications_are_off_turn_them'));
  try {
    const s = load();
    const reg = await navigator.serviceWorker.ready;
    await sendSub(await reg.pushManager.subscribe({ userVisibleOnly: true, applicationServerKey: unb64(s.vapid) }));
    const next = store({ subscribed: true });
    renderMeals(next);
    renderSettings(next);
  } catch (e) {
    toast(tr('pwa_couldnt_send', { error: e.message }));
  }
}

/** The PC has another address and reads the old one no more: sends again what it may have missed
 *  there, the subscription and a diet saved here. */
async function sendAgain() {
  const { link, moved, subscribed } = load();
  if (!moved) return;
  try {
    const sub = subscribed && await (await navigator.serviceWorker.ready).pushManager.getSubscription();
    if (sub) await sendSub(sub);
    // Only now: another one may have been saved meanwhile. It goes with the time it was saved at,
    // so it doesn't win over one saved while it is on its way.
    const { edit } = load();
    if (edit) await send({ t: 'diet', text: edit.text, at: edit.at });
    // Moved once more meanwhile: all of it goes there too.
    if (load().link?.up === link.up) store({ moved: false });
  } catch { /* with the next message from the PC */ }
}

// ---- what the PC sends ----

/** Applies one message from the PC (newer ones win); true when something to show changed. */
async function take(msg, time) {
  const s = load();
  const at = time * 1000;
  if (msg.t === 'day' && msg.day?.timeline && at >= (s.day?.at || 0)) {
    store({ day: { day: msg.day, meals: msg.meals === true, sport: msg.sport || null, pc: msg.pc || s.pc, theme: msg.theme || null, at, offset: msg.day.server_now - at } });
    if (msg.up && s.link && msg.up !== s.link.up) store({ link: { ...s.link, up: msg.up }, moved: true });
    if (msg.day.lang && msg.day.lang !== lang) {
      await setLang(msg.day.lang);
      store({ lang });
    }
    return true;
  }
  // The copy a push left has no time: the relay's is the whole one.
  if (msg.t === 'coach' && (time ? at >= (s.coach?.since || 0) : msg.at > (s.coach?.at || 0))) {
    store({ coach: { ...msg, since: at } });
    return true;
  }
  if (msg.t === 'diet' && msg.at > (s.diet?.at || 0)) {
    // While it still sends the diet that was edited here, the edit hasn't reached it.
    store({ diet: { text: msg.text, at: msg.at }, edit: msg.text === s.edit?.over ? s.edit : null });
    return true;
  }
  // The relay gives its last 12 hours again at every catch-up: an older word on the list that is here
  // than the last one taken would bring back what has changed since. The copy a push left has no time:
  // the relay's is the whole one.
  if (msg.t === 'picks' && msg.picks && (msg.picks.at > (picksNow?.at ?? -1) || (msg.picks.at === picksNow?.at && time >= (picksNow.since || 0)))) {
    if (time > (picksNow?.since || 0)) asked.clear(); // the same message again answers nothing
    keepPicks({ ...msg.picks, since: time }, picksNow?.marks);
    return true;
  }
  return false;
}

/** Shows what changed: the pages are built anew when the tabs or the language changed. */
function refresh() {
  const s = load();
  if (!s.link) return;
  if (!shell || shell.key !== `${tabs(s).map(([id]) => id).join()}|${lang}`) build(s);
  else renderAll(s);
}

/** Takes what the worker left while the page was closed or hidden: the list or the coach's word of a
 *  push, the end of a run, the wish to see Meals or the coach. */
async function look() {
  const [kept, said, over, meals, coach] = await Promise.all([cached('picks.json'), cached('coach.json'), left('over'), left('open'), left('coach')]);
  if (kept?.at > (picksNow?.at || 0)) picksNow = kept;
  if (said && await left('coach.json')) await take(said, 0);
  if (over) store({ pending: null });
  if (coach) sportTab = 'running';
  const to = meals ? 'meals' : coach ? 'sport' : null;
  if (to && !shell) tab = to;
  refresh();
  if (!to) return;
  // Meals was only just turned on: its page comes with the PC's day, which is still on its way.
  if (!shell?.pages[to]) await catchUp();
  // What the coach said stands on top.
  if (to === 'sport' && shell?.pages.sport) shell.pages.sport.scrollTop = 0;
  if (shell?.pages[to]) select(to);
}

/** Everything the PC sent in the last 12 hours (ntfy keeps that long). */
async function catchUp() {
  const s = load();
  if (!s.link) return;
  let changed = false;
  try {
    const key = unb64(s.link.key);
    for (const m of await poll(s.link.down)) {
      try { changed = (await take(await open(key, m.sealed), m.time)) || changed; } catch { /* not ours */ }
    }
  } catch { /* offline: keep the local copies */ }
  if (changed) refresh();
  sendAgain();
}

/** While the page is open new messages come at once. */
let live = null;
function listen() {
  const s = load();
  live?.close();
  live = null;
  if (!s.link || document.hidden || !window.EventSource) return;
  const key = unb64(s.link.key);
  const groups = new Map();
  live = new EventSource(`${NTFY}/${s.link.down}/sse`);
  live.onmessage = async (ev) => {
    let m = null;
    try { m = JSON.parse(ev.data); } catch { return; }
    const whole = addPart(groups, m);
    if (!whole) return;
    try { if (await take(await open(key, whole.sealed), whole.time)) refresh(); } catch { /* not ours */ }
    sendAgain();
  };
}

// The ring waves and the time runs while Today or Sport shows.
let lastTick = 0;
function frame(t) {
  if (shell && !document.hidden) {
    if (tab === 'today') shell.dial.draw(t);
    if (tab === 'sport') { shell.sportDial?.draw(t); if (shell.face?.canvas.isConnected) shell.face.draw(t); }
    if (t - lastTick > 500) { lastTick = t; tick(); }
  }
  requestAnimationFrame(frame);
}

async function render() {
  const s = load();
  const code = new URLSearchParams(location.search).get('pair');
  if (!s.link) {
    pairScreen(code || '');
    if (code) connect(code);
    return;
  }
  await look();
  catchUp();
  listen();
}

(async () => {
  await setLang(lang);
  if ('serviceWorker' in navigator) {
    navigator.serviceWorker.register('sw.js').catch(() => {});
    // A push about Meals came, or its notification was pressed.
    navigator.serviceWorker.addEventListener('message', () => {
      if (!load().link) return;
      look();
      catchUp();
    });
  }
  document.addEventListener('visibilitychange', () => {
    if (!load().link) return;
    if (document.hidden) { live?.close(); live = null; return; }
    look();
    catchUp();
    listen();
  });
  render();
  requestAnimationFrame(frame);
})();
