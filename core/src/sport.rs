//! Sport, an optional feature (off until turned on in Settings): workout days, reminders that stop
//! once the iPhone says you are at the gym, the visits and the goal of a week.
//!
//! Everything here is pure: the settings (`Sport`), what happened (`Journal`) and the time give the
//! rest. The app keeps the journal in `sport.json` and fetches what the iPhone sends
//! (`backend/src/sport.rs`).
//!
//! The iPhone's side is two automations of its Shortcuts app (`docs/sport.md`): both open the PC's
//! secret link with a word at its end, `arrive` at the gym and `leave` on the way out.

use std::collections::{BTreeMap, BTreeSet};

use chrono::{Datelike, Duration, NaiveDate};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::clock::{self, Ts, TzSpec, MIN, SEC};
use crate::coach::Coach;
use crate::config::fmt_hm;
use crate::i18n::tr;
use crate::relay::{self, NTFY};
use crate::stats::week_monday;
use crate::tr;

const DAY: i64 = 24 * 60 * MIN;
/// "I'm going" holds the reminders back for this long.
const GOING: i64 = 30 * MIN;
/// A shorter visit is a walk past the gym, or a test of the automations: it doesn't count.
const MIN_VISIT: i64 = 20 * MIN;
/// Back within this time it is still the same visit: indoors a phone loses its place for a while.
const FLAP: i64 = 30 * MIN;
/// The same while the visit is too short to count. After a longer time it begins anew: somebody
/// walked past before, more likely, and comes now.
const FLAP_SHORT: i64 = 10 * MIN;
/// The link sends its message "in 3 days", the longest ntfy.sh takes. The PC sees it at once all
/// the same, and it is kept until then: one sent for now is gone after 12 hours, and a PC that was
/// off for a night would never hear of the visit. The time on such a message is 3 days ahead; the
/// tag, which the link sets too, says so.
const AHEAD: i64 = 3 * DAY;
const AHEAD_TAG: &str = "3d";
/// How long the service may hand the same message out again (3 days and 12 hours).
const KEPT: i64 = 4 * DAY;
pub const LOG_MIN: std::ops::RangeInclusive<i64> = 5..=600;
/// How hard a workout was: easy, normal, hard, all out.
pub const EFFORTS: [u8; 4] = [2, 4, 7, 10];

/// The settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sport {
    /// The whole feature: while off, nothing of it runs, polls or shows.
    pub enabled: bool,
    /// Workout days, Monday..Sunday; one at least.
    pub days: [bool; 7],
    /// What the reminders call the gym.
    pub place: String,
    /// One may come from `time_min` to `until_min` (minutes after midnight; both the same: at that
    /// time), and a workout takes `minutes`.
    pub time_min: u32,
    pub until_min: u32,
    pub minutes: u32,
    /// Days with a workout a week.
    pub goal: u32,
    /// The reminder comes this long before `time_min`, and with `repeat` again every `repeat_min`.
    pub lead_min: u32,
    pub repeat: bool,
    pub repeat_min: u32,
    /// A reminder rings and stands over everything on the PC; off: only a notification.
    pub pc_alarm: bool,
    /// The secret of the link: an ntfy.sh topic only this PC and the iPhone know.
    pub topic: String,
    /// The AI that looks for races and at the training.
    pub coach: Coach,
}

impl Default for Sport {
    fn default() -> Self {
        Self {
            enabled: false,
            days: [true, false, true, false, true, false, false],
            place: tr("sport_gym").into(),
            time_min: 18 * 60 + 30,
            until_min: 20 * 60 + 30,
            minutes: 90,
            goal: 3,
            lead_min: 30,
            repeat: false,
            repeat_min: 10,
            pc_alarm: true,
            topic: String::new(),
            coach: Coach::default(),
        }
    }
}

impl Sport {
    pub fn normalize(&mut self) {
        if !self.days.contains(&true) {
            self.days = Self::default().days;
        }
        self.place = self.place.split_whitespace().collect::<Vec<_>>().join(" ").chars().take(24).collect::<String>().trim_end().into();
        if self.place.is_empty() {
            self.place = tr("sport_gym").into();
        }
        self.time_min = self.time_min.min(24 * 60 - 1);
        self.until_min = self.until_min.clamp(self.time_min, 24 * 60 - 1);
        self.minutes = self.minutes.clamp(30, 240);
        self.goal = self.goal.clamp(1, 7);
        self.lead_min = self.lead_min.clamp(5, 120);
        self.repeat_min = self.repeat_min.clamp(5, 60);
        self.coach.normalize();
    }

    /// Another secret: what the old link sends isn't heard any more.
    pub fn new_link(&mut self) {
        self.topic = relay::new_topic();
    }

    /// The coach is a part of Sport: with Sport off it is off too.
    pub fn coach_on(&self) -> bool {
        self.enabled && self.coach.enabled
    }

    /// What the iPhone opens, with the word at its end. By itself it says nothing (`Meant::Opened`),
    /// so a messenger that looks at the link for a preview doesn't send anybody to the gym.
    pub fn link(&self) -> String {
        format!("{NTFY}/{}/send?in=3d&tags={AHEAD_TAG}&m=", self.topic)
    }

    /// Where the PC reads it: everything still kept, the messages of the days ahead too.
    pub fn poll_url(&self) -> String {
        format!("{NTFY}/{}/json?poll=1&since=all&sched=1", self.topic)
    }

    fn on(&self, date: NaiveDate) -> bool {
        self.days[date.weekday().num_days_from_monday() as usize]
    }

    /// When one may come: "18:30–20:30", or "18:30".
    pub fn time(&self) -> String {
        let (from, until) = (fmt_hm(self.time_min), fmt_hm(self.until_min));
        if from == until { from } else { format!("{from}–{until}") }
    }

    /// "Gym · 18:30–20:30".
    pub fn title(&self) -> String {
        format!("{} · {}", self.place, self.time())
    }

    /// On `date`: (the first reminder, from when and until when one may come, the workout's end).
    fn times(&self, date: NaiveDate, tz: TzSpec) -> (Ts, Ts, Ts, Ts) {
        let [starts, until] = [self.time_min, self.until_min].map(|min| clock::date_minute(date, tz, min));
        (starts - self.lead_min as i64 * MIN, starts, until, until + self.minutes as i64 * MIN)
    }

    /// Nobody said it was over: a visit ends by itself after this long.
    fn longest(&self) -> i64 {
        (self.minutes as i64 + 60).max(180) * MIN
    }
}

/// Who said so.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum By {
    #[default]
    Iphone,
    /// A button, here or on the phone.
    Hand,
    /// Nobody: a word was missing, and the app took the usual time.
    Guess,
    /// The whole workout was typed in.
    Logged,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Visit {
    pub from: Ts,
    /// `None` while it goes on.
    pub to: Option<Ts>,
    pub start: By,
    pub end: By,
    /// Out and back again, the last time: if the return was none, it had ended with the first.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub back: Option<(Ts, Ts)>,
    /// How long it was outside before that. Below zero: time inside before `from` that counts too.
    pub away: i64,
    /// What it was, for a workout typed in; empty: the gym.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub name: String,
    /// How hard it was, one of `EFFORTS`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub effort: Option<u8>,
}

impl Visit {
    pub fn len(&self, now: Ts) -> i64 {
        self.to.unwrap_or(now) - self.from
    }

    /// The time at the gym: without the times outside in between.
    fn inside(&self, now: Ts) -> i64 {
        self.len(now) - self.away - self.back.map_or(0, |(out, back)| back - out)
    }

    /// Long enough for a workout.
    pub fn counts(&self, now: Ts) -> bool {
        match self.end {
            By::Logged | By::Guess => true,
            By::Iphone if self.start != By::Hand => self.inside(now) >= MIN_VISIT,
            // Whoever says so knows better: as short as one typed in. "I'm there" may be pressed
            // only on the way out, if the iPhone missed the arrival.
            By::Hand | By::Iphone => self.inside(now) >= LOG_MIN.start() * MIN,
        }
    }

    /// The same visit with the times typed in.
    pub fn corrected(&self, start: Ts, end: Ts, now: Ts) -> Result<Self, String> {
        if (self.from, self.to) == (start, Some(end)) {
            return Ok(self.clone());
        }
        if !LOG_MIN.contains(&((end - start) / MIN)) {
            return Err(tr("sport_a_workout_is_5_to_600").into());
        }
        if end > now {
            return Err(tr("sport_it_cant_end_in_the_future").into());
        }
        let by = if self.start == By::Logged { By::Logged } else { By::Hand };
        Ok(Self { from: start, to: Some(end), start: by, end: by, back: None, away: 0, ..self.clone() })
    }

    /// Back within this time after its end it goes on.
    fn flap(&self) -> i64 {
        if self.start == By::Hand || self.inside(0) >= MIN_VISIT { FLAP } else { FLAP_SHORT }
    }
}

/// What a line of the iPhone's came to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Meant {
    Arrived,
    Left,
    /// Left too soon for a workout.
    Passed,
    Going,
    /// Said before: at the gym already, or gone already.
    Same,
    /// Left, but nobody had come.
    Alone,
    /// The link was opened with no word at its end.
    Opened,
    #[default]
    Unknown,
}

/// A line of the iPhone's, kept so that it is never taken twice and shows in the settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Signal {
    pub id: String,
    pub word: String,
    /// When it was sent, by the service's clock, and when the PC took it.
    pub at: Ts,
    pub got: Ts,
    pub meant: Meant,
}

/// A line as the service keeps it.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub id: String,
    pub text: String,
    pub at: Ts,
}

impl Line {
    /// Sent later than it is now: the PC's clock is slow.
    pub fn ahead(&self, now: Ts) -> bool {
        self.at > now + 5 * MIN
    }
}

/// The later of the two. One from the future was noted while the PC's clock was fast.
pub fn later(was: Option<Ts>, at: Ts, now: Ts) -> Option<Ts> {
    was.filter(|t| *t <= now).max(Some(at))
}

/// What the service answers to `Sport::poll_url`, in the order it was sent.
pub fn lines(body: &str) -> Vec<Line> {
    let line = |l: &str| {
        let v: Value = serde_json::from_str(l).ok()?;
        let at = v["time"].as_i64()?.checked_mul(SEC)?;
        let ahead = v["tags"].as_array().is_some_and(|t| t.iter().any(|t| t == AHEAD_TAG));
        Some(Line { id: v["id"].as_str()?.into(), text: v["message"].as_str()?.into(), at: if ahead { at - AHEAD } else { at } })
    };
    let mut all: Vec<Line> = body.lines().filter_map(line).collect();
    all.sort_by_key(|l| l.at);
    all
}

/// Where today's workout stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum State {
    /// Not a workout day.
    Rest,
    /// Later today.
    Planned,
    /// Time to get ready: from the first reminder to the start.
    Soon,
    /// The time one may come in.
    Window,
    Going,
    Late,
    Gym,
    Done,
    Skipped,
    /// The time is over, and nobody came.
    Missed,
}

/// A day of the week's row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Mark {
    None,
    Planned,
    Done,
    Skipped,
}

/// What happened (`sport.json`).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Journal {
    /// By their start. One at most goes on.
    pub visits: Vec<Visit>,
    /// Workout days skipped by hand, with the reason if there was one.
    pub skips: BTreeMap<NaiveDate, String>,
    /// When "I'm going" was last said.
    pub going: Option<Ts>,
    /// When the last reminder came or was put off: a restart doesn't repeat it.
    pub reminded: Option<Ts>,
    /// What came from the iPhone lately, the newest last.
    pub signals: Vec<Signal>,
}

impl Journal {
    /// Takes a line of the iPhone's. A PC that was off gets lines hours and days later, so what
    /// one means goes by when it was sent. `None`: taken before, or not yet.
    pub fn signal(&mut self, cfg: &Sport, tz: TzSpec, line: &Line, now: Ts) -> Option<Meant> {
        if self.signals.iter().any(|s| s.id == line.id) {
            return None;
        }
        // The PC's clock is wrong, as after a start with an empty battery. The line comes again.
        if line.ahead(now) || line.at < now - KEPT {
            return None;
        }
        // A little behind the service's it may be: nothing happens in the future.
        let at = line.at.min(now);
        let word: String = line.text.trim().chars().take(24).collect();
        let meant = match word.to_ascii_lowercase().as_str() {
            "arrive" if self.arrive(cfg, at, By::Iphone) => Meant::Arrived,
            "arrive" => Meant::Same,
            "leave" => self.leave(cfg, tz, at, By::Iphone),
            "going" => {
                self.going = later(self.going, at, now);
                Meant::Going
            }
            // What ntfy.sh makes of an empty message.
            "" | "triggered" => Meant::Opened,
            _ => Meant::Unknown,
        };
        self.signals.push(Signal { id: line.id.clone(), word, at, got: now, meant });
        // Older ones don't come again; the last few stay for the settings. ntfy.sh takes 250 a day
        // from one address, so what it keeps fits.
        let mut left = self.signals.len().min(1000);
        let cut = self.signals.len() - left;
        self.signals.drain(..cut);
        self.signals.retain(|s| {
            left -= 1;
            left < 8 || now - s.got < KEPT
        });
        Some(meant)
    }

    fn add(&mut self, v: Visit) {
        let from = self.free(v.from);
        self.visits.push(Visit { from, ..v });
        self.sort();
    }

    fn sort(&mut self) {
        self.visits.sort_by_key(|v| v.from);
    }

    /// A visit is known by its start: one that no other has, a moment later if need be.
    fn free(&self, from: Ts) -> Ts {
        (from..).find(|at| self.visits.iter().all(|v| v.from != *at)).unwrap_or(from)
    }

    /// At the gym since `at`. False: that is nothing new. A button pressed while the PC was off and
    /// the iPhone's words get here in any order, so there may be later visits already.
    pub fn arrive(&mut self, cfg: &Sport, at: Ts, by: By) -> bool {
        self.settle(cfg, at);
        let n = self.visits.partition_point(|v| v.from <= at);
        let (before, after) = self.visits.split_at_mut(n);
        if let Some(v) = before.iter_mut().rev().find(|v| v.start != By::Logged) {
            let to = v.to.unwrap_or(Ts::MAX);
            if at <= to {
                // Its start was made up: this is the real one.
                let guess = v.start == By::Guess;
                if guess {
                    (v.from, v.start) = (at, by);
                    self.sort();
                }
                return guess;
            }
            if at - to <= FLAP {
                // After "I'm done" the phone may say it once more on the way out. But a short one may
                // have been a mistake: then this is a visit of its own.
                let done = v.end == By::Hand && by == By::Iphone && v.counts(at);
                if done && v.inside(at) >= MIN_VISIT {
                    return false;
                }
                if !done && at - to <= v.flap() {
                    (v.back, v.to) = (Some((to, at)), None);
                    return true;
                }
                if !v.counts(at) {
                    *v = Visit { from: at, start: by, away: -v.inside(at), ..Visit::default() };
                    return true;
                }
            }
        }
        // "I'm there" was pressed before the signal got here: the door knows better. And anybody
        // knows better than a start that was made up.
        let reach = |v: &Visit| if by == By::Iphone || v.start == By::Guess { cfg.longest() } else { FLAP };
        if let Some(v) = after.iter_mut().find(|v| v.start != By::Logged && v.from - at < reach(v)) {
            (v.from, v.start) = (at, by);
            self.sort();
        } else {
            // The departure may have got here first.
            let left = self.signals.iter().filter(|s| s.meant == Meant::Alone && (at..at + cfg.longest()).contains(&s.at));
            let to = left.map(|s| s.at).min();
            self.add(Visit { from: at, to, start: by, ..Visit::default() });
        }
        true
    }

    /// Out of the gym at `at`.
    pub fn leave(&mut self, cfg: &Sport, tz: TzSpec, at: Ts, by: By) -> Meant {
        self.settle(cfg, at);
        if let Some(v) = self.visits.iter_mut().rev().find(|v| v.start != By::Logged && v.from <= at) {
            // Also a visit the app has closed by itself: this is when it really ended.
            if at - v.from <= DAY / 2 && (v.to.is_none() || v.end == By::Guess) {
                // "I'm done" may get here after a return later than itself.
                v.away += v.back.take().map_or(0, |(out, back)| back.min(at) - out.min(at));
                (v.to, v.end) = (Some(at), by);
                return if v.counts(at) { Meant::Left } else { Meant::Passed };
            }
            if at <= v.to.unwrap_or(v.from) + v.flap() {
                return Meant::Same;
            }
        }
        let date = clock::local_date(at, tz);
        if self.on(date, tz, at).is_some() {
            return Meant::Same;
        }
        // The arrival got lost (no network at the door). On a workout day, in its time, that was
        // the workout; its start is a guess to correct by hand.
        let (_, starts, _, ends) = cfg.times(date, tz);
        let from = starts.max(at - cfg.minutes as i64 * MIN);
        let planned = cfg.on(date) && !self.skips.contains_key(&date);
        // It wasn't lost if it was the iPhone's last word: somebody said "I'm not there" since.
        let word = |s: &&Signal, w: &str| s.word.eq_ignore_ascii_case(w);
        let last = self.signals.iter().rev().find(|s| word(s, "arrive") || word(s, "leave"));
        let lost = last.is_none_or(|s| word(&s, "leave") || clock::local_date(s.at, tz) != date);
        if by != By::Iphone || !planned || !lost || at - from < MIN_VISIT || at > ends + cfg.longest() {
            return Meant::Alone;
        }
        self.add(Visit { from, to: Some(at), start: By::Guess, end: by, ..Visit::default() });
        Meant::Left
    }

    /// Ends a visit nobody ended, and forgets the ones too short to count. True if anything changed.
    pub fn settle(&mut self, cfg: &Sport, now: Ts) -> bool {
        let n = self.visits.len();
        self.visits.retain(|v| v.to.is_none_or(|to| v.counts(now) || now - to <= FLAP));
        let mut changed = n != self.visits.len();
        for v in self.visits.iter_mut().filter(|v| v.to.is_none() && now - v.from > cfg.longest()) {
            // The last return may have been none: then it had ended before that.
            let usual = v.from + cfg.minutes as i64 * MIN;
            (v.to, v.end) = (Some(v.back.map_or(usual, |(out, _)| usual.max(out))), By::Guess);
            changed = true;
        }
        changed
    }

    /// The visit that went on at `at` wasn't one: a test, or a walk past the gym. After a return
    /// only the return wasn't.
    pub fn not_there(&mut self, at: Ts) {
        // Pressed while the PC was off, it may get here after the departure.
        let once = |v: &Visit| v.away == 0 && v.back.is_none() && matches!(v.end, By::Iphone | By::Guess);
        let on = |v: &Visit| v.from <= at && v.to.is_none_or(|to| at < to && once(v));
        if let Some(i) = self.visits.iter().rposition(on) {
            // Or after the real arrival, which didn't begin a visit then.
            let during = at..self.visits[i].to.unwrap_or(Ts::MAX);
            let came = |s: &&Signal| s.word.eq_ignore_ascii_case("arrive") && during.contains(&s.at) && self.visits.iter().all(|v| v.from != s.at);
            let came = self.signals.iter().find(came).map(|s| s.at);
            let v = &mut self.visits[i];
            match (v.back.take(), came) {
                (Some((out, _)), _) => v.to = Some(out),
                (None, Some(from)) => (v.from, v.start) = (from, By::Iphone),
                (None, None) => _ = self.visits.remove(i),
            }
        }
    }

    /// The last workout of `date`, by the day it began.
    pub fn on(&self, date: NaiveDate, tz: TzSpec, now: Ts) -> Option<&Visit> {
        self.visits.iter().rev().find(|v| v.to.is_some() && v.counts(now) && clock::local_date(v.from, tz) == date)
    }

    pub fn open(&self) -> Option<&Visit> {
        self.visits.iter().rev().find(|v| v.to.is_none())
    }

    pub fn state(&self, cfg: &Sport, tz: TzSpec, now: Ts) -> State {
        let date = clock::local_date(now, tz);
        let (first, starts, until, ends) = cfg.times(date, tz);
        if self.open().is_some() {
            State::Gym
        } else if self.on(date, tz, now).is_some() {
            State::Done
        } else if self.skips.contains_key(&date) {
            State::Skipped
        } else if self.going.is_some_and(|g| (0..GOING).contains(&(now - g))) {
            State::Going
        } else if !cfg.on(date) {
            State::Rest
        } else if now < first {
            State::Planned
        } else if now < starts {
            State::Soon
        } else if now < until {
            State::Window
        } else if now < ends {
            State::Late
        } else {
            State::Missed
        }
    }

    /// When the next reminder of today comes, if one still does.
    pub fn next_reminder(&self, cfg: &Sport, tz: TzSpec, now: Ts) -> Option<Ts> {
        let date = clock::local_date(now, tz);
        let (first, _, _, ends) = cfg.times(date, tz);
        if !cfg.on(date) || !matches!(self.state(cfg, tz, now), State::Planned | State::Soon | State::Window | State::Going | State::Late) {
            return None;
        }
        // Later than now: said while the clock was wrong.
        let again = match self.reminded.filter(|r| (first..=now).contains(r)) {
            Some(_) if !cfg.repeat => return None,
            Some(r) => r + cfg.repeat_min as i64 * MIN,
            None => first,
        };
        // Gone too soon: the phone may only have lost its place, so it has some minutes to come back.
        let back = self.visits.last().filter(|v| !v.counts(now)).and_then(|v| Some(v.to? + v.flap()));
        let going = self.going.filter(|g| *g <= now).map_or(first, |g| g + GOING);
        let at = again.max(going).max(back.unwrap_or(first));
        (at < ends).then_some(at)
    }

    /// A workout typed in, that ended at `end`.
    pub fn log(&mut self, name: &str, minutes: i64, end: Ts) -> Result<(), String> {
        if !LOG_MIN.contains(&minutes) {
            return Err(tr("sport_a_workout_is_5_to_600").into());
        }
        let name = name.trim().chars().take(40).collect();
        self.add(Visit { from: end - minutes * MIN, to: Some(end), start: By::Logged, end: By::Logged, name, ..Visit::default() });
        Ok(())
    }

    fn at(&mut self, from: Ts) -> Result<&mut Visit, String> {
        self.visits.iter_mut().find(|v| v.from == from).ok_or_else(|| tr("sport_this_workout_is_gone").into())
    }

    /// Corrects when the visit that began at `from` began and ended.
    pub fn correct(&mut self, from: Ts, start: Ts, end: Ts, now: Ts) -> Result<(), String> {
        let free = if start == from { from } else { self.free(start) };
        let v = self.at(from)?;
        *v = Visit { from: free, ..v.corrected(start, end, now)? };
        self.sort();
        Ok(())
    }

    pub fn remove(&mut self, from: Ts) {
        self.visits.retain(|v| v.from != from);
    }

    pub fn rate(&mut self, from: Ts, effort: u8) -> Result<(), String> {
        self.at(from)?.effort = EFFORTS.contains(&effort).then_some(effort);
        Ok(())
    }

    /// The days with a workout.
    fn done(&self, tz: TzSpec, now: Ts) -> BTreeSet<NaiveDate> {
        self.visits.iter().filter(|v| v.to.is_some() && v.counts(now)).map(|v| clock::local_date(v.from, tz)).collect()
    }

    /// The last months against the goal, the oldest first, from the first workout on record. A week
    /// belongs to the month of its Thursday.
    pub fn months(&self, goal: u32, tz: TzSpec, now: Ts, count: usize) -> Vec<Month> {
        let (done, this) = (self.done(tz, now), week_monday(clock::local_date(now, tz)));
        let mut months: Vec<Month> = vec![];
        let Some(start) = done.first().map(|day| week_monday(*day)) else { return months };
        for monday in start.iter_weeks().take_while(|m| *m <= this) {
            let first = (monday + Duration::days(3)).with_day(1).expect("a month has a first day");
            if months.last().is_none_or(|m| m.first != first) {
                months.push(Month { first, weeks: vec![], met: 0, of: 0, going: false });
            }
            let (month, days) = (months.last_mut().expect("just there"), done.range(monday..monday + Duration::days(7)).count() as u32);
            month.weeks.push(days);
            month.going = monday == this;
            // This week isn't over, and of the first one only a part may be known.
            if days >= goal || !month.going && monday != start {
                month.of += 1;
                month.met += u32::from(days >= goal);
            }
        }
        months.split_off(months.len().saturating_sub(count))
    }

    pub fn overview(&self, cfg: &Sport, tz: TzSpec, now: Ts) -> Overview {
        let date = clock::local_date(now, tz);
        let (_, starts, until, ends) = cfg.times(date, tz);
        let state = self.state(cfg, tz, now);
        let visit = if state == State::Gym { self.open() } else { self.on(date, tz, now) }.cloned();
        let (done, monday) = (self.done(tz, now), week_monday(date));
        let in_week = |m: NaiveDate| done.range(m..m + Duration::days(7)).count() as u32;
        let before = (1..).map(|w| monday - Duration::days(7 * w)).take_while(|m| in_week(*m) >= cfg.goal).count() as u32;
        Overview {
            state,
            starts,
            until,
            ends,
            visit,
            note: self.skips.get(&date).cloned().unwrap_or_default(),
            next: (1..=7).map(|d| date + Duration::days(d)).find(|d| cfg.on(*d)).unwrap_or(date),
            week: std::array::from_fn(|i| {
                let d = monday + Duration::days(i as i64);
                if done.contains(&d) {
                    Mark::Done
                } else if self.skips.contains_key(&d) {
                    Mark::Skipped
                } else if cfg.on(d) && d >= date {
                    Mark::Planned
                } else {
                    Mark::None
                }
            }),
            today: date.weekday().num_days_from_monday() as usize,
            done: in_week(monday),
            streak: before + u32::from(in_week(monday) >= cfg.goal),
            months: self.months(cfg.goal, tz, now, 3),
        }
    }
}

/// What the screen and the phone show.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Overview {
    pub state: State,
    /// Today's workout by the plan (on a day without one: when it would be): from when and until
    /// when one may come, and the end of one that begins last.
    pub starts: Ts,
    pub until: Ts,
    pub ends: Ts,
    /// The visit that goes on, or the last one of today.
    pub visit: Option<Visit>,
    /// Why today was skipped.
    pub note: String,
    /// The next workout day after today.
    pub next: NaiveDate,
    /// Monday..Sunday of this week, and which of them is today.
    pub week: [Mark; 7],
    pub today: usize,
    /// Days of this week with a workout, and weeks in a row with the goal met.
    pub done: u32,
    pub streak: u32,
    /// This month and the ones before it.
    pub months: Vec<Month>,
}

/// How steadily a month went.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Month {
    pub first: NaiveDate,
    /// The days with a workout in each of its weeks; the last one still goes on while `going`.
    pub weeks: Vec<u32>,
    pub going: bool,
    /// In how many of the weeks that can be judged the goal was met.
    pub met: u32,
    pub of: u32,
}

/// The title and the text of a reminder at `now`, when one may come from `starts` to `until`.
pub fn reminder(cfg: &Sport, starts: Ts, until: Ts, now: Ts) -> (String, String) {
    let text = if now < starts {
        // The last seconds of a minute count as the whole: "in 30 min", not 29.
        tr!("sport_in_min_time_to_get_ready", min = (starts - now + MIN - 1) / MIN)
    } else if now < until + MIN {
        tr("sport_time_to_go").into()
    } else {
        tr!("sport_min_late_still_going", min = (now - until) / MIN)
    };
    (cfg.title(), text)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TZ: TzSpec = TzSpec::Fixed(180);

    fn cfg() -> Sport {
        Sport { enabled: true, until_min: 18 * 60 + 30, repeat: true, topic: "cmtest".into(), ..Sport::default() }
    }

    /// A time of the week of Monday 28 September 2026: day 0..6, "18:30".
    fn t(day: i64, hm: &str) -> Ts {
        clock::date_minute(NaiveDate::from_ymd_opt(2026, 9, 28).unwrap() + Duration::days(day), TZ, clock::parse_hm(hm).unwrap())
    }

    /// Takes `word` sent at `at` and got at `now`; every line has its own id.
    fn say_later(j: &mut Journal, word: &str, at: Ts, now: Ts) -> Meant {
        j.signal(&cfg(), TZ, &Line { id: format!("{word}{at}"), text: word.into(), at }, now).unwrap()
    }

    fn say(j: &mut Journal, word: &str, at: Ts) -> Meant {
        say_later(j, word, at, at + 5 * SEC)
    }

    /// Every visit that is over: from when to when.
    fn spans(j: &Journal) -> Vec<(Ts, Ts)> {
        j.visits.iter().filter(|v| v.counts(0)).filter_map(|v| Some((v.from, v.to?))).collect()
    }

    fn state(j: &Journal, at: Ts) -> State {
        j.state(&cfg(), TZ, at)
    }

    /// Every reminder of a day, with what happens on it.
    fn reminders(j: &mut Journal, day: i64, happens: impl FnMut(&mut Journal, Ts)) -> Vec<String> {
        reminders_of(&cfg(), j, day, happens)
    }

    fn reminders_of(c: &Sport, j: &mut Journal, day: i64, mut happens: impl FnMut(&mut Journal, Ts)) -> Vec<String> {
        let mut out = vec![];
        for m in 0..24 * 60 {
            let now = t(day, "0:00") + m * MIN;
            happens(j, now);
            if j.next_reminder(c, TZ, now).is_some_and(|at| at <= now) {
                j.reminded = Some(now);
                out.push(clock::hm(now, TZ));
            }
        }
        out
    }

    #[test]
    fn settings_stay_in_their_limits() {
        let mut c = Sport { days: [false; 7], place: "  My   very long name of a gym downtown ".into(), time_min: 5000, minutes: 1, goal: 0, lead_min: 500, repeat_min: 0, ..Sport::default() };
        c.normalize();
        assert_eq!(c.days, Sport::default().days);
        assert_eq!(c.place, "My very long name of a g");
        assert_eq!((c.time_min, c.minutes, c.goal, c.lead_min, c.repeat_min), (1439, 30, 1, 120, 5));
        c.place = " ".into();
        c.normalize();
        assert_eq!(c.place, "Спортзал");
        // A start after the end takes the end along.
        for (from, until, saved) in [(600, 720, 720), (600, 600, 600), (600, 500, 600), (1200, 5000, 1439)] {
            (c.time_min, c.until_min) = (from, until);
            c.normalize();
            assert_eq!((c.time_min, c.until_min), (from, saved));
        }
        assert_eq!((cfg().time(), Sport::default().title()), ("18:30".into(), "Спортзал · 18:30–20:30".into()));
    }

    #[test]
    fn a_day_goes_from_planned_to_done() {
        let mut j = Journal::default();
        assert_eq!(state(&j, t(1, "18:30")), State::Rest);
        assert_eq!(state(&j, t(0, "17:59")), State::Planned);
        assert_eq!(state(&j, t(0, "18:00")), State::Soon);
        assert_eq!(state(&j, t(0, "18:30")), State::Late);
        assert_eq!(state(&j, t(0, "20:00")), State::Missed);
        assert_eq!(say(&mut j, "arrive", t(0, "18:42")), Meant::Arrived);
        assert_eq!(state(&j, t(0, "18:43")), State::Gym);
        assert_eq!(say(&mut j, "leave", t(0, "20:07")), Meant::Left);
        assert_eq!(state(&j, t(0, "20:08")), State::Done);
        let v = j.on(NaiveDate::from_ymd_opt(2026, 9, 28).unwrap(), TZ, t(0, "20:08")).unwrap();
        assert_eq!((v.from, v.to), (t(0, "18:42"), Some(t(0, "20:07"))));
    }

    #[test]
    fn nobody_is_late_before_the_end_of_the_range() {
        let c = Sport { until_min: 20 * 60 + 30, ..cfg() };
        let mut j = Journal::default();
        for (hm, state) in [("17:59", State::Planned), ("18:29", State::Soon), ("18:30", State::Window), ("20:29", State::Window), ("20:30", State::Late), ("21:59", State::Late), ("22:00", State::Missed)] {
            assert_eq!(j.state(&c, TZ, t(0, hm)), state, "{hm}");
        }
        let o = j.overview(&c, TZ, t(0, "19:00"));
        assert_eq!([o.starts, o.until, o.ends], [t(0, "18:30"), t(0, "20:30"), t(0, "22:00")]);
        // The arrival got lost: the guess is the usual length, not the whole range.
        assert_eq!(j.leave(&c, TZ, t(0, "21:40"), By::Iphone), Meant::Left);
        assert_eq!(spans(&j), [(t(0, "20:10"), t(0, "21:40"))]);
    }

    #[test]
    fn without_repeat_one_reminder_is_all() {
        let c = Sport { until_min: 20 * 60 + 30, repeat: false, ..cfg() };
        let day = |c: &Sport, j: Journal, happens: fn(&mut Journal, Ts)| reminders_of(c, &mut j.clone(), 0, happens);
        assert_eq!(day(&c, Journal::default(), |_, _| ()), ["18:00"]);
        // It may come later: "I'm going" was pressed before it, or the PC was off.
        assert_eq!(day(&c, Journal::default(), |j, now| if now == t(0, "17:50") { j.going = Some(now) }), ["18:20"]);
        let j = Journal { reminded: Some(t(-3, "18:00")), ..Journal::default() };
        assert_eq!(j.next_reminder(&c, TZ, t(0, "19:10")), Some(t(0, "18:00")));
        // With it they go on to the end of the last workout.
        let all = day(&Sport { repeat: true, ..c }, Journal::default(), |_, _| ());
        assert_eq!((all.len(), all.last().unwrap().as_str()), (24, "21:50"));
    }

    #[test]
    fn reminders_repeat_until_the_iphone_is_there() {
        assert_eq!(reminders(&mut Journal::default(), 1, |_, _| ()), [""; 0]);
        let all = ["18:00", "18:10", "18:20", "18:30", "18:40", "18:50", "19:00", "19:10", "19:20", "19:30", "19:40", "19:50"];
        assert_eq!(reminders(&mut Journal::default(), 0, |_, _| ()), all);
        // At the gym at 18:25.
        let mut j = Journal::default();
        assert_eq!(reminders(&mut j, 0, |j, now| { if now == t(0, "18:25") { say(j, "arrive", now); } }), all[..3]);
        // "I'm going" at 18:12 holds them back for half an hour, a skip for good.
        let going = |j: &mut Journal, now| if now == t(0, "18:12") { j.going = Some(now) };
        assert_eq!(reminders(&mut Journal::default(), 0, going)[..4], ["18:00", "18:10", "18:42", "18:52"]);
        let skip = |j: &mut Journal, now| if now == t(0, "18:12") { j.skips.insert(clock::local_date(now, TZ), String::new()); };
        assert_eq!(reminders(&mut Journal::default(), 0, skip), all[..2]);
        // The PC's clock was hours ahead, and is set right.
        let mut j = Journal { reminded: Some(t(0, "19:30")), going: Some(t(0, "19:35")), ..Journal::default() };
        assert_eq!(reminders(&mut j.clone(), 0, |_, _| ())[..3], all[..3]);
        say(&mut j, "going", t(0, "18:12"));
        assert_eq!((state(&j, t(0, "18:41")), state(&j, t(0, "18:42"))), (State::Going, State::Late));
    }

    #[test]
    fn walking_past_the_gym_is_no_workout() {
        let mut j = Journal::default();
        // There and back.
        let past = |j: &mut Journal, now| {
            if [t(0, "18:12"), t(0, "18:24")].contains(&now) {
                assert_eq!(say(j, "arrive", now), Meant::Arrived);
            } else if [t(0, "18:18"), t(0, "18:30")].contains(&now) {
                assert_eq!(say(j, "leave", now), Meant::Passed);
            }
        };
        // The reminders go on, 10 minutes later: the phone may only have lost its place.
        assert_eq!(reminders(&mut j, 0, past)[..4], ["18:00", "18:10", "18:40", "18:50"]);
        assert_eq!(state(&j, t(0, "18:19")), State::Soon);
        assert_eq!(j.overview(&cfg(), TZ, t(0, "19:00")).done, 0);
        assert!(j.settle(&cfg(), t(0, "19:01")));
        assert_eq!(j.visits, []);
        // Past the gym on the way home for the bag: the workout begins with the second arrival.
        for (word, at) in [("arrive", "18:05"), ("leave", "18:07"), ("arrive", "18:33"), ("leave", "20:05")] {
            say(&mut j, word, t(2, at));
        }
        assert_eq!(spans(&j), [(t(2, "18:33"), t(2, "20:05"))]);
        // Out of place for a quarter of an hour that early: a later start, but not a lost workout.
        for (word, at) in [("arrive", "18:35"), ("leave", "18:49"), ("arrive", "19:04"), ("leave", "19:21")] {
            say(&mut j, word, t(4, at));
        }
        assert_eq!(spans(&j)[1..], [(t(4, "19:04"), t(4, "19:21"))]);
    }

    #[test]
    fn a_phone_that_loses_its_place_indoors_stays_in_one_visit() {
        let mut j = Journal::default();
        // Two automations (the place and the gym's Wi-Fi) say the same.
        say(&mut j, "arrive", t(0, "18:40"));
        assert_eq!(say(&mut j, "arrive", t(0, "18:44")), Meant::Same);
        say(&mut j, "leave", t(0, "19:10"));
        // It says "out" for a while: no reminder, the workout goes on.
        assert_eq!(state(&j, t(0, "19:20")), State::Done);
        assert_eq!(say(&mut j, "arrive", t(0, "19:38")), Meant::Arrived);
        say(&mut j, "leave", t(0, "20:05"));
        assert_eq!(say(&mut j, "leave", t(0, "20:08")), Meant::Same);
        assert_eq!(j.visits.len(), 1);
        assert_eq!((j.visits[0].from, j.visits[0].to), (t(0, "18:40"), Some(t(0, "20:05"))));
        // Another visit the same evening is another one.
        say(&mut j, "arrive", t(0, "21:30"));
        assert_eq!(j.visits.len(), 2);
    }

    #[test]
    fn a_false_return_doesnt_cost_the_workout() {
        let mut j = Journal::default();
        say(&mut j, "arrive", t(0, "18:00"));
        say(&mut j, "leave", t(0, "20:00"));
        // On the way home the phone says once more that it is there.
        assert_eq!(say(&mut j, "arrive", t(0, "20:10")), Meant::Arrived);
        let mut silent = j.clone();
        j.not_there(t(0, "20:12"));
        assert_eq!((j.visits[0].to, j.visits[0].end), (Some(t(0, "20:00")), By::Iphone));
        // Nobody says anything: it ends where it had ended.
        assert!(silent.settle(&cfg(), t(0, "21:01")));
        assert_eq!((silent.visits[0].to, silent.visits[0].end), (Some(t(0, "20:00")), By::Guess));
        // Pressed while the PC was off, it gets here after the departure, or after the app's own end.
        let mut j2 = Journal::default();
        for (word, at) in [("arrive", t(2, "18:05")), ("leave", t(2, "18:40")), ("arrive", t(3, "18:05"))] {
            say(&mut j2, word, at);
        }
        j2.settle(&cfg(), t(3, "22:00"));
        j2.not_there(t(2, "18:41"));
        assert_eq!(j2.visits.len(), 2);
        j2.not_there(t(2, "18:25"));
        j2.not_there(t(3, "18:25"));
        assert_eq!(spans(&j2), []);
        // Without a return all of it goes, but not a visit that began after the press.
        say(&mut j, "arrive", t(2, "18:00"));
        j.not_there(t(2, "17:58"));
        assert_eq!(state(&j, t(2, "18:01")), State::Gym);
        j.not_there(t(2, "18:01"));
        assert_eq!(j.visits.len(), 1);
        // Pressed at 18:00 after a button or a walk past, it gets here after the real arrival:
        // during the workout, or later.
        for by in [By::Hand, By::Iphone] {
            let mut j = Journal::default();
            j.arrive(&cfg(), t(0, "17:55"), by);
            assert_eq!(say(&mut j, "arrive", t(0, "18:20")), Meant::Same);
            let mut later = j.clone();
            j.not_there(t(0, "18:00"));
            for j in [&mut j, &mut later] {
                assert_eq!(say(j, "leave", t(0, "19:50")), Meant::Left);
            }
            later.not_there(t(0, "18:00"));
            // Both buttons may be late.
            let mut both = Journal::default();
            say(&mut both, "arrive", t(0, "18:20"));
            say(&mut both, "leave", t(0, "19:50"));
            both.arrive(&cfg(), t(0, "17:55"), by);
            both.not_there(t(0, "18:00"));
            for j in [j, later, both] {
                assert_eq!((spans(&j), j.visits[0].start), (vec![(t(0, "18:20"), t(0, "19:50"))], By::Iphone));
            }
        }
    }

    #[test]
    fn a_false_departure_doesnt_cost_the_workout() {
        // Lost its place 5 minutes after the door, and the real departure had no network.
        let mut j = Journal::default();
        for (word, at) in [("arrive", "18:40"), ("leave", "18:45"), ("arrive", "18:50")] {
            say(&mut j, word, t(0, at));
        }
        j.settle(&cfg(), t(0, "21:41"));
        assert_eq!(spans(&j), [(t(0, "18:40"), t(0, "20:10"))]);
        // Or the return had none.
        let mut j = Journal::default();
        for (word, at) in [("arrive", "18:40"), ("leave", "18:52"), ("leave", "20:05")] {
            say(&mut j, word, t(0, at));
        }
        assert_eq!(spans(&j), [(t(0, "18:35"), t(0, "20:05"))]);
    }

    #[test]
    fn buttons_and_words_mean_the_same_in_any_order() {
        // The PC was off since Monday morning. The words come in their order, and so do the
        // presses, but nobody knows which of the two are first.
        fn mixed(words: &[(&str, Ts)], presses: &[Ts], now: Ts) -> Vec<Vec<(Ts, Ts)>> {
            (0..1u32 << (words.len() + presses.len())).filter(|m| m.count_ones() as usize == presses.len()).map(|m| {
                let (mut j, mut w, mut p) = (Journal::default(), words.iter(), presses.iter());
                for i in 0..words.len() + presses.len() {
                    if m >> i & 1 == 1 {
                        j.arrive(&cfg(), *p.next().unwrap(), By::Hand);
                    } else {
                        let (word, at) = w.next().unwrap();
                        say_later(&mut j, word, *at, now);
                    }
                    j.settle(&cfg(), now);
                }
                spans(&j)
            }).collect()
        }
        let now = t(3, "9:00");
        // Monday only the button; Wednesday both.
        let wednesday = [("arrive", t(2, "18:41")), ("leave", t(2, "20:05"))];
        for got in mixed(&wednesday, &[t(0, "18:50"), t(2, "18:55")], now) {
            assert_eq!(got, [(t(0, "18:50"), t(0, "20:20")), (t(2, "18:41"), t(2, "20:05"))]);
        }
        // Monday the arrival got lost, so the button was pressed; Wednesday only the button.
        for got in mixed(&[("leave", t(0, "20:07"))], &[t(0, "18:52"), t(2, "18:45")], now) {
            assert_eq!(got, [(t(0, "18:52"), t(0, "20:07")), (t(2, "18:45"), t(2, "20:15"))]);
        }
        // A long workout after a lost arrival, one on a rest day, and one with the button pressed
        // only on the way out.
        let words = [("leave", t(0, "21:00")), ("leave", t(1, "19:25")), ("leave", t(2, "20:06"))];
        for got in mixed(&words, &[t(0, "18:37"), t(1, "18:37"), t(2, "19:58")], now) {
            assert_eq!(got, [(t(0, "18:37"), t(0, "21:00")), (t(1, "18:37"), t(1, "19:25")), (t(2, "19:58"), t(2, "20:06"))]);
        }
    }

    #[test]
    fn im_done_counts_when_the_phone_says_too_short() {
        let (c, d) = (cfg(), |j: &Journal| j.overview(&cfg(), TZ, t(0, "23:00")).done);
        let mut j = Journal::default();
        say(&mut j, "arrive", t(0, "18:40"));
        assert_eq!(j.leave(&c, TZ, t(0, "18:55"), By::Hand), Meant::Left);
        // The phone says once more that it is there, on the way home, and is gone at once.
        for (back, gone) in [("18:58", "18:59"), ("19:06", "19:08"), ("19:24", "19:26")] {
            let mut j = j.clone();
            say(&mut j, "arrive", t(0, back));
            assert_eq!(say(&mut j, "leave", t(0, gone)), Meant::Passed);
            assert_eq!(state(&j, t(0, "19:30")), State::Done);
            j.settle(&c, t(0, "23:00"));
            assert_eq!((spans(&j), d(&j)), (vec![(t(0, "18:40"), t(0, "18:55"))], 1));
        }
        // Or that was a mistake, and now begins the workout.
        say(&mut j, "arrive", t(0, "19:00"));
        assert_eq!(state(&j, t(0, "19:01")), State::Gym);
        say(&mut j, "leave", t(0, "20:15"));
        assert_eq!(spans(&j), [(t(0, "18:40"), t(0, "18:55")), (t(0, "19:00"), t(0, "20:15"))]);
        // Pressed at 19:12, it gets here after a return that was none.
        let mut j = Journal::default();
        for (word, at) in [("arrive", "18:40"), ("leave", "19:10"), ("arrive", "19:38")] {
            say(&mut j, word, t(0, at));
        }
        assert_eq!(j.leave(&c, TZ, t(0, "19:12"), By::Hand), Meant::Left);
        // Pressed for "I'm not there": the real visit later counts.
        let mut j = Journal::default();
        say(&mut j, "arrive", t(0, "18:05"));
        assert_eq!(j.leave(&c, TZ, t(0, "18:07"), By::Hand), Meant::Passed);
        say(&mut j, "arrive", t(0, "18:40"));
        say(&mut j, "leave", t(0, "20:05"));
        assert_eq!(spans(&j), [(t(0, "18:40"), t(0, "20:05"))]);
    }

    #[test]
    fn a_lost_leave_ends_by_itself_and_a_late_one_corrects_it() {
        let mut j = Journal::default();
        say(&mut j, "arrive", t(0, "18:40"));
        assert!(!j.settle(&cfg(), t(0, "21:40")));
        assert!(j.settle(&cfg(), t(0, "21:41")));
        assert_eq!((j.visits[0].to, j.visits[0].end), (Some(t(0, "20:10")), By::Guess));
        assert_eq!(say(&mut j, "leave", t(0, "22:15")), Meant::Left);
        assert_eq!((j.visits[0].to, j.visits[0].end), (Some(t(0, "22:15")), By::Iphone));
        // The next day's arrival doesn't go on from a visit without an end.
        say(&mut j, "arrive", t(2, "18:35"));
        say(&mut j, "arrive", t(4, "18:35"));
        assert_eq!(j.visits.iter().map(|v| v.to).collect::<Vec<_>>(), [Some(t(0, "22:15")), Some(t(2, "20:05")), None]);
    }

    #[test]
    fn a_lost_arrival_is_made_up_only_in_the_workouts_time() {
        let mut j = Journal::default();
        assert_eq!(say(&mut j, "leave", t(0, "20:10")), Meant::Left);
        assert_eq!((j.visits[0].from, j.visits[0].start), (t(0, "18:40"), By::Guess));
        // A rest day, a test in the morning, a minute after the start: nothing to make up.
        for at in [t(1, "20:10"), t(2, "9:00"), t(2, "18:35"), t(2, "23:59")] {
            assert_eq!(say(&mut Journal::default(), "leave", at), Meant::Alone);
        }
        // A test at noon changes nothing.
        let mut j = Journal::default();
        say(&mut j, "arrive", t(0, "12:00"));
        say(&mut j, "leave", t(0, "12:01"));
        assert_eq!(say(&mut j, "leave", t(0, "20:10")), Meant::Left);
        // It wasn't lost: somebody said "I'm not there" since.
        let mut j = Journal::default();
        say(&mut j, "Arrive", t(0, "18:40"));
        j.not_there(t(0, "18:41"));
        assert_eq!(say(&mut j, "leave", t(0, "20:10")), Meant::Alone);
        // A button never makes one up.
        assert_eq!(Journal::default().leave(&cfg(), TZ, t(0, "20:10"), By::Hand), Meant::Alone);
    }

    #[test]
    fn a_pc_that_was_off_puts_every_visit_on_its_day() {
        let mut j = Journal::default();
        let now = t(3, "9:00");
        for (word, at) in [("arrive", t(0, "18:42")), ("leave", t(0, "20:07")), ("arrive", t(2, "18:31")), ("leave", t(2, "20:00"))] {
            say_later(&mut j, word, at, now);
        }
        assert_eq!(j.visits.iter().map(|v| (v.from, v.to)).collect::<Vec<_>>(), [(t(0, "18:42"), Some(t(0, "20:07"))), (t(2, "18:31"), Some(t(2, "20:00")))]);
        let o = j.overview(&cfg(), TZ, now);
        assert_eq!((o.done, o.week), (2, [Mark::Done, Mark::None, Mark::Done, Mark::None, Mark::Planned, Mark::None, Mark::None]));
    }

    #[test]
    fn a_button_and_the_signal_after_it_are_one_visit() {
        let mut j = Journal::default();
        assert!(j.arrive(&cfg(), t(0, "18:50"), By::Hand));
        // The iPhone had said it at the door, the PC hears of it later.
        assert_eq!(say_later(&mut j, "arrive", t(0, "18:41"), t(0, "18:55")), Meant::Arrived);
        assert_eq!((j.visits[0].from, j.visits[0].start), (t(0, "18:41"), By::Iphone));
        assert_eq!(j.leave(&cfg(), TZ, t(0, "20:00"), By::Hand), Meant::Left);
        // On the way out, after the shower: nothing new, and a stray arrival doesn't open it again.
        assert_eq!(say(&mut j, "arrive", t(0, "20:07")), Meant::Same);
        assert_eq!(say(&mut j, "leave", t(0, "20:40")), Meant::Same);
        assert_eq!(j.visits.len(), 1);
        assert_eq!(j.visits[0].to, Some(t(0, "20:00")));
    }

    #[test]
    fn a_line_is_taken_once_and_a_wrong_one_does_nothing() {
        let mut j = Journal::default();
        let line = Line { id: "a".into(), text: " Arrive ".into(), at: t(0, "18:42") };
        assert_eq!(j.signal(&cfg(), TZ, &line, t(0, "18:43")), Some(Meant::Arrived));
        assert_eq!(j.signal(&cfg(), TZ, &line, t(0, "18:44")), None);
        assert_eq!(say(&mut j, "triggered", t(0, "18:45")), Meant::Opened);
        assert_eq!(say(&mut j, "arive", t(0, "18:46")), Meant::Unknown);
        assert_eq!(j.visits.len(), 1);
        // A clock ahead of the PC's.
        assert_eq!(say_later(&mut j, "leave", t(0, "20:10"), t(0, "20:05")), Meant::Left);
        assert_eq!(j.visits[0].to, Some(t(0, "20:05")));
        // Hours ahead: the PC's is wrong. The line is taken once it is right.
        let line = Line { id: "b".into(), text: "arrive".into(), at: t(0, "22:00") };
        assert_eq!(j.signal(&cfg(), TZ, &line, t(0, "20:06")), None);
        assert_eq!(j.signal(&cfg(), TZ, &line, t(10, "22:01")), None);
        assert_eq!(j.signal(&cfg(), TZ, &line, t(0, "22:01")), Some(Meant::Arrived));
        j.not_there(t(0, "22:02"));
        // The ids the service may still send are kept, and the last few for good.
        for i in 0..1100 {
            say(&mut j, "going", t(1, "0:00") + i * MIN);
        }
        assert_eq!(j.signals.len(), 1000);
        say(&mut j, "arrive", t(20, "18:40"));
        assert_eq!(j.signals.len(), 8);
    }

    #[test]
    fn the_services_answer_is_read_by_when_it_was_sent() {
        let body = concat!(
            r#"{"id":"o","time":1798559545,"event":"open","topic":"cm1"}"#, "\n",
            r#"{"id":"b","time":1798819172,"expires":1798862372,"event":"message","topic":"cm1","message":"leave","tags":["3d"]}"#, "\n",
            "not json\n",
            r#"{"id":"a","time":1798559000,"event":"message","topic":"cm1","message":"arrive"}"#, "\n",
            r#"{"id":"x","time":9223372036854775807,"event":"message","topic":"cm1","message":"arrive"}"#, "\n",
        );
        let got = lines(body);
        assert_eq!(got.iter().map(|l| (l.id.as_str(), l.text.as_str(), l.at)).collect::<Vec<_>>(), [("a", "arrive", 1798559000000), ("b", "leave", 1798559972000)]);
        assert_eq!(cfg().link(), "https://ntfy.sh/cmtest/send?in=3d&tags=3d&m=");
        assert_eq!(cfg().poll_url(), "https://ntfy.sh/cmtest/json?poll=1&since=all&sched=1");
    }

    #[test]
    fn weeks_in_a_row_count_days_not_visits() {
        let mut j = Journal::default();
        let c = Sport { goal: 2, ..cfg() };
        // Three weeks back: one day only. Then two weeks of two days. This week: two visits on one day.
        for (day, hm) in [(-21, "18:40"), (-14, "18:40"), (-12, "18:40"), (-7, "18:40"), (-3, "9:00"), (0, "10:00"), (0, "18:40")] {
            j.log("", 60, t(day, hm)).unwrap();
        }
        let o = j.overview(&c, TZ, t(2, "12:00"));
        assert_eq!((o.done, o.streak, o.today), (1, 2, 2));
        assert_eq!(o.next, NaiveDate::from_ymd_opt(2026, 10, 2).unwrap());
        j.log("Бег", 40, t(2, "11:00")).unwrap();
        let o = j.overview(&c, TZ, t(2, "12:00"));
        assert_eq!((o.state, o.done, o.streak), (State::Done, 2, 3));
        assert_eq!(o.visit.unwrap().name, "Бег");
    }

    #[test]
    fn a_month_is_judged_by_its_weeks() {
        let (mut j, day) = (Journal::default(), |d: &str| clock::date_minute(d.parse().unwrap(), TZ, 18 * 60));
        assert_eq!(j.months(3, TZ, day("2027-01-06"), 3), []);
        // From a Wednesday on: 1, 3, 2, 0, 3 and in the week that goes on 1.
        for d in ["2026-12-02", "2026-12-07", "2026-12-09", "2026-12-11", "2026-12-14", "2026-12-16", "2026-12-28", "2026-12-30", "2027-01-01", "2027-01-04"] {
            j.log("", 60, day(d)).unwrap();
        }
        let month = |first: &str, weeks: &[u32], going, met, of| Month { first: first.parse().unwrap(), weeks: weeks.into(), going, met, of };
        let december = month("2026-12-01", &[1, 3, 2, 0, 3], false, 2, 4);
        assert_eq!(j.months(3, TZ, day("2027-01-06"), 3), [december.clone(), month("2027-01-01", &[1], true, 0, 0)]);
        assert_eq!(j.months(1, TZ, day("2027-01-06"), 1), [month("2027-01-01", &[1], true, 1, 1)]);
        // New Year's Day is in December's last week.
        assert_eq!(j.months(3, TZ, day("2027-01-02"), 3), [Month { going: true, ..december }]);
    }

    #[test]
    fn a_visit_is_corrected_rated_and_removed() {
        let mut j = Journal::default();
        say(&mut j, "leave", t(0, "20:10"));
        let (from, now) = (t(0, "18:40"), t(0, "21:00"));
        j.rate(from, 7).unwrap();
        assert!(j.correct(from, t(0, "20:00"), t(0, "18:00"), now).is_err());
        assert!(j.correct(from, t(0, "20:30"), t(0, "21:30"), now).is_err());
        j.correct(from, t(0, "18:20"), t(0, "20:10"), now).unwrap();
        let v = &j.visits[0];
        assert_eq!((v.from, v.start, v.end, v.effort), (t(0, "18:20"), By::Hand, By::Hand, Some(7)));
        assert!(j.rate(from, 7).is_err());
        // As short as one typed in may be, and it stays.
        j.correct(t(0, "18:20"), t(0, "18:20"), t(0, "18:26"), now).unwrap();
        assert!(!j.settle(&cfg(), now));
        assert!(j.log("", 4, now).is_err());
        // Two that began in the same minute stay two.
        j.log("", 60, t(0, "19:20")).unwrap();
        j.remove(t(0, "18:20"));
        assert_eq!(j.visits.len(), 1);
    }

    #[test]
    fn a_reminder_says_how_long_is_left() {
        for (hm, text) in [("18:00", "Через 30 мин. Пора собираться."), ("18:30", "Пора выходить"), ("20:30", "Пора выходить"), ("20:40", "Опоздание 10 мин. Ещё идёте?")] {
            let said = reminder(&Sport::default(), t(0, "18:30"), t(0, "20:30"), t(0, hm) + 3 * SEC);
            assert_eq!(said, ("Спортзал · 18:30–20:30".into(), text.into()));
        }
    }
}
