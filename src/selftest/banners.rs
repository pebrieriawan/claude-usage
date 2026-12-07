//! Every banner, in both lengths (`--selftest
//! look`, steps 63 and 64).

use super::look::{calm, cut, give, pass, rgb, rush, save, session_reset, settle, use_claude, week_reset, Picture, DAY};
use super::*;
use crate::{prefs, Metrics};

thread_local! {
    /// Pictures of the banners, for one tall picture.
    static BANNERS: RefCell<Vec<Picture>> = const { RefCell::new(Vec::new()) };
}

fn compact() -> bool {
    ui().global::<Metrics>().get_compact()
}

/// The banner's picture at 100 %: 36 px high, above the footer. The window
/// had a banner when this step began, so it is high enough.
fn keep() {
    // One line, never cut short (±264 px of room in Standard).
    let (need, room) = (ui().get_alert_need(), ui().get_alert_room());
    note(format!("\"{}\": {need:.0} of {room:.0} px", alert().1));
    check(need <= room, format!("\"{}\" does not fit one line: {need:.0} px, room {room:.0}", alert().1));
    let Some(p) = rgb(ui().window()) else { return };
    let (pad, footer) = if compact() { (14, 53) } else { (20, 65) };
    let bottom = ui().get_content_height().round() as u32 - footer;
    check(bottom <= p.1, "the window is too short for the banner");
    let b = cut(&p, (pad, bottom.min(p.1) - 36), (p.0 - 2 * pad, 36));
    BANNERS.with(|all| all.borrow_mut().push(b));
}

pub fn save_all(file: &str) {
    let all = BANNERS.with(|b| std::mem::take(&mut *b.borrow_mut()));
    let Some(w) = all.first().map(|p| p.0) else { return };
    let mut out = Vec::new();
    for p in &all {
        out.extend_from_slice(&p.2);
        out.extend(std::iter::repeat_n(0xFFu8, (w * 3 * 6) as usize));
    }
    save(file, w, out.len() as u32 / (w * 3), &out);
}

/// The lines with playful messages, then the plain one.
type Lines = (&'static [&'static str], &'static str);

/// The banner with each playful line, then with Playful messages off.
/// `standard` or, in Compact, `short`. `make`: brings it about; the banner
/// must not be showing before.
fn banner(level: i32, standard: Lines, short: Lines, make: impl Fn()) {
    let (fun, plain) = if compact() { short } else { standard };
    let lines = if fun.is_empty() { vec![plain] } else { fun.to_vec() };
    for (i, want) in lines.iter().enumerate() {
        settle();
        check(alert().0 == 0, format!("{plain}: \"{}\" shows before", alert().1));
        app::VARIANT.with(|v| v.set(Some(i)));
        make();
        check(alert() == (level, want.to_string()), format!("{:?} instead of \"{want}\"", alert()));
        // It keeps its line until it goes.
        app::VARIANT.with(|v| v.set(Some(i + 1)));
        app::with_app(app::App::wake);
        check(alert().1 == *want, format!("\"{want}\" turned into \"{}\"", alert().1));
        keep();
    }
    playful(false);
    check(alert() == (level, plain.to_string()), format!("off: {:?} instead of \"{plain}\"", alert()));
    if !fun.is_empty() {
        keep();
    }
    playful(true);
    note(format!("{} playful + \"{plain}\"", fun.len()));
}

/// "Playful messages", as the menu does it.
fn playful(on: bool) {
    if ui().get_playful() != on {
        ui().invoke_menu_action(crate::MenuAction::TogglePlayful);
    }
    check(saved().playful == on, "Playful messages not saved");
}

/// All of them, with the lines of the size that is on.
pub fn run() {
    // Without the nights of an earlier run: they are in the future.
    if let Some(d) = crate::demo::parse("main") {
        app::with_app(|a| a.set_store(d.store));
    }
    banner(
        2,
        (&[], "Session limit reached, resets in 42m"),
        (&[], "Session limit hit, resets in 42m"),
        || give(100.0, 42, 45.0, 3 * DAY),
    );
    banner(
        2,
        (&[], "Weekly limit almost reached, 2% left"),
        (&[], "Weekly limit almost hit, 2% left"),
        || give(10.0, 4, 98.0, 3 * DAY),
    );
    banner(
        2,
        (&[], "Session & weekly limits almost reached"),
        (&[], "Both limits almost reached"),
        || give(92.0, 4, 98.0, 3 * DAY),
    );
    let offset = app::CLOCK_OFFSET.with(|o| o.get());
    banner(
        1,
        (
            &[
                "Coffee kicked in, session ends in ~25m",
                "Prompts are flying, ~25m left at this pace",
                "Speedrun mode, session ends in ~25m",
                "Easy, cowboy, session ends in ~25m",
            ],
            "At this pace the session runs out in ~25m",
        ),
        (
            &[
                "Coffee kicked in, ~25m left",
                "Prompts are flying, ~25m left",
                "Speedrun mode, ~25m left",
                "Easy, cowboy, ~25m left",
            ],
            "Session runs out in ~25m",
        ),
        rush,
    );
    settle();
    app::CLOCK_OFFSET.with(|o| o.set(offset));
    banner(
        1,
        (
            &[
                "40% left, 5 days to go, pace yourself",
                "Big week already? 40% left, 5 days to go",
                "It's a marathon, 40% left for 5 more days",
                "Weekly budget on fast-forward, 40% left",
            ],
            "40% of weekly limit left with 5 days to go",
        ),
        (
            &[
                "40% for 5 days, pace yourself",
                "Big week? 40% left, 5 days to go",
                "It's a marathon, 40% for 5 days",
                "Week on fast-forward, 40% left",
            ],
            "40% weekly left, 5 days to go",
        ),
        || give(10.0, 4, 60.0, 5 * DAY + 60),
    );
    banner(
        1,
        (
            &[
                "The limit is in sight, 18% of the week left",
                "Prompt wisely, 18% of the week left",
                "Pick your battles, 18% of the week left",
            ],
            "Weekly usage is getting high, 18% left",
        ),
        (
            &[
                "Weekly limit in sight, 18% left",
                "Prompt wisely, 18% of week left",
                "Pick your battles, 18% left",
            ],
            "Weekly usage high, 18% left",
        ),
        || give(10.0, 4, 82.0, DAY),
    );
    banner(
        1,
        (
            &[
                "Both limits in sight, pick your battles",
                "Both limits low, time to prompt wisely",
                "Session and week both running low",
            ],
            "Session & weekly usage are getting high",
        ),
        (
            &["Both limits in sight", "Both limits low, prompt wisely", "Session and week running low"],
            "Session & weekly usage high",
        ),
        || give(80.0, 4, 82.0, DAY),
    );
    resets();
    late_night();
    set_clock(0, (14, 0, 0));
    banner(
        4,
        (
            &[
                "Side project time? 70% left, resets in 9h",
                "Use it or lose it, 70% left for 9 more hours",
                "70% still on the table, resets in 9h",
            ],
            "Week resets in 9h with 70% left",
        ),
        (
            &[
                "Side project? 70% left for 9h",
                "Use it or lose it, 70% for 9h",
                "70% on the table, resets in 9h",
            ],
            "Resets in 9h with 70% left",
        ),
        || give(10.0, 4, 30.0, 9 * 60 + 30),
    );
    // Not connected goes before everything, as before.
    give(100.0, 42, 45.0, 3 * DAY);
    app::with_app(|a| a.set_connected(false));
    check(alert() == (4, "Limits not connected".into()), format!("{:?}", alert()));
    app::with_app(|a| a.set_connected(true));
    app::CLOCK_OFFSET.with(|o| o.set(chrono::Duration::zero()));
    settle();
    tip();
}

fn resets() {
    let gone = || {
        pass(9);
        check(alert().0 != 3, "green line stays");
    };
    banner(
        3,
        (
            &[
                "Session reset, the bugs won't fix themselves",
                "Fresh session, go build something",
                "Fresh session, full tank",
            ],
            "Session limit has reset",
        ),
        (
            &[
                "Reset, bugs won't fix themselves",
                "Fresh session, go build something",
                "Fresh session, full tank",
            ],
            "Session limit has reset",
        ),
        session_reset,
    );
    gone();
    const WEEK: Lines = (
        &["New week, same bugs, full tank", "New week, clean slate", "Weekly limit reset, full tank"],
        "Weekly limit has reset",
    );
    banner(3, WEEK, WEEK, week_reset);
    gone();
    banner(
        3,
        (
            &[
                "Full reset, the backlog is all yours",
                "Everything reset, full tank again",
                "Fresh session and a brand-new week",
            ],
            "Session & weekly limits have reset",
        ),
        (
            &["Full reset, backlog is all yours", "Everything reset, full tank", "Fresh session, brand-new week"],
            "Both limits have reset",
        ),
        || {
            give(10.0, 1, 45.0, 1);
            pass(41);
        },
    );
    gone();
}

/// Once a night, for a minute; not without playful messages.
fn late_night() {
    let lines = if compact() {
        ["2 AM, the bugs can wait", "2 AM commits rarely age well", "Night owl mode at 2 AM"]
    } else {
        [
            "It's 2 AM, the bugs can wait till morning",
            "2 AM commits rarely age well",
            "Night owl mode, still going at 2 AM",
        ]
    };
    prefs::update(|s| s.late_night = None);
    for (i, want) in lines.iter().enumerate() {
        set_clock(i as i64, (2, 0, 0));
        settle();
        app::VARIANT.with(|v| v.set(Some(i)));
        playful(false);
        use_claude();
        check(alert().0 == 0, format!("off: {:?} at night", alert()));
        playful(true);
        check(alert() == (4, want.to_string()), format!("{:?} instead of \"{want}\"", alert()));
        keep();
        pass(59);
        check(alert().0 == 4, "gone before a minute");
        pass(2);
        check(alert().0 == 0, format!("{:?} after a minute", alert()));
        pass(600);
        settle();
        use_claude();
        check(alert().0 == 0, "twice in one night");
    }
    if let Some(d) = crate::demo::parse("main") {
        app::with_app(|a| a.set_store(d.store));
    }
}

/// The tip shows until the first collapse.
fn tip() {
    prefs::update(|s| s.pill = None);
    let (fun, plain) = if compact() {
        (
            [
                "Double-click empty space to shrink",
                "Need room? Double-click to shrink",
                "Psst, double-click to collapse",
            ],
            "Tip: double-click to collapse",
        )
    } else {
        (
            [
                "Tip: double-click empty space to shrink me",
                "Need room? Double-click empty space",
                "Psst, double-click empty space to collapse",
            ],
            "Tip: double-click empty space to collapse",
        )
    };
    for (i, want) in fun.iter().enumerate() {
        // Away and back, for another line.
        give(100.0, 42, 45.0, 3 * DAY);
        app::VARIANT.with(|v| v.set(Some(i)));
        calm();
        check(alert() == (4, want.to_string()), format!("{:?}", alert()));
        keep();
    }
    playful(false);
    check(alert().1 == plain, format!("{:?}", alert()));
    keep();
    playful(true);
    prefs::update(|s| s.pill = Some(settings::Position { x: 100, y: 100 }));
    app::with_app(app::App::wake);
}
