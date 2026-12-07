//! `--selftest tank` (steps 68-72): the water rises when the panel opens, the
//! waves stand still again, move while the pointer is over their card, and
//! cost nothing when they don't.

use super::look::{calm, cut, give, rgb, save, DAY};
use super::*;
use crate::{wave, Waves};

/// Middles of the two cards in Standard.
const SESSION: (f32, f32) = (100.0, 200.0);
const WEEK: (f32, f32) = (280.0, 200.0);
/// How long the pointer stays over a card.
const HOVER_SECS: u64 = 60;

fn waves() -> Vec<crate::Wave> {
    ui().global::<Waves>().get_cards().iter().collect()
}

/// Which cards' waves moved since `before`.
fn moved(before: &[crate::Wave]) -> Vec<bool> {
    waves().iter().zip(before).map(|(a, b)| a != b).collect()
}

/// Cards at many levels, as tank-states.png, light above dark.
fn states() {
    let mut all: Vec<u8> = Vec::new();
    for dark in [false, true] {
        crate::set_dark(&ui(), dark);
        let mut rows = vec![Vec::new(); 140];
        for pct in [0, 10, 30, 50, 75, 90, 100] {
            give(pct as f32, 4, 45.0, 3 * DAY);
            ui().invoke_finish_charts();
            let Some(p) = rgb(ui().window()) else { return };
            let scale = ui().window().scale_factor();
            let px = |v: f32| (v * scale).round() as u32;
            let card = cut(&p, (px(20.0), px(120.0)), (px(164.0), px(140.0)));
            rows.resize(card.1 as usize, Vec::new());
            for (y, row) in rows.iter_mut().enumerate() {
                let i = y * card.0 as usize * 3;
                row.extend_from_slice(&card.2[i..i + card.0 as usize * 3]);
            }
        }
        all.extend(rows.concat());
        if dark {
            let w = rows[0].len() as u32 / 3;
            save("68-tank-states.png", w, all.len() as u32 / 3 / w, &all);
        }
    }
    crate::set_dark(&ui(), false);
    calm();
}

/// The pill in the states of pill-states.png, light above dark, and the
/// widest one.
fn pills() {
    let p = pill_window();
    let (mut all, mut size) = (Vec::new(), (0, 0));
    let cases = [(10, 45, 0), (32, 82, 1), (10, 98, 2), (100, 100, 2), (0, 0, -1)];
    for dark in [false, true] {
        p.global::<Theme>().set_dark(dark);
        p.global::<Clock>().set_theme(dark as i32 as f32);
        for (s, w, level) in cases {
            let data = |pct: i32| crate::LimitData {
                pct,
                level: if pct >= 90 { 2 } else if pct >= 75 { 1 } else { 0 },
                off: level < 0,
                ..Default::default()
            };
            p.set_session(data(s));
            p.set_week(data(w));
            p.global::<Clock>().set_chart(1.0);
            let Some(one) = rgb(p.window()) else { return };
            let scale = p.window().scale_factor();
            note(format!("pill {s}% {w}%: {:.0} px wide", p.get_pill_width()));
            let room = p.get_window_width() - p.get_margin_right() - p.get_pill_width();
            check(room >= 8.0, format!("{room} px left of the pill at {scale}"));
            size = (one.0, size.1 + one.1);
            all.extend(one.2);
        }
    }
    save("71-pill-states.png", size.0, size.1, &all);
    let dark = ui().global::<Theme>().get_dark();
    p.global::<Theme>().set_dark(dark);
    p.global::<Clock>().set_theme(dark as i32 as f32);
}

pub fn run() {
    let before: Rc<RefCell<Vec<crate::Wave>>> = Rc::default();
    let (b1, b2, b3, b4) = (before.clone(), before.clone(), before.clone(), before.clone());
    let cpu = Rc::new(Cell::new((0.0, Instant::now())));
    let (c1, c2) = (cpu.clone(), cpu);

    let s = Script::new()
        .then(1500, || {
            begin(68, "The water rises, then stands still");
            give(10.0, 4, 60.0, 3 * DAY);
            ui().invoke_replay();
            check(near(ui().global::<Clock>().get_chart(), 0.0), "does not start empty");
        })
        .then(150, || snap("68-rise-150ms", ui().window()))
        .then(250, || snap("68-rise-400ms", ui().window()))
        .then(1000, || {
            check(near(ui().global::<Clock>().get_chart(), 1.0), "not up after 0.9 s");
            check(wave::running(), "no waves after the panel opened");
        })
        .then(11_500, || {
            check(!wave::running() && !motion::running(), "still moving after 12.9 s");
            snap("68-still", ui().window());
            states();
        })
        .then(13_000, || begin(69, "No CPU while the water is still"));
    let s = idle_cpu(s, "tank view");
    s.then(100, || {
        begin(70, "The waves move while the pointer is over the card");
        hover(ui().window(), SESSION);
        check(wave::running(), "no waves");
    })
    .then(500, move || {
        *b1.borrow_mut() = waves();
        c1.set((cpu_ms(), Instant::now()));
    })
    .then(HOVER_SECS * 1000, move || {
        let m = moved(&b2.borrow());
        check(wave::running() && m == [true, false], format!("not only this card: moved {m:?}, running {}", wave::running()));
        let (from, at) = c2.get();
        let (used, secs) = (cpu_ms() - from, at.elapsed().as_secs_f64());
        note(format!("pointer over a card for {secs:.0} s: {used:.0} ms CPU, {:.2}% of one core", used / secs / 10.0));
        leave(ui().window());
    })
    .then(100, || {
        check(!wave::running(), "still moving without the pointer");
        begin(71, "A new number moves its own card; hidden cards don't move");
        give(10.0, 4, 61.0, 3 * DAY);
    })
    .then(100, move || *b3.borrow_mut() = waves())
    .then(500, move || {
        check(moved(&b4.borrow()) == [false, true], format!("{:?}", moved(&b4.borrow())));
        hover(ui().window(), WEEK);
    })
    .then(100, || ui().set_tab(Tab::Stats))
    .then(300, || {
        check(!wave::running(), "moves behind Stats");
        leave(ui().window());
        ui().set_tab(Tab::Usage);
    })
    .then(300, || {
        check(wave::running(), "no waves after Stats");
        hover(ui().window(), WEEK);
        pill::collapse(&ui());
    })
    .then(1000, || {
        check(!wave::running(), "moves behind the pill");
        pills();
        pill::update(&ui());
        click(pill_window().window(), PILL);
    })
    .then(1500, || {
        check(wave::running(), "no waves after expanding");
        leave(ui().window());
        begin(72, "Reduce motion");
        motion::record::set_reduce(Some(true));
        ui().invoke_replay();
    })
    .then(100, || {
        check(near(ui().global::<Clock>().get_chart(), 1.0), "water rises");
        check(!wave::running(), "waves");
        hover(ui().window(), SESSION);
    })
    .then(100, || {
        check(!wave::running(), "waves under the pointer");
        leave(ui().window());
        motion::record::set_reduce(None);
        check_real_untouched();
    })
    .then(200, finish)
    .play();
}
