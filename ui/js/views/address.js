// Settings → Address: where the user lives, for the stores of Meals and the races of Sport.
import { call, esc } from '../api.js';
import { icon } from '../icons.js';
import { run, snack } from '../ui.js';
import { tr } from '../i18n.js';

/** A part of Settings: `get()` is its config, `render()` draws it again. */
export function addressSettings({ get, render }) {
  let typed = null; // typed and not found yet: Settings is drawn again meanwhile
  let finding = false;

  const html = () => {
    const { text, place, at } = get().address;
    return `<section class="section" id="address">
        <h2>${tr('settings_address')}</h2>
        <p class="section-d">${tr('settings_where_you_live')}</p>
        <div class="surface">
          <div class="setting"><div class="field grow"><input id="addr" value="${esc(typed ?? text)}" placeholder="${tr('meals_street_house_city')}" aria-label="${tr('settings_address')}"></div>
            <button class="btn tonal interactive" id="addr-find" ${finding ? 'disabled' : ''}>${icon('search')}${tr('meals_find')}</button></div>
          <div class="setting"><span class="badge">${icon('pin')}</span><div class="grow"><div class="d">${at ? esc(tr('meals_found', { place })) : tr('meals_no_address_yet')}</div></div></div>
        </div>
      </section>`;
  };

  async function find() {
    const text = typed ?? get().address.text;
    if (finding || !text.trim()) return;
    finding = true;
    render();
    const found = await run(() => call('set_address', { text }));
    finding = false;
    if (found) {
      get().address = found;
      // Typed on since, the field keeps the newer text.
      if (typed === text) typed = null;
      snack(found.place);
    }
    render();
  }

  return {
    html,
    input({ id, value }) { if (id === 'addr') typed = value; },
    enter({ id }) { if (id === 'addr') find(); },
    /** True when the button was this one. */
    click({ id }) {
      if (id === 'addr-find') find();
      return id === 'addr-find';
    },
  };
}
