import { call, on, esc, mmss, installRipples } from './api.js';
import { applyTheme } from './theme.js';
import { doodle, play } from './doodles.js';
import { icon } from './icons.js';
import { tr, followLang } from './i18n.js';

const stage = document.getElementById('stage');
const scrim = document.getElementById('scrim');
let hideTimer = 0;
let stopBoil = () => {};
let current = null;
let lastView = null;
// The alarm pops up over whatever the user is doing: a click or Enter that was meant for the
// window underneath must not press "Начать часть" the instant it appears.
const ARM_MS = 900;
let armedAt = 0;

installRipples();
document.title = tr('overlay_clockmanage_alarm');

const ART_CLASS = { await: 'ringing', wake: 'ringing', break: 'steaming', segment: 'steaming', access: 'locking', nope: 'wagging' };

function render(p) {
  current = p;
  clearTimeout(hideTimer);
  stopBoil();
  const passive = !!p.passive;
  scrim.className = `scrim ${passive ? 'soft' : 'full'}${p.kind === 'wake' ? ' alarm' : ''}`;
  const center = p.kind === 'nope';
  stage.classList.toggle('top', passive && !center);
  requestAnimationFrame(() => scrim.classList.add('show'));

  const actions = [];
  if (p.kind === 'wake') {
    // Only "Встал" stops the alarm: no "hide", no Escape.
    actions.push(`<button class="btn filled xl interactive" data-act="end_segment">${icon('alarm')}${esc(p.action || tr('app_im_up'))}</button>`);
  } else if (p.kind === 'prep') {
    // Getting ready is over: the nap starts from "Лёг", never by itself.
    actions.push(`<button class="btn filled xl interactive" data-act="lay_down">${icon('bed')}${esc(p.action || tr('app_in_bed'))}</button>`);
    actions.push(`<button class="btn text lg interactive" data-act="hide">${tr('overlay_a_couple_more_minutes')}</button>`);
  } else if (p.kind === 'segment') {
    actions.push(`<button class="btn filled xl interactive" data-act="end_segment">${icon('check')}${esc(p.action || tr('overlay_done'))}</button>`);
    actions.push(`<button class="btn text lg interactive" data-act="hide">${tr('overlay_a_bit_longer')}</button>`);
  } else if (p.kind === 'ask') {
    (p.types || []).forEach((t) => actions.push(`<button class="btn tonal lg interactive" data-act="seg" data-name="${esc(t.name)}">${esc(t.name)} · ${t.minutes} ${tr('overlay_min')}</button>`));
    actions.push(`<button class="btn text lg interactive" data-act="hide">${tr('view_break')}</button>`);
  } else if (p.ask_note) {
    actions.push(`<button class="btn filled lg interactive" data-act="note">${icon('check')}${tr('overlay_save')}</button>`);
    actions.push(`<button class="btn text lg interactive" data-act="skip">${tr('overlay_skip')}</button>`);
  } else if (p.kind === 'await') {
    actions.push(`<button class="btn filled xl interactive" data-act="start">${icon('play')}${esc(p.action || tr('overlay_start'))}</button>`);
    // A walk that just ended by itself: ten more minutes from now.
    if (p.extend) actions.push(`<button class="btn tonal lg interactive" data-act="extend">${icon('add')}${tr('today_plus_min', { min: 10 })}</button>`);
    actions.push(`<button class="btn text lg interactive" data-act="hide">${tr('overlay_hide_for_a_minute')}</button>`);
  } else if (!passive) {
    actions.push(`<button class="btn filled lg interactive" data-act="hide">${icon('check')}${tr('overlay_got_it')}</button>`);
  }

  stage.innerHTML = `
    <section class="card ${center ? 'bubble' : passive ? 'passive' : ''}" data-kind="${esc(p.kind)}" role="${passive ? 'status' : 'alertdialog'}" aria-labelledby="ov-title">
      <div class="art ${ART_CLASS[p.kind] || ''}">${doodle(p.kind, center ? 200 : passive ? 112 : 260)}</div>
      <h1 id="ov-title">${esc(p.title)}</h1>
      ${p.text ? `<p class="sub">${esc(p.text)}</p>` : ''}
      ${p.kind === 'await' ? '<p class="waiting tnum" id="waiting"></p>' : ''}
      ${p.note ? `<p class="note">${esc(p.note)}</p>` : ''}
      ${p.ask_note ? `<div class="field note-field"><label for="ov-note">${tr('overlay_what_was_boring_what_distracted_you')}</label>
        <input id="ov-note" maxlength="300" autocomplete="off" spellcheck="true"></div>` : ''}
      ${actions.length ? `<div class="actions">${actions.join('')}</div>` : ''}
      ${p.preview ? `<p class="preview">${tr('overlay_preview_this_is_how_the_alert')}</p>` : ''}
    </section>`;
  const card = stage.firstElementChild;
  [...card.children].forEach((el, i) => el.style.setProperty('--i', i));
  requestAnimationFrame(() => card.classList.add('in'));
  stopBoil = play(stage, { extraMs: { await: 3600, break: 1800 }[p.kind] ?? 1200, jitter: p.kind !== 'nope' });
  updateWaiting();
  armedAt = performance.now() + ARM_MS;
  const primary = stage.querySelector('#ov-note') || stage.querySelector('[data-act="start"]') || stage.querySelector('[data-act="hide"]');
  if (primary && !passive) setTimeout(() => primary.focus({ preventScroll: true }), ARM_MS);
  if (passive) hideTimer = setTimeout(hide, p.auto_hide_ms || 5000);
}

function hide() {
  clearTimeout(hideTimer);
  stopBoil();
  const card = stage.firstElementChild;
  scrim.classList.remove('show');
  if (card) {
    card.classList.remove('in');
    card.classList.add('out');
  }
  setTimeout(() => {
    stage.innerHTML = '';
    current = null;
    call('hide_overlay');
  }, 230);
}

function updateWaiting() {
  const el = document.getElementById('waiting');
  if (!el || !lastView) return;
  const ms = lastView.phase.kind === 'await' ? lastView.phase.waiting_ms : 0;
  el.textContent = ms > 5000
    ? tr('overlay_waiting_this_doesnt_count_as_study', { ms: mmss(ms) })
    : tr('overlay_the_lock_stays_on_until_you');
}

stage.addEventListener('click', async (e) => {
  const b = e.target.closest('[data-act]');
  if (!b) return;
  if (performance.now() < armedAt) return;
  if (['end_segment', 'seg', 'lay_down', 'extend'].includes(b.dataset.act)) {
    b.setAttribute('aria-busy', 'true');
    try {
      if (!current?.preview && !current?.demo) {
        if (b.dataset.act === 'seg') await call('start_segments', { items: [{ name: b.dataset.name }] });
        else if (b.dataset.act === 'extend') await call('extend_ended', { minutes: 10 });
        else if (b.dataset.act === 'lay_down') await call('lay_down');
        else await call('end_segment');
      }
    } catch (err) {
      console.warn(err);
    }
    hide();
  } else if (b.dataset.act === 'note' || b.dataset.act === 'skip') {
    await saveNote(b.dataset.act === 'note' ? document.getElementById('ov-note')?.value : null);
  } else if (b.dataset.act === 'start') {
    b.setAttribute('aria-busy', 'true');
    try {
      if (!current?.preview) await call('start_next', { expect: 'await' });
    } catch (err) {
      console.warn(err);
    }
    hide();
  } else {
    hide();
  }
});

async function saveNote(text) {
  if (!current?.preview && !current?.demo) {
    try {
      await call('set_block_note', { block: current.block, note: text?.trim() ? text : null });
    } catch (err) {
      console.warn(err);
    }
  }
  hide();
}

window.addEventListener('keydown', (e) => {
  if (!current || current.passive) return;
  if (e.key === 'Enter' && e.target.id === 'ov-note' && performance.now() >= armedAt) { e.preventDefault(); saveNote(e.target.value); return; }
  // Escape only hides the card: the line still waits on the "Сегодня" screen.
  if (e.key === 'Escape' && current.kind !== 'wake') hide();
});

on('overlay', (p) => render(p));
on('state', (s) => {
  followLang(s.meta.lang);
  lastView = s.view;
  applyTheme({ seed: s.meta.seed, mode: s.meta.theme_mode, variant: s.meta.variant });
  updateWaiting();
  // Started from elsewhere (tray, mini window) — the alarm is no longer relevant.
  if (current?.kind === 'await' && !current.preview && !current.demo && s.view.phase.kind !== 'await') hide();
  if (['wake', 'segment'].includes(current?.kind) && !current.preview && !current.demo && s.view.phase.kind !== 'segment') hide();
  if (current?.kind === 'prep' && !current.preview && !current.demo && !s.view.phase.prep) hide();
});

(async () => {
  const s = await call('get_state');
  followLang(s.meta.lang);
  lastView = s.view;
  applyTheme({ seed: s.meta.seed, mode: s.meta.theme_mode, variant: s.meta.variant });
  const p = await call('get_overlay');
  const q = new URLSearchParams(location.search).get('demo');
  if (q) render(await (await import('./mock.js')).overlayDemo(q));
  else if (p && window.__TAURI__) render(p);
})();
