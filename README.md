<div align="center">

<img src="docs/media/cover.png" alt="ClockManage in dark and light theme" width="820">

# ClockManage

**A deep-work timer for Windows and Linux that blocks distractions for real — and lets Claude run your day.**

[![Windows 10/11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D4?logo=windows&logoColor=white)](#install)
[![Linux](https://img.shields.io/badge/Linux-deb%20%7C%20AppImage-FCC624?logo=linux&logoColor=black)](#linux)
[![Tauri 2](https://img.shields.io/badge/Tauri-2-24C8DB?logo=tauri&logoColor=white)](https://tauri.app)
[![Rust](https://img.shields.io/badge/Rust-core-B7410E?logo=rust&logoColor=white)](core)
[![MCP](https://img.shields.io/badge/MCP-30%20tools-6E56CF)](#claude-runs-your-day-mcp)
[![Android](https://img.shields.io/badge/Android-companion-3DDC84?logo=android&logoColor=white)](#android-companion)
[![iPhone](https://img.shields.io/badge/iPhone-web%20app-555?logo=apple&logoColor=white)](#iphone-companion)
[![Languages](https://img.shields.io/badge/UI-English%20%7C%20Russian-555)](#good-to-know)

[Install](#install) · [Features](#features) · [MCP](#claude-runs-your-day-mcp) · [Android](#android-companion) · [iPhone](#iphone-companion) · [Development](#development)

</div>

---

Plan your day as study blocks, press **Start day**, and ClockManage does the rest: it runs each block in focused parts with breaks, rings when a break is over, and keeps Telegram, Discord, Shorts and whatever else you listed **closed until the work is done**. No browser extension to switch off, no "just five minutes": blocked sites are cut off in `hosts` and browser policies, and blocked apps simply can't start (on Linux they are closed within a second).

And because it speaks [MCP](https://modelcontextprotocol.io), Claude can see where you are, rearrange the rest of the day, add a site to the block list or lock everything for two hours — when you ask it to.

<div align="center">
  <img src="docs/media/timer.gif" alt="The timer: a wavy progress ring, pause and resume" width="860">
  <br><sub>The ring breathes while you work. Pause stops the clock honestly — and shows how long you've been away.</sub>
</div>

## Features

### A day, not a stopwatch

Every weekday gets a type — **Full**, **Light** or **Day off** — each with its own plan template and lock setting. A fresh install starts with a week of days off: pick your study days in *Settings → Week*. Need a break? Add **time off** there, from one date to another, or ask Claude: every day of it is a day off with no plan, no lock and no autolock, and after it the week schedule goes on untouched. Today starts from its template; edit it on the **Plan** screen or let Claude do it. A block of 90 minutes runs as 45 + 45 with a 10-minute break, blocks are 20 minutes apart, and breaks never eat into study time. The day end (22:00 by default) is the hard stop: the lock lifts then even if the plan isn't done, and you can move it for today only — every shift goes to the log.

<div align="center">
  <img src="docs/media/plan.png" alt="Plan screen" width="49%">
  <img src="docs/media/today-light.png" alt="A break, light theme" width="49%">
</div>

### Breaks that wait for you

When a break ends the timer **doesn't** quietly carry on: a hand-drawn alarm pops up over everything and keeps ringing every minute until you press **Start part 2**. The lock stays on while it waits. When a block closes you get a little trophy and one line to answer — *what was boring, what distracted you?* — that lands in your log.

<div align="center">
  <img src="docs/media/alarm.gif" alt="Break over alarm" width="45%">
  <img src="docs/media/block.gif" alt="Block closed, with a note field" width="45%">
</div>

### Blocking that bites

| What | How |
|---|---|
| Domains — `x.com`, `twitch.tv`, `web.telegram.org` | a section in `hosts` + `URLBlocklist` policies of Chrome, Chromium, Edge, Brave, Vivaldi, Yandex and Firefox |
| Paths — `youtube.com/shorts` | browser policies only, so the rest of YouTube keeps working |
| Apps — `Telegram.exe`, `Discord.exe` | can't start (a tiny guard runs instead and says *Nope*); already running ones are closed within a second. On Linux they are closed within a second after they start |

During a study day the block list **can only grow**, while the time settings stay yours: change the day end, the breaks or the work parts any time — what would loosen today (an earlier day end, longer breaks) starts tomorrow, and today's day end moves on the Today screen. The app can't be quit from the tray, and if the process is killed, `hosts` and policies stay in force while Task Scheduler (on Linux, a systemd user service) brings it back within 5 minutes. Want your breaks free? **Blocking → Access in breaks** opens everything while a break's timer runs — in every break (the default on a new install), only in the break between blocks, or never; a pause stays locked. A running break can get **+5 min** longer, 15 minutes a day at most. Need out for real? **Emergency access** opens everything for 10 minutes after you type a long phrase by hand (pasting is disabled), and it goes to the log.

<div align="center">
  <img src="docs/media/blocking.png" alt="Blocking screen" width="62%">
  <img src="docs/media/nope.gif" alt="Nope: a wagging finger" width="30%">
</div>

### Lunch, naps and walks

**Segments** are non-study time with a countdown — or untimed, as a stopwatch. Pick one in a break, or during a work part to have it start instead of the break after it (a walk in the next break); pick its length with **−** / **+** (5 minutes at a time up to an hour, then 15) up to the type's limit (a walk: 30 min, up to 1.5 h) and see until when it runs. While it runs, **−5 min** / **+10 min** change it. A countdown ends by itself — no "I'm back" needed: the next queued segment starts, or the timer waits for the next part with **+10 min** in case you're still out; back early, **Back · start** ends it and starts the part in one press. Put segments in the plan ("lunch after Math") and they start by themselves when the block before them closes. A **nap** waits while you get ready, counts from the moment you press **In bed**, and ends with an alarm that won't stop until you press **I'm up** — even with the sound off. Segments never count as study, but the forecast "does the rest of the plan still fit?" takes them into account. Sites and apps stay closed during a segment, unless its type opens access (*Settings → Segments → Access*; lunch does in a new config): then they open for the length it started with (from the plan or picked at launch, up to the type's limit), once a day per type — a second lunch keeps the lock. Stretched longer with **+10 min**, it runs on with the lock back. During the lock a type can't get access or a higher limit.

<div align="center">
  <img src="docs/media/nap.png" alt="Getting ready for a nap" width="56%">
  <img src="docs/media/wake.gif" alt="Nap alarm" width="36%">
</div>

### A journal that writes itself

Every day is logged: actual time per block, pauses, segments, emergency accesses, your end-of-block lines. The **Week** view adds it up into journal hours per subject (each block rounded down to 0.25 h) and marks the days of time off — one click copies it as a table for a spreadsheet. **Trends** tracks weekly study hours, a 28-day consistency strip, clean streaks without emergency access, average autolock start delay, subject breakdown, and a searchable feed of all end-of-block reflections. JSON and CSV export are one click too.

<div align="center">
  <img src="docs/media/log.png" alt="Log of a day" width="49%">
  <img src="docs/media/week.png" alt="Journal hours of a week" width="49%">
</div>

### Looks good doing it

Material 3 with your own colour: pick a swatch — or any colour by its hue and vividness, seeing the theme it makes — and the whole scheme is rebuilt from it, spreading across the window from where you clicked. Light, dark or follow the system. Hand-drawn illustrations "boil" like a cartoon while they move. Springy navigation, a cascade of content on every screen.

<div align="center">
  <img src="docs/media/theme.gif" alt="Changing the colour and the theme" width="49%">
  <img src="docs/media/tour.gif" alt="Moving between screens" width="49%">
</div>

### A mini timer that stays on top

A small always-on-top pill with the countdown and one button that does the right thing — pause, resume, start the next part, *In bed*. Drag it anywhere; there's a high-contrast variant for busy wallpapers.

<div align="center">
  <img src="docs/media/mini-dark.png" alt="Mini timer, dark" width="380">
  <img src="docs/media/mini-light.png" alt="Mini timer, light" width="380">
</div>

### Focus lock

"Block everything for 2 hours" — any day, even on a day off or after the study day ended. It can only be extended, never lifted early (except by your own emergency access), and survives a restart.

### Autolock before the day starts

Most time gets lost *before* the first block: one more video, one more chat. So on Full and Light days the block list goes on by itself at **13:00** if you haven't pressed **Start day** yet — sites, apps and the paired phone, as during a block. Five minutes before, a notice warns you. It holds until **Start day** (then the day's usual rules take over) or the day end, which meanwhile only moves later; only emergency access opens it early. Start before 13:00 and nothing happens. The day log records when it went on and how many minutes later the day started — the *start delay*. A restart or a power cut doesn't drop it. The time is set per profile in *Settings → Study day → Autolock before the start*, or ask Claude (`set_autolock`); a day off never has one. An earlier time applies at once. A later time, or turning it off, takes the emergency phrase typed by hand and starts only the next day: today keeps its time, the change goes to the day's log, and until then *Settings* shows it under the profile with **Cancel**. Claude can only move it earlier.

### Food that fits your diet

Meals is optional and off until you turn on *Settings → Meals → Shopping list*. Until then none of it runs or goes online, and the **Meals** screen and its MCP tools stay hidden.

Out of the box the diet aims at the brain, after the MIND diet: leafy greens, berries and nuts every day, oily fish, slow carbs, no sugar spikes or heavy lunches. Two more ready diets keep the brain rules and add more protein or fewer calories. Pick one, or write your own — or paste yours to Claude and say *"save this as my diet"*. Type your address in *Settings → Address* and pick the days: on Mondays and Thursdays by default, when the study day closes, an agent makes a **shopping list** of what the diet needs until the next one (never drinks), from the grocery stores of a delivery service (so far Wolt) that deliver to you. On a day without study it comes at a set time (18:00), during time off not at all. **New list** asks for one right away; made the evening before one of the days, it takes that day's place.

A list is from at least ten stores (fewer only where no more have what fits, or when you ask Claude for fewer), so you choose where to buy this time. On top is the main store: one order there has what these days need from every part of the diet, or from most of them; the line above it says which. Under it come the **special shops** (a Korean or Italian shop, a butcher, a fish shop) for a change, then the **everyday stores**; each adds three or more foods of its own, the one that delivers soonest stands first and the ones closed now last. Usually one of them is marked **To try**: it was on none of the last eight lists. *Foods* shows the same list by food group. The foods change too; a leaf marks what is in season, and the last line names what was left out because you have it. Point at a product, and it says why the agent picked it. The button that comes up on the product, or next to a store's name, copies the name. In a narrow window, where most products are only words, open the store first. A press on a store opens it in place with these reasons, the exact products and their prices. There the ⋯ menu of a product steers the next lists: **I have it** (left out of the next one), **On every list** (up to five foods), **Not for me** (never offered again); **Find another in this store** swaps the product for a similar one. The agent is told that what you exclude or limit wins over what the diet recommends: add "no spinach on its own" under the default diet, and it leaves packs of spinach out, also among the similar products to swap for. Every product is a link straight to it on Wolt, where you add it to the basket and order; ClockManage never fills the basket or orders anything.

<div align="center">
  <img src="docs/media/meals.png" alt="Meals screen: the shopping list store by store, each product a link to Wolt" width="80%">
</div>

The agent is Claude Code by default: ClockManage finds it by itself and runs it on its own login (run `claude` once and `/login`), without your user settings and hooks, asking for Sonnet 5.6, allowed only the meal tools. It works through the MCP server, so leave that on. A list takes 2–4 minutes and comes out of the limits of your Claude plan.

Who does the work is set up in *Settings → AI*, once for everything in the app that needs an AI. With **your own API key** ClockManage makes the lists itself, without Claude Code and the MCP server. The key can be from Anthropic, OpenAI, Google Gemini, DeepSeek or OpenRouter, or from any other service that works like OpenAI's API (xAI, Mistral, or a program on this PC such as Ollama or LM Studio): type its address and the model. A saved key goes only to the address it was checked at: type another address, and the key has to be entered again. **Create a key** opens the right page of the service, and **Check and save** asks its model one short question before it keeps the key. Each service has a default model; name another one if you like, as long as it can call tools. A run fills about 100,000 tokens of its context window, so a model on this PC needs one of 128,000 (Ollama usually starts with less: raise the context length in its settings). You pay the service for each list. With Claude Sonnet 5.6 that is about $0.50, so $4–5 a month for two lists a week and $15–17 for one every day; with other models it depends on their prices. A list takes under a million tokens, most of them read from the cache, and a run stops at 3 million whatever happens.

**Custom command** runs Codex, Gemini CLI or any other agent with MCP instead: the task comes on stdin, `{mcp_url}` and `{mcp_config}` are filled in. A run for a shopping list has an address of its own there, so a list that comes after the run was stopped (it has 10 minutes) doesn't replace a newer one.

New lists also come to the paired iPhone as notifications; its **Meals** page shows the list, asks for a new one and edits the diet: see [iPhone companion](#iphone-companion).

Wolt has no public API for customers: ClockManage reads the same pages wolt.com does, without logging in. Wolt's terms don't allow automated access, and the pages can change — then no new list comes until ClockManage is updated. The agent gets no nutrition data: it judges products by their names and descriptions. Prices show in the store's own currency (euro, koruna, złoty, ruble…).

### Get to the gym

Sport is optional too: off until you turn on *Settings → Sport → Workout reminders*, and until then none of it runs or goes online. Pick your workout days, the time you can come in (any time between 18:30 and 20:30, say, or one exact time), how long a workout takes and how many a week you want. On a workout day the PC reminds you half an hour before, with a card over everything: **I'm going**, **Got it** or **Skip today**. Turn on *Repeat*, and the card comes again every 10 minutes until you are at the gym, with **In 10 min** in place of **Got it**.

How does it know? The iPhone says so by itself: two automations in Apple's Shortcuts app send one word when you **arrive** at the gym and one when you **leave**. Nothing to install and no account, your phone stays in your pocket, and no location ever leaves it. The [step-by-step guide](docs/sport.md) sets them up in about ten minutes; **Sport → Settings** has your link, a QR code and a live list of what came from the iPhone, so you see at once that it works. Without an iPhone, press **I'm there** and **I'm done**.

<div align="center">
  <img src="docs/media/sport.png" alt="Sport screen: at the gym, the week, the iPhone's last signal and the recent workouts" width="80%">
</div>

The **Sport** screen counts the visit in a ring, then keeps it: when you came and left, how hard it was in one tap, the week's goal, how many weeks in a row you met it, and the last three months week by week. *Log a workout* adds one without the gym, or one that was missed in the last week, the pencil corrects the times, and the visits show in the **Log** too, on the days it lists (a day with the PC off isn't there). A paired iPhone gets the reminders as notifications and has a **Sport** page with the same buttons.

A stay of under 20 minutes doesn't count: that is a walk past the gym (there and back, too), or a test. A visit whose departure never came ends by itself with your usual length.

### A coach that finds you a race

Sport also has an AI coach with a face, off until you turn it on in *Sport → Settings → AI coach*. It does two things by itself, and the buttons of the **Running** tab have it do either one right away.

It **finds races near you that you can still enter**: 10 km races, half marathons and marathons of the next twelve months, no farther than 25, 50 (as it is at first), 100, 200 or 500 km in a straight line from your address — the one of *Settings → Address*, which Meals uses too — or, until you add it, from the city of your time zone. Races farther away never show. The best ones stand first, near and soon weighed together: a race in your own town comes before one at the edge of that circle even when it is half a year later. You choose how often it looks: every day, every 3 days, once a week (as it is at first), every 2 weeks or once a month. Each race is a card with its picture, the day, the place with the kilometres to it, and the distances. A press opens the organiser's page, where you enter.

And it **watches your goal**. You set how many workouts a week you want, and every Monday the coach compares the week that is over with that: three of three is fine as it is, two or one it notices. Then it looks at the months: in how many weeks you met the goal, and whether you get steadier or the rhythm falls apart. It says so in a few sentences, with one next step and, if one fits your shape, a race; its face shows how it goes. It knows what Sport knows — no distances and no paces — and what you write under *About you*. It is an AI, not a doctor.

<div align="center">
  <img src="docs/media/running.png" alt="Sport, the Running tab: the coach's face, what it says about the training, and the races one can still enter" width="73%">
  <img src="docs/media/iphone-running.png" alt="The same on the iPhone" width="23%">
</div>

**Sold-out races don't show.** A calendar's or the AI's word that entries are open isn't enough: a race gets in only when the app itself has read the organiser's sentence that entries are open, or has seen the entry form with your distance in it. It must also be able to read the page where one enters, on whatever site that is, so a race whose form is behind a login is left out. A button to enter proves nothing, because it often stays when the last place is gone. Words like *sold out*, *full* or *waiting list* on any of its pages keep it out, unless the AI has said of each that it is about something else, such as another distance or an earlier year; *Half marathon: sold out* keeps a half marathon out whatever the AI says. The app reads the same pages again twice a day, and once more when you open a race on the PC: when anything new stands there, or a last day they named is over, the card is gone until the AI has looked again (or the page is as it was), and so is one whose pages gave no answer for a day and a half. What can't be told for sure stays out, so you will miss races that do have places. Still, no check is perfect: look at the organiser's page before you book a hotel.

The races come from the calendar [running.life](https://running.life) and the organisers' pages it leads to. That is mostly Europe; Russia, Ukraine, Kazakhstan and Turkey aren't in it. Claude Code also searches the web, while with your own API key only the calendar is used. Who does the work is set up in *Settings → AI*, as for [Meals](#food-that-fits-your-diet). Looking for races takes 2 to 10 minutes and 0.5 to 1 million tokens, most of them read from the cache: from the limits of your Claude plan, or up to about $1 with Claude Sonnet 5.6 and your own key. Looking at the training takes about a minute and little of either.

By itself the coach works between 9:00 and 21:00. Its news come as a notification on the PC and on the paired iPhone; those of a run by itself wait for the end of a part of study. The iPhone's **Sport** page has the same **Running** tab with the same buttons.

## Claude runs your day (MCP)

ClockManage runs a local MCP server (`127.0.0.1` only) on port 47812. If another program already holds 47812 at the first start (ClockManage of another Windows account, say), it takes the next free one. After that the port never changes by itself, so Claude keeps the address: if another program holds it, *Settings → MCP for Claude* says so, and the server takes the port as soon as it's free. To use another one (1024–49151), type it in **Settings → MCP for Claude → Port**. An older install keeps the port it already has, unless that port is 49152 or above: Windows reserves ports in that range at boot, so the server picks a new one once, the same way. The exact address and a ready-to-paste command are in the same place:

```sh
claude mcp add --transport http clockmanage http://127.0.0.1:47812/mcp
```

Then just talk:

> - *"I'm behind on the thesis — move lunch after it and cut Spanish to one hour."*
> - *"How many hours did I study this week? Give me the table for the journal."*
> - *"Block Reddit and Steam and lock everything until 18:00."*
> - *"Close the current block, I'm done with math for today."*
> - *"I get up at 7 — make it night until 7 and hold for 3 seconds."*
> - *"On Light days lock everything at 11:30 if I haven't started yet."*
> - *"I'm off from November 2 to 9 — no study and no locks those days."*
> - *"Make the breaks between parts 15 minutes and turn the sounds off."*
> - *"Here's my diet from the nutritionist — save it. Then make me a new shopping list."*
> - *"How does my training go? And find me a half marathon in May that isn't sold out."*

| Tool | What it does |
|---|---|
| `get_session_state` | what's running now: block, part, break or segment, time left, whether the lock is on |
| `get_today_stats` | actual time per block, journal hours, pauses, segments, notes, the autolock, the start delay and later autolocks set with the phrase — today or any `date` |
| `get_week_stats` | journal hours for a week by subject and day, with a ready TSV |
| `get_plan` | today's plan, all templates (with their autolock time), the weekday schedule, the next 7 days (time off shows as such), today's autolock and the time off ahead |
| `set_plan` | replace today's plan or set one for a future date; reorder anything, close a started block "as is" |
| `set_template` · `set_week_schedule` | edit the Full / Light / Day off templates and which weekday gets which |
| `set_day_end` | move today's day end once, with a reason for the log |
| `set_night_start` | the night start guard: until when it's night, whether after the day end too, how long to hold — or off |
| `set_autolock` | the autolock of the Full or Light profile, earlier only: a time like 13:00 (later or off is yours, with the emergency phrase) |
| `set_time_off` | time off from study for any dates — days off with no plan and no lock — or take it out again |
| `set_block_note` | save your line about a block |
| `finish_block` | close the current block at the time worked — two steps, needs your explicit "yes" |
| `get_blocklist` · `add_to_blocklist` · `remove_from_blocklist` | read and edit the block list (removing only outside the lock) |
| `start_focus_lock` | block the whole list right now for N minutes; can only be extended |
| `get_settings` · `set_settings` | read every setting and change any of them in one step — as far as *The agent changes settings* allows |
| `get_diet` · `set_diet` | read and replace your diet, with the delivery service and your address |
| `food_search` | the grocery stores that deliver to you, or their products by a query, in one store or in all of them |
| `get_shopping_list` · `set_shopping_list` | read the shopping list, the foods of the last ones and your marks; save a new list or a changed one: shown on the Meals screen and pushed to the paired iPhone |
| `get_training` · `set_coach_word` | read how you train: the last 12 weeks, the months against your goal, what you told the coach; have the coach of Sport say something new about it |
| `get_races` · `find_races` · `read_race_pages` · `add_races` | the races you want and have; look through the calendar around your home and read the organisers' pages; save races to the Running tab — the app takes only those it can see are open, and none that is too far |

The five about food are there only while [Meals](#food-that-fits-your-diet) is on, the last six only while the [coach](#a-coach-that-finds-you-a-race) of Sport is.

The rules hold for the agent too: it can't erase worked time, can't shrink the block list during the lock, and can't close a block without asking you. How far it changes settings is yours to pick in **Settings → MCP for Claude → The agent changes settings**: *Outside study* (the default) — only while no lock is on; *Always* — even during study, where the lock rules don't bind it; *Never* — it only tells you what to change, and every tool that changes settings refuses. During study you can only make this stricter. The agent never touches this choice, the MCP server, paired phones, your address or *Settings → AI* (who does the work, the command, the AI service, its model and address). Every change it makes shows up in the app as *"The agent changed …"*, so you always know it wasn't you.

## Android companion

A native app under a megabyte. Pair it on the same Wi-Fi: **Settings → Phone → Pair a phone** on the PC, **Find PC** and the PIN on the phone. It looks like the PC and speaks its language — the same colours, light or dark, and four pages under a navigation bar (swipe or tap): **Today** with the timer in a wavy ring on a card that changes colour with the phase, **Plan** with the current block highlighted, **Blocking** and **Settings** (the PC, notifications, the language, the version). It shows the timer and the plan, pauses and starts parts, starts segments and changes their length (**−5** / **+10**, **Back · start**), opens emergency access with the same phrase as the PC, keeps counting when offline, rings at the end of a break, has a home-screen widget — and blocks the chosen apps and the PC's sites on the phone through Accessibility (the app walks you through turning it on, including Android 13+'s *Allow restricted settings* for an app installed outside Google Play). While the phone's screen is on it stays connected to the PC, so a lock started there closes the app on screen within a second; the autolock and the end of an access window come on time even offline. Traffic over Wi-Fi is authenticated with HMAC and encrypted with AES-256-GCM, a recorded request played back is refused, pairing hands over the key through a one-off ECDH exchange (a recording of it can't be opened by trying PINs), and when you update the desktop app the phone verifies the downloaded APK's SHA-256 before installing it.

Google Play Protect may refuse an APK opened from a browser, a messenger or a file manager (*App blocked to protect your device*): it blocks apps from those sources that ask for Accessibility. Install it from the PC over USB instead: turn on *USB debugging* in the phone's *Developer options*, connect the cable and run `adb install ClockManage-android-<version>.apk`. Or turn off *Play Store → Play Protect → ⚙ → Scan apps with Play Protect* for the install and turn it back on afterwards.

## iPhone companion

A web app at **[nikgob.github.io/ClockManage](https://nikgob.github.io/ClockManage/)**, served by GitHub Pages: nothing to install from the App Store, no account. It looks like the Android app, in the PC's colours and language: pages under a bar at the bottom (tap or swipe) — **Today** with the timer in a wavy ring on a card that changes colour with the phase, **Plan** with the current block highlighted, **Meals** and **Sport** while they are on, and **Settings** (the PC, notifications, **Pair again**). It only shows the day: no buttons for the timer, and nothing on the iPhone is blocked — a web app can't close other apps.

1. On the PC open **Settings → Phone → Pair an iPhone**. It shows a QR code and an 8-character code for 10 minutes.
2. Scan the QR code with the iPhone camera: the web app opens with the code in its link.
3. Tap **Share → Add to Home Screen** (in Safari or Chrome; notifications need iOS 16.4 or newer) and open ClockManage from the Home Screen. It connects by itself; or type the code there.
4. Tap **Allow notifications** (in *Settings*, or on *Meals*). iOS sends notifications only to a web app opened from the Home Screen.

<div align="center">
  <img src="docs/media/iphone-today.png" alt="The iPhone web app: Today, the timer in a wavy ring" width="24%">
  <img src="docs/media/iphone-plan.png" alt="The iPhone web app: the day plan" width="24%">
  <img src="docs/media/iphone-picks.png" alt="The iPhone web app: the shopping list" width="24%">
  <img src="docs/media/iphone-diet.png" alt="The iPhone web app: the diet" width="24%">
</div>

The PC sends the day when it changes (a block starts, a pause, a new plan) and every 10 hours; in between the iPhone counts the timer by itself, and *Today* says when the last update came. The end of a break or a segment comes as a notification too. While Meals is on, a notification brings each new shopping list, and *Meals* shows it like the PC does, but without the reasons and with the delivery times of when the list was made: a press on a store opens it in place, every product there opens on Wolt, where you order, and its ⋯ steers the next lists the same way. **New list** asks the PC for one right away: the PC must be on, and the notification comes in 2–4 minutes. Under *Diet* pick a ready diet or edit your own, then **Save the diet**: the PC takes it within a minute. While Sport is on, the workout reminders come as notifications, and the **Sport** page has today's workout with its buttons, the week, and the two links for the [arrival and departure automations](docs/sport.md) to copy; the automations themselves work without pairing. While the [coach](#a-coach-that-finds-you-a-race) is on, that page also has the **Running** tab: what the coach says, the races one can still enter, and **Ask again** and **Find races**, for which the PC must be on. The iPhone shows races for up to 12 hours after it last heard from the PC: a later "sold out" may not have reached it. **Pair again** starts over with a new code from the PC. The PC and the iPhone talk with end-to-end encryption, the PC through [ntfy.sh](https://ntfy.sh) and the iPhone through Mozilla's push service (the one behind Firefox's notifications) or, where the PC can't reach it, ntfy.adminforge.de, another public ntfy server; the PC sends the pushes itself: no account, no keys, no server of your own. A fork can serve its own copy of the web app: in the fork turn on *Settings → Pages → Source: GitHub Actions*, allow workflows on the *Actions* tab and run *Actions → pwa → Run workflow*, then set *Settings → Phone → Web app address* to `https://<user>.github.io/ClockManage/`.

## Install

1. Download `ClockManage_<version>_x64-setup.exe` from [Releases](https://github.com/NikGob/ClockManage/releases) or from the latest run in [Actions → build](https://github.com/NikGob/ClockManage/actions/workflows/build.yml) (artifact `ClockManage-<version>-setup`; the Android APK is next to it).
2. Run it. A new version installs over the old one — settings and the log are kept. From 0.5.0 on the app updates itself from Releases (see [Good to know](#good-to-know)).
3. ClockManage asks for **administrator rights**: without them it can't write `hosts` and browser policies or close blocked apps. On first start it registers itself in Task Scheduler, so it starts at sign-in without a UAC prompt.

Uninstalling from *Apps & features* rolls back everything ClockManage wrote to the system.

### Linux

1. Download `ClockManage_<version>_amd64.deb` (Ubuntu 22.04, Debian 12, Mint 21 or newer) or `ClockManage_<version>_amd64.AppImage` (other distributions with glibc 2.35 or newer) from [Releases](https://github.com/NikGob/ClockManage/releases), or from the artifact `ClockManage-<version>-linux` of the latest run in [Actions → build](https://github.com/NikGob/ClockManage/actions/workflows/build.yml).
2. Install the .deb with `sudo apt install ./ClockManage_<version>_amd64.deb` and start ClockManage from the app menu. For the AppImage: `chmod +x` it and run it.
3. The app runs as you. Only `hosts` and the browser policies belong to root: for them the .deb installs a polkit rule that lets the signed-in user run one root step (`clockmanage --block-sites`, through `pkexec`) without a password. **The AppImage has no install step, so it closes blocked apps but doesn't block sites.**

ClockManage starts when you sign in (an entry in `~/.config/autostart`), and a systemd user service (`~/.config/systemd/user/clockmanage.service`) brings it back within 5 minutes if it is killed. `sudo apt remove clock-manage` takes the `hosts` section and the browser policies out.

What works differently from Windows:

- Blocked apps go by their process name: `Telegram.exe` in the list matches the process `Telegram` (Telegram from telegram.org). Ubuntu's own Telegram package runs as `telegram-desktop`: add that name. Apps under Wine match by their `.exe` name.
- A blocked app can start and is closed within a second: Linux has no way to stop it before it starts. A browser tab showing a blocked site gets no *Nope* (other apps' window titles can't be read on Wayland).
- Sites: `hosts`, a policy file of Chrome, Chromium, Edge, Brave, Vivaldi, Opera and Yandex in `/etc/…/policies/managed/` (read at once) and rules in `/etc/firefox/policies/policies.json`. Flatpak browsers read neither.
- The tray icon opens its menu on a click; there is no click-to-open. The mini timer and the alarm stay on top on X11; under Wayland the compositor may not keep them on top or where they were.
- Updates: the AppImage downloads and installs a new version by itself, as on Windows, if it can write to its folder and the desktop reports idle time: GNOME, Cinnamon, Wayland compositors with ext-idle-notify (KDE Plasma 5.27 or newer, Sway, Hyprland, labwc, COSMIC) and any X11 session. Elsewhere, and always with a .deb (it asks for your password), the app only finds the update, and **Restart and update** installs it.

### Quick start

1. **Plan** — add today's blocks (or edit the Full / Light templates).
2. **Blocking** — check the sites and apps.
3. **Today** — press **Start day**.

## Good to know

- **Updates** come by themselves, like in Discord: every 6 hours ClockManage looks at the latest GitHub release, downloads a new version in the background and installs it when no study day or lock is running, the AI isn't at work on a shopping list or for the coach, the window is closed and nobody has touched the PC for 5 minutes. The app comes back on its own, in the tray. On Linux the AppImage does the same where the desktop reports idle time, and a .deb only finds the update (see [Linux](#linux)). *Settings → About ClockManage → Automatic updates* turns this off; **Check** looks right now, and **Restart and update** installs the new version at once (outside a study day). The installers are signed, and the app installs nothing else.
- **Time zone**: at the top of *Settings*. The day end, the autolock, dates and the log go by it. A new install detects the system's IANA time zone (e.g. `Europe/Bratislava`) with automatic daylight saving time and asks on the first start whether it's right; you can search any city or pick a fixed UTC offset instead.
- **Window layout**: the native desktop app remembers the main window size and position, the mini timer's placement and open state, and the last opened tab in *Log* across restarts.
- **Language**: English and Russian, in *Settings → System → Language* — *Auto* follows the system language. The default plan names, segment types, emergency phrase and diet switch along until you change them. The paired phone speaks the PC's language (before pairing, its own), unless you pick one in its *Settings*; the iPhone web app speaks it too.
- Firefox only reads policies at start, so ClockManage restarts it when the lock turns on (tabs are restored). You can turn that off.
- Browsers check the block list when a page loads: a page that was already open when the lock started, or Shorts opened by a click inside YouTube, may show until the next navigation or refresh.
- **No start by accident at night**: before 05:00, or after the day end, **Start day** works only in the app window and takes a 2-second hold. The tray, the mini timer and the phone don't start a day then. The times and the hold are in *Settings → Study day → Start at night*, or ask Claude (`set_night_start`).
- **Time off** (*Settings → Week*, or `set_time_off`) runs from one date through another, up to a year at once; stretches that overlap or touch merge into one, and taking out days in the middle leaves two. Time off that takes in today turns today into a day off only while it hasn't started; a running day, or one the autolock holds, stays as it is. A plan set ahead for a date in time off waits until those days are taken out.
- **Autolock**: on Full and Light days the block list goes on at 13:00 when the day hasn't started — see [Autolock before the day starts](#autolock-before-the-day-starts). Once it is on today, changing the setting only affects the days ahead. Later or off waits for the next day and takes the emergency phrase, whoever asks — Claude with *always* access too. A phone that has lost the PC learns about it on the next sync.
- An administrator can undo anything by hand. The point is to make distraction inconvenient, not impossible.
- Your data stays on your computer: `%APPDATA%\com.nikgob.clockmanage` on Windows, `~/.local/share/com.nikgob.clockmanage` on Linux (`config.json`, `window.json`, `groceries.json` with the shopping list and your marks, `<service>.key` with your own API key for each AI service you gave one, `sport.json` with your gym visits, `coach.json` with the races and what the coach said last, and one JSON file per day). The keys are encrypted with your Windows account (on Linux only your user can read the files) and are never in `config.json` or in what MCP shows. The day is saved on every change and periodically while a timer is ticking, surviving a power cut: after a restart it comes back paused, and the time the PC was off is not counted. If an unsupported browser without managed URL policies is opened during a lock, the app warns you while it runs and lets you add it to blocked apps in one click. The Android phone talks to the PC over your local network only (encrypted with AES-256-GCM). Requests to the internet: the update check on GitHub; OpenStreetMap's geocoder, when you press **Find** in *Settings → Address*; once you turn on Meals, Wolt's pages (the stores that deliver to your address, their products and photos, and how soon they deliver each time you open the Meals screen or come back to it) and the AI that makes each list, which reads your diet and marks, the last lists, the stores near you and your address: Claude Code sends them to Anthropic, a custom command to its own provider, ClockManage with your API key to that service (of the address only the country, though the stores show the part of town); once you turn on Sport, ntfy.sh, where the iPhone's automations leave the word *arrive* or *leave* (not encrypted, but under a secret 128-bit address, and with no location; ntfy.sh keeps it for three and a half days, and in its request log for up to 60) and the PC picks it up — every 20 seconds around a workout, otherwise every 2 minutes; once you turn on its coach, [Open-Meteo](https://open-meteo.com)'s search for towns (the city of your time zone while there is no address, and a race's town when the calendar doesn't have the race; its towns are those of [GeoNames](https://www.geonames.org), CC BY 4.0), running.life and the organisers' pages and pictures (read like a browser does, without logging in, and never a page that the site closes to programs in its robots.txt; the iPhone loads the pictures itself), and the AI of *Settings → AI*: looking for races it gets the distances, how far they may be and about where you live (not the address, only its country and a point rounded to a tenth of a degree, some ten kilometres; without an address the city of your time zone; a custom command has the whole MCP server, and while Meals is on it could look the address up there), looking at your training the workouts of the last 12 weeks, how many there were in each week of the last 6 months, your goal and what you write under *About you*; once you pair an iPhone, ntfy.sh (end-to-end encrypted: the day, the shopping list and the diet while Meals is on, today's workout while Sport is on, and the coach's words and races while the coach is), Mozilla's push service or, where the PC can't reach it, ntfy.adminforge.de (end-to-end encrypted: what the iPhone sends back) and Apple's push service.

## Development

```sh
cargo test -p clockmanage-core -p cm-guard   # timer, lock rules, stats, MCP — runs on any OS
cargo +1.98.0 run -p clockmanage-desktop     # the app
```

The egui app has a preview for development: `clockmanage-egui --demo <folder>` runs on its own data in that folder, with no blocking, autostart or servers, next to the real app. `--shot out.png [--size 1280x800] [--steps "start_day;route:plan;click:400,300;snap:a.png;mini;snap_mini:m.png;card:await;snap_card:c.png"]` takes pictures of it off the screen and exits (every step is listed in `desktop/src/shot.rs`); build it with `CLOCKMANAGE_NO_MANIFEST=1` so it starts without administrator rights.

On Windows, egui's waiting alarm cards cover the target monitor with a translucent DirectComposition scrim over the live desktop (like the web UI), while passive note cards and the floating mini timer pill render in per-pixel alpha DirectComposition windows without dimming it. On Linux the same cards and the mini timer are transparent native windows (a compositor that ignores position and always-on-top, mostly Wayland, places them less strictly).

On Linux the app needs `pkg-config`, `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev` and `libgl1-mesa-dev`, then `cargo +1.98.0 test -p clockmanage-desktop --lib`. `scripts/package-deb.sh` packs the binary as `/usr/bin/clockmanage` with the polkit rule, the menu entry and the remove script from `src-tauri/linux/`. `scripts/package-appimage.sh` packs the AppImage, and `scripts/package-windows.ps1` the NSIS installer (it needs the release binaries and `src-tauri/resources/android`). `scripts/linux-smoke.sh <deb>` installs a built package and drives the running app over MCP — it changes `/etc/hosts`, so CI runs it on a throwaway runner.

UI preview in a normal browser with a mock backend: `cd ui && python -m http.server`, then `index.html?state=work` (`paused`, `break`, `await`, `idle`, `done`, `segment`; `state=idle&night=1` for a start at night, `state=idle&autolock=1` for the autolock, `state=idle&off=1` for time off, `state=break&ba=1` for access in the break (`&bap=1`: in every break), `state=segment&sw=1` for an untimed lunch, `state=await&ended=1` for a walk that just ended by itself, `tz=ask` for the time zone question of a first start), `overlay.html?demo=await` (`break`, `block`, `wake`, `nope`, …), `mini.html?state=work`; `index.html?route=meals` for the Meals screen (`&list=0` without a list, `&failed=1` after a failed run, `&running=1` while the agent works, `&closed=1` with a store that is closed now, `&address=0` without an address, `&paired=0` without an iPhone — both in Settings too, `&meals=0` with Meals off), `index.html?route=settings&agent=api` for an API key of one's own (`&provider=openai`, `other`, …; `&claude=0` without Claude Code), `index.html?route=settings&update=ready` for a downloaded update (`available` for one found on Linux, `checking`, `downloading`, `error`); add `&lang=en` or `&lang=ru`, `&os=linux` for the Linux app's texts and `&admin=0` for an app that can't block sites (with `&os=linux`, the AppImage). The iPhone web app: `node scripts/media/pwa-server.mjs` serves it as GitHub Pages does, at `http://localhost:8767/`; `scripts/media/iphone-day.mjs` has a made-up day to put in its `localStorage`.

| Folder | What's inside |
|---|---|
| `core/` | platform-independent logic: config, the day engine, stats, the MCP handler, the `tr` runtime — covered by tests |
| `backend/` | the desktop app without its windows, for Windows and Linux: ticker, blocker (hosts, policies, processes), synthesized sounds, MCP and phone servers, iPhone relay, Meals, Sport |
| `src-tauri/` | the previous window shell, and the Linux polkit rule, menu entry and icons the packages still ship |
| `desktop/` | the app: the main window, the mini timer, the full-screen card and the tray, drawn with egui |
| `kit/` | the Material 3 Expressive components, motion and shapes the egui app draws with (shared with music.nikgob) |
| `ui/` | main window, mini timer and alarm overlay — plain JS modules, no bundler; `ui/locales/` — the texts of every part |
| `android/` | the phone app, Kotlin with no dependencies: `cd android && gradle assembleRelease` |
| `pwa/` | the iPhone web app: the day, the shopping list, the workout and the races — plain JS, served with `ui/locales/` by GitHub Pages (`.github/workflows/pwa.yml`; turn on *Settings → Pages → Source: GitHub Actions*) |

Every push builds the Windows installer, the Linux .deb and AppImage and the APK. The Linux job smoke-tests the .deb. A `v*` tag publishes them as one release. With the `TAURI_SIGNING_PRIVATE_KEY` and `TAURI_SIGNING_PRIVATE_KEY_PASSWORD` repository secrets, CI signs the installer and the Linux packages and uploads `latest.json` next to them (one entry per platform and package type); installed apps read `releases/latest/download/latest.json` and check the signature against the public key in `src-tauri/tauri.conf.json`. Without the secrets the packages are built unsigned and apps don't see the release. Keep the private key: without it no update can be signed for the apps already installed.

The pictures and GIFs above are recorded from the UI on the mock backend by `scripts/media` (headless Chrome + ffmpeg) — rerun it after UI changes.

All texts live in one flat JSON file per language — [`ui/locales/en.json`](ui/locales/en.json) and [`ui/locales/ru.json`](ui/locales/ru.json) — shared by the Rust core, the app, the UI, the Android app and the iPhone web app: `tr("app_quit")`, `tr!("view_part_of", part = 2, parts = 3)` in Rust, `tr('settings_downloading', { version })` in JS, `tr("android_main_find_pc")` in Kotlin. Placeholders are named (`{min}`), so a translation may reorder them. `core/tests/locales.rs` keeps the files and the code in step: the same keys and placeholders in every language, every call names an existing key with exactly its arguments, no unused keys. A new language takes more than a new file: see *Adding a language* in [AGENTS.md](AGENTS.md).
