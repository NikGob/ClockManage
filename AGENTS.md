# AGENTS.md

Instructions for coding agents working on ClockManage. Two rules are not optional:

1. **Every user-visible text of the app ships in every supported language.** Today that is Russian and English, and both are always required. A language added later is just as required. The only exceptions are listed under [Deliberately not translated](#deliberately-not-translated).
2. **README.md stays true.** A change that makes any README sentence wrong is not finished.

## Checks

Before every commit (any OS, same as the Linux CI job):

```sh
cargo test -p clockmanage-core -p cm-guard -p clockmanage-backend
node --test scripts/pwa-test.mjs   # if you touched pwa/
```

This never compiles the app in `src-tauri/`. If you touched `src-tauri/` or `backend/`, or a `core` API they use (for example the `McpHost` trait), also check the app on Windows and on Linux. On Windows the app needs the launch guard as a sidecar, the same way the Windows CI job does:

```powershell
cargo build --release -p cm-guard
New-Item -ItemType Directory -Force src-tauri/binaries | Out-Null
Copy-Item target/release/cm-guard.exe src-tauri/binaries/cm-guard-x86_64-pc-windows-msvc.exe
cargo check -p clockmanage
```

The app in `desktop/` (and the `kit/` crates it draws with) needs Rust 1.98: if you touched `desktop/`, `kit/`, `backend/` or a `core` API they use, also run `cargo +1.98.0 check -p clockmanage-desktop`. On Linux that needs the window libraries: `pkg-config`, `libxkbcommon-dev`, `libwayland-dev`, `libx11-dev`, `libgl1-mesa-dev`. The release packages are `scripts/package-windows.ps1`, `scripts/package-deb.sh` and `scripts/package-appimage.sh`. `scripts/linux-smoke.sh` checks the .deb (it changes `/etc/hosts`).

Don't start the built app from a shell inside the Claude desktop app on Windows: it is an MSIX package, and every process it starts writes AppData into `%LOCALAPPDATA%\Packages\Claude_*\LocalCache\Roaming`, so that app sees other settings than the real one started by autostart. Start it from a terminal opened outside Claude.

On Linux (Ubuntu 22.04 or newer, or a container of it, like the Linux CI job) there is no launch guard. Build the packages there so the binary runs on that glibc:

```sh
sudo apt install pkg-config libxkbcommon-dev libwayland-dev libx11-dev libgl1-mesa-dev patchelf xvfb
cargo +1.98.0 test -p clockmanage-core -p cm-guard -p clockmanage-backend
cargo +1.98.0 test -p clockmanage-desktop --lib
cargo +1.98.0 build --release -p clockmanage-desktop
bash scripts/package-deb.sh target/release/clockmanage-egui
bash scripts/package-appimage.sh target/release/clockmanage-egui
bash scripts/linux-smoke.sh target/release/bundle/deb/*.deb   # changes /etc/hosts: throwaway machine only
```

For UI changes, look at the mock preview **in every language**:

```sh
python -m http.server -d ui
```

Open `index.html?state=work&route=<screen>&lang=en` for every screen you changed, then the same with every other language (`&lang=ru`, …). The screens are `today`, `plan`, `meals`, `block`, `log` and `settings`; Sport is only in `desktop/` (`--demo <folder> --shot out.png --steps "route:sport;wait:60"`, with `{"sport":{"enabled":true,"coach":{"enabled":true}}}` as the folder's `config.json`: both are off by default) and in the web app (`scripts/media/iphone-day.mjs`). Check `overlay.html?demo=await` and `mini.html?state=work` the same way. Always pass `&lang=`: without it the mock follows the browser's language. Texts that differ in the Linux app show with `&os=linux` (`&admin=0`: an app that can't block sites): check those as well when you change them.

## Localization: every language, every change

The app is multilingual: Settings → System → Language (Auto follows Windows; the phone follows the paired PC, and the phone's own language before pairing, unless its Settings pick one). Any change that adds or changes visible text ships it in **every** supported language in the same commit. Visible text includes:

- labels, buttons, tooltips, `placeholder`/`title`/`aria-label`
- toasts, notifications, tray items, overlays
- refusals and errors shown to the user, MCP result texts
- phone screens and the widget

Rules for every text:

- Never hardcode visible text in any language.
- Never leave a language as a TODO, and never copy one language's text into another language's file.
- If code you touch still has a hardcoded or missing-language text, wire it through `tr` too.

### How to add a text

1. Add the key to **every** file in `ui/locales/`: today `en.json` and `ru.json`.
   - Key format: snake_case `<area>_<first words of the English text>`, where the area is the file or module (`today_`, `settings_`, `dialog_`, `app_`, `day_`, `mcp_`, `android_main_`, …). Reuse an existing key when the text is the same.
   - Placeholders are named, `{min}`. Every language needs the same set of placeholders; the order may differ.
   - Keep the file format: keys sorted, 2-space indent, UTF-8 without `\u` escapes, trailing newline (`json.dumps(d, indent=2, ensure_ascii=False, sort_keys=True) + "\n"`).
   - Follow each language's typography. Russian uses «» and ё.
2. Call `tr` with a **literal** key:
   - Rust: `tr("key")`, or `tr!("key", name = value)` when the text has placeholders. Imports: `use crate::i18n::tr; use crate::tr;` in `core`, `use clockmanage_core::i18n::tr; use clockmanage_core::tr;` in `src-tauri`, `backend` and `desktop`. Don't write a path-qualified `i18n::tr(…)`: the checker skips it.
   - JS: `import { tr } from './i18n.js'`, then `tr('key', { name })`. The arguments must be an object literal. The iPhone web app in `pwa/` has its own small `tr` with the same call shape and reads the same `ui/locales/` files (the Pages workflow copies them next to it).
   - Kotlin: `tr("key", "name" to value)`.
   - Key chosen at runtime: use a `match` or a lookup object of literal `tr` calls (see `DayKind::label` in `core/src/config.rs` and the tip tables in `ui/js/views/settings.js`). Never `tr(variable)`.
3. When code goes away, delete its keys from every file. Unused keys fail the test.

`core/tests/locales.rs` catches mismatched keys and placeholders between `ru.json` and `en.json`, a wrong or non-literal key, wrong argument names and unused keys. It does **not** catch:

- hardcoded text
- a value left untranslated
- `strings.xml` parity
- any locale file other than `ru.json` and `en.json` (see [Adding a language](#adding-a-language))

Check those yourself.

### Outside `ui/locales`, still in every language

- **Android texts the system reads** (manifest labels, the accessibility service and widget descriptions) cannot use `tr`. Add them to `android/app/src/main/res/values/strings.xml` (English, the default) **and** to `values-<lang>/strings.xml` for every other language (today `values-ru`).
- **Linux texts the system shows** cannot use `tr` either: the polkit action in `src-tauri/linux/com.nikgob.clockmanage.policy` (`<description xml:lang="ru">`, `<message xml:lang="ru">`) and the menu entry's `Comment[ru]` in `src-tauri/linux/clockmanage.desktop`. Add a variant for every other language.
- **Mock preview data** in `ui/js/mock.js` keeps its texts inline, one per language: today `L(ru, en)` pairs. A new `Config` setting also needs its default in the mock `cfg` there, or the preview and the README pictures show it unset.
- **Static tray items**: set them in `src-tauri/src/windows.rs` and again in `Shared::update_tray` in `backend/src/app.rs`. Otherwise they keep the old language after a switch.

### Deliberately not translated

- **MCP tool descriptions and server instructions** in `core/src/mcp.rs`: English only, because the model reads them. MCP *results* do go through `tr`. `core/tests/english.rs` rejects Cyrillic in `tools/list` only, so keep the `initialize` instructions English yourself.
- **User data**: block and segment names, the emergency phrase, the diet. Defaults are written in the system language on the first run; while the user hasn't changed them, they follow the interface language (`Config::follow_lang`). A new default name needs its key in the lists there.
- **Fixed strings**: config and JSON keys, the brand name, the author's signature *Made by NikGob* at the end of Settings, and the language names in the picker (each written in its own language).
- **Documentation**: `README.md`, the guides in `docs/` and their pictures: English.

### Formats and traps

- **Plurals.** There is no plural helper. Write `label: N` or abbreviated units (`{r} мин` / `{r} min`), not inflected words.
- **Numbers and dates.** In JS, format decimals with `dec()` and dates with `LOCALE` from `ui/js/i18n.js`. In app texts, format durations with `fmt_dur` in `backend/src/app.rs`. Don't use `fmt_min` from `core/src/day.rs` for new non-Russian text: it always prints a decimal comma.
- **The UI parses some backend texts.**
  - Regexes in `ui/js/mini.js` and `ui/js/views/today.js` match the wording of `view_part_of`, `view_*_part_of` and the h/min units in every language.
  - `ui/js/views/log.js` compares against every language's value of `stats_running`.
  - If you reword those texts or add a language, update both sides.
- **Windows and Linux.** A text that names Windows things (Task Scheduler, UAC, administrator rights, "Like Windows") has a Linux variant, picked with `LINUX` from `ui/js/api.js`. Change both, in every language.
- **Tests.** Core unit tests run in Russian, because the process-wide language defaults to Russian. Assert texts of any other language only in a separate file under `core/tests/` (like `english.rs`): each file runs as its own process.
- **Rebuild.** The locale files are compiled into the Rust binary (`include_str!`) and packed into the APK. Rebuild after editing them.
- **CSP.** The CSP in `src-tauri/tauri.conf.json` must keep `connect-src 'self'`, or the UI shows raw keys. `core/tests/locales.rs` checks this.

### Adding a language

Copying a locale file is not enough: the list of languages is wired into the code. A new language needs all of these, in the same PR:

- `ui/locales/<lang>.json` with every key.
- `core/src/i18n.rs`: `Lang`, `LangPref`, `from_locale` and `FILES`.
- `backend/src/system.rs`: map the Windows UI language id to the new `Lang`.
- `ui/js/i18n.js`: the accepted codes, the `navigator.language` check, `LOCALE`, `dec()` and `followLang`.
- `pwa/app.js`: the `navigator.language` check, `LOCALE` and `setLang` of the iPhone web app (it follows the PC's language once a day message brings it).
- `android/.../I18n.kt`, plus `res/values-<lang>/strings.xml`.
- `src-tauri/linux/`: the polkit action's description and message, and the `.desktop` comment.
- `core/tests/locales.rs`: compare every locale file, not only `ru` and `en`.
- `ui/js/views/settings.js`: the language picker.
- `src-tauri/tauri.conf.json`: the NSIS installer `languages`.
- The texts the UI parses (see the trap above) and the mock's `L()` in `ui/js/mock.js`.
- The README: the Languages badge and Good to know.
- This file: the "today" lists.

## Meals: an optional feature

Meals is off by default (`Config::meals.enabled`, *Settings → Meals*). While it is off nothing of it may run: its thread isn't started (`meals::wake` starts it when it is turned on), it makes no requests, the menu has no Meals screen and MCP neither lists nor runs its tools (`MEAL_TOOLS` in `core/src/mcp.rs`). Keep it that way for anything you add to Meals, and gate new Meals commands with `check_on`.

The paired iPhone is not part of Meals: its relay thread (`backend/src/iphone.rs`) runs while an iPhone is linked and sends it the day. The PC sends through ntfy.sh, but ntfy.sh takes no messages from web pages of other sites, so the web app sends to an address the PC has at Mozilla's push service or, where the PC can't reach that, at another public ntfy server (`backend/src/inbox.rs`). What the web app sends for Meals goes to `meals::from_phone`, which ignores it while Meals is off; Meals sends the shopping list and the diet through `iphone::send` and `iphone::push`, only while it is on.

### Adding a delivery service

Meals makes the shopping list from one delivery service at a time, today only Wolt. A new one (Yandex Eda, Samokat, Kuper, …) needs, in the same PR:

- `core/src/meals.rs`: its id and brand name in `SERVICES`.
- A parser module like `core/src/wolt.rs`, with tests on sample JSON: the grocery stores (`Venue`, within `MAX_KM`, nearest first, closed ones too, marked `closed`; `eta` starts with the soonest minutes, which put the stores of a list in order; `votes` puts the well-known first for the agent) and the products of a search (`Product`: the slug of its `Venue` in `store`, the pack size in `title`, `by_weight` when the price is per kilogram). Prices are in minor units of the currency as ISO 4217 counts them (kopecks for RUB, none for JPY): the app formats them in `desktop/src/screens/meals/money.rs`, the web UI and the iPhone app with `Intl`.
- `backend/src/meals.rs`: a `Service` implementation (the stores, a search in all of them and in one, a product's page, a picture sized to a width) and its arm in `service()`. `owns()` decides which links the app opens.
- `src-tauri/tauri.conf.json`: its picture host in the CSP `img-src`, or the web UI shows no photos.
- The README: Food that fits your diet (which services) and Good to know (the new internet requests).

Texts never name a service: they take the brand name as `{service}`.

### Adding an AI service

The AI is set up once, in *Settings → AI* (`Config::ai`, `core/src/ai.rs`), and `backend/src/ai.rs` has it do a `Task` of any feature: a prompt, the MCP tools it may call and the one that saves the result. With the user's own API key the app is the agent itself (`backend/src/agent.rs`): it asks the service's model and runs the same tools as MCP has. **Other** in Settings already takes any service with OpenAI's Chat Completions. One with a button of its own needs, in the same PR:

- `core/src/ai.rs`: its line in `PROVIDERS` (id, brand name, API address, default model, the page where keys are created), and the same id, name, model and page in `PROVIDERS` of `ui/js/mock.js`. The id also names its key file and never changes.
- `backend/src/agent.rs`: nothing if it takes Chat Completions as they are. What it wants otherwise goes into `body`, `send` and `read`, with its answers in the test `a_list_is_made_through_every_api`.
- The README: Food that fits your diet (which services).

The key goes nowhere but to the address in `PROVIDERS` or the one the user typed: no redirects, no `config.json`, no logs, no error texts with a part of it.

## Sport: an optional feature

Sport is off by default too (`Config::sport.enabled`, *Settings → Sport*), under the same rule as Meals: while it is off no thread runs (`sport::wake`), nothing goes online and its screen is hidden. The rules (what a signal means, when a reminder comes, what counts as a visit) are pure functions in `core/src/sport.rs` with tests; `backend/src/sport.rs` asks ntfy.sh, rings and keeps the journal in `sport.json`.

- **The iPhone's words come late, twice or not at all.** Go by the time ntfy.sh got a message, not by when the PC read it, and never take the same message id twice.
- **The link is a secret** (`Config::sport.topic`): whoever has it can say "arrive". Keep it out of logs, error texts and what MCP reads (`AGENT_HIDDEN`). Its format is inside people's automations: the PC must go on understanding every link it ever gave out.
- **`docs/sport.md`** is the guide for the iPhone, in English like all documentation. The names of buttons there and in the `sport_step_*` texts are Apple's own words in each text's language: check them on Apple's site, don't translate them.
- **Its pictures** are in `docs/media/sport/`. The iPhone's are drawings, not screenshots: SVG files to edit by hand. `signals.png` and the README's `docs/media/sport.png` and `running.png` are taken from `desktop/` with `--demo … --shot`, not by the scripts under [Pictures](#pictures).

### The coach and the races

The coach (`Config::sport.coach`, *Sport → Settings → AI coach*) is a feature of its own inside Sport, off by default under the same rule: while it is off its thread doesn't start (`coach::wake`), nothing goes online, nothing of it shows but the switch and a hello in the Running tab, and MCP neither lists nor runs its tools (`COACH_TOOLS`). `core/src/coach.rs` has the schedule, the prompts and what the iPhone gets, `backend/src/coach.rs` runs it with the AI of *Settings → AI* and keeps `coach.json`.

- **A race that is sold out must never show.** That is the one rule of `core/src/races.rs`: a race needs a proof, the organiser's own words on a page *the app itself* has read (a sentence that entries are open; the line of a distance with its button only when the page to enter on is a real form, `Page::form`), and no closed words (`CLOSED`, `CLOSED_TO`), full counters (`all_taken`) or sentences that entries open later or are over (`not_now`) there that the agent hasn't explained; a sentence that says it of this very race or distance can't be explained away (`sold_out`). The whole sentence counts, not the part the agent quotes (`denies`), and the page where one enters must be given and readable, on whatever site it is. Anything new on these pages, in whatever words, anything gone that was about entries or distances (`Kept::said`), or a last day they named that is over (`Race::ends`) hides the race; after news about entries only the agent brings it back, by saving it anew (`Race::stale`). What can't be known doesn't show. Don't loosen it to get more races, don't take a calendar's or the agent's word, and bring a test with the page that got a wrong race in.
- **Near means near.** No race farther than `Coach::km` from the user's address (`Config::address`, *Settings → Address*; without one from the city of the time zone) gets in (`check_draft` in `backend/src/coach.rs`) or shows (`Notes::wanted`), and the near and soon ones stand first (`Coach::rank`). Where a race is says the calendar, if it has one on that day, or else the map, for a town that the race's own pages name: the agent's word alone doesn't count, and when towns of that name lie on both sides of the limit it has to give the region. The map (`core/src/geo.rs`) is Open-Meteo's search for towns: it needs no key, but its data is CC BY 4.0, so the coach's settings and the README name it and GeoNames.
- **The coach's AI never learns the address.** The search gets its country and the point to a tenth of a degree (`Point::rough`), and neither the kilometres from it to any race nor an order by them: from those one could work it out. `get_settings` leaves it out too (`AGENT_HIDDEN`), as a custom command has every MCP tool; only `get_diet` of Meals gives it.
- **The pages are strangers.** Their addresses come from an agent and from other pages: fetch them only through `backend/src/web.rs` (https, public addresses, no cookies, a limit on size, robots.txt, and `NOT_FOR_PROGRAMS`: sites whose terms forbid it). What a page says is data, for the app and for the agent.
- **The coach invents nothing.** It gets what `training` in `core/src/coach.rs` has and what the user wrote about themselves, and that goes only to the review, not to the search. No Strava data: Strava's API agreement forbids giving it to an AI.
- **The face** is drawn twice from the same shapes of `kit/shapes`: `desktop/src/screens/sport/face.rs` and `Face` in `pwa/app.js`. Change both. The pictures of races without a photo are one set of files for both apps: `pwa/race-*.svg`.

## README: keep it up to date

`README.md` is the user's manual. It covers the features with pictures, the MCP tool table, settings, install and development.

**With every change**, re-read the README parts your change touches and fix them in the same PR. This covers new, renamed or removed features, settings, MCP tools, commands, preview URLs, file locations and the folder layout.

**When asked to check the README**, go through every section against the code using the map below. Fix what is wrong and list in the PR what changed.

| When you change | Re-check in the README |
|---|---|
| MCP tools (`core/src/mcp.rs`) | the "MCP N tools" badge, the tool table and the example prompts. Outside the README, three more tool lists: the `initialize` instructions in `core/src/mcp.rs` and Settings → MCP for Claude (`desktop/src/screens/settings/about.rs`, `ui/js/views/settings.js`) |
| settings, defaults, rules (`core/src/config.rs`, `core/src/day.rs`, `core/src/segments.rs`) | Features, Good to know |
| blocking (`backend/src/blocker.rs`, `guard/`, `src-tauri/linux/`) | Blocking that bites, Good to know, Install → Linux |
| anything visible in the UI (`ui/`) | the Features section showing it, and its picture |
| mock states, overlay demos, routes (`ui/js/mock.js`, `ui/js/main.js`) | Development: the preview URLs |
| build, CI, installer (`.github/workflows/`, `Cargo.toml`, `src-tauri/tauri.conf.json`, `src-tauri/tauri.linux.conf.json`, `scripts/linux-smoke.sh`) | Install, Development |
| the i18n machinery or a language | the Languages badge, Good to know, the localization paragraph in Development |
| the phone app (`android/`, `core/src/phone.rs`, `backend/src/phone_server.rs`) | Android companion |
| meals, delivery and AI services (`core/src/meals.rs`, `core/src/wolt.rs`, `core/src/ai.rs`, `backend/src/address.rs`, `backend/src/meals.rs`, `backend/src/ai.rs`, `backend/src/agent.rs`, `backend/src/api_key.rs`) | Food that fits your diet, the MCP tool table and the example prompts, iPhone companion, Good to know (data files, internet requests) |
| Sport (`core/src/sport.rs`, `backend/src/sport.rs`, `desktop/src/screens/sport.rs`) | Get to the gym, Good to know (internet requests, the data files), the guide `docs/sport.md` |
| the coach and the races (`core/src/coach.rs`, `core/src/races.rs`, `core/src/geo.rs`, `core/src/page.rs`, `backend/src/coach.rs`, `backend/src/web.rs`, `desktop/src/screens/sport/`) | A coach that finds you a race, the MCP tool table and the example prompts, iPhone companion, Good to know (internet requests, the data files) |
| the iPhone web app and its relay (`pwa/`, `core/src/iphone.rs`, `core/src/relay.rs`, `backend/src/iphone.rs`, `backend/src/inbox.rs`, `scripts/media/iphone-day.mjs`) | iPhone companion, Good to know (internet requests), Development (the preview) |
| top-level folders | the folder table in Development |

### Pictures

The pictures and GIFs in `docs/media/` are recorded in English from the mock backend. When a visible change alters what a picture shows, re-record the pictures. Leave the media alone for invisible changes, Rust-only changes, and text changes that don't touch English.

```sh
python -m http.server 8766 -d ui
node scripts/media/capture.mjs <stills> <frames> <chrome-profile>
python scripts/media/build.py <stills> <frames> docs/media
```

- Run the server in a second terminal, and the scripts from the repo root.
- Recording needs Chrome at its default Windows path, Node 22+, Python with Pillow, and ffmpeg.
- Use empty scratch folders, and create `<stills>` first. Keep `<chrome-profile>` on a short path (`C:\cmp`): past Windows' 260-character paths Chrome's cache storage fails and the iPhone pictures lose the shopping list. `capture.mjs` wipes the Chrome profile and each frames subfolder it records.
- `build.py` rebuilds every picture from a full capture, so run `capture.mjs` without names.
- If you can't record, say so in the PR description.

If you notice the README is already wrong somewhere you didn't touch, fix it when it's small. Otherwise mention it in the PR.
