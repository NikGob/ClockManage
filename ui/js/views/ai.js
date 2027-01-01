// Settings → AI: who does what the app has for an AI, and the user's own API key.
import { call, esc } from '../api.js';
import { icon, CHECK } from '../icons.js';
import { run, snack } from '../ui.js';
import { tr } from '../i18n.js';

const AGENTS = [['claude', tr('meals_claude_code')], ['api', tr('meals_api_key')], ['custom', tr('meals_custom_command')]];

/** A part of Settings: `get()` is its config, `save(change)` saves it, `render()` draws it again,
 *  `seg` is its segmented control. */
export function aiSettings({ get, save, render, seg }) {
  let st = null; // where Claude Code is and which services have a key
  // What is typed and not saved yet: Settings is drawn again meanwhile. A key lives only here until
  // its service has accepted it.
  let typed = {};
  let saving = Promise.resolve();
  const checking = new Set(); // the services that are looking at a key

  const saved = (id) => ({ 'ai-cmd': get().ai.agent_cmd, 'ai-url': get().ai.api_url, 'ai-model': get().ai.models[get().ai.provider] })[id] ?? '';
  const field = (id, label, hint) => `<div class="field"><input id="${id}" class="mono" value="${esc(typed[id] ?? saved(id))}" autocomplete="off" spellcheck="false" placeholder="${esc(hint)}" aria-label="${label}"></div>`;
  const heading = (title, about) => `<div class="grow"><div class="t">${title}</div><div class="d">${about}</div></div>`;

  /** The language model the app asks by itself: whose it is, which one, and the key. */
  function ownModel() {
    const { provider, api_url } = get().ai;
    const [service, hasKey] = st.providers.find(([p]) => p.id === provider);
    const busy = checking.has(service.id);
    const own = !service.name; // a service of the user's own choice
    const chips = st.providers.map(([p]) => `<button class="chip interactive" data-provider="${p.id}" aria-pressed="${p === service}">${p === service ? CHECK : ''}${esc(p.name || tr('meals_other'))}</button>`).join('');
    const title = tr('meals_api_key');
    const key = hasKey
      ? `<div class="setting fold">${heading(title, tr('meals_saved_it_stays_on_this', { service: esc(own ? api_url : service.name) }))}
          <button class="btn tonal interactive" id="ai-key-remove" ${busy ? 'disabled' : ''}>${icon('delete')}${tr('meals_remove_the_key')}</button></div>`
      : `<div class="setting col"><div class="hstack">${heading(title, own ? tr('meals_it_goes_only_to_this_address') : tr('meals_it_stays_on_this_pc', { service: esc(service.name) }))}
            ${own ? '' : `<button class="btn text interactive" data-open="${esc(service.key_page)}">${icon('open')}${tr('meals_create_a_key')}</button>`}</div>
          <div class="hstack"><div class="field grow"><input type="password" id="ai-key" class="mono" value="${esc(typed['ai-key'] ?? '')}" autocomplete="off" spellcheck="false" placeholder="${tr('meals_paste_the_key_here')}" aria-label="${title}" ${busy ? 'readonly' : ''}></div>
            <button class="btn tonal interactive" id="ai-key-save" ${busy || !typed['ai-key']?.trim() ? 'disabled' : ''}>${icon('check')}${busy ? tr('meals_checking_the_key') : tr('meals_check_and_save')}</button></div></div>`;
    return `<div class="setting col">${heading(tr('meals_ai_service'), tr('ai_clockmanage_asks_the_service_itself'))}
          <div class="chips" role="group" aria-label="${tr('meals_ai_service')}">${chips}</div></div>
        ${own ? `<div class="setting col">${heading(tr('meals_api_address'), tr('meals_any_service_that_works_like'))}${field('ai-url', tr('meals_api_address'), 'https://api.x.ai/v1')}</div>` : ''}
        <div class="setting col">${heading(tr('meals_model'), own ? tr('meals_its_name_as_the_service') : tr('meals_leave_it_empty_for', { model: `<code>${esc(service.model)}</code>` }))}
          ${field('ai-model', tr('meals_model'), service.model)}</div>
        ${key}`;
  }

  function html() {
    if (!st) return '';
    const { agent } = get().ai;
    return `<section class="section" id="ai">
        <h2>${tr('settings_ai')}</h2>
        <p class="section-d">${tr('settings_it_makes_the_shopping_lists')}</p>
        <div class="surface">
          <div class="setting fold"><div class="grow"><div class="t">${tr('settings_who_does_the_work')}</div></div>${seg('ai', agent, AGENTS)}</div>
          ${agent === 'api' ? ownModel() : agent === 'custom'
            ? `<div class="setting col">${field('ai-cmd', tr('meals_custom_command'), 'codex exec --skip-git-repo-check -')}
                <div class="d">${tr('meals_the_task_comes_on_stdin', { url: '<code>{mcp_url}</code>', config: '<code>{mcp_config}</code>' })}</div></div>`
            : `<div class="setting"><span class="badge">${icon(st.claude ? 'check' : 'warning')}</span><div class="grow"><div class="d">${st.claude
              ? tr('meals_found_it_runs_on_its_own', { path: `<code>${esc(st.claude)}</code>` })
              : tr('meals_claude_code_isnt_found_install_it')}</div></div></div>`}
        </div>
      </section>`;
  }

  /** A field saves when it is left or on Enter. Typed on since, it keeps the newer text. */
  function commit({ id, value }) {
    if (!(id in typed) || id === 'ai-key') return;
    const { provider } = get().ai;
    saving = save((c) => {
      if (id === 'ai-model') c.ai.models[provider] = value.trim();
      else c.ai[{ 'ai-cmd': 'agent_cmd', 'ai-url': 'api_url' }[id]] = value.trim();
    }).then((ok) => {
      if (ok && typed[id] === value) delete typed[id];
    });
  }

  /** Waits for the service to accept the key; an empty one removes the saved key. */
  async function setKey(key) {
    const { provider } = get().ai;
    if (checking.has(provider)) return;
    checking.add(provider);
    render();
    await saving; // the key is checked with the model and at the address on the screen
    const done = await run(() => {
      // An address that was refused isn't saved: the key must not go to the one before it.
      if (key && typed['ai-url'] != null && typed['ai-url'].trim() !== get().ai.api_url) throw tr('meals_the_address_starts_with_https');
      return call('ai_set_key', { provider, key });
    });
    checking.delete(provider);
    if (done) {
      // Meanwhile the key of another service may have been typed.
      if (typed['ai-key']?.trim() === key) delete typed['ai-key'];
      snack(done);
    }
    await refresh();
    // The pressed button is gone or was off meanwhile. Not to "Remove the key": a second Enter would press it.
    if (document.activeElement === document.body) document.querySelector('#ai-key, [data-provider][aria-pressed="true"]')?.focus({ preventScroll: true });
  }
  const saveKey = () => { if (typed['ai-key']?.trim()) setKey(typed['ai-key'].trim()); };

  async function refresh() {
    st = await call('ai_state');
    render();
  }

  return {
    html,
    refresh,
    commit,
    load: async () => { st = await call('ai_state'); },
    input({ id, value }) {
      if (!id.startsWith('ai-')) return;
      typed[id] = value;
      const check = document.querySelector('#ai-key-save');
      if (id === 'ai-key' && check) check.disabled = !value.trim();
    },
    enter(el) {
      if (el.id === 'ai-key') saveKey();
      else commit(el);
    },
    /** True when the button was one of these. */
    click(b, e) {
      const { provider, open } = b.dataset;
      if (b.id === 'ai-key-save') saveKey();
      else if (b.id === 'ai-key-remove') setKey('');
      // A double click must not press what moved into the place.
      else if (open) { if (e.detail < 2) run(() => call('open_url', { url: open }), b); }
      else if (provider) {
        if (provider === get().ai.provider) return true;
        // Another service has a model and a key of its own.
        typed = {};
        saving = save((c) => { c.ai.provider = provider; });
      } else return false;
      return true;
    },
  };
}
