// What the iPhone web app's pictures show, shaped as the PC sends it.
const MIN = 60000;

/** The shopping list of the mock's `meals_state` as `for_phone` in core/src/meals.rs makes it. */
export function phoneList({ list, lines, pins, have, covers_diet }) {
  const brief = (all) => Object.fromEntries(Object.entries(all).filter(([, value]) => value !== false && value !== ''));
  const venues = list.stores.map(({ name, kind, special, to_try, url, km, eta, image, items }) => brief({
    name, store: true, kind, special, to_try, url, km, eta, image,
    dishes: items.map(({ name, amount, group, season, pack: { id, ...pack }, others }) => brief({
      name, amount, ...pack, group, season, pin: pins.includes(name), have: have.includes(name), another: others.length > 0,
    })),
  }));
  return { at: list.at, service: list.service, groups: list.groups, covers_diet, venues, ...lines };
}

/** A made-up day (`publish_day` in backend/src/iphone.rs): Math done, Spanish in its second part,
 *  then lunch and Thesis. */
export function demoState(lang = 'en', now = Date.now(), { meals = true, diet = '', sport = null, coach = false } = {}) {
  const L = (ru, en) => (lang === 'ru' ? ru : en);
  const from = now - 12 * MIN - 25000;
  const blocks = [
    { name: L('Математика', 'Math'), minutes: 90, done: true, started: true, parts: 2, parts_done: 2, min_minutes: 1, kind: 'study' },
    { name: L('Словацкий', 'Spanish'), minutes: 90, done: false, started: true, parts: 2, parts_done: 1, min_minutes: 1, kind: 'study' },
    { name: L('Обед', 'Lunch'), minutes: 45, done: false, started: false, parts: 1, parts_done: 0, min_minutes: 1, kind: 'break' },
    { name: L('Экстернат', 'Thesis'), minutes: 150, done: false, started: false, parts: 4, parts_done: 0, min_minutes: 1, kind: 'study' },
  ];
  const entry = (o) => ({ paused: false, elapsed_ms: 0, alarm: false, prep: false, stopwatch: false, block: null, subtitle: '', ...o });
  const timeline = [
    entry({ from, until: from + 45 * MIN, kind: 'work', title: L('Словацкий', 'Spanish'), subtitle: L('часть 2 из 2', 'part 2 of 2'), block: 1, dur_ms: 45 * MIN, blocks_work_ms: [90 * MIN, 45 * MIN, 0, 0] }),
    entry({ from: from + 45 * MIN, until: null, kind: 'await', title: L('Обед', 'Lunch'), subtitle: L('после «Словацкого»', 'after Spanish'), block: 2, dur_ms: 0, blocks_work_ms: [90 * MIN, 90 * MIN, 0, 0] }),
  ];
  const day = { version: 'demo', server_now: now, lang, date: '', kind: 'full', study_day: true, started: true, completed: false, day_end: '22:00', day_end_at: now + 8 * 60 * MIN, done_at: null, blocks, timeline };
  return {
    link: { up: 'cmdemoup', down: 'cmdemodown', key: '' }, vapid: '', pc: 'Home PC', subscribed: true, lang, tab: 'today',
    diet: { text: diet, at: 1 },
    coach: coach ? demoCoach(lang, now) : undefined,
    day: { day, meals, sport: sport && { ...demoSport(lang, now, sport), coach }, pc: 'Home PC', theme: null, at: now - 40000, offset: 0 },
  };
}

/** What the coach said and the races one can still enter (`for_phone` in core/src/coach.rs). */
function demoCoach(lang, now) {
  const L = (ru, en) => (lang === 'ru' ? ru : en);
  const day = (n) => new Date(now + n * 24 * 60 * MIN).toLocaleDateString('sv');
  const race = (n, name, place, distances, more) => ({ name, date: day(n), last_day: null, place, distances, page: `https://example.com/${n}`, photo: null, until: null, checked: now - 25 * MIN, ...more });
  const races = [
    race(40, 'Old Bridge Half Marathon', 'Praha', ['10k', 'half']),
    race(68, 'Green Hills Run', L('Beroun · 28 км', 'Beroun · 28 km'), ['10k']),
    race(96, 'Pine Lake Marathon', L('Poděbrady · 50 км', 'Poděbrady · 50 km'), ['half', 'marathon'], { last_day: day(97), until: day(80) }),
  ];
  const at = now - 26 * 60 * MIN;
  const word = {
    at, mood: 'happy', race: races[2].page,
    headline: L('Три из трёх: всё в порядке', 'Three of three: fine as it is'),
    text: L('На прошлой неделе цель взята, уже пятую неделю подряд. До этого бывало по одной-две тренировки в неделю: вы ходите гораздо стабильнее.', 'Last week you met your goal, for the fifth week in a row. Before that there were weeks with one workout or two: you have become much steadier.'),
    next: L('Держите три дня, а одну тренировку сделайте спокойной пробежкой на 30–40 минут.', 'Keep the three days, and make one of them a calm run of 30 to 40 minutes.'),
  };
  return { t: 'coach', word, races, home: true, near: L('До 50 км от вашего адреса', 'Up to 50 km from your address'), at_work: null, failed: null, looked: at, fresh: 36 * 60 * MIN, at: now - MIN, since: now - MIN };
}

/** Today's workout as the PC sends it (`for_phone` in backend/src/sport.rs) in `state`: rest, planned,
 *  soon, window, going, late, gym, done, skipped or missed. The gym is on Mon, Wed and Fri, and always today. */
function demoSport(lang, now, state) {
  const starts = now + ({ planned: 120, soon: 24, window: -35, going: 12, late: -132, gym: -45, done: -110, missed: -320 }[state] ?? 60) * MIN;
  const until = starts + 120 * MIN;
  const visit = { gym: { from: now - 47 * MIN, to: null, start: 'iphone', end: 'iphone' }, done: { from: now - 107 * MIN, to: now - 24 * MIN, start: 'iphone', end: 'iphone', effort: 4 } }[state] || null;
  const today = (new Date(now).getDay() + 6) % 7;
  const week = [0, 1, 2, 3, 4, 5, 6].map((i) => (i === today && state === 'rest' ? 'none' : i !== today && ![0, 2, 4].includes(i) ? 'none' : i < today ? 'done' : 'planned'));
  if (state === 'done' || state === 'skipped') week[today] = state;
  const done = week.filter((d) => d === 'done').length;
  // As `Journal::months` in core/src/sport.rs has them: a week belongs to the month of its Thursday.
  const months = [];
  [1, 3, 2, 3, 1, 2, 3, 3, 3, 3, 3, done].forEach((days, i, all) => {
    const thursday = new Date(now + (3 - today + 7 * (i + 1 - all.length)) * 24 * 60 * MIN);
    const first = new Date(thursday.getFullYear(), thursday.getMonth(), 1).toLocaleDateString('sv');
    if (months.at(-1)?.first !== first) months.push({ first, weeks: [], met: 0, of: 0 });
    const month = months.at(-1);
    month.weeks.push(days);
    month.going = i === all.length - 1;
    if (days >= 3 || !month.going) { month.of += 1; month.met += days >= 3 ? 1 : 0; }
  });
  const next = [1, 2, 3].map((n) => new Date(now + n * 24 * 60 * MIN)).find((d) => [1, 3, 5].includes(d.getDay()));
  return {
    now: { state, starts, until, ends: until + 90 * MIN, visit, note: '', next: next.toLocaleDateString('sv'), week, today, done, streak: done < 3 ? 5 : 6, months: months.slice(-3) },
    place: lang === 'ru' ? 'Спортзал' : 'Gym', goal: 3, lead_min: 30, repeat_min: null, link: 'https://ntfy.sh/cmdemo/send?in=3d&tags=3d&m=',
  };
}
