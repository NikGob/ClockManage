//! The picture in the dial between timers, as the web UI shows it: its doodle (the same as the
//! cards', `widgets::doodle`) in the timer card's colours, with the moving parts of the moment
//! (the web's `.art.ringing`, `.steaming`, `.writing`, `.resting`). It draws itself on, boils,
//! then floats; a press pokes it.

use egui::{Id, Rect, Sense, Ui};

use crate::widgets::doodle::{Doodle, Ink, Moves};

#[derive(Clone, Copy, PartialEq, Eq, Debug, Hash)]
pub enum Art {
    /// The break is over: an alarm clock rings.
    Await,
    Lunch,
    /// The day is done: a finish flag (false) or a trophy (true).
    Day(bool),
    /// Before the day starts: a planner, a pencil and tea.
    Idle,
    /// A day off: a hammock under the sun.
    Rest,
    /// Sport: a dumbbell.
    Gym,
}

impl Art {
    /// The web's doodle kind, and which of its pictures.
    fn kind(self) -> (&'static str, u64) {
        match self {
            Art::Await => ("await", 0),
            Art::Lunch => ("lunch", 0),
            Art::Day(trophy) => ("day", u64::from(trophy)),
            Art::Idle => ("idle", 0),
            Art::Rest => ("rest", 0),
            Art::Gym => ("gym", 0),
        }
    }

    fn moves(self) -> Moves {
        match self {
            Art::Await => Moves::RINGING,
            Art::Lunch => Moves::STEAMING,
            Art::Idle => Moves::WRITING,
            Art::Rest => Moves::RESTING,
            Art::Day(_) | Art::Gym => Moves::NONE,
        }
    }
}

/// Draws `art` in the dial's box `rect`, in the card's colours `ink`.
pub fn show(ui: &mut Ui, rect: Rect, art: Art, ink: Ink) {
    let ctx = ui.ctx().clone();
    let id = Id::new("cm-today-art");
    let now = ctx.input(|i| i.time);
    let (_, mut doodle) = ctx.data(|d| d.get_temp::<(Art, Doodle)>(id)).filter(|(a, _)| *a == art).unwrap_or_else(|| {
        let (kind, pick) = art.kind();
        // The web's `play(art)`: drawn on, then it boils 900 ms more.
        (art, Doodle::new(kind, pick, now, 900.0, true).moves(art.moves()))
    });
    doodle.set_ink(ink);
    // 92 % of the dial, as the web's `.dial .art`.
    let r = Rect::from_center_size(rect.center(), rect.size() * 0.92);
    let resp = ui.interact(r, id.with("poke"), Sense::click());
    doodle.paint(ui, r, 1.0, &resp);
    let label = doodle.label();
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Image, true, &label));
    ctx.data_mut(|d| d.insert_temp(id, (art, doodle)));
}
