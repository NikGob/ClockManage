// Browser-only mock of the Rust backend, used for design previews (`?state=work`).
// Never loaded inside the Tauri app.
import { lang } from './i18n.js';

// Preview data in the preview's language (not part of the app's texts).
const L = (ru, en) => (lang === 'en' ? en : ru);
const q = new URLSearchParams(location.search);
let STATE = q.get('state') || 'work';
// `?then=lunch_break&at=2000`: switch the phase after a while (to test what a click does
// when the buttons change under the cursor).
if (q.get('then')) setTimeout(() => { STATE = q.get('then'); }, Number(q.get('at') || 2000));
const t0 = Date.now();
const MIN = 60000;
let update = q.get('update') || 'latest';

const DEFAULT_SITES = [
  'web.telegram.org', 'x.com', 'twitter.com', 'twitch.tv',
  'discord.com', 'discordapp.com', 'discord.gg',
  'youtube.com/shorts', '2ch.su', '2ch.org', '2ch.life',
];

const cfg = {
  week: ['full', 'full', 'light', 'full', 'full', 'off', 'off'], day_end_min: 1320, tz_offset_min: 180, tz: null,
  // ?tz=ask: a first start, which asks for the time zone.
  ask_time_zone: q.get('tz') === 'ask',
  night_start: { enabled: true, until_min: 300, after_day_end: true, hold_sec: 2 }, lang: q.get('lang') || 'auto',
  // ?off=1: time off takes in today.
  time_off: q.get('off') === '1' ? [{ from: '2026-09-26', to: '2026-10-04' }] : [{ from: '2026-10-19', to: '2026-10-25' }],
  profiles: {
    full: { plan: [{ name: L('Математика', 'Math'), minutes: 90 }, { name: L('Словацкий', 'Spanish'), minutes: 90 }, { name: L('Экстернат', 'Thesis'), minutes: 150 }], block: true, autolock: true, autolock_min: 780 },
    light: { plan: [{ name: L('Математика', 'Math'), minutes: 60 }, { name: L('Словацкий', 'Spanish'), minutes: 60 }], block: true, autolock: true, autolock_min: 780 },
    off: { plan: [], block: false, autolock: false, autolock_min: 780 },
  },
  timing: { work_segment_min: 45, short_break_min: 10, between_blocks_min: 20, lunch_min: 45 },
  blocklist: { sites: ['web.telegram.org', 'x.com', 'twitter.com', 'twitch.tv', 'discord.com', 'youtube.com/shorts'], apps: ['Telegram.exe', 'Discord.exe'] },
  break_access: q.get('ba') === '1',
  // `?bap=1` with `ba=1`: the breaks between parts open too.
  break_access_parts: q.get('bap') === '1',
  emergency_phrase: L('Я осознанно прерываю учебный день, понимаю что это попадёт в лог, и через десять минут вернусь к работе', 'I am consciously interrupting my study day, I understand this goes to the log, and I will be back to work in ten minutes'),
  emergency_min: 10, reminder_sec: 60, sound: true, overlay: true, ask_what_now: false, restart_firefox: true, autostart: true, auto_update: true, mcp_enabled: true, mcp_port: 47812, agent_settings: 'outside_study',
  segments: [{ name: L('Обед', 'Lunch'), minutes: 45, alarm: false, open_access: true, prep_min: 0, max_min: 65 }, { name: L('Сон', 'Nap'), minutes: 20, alarm: true, open_access: false, prep_min: 10, max_min: 30 }, { name: L('Прогулка', 'Walk'), minutes: 30, alarm: false, open_access: false, prep_min: 0, max_min: 90 }],
  phone: { enabled: q.get('phone') !== '0', port: 47811, apps: ['org.telegram.messenger', 'com.discord'], devices: [] },
  // ?address=0: no address yet, so there can't be a shopping list either.
  address: q.get('address') === '0' ? { text: '', place: '', at: null } : { text: 'Vinohrady, Praha 2', place: 'Vinohrady, Praha, Česko', at: { lat: 50.0755, lon: 14.4378 } },
  meals: {
    // ?meals=0 previews the app with Meals off (its default): no menu item, no MCP tools.
    enabled: q.get('meals') !== '0', service: 'wolt',
    diet: L('Без сахара и жареного. Белок в каждом приёме пищи, овощи — половина тарелки. Обед до 700 ккал, ужин до 500.', 'No sugar, nothing fried. Protein at every meal, vegetables half the plate. Lunch up to 700 kcal, dinner up to 500.'),
    list_days: [true, false, false, true, false, false, false], list_min: 1080,
  },
  // ?agent=api&provider=other: a language model of the user's own.
  ai: { agent: q.get('agent') || 'claude', provider: q.get('provider') || 'anthropic', models: {}, api_url: '', agent_cmd: '' },
  sport: { enabled: false, days: [true, false, true, false, true, false, false], place: L('Спортзал', 'Gym'), time_min: 1110, until_min: 1230, minutes: 90, goal: 3, lead_min: 30, repeat: false, repeat_min: 10, pc_alarm: true, topic: '', coach: { enabled: false, every_days: 7, distances: ['10k', 'half', 'marathon'], km: 50, about: '' } },
  // ?paired=0 previews it without an iPhone.
  iphone: { pwa_url: 'https://nikgob.github.io/ClockManage/', vapid_key: '', link: q.get('paired') === '0' ? null : { key: '', up: '', up_id: '', down: '' }, subscription: null },
  appearance: { seed: q.get('seed') || '#2E7D32', mode: q.get('mode') || 'system', variant: q.get('variant') || 'fidelity', mini_contrast: q.get('contrast') === '1' },
};
let kind = q.get('kind') || (q.get('off') === '1' ? 'off' : 'full');
// ---- Meals: the shopping list ----
/** A photo without a file: an emoji on a soft square. */
const pic = (emoji) => `data:image/svg+xml,${encodeURIComponent(`<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 48 48"><rect width="48" height="48" fill="#8a9485" fill-opacity=".16"/><text x="24" y="34" font-size="29" text-anchor="middle">${emoji}</text></svg>`)}`;
const WOLT = 'https://wolt.com/en/cze/prague/venue/';
/** A food of the list. `packs` are [title, price]: the product on the list, then others that would do as well. */
const food = (group, name, emoji, amount, tags, ...packs) => {
  const [pack, ...others] = packs.map(([title, price]) => ({ id: title, title, price, currency: 'CZK', by_weight: false, url: `${WOLT}${encodeURIComponent(title)}`, image: pic(emoji) }));
  return { name, group, amount, new: tags.includes('new'), season: tags.includes('season'), pack, others };
};
function shoppingList() {
  const groups = [
    [L('Зелень и овощи', 'Greens & veg'), L('каждый день · листовая зелень и другие овощи', 'every day · leafy greens and other vegetables')],
    [L('Ягоды', 'Berries'), L('каждый день · для памяти, свежие или замороженные', 'every day · for memory, fresh or frozen')],
    [L('Орехи', 'Nuts'), L('каждый день · горсть в день', 'every day · a handful a day')],
    [L('Белок', 'Protein'), L('в каждом приёме пищи · яйца, йогурт, бобовые или рыба', 'every meal · eggs, yogurt, legumes or fish')],
    [L('Медленные углеводы', 'Slow carbs'), L('в каждом приёме пищи · цельное зерно, без белого хлеба', 'every meal · whole grains, no white bread')],
    [L('Жирная рыба', 'Oily fish'), L('2–3 раза в неделю · омега-3', '2–3 times a week · omega-3')],
    [L('Шоколад', 'Chocolate'), L('почаще · от 70 %', 'often · 70% or more')],
  ].map(([name, why]) => ({ name, why }));
  const [greens, berries, nuts, protein, carbs, fish, chocolate] = groups.map((g) => g.name);
  // Why the main store's foods were picked. The others have none of their own.
  const why = [
    L('Лютеин и фолаты для мозга: листовая зелень, которую диета просит каждый день', 'Lutein and folate for the brain: the leafy green your diet wants every day'),
    L('Ягоды для памяти, а их клетчатка держит сахар ровным', 'Berries for memory, and their fibre keeps sugar steady'),
    L('Горсть в день: полезные жиры и витамин E вместо сладкого перекуса', 'A handful a day: healthy fats and vitamin E instead of a sweet snack'),
    L('Белок для быстрого завтрака, без добавленного сахара', 'Protein for a quick breakfast, with no added sugar'),
    L('Медленные углеводы: энергия на всё утро без скачка сахара', 'Slow carbs: energy for the whole morning without a sugar spike'),
    L('Цельное зерно вместо белого хлеба, к обеду', 'Whole grain instead of white bread, for lunch'),
    L('Омега-3 для мозга: один из двух-трёх рыбных дней недели', 'Omega-3 for the brain: one of the two or three fish days of the week'),
    L('Какао почти без сахара: 85 % — больше, чем просит диета', 'Cocoa with little sugar: 85% is more than your diet asks for'),
  ];
  // ?closed=1: one of the stores is closed now.
  return {
    at: Date.UTC(2026, 11, 14, 13, 47), from: '2026-12-15', to: '2026-12-17', service: 'Wolt', groups, skipped: [L('Оливковое масло', 'Olive oil')],
    stores: [
      { slug: 'fresh', name: 'Fresh Market Vršovice', url: `${WOLT}fresh`, km: 1.3, eta: '35-45', closed: false, image: pic('🏬'), kind: L('Супермаркет', 'Supermarket'), special: false, to_try: false, items: [
        food(greens, L('Кейл', 'Kale'), '🥬', 2, 'new season', ['Kadeřávek 200 g', 3990], ['Kadeřávek bio 150 g', 4990]),
        food(berries, L('Малина', 'Raspberries'), '🍓', 2, '', ['Maliny 125 g', 6490], ['Maliny mražené 300 g', 8990]),
        food(nuts, L('Миндаль', 'Almonds'), '🌰', 1, 'new', ['Mandle natural 200 g', 8990]),
        food(protein, L('Греческий йогурт', 'Greek yogurt'), '🥣', 2, '', ['Řecký jogurt 0 % 500 g', 5290]),
        food(carbs, L('Овсянка', 'Oats'), '🌾', 1, '', ['Ovesné vločky jemné 500 g', 2490]),
        food(carbs, L('Ржаной хлеб', 'Rye bread'), '🍞', 1, '', ['Žitný chléb celozrnný 500 g', 4490]),
        food(fish, L('Лосось', 'Salmon'), '🍣', 1, '', ['Losos filet s kůží 250 g', 18990]),
        food(chocolate, L('Тёмный шоколад', 'Dark chocolate'), '🍫', 1, '', ['Hořká čokoláda 85 % 100 g', 4990]),
      ].map((item, i) => ({ ...item, why: why[i] })) },
      { slug: 'korean', name: 'Seoul Pantry Karlín', url: `${WOLT}korean`, km: 2.6, eta: '20-30', closed: false, image: pic('🏮'), kind: L('Корейский магазин', 'Korean shop'), special: true, to_try: false, items: [
        food(protein, L('Тофу', 'Tofu'), '🍢', 2, '', ['Tofu natural 300 g', 4990]),
        food(greens, L('Кимчи', 'Kimchi'), '🌶️', 1, 'new', ['Kimči z čínského zelí 300 g', 10990]),
        food(carbs, L('Соба', 'Soba'), '🍜', 1, 'new', ['Pohankové nudle soba 300 g', 6990]),
      ] },
      { slug: 'deli', name: 'Deli Basilico', url: `${WOLT}deli`, km: 1.7, eta: '25-35', closed: false, image: pic('🫒'), kind: L('Итальянские продукты', 'Italian deli'), special: true, to_try: false, items: [
        food(greens, L('Артишоки', 'Artichokes'), '🌿', 1, 'new', ['Artyčoky v oleji 280 g', 12990]),
        food(greens, L('Вяленые помидоры', 'Sun-dried tomatoes'), '🍅', 1, 'new', ['Sušená rajčata 280 g', 11990]),
        food(fish, L('Анчоусы', 'Anchovies'), '🥫', 1, '', ['Ančovičky v olivovém oleji 100 g', 9990]),
      ] },
      { slug: 'turkish', name: 'Anatolian Pantry Nusle', url: `${WOLT}turkish`, km: 1.1, eta: '30-40', closed: false, image: pic('🧿'), kind: L('Турецкие продукты', 'Turkish shop'), special: true, to_try: false, items: [
        food(nuts, L('Фисташки', 'Pistachios'), '🥜', 1, 'new', ['Pistácie pražené 150 g', 14990]),
        food(nuts, L('Тахини', 'Tahini'), '🍯', 1, 'new', ['Sezamová pasta tahini 300 g', 12990]),
        food(protein, L('Красная чечевица', 'Red lentils'), '🍛', 1, '', ['Čočka červená 500 g', 4490]),
      ] },
      { slug: 'fish', name: 'Fish Harbour', url: `${WOLT}fish`, km: 2.9, ...(q.get('closed') === '1' ? { eta: '', closed: true } : { eta: '40-50', closed: false }), image: pic('🎣'), kind: L('Рыбный магазин', 'Fish shop'), special: true, to_try: true, items: [
        food(fish, L('Форель', 'Trout'), '🐠', 1, 'new', ['Pstruh duhový 300 g', 12990]),
        food(fish, L('Сельдь', 'Herring'), '🐟', 1, 'new', ['Sleď filety 200 g', 8990]),
        food(fish, L('Копчёная скумбрия', 'Smoked mackerel'), '🐟', 2, 'new', ['Makrela uzená 200 g', 7990]),
      ] },
      { slug: 'corner', name: 'Corner Market Vinohrady', url: `${WOLT}corner`, km: 0.4, eta: '15-25', closed: false, image: pic('🏪'), kind: L('Магазин у дома', 'Corner shop'), special: false, to_try: false, items: [
        food(greens, L('Морковь', 'Carrots'), '🥕', 3, 'season', ['Mrkev volná 500 g', 1490]),
        food(protein, L('Яйца', 'Eggs'), '🥚', 1, '', ['Vejce M 10 ks', 6490]),
        food(nuts, L('Арахис', 'Peanuts'), '🥜', 1, '', ['Arašídy nesolené 200 g', 4990]),
      ] },
      { slug: 'quick', name: 'Quick Basket Karlín', url: `${WOLT}quick`, km: 2.2, eta: '25-35', closed: false, image: pic('🛵'), kind: L('Быстрая доставка', 'Quick market'), special: false, to_try: false, items: [
        food(berries, L('Голубика', 'Blueberries'), '🫐', 2, '', ['Borůvky 125 g', 5990], ['Borůvky kanadské 250 g', 9990]),
        food(greens, L('Огурец', 'Cucumber'), '🥒', 1, '', ['Okurka hadovka 1 ks', 2490]),
        food(protein, L('Хумус', 'Hummus'), '🧆', 1, 'new', ['Hummus klasik 200 g', 5490]),
        food(carbs, L('Бурый рис', 'Brown rice'), '🍚', 1, '', ['Rýže natural 500 g', 4490]),
      ] },
      { slug: 'organic', name: 'Organic Pantry Strašnice', url: `${WOLT}organic`, km: 3.4, eta: '35-45', closed: false, image: pic('🏡'), kind: L('Супермаркет', 'Supermarket'), special: false, to_try: false, items: [
        food(greens, L('Брокколи', 'Broccoli'), '🥦', 1, '', ['Brokolice 500 g', 3990]),
        food(nuts, L('Тыквенные семечки', 'Pumpkin seeds'), '🎃', 1, 'new', ['Dýňová semínka loupaná 200 g', 7490]),
        food(protein, L('Кефир', 'Kefir'), '🥛', 1, '', ['Kefír farmářský 500 ml', 4290]),
        food(carbs, L('Гречка', 'Buckwheat'), '🍘', 1, 'new', ['Pohanka celá 500 g', 3990]),
      ] },
      { slug: 'green', name: 'Green Basket Smíchov', url: `${WOLT}green`, km: 3.8, eta: '45-55', closed: false, image: pic('🧺'), kind: L('Супермаркет', 'Supermarket'), special: false, to_try: false, items: [
        food(greens, L('Свёкла', 'Beetroot'), '🍠', 1, 'season', ['Červená řepa 500 g', 3290]),
        food(greens, L('Болгарский перец', 'Peppers'), '🫑', 2, '', ['Paprika mix 500 g', 5990]),
        food(berries, L('Гранат', 'Pomegranate'), '🍎', 1, 'new season', ['Granátové jablko 1 ks', 3490]),
      ] },
      { slug: 'big', name: 'Big Market Letňany', url: `${WOLT}big`, km: 7.6, eta: '75-85', closed: false, image: pic('🏢'), kind: L('Гипермаркет', 'Hypermarket'), special: false, to_try: false, items: [
        food(greens, L('Грибы', 'Mushrooms'), '🍄', 1, '', ['Žampiony hnědé 250 g', 3490]),
        food(berries, L('Ежевика', 'Blackberries'), '🍇', 2, 'new', ['Ostružiny 125 g', 6990]),
        food(nuts, L('Каштаны', 'Chestnuts'), '🌰', 1, 'new season', ['Kaštany jedlé 500 g', 9990]),
        food(protein, L('Курица', 'Chicken'), '🍗', 1, '', ['Kuřecí prsa 500 g', 11990]),
      ] },
    ],
  };
}
const meals = {
  // ?list=0: no list yet. ?running=1: the agent is at work. ?failed=1: its last run gave no list.
  list: q.get('list') === '0' || !cfg.address.at ? null : shoppingList(),
  running: q.get('running') === '1',
  failed: q.get('failed') === '1' ? { at: Date.UTC(2026, 11, 14, 15, 40), text: L('Агент работал дольше 10 минут и был остановлен.', 'The agent took longer than 10 minutes and was stopped.'), details: `${L('Ищу магазины рядом…', 'Searching the stores near you…')}\nAPI Error: 529 Overloaded` } : null,
  have: [L('Овсянка', 'Oats')], pins: [L('Голубика', 'Blueberries'), L('Греческий йогурт', 'Greek yogurt')], never: [L('Сардины', 'Sardines')],
};
const mealsChanged = () => (listeners.meals || []).forEach((cb) => cb());
function mealsState() {
  const { list, have, pins, never, running, failed } = meals;
  const stores = (list?.stores || []).map((s) => ({ ...s, items: s.items.filter((i) => !never.includes(i.name)) })).filter((s) => s.items.length);
  const named = (label, names) => (names.length ? `${label}: ${names.slice(0, 4).join(', ')}${names.length > 4 ? ` +${names.length - 4}` : ''}` : '');
  return structuredClone({
    service: 'Wolt', services: [['wolt', 'Wolt']], paired: !!cfg.iphone.link,
    covers_diet: !!list && list.groups.every((g) => stores[0]?.items.some((i) => i.group === g.name)),
    list: list && { ...list, stores }, have, pins, never, running, failed,
    lines: {
      title: list ? L('Продукты на вт 15 – чт 17 дек', 'Groceries for Tue 15 – Thu 17 Dec') : '',
      note: list ? L('Список от пн 14 дек, 16:47 · следующий — чт 17 дек, когда закроется учебный день', 'Made Mon 14 Dec, 16:47 · next list Thu 17 Dec, when the study day closes')
        : L('Списка пока нет: нажмите «Новый список» или дождитесь следующего — чт 17 дек, когда закроется учебный день.', 'No list yet: press New list, or the next one comes Thu 17 Dec, when the study day closes.'),
      skipped: named(L('Пропущено, уже есть дома', 'Skipped, already at home'), list?.skipped || []),
      failed: failed ? L('Не удалось составить список · пн 14 дек, 18:40', 'Couldn’t make the list · Mon 14 Dec, 18:40') : '',
    },
  });
}
const PROVIDERS = [
  { id: 'anthropic', name: 'Anthropic', model: 'claude-sonnet-5-6', key_page: 'https://platform.claude.com/keys/api-keys' },
  { id: 'openai', name: 'OpenAI', model: 'gpt-6.2-sol', key_page: 'https://platform.openai.com/settings/organization/api-keys' },
  { id: 'gemini', name: 'Google Gemini', model: 'gemini-helium', key_page: 'https://aistudio.google.com/apikey' },
  { id: 'deepseek', name: 'DeepSeek', model: 'deepseek-flash', key_page: 'https://platform.deepseek.com/api_keys' },
  { id: 'openrouter', name: 'OpenRouter', model: 'anthropic/claude-sonnet-5.6', key_page: 'https://openrouter.ai/settings/keys' },
  { id: 'other', name: '', model: '', key_page: '' },
];
/** The services there is a key for. */
const apiKeys = new Set();
let iphonePairing = null;
const MOCK_QR = `<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 29 29"><rect width="29" height="29" fill="#fff"/>${Array.from({ length: 841 }, (_, i) => ((i * 7919) % 13 < 6 ? `<rect x="${i % 29}" y="${Math.floor(i / 29)}" width="1" height="1"/>` : '')).join('')}</svg>`;
let phonePin = null;
let noteDone = false;
let dayEnd = 1320;

function blocks(now) {
  const el = now - t0;
  const b = [
    { name: L('Математика', 'Math'), minutes: 90, work_ms: 90 * MIN, parts: 2, parts_done: 2, done: true, current: false, started: true },
    { name: L('Словацкий', 'Spanish'), minutes: 90, work_ms: 45 * MIN, parts: 2, parts_done: 1, done: false, current: true, started: true },
    { name: L('Обед', 'Lunch'), minutes: 45, work_ms: 0, parts: 0, parts_done: 0, done: false, current: false, started: false, kind: 'break' },
    { name: L('Экстернат', 'Thesis'), minutes: 150, work_ms: 0, parts: 4, parts_done: 0, done: false, current: false, started: false },
  ];
  if (STATE === 'work') b[1].work_ms = 45 * MIN + 13 * MIN + el;
  if (STATE === 'idle') b.forEach((x) => { x.work_ms = 0; x.parts_done = 0; x.done = false; x.current = false; x.started = false; });
  // A planned segment is not study: it has no work time.
  if (STATE === 'done') b.forEach((x) => { x.work_ms = x.kind === 'break' ? 0 : x.minutes * MIN; x.done = true; x.current = false; });
  return b;
}

function phase(now) {
  const el = now - t0;
  switch (STATE) {
    case 'work': { const dur = 45 * MIN, e = 13 * MIN + el; return { kind: 'work', title: L('Словацкий', 'Spanish'), subtitle: L('Часть 2 из 2', 'Part 2 of 2'), block: 1, dur_ms: dur, elapsed_ms: e, remaining_ms: dur - e, running: true, paused: false, waiting_ms: 0, ends_at: now + dur - e }; }
    case 'paused': { const dur = 45 * MIN, e = 21 * MIN; return { kind: 'work', title: L('Словацкий', 'Spanish'), subtitle: L('Часть 2 из 2', 'Part 2 of 2'), block: 1, dur_ms: dur, elapsed_ms: e, remaining_ms: dur - e, running: false, paused: true, waiting_ms: 0 }; }
    case 'lunch_break': { const dur = 45 * MIN, e = el; return { kind: 'lunch_break', title: L('Обед', 'Lunch'), subtitle: L('Дальше: Словацкий, часть 2 из 2', 'Next: Spanish, part 2 of 2'), block: 1, dur_ms: dur, elapsed_ms: e, remaining_ms: dur - e, running: true, paused: false, waiting_ms: 0 }; }
    case 'break': {
      // ?ba=1 shows the break between blocks (the one access in breaks opens).
      if (cfg.break_access) { const dur = 20 * MIN, e = 13 * MIN + el; return { kind: 'break', title: L('Перерыв между блоками', 'Break between blocks'), subtitle: L('Дальше: Экстернат, часть 1 из 4', 'Next: Thesis, part 1 of 4'), block: 3, dur_ms: dur, elapsed_ms: e, remaining_ms: dur - e, running: true, paused: false, waiting_ms: 0 }; }
      const dur = 10 * MIN, e = 3 * MIN + el; return { kind: 'break', title: L('Перерыв', 'Break'), subtitle: L('Дальше: Словацкий, часть 2 из 2', 'Next: Spanish, part 2 of 2'), block: 1, dur_ms: dur, elapsed_ms: e, remaining_ms: dur - e, running: true, paused: false, waiting_ms: 0 };
    }
    case 'segment': {
      // ?prep=1 — getting ready for the nap; ?sw=1 — lunch without a timer.
      const prep = !!q.get('prep'), sw = !!q.get('sw');
      const dur = prep ? 10 * MIN : sw ? 45 * MIN : 20 * MIN, e = (q.get('over') ? dur + 7 * MIN : 6 * MIN) + el;
      const sub = prep ? L('Подготовка · потом сон 20 мин — нажми «Лёг», когда ляжешь', 'Getting ready · then nap 20 min — press “In bed” when you lie down') : L('Дальше: Словацкий, часть 2 из 2', 'Next: Spanish, part 2 of 2');
      const queue = q.get('queue') ? [L('Прогулка 30 мин', 'Walk 30 min')] : [];
      const queued = q.get('queue') ? [{ name: L('Прогулка', 'Walk'), minutes: 30, stopwatch: false, starts_at: now + dur - e, ends_at: now + dur - e + 30 * MIN, access: false }] : [];
      return { kind: 'segment', title: sw ? L('Обед', 'Lunch') : L('Сон', 'Nap'), subtitle: sub, block: 1, dur_ms: dur, elapsed_ms: e, remaining_ms: dur - e, running: true, paused: false, waiting_ms: 0, alarm: !sw, prep, stopwatch: sw, queue,
        minutes: dur / MIN, max_min: sw ? 65 : 30, access: false, ends_at: prep || sw ? null : now + dur - e, queued };
    }
    case 'await': return { kind: 'await', title: L('Перерыв окончен', 'Break over'), subtitle: L('Словацкий · часть 2 из 2', 'Spanish · part 2 of 2'), block: 1, dur_ms: 0, elapsed_ms: 0, remaining_ms: 0, running: false, paused: false, waiting_ms: 74000 + el };
    case 'done': return { kind: 'done', title: L('День закрыт', 'Day closed'), subtitle: L('Все блоки отсижены', 'All blocks done'), block: null, dur_ms: 0, elapsed_ms: 0, remaining_ms: 0, running: false, paused: false, waiting_ms: 0 };
    default: return { kind: 'idle', title: L('День не начат', 'Day not started'), subtitle: '', block: null, dur_ms: 0, elapsed_ms: 0, remaining_ms: 0, running: false, paused: false, waiting_ms: 0 };
  }
}

// Day end: midnight of the mock day is "today" in local time — good enough for previews.
const midnight = new Date(); midnight.setHours(0, 0, 0, 0);
const dayEndAt = () => midnight.getTime() + dayEnd * MIN;

function forecast(now, b) {
  const work = b.reduce((a, x) => a + Math.max(0, x.minutes * MIN - x.work_ms), 0);
  const breaks = work > 0 ? 60 * MIN : 0;
  const finish = now + work + breaks;
  return { work_left_ms: work, breaks_left_ms: breaks, finish_at: finish, day_end_at: dayEndAt(), fits: finish <= dayEndAt(), margin_ms: dayEndAt() - finish };
}

function snapshot() {
  const now = Date.now();
  const b = blocks(now);
  const p = phase(now);
  const started = STATE !== 'idle';
  const paused = STATE === 'paused';
  // `?ba=1`: access in the break between blocks (state=break).
  const access = STATE === 'break' && cfg.break_access;
  // `?focus=1`: a focus lock (start_focus_lock) runs for 95 more minutes.
  const focus_until = q.get('focus') === '1' ? t0 + 95 * MIN : null;
  // `?autolock=1` (state=idle): the day hasn't started by 13:00, the autolock holds the list.
  const autolockOn = STATE === 'idle' && q.get('autolock') === '1' && kind !== 'off';
  const prof = cfg.profiles[kind];
  const autolock = autolockOn ? { time: '13:00', at: t0 - 25 * MIN, on: true, start_delay_min: null }
    : STATE === 'idle' && kind !== 'off' && prof.autolock ? { time: `${String(Math.floor(prof.autolock_min / 60)).padStart(2, '0')}:${String(prof.autolock_min % 60).padStart(2, '0')}`, at: midnight.getTime() + prof.autolock_min * MIN, on: false, start_delay_min: null }
      : null;
  const lock = focus_until && (STATE === 'idle' || STATE === 'done') ? { blocked: true, base: true, reason: 'focus', until: null, focus_until }
    : autolockOn ? { blocked: true, base: true, reason: 'autolock', until: null, focus_until }
    : STATE === 'idle' ? { blocked: false, base: false, reason: 'not_started', until: null, focus_until }
      : STATE === 'done' ? { blocked: false, base: false, reason: 'completed', until: null, focus_until }
        : access && !focus_until ? { blocked: false, base: true, reason: 'break_access', until: t0 + 7 * MIN, focus_until }
          : { blocked: true, base: true, reason: 'study', until: null, focus_until };
  return {
    view: {
      now, date: '2026-09-28', weekday: 0, study_day: kind !== 'off', kind, time_off: cfg.time_off.find((t) => t.from <= '2026-09-28' && '2026-09-28' <= t.to) || null, started, completed: STATE === 'done', after_day_end: false, night_hold_sec: cfg.night_start.hold_sec, mode: 'plan',
      day_end: `${String(Math.floor(dayEnd / 60) % 24).padStart(2, '0')}:${String(dayEnd % 60).padStart(2, '0')}`, day_end_min: dayEnd, now_min: 17 * 60 + 5, day_end_base: '22:00',
      day_end_at: dayEndAt(), day_end_next_day: dayEnd >= 1440, day_end_changed: dayEnd !== 1320, forecast: forecast(now, b),
      phase: p, blocks: b, planned_ms: 330 * MIN, work_ms: b.reduce((a, x) => a + x.work_ms, 0), lock, autolock,
      pause: paused ? { since: t0 - 4 * MIN, paused_ms: now - t0 + 4 * MIN } : null,
      emergency_count: 0, lunch_used: false, single: null, undo_until: null,
      pending_note: q.get('note') && !noteDone ? { block: 0, name: L('Математика', 'Math') } : null,
      can: {
        start_day: STATE === 'idle', night_start: STATE === 'idle' && q.has('night'), pause: ['work', 'break'].includes(STATE), resume: paused, start_next: ['await', 'break', 'lunch_break'].includes(STATE),
        lunch: ['await', 'break'].includes(STATE), single: ['idle', 'done'].includes(STATE), stop_single: false,
        emergency: lock.base && !access, end_access: false, edit_break_access: !lock.base,
        extend_day_end: kind !== 'off' && STATE !== 'done' && dayEnd < 1560, lighter_kind: !lock.base, set_day_end: true,
        finish_block: ['work', 'paused', 'break', 'await'].includes(STATE),
        segment: ['work', 'break', 'await', 'segment'].includes(STATE), end_segment: STATE === 'segment',
        lay_down: STATE === 'segment' && !!q.get('prep'), segment_mode: STATE === 'segment' && !!q.get('sw'),
        segment_minutes: STATE === 'segment' && !q.get('sw'), back_start: STATE === 'segment' && !q.get('queue'),
        // ?ended=1: a walk just ended by itself, "+10" takes it back.
        extend_ended: STATE === 'await' && q.has('ended'),
        extend_break: STATE === 'break',
      },
    },
    meta: {
      admin: q.get('admin') !== '0', version: '0.5.0', mcp: { enabled: cfg.mcp_enabled, port: cfg.mcp_port, running: cfg.mcp_enabled, url: `http://127.0.0.1:${cfg.mcp_port}/mcp`, error: null },
      phone: { enabled: cfg.phone.enabled, running: cfg.phone.enabled, port: 47811, address: '192.168.1.42', pc_name: 'DESKTOP-PC', error: null, pin: phonePin, pin_until: phonePin ? t0 + 2 * MIN : null,
        apk: { available: true, code: 42, name: '0.5.0 (58)', size: 812345 },
        devices: [{ id: 'a1b2c3', name: 'Pixel 8', paired_at: t0 - 86400000, last_seen: Date.now() - 2 * MIN, blocker: true }] },
      blocker_error: null, blocking_applied: lock.blocked, sound: true, overlay: true, break_access: cfg.break_access, break_access_parts: cfg.break_access_parts,
      emergency_min: 10, lunch_min: 45, segments: cfg.segments, seed: cfg.appearance.seed, theme_mode: cfg.appearance.mode, variant: cfg.appearance.variant,
      mini_contrast: cfg.appearance.mini_contrast,
      data_dir: q.get('os') === 'linux' ? '/home/you/.local/share/com.nikgob.clockmanage' : 'C:\\Users\\you\\AppData\\Roaming\\com.nikgob.clockmanage',
      tz_offset_min: cfg.tz_offset_min,
      // ?lang=en previews the English interface; "auto" follows the browser.
      lang: cfg.lang === 'auto' ? (/^(ru|uk|be)\b/i.test(navigator.language) ? 'ru' : 'en') : cfg.lang,
      // ?update=ready previews a downloaded update (also available, checking, downloading, error).
      meals: cfg.meals.enabled,
      update: { state: update, version: ['available', 'downloading', 'ready'].includes(update) ? '0.5.1' : null, checked_at: t0 - 20 * MIN, error: update === 'error' ? 'error sending request' : null, by_itself: q.get('os') !== 'linux' || q.get('admin') === '0' },
    },
  };
}

const listeners = {};
export function listen(ev, cb) {
  (listeners[ev] ||= []).push(cb);
  if (ev === 'state') setInterval(() => cb(snapshot()), 1000);
  return () => {};
}

const days = [
  { date: '2026-09-28', planned_min: 330, actual_min: 148, blocks_done: 1, blocks: 3, pauses: 2, pauses_min: 11, emergencies: 0, pause_access_min: 0, study_day: true, started: true },
  { date: '2026-09-25', planned_min: 300, actual_min: 300, blocks_done: 3, blocks: 3, pauses: 1, pauses_min: 6, emergencies: 1, pause_access_min: 10, study_day: true, started: true },
  { date: '2026-09-24', planned_min: 330, actual_min: 262, blocks_done: 2, blocks: 3, pauses: 4, pauses_min: 31, emergencies: 0, pause_access_min: 0, study_day: true, started: true },
];

export async function invoke(cmd, args) {
  switch (cmd) {
    case 'get_state': return snapshot();
    case 'get_config': return structuredClone(cfg);
    case 'get_default_sites': return [...DEFAULT_SITES];
    case 'save_config':
      // The key was for the old address.
      if (cfg.ai.api_url !== args.cfg.ai.api_url) apiKeys.delete('other');
      Object.assign(cfg, args.cfg, { address: cfg.address });
      (listeners.config || []).forEach((cb) => cb());
      return structuredClone(cfg);
    case 'set_address':
      // Why there was no list is over.
      if (!cfg.address.at) { meals.failed = null; mealsChanged(); }
      cfg.address = { text: args.text.trim(), place: `${args.text.trim()}, Česko`, at: { lat: 50.0755, lon: 14.4378 } };
      (listeners.config || []).forEach((cb) => cb());
      return structuredClone(cfg.address);
    case 'autolock_later': { const t = new Date(Date.now() + 86400000); cfg.profiles[args.profile].autolock_next = { from: t.toISOString().slice(0, 10), min: args.min }; return structuredClone(cfg); }
    case 'autolock_cancel': delete cfg.profiles[args.profile].autolock_next; return structuredClone(cfg);
    case 'get_overlay': return null;
    case 'set_day_kind': kind = args.kind; return null;
    case 'extend_day_end': dayEnd = args.minutes; return null;
    case 'list_days': return q.get('empty') ? [] : days;
    case 'set_day_end': {
      const [h, m] = args.time.split(':').map(Number);
      const fmt = (x) => `${String(Math.floor(x / 60) % 24).padStart(2, '0')}:${String(x % 60).padStart(2, '0')}`;
      const old = dayEnd;
      dayEnd = h * 60 + m <= 120 ? h * 60 + m + 1440 : h * 60 + m;
      setTimeout(() => (listeners.agent || []).forEach((cb) => cb({ title: L('Агент изменил конец дня', 'The agent moved the day end'), text: `${fmt(old)} → ${fmt(dayEnd)} (${L('превью', 'preview')})` })), 1500);
      return { ok: true, changed: old !== dayEnd, old: fmt(old), new: fmt(dayEnd), new_is_next_day: dayEnd >= 1440 };
    }
    case 'start_day': STATE = 'work'; return null;
    case 'pause': STATE = 'paused'; return null;
    case 'resume': STATE = 'work'; return null;
    case 'start_next': STATE = 'work'; return null;
    case 'start_segments': STATE = 'segment'; return null;
    case 'end_segment': STATE = 'await'; return null;
    case 'lay_down': q.delete('prep'); return null;
    case 'back_start': STATE = 'work'; return null;
    case 'set_segment_minutes': return args.minutes;
    case 'extend_ended': STATE = 'segment'; q.delete('ended'); return null;
    case 'extend_break': return null;
    case 'set_segment_mode': if (args?.stopwatch) q.set('sw', '1'); else q.delete('sw'); return null;
    case 'undo_skip': STATE = 'break'; return null;
    case 'week_stats': return {
      week: { week_start: '2026-09-28', days: ['2026-09-28', '2026-09-29', '2026-09-30', '2026-10-01', '2026-10-02', '2026-10-03', '2026-10-04'],
        subjects: [{ name: L('Математика', 'Math'), hours: [1.5, 1.5, 0.75, 1.5, 1.25, 0, 0], total: 6.5 }, { name: L('Словацкий', 'Spanish'), hours: [0.75, 1.5, 1, 0, 1.5, 0, 0], total: 4.75 }, { name: L('Экстернат', 'Thesis'), hours: [0, 2.25, 0, 2.5, 1.75, 0, 0], total: 6.5 }],
        day_totals: [2.25, 5.25, 1.75, 4, 4.5, 0, 0], total: 17.75, actual_min: 1104.6, time_off: ['2026-09-28', '2026-09-29', '2026-09-30', '2026-10-01', '2026-10-02', '2026-10-03', '2026-10-04'].map((d) => cfg.time_off.some((t) => t.from <= d && d <= t.to)) },
      tsv: L('Предмет\t28.09\n', 'Subject\t28.09\n') };
    case 'set_block_note': noteDone = true; return null;
    case 'check_update': update = 'checking'; setTimeout(() => { update = 'latest'; }, 1500); return null;
    case 'install_update': location.reload(); return null;
    case 'drop_queued': return null;
    case 'finish_block': return { ok: true, block: args.name };
    case 'meals_state': return mealsState();
    case 'meals_new_list': {
      if (meals.running) throw L('Агент уже составляет список.', 'The agent is already making a list.');
      if (!cfg.address.at) {
        meals.failed = { at: Date.now(), text: L('Сначала укажите адрес на ПК: Настройки → Адрес.', 'Add your address on the PC first: Settings → Address.'), details: '' };
        mealsChanged();
        throw meals.failed.text;
      }
      Object.assign(meals, { running: true, failed: null });
      mealsChanged();
      setTimeout(() => {
        // What is at home is left out of the new list, and its marks are spent.
        const list = { ...shoppingList(), skipped: [...meals.have, ...(meals.list?.skipped || [])] };
        list.stores.forEach((s) => { s.items = s.items.filter((i) => !list.skipped.includes(i.name)); });
        Object.assign(meals, { list, have: [], running: false });
        mealsChanged();
      }, 4000);
      return null;
    }
    case 'meals_mark': {
      const key = { have: 'have', pin: 'pins', never: 'never' }[args.mark];
      if (args.on && key === 'pins' && meals.pins.length >= 5) throw L('В каждом списке можно закрепить не больше 5 продуктов: сначала уберите один в «Еда» → «Настройки».', 'At most 5 products can be on every list: first take one off in Meals → Settings.');
      // "Not for me" ends the other marks, and they end it.
      const ended = !args.on ? [key] : key === 'never' ? ['have', 'pins', key] : [key, 'never'];
      ended.forEach((k) => { meals[k] = meals[k].filter((f) => f !== args.name); });
      if (args.on) meals[key].push(args.name);
      mealsChanged();
      return null;
    }
    case 'meals_another': {
      const item = meals.list?.stores.flatMap((s) => s.items).find((i) => i.name === args.name);
      if (!item?.others.length) throw L('Агент не нашёл в этом магазине ничего похожего.', 'The agent found nothing else like it in this store.');
      item.others.push(item.pack);
      item.pack = item.others.shift();
      mealsChanged();
      return item.pack.title;
    }
    case 'meals_refresh': return null;
    case 'ai_state': return { claude: q.get('claude') === '0' ? null : 'C:\\Users\\you\\AppData\\Roaming\\npm\\claude.cmd', providers: PROVIDERS.map((p) => [p, apiKeys.has(p.id)]) };
    case 'ai_set_key': {
      const { id, name } = PROVIDERS.find((p) => p.id === args.provider);
      if (args.key) {
        await new Promise((r) => setTimeout(r, 1000));
        if (!name && !(cfg.ai.api_url && cfg.ai.models[id])) throw L('Сначала укажите адрес сервиса и модель: Настройки → ИИ.', 'Write the address of the service and the model first: Settings → AI.');
        if (args.key === 'bad') throw L(`${name || cfg.ai.api_url} не принимает этот API-ключ.`, `${name || cfg.ai.api_url} doesn’t accept this API key.`);
        apiKeys.add(id);
      } else apiKeys.delete(id);
      return args.key ? L(`Ключ для ${name || cfg.ai.api_url} сохранён`, `The key for ${name || cfg.ai.api_url} is saved`) : L('Ключ удалён', 'Key removed');
    }
    case 'open_url': return null;
    case 'iphone_state': return { paired: !!cfg.iphone.link && !iphonePairing, linked: !!cfg.iphone.link, pairing: iphonePairing, error: null };
    case 'iphone_pair': iphonePairing = { code: 'K7QM-4XPT', url: `${cfg.iphone.pwa_url}?pair=K7QM4XPT`, qr: MOCK_QR, until: Date.now() + 10 * MIN }; cfg.iphone.link = { key: '', up: '', down: '' }; return iphonePairing;
    case 'iphone_unpair': iphonePairing = null; cfg.iphone.link = null; return null;
    case 'phone_pin': phonePin = '482913'; return { pin: phonePin, until: Date.now() + 2 * MIN };
    case 'captcha_new': return { id: 1, problems: ['47 × 8', '512 + 389', '742 − 118 × 4'], wait_ms: 15000 };
    case 'day_stats': return {
      date: args.date, study_day: true, started_at: '2026-09-28T13:12:00+03:00', completed_at: null, planned_min: 330, actual_min: 148,
      blocks: [
        { name: L('Математика', 'Math'), planned_min: 90, actual_min: 90, journal_hours: 1.5, done: true, parts_done: 2, pauses: 1, pause_min: 6, note: L('скучно на интегралах, лез в телефон', 'integrals got boring, checked my phone') },
        { name: L('Словацкий', 'Spanish'), planned_min: 90, actual_min: 58, journal_hours: 0.75, done: false, parts_done: 1, pauses: 1, pause_min: 5 },
        { name: L('Экстернат', 'Thesis'), planned_min: 150, actual_min: 0, journal_hours: 0, done: false, parts_done: 0, pauses: 0, pause_min: 0 },
      ],
      journal_total: 2.25, pauses_count: 2, pauses_min: 11,
      pauses: [
        { start: '2026-09-28T13:40:00+03:00', end: '2026-09-28T13:46:00+03:00', minutes: 6, during: 'work', block: L('Математика', 'Math'), access_min: 0, extensions: 0 },
        { start: '2026-09-28T15:02:00+03:00', end: '2026-09-28T15:07:00+03:00', minutes: 5, during: 'break', block: L('Словацкий', 'Spanish'), access_min: 0, extensions: 0 },
      ],
      pause_access_min: 0, pause_access_extensions: 0, emergency_count: 0, emergencies: [], autolock: { time: '13:00', at: '2026-09-28T13:00:00+03:00', day_started_at: '2026-09-28T13:12:00+03:00', start_delay_min: 12 },
      breaks: [{ type: L('Обед', 'Lunch'), planned_min: 45, actual_min: 52, overrun_min: 7, start: '2026-09-28T14:40:00+03:00', end: '2026-09-28T15:32:00+03:00' }, { type: L('Сон', 'Nap'), planned_min: 20, actual_min: 20.5, overrun_min: 0.5, start: '2026-09-28T15:32:00+03:00', end: '2026-09-28T15:52:30+03:00' }], single_timer_min: 0,
    };
    default: console.log('[mock]', cmd, args); return null;
  }
}

export function overlayDemo(kind) {
  const d = {
    await: { kind: 'await', passive: false, title: L('Перерыв окончен', 'Break over'), text: L('Словацкий · часть 2 из 2', 'Spanish · part 2 of 2'), action: L('Начать часть 2', 'Start part 2') },
    break: { kind: 'break', passive: true, auto_hide_ms: 600000, title: L('Перерыв', 'Break'), text: L('Математика: часть 1 из 2 готова. Перерыв 10 мин.', 'Math: part 1 of 2 done. Break 10 min.') },
    block: { kind: 'block', passive: false, title: L('«Математика» закрыт', '“Math” closed'), text: L('1 ч 30 мин работы · пауз: 1 (6 мин)', '1 h 30 min of work · pauses: 1 (6 min)'), ask_note: true, block: 0 },
    day: { kind: 'day', passive: false, title: L('День закрыт', 'Day closed'), text: L('5 ч 30 мин учёбы. Блокировка снята.', '5 h 30 min of study. The lock is off.') },
    wake: { kind: 'wake', passive: false, force: true, title: L('Вставай!', 'Wake up!'), text: L('Сон окончен 5 мин назад', 'Nap ended 5 min ago'), action: L('Встал', 'I’m up') },
    segment: { kind: 'segment', passive: false, title: L('Обед окончен', 'Lunch over'), text: L('Дальше: Словацкий, часть 2 из 2', 'Next: Spanish, part 2 of 2'), action: L('Закончил обед', 'Done with lunch') },
    prep: { kind: 'prep', passive: false, title: L('Пора ложиться', 'Time to lie down'), text: L('Подготовка окончена. Сон и будильник пойдут от «Лёг».', 'Time’s up for getting ready. The nap and the alarm start from “In bed”.'), action: L('Лёг', 'In bed') },
    ask: { kind: 'ask', passive: false, title: L('Что сейчас?', 'What now?'), text: L('Блок закрыт 10 минут назад. Запусти таймер того, чем занят:', 'A block closed 10 minutes ago. Start a timer for what you’re doing:'), types: [{ name: L('Обед', 'Lunch'), minutes: 45 }, { name: L('Сон', 'Nap'), minutes: 20 }, { name: L('Прогулка', 'Walk'), minutes: 15 }] },
    nope: { kind: 'nope', passive: true, auto_hide_ms: 600000, title: L('Не-не-не', 'Nope'), text: L('Telegram — после учёбы', 'Telegram — after studying') },
  }[kind];
  return { ...d, demo: true };
}
