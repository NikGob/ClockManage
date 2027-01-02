# Gym signal from an iPhone

Set this up once, and your iPhone tells ClockManage by itself when you come to the gym and when you leave. The reminders stop at the door, the visit is saved with its times, and the phone stays in your pocket.

Two automations in **Shortcuts**, an app every iPhone comes with, do the work. There is nothing to install, no account to make, and you don't need an Apple Watch. Plan ten minutes.

**You need** an iPhone with iOS 17 or newer (*Settings → General → About* shows the version), and on the PC *Settings → Sport → Workout reminders* turned on.

1. [Get your link onto the iPhone](#1-get-your-link-onto-the-iphone)
2. Make the arrival automation: [iOS 27](#2-the-arrival-ios-27) or [iOS 17, 18, 26](#2-the-arrival-ios-17-18-and-26)
3. [Make the departure automation](#3-the-departure)
4. [Try it at home](#4-try-it-at-home)
5. [Make it precise](#5-make-it-precise)

If something doesn't work: [No signal?](#no-signal)

> The names of buttons come from Apple's own texts for iOS 17.7, 18.7, 26.7 and 27.0, read on 29 December 2026; a newer version may word one of them differently. With the app in Russian, its own short steps (**Sport → Settings**) give the Russian names. The pictures of the iPhone are drawings: they show what to tap, and your screen looks a little different.

## 1. Get your link onto the iPhone

On the PC open **Sport → Settings** and scroll to *iPhone: arrival and departure*. Your own link is there, and a QR code with it. Take whichever way is easier:

- **By camera.** Point the iPhone's camera at the QR code and tap the link that appears. The page shows one line of code in curly brackets: that's right. Tap the address to select it, tap it once more and choose **Copy**. The PC shows *The link works* in a few seconds.
- **By messenger.** Copy the link on the PC, send it to yourself and copy it on the iPhone.
- **From the web app.** If you use ClockManage's [iPhone web app](../README.md#iphone-companion), its **Sport** page copies the link with the word already at its end: *Arrival link* and *Departure link*. Then there is no word to type below.

The link is a key: whoever has it can say "I'm at the gym" for you. Keep it to yourself, and don't share the finished shortcuts either: the link is inside them.

## 2. The arrival: iOS 27

1. Open **Shortcuts**. If you don't see the heading **Library**, tap **‹** at the top left. Tap **Automation**, then **+** at the bottom.

   <img src="media/sport/library.svg" alt="The Library of Shortcuts with the row Automation" width="240">
2. If a page *Describe a shortcut* opens, tap **Edit** at its top right. Then tap **Automation** and choose **Arrive**.

   <img src="media/sport/trigger.svg" alt="The list of triggers with Arrive in it" width="240">
3. A block *When I arrive at* appears. Tap the place in it, find your gym, set [the circle](#the-circle) and close the map with **Done** or **✓**.
4. Tap the small round arrow on the block. **Automation** must be on. If there is a switch **Confirm Before Run**, it must be off.

   <img src="media/sport/ios27.svg" alt="The Arrive block: the place, the round arrow, Automation on, Confirm Before Run off" width="240">
5. Search for the action **Get Contents of URL** and tap it. Tap the pale *URL* in it, paste the link and type `arrive` right after it, without a space.

   <img src="media/sport/link.svg" alt="The action Get Contents of URL with the link and the word arrive at its end" width="240">
6. Press **▶**. The iPhone asks whether the shortcut may connect to *ntfy.sh*: choose **Always Allow**. A few seconds later the PC shows *You arrived*.
7. Tap **ⓘ** at the bottom, then **Privacy**, and check that **Allow Running When Locked** is on.

   <img src="media/sport/locked.svg" alt="The privacy page of the shortcut: Allow Running When Locked is on" width="240">
8. Go back with the arrow at the top left: that saves it.

Go on with [the departure](#3-the-departure).

## 2. The arrival: iOS 17, 18 and 26

1. Open **Shortcuts**, tap **Automation** at the bottom, then **New Automation**. If there are automations in the list already, tap **+** at the top right instead.

   <img src="media/sport/plus.svg" alt="The Automation tab of Shortcuts, still empty, and its button New Automation" width="240">
2. Choose **Arrive**.

   <img src="media/sport/trigger.svg" alt="The list of triggers with Arrive in it" width="240">
3. Tap **Choose** next to *Location*, find your gym, set [the circle](#the-circle) and tap **Done** at the top right.
4. Choose **Run Immediately**; scroll down if you don't see it. *Run After Confirmation* is ticked at first, and with it nothing happens until you tap a notification. Then tap **Next**.

   <img src="media/sport/arrive.svg" alt="Arrive: the location is the gym, Run Immediately is chosen, then Next" width="240">
5. Tap **New Blank Automation**; on iOS 26 it is **Create New Shortcut**.
6. Search for the action **Get Contents of URL** and tap it. Tap the pale *URL* in it, paste the link and type `arrive` right after it, without a space.

   <img src="media/sport/link.svg" alt="The action Get Contents of URL with the link and the word arrive at its end" width="240">
7. Press **▶**. The iPhone asks whether the shortcut may connect to *ntfy.sh*: choose **Always Allow**. A few seconds later the PC shows *You arrived*.
8. Tap **Done**. Open the automation once more: the row **Automation** at the top must say *Run Immediately*.

### The circle

<img src="media/sport/circle.svg" alt="A map: the gym in the middle of a circle of about 150 m, whose edge is on the street" width="240">

Put its centre on the gym's building and drag the edge **about 150 m** away from it (one and a half football pitches), so that it lies on a street or open ground. On the outskirts take about 300 m, in the countryside 1 km or more.

Don't make it smaller: that makes the signal *less* exact. The iPhone finds itself by Wi-Fi networks and cell towers, and with a small circle it signals too early and misses you leaving.

Back to the steps: [iOS 27](#2-the-arrival-ios-27) or [iOS 17, 18, 26](#2-the-arrival-ios-17-18-and-26).

## 3. The departure

Make a second one the same way, with two differences: choose **Leave** instead of **Arrive**, and type `leave` at the end of the link. The gym and the circle are the same. Press **▶** and choose **Always Allow** in this one too: the iPhone asks for each automation separately.

It has to be a second one: a shortcut can't tell what has started it.

## 4. Try it at home

Look at *What came from the iPhone* in **Sport → Settings** on the PC. Both of your **▶** are there:

<img src="media/sport/signals.png" alt="The list on the PC: You arrived, and You left within 20 minutes: not counted" width="560">

This test doesn't become a workout: a stay of under 20 minutes doesn't count. If you took longer between the two, it is in *Recent workouts* now (**Sport → Today**): tap its pencil, then **Remove**.

Two more checks take a minute each and save a wasted trip:

- **Without Wi-Fi.** Tap the Wi-Fi button in Control Center and press **▶** in both once more, the arrival first: at the gym the signal goes over the mobile network. If the iPhone asks again, choose **Always Allow**. Then tap the Wi-Fi button again.
- **With a locked phone.** Make one more automation the same way, with **Charger** instead of *Arrive* and the same link with `arrive`. Press **▶** in it once and choose **Always Allow**. Then lock the iPhone, wait a minute and plug it in: the PC must show one more signal (*Said before* is fine). Then delete this automation (iOS 17–26: swipe it to the left, iOS 27: touch and hold it), and press **I'm not there** in **Sport → Today** on the PC.

To try the place itself, take a walk, only not around the time of a workout. First set the circle in both automations around your home, go 300 m past its edge, wait five minutes and come back: the PC must show both signals. Then set the gym again, and press **I'm not there**.

The first real visit shows the rest. Make the automations before you go: if you are inside already, the iPhone doesn't see you arrive. At the gym there is nothing to tap, even if Shortcuts shows a notice.

## 5. Make it precise

- **Don't turn Wi-Fi off in Settings**, even if the phone never joins a network at the gym. The iPhone finds its place by the Wi-Fi networks around it; without them it can be wrong by a kilometre. The Wi-Fi button in Control Center does no harm: it only leaves the network.
- *Settings → Privacy & Security → Location Services* is on, and in **System Services** at the bottom of that page **Alerts & Shortcuts Automations** is on: without them the automations never start. Where the list of apps shows **Shortcuts**, turn on **Precise Location** there.
- *Settings → Cellular* (*Mobile Service* in British English): if **Shortcuts** is in the list of apps further down, it must be on.
- After a restart unlock the iPhone once before you get to the gym: until then no automation runs.
- After an iOS update open both automations, check that they are still on, and press **▶** in the arrival first, then in the departure. On a new iPhone they may arrive switched off.

### How exact is it?

| | Usually | At times |
|---|---|---|
| Arriving | within two minutes of crossing the circle's edge, before or after | up to 5 minutes late |
| Leaving | 2 to 4 minutes after crossing the circle's edge | 10 minutes late or more |

So a visit comes out a few minutes longer than you were inside: it runs from the circle's edge to the circle's edge.

We found no published measurements for Shortcuts itself. These numbers come from other apps that use the same location service of the iPhone, so take them as what to expect, not as a promise. Now and then iOS misses an arrival or a departure altogether.

ClockManage makes up for that:

- It takes the time the signal was sent, not the time the PC read it.
- A stay of under 20 minutes doesn't count, so walking past the gym is no workout, not even there and back. If you really trained for less, press **I'm done** before you leave, or add it with **Log a workout**: both count from 5 minutes.
- Out and back within 30 minutes is still the same visit (within 10 minutes if you had been there for less than 20): indoors the iPhone loses its place now and then.
- A visit without a departure ends by itself three hours after the arrival (an hour after its usual end, if you train for more than two hours) and gets your usual length; until then the PC shows *At the gym*. If the arrival got lost, the PC fills in a likely start, but only on a workout day and around the time of the workout. Both say *the time is a guess*.
- The pencil in *Recent workouts* corrects any of the last eight visits, and **Log a workout** adds one that was missed in the last seven days.

**To the second** only what you do yourself is exact, an NFC sticker or a button: see [More ways to say it](#more-ways-to-say-it).

## No signal?

The list *What came from the iPhone* on the PC (**Sport → Settings**) tells which half to look in.

### Nothing reached the PC

| What you see | What to do |
|---|---|
| ▶ ends without an error, but nothing new shows on the PC | The link isn't whole, or it is an old one: the iPhone shows no error for that. Delete the whole address in the action and paste the link from *Sport → Settings* again, with the word at its end. |
| ▶ ends with an error about the address (*URL*) | The beginning of the link is missing: it must start with `https://ntfy.sh/`. |
| ▶ ends with *The network connection was lost* | Press **▶** again, then try it without Wi-Fi and without a VPN. If the error stays, tap the small arrow on the action and delete the rows under *Headers*: this link needs none. |
| ▶ works on Wi-Fi, but not without it | Turn **Shortcuts** on in *Settings → Cellular*, and try it without a VPN or an ad blocker. |
| The iPhone asks whether to allow *ntfy.sh* | Press **▶** once more on the unlocked phone and choose **Always Allow**. |
| ▶ works, but at the gym nothing happens | The automation waits for you or is off. iOS 27: **Automation** on, **Confirm Before Run** off, **Allow Running When Locked** on. iOS 17–26: **Run Immediately**. Then go through [Make it precise](#5-make-it-precise). |
| The iPhone says *Automation failed* | Read the reason under it. *The Internet connection appears to be offline* or *The request timed out*: there was no network at that moment, and Shortcuts doesn't try again. Press **I'm there** on the PC or in the web app, or log the workout later; if it happens every time, see [A gym without a signal](#a-gym-without-a-signal). If it speaks of permissions or of a locked device, unlock the iPhone, press **▶** in the automation, choose **Always Allow**, and turn on **Allow Running When Locked** in **ⓘ → Privacy**. |
| The PC says *ntfy.sh doesn't answer* | The PC has no internet, or its network blocks ntfy.sh. The signals wait there for three and a half days. Once the internet is back, the PC asks again within 10 minutes. |
| The PC says *This PC's clock is slow* | Set it right: on Windows *Settings → Time & language → Date & time*, the right time zone, then **Sync now**. Nothing is lost: the PC takes the signals as soon as its time is right. |

### It reached the PC, but…

| The PC says | What to do |
|---|---|
| *The link works. Type arrive or leave at its end* | The word is missing at the end of the link: type it in the automation. If it is there, the bare link was only opened, by a messenger's preview or by the page still open in Safari: nothing to do. |
| *Unknown word* | A typo: it must be `arrive` or `leave`. |
| *You left within 20 minutes: not counted* | You only passed by, or it was a test. |
| *You left*, but you are still training | The iPhone lost its place for a moment. If it finds you again within 30 minutes, nothing is lost. If not, correct the end with the pencil. If it happens often, make the circle of the departure larger, 200–300 m. |
| *You left, but no arrival came before* | iOS missed the arrival. **Log a workout** adds the visit. |
| *You arrived*, but you only walk past the gym | Press **I'm not there**. If you often walk past, set a time range in the Arrive automation: your usual gym hours. |
| Anything, and you live or work within about 300 m of the gym | The iPhone can't tell the two apart. Delete both automations and check in with an NFC sticker, the gym's Wi-Fi or a button: see [More ways to say it](#more-ways-to-say-it). |
| *Said before* | Nothing: two automations said the same. |

### A gym without a signal

In a basement the iPhone may lose the network before it has sent the word. Two things help: make the circle of the arrival larger, 200–300 m, so that the signal goes out while you are still on the street, or put an NFC sticker at the entrance.

## More ways to say it

Any automation or button with the same action says the same thing. You can have several: the PC takes the first and ignores the rest. Press **▶** once in each of them and choose **Always Allow**.

- **An NFC sticker** at the entrance, on your gym bag or on your locker: hold the unlocked iPhone to it. In Shortcuts choose **NFC** instead of **Arrive** and scan the sticker. Any will do, new or used, because the iPhone reads only its number. On metal an ordinary one can't be read: for a metal locker or door buy one sold as *on-metal*.
- **The gym's Wi-Fi**, if your phone joins it by itself: choose **Wi-Fi** instead of **Arrive**. Use it only for `arrive`: the phone loses Wi-Fi now and then while you are still there. Some people with iOS 26 say that it starts only when they join the network by hand, so check it at the gym once.
- **A button** on the Home Screen, in Control Center (iOS 18 or newer) or on the Action button, if your iPhone has one: an ordinary shortcut with the same action.
- The word `going` at the end of the link means *I'm going*: the reminders wait for 30 minutes.

## What is sent, and where it is kept

- **Your PC is the server.** There is no ClockManage server. Your visits, goals and settings are files on your PC: `sport.json` and `config.json` in `%APPDATA%\com.nikgob.clockmanage` (on Linux in `~/.local/share/com.nikgob.clockmanage`).
- **The iPhone sends one word** to [ntfy.sh](https://ntfy.sh), a public mailbox, and the PC picks it up there. So the PC may be off while you are at the gym: it learns about the visit when you turn it on, up to three and a half days later.
- **The iPhone never sends where you are.** The circle stays in it.
- **ntfy.sh can read what is sent**: the word, the time, your secret link and the internet address of your phone. Nobody on the way can, because the connection is encrypted. It keeps the word for three and a half days, its request log, with the link, the word and the address in it, for up to 60 days, and backups for up to 14 days ([its privacy policy](https://docs.ntfy.sh/privacy/)), and it passes messages on to Google's push service, as it does for its own Android app. Your name and the gym aren't in there. Only the internet address tells a little: your provider and the rough area, and on the gym's own Wi-Fi it is the gym's.
- **With the AI coach on** (it is off at first), the AI gets your workouts, your goal, about where you live (never the address) and what you write under *About you*, and a map service gets the names of towns: see [Good to know](../README.md#good-to-know) in the README.

**A new link:** *Sport → Settings → New link*. The old one stops working at once: put the new one into both automations.

**To stop:** delete the two automations and turn off *Settings → Sport*.
