// What the iPhone web app (pwa/app.js) sends to the PC, with a made-up connection and no screen:
//
//   node --test scripts/pwa-test.mjs            (from the repo root)
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';

const source = readFileSync('pwa/app.js', 'utf8');
/** A diet saved on the phone at an address that the PC reads no more. */
const edit = { text: 'older', at: 1, over: 'first' };

/** The page of a paired phone with `saved` in its storage. */
async function phone(saved) {
  let cm = JSON.stringify({ link: { up: 'https://one/', down: 'down', key: 'A'.repeat(43) }, subscribed: true, ...saved });
  let time = Date.now();
  let onWay = () => {};
  const came = [];
  const nothing = new Proxy(() => {}, { get: (_, k) => (k === Symbol.toPrimitive ? () => '' : nothing), set: () => true, apply: () => nothing });
  const sub = { toJSON: () => ({ endpoint: 'https://apple/', keys: {} }) };
  const browser = {
    document: nothing, window: nothing, Notification: nothing, matchMedia: nothing, getComputedStyle: nothing, requestAnimationFrame: nothing, setTimeout: nothing, clearTimeout: nothing,
    location: { search: '' },
    localStorage: { getItem: () => cm, setItem: (_, v) => { cm = v; } },
    navigator: { serviceWorker: { ready: Promise.resolve({ pushManager: { getSubscription: async () => sub } }), register: async () => {}, addEventListener() {} } },
    Date: class extends Date { static now() { return ++time; } },
    fetch: async (up, { body } = {}) => {
      if (!body) return { text: async () => '' }; // nothing from the PC
      const msg = await page.open(new Uint8Array(32), body.split(':')[2]);
      await onWay(msg);
      came.push({ up, ...msg });
      return { ok: true };
    },
  };
  const page = new Function(...Object.keys(browser), `${source}; return { open, take, sendAgain, load, renderMeals, show: (s) => { shell = s; } };`)(...Object.values(browser));
  await new Promise(setImmediate); // it has started
  return {
    /** Runs `then` while the next message of the kind `t` is on its way. */
    during(t, then) {
      onWay = async (msg) => {
        if (msg.t !== t) return;
        onWay = () => {};
        await then();
      };
    },
    /** The PC sends its diet. */
    diet: (text) => page.take({ t: 'diet', text, at: ++time }, time / 1000),
    /** The PC tells another address. */
    move: (up) => page.take({ t: 'day', day: { timeline: [], blocks: [], server_now: ++time }, up }, time / 1000),
    /** As after every message from the PC. */
    again: () => page.sendAgain(),
    async save(text) {
      const found = { '#save': {}, '#diet': { value: text }, 'details[open]': null };
      page.show({ pages: { meals: { querySelector: (q) => (q in found ? found[q] : nothing), querySelectorAll: () => [] } } });
      page.renderMeals(page.load());
      await found['#save'].onclick();
    },
    /** What the PC took of a kind: it reads its present address only, and leaves what is older than it has. */
    took: (t) => came.filter((m) => m.up === page.load().link.up && m.t === t).reduce((a, b) => (a && a.at >= b.at ? a : b), null),
  };
}

test('a diet sent again leaves a newer one', async () => {
  let p;
  for (const t of ['sub', 'diet']) {
    p = await phone({ edit });
    p.during(t, () => p.save('newer'));
    await p.move('https://two/');
    await p.again();
    assert.equal(p.took('diet').text, 'newer', `saved while the ${t} was sent again`);
  }
  p = await phone({ edit });
  p.during('sub', () => p.diet('newer'));
  await p.move('https://two/');
  await p.again();
  assert.equal(p.took('diet'), null, 'set on the PC meanwhile');

  p = await phone({});
  p.during('diet', () => p.save('newer'));
  await p.save('older');
  const { at } = p.took('diet');
  await p.move('https://two/');
  await p.again();
  assert.equal(p.took('diet').text, 'newer', 'two saved in a row, the first came through last');
  assert.equal(p.took('diet').at, at, 'a PC that has it already can tell');
});

test('what is on its way when the PC moves comes to its new address too', async () => {
  let p;
  for (const t of ['sub', 'diet']) {
    p = await phone({ edit });
    p.during(t, () => p.move('https://three/'));
    await p.move('https://two/');
    await p.again();
    await p.again();
    assert.ok(p.took('sub') && p.took('diet'), `moved once more while the ${t} was sent again`);
  }
  p = await phone({});
  p.during('diet', () => p.move('https://two/'));
  await p.save('newer');
  assert.equal(p.took('diet')?.text, 'newer', 'moved while a diet was being saved');
});
