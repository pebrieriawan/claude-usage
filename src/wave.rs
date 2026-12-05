//! The waves of the tank view (ui/tank.slint). They move for 10 s after the
//! panel opened or a number changed, and as long as the pointer is over a
//! card; else there is no timer and no redraw. Not at all under reduce
//! motion.

use crate::{motion, AppWindow, Tab, Wave, Waves};
use slint::{ComponentHandle, Model, ModelRc, VecModel};
use std::cell::RefCell;
use std::rc::Rc;
use std::time::{Duration, Instant};

/// Slow waves: half the frames of the other animations are enough.
const FRAME: Duration = Duration::from_millis(33);
/// One period (half a card) of the front and the back layer. The design moves
/// both by two periods in 3.2 s and 5 s.
const FRONT_MS: f32 = 1600.0;
const BACK_MS: f32 = 2500.0;
/// Three and two rounds of the design.
const FRONT_RUN: f32 = 9600.0;
const BACK_RUN: f32 = 10_000.0;

/// One layer of one card.
#[derive(Clone, Copy, Default)]
struct Layer {
    /// Periods moved, 0–1.
    at: f32,
    /// Milliseconds still to move.
    left: f32,
}

impl Layer {
    /// Moves for `ms` and on to the end of a period: there the two layers
    /// stand as in the design.
    fn stir(&mut self, ms: f32, period: f32) {
        self.left = ms + (1.0 - self.at).fract() * period;
    }

    /// Moves on by `ms`; false: it stands still.
    fn step(&mut self, ms: f32, period: f32, hovered: bool) -> bool {
        let go = if hovered { ms } else { ms.min(self.left) };
        self.left = (self.left - ms).max(0.0);
        self.at = (self.at + go / period).fract();
        hovered || self.left > 0.0
    }
}

#[derive(Clone, Copy, Default)]
struct Card {
    front: Layer,
    back: Layer,
    hovered: bool,
}

struct Water {
    cards: [Card; 2],
    model: Rc<VecModel<Wave>>,
    last: Instant,
    timer: slint::Timer,
    ui: slint::Weak<AppWindow>,
}

thread_local! {
    static WATER: RefCell<Option<Water>> = const { RefCell::new(None) };
}

pub fn wire(ui: &AppWindow) {
    let model = Rc::new(VecModel::from(vec![Wave::default(); 2]));
    let g = ui.global::<Waves>();
    g.set_cards(ModelRc::from(model.clone()));
    WATER.with(|w| {
        *w.borrow_mut() = Some(Water {
            cards: Default::default(),
            model,
            last: Instant::now(),
            timer: slint::Timer::default(),
            ui: ui.as_weak(),
        })
    });
    g.on_stir(|card| {
        start(|cards| {
            for (i, c) in cards.iter_mut().enumerate() {
                if card < 0 || card as usize == i {
                    c.front.stir(FRONT_RUN, FRONT_MS);
                    c.back.stir(BACK_RUN, BACK_MS);
                }
            }
        })
    });
    g.on_hover(|card, on| start(|cards| cards[card as usize].hovered = on));
}

/// Changes what moves, and moves it.
fn start(change: impl FnOnce(&mut [Card; 2])) {
    if motion::reduce() {
        return stop();
    }
    WATER.with(|w| {
        let mut w = w.borrow_mut();
        let Some(w) = w.as_mut() else { return };
        change(&mut w.cards);
        if !w.timer.running() {
            w.last = Instant::now();
            w.timer.start(slint::TimerMode::Repeated, FRAME, || {
                // The other animations' frames move the waves too (`step`).
                if !motion::running() {
                    step();
                }
            });
        }
    });
}

fn stop() {
    WATER.with(|w| {
        if let Some(w) = w.borrow_mut().as_mut() {
            w.timer.stop();
            for c in &mut w.cards {
                c.hovered = false;
                c.front.left = 0.0;
                c.back.left = 0.0;
            }
        }
    });
}

/// Whether the waves move.
#[cfg(feature = "selftest")]
pub fn running() -> bool {
    WATER.with(|w| w.borrow().as_ref().is_some_and(|w| w.timer.running()))
}

/// The next frame of the waves, if they move.
pub fn step() {
    let Some(ui) = WATER.with(|w| {
        let w = w.borrow();
        w.as_ref().filter(|w| w.timer.running()).and_then(|w| w.ui.upgrade())
    }) else {
        return;
    };
    // A card that is gone never hears that the pointer left.
    let shown = ui.window().is_visible()
        && !ui.get_folding()
        && !ui.get_setup()
        && !ui.get_bar_view()
        && ui.get_tab() == Tab::Usage;
    if !shown {
        return stop();
    }
    let (model, waves) = WATER.with(|w| {
        let mut w = w.borrow_mut();
        let w = w.as_mut().expect("checked above");
        let ms = w.last.elapsed().as_secs_f32() * 1000.0;
        w.last = Instant::now();
        let mut busy = false;
        let waves = w.cards.each_mut().map(|c| {
            busy |= c.front.step(ms, FRONT_MS, c.hovered);
            busy |= c.back.step(ms, BACK_MS, c.hovered);
            Wave { front: c.front.at, back: c.back.at }
        });
        if !busy {
            w.timer.stop();
        }
        (w.model.clone(), waves)
    });
    // Only what moved is drawn again.
    for (i, wave) in waves.into_iter().enumerate() {
        if model.row_data(i).as_ref() != Some(&wave) {
            model.set_row_data(i, wave);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ends_where_it_began() {
        let mut l = Layer { at: 0.0, left: FRONT_RUN };
        let mut steps = 0;
        while l.step(33.0, FRONT_MS, false) {
            steps += 1;
        }
        // 9.6 s: six whole periods.
        assert_eq!(steps, 290);
        assert!(l.at < 0.001 || l.at > 0.999, "{}", l.at);
        assert!(!l.step(33.0, FRONT_MS, false));
        let at = l.at;
        // Goes on while the pointer is there, however long.
        assert!(l.step(400.0, FRONT_MS, true));
        assert!((l.at - (at + 0.25).fract()).abs() < 0.001);
        // Stirred on the way: still ends on a whole period.
        l.stir(FRONT_RUN, FRONT_MS);
        while l.step(33.0, FRONT_MS, false) {}
        assert!(l.at < 0.001 || l.at > 0.999, "{}", l.at);
    }
}
