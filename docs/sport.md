# Gym signal from an iPhone

[По-русски](sport.ru.md)

Set this up once, and your iPhone tells ClockManage by itself when you come to the gym and when you leave. The reminders stop at the door, the visit is saved with its times, and the phone stays in your pocket.

Two automations in **Shortcuts**, an app every iPhone comes with, do the work. There is nothing to install, no account to make, and you don't need an Apple Watch. Plan ten minutes.

**You need** an iPhone with iOS 17 or newer (*Settings → General → About* shows the version), and on the PC *Settings → Sport → Workout reminders* turned on.

1. [Get your link onto the iPhone](#1-get-your-link-onto-the-iphone)
2. Make the arrival automation: [iOS 27](#2-the-arrival-ios-27) or [iOS 17, 18, 26](#2-the-arrival-ios-17-18-and-26)
3. [Make the departure automation](#3-the-departure)
4. [Try it at home](#4-try-it-at-home)
5. [Make it precise](#5-make-it-precise)

If something doesn't work: [No signal?](#no-signal)

> The names of buttons are Apple's own, checked on 29 December 2026 for iOS 17, 18, 26 and 27. The pictures of the iPhone are drawings: they show what to tap, and your screen looks a little different.

## 1. Get your link onto the iPhone

On the PC open **Sport → Settings** and scroll to *iPhone: arrival and departure*. Your own link is there, and a QR code with it. Take whichever way is easier:

- **By camera.** Point the iPhone's camera at the QR code and open the link in Safari. The page shows one line of code in curly brackets: that's right. Tap the address, then **Copy**. The PC shows *The link works* in a few seconds.
- **By messenger.** Copy the link on the PC, send it to yourself and copy it on the iPhone.
- **From the web app.** If you use ClockManage's [iPhone web app](../README.md#iphone-companion), its **Sport** page copies the link with the word already at its end: *Arrival link* and *Departure link*. Then there is no word to type below.

The link is a key: whoever has it can say "I'm at the gym" for you. Keep it to yourself, and don't share the finished shortcuts either: the link is inside them.

## 2. The arrival: iOS 27

1. Open **Shortcuts → Library → Automation** and tap **+**.

   <img src="media/sport/library.en.svg" alt="The Library of Shortcuts with the row Automation" width="240">
2. If a page *Describe a shortcut* opens, tap **Edit** at its top right. Then tap **Automation** and choose **Arrive**.

   <img src="media/sport/trigger.en.svg" alt="The list of triggers with Arrive in it" width="240">
3. A block *When I arrive at* appears. Tap the place in it, find your gym and set [the circle](#the-circle).
4. Tap the small round arrow on the block. **Automation** must be on and **Confirm Before Run** off.

   <img src="media/sport/ios27.en.svg" alt="The Arrive block: the place, the round arrow, Automation on, Confirm Before Run off" width="240">
5. Search for the action **Get Contents of URL** and tap it. Tap the pale *URL* in it, paste the link and type `arrive` right after it, without a space.

   <img src="media/sport/link.en.svg" alt="The action Get Contents of URL with the link and the word arrive at its end" width="240">
6. Tap **ⓘ** at the bottom, then **Privacy**, and check that **Allow Running When Locked** is on.

   <img src="media/sport/locked.en.svg" alt="The privacy page of the shortcut: Allow Running When Locked is on" width="240">
7. Press **▶**. The iPhone asks whether the shortcut may connect to *ntfy.sh*: choose **Always Allow**. A few seconds later the PC shows *You arrived*.
8. Go back with the arrow at the top left: that saves it.

Go on with [the departure](#3-the-departure).

## 2. The arrival: iOS 17, 18 and 26

1. Open **Shortcuts**, tap **Automation** at the bottom, then **+**.

   <img src="media/sport/plus.en.svg" alt="The Automation tab of Shortcuts and its plus button" width="240">
2. Choose **Arrive**.

   <img src="media/sport/trigger.en.svg" alt="The list of triggers with Arrive in it" width="240">
3. Tap **Choose** next to *Location*, find your gym and set [the circle](#the-circle).
4. Choose **Run Immediately**; scroll down if you don't see it. *Run After Confirmation* is ticked at first, and with it nothing happens until you tap a notification. Then tap **Next**.

   <img src="media/sport/arrive.en.svg" alt="Arrive: the location is the gym, Run Immediately is chosen, then Next" width="240">
5. Tap **New Blank Automation**; on iOS 26 it is **Create New Shortcut**.
6. Search for the action **Get Contents of URL** and tap it. Tap the pale *URL* in it, paste the link and type `arrive` right after it, without a space.

   <img src="media/sport/link.en.svg" alt="The action Get Contents of URL with the link and the word arrive at its end" width="240">
7. Press **▶**. The iPhone asks whether the shortcut may connect to *ntfy.sh*: choose **Always Allow**. A few seconds later the PC shows *You arrived*.
8. Tap **Done**. Open the automation once more: its top row must say *Run Immediately*.

### The circle

<img src="media/sport/circle.en.svg" alt="A map: the gym in the middle of a circle of 100–150 m, whose edge is on the street" width="240">

Put its centre on the gym's building and drag the edge to **100–150 m**, so that it lies on a street or open ground. Out of town take 300 m to 1 km.

Don't make it smaller: that makes the signal *less* exact. The iPhone finds itself by Wi-Fi networks and cell towers, and with a small circle it signals too early or misses you.

## 3. The departure

Make a second one the same way, with two differences: choose **Leave** instead of **Arrive**, and type `leave` at the end of the link. The gym and the circle are the same.

It has to be a second one: a shortcut can't tell what has started it.

## 4. Try it at home

Look at *What came from the iPhone* on the PC. Both of your **▶** are there:

<img src="media/sport/signals.en.png" alt="The list on the PC: You arrived, and You left within 20 minutes: not counted" width="560">

This test doesn't become a workout: a stay of under 20 minutes doesn't count. If you took longer between the two, it is in *Recent workouts* now: tap its pencil, then **Remove**.

Two more checks take a minute each and save a wasted trip:

- **Without Wi-Fi.** Turn Wi-Fi off and press **▶** in both once more, the arrival first: at the gym the signal goes over the mobile network. Then turn Wi-Fi back on.
- **With a locked phone.** Make one more automation, with **Charger** instead of *Arrive* and the same link with `arrive`. Lock the iPhone, wait a minute and plug it in: the PC must show the signal. Then delete this automation, and press **I'm not there** on the PC.

The first real visit shows the rest. Make the automations before you go: if you are inside already, the iPhone doesn't see you arrive.

## 5. Make it precise

- **Keep Wi-Fi on**, even if the phone never joins a network at the gym. This matters most: the iPhone finds its place by the Wi-Fi networks around it.
- *Settings → Privacy & Security → Location Services* is on, and in **System Services** at the bottom of that page **Alerts & Shortcuts Automations** is on: without them the automations never start. Where the list of apps shows **Shortcuts**, turn on **Precise Location** there.
- *Settings → Cellular*: **Shortcuts** is on.
- After a restart unlock the iPhone once: until then no automation runs.
- After an iOS update, or with a new iPhone, open both automations, check that they are still on, and press **▶**.

### How exact is it?

| | Usually | At times |
|---|---|---|
| Arriving | within a minute of crossing the circle's edge | up to 3 minutes late, or a little early |
| Leaving | 2 to 4 minutes late | up to 10 minutes late |

Nobody has published measurements for Shortcuts itself. These numbers come from other apps that use the same location service of the iPhone, so take them as what to expect, not as a promise. Now and then iOS misses an arrival or a departure altogether.

ClockManage makes up for that:

- It takes the time the signal was sent, not the time the PC read it.
- A stay of under 20 minutes doesn't count, so walking past the gym is no workout, not even there and back. Only **I'm done** ends a shorter one that counts.
- Out and back within 30 minutes is still the same visit: indoors the iPhone loses its place now and then.
- A visit without a departure ends by itself with your usual length. A departure without an arrival gets a likely start if it is a workout day and about the time of the workout. Both say *the time is a guess*.
- The pencil in *Recent workouts* corrects any visit, and **Log a workout** adds one that was missed in the last seven days.

**To the second** only an NFC sticker is exact: see [More ways to say it](#more-ways-to-say-it).

## No signal?

The list *What came from the iPhone* on the PC tells which half to look in.

### Nothing reached the PC

| What you see | What to do |
|---|---|
| ▶ works, but at the gym nothing happens | The automation waits for you or is off. iOS 27: **Automation** on, **Confirm Before Run** off, **Allow Running When Locked** on. iOS 17–26: **Run Immediately**. Then go through [Make it precise](#5-make-it-precise). |
| The iPhone says *Automation failed* | It had no internet at that moment, and Shortcuts doesn't try again. Press **I'm there** on the PC or in the web app, or log the workout later. If it happens every time, see [A gym without a signal](#a-gym-without-a-signal). |
| The iPhone asks whether to allow *ntfy.sh* | Press **▶** once more on the unlocked phone and choose **Always Allow**. |
| ▶ ends with *The network connection was lost* | Open the action and delete the empty rows under *Headers*. |
| ▶ ends with another error | The link was cut off, or there is a space in it. Paste it again. |
| The PC says *ntfy.sh doesn't answer* | The PC has no internet, or its network blocks ntfy.sh. The signals wait there for three and a half days. |

### It reached the PC, but…

| The PC says | What to do |
|---|---|
| *The link works. Type arrive or leave at its end* | The word is missing at the end of the link: type it in the automation. |
| *Unknown word* | A typo: it must be `arrive` or `leave`. |
| *You left within 20 minutes: not counted* | You only passed by, or it was a test. |
| *You left, but no arrival came before* | iOS missed the arrival. **Log a workout** adds the visit. |
| *You arrived*, but you only walk past the gym | Press **I'm not there**. If you live or work next to it, set a time range in the Arrive automation: your usual gym hours. |
| *Said before* | Nothing: two automations said the same. |

### A gym without a signal

In a basement the iPhone may lose the network before it has sent the word. Two things help: make the circle of the arrival larger, 200–300 m, so that the signal goes out while you are still on the street, or put an NFC sticker at the entrance.

## More ways to say it

Any automation or button with the same action says the same thing. You can have several: the PC takes the first and ignores the rest.

- **An NFC sticker** at the entrance, on your locker or on your gym bag: hold the unlocked iPhone to it. This is the only way that is exact to the second. It takes an iPhone XS or newer and a blank NFC sticker. In Shortcuts choose **NFC** instead of **Arrive**.
- **The gym's Wi-Fi**, if your phone joins it by itself: choose **Wi-Fi** instead of **Arrive**. Use it only for `arrive`: the phone loses Wi-Fi now and then while you are still there.
- **A button** on the Home Screen, in Control Center or on the Action button: an ordinary shortcut with the same action.
- The word `going` at the end of the link means *I'm going*: the reminders wait for 30 minutes.

## What is sent, and where it is kept

- **Your PC is the server.** There is no ClockManage server. Your visits, goals and settings are files on your PC: `sport.json` and `config.json` in `%APPDATA%\com.nikgob.clockmanage` (on Linux in `~/.local/share/com.nikgob.clockmanage`).
- **The iPhone sends one word** to [ntfy.sh](https://ntfy.sh), a public mailbox, and the PC picks it up there. So the PC may be off while you are at the gym: it learns about the visit when you turn it on, up to three and a half days later.
- **Where you are is never sent.** The circle stays in your iPhone.
- The word isn't encrypted. What ntfy.sh sees is the word, the time, your secret link and the internet address of your phone. It keeps the word for three and a half days, its request log, with the link and the word in it, for up to 60 days, and backups for up to 14 days ([its privacy policy](https://docs.ntfy.sh/privacy/)), and it passes messages on to Google's push service, as it does for its own Android app. Nothing says whose link it is or where the gym is.

**A new link:** *Sport → Settings → New link*. The old one stops working at once: put the new one into both automations.

**To stop:** delete the two automations and turn off *Settings → Sport*.
