import { call, esc } from '../api.js';
import { icon, CHECK } from '../icons.js';
import { run, snack, menu, hm, WEEKDAYS, WEEKDAYS_FULL } from '../ui.js';
import { tr, LOCALE, dec } from '../i18n.js';

/** Ready diets: [id, name, text], built at render time so the texts are in the current language. */
function presets() {
  return [
    ['brain', tr('meals_max_for_the_brain'), tr('meals_goal_a_clear_steady_mind')],
    ['protein', tr('meals_brain_protein'), tr('meals_goal_plenty_of_protein_for')],
    ['light', tr('meals_brain_light'), tr('meals_goal_lose_weight_slowly_while')],
  ];
}

/** A price in minor units of its currency (ISO 4217: cents, kopecks; yen have none) for any
 *  currency a delivery service uses: 1390 EUR → 13,90 €, 54900 RUB → 549 ₽, 980 JPY → ¥980. */
function money(minor, currency) {
  const plain = () => dec((minor / 100).toFixed(2)) + (currency ? ` ${currency}` : '');
  if (!currency) return plain();
  for (const currencyDisplay of ['narrowSymbol', 'symbol']) {
    try {
      const digits = new Intl.NumberFormat('en', { style: 'currency', currency }).resolvedOptions().maximumFractionDigits;
      const v = minor / 10 ** digits;
      const shown = Number.isInteger(v) ? 0 : digits;
      return new Intl.NumberFormat(LOCALE, { style: 'currency', currency, currencyDisplay, minimumFractionDigits: shown, maximumFractionDigits: shown }).format(v);
    } catch { /* an old engine without narrowSymbol, or an unknown code */ }
  }
  return plain();
}

/** One food can be written two ways: "Greek yogurt" and "greek-yogurt", «Свёкла» and «свекла». */
const plainName = (name) => name.toLowerCase().replaceAll('ё', 'е').replace(/[^\p{L}\p{N}]/gu, '');
const has = (foods, name) => foods.some((f) => plainName(f) === plainName(name));

/** The no-break space keeps a dot off the start of a line. */
const facts = (...parts) => parts.filter(Boolean).join('\u00a0· ');
const priceOf = ({ price, currency, by_weight }) => (by_weight ? tr('meals_per_kg', { price: money(price, currency) }) : money(price, currency));
const timeOf = ({ closed, eta }) => (closed ? tr('meals_closed_now') : eta ? tr('meals_eta_min', { eta: eta.replace('-', '–') }) : '');
/** For sorting: the soonest first, then the ones without a time, then the closed ones. */
const wait = ({ closed, eta }) => (closed ? 1e6 : 0) + (parseInt(eta, 10) || 1e5);

const nameOf = ({ name, amount }) => `${esc(name)}${amount > 1 ? ` <span class="times">×${amount}</span>` : ''}`;
const shot = ({ pack, season }) => `<span class="shot">${pack.image ? `<img src="${esc(pack.image)}" alt="" loading="lazy">` : ''}${season ? icon('eco') : ''}</span>`;
const picOf = ({ image }) => (image ? `<img class="pic" src="${esc(image)}" alt="" loading="lazy">` : `<span class="pic">${icon('cart')}</span>`);
const storeName = ({ name, to_try }) => `<b><span>${esc(name)}</span>${to_try ? `<span class="tag">${tr('meals_to_try')}</span>` : ''}</b>`;
const openStore = ({ name, url }, look) => `<button class="btn ${look} interactive" data-open="${esc(url)}" aria-label="${tr('meals_open_store')}: ${esc(name)}">${icon('open')}${tr('meals_open_store')}</button>`;

/** A selector that finds "the same" control after a redraw. */
const keyOf = (el) => (el.id ? `#${el.id}` : [...el.attributes].filter((a) => a.name.startsWith('data-'))
  .map((a) => `[${a.name}="${CSS.escape(a.value)}"]`).join(''));

/** Gives `el` the children of `next` and touches only what differs: a field being typed in, a
 *  loaded photo and a focused button stay the same elements through a redraw. */
function patch(el, next) {
  const now = [...el.childNodes];
  const want = [...next.childNodes];
  want.forEach((b, i) => {
    const a = now[i];
    if (!a) el.append(b);
    else if (a.nodeName !== b.nodeName || a.id !== b.id) a.replaceWith(b);
    else if (a.nodeType === Node.TEXT_NODE) { if (a.data !== b.data) a.data = b.data; }
    else {
      // `style` is the user's: the height they gave the diet.
      for (const { name } of [...a.attributes]) if (name !== 'style' && !b.hasAttribute(name)) a.removeAttribute(name);
      for (const { name, value } of b.attributes) if (a.getAttribute(name) !== value) a.setAttribute(name, value);
      patch(a, b);
    }
  });
  now.slice(want.length).forEach((a) => a.remove());
}

/** What is typed and not saved yet, by the field's id, and the AI service just picked (`provider`):
 *  an unsaved diet waits here while another screen shows. */
const typed = {};

export function mountMeals(root, ctx) {
  let cfg = null;
  let st = null;
  let tab = null;
  let opened = null; // the store whose details show
  let details = false; // what the agent printed before it failed shows
  let asking = false;
  let finding = false;
  let menuOpen = false;
  const checking = new Set(); // the AI services that are looking at a key
  // A key typed and left unsaved doesn't outlive the screen.
  delete typed['api-key'];

  root.innerHTML = `<div id="meals"></div>`;
  const box = root.querySelector('#meals');
  ctx.setActions(`<button class="btn tonal interactive" data-top="new-list" disabled>${icon('cart')}${tr('meals_new_list')}</button>`);
  const newBtn = document.querySelector('[data-top="new-list"]');
  ctx.onAction = (e) => { if (e.target.closest('[data-top="new-list"]')) newList(); };

  const ready = () => cfg.meals.lat != null && cfg.meals.lon != null;
  const calm = () => matchMedia('(prefers-reduced-motion: reduce)').matches;
  const unsavedDiet = () => typed.diet != null && typed.diet !== cfg.meals.diet;
  /** The AI service on the screen: a picked one shows at once, the config has it a moment later. */
  const aiService = () => typed.provider ?? cfg.meals.provider;

  /** The agent is at work, or its last run failed. */
  function statusCard() {
    if (st.running) {
      return `<div class="surface"><div class="setting"><span class="badge spin">${icon('refresh')}</span>
        <div class="grow"><div class="t">${tr('meals_the_agent_is_making_a_new_list')}</div><div class="d">${tr('meals_usually_2_4_minutes_10_at')}</div></div></div></div>`;
    }
    const f = st.failed;
    return `<div class="surface"><div class="setting fold"><span class="badge">${icon('warning')}</span>
        <div class="grow"><div class="t">${esc(st.lines.failed)}</div><div class="d">${esc(f.text)}</div></div>
        <div class="hstack">${f.details ? `<button class="btn text interactive" id="details" aria-expanded="${details}">${tr('meals_details')}</button>` : ''}
          <button class="btn tonal interactive" id="again">${icon('refresh')}${tr('meals_try_again')}</button></div></div>
      ${details && f.details ? `<div class="setting col"><pre class="code">${esc(f.details)}</pre></div>` : ''}</div>`;
  }

  function listTab() {
    const { list, lines, running, failed } = st;
    const hint = ready() ? lines.note : tr('meals_set_the_address_first');
    // Without a list the hint may be the very reason the last run failed: it is said once.
    const status = `<div class="run-status" role="status">${running || (failed && (list || failed.text !== hint)) ? statusCard() : ''}</div>`;
    if (!list) {
      return status + (running ? '' : `<div class="surface"><div class="setting fold"><div class="grow"><div class="d">${esc(hint)}</div></div>
        ${ready() ? '' : `<button class="btn tonal interactive" data-tab="settings">${icon('settings')}${tr('main_settings')}</button>`}</div></div>`);
    }
    return `${status}<div class="groceries">${tab === 'foods' ? byFood() : byStore()}${lines.skipped ? `<p class="last">${esc(lines.skipped)}</p>` : ''}</div>`;
  }

  /** The stores come in the order they are shown in: the main one, the special shops, the others. */
  function byStore() {
    const [main, ...others] = st.list.stores;
    const open = st.list.stores.find((store) => store.slug === opened);
    const card = (store) => (store === open ? openedStore(store) : store === main ? mainStore(store, !open) : storeRow(store));
    const part = (title, about, stores) => (stores.length ? `<section><h3 class="why"><b>${title}</b> · ${about}</h3>
      <div class="surface">${stores.map(card).join('')}</div></section>` : '');
    return (st.covers_diet ? part(tr('meals_all_in_one_order'), tr('meals_covers_the_whole_diet'), [main])
      : part(tr('meals_the_main_store'), tr('meals_most_of_the_diet_in_one'), main ? [main] : []))
      + part(tr('meals_special_shops'), tr('meals_for_a_change_soonest_first'), others.filter((store) => store.special))
      + part(tr('meals_everyday_stores'), tr('meals_a_small_order_soonest_first'), others.filter((store) => !store.special));
  }

  /** The same products by what the diet asks for. */
  function byFood() {
    const stores = [...st.list.stores].sort((a, b) => wait(a) - wait(b));
    return st.list.groups.map((group) => {
      const foods = stores.flatMap((store) => store.items.filter((item) => item.group === group.name)
        .map((item) => product(item, 'food', `<span><b>${nameOf(item)}</b><small>${esc(store.name)}</small><small class="tnum">${esc(timeOf(store))}</small></span>`)));
      return foods.length ? `<section class="kinds"><div><h3>${esc(group.name)}</h3><p>${esc(group.why)}</p></div>
        <div class="surface"><div class="foods">${foods.join('')}</div></div></section>` : '';
    }).join('');
  }

  /** Why a food is on the list: one without words of its own is there for what its group is there for. */
  const whyOf = ({ why, group }) => why || st.list.groups.find((g) => g.name === group)?.why || '';

  /** A photo and a name; a press opens the product where it is sold. A tile has no name in a narrow window: its hint does. */
  const product = (item, cls, text = `<span class="name">${nameOf(item)}</span>`) => `<button class="${cls} interactive${has(st.have, item.name) ? ' have' : ''}" data-open="${esc(item.pack.url)}"
      data-tip="${esc(`${cls === 'tile' ? item.name : ''}\n${whyOf(item)}\n${facts(item.pack.title, priceOf(item.pack), item.season && tr('meals_in_season'))}`.trim())}">${shot(item)}${text}</button>`;

  /** The store itself: a press shows its details in place. The photo and the words are for narrow windows. */
  const who = (store) => `<button class="who interactive" data-pick="${esc(store.slug)}" aria-expanded="false">${picOf(store)}${storeName(store)}
      <span class="tnum">${esc(timeOf(store))}<span class="kind">${timeOf(store) && store.kind ? ' · ' : ''}${esc(store.kind)}</span></span>${words(store)}</button>`;
  const words = (store) => `<span class="words">${store.items.map(nameOf).join(', ')}</span>`;
  /** Beside a store's own button the chevron is for the mouse; alone it is also the keyboard's stop. */
  const chevron = (store, open) => `<button class="icon-btn interactive${open ? ' up' : ''}" data-pick="${esc(store.slug)}" ${open ? 'aria-expanded="true"' : 'tabindex="-1"'} aria-label="${esc(tr('meals_details_store', { store: store.name }))}">${icon('expand_more')}</button>`;
  const cardOf = (store, cls) => `data-store="${esc(store.slug)}" class="${cls}${store.closed ? ' closed' : ''}"`;

  const mainStore = (store, bright) => `<div ${cardOf(store, 'whole')}>${who(store)}<div class="do">${openStore(store, bright ? 'filled' : 'tonal')}${chevron(store)}</div>
      <div class="tiles">${store.items.map((item) => product(item, 'tile')).join('')}</div>${words(store)}</div>`;

  const storeRow = (store) => `<div ${cardOf(store, 'line')}>${who(store)}<div class="foods">${store.items.map((item) => product(item, 'food')).join('')}</div>${chevron(store)}</div>`;

  function openedStore(store) {
    const km = tr('meals_km_away', { km: dec(Math.round(store.km * 10) / 10) }).replace(' ', '\u00a0');
    return `<div ${cardOf(store, 'opened')}><div class="shead">${picOf(store)}<div class="who">${storeName(store)}<span class="tnum">${esc(facts(timeOf(store), km, store.kind))}</span></div>
        ${openStore(store, 'filled')}${chevron(store, true)}</div>${store.items.map(productLine).join('')}</div>`;
  }

  function productLine(item) {
    const { name, group, amount, season, pack } = item;
    const have = has(st.have, name);
    const tag = have ? tr('meals_at_home') : has(st.pins, name) ? tr('meals_every_list') : season ? tr('meals_in_season') : '';
    return `<div class="product${have ? ' have' : ''}">
        <button class="interactive" data-open="${esc(pack.url)}">${shot(item)}
          <span class="txt"><span class="nm"><b>${esc(name)}</b>${tag ? `<span class="tag">${tag}</span>` : ''}</span><span class="reason">${esc(whyOf(item))}</span><span>${esc(facts(plainName(group) !== plainName(name) && group, pack.title, priceOf(pack)))}</span></span><span class="tnum">${amount > 1 ? `×${amount}` : ''}</span></button>
        <button class="icon-btn sm interactive" data-more="${esc(name)}" aria-label="${tr('today_more')}: ${esc(name)}">${icon('more_horiz')}</button></div>`;
  }

  function settingsTab() {
    const m = cfg.meals;
    const diet = typed.diet ?? m.diet;
    const foods = (title, about, names, mark) => `<div class="setting col">${heading(title, about)}
            ${names.length ? `<div class="chips">${names.map((f) => `<span class="chip input removable">${esc(f)}<button class="x interactive" data-unmark="${mark}" data-food="${esc(f)}" aria-label="${tr('blocking_remove')} ${esc(f)}">${icon('close')}</button></span>`).join('')}</div>` : ''}</div>`;
    return `
      <section class="section">
        <h2>${tr('meals_shopping_list')}</h2>
        <p class="section-d">${tr('meals_the_agent_picks_what_your_diet')}</p>
        <div class="surface">
          <div class="setting fold"><div class="grow"><div class="t">${tr('meals_comes_on')}</div></div>
            <div class="chips" role="group" aria-label="${tr('meals_comes_on')}">${m.list_days.map((on, i) => `<button class="chip interactive" data-day="${i}" aria-pressed="${on}" aria-label="${WEEKDAYS_FULL[i]}">${on ? CHECK : ''}${WEEKDAYS[i]}</button>`).join('')}</div></div>
          <div class="setting fold"><div class="grow"><div class="t">${tr('meals_when')}</div><div class="d">${tr('meals_when_the_study_day_closes_on')}</div></div>
            <div class="field"><input type="time" id="list-time" aria-label="${tr('meals_when')}"></div></div>
          ${foods(tr('meals_on_every_list'), tr('meals_they_stay_from_list_to'), st.pins, 'pin')}
          ${foods(tr('meals_not_for_me'), tr('meals_never_offered_again'), st.never, 'never')}
        </div>
      </section>
      <section class="section">
        <h2>${tr('meals_delivery')}</h2>
        <div class="surface">
          ${st.services.length > 1 ? `<div class="setting fold"><div class="grow"><div class="t">${tr('meals_delivery_service')}</div></div>
            <div class="segmented" role="group">${st.services.map(([id, name]) => `<button class="interactive" data-service="${id}" aria-pressed="${m.service === id}">${CHECK}${esc(name)}</button>`).join('')}</div></div>` : ''}
          <div class="setting col"><div class="t">${tr('meals_address')}</div>
            <div class="hstack"><div class="field grow"><input id="addr" placeholder="${tr('meals_street_house_city')}" aria-label="${tr('meals_address')}"></div>
              <button class="btn tonal interactive" id="addr-find">${icon('search')}${tr('meals_find')}</button></div>
            <div class="about">${icon('pin', 's18')}<span>${ready() ? esc(tr('meals_found', { place: m.place || m.address })) : tr('meals_no_address_yet')}</span></div></div>
        </div>
      </section>
      <section class="section">
        <h2>${tr('meals_diet')}</h2>
        <p class="section-d">${tr('meals_in_your_own_words_rules_banned')}</p>
        <div class="surface">
          <div class="setting col"><div class="hstack"><span class="d">${tr('meals_ready_diets')}</span>${presets().map(([id, name, text]) => `<button class="chip interactive" data-preset="${id}" aria-pressed="${diet === text}">${esc(name)}</button>`).join('')}</div>
            <div class="field"><textarea id="diet" rows="8" spellcheck="false" aria-label="${tr('meals_diet')}"></textarea></div>
            ${unsavedDiet() ? `<div class="hstack"><button class="btn tonal interactive" id="diet-save">${icon('check')}${tr('meals_save_the_diet')}</button><button class="btn text interactive" id="diet-undo">${tr('ui_cancel')}</button></div>` : ''}</div>
        </div>
      </section>
      <section class="section">
        <h2>${tr('meals_iphone')}</h2>
        <div class="surface">
          <div class="setting"><span class="badge">${icon('phone')}</span>
            <div class="grow"><div class="t">${st.paired ? tr('meals_iphone_connected') : tr('meals_no_iphone_yet')}</div><div class="d">${tr('meals_new_lists_also_come_as')}</div></div></div>
        </div>
      </section>
      <section class="section">
        <h2>${tr('meals_agent')}</h2>
        <p class="section-d">${tr('meals_the_agent_looks_in_the_stores')}</p>
        <div class="surface">
          <div class="setting fold"><div class="grow"><div class="t">${tr('meals_who_makes_the_list')}</div></div>
            <div class="segmented" role="group">${[['claude', tr('meals_claude_code')], ['api', tr('meals_api_key')], ['custom', tr('meals_custom_command')]].map(([v, l]) =>
              `<button class="interactive" data-agent="${v}" aria-pressed="${m.agent === v}">${CHECK}${l}</button>`).join('')}</div></div>
          ${m.agent === 'api' ? ownModel() : m.agent === 'custom'
            ? `<div class="setting col">${agentField('agent-cmd', tr('meals_custom_command'), 'codex exec --skip-git-repo-check -')}
                <div class="d">${tr('meals_the_task_comes_on_stdin', { url: '<code>{mcp_url}</code>', config: '<code>{mcp_config}</code>' })}</div></div>`
            : `<div class="setting"><span class="badge">${icon(st.claude ? 'check' : 'warning')}</span><div class="grow"><div class="d">${st.claude
              ? tr('meals_found_it_runs_on_its_own', { path: `<code>${esc(st.claude)}</code>` })
              : tr('meals_claude_code_isnt_found_install_it')}</div></div></div>`}
        </div>
      </section>`;
  }

  const agentField = (id, label, hint) => `<div class="field"><input id="${id}" class="mono" autocomplete="off" spellcheck="false" placeholder="${esc(hint)}" aria-label="${label}"></div>`;
  const heading = (title, about) => `<div class="grow"><div class="t">${title}</div><div class="d">${about}</div></div>`;

  /** The language model the app asks by itself: whose it is, which one, and the user's key, which
   *  lives only in its field until the service has accepted it. */
  function ownModel() {
    const { api_url } = cfg.meals;
    const [service, saved] = st.providers.find(([p]) => p.id === aiService());
    const checkingKey = checking.has(service.id);
    const own = !service.name; // a service of the user's own choice
    const chips = st.providers.map(([p]) => `<button class="chip interactive" data-provider="${p.id}" aria-pressed="${p === service}">${p === service ? CHECK : ''}${esc(p.name || tr('meals_other'))}</button>`).join('');
    const title = tr('meals_api_key');
    const key = saved
      ? `<div class="setting fold">${heading(title, tr('meals_saved_it_stays_on_this', { service: esc(own ? api_url : service.name) }))}
          <button class="btn tonal interactive" id="key-remove" ${checkingKey ? 'disabled' : ''}>${icon('delete')}${tr('meals_remove_the_key')}</button></div>`
      : `<div class="setting col"><div class="hstack">${heading(title, own ? tr('meals_it_goes_only_to_this_address') : tr('meals_it_stays_on_this_pc', { service: esc(service.name) }))}
            ${own ? '' : `<button class="btn text interactive" data-open="${esc(service.key_page)}">${icon('open')}${tr('meals_create_a_key')}</button>`}</div>
          <div class="hstack"><div class="field grow"><input type="password" id="api-key" class="mono" autocomplete="off" spellcheck="false" placeholder="${tr('meals_paste_the_key_here')}" aria-label="${title}" ${checkingKey ? 'readonly' : ''}></div>
            <button class="btn tonal interactive" id="key-save" ${checkingKey || !typed['api-key']?.trim() ? 'disabled' : ''}>${icon('check')}${checkingKey ? tr('meals_checking_the_key') : tr('meals_check_and_save')}</button></div></div>`;
    return `<div class="setting col">${heading(tr('meals_ai_service'), tr('meals_clockmanage_makes_the_list_itself'))}
          <div class="chips" role="group" aria-label="${tr('meals_ai_service')}">${chips}</div></div>
        ${own ? `<div class="setting col">${heading(tr('meals_api_address'), tr('meals_any_service_that_works_like'))}${agentField('api-url', tr('meals_api_address'), 'https://api.x.ai/v1')}</div>` : ''}
        <div class="setting col">${heading(tr('meals_model'), own ? tr('meals_its_name_as_the_service') : tr('meals_leave_it_empty_for', { model: `<code>${esc(service.model)}</code>` }))}
          ${agentField('model', tr('meals_model'), service.model)}</div>
        ${key}`;
  }

  /** The store `stays` keeps its place on the screen, whatever changes above it. */
  function render(stays = opened) {
    // A row stays where its open menu hangs: what changed meanwhile shows when the menu closes.
    if (!cfg || !st || menuOpen) return;
    // Without an address there is nothing to make a list from: open on Settings. Chosen once, so
    // that saving the address doesn't switch the tab.
    tab ??= ready() ? 'stores' : 'settings';
    newBtn.disabled = asking || st.running;
    const next = document.createElement('template');
    const settings = tab === 'settings';
    next.innerHTML = `<div class="meals-top"><div class="segmented" role="tablist">
        ${[['stores', tr('meals_stores')], ['foods', tr('meals_foods')], ['settings', tr('main_settings')]].map(([id, l]) =>
          `<button class="interactive" data-tab="${id}" role="tab" aria-selected="${tab === id}" aria-pressed="${tab === id}">${CHECK}${l}</button>`).join('')}
      </div>${st.list && !settings ? `<div><h2>${esc(st.lines.title)}</h2><p>${esc(st.lines.note)}</p></div>` : ''}</div>
      <div id="meals-${tab}" role="tabpanel"${settings ? ' class="readable"' : ''}>${settings ? settingsTab() : listTab()}</div>`;
    const dots = () => [...box.querySelectorAll('[data-more]')];
    const focused = document.activeElement;
    const key = box.contains(focused) && keyOf(focused);
    const at = dots().indexOf(focused);
    const card = () => box.querySelector(`[data-store="${CSS.escape(stays || '')}"]`)?.getBoundingClientRect().top;
    const top = card();
    patch(box, next.content);
    root.scrollTop += card() - top || 0;
    // At an end of the list there is nothing to scroll: it glides to its place instead of jumping.
    const left = top - card();
    if (Math.abs(left) > 1 && !calm()) box.animate([{ transform: `translateY(${left}px)` }, { transform: 'none' }], { duration: 300, easing: 'cubic-bezier(.2, 0, 0, 1)' });
    const m = cfg.meals;
    const saved = { diet: m.diet, addr: m.address, 'list-time': hm(m.list_min), 'agent-cmd': m.agent_cmd, model: m.models[aiService()], 'api-url': m.api_url };
    box.querySelectorAll('input, textarea').forEach((el) => {
      const text = typed[el.id] ?? saved[el.id] ?? '';
      if (el.value !== text) el.value = text;
    });
    // The focus follows its product; one that is gone leaves it to the next.
    if (key && !document.activeElement.matches(key)) (box.querySelector(key) || dots()[Math.min(at, dots().length - 1)])?.focus({ preventScroll: true });
  }

  function go(to) {
    tab = to;
    opened = null;
    render();
    root.scrollTop = 0;
  }

  /** Shows a store's details in place of its row, or puts the row back. */
  function toggle(slug) {
    opened = opened === slug ? null : slug;
    render(slug);
    const card = box.querySelector(`[data-store="${CSS.escape(slug)}"]`);
    card.querySelector('[data-pick]').focus({ preventScroll: true });
    // What doesn't fit below slides in.
    if (!box.getAnimations().length) card.scrollIntoView({ block: 'nearest', behavior: calm() ? 'auto' : 'smooth' });
  }

  function onKey(e) {
    if (!box.isConnected) document.removeEventListener('keydown', onKey);
    // An open menu or dialog closes first.
    else if (e.key === 'Escape' && !e.defaultPrevented && !e.target.closest('dialog') && box.querySelector('.opened')) toggle(opened);
  }
  document.addEventListener('keydown', onKey);

  /** One at a time: a save goes on top of the one before, and no older config comes after it. */
  let queue = Promise.resolve();
  const inTurn = (job) => { queue = queue.then(job).catch(console.warn); };

  /** `text` is what the save makes of the field `id`; typed on since, the field keeps the newer. */
  function save(mut, okText, id, text = typed[id]) {
    inTurn(async () => {
      const saved = await run(async () => {
        // The newest: the snackbar can save the diet when this screen is gone and `cfg` is old.
        const next = await call('get_config');
        mut(next.meals);
        return call('save_config', { cfg: next });
      });
      if (saved) {
        cfg = saved;
        if (typed[id] === text) delete typed[id];
        if (okText) snack(okText);
      }
      render();
    });
  }

  function saveDiet() {
    const text = typed.diet;
    if (text != null) save((m) => { m.diet = text.trim(); }, tr('meals_the_diet_was_updated'), 'diet');
  }

  async function newList() {
    if (asking || st.running) return;
    // The agent reads the saved diet: a list by another one than on the screen would be a surprise.
    if (unsavedDiet()) {
      snack(tr('meals_the_diet_has_changes_that'), 10000, { label: tr('meals_save_the_diet'), run: saveDiet });
      return;
    }
    asking = true;
    details = false;
    if (ready()) go(tab === 'foods' ? tab : 'stores');
    else render();
    await run(() => call('meals_new_list'));
    asking = false;
    refresh();
  }

  async function findAddress() {
    const text = box.querySelector('#addr').value;
    const address = text.trim();
    if (!address || finding) return;
    finding = true;
    const r = await run(() => call('meals_geocode', { address }), box.querySelector('#addr-find'));
    finding = false;
    if (r) save((m) => { Object.assign(m, { address, place: r.label, lat: r.lat, lon: r.lon }); }, r.label, 'addr', text);
  }

  /** Waits for the service to accept the key; an empty one removes the saved key. */
  async function setKey(key) {
    const provider = aiService();
    if (checking.has(provider)) return;
    checking.add(provider);
    const url = typed['api-url']?.trim();
    render();
    await queue; // the key is checked with the model and at the address on the screen
    const done = await run(() => {
      // An address that was refused isn't saved: the key must not go to the one before it.
      if (key && url != null && url !== cfg.meals.api_url) throw tr('meals_the_address_starts_with_https');
      return call('meals_set_key', { provider, key });
    });
    checking.delete(provider);
    if (done) {
      // Meanwhile the key of another service may have been typed.
      if (typed['api-key']?.trim() === key) delete typed['api-key'];
      snack(done);
    }
    await refresh();
    // The pressed button is gone or was off meanwhile. Not to "Remove the key": a second Enter would press it.
    if (document.activeElement === document.body) (box.querySelector('#api-key') || box.querySelector('[data-provider][aria-pressed="true"]'))?.focus({ preventScroll: true });
  }
  const saveKey = () => { if (typed['api-key']?.trim()) setKey(typed['api-key'].trim()); };

  /** The time and the agent's settings save when the field is left or on Enter: Chromium reports a
   *  time after every typed digit. */
  function commit({ id, value }) {
    if (!(id in typed)) return;
    const setting = { 'agent-cmd': 'agent_cmd', 'api-url': 'api_url' }[id];
    if (setting) save((m) => { m[setting] = value.trim(); }, '', id);
    const provider = aiService();
    if (id === 'model') save((m) => { m.models[provider] = value.trim(); }, '', id);
    if (id !== 'list-time') return;
    const [h, min] = value.split(':').map(Number);
    if (value) save((m) => { m.list_min = h * 60 + min; }, '', id);
    else { delete typed[id]; render(); }
  }

  /** The ⋯ menu of a product: what the next lists do with this food, and its name to copy. */
  async function more(b, name) {
    const item = st.list.stores.flatMap((s) => s.items).find((i) => i.name === name);
    const have = has(st.have, name);
    const pinned = has(st.pins, name);
    menuOpen = true;
    const picked = await menu(b, [
      { value: 'have', label: tr('meals_i_have_it'), sub: tr('meals_skip_it_on_the_next_list'), icon: icon('home'), selected: have },
      { value: 'pin', label: tr('meals_on_every_list'), sub: tr('meals_keep_it_from_list_to'), icon: icon('push_pin'), selected: pinned },
      { value: 'never', label: tr('meals_not_for_me'), sub: tr('meals_never_offer_it_again'), icon: icon('block') },
      { value: 'another', label: tr('meals_find_another_in_this_store'), sub: item.others.length ? '' : tr('meals_nothing_like_it_here'), icon: icon('search'), disabled: !item.others.length },
      '-',
      { value: 'copy', label: tr('meals_copy_name'), icon: icon('copy') },
    ]);
    menuOpen = false;
    b.focus({ preventScroll: true });
    render();
    const mark = (kind, on) => call('meals_mark', { name, mark: kind, on });
    if (picked === 'have') run(() => mark('have', !have));
    else if (picked === 'pin') run(() => mark('pin', !pinned));
    else if (picked === 'never') {
      run(async () => {
        await mark('never', true);
        snack(tr('meals_wont_be_offered_again', { name }), 10000, { label: tr('blocking_undo'), run: () => run(async () => {
          await mark('never', false);
          // "Not for me" ended the other marks: they come back with it.
          if (have) await mark('have', true);
          if (pinned) await mark('pin', true);
          snack(tr('meals_is_back_on_the_list', { name }));
        }) });
      });
    } else if (picked === 'another') {
      const title = await run(() => call('meals_another', { name }));
      if (title) snack(tr('meals_swapped_for', { title }));
    } else if (picked === 'copy') {
      try { await navigator.clipboard.writeText(name); snack(tr('meals_copied', { name })); } catch { snack(tr('log_couldnt_copy')); }
    }
  }

  // A photo that didn't load gives way to an empty one: its plain square, no broken-picture sign.
  box.addEventListener('error', (e) => { e.target.src = 'data:image/svg+xml,<svg xmlns="http://www.w3.org/2000/svg"/>'; }, true);
  box.addEventListener('input', (e) => {
    typed[e.target.id] = e.target.value;
    render();
  });
  box.addEventListener('focusout', (e) => commit(e.target));
  box.addEventListener('keydown', (e) => {
    if (e.key !== 'Enter') return;
    if (e.target.id === 'addr') findAddress();
    else if (e.target.id === 'api-key') saveKey();
    else commit(e.target);
  });
  box.addEventListener('click', (e) => {
    const b = e.target.closest('button');
    if (!b) return;
    // Read now: by the time a queued save runs, a redraw may have made another button of this one.
    const { tab: to, open, pick, more: food, day, unmark, food: marked, service, agent, provider, preset } = b.dataset;
    // A double click opens a product or a store once, and doesn't press what moved into the place.
    if (e.detail > 1 && (open || pick || unmark || agent)) return;
    if (to) go(to);
    else if (open) run(() => call('open_url', { url: open }), b);
    else if (pick) toggle(pick);
    else if (food) more(b, food);
    else if (day) save((m) => { m.list_days[day] = !m.list_days[day]; });
    else if (unmark) run(() => call('meals_mark', { name: marked, mark: unmark, on: false }));
    else if (service) save((m) => { m.service = service; });
    else if (agent) save((m) => { m.agent = agent; });
    else if (provider && provider !== aiService()) {
      // Another service has a model and a key of its own, to be typed at once.
      ['model', 'api-url', 'api-key'].forEach((id) => delete typed[id]);
      typed.provider = provider;
      render();
      save((m) => { m.provider = provider; }, '', 'provider');
    }
    else if (preset) {
      typed.diet = presets().find(([id]) => id === preset)[2];
      render();
    } else if (b.id === 'details') {
      details = !details;
      render();
    } else if (b.id === 'again') newList();
    else if (b.id === 'addr-find') findAddress();
    else if (b.id === 'key-save') saveKey();
    else if (b.id === 'key-remove') setKey('');
    else if (b.id === 'diet-save') saveDiet();
    else if (b.id === 'diet-undo') {
      delete typed.diet;
      render();
    }
  });

  let asked = 0;
  async function refresh() {
    const n = ++asked;
    const next = await run(() => call('meals_state'));
    // The answers can come out of order: only the last one counts.
    if (next && n === asked) st = next;
    render();
  }
  const reload = () => inTurn(async () => {
    cfg = await run(() => call('get_config')) || cfg;
    refresh();
  });
  reload();

  return {
    show() { call('meals_refresh'); },
    update() {},
    config: reload,
    meals: refresh,
    iphone: refresh,
  };
}
