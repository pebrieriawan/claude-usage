//! `--demo <scenario>[,bar][,dark][,stats][,hidden][,menu][,pill][,setup][,off]`: the window with made-up data matching
//! the design pictures, to compare the two side by side.
//! Reads and writes no files.
//!
//! Scenarios: `main` (weekly 98 %), `normal` (no warning), `near` (weekly
//! 82 %), `session` (session 92 %), `both` (both near the limit), `many`
//! (7 models, top 3 shown), `one` and `two` (that many models), `focus` (7 models, Sonnet 5 focused),
//! `long` (the main data and older days back to 450 days ago),
//! `waiting` (no limit data yet). `stats` opens on the Stats tab, `hidden`
//! hides Models, `menu` opens the ⋮ menu, `pill` starts collapsed, `setup`
//! opens on the Connect screen (its Connect writes nothing), `off` shows the
//! limits as not connected.

use chrono::{Duration, Local, TimeZone};
use claude_usage::collector::jsonl::{Usage, UsageEvent};
use claude_usage::collector::limits::{Limits, Window};
use claude_usage::store::UsageStore;

pub struct Demo {
    pub store: UsageStore,
    pub limits: Option<Limits>,
    /// Model to focus, as an index into the top 3.
    pub focus: Option<usize>,
    pub bar_view: bool,
    pub dark: bool,
    /// Open on the Stats tab.
    pub stats: bool,
    /// Models hidden.
    pub models_hidden: bool,
    /// ⋮ menu open.
    pub menu: bool,
    /// Start collapsed to the pill.
    pub collapsed: bool,
    /// Open on the Connect screen.
    pub setup: bool,
    /// Limits not connected.
    pub off: bool,
}

/// Tokens per day in millions, 63 days (Oct 1 – Dec 2 in the design).
const OPUS_DAILY: [f64; 63] = [
    60., 60., 110., 110., 110., 221., 221., 221., 331., 331., 884., 884., 440., 552., 552., 440.,
    440., 440., 440., 221., 221., 0., 110., 110., 110., 110., 331., 331., 110., 221., 221., 110.,
    221., 221., 110., 221., 221., 110., 221., 221., 110., 110., 110., 110., 442., 442., 0., 221.,
    221., 552., 552., 552., 0., 331., 331., 331., 0., 0., 221., 110., 0., 0., 0.,
];

/// The design's stable pseudo-random noise, 0–1.
fn noise(i: usize, j: usize) -> f64 {
    let x = (i as f64 * 12.9898 + j as f64 * 78.233).sin() * 43758.5453;
    x - x.floor()
}

fn scaled(f: f64, j: usize, gaps: bool) -> Vec<f64> {
    OPUS_DAILY
        .iter()
        .enumerate()
        .map(|(i, v)| {
            if gaps && noise(i, j) < 0.45 {
                0.0
            } else {
                v * f * (0.55 + 0.9 * noise(i, j + 3))
            }
        })
        .collect()
}

fn sparse(points: &[(usize, f64)]) -> Vec<f64> {
    let mut v = vec![0.0; OPUS_DAILY.len()];
    for &(i, m) in points {
        v[i] = m;
    }
    v
}

pub fn parse(arg: &str) -> Option<Demo> {
    let mut parts = arg.split(',').map(str::trim);
    let scenario = parts.next()?;
    let (mut bar_view, mut dark, mut stats) = (false, false, false);
    let (mut models_hidden, mut menu, mut collapsed) = (false, false, false);
    let (mut setup, mut off) = (false, false);
    for p in parts {
        match p {
            "bar" => bar_view = true,
            "dark" => dark = true,
            "stats" => stats = true,
            "hidden" => models_hidden = true,
            "menu" => menu = true,
            "setup" => setup = true,
            "off" => off = true,
            "pill" => collapsed = true,
            _ => return None,
        }
    }
    let (session, week, many, focus) = match scenario {
        "main" => (10.0, 98.0, false, None),
        "normal" => (10.0, 45.0, false, None),
        "near" => (10.0, 82.0, false, None),
        "session" => (92.0, 40.0, false, None),
        "both" => (92.0, 98.0, false, None),
        "many" => (10.0, 45.0, true, None),
        "focus" => (10.0, 45.0, true, Some(1)),
        "one" | "two" => (10.0, 45.0, false, None),
        "long" => (10.0, 98.0, false, None),
        "waiting" => (0.0, 0.0, false, None),
        _ => return None,
    };

    let mut models: Vec<(&str, Vec<f64>)> = if many {
        vec![
            ("claude-opus-5-5", scaled(1.0, 1, false)),
            ("claude-sonnet-5", scaled(0.31, 2, false)),
            ("claude-opus-5", scaled(0.16, 3, true)),
            ("claude-haiku-5-5", scaled(0.12, 4, false)),
            ("claude-fable-5-2", scaled(0.07, 5, true)),
            ("claude-sonnet-4-5", scaled(0.05, 6, true)),
            ("claude-opus-4-5", scaled(0.02, 7, true)),
        ]
    } else {
        vec![
            ("claude-opus-5-5", OPUS_DAILY.to_vec()),
            (
                "claude-fable-5-2",
                sparse(&[(11, 0.62), (29, 0.31), (48, 0.22)]),
            ),
            (
                "claude-sonnet-5",
                sparse(&[(4, 0.28), (32, 0.25), (55, 0.23)]),
            ),
        ]
    };

    models.truncate(match scenario {
        "one" => 1,
        "two" => 2,
        _ => models.len(),
    });

    // The 63 days end yesterday, as in the design (Dec 2, opened Dec 3).
    let now = Local::now();
    let first = now.date_naive() - Duration::days(OPUS_DAILY.len() as i64);
    let mut events = Vec::new();
    for (model, daily) in &models {
        for (i, m) in daily.iter().enumerate() {
            if *m <= 0.0 {
                continue;
            }
            let total = m * 1e6;
            let date = first + Duration::days(i as i64);
            let Some(ts) = Local
                .from_local_datetime(&date.and_hms_opt(12, 0, 0)?)
                .single()
            else {
                continue;
            };
            // Split like the real Opus 5.5 numbers in the design.
            events.push(UsageEvent {
                ts,
                session_id: format!("demo-{i}"),
                message: true,
                usage: Some(Usage {
                    model: model.to_string(),
                    input: (total * 0.000_009_2) as u64,
                    output: (total * 0.004_5) as u64,
                    cache_read: (total * 0.982_3) as u64,
                    cache_write: (total * 0.013) as u64,
                }),
            });
        }
    }
    // Older days, as the design's older pages: levels 0-4 at random (its
    // `rnd`), the first day 450 days back (Mon Sep 8, 2025 from Wed Dec 2,
    // 2026).
    if scenario == "long" {
        const LEVELS: [f64; 8] = [0., 0., 1., 1., 2., 2., 3., 4.];
        for ago in OPUS_DAILY.len() + 1..=450 {
            let level = if ago == 450 { 3.0 } else { LEVELS[(noise(ago, 11) * 8.0) as usize % 8] };
            if level == 0.0 {
                continue;
            }
            let date = now.date_naive() - Duration::days(ago as i64);
            let Some(ts) = Local.from_local_datetime(&date.and_hms_opt(12, 0, 0)?).single() else {
                continue;
            };
            let total = level * 221e6;
            events.push(UsageEvent {
                ts,
                session_id: format!("demo-old-{ago}"),
                message: true,
                usage: Some(Usage {
                    model: "claude-opus-5-5".into(),
                    input: (total * 0.000_009_2) as u64,
                    output: (total * 0.004_5) as u64,
                    cache_read: (total * 0.982_3) as u64,
                    cache_write: (total * 0.013) as u64,
                }),
            });
        }
    }
    let mut store = UsageStore::new();
    store.add(events);

    let window = |pct: f32, secs: i64| {
        Some(Window {
            used_pct: pct,
            resets_at: now + Duration::seconds(secs),
        })
    };
    let limits = (scenario != "waiting").then(|| Limits {
        five_hour: window(session, 4 * 60 - 20),
        // Later with a lot left, or the banner says so (src/notice.rs).
        seven_day: window(week, if week > 50.0 { 11 * 3600 + 44 * 60 - 20 } else { 3 * 86_400 - 20 }),
        updated_at: Local
            .from_local_datetime(&now.date_naive().and_hms_opt(13, 48, 0).unwrap())
            .single()
            .unwrap_or(now),
    });

    Some(Demo {
        store,
        limits,
        focus,
        bar_view,
        dark,
        stats,
        models_hidden,
        menu,
        collapsed,
        setup,
        off,
    })
}
