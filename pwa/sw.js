// Pushes from the PC (a shopping list, the end of a break or a segment, a workout, the coach): show the
// notification at once (iOS revokes silent pushes) and leave the list or the coach's word for the page.
self.addEventListener('install', () => self.skipWaiting());
self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

self.addEventListener('push', (e) => {
  let msg = {};
  try { msg = e.data ? e.data.json() : {}; } catch { msg = { title: 'ClockManage', body: e.data?.text() || '' }; }
  e.waitUntil((async () => {
    await self.registration.showNotification(msg.title || 'ClockManage', { body: msg.body || '', icon: 'icon-192.png', tag: msg.tag || 'meals' });
    const keep = async (name, what) => (await caches.open('cm')).put(name, new Response(JSON.stringify(what), { headers: { 'Content-Type': 'application/json' } }));
    if (msg.coach) try { await keep('coach.json', msg.coach); } catch { /* storage may be unavailable */ }
    // The end of a break, a workout and the coach are nothing to Meals.
    if (['day', 'sport', 'coach'].includes(msg.tag)) return;
    // 0.7.0, the version before the shopping list, calls it `picks`.
    const list = msg.list || msg.picks;
    try {
      const cache = await caches.open('cm');
      const kept = await (await cache.match('picks.json'))?.json();
      // The same list from the relay is better: it has the pictures and the links.
      if (list && !(kept?.at >= list.at)) await keep('picks.json', list);
      // 0.7.0 tells of a run that gave nothing only so: by a push without picks and without a tag.
      if (!list && !msg.tag) await cache.put('over', new Response());
    } catch { /* storage may be unavailable */ }
    for (const c of await self.clients.matchAll({ type: 'window' })) c.postMessage('meals');
  })());
});

self.addEventListener('notificationclick', (e) => {
  e.notification.close();
  e.waitUntil((async () => {
    const note = { meals: 'open', coach: 'coach' }[e.notification.tag];
    // iOS opens an installed app where it was, whatever the URL: the page finds this note.
    if (note) try { await (await caches.open('cm')).put(note, new Response()); } catch { /* storage may be unavailable */ }
    const [page] = await self.clients.matchAll({ type: 'window', includeUncontrolled: true });
    if (!page) return self.clients.openWindow('./');
    if (note) page.postMessage(note);
    return page.focus();
  })());
});
