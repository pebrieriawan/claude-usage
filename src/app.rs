//! Glue between the data layer and the window: takes the history and
//! limits from the watcher thread, keeps the range and
//! model focus, and fills the Usage and Stats tabs from a `Snapshot`.
//!
//! Live parts: new history lines and `limits.json` arrive as
//! `watcher::Change`s; one single-shot timer wakes the window only when
//! something on screen changes with time: the next countdown minute, the
//! end of the green "… has reset" line, or midnight.

use crate::{
    ActivityData, AppWindow, ChartData, ChartDayData, ChartLineData, ChartPointData, HeatCellData,
    LimitData, ModelRowData, MonthData, NoticeIcon, StatsData, Tab, TickData,
};
use chrono::{DateTime, Duration, Local, NaiveDate, TimeZone};
use claude_usage::cache;
use claude_usage::collector::limits::{self, Limits};
use claude_usage::collector::{jsonl::JsonlReader, stats_cache};
use claude_usage::colors::{Palette, ThemeColor};
use claude_usage::notice::{self, Facts, Kind, Pace, Tone};
use claude_usage::settings::WidgetSize;
use claude_usage::store::{Choice, Range, UsageStore};
use claude_usage::view::{self, ActivityKind, Level, ResetTracker, Resets};
use claude_usage::watcher::Change;
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;
use std::time::{Instant, SystemTime};

/// Colours of the banner (`alert-level` in ui/app.slint).
fn tone_level(t: Tone) -> i32 {
    match t {
        Tone::Yellow => 1,
        Tone::Red => 2,
        Tone::Green => 3,
        Tone::Blue => 4,
    }
}

fn notice_icon(k: Kind) -> NoticeIcon {
    match k {
        Kind::LimitReached | Kind::AlmostReached | Kind::GettingHigh => NoticeIcon::Alert,
        Kind::FastSession | Kind::FastWeek => NoticeIcon::Zap,
        Kind::JustReset => NoticeIcon::Check,
        Kind::LateNight => NoticeIcon::Moon,
        Kind::LotsLeft => NoticeIcon::Hourglass,
        Kind::Tip => NoticeIcon::Bulb,
    }
}

/// A random number, to pick one of a banner's playful lines.
fn any_variant() -> usize {
    #[cfg(feature = "selftest")]
    if let Some(v) = VARIANT.with(|v| v.get()) {
        return v;
    }
    use std::hash::{BuildHasher, Hasher};
    std::hash::RandomState::new().build_hasher().finish() as usize
}

/// `cache.json` is saved at most this often while data comes in, and on exit.
const CACHE_EVERY: std::time::Duration = std::time::Duration::from_secs(10 * 60);
/// Longest sleep of the timer: wakes at least hourly, so a missed midnight
/// (computer asleep) is caught up.
const MAX_SLEEP_MS: i64 = 3_600_000;

/// The time now; the self-test can move it.
pub(crate) fn now() -> DateTime<Local> {
    #[cfg(feature = "selftest")]
    return Local::now() + CLOCK_OFFSET.with(|o| o.get());
    #[cfg(not(feature = "selftest"))]
    Local::now()
}

#[cfg(feature = "selftest")]
thread_local! {
    /// The self-test picks the line.
    pub static VARIANT: std::cell::Cell<Option<usize>> = const { std::cell::Cell::new(None) };
    pub static CLOCK_OFFSET: std::cell::Cell<Duration> = const { std::cell::Cell::new(Duration::zero()) };
}

/// Counters for the self-test.
#[derive(Debug, Clone, Default)]
pub struct Probe {
    /// Changes from the watcher that altered what is shown.
    pub updates: u32,
    /// Timer wakes.
    pub wakes: u32,
    /// For each batch of new lines: time from the file's last write to the
    /// window having it (self-test runs only).
    pub latencies: Vec<std::time::Duration>,
    /// When the last such change was shown.
    pub last_apply: Option<Instant>,
}

/// `cache.json` while the widget runs.
struct CacheSaver {
    path: PathBuf,
    dirty: bool,
    saved_at: Instant,
}

/// What the window shows and the choices that shape it.
pub struct App {
    ui: slint::Weak<AppWindow>,
    /// Claude Code's status line runs the bridge. If not, whatever
    /// `limits.json` still says is ignored.
    connected: bool,
    store: Option<UsageStore>,
    palette: Palette,
    limits: Option<Limits>,
    /// The Models card's range, the Stats tab's, and the page of the All time
    /// calendar (0 = newest).
    choice: Choice,
    /// The oldest page of the All time calendar, as last shown.
    last_page: usize,
    /// Focused model, as an index into the current snapshot's models.
    focus: Option<usize>,
    /// Newest line of the history, for the footer.
    last_event: Option<DateTime<Local>>,
    /// Day the shown snapshot was made on; a new day makes a new one.
    day: NaiveDate,
    resets: ResetTracker,
    /// Green "… has reset" line: which limits, shown until when.
    reset_info: Option<(Resets, DateTime<Local>)>,
    /// How fast the session is being used.
    pace: Pace,
    /// The banner shown now and which of its lines: it keeps that one.
    notice: Option<(Kind, usize)>,
    /// The late-night line, shown until when.
    late_night: Option<DateTime<Local>>,
    /// Wakes the window when the screen changes with time.
    timer: slint::Timer,
    /// `None` for `--demo`: nothing saved.
    cache: Option<CacheSaver>,
    pub probe: Probe,
}

impl App {
    /// Sets up the window's callbacks. Data arrives with `set_store` or
    /// `apply`. `ranges`: Models and Stats. `save_cache`: keep `cache.json`
    /// up to date (not for demos).
    pub fn new(
        ui: &AppWindow,
        limits: Option<Limits>,
        ranges: (Range, Range),
        save_cache: bool,
    ) -> Rc<RefCell<App>> {
        let choice = Choice { models: ranges.0, stats: ranges.1, page: 0 };
        ui.set_range_label(choice.models.label().into());
        ui.set_stats_range_label(choice.stats.label().into());
        let now = now();
        let cache = save_cache
            .then(claude_usage::app_dir)
            .flatten()
            .map(|d| CacheSaver {
                path: d.join(cache::FILE_NAME),
                dirty: false,
                saved_at: Instant::now(),
            });
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            connected: ui.get_connected(),
            store: None,
            palette: Palette::default(),
            limits,
            choice,
            last_page: 0,
            focus: None,
            last_event: None,
            day: now.date_naive(),
            resets: ResetTracker::new(limits.as_ref(), now),
            reset_info: None,
            pace: Pace::default(),
            notice: None,
            late_night: None,
            timer: slint::Timer::default(),
            cache,
            probe: Probe::default(),
        }));

        let a = app.clone();
        ui.on_cycle_range(move || {
            let mut app = a.borrow_mut();
            app.choice.models = app.choice.models.next();
            app.focus = None;
            let range = app.choice.models;
            crate::prefs::update(|s| s.range = range);
            app.refresh(true);
        });
        // The Stats range on its own; a new one opens on the newest page.
        let a = app.clone();
        ui.on_cycle_stats_range(move || {
            let mut app = a.borrow_mut();
            app.choice.stats = app.choice.stats.next();
            app.choice.page = 0;
            let range = app.choice.stats;
            crate::prefs::update(|s| s.stats_range = range);
            app.refresh(true);
        });
        // Each page plays the calendar's coming in again.
        let a = app.clone();
        ui.on_older_page(move || a.borrow_mut().turn_page(1));
        let a = app.clone();
        ui.on_newer_page(move || a.borrow_mut().turn_page(-1));
        let a = app.clone();
        ui.on_toggle_focus(move |i| {
            let mut app = a.borrow_mut();
            let i = usize::try_from(i).ok();
            app.focus = if app.focus == i { None } else { i };
            app.refresh(true);
        });

        {
            let mut app = app.borrow_mut();
            app.pace.add(limits.as_ref(), now);
            app.show_limits();
        }
        app
    }

    /// Limits to show: none while not connected.
    fn shown_limits(&self) -> Option<Limits> {
        self.limits.filter(|_| self.connected)
    }

    /// Connected or disconnected: the limits come back or go.
    pub fn set_connected(&mut self, connected: bool) {
        if connected != self.connected {
            self.connected = connected;
            self.reset_info = None;
            self.show_limits();
        }
    }

    /// Takes a change from the watcher thread.
    pub fn apply(&mut self, change: Change) {
        match change {
            Change::Limits(l) => {
                if l != self.limits {
                    self.limits = l;
                    self.pace.add(l.as_ref(), now());
                    self.probe.updates += 1;
                    self.probe.last_apply = Some(Instant::now());
                    self.show_limits();
                }
            }
            Change::Plan(plan) => {
                if let Some(ui) = self.ui.upgrade() {
                    ui.set_plan(plan.into());
                }
            }
            Change::Store(store) => self.set_store(store),
            Change::Events { events, written } => {
                let Some(store) = self.store.as_mut() else {
                    return;
                };
                if !store.add(events) {
                    return;
                }
                // A new family takes the next colour; the others keep theirs.
                self.palette = Palette::new(store.model_ids());
                if let Some(c) = &mut self.cache {
                    c.dirty = true;
                }
                // New data does not replay the charts.
                self.refresh(false);
                self.probe.updates += 1;
                self.probe.last_apply = Some(Instant::now());
                // Only the self-test reads them; kept out of normal runs.
                if crate::selftest_active() {
                    if let Some(d) = written.and_then(|w| SystemTime::now().duration_since(w).ok())
                    {
                        self.probe.latencies.push(d);
                    }
                }
                self.save_cache_if_due();
            }
        }
    }

    /// Saves `cache.json` in the background if new data came in and the
    /// last save is `CACHE_EVERY` ago.
    fn save_cache_if_due(&mut self) {
        let (Some(c), Some(store)) = (&mut self.cache, &self.store) else {
            return;
        };
        if !c.dirty || c.saved_at.elapsed() < CACHE_EVERY {
            return;
        }
        c.dirty = false;
        c.saved_at = Instant::now();
        let (path, days) = (c.path.clone(), store.days().clone());
        std::thread::spawn(move || {
            let _ = cache::save(&path, &days);
        });
    }

    /// Saves `cache.json` now if new data came in (on exit).
    pub fn save_cache(&mut self) {
        let (Some(c), Some(store)) = (&mut self.cache, &self.store) else {
            return;
        };
        if c.dirty {
            c.dirty = false;
            let _ = cache::save(&c.path, store.days());
        }
    }

    /// The timer went off: a countdown minute passed, the reset line ends,
    /// or a new day began.
    pub fn wake(&mut self) {
        self.probe.wakes += 1;
        if now().date_naive() != self.day && self.store.is_some() {
            // Today, the 7/30-day ranges, streaks and the heatmap move on.
            self.refresh(false);
        }
        self.show_limits();
    }

    /// Starts the timer for the next change on screen.
    fn schedule(&mut self, now: DateTime<Local>) {
        let mut next = view::next_countdown_change(self.shown_limits().as_ref(), now);
        let mut sooner = |d: Duration| next = Some(next.map_or(d, |n| n.min(d)));
        if let Some((_, until)) = self.reset_info {
            sooner(until - now);
        }
        if let Some(until) = self.late_night {
            sooner(until - now);
        }
        // Midnight: the heatmap and the ranges move on, and "Last updated
        // 1:48 PM" becomes "yesterday, 1:48 PM".
        let midnight = (now.date_naive() + Duration::days(1)).and_hms_opt(0, 0, 0);
        if let Some(t) = midnight.and_then(|m| Local.from_local_datetime(&m).earliest()) {
            sooner(t - now);
        }
        let Some(next) = next else {
            self.timer.stop();
            return;
        };
        let ms = next.num_milliseconds().clamp(1, MAX_SLEEP_MS) as u64;
        self.timer.start(
            slint::TimerMode::SingleShot,
            std::time::Duration::from_millis(ms),
            || {
                with_app(App::wake);
            },
        );
    }

    /// Takes the loaded history and shows it.
    pub fn set_store(&mut self, store: UsageStore) {
        self.palette = Palette::new(store.model_ids());
        self.store = Some(store);
        self.refresh(true);
    }

    /// Another widget size or view: the chart and the banner's text differ.
    pub fn relayout(&mut self) {
        if self.store.is_some() {
            self.refresh(false);
        } else {
            self.show_limits();
        }
    }

    /// ‹ (`1`, older) or › (`-1`) in the All time calendar.
    pub fn turn_page(&mut self, by: isize) {
        let Some(page) = self.choice.page.checked_add_signed(by) else { return };
        if self.choice.stats == Range::AllTime && page <= self.last_page && page != self.choice.page {
            self.choice.page = page;
            self.refresh(true);
        }
    }

    /// Back to the newest page (the Stats tab was opened).
    pub fn newest_page(&mut self) {
        if self.choice.page != 0 {
            self.choice.page = 0;
            self.refresh(false);
        }
    }

    /// The Stats range and page, as the self-test wants them.
    #[cfg(feature = "selftest")]
    pub fn set_stats(&mut self, range: Range, page: usize) {
        self.choice.stats = range;
        self.choice.page = page;
        self.refresh(true);
    }

    /// The page of the All time calendar shown.
    #[cfg(feature = "selftest")]
    pub fn page(&self) -> usize {
        self.choice.page
    }

    /// Focuses one model of the top 3 (`None`: all).
    pub fn set_focus(&mut self, focus: Option<usize>) {
        self.focus = focus;
        self.refresh(true);
    }

    /// Recomputes the snapshot and fills both tabs. `replay` restarts the
    /// chart animations.
    fn refresh(&mut self, replay: bool) {
        let Some(ui) = self.ui.upgrade() else { return };
        let Some(store) = &self.store else { return };
        let now = now();
        let snapshot = store.snapshot_for(self.shown_limits(), self.choice, now);
        self.choice.page = snapshot.heatmap_page;
        self.last_page = snapshot.heatmap_last_page;
        self.day = now.date_naive();
        self.last_event = snapshot.last_event;
        if self.focus.is_some_and(|f| f >= snapshot.models.len()) {
            self.focus = None;
        }

        let rows = view::model_rows(&snapshot.models, &self.palette);
        let models = snapshot.models.len();
        let widget_size = crate::prefs::get().size;
        let size = view::chart_size(widget_size, ui.get_bar_view(), models);
        let chart = view::chart(&snapshot.daily, models, self.focus, size, self.choice.models);
        let color_of = |m: usize| {
            rows.get(m).map(|r| r.color).unwrap_or(ThemeColor {
                light: [0; 3],
                dark: [0; 3],
            })
        };

        ui.set_range_label(self.choice.models.label().into());
        ui.set_stats_range_label(self.choice.stats.label().into());
        ui.set_models(model(
            rows.iter()
                .map(|r| ModelRowData {
                    name: r.name.as_str().into(),
                    share: r.share.as_str().into(),
                    detail: r.detail.as_str().into(),
                    light: rgb(r.color.light),
                    dark: rgb(r.color.dark),
                })
                .collect(),
        ));
        let area = color_of(chart.area_model);
        ui.set_chart(ChartData {
            width: size.0,
            height: size.1,
            lines: model(
                chart
                    .lines
                    .iter()
                    .map(|l| {
                        let c = color_of(l.model);
                        ChartLineData {
                            name: rows.get(l.model).map(|r| r.name.as_str()).unwrap_or_default().into(),
                            commands: l.commands.as_str().into(),
                            light: rgb(c.light),
                            dark: rgb(c.dark),
                        }
                    })
                    .collect(),
            ),
            area: chart.area.as_str().into(),
            area_light: rgb(area.light),
            area_dark: rgb(area.dark),
            y_max: chart.y_max.as_str().into(),
            y_mid: chart.y_mid.as_str().into(),
            ticks: model(
                chart
                    .ticks
                    .iter()
                    .map(|t| TickData {
                        label: t.label.as_str().into(),
                        x: t.x,
                        align: match t.align {
                            view::Align::Left => -1,
                            view::Align::Centre => 0,
                            view::Align::Right => 1,
                        },
                    })
                    .collect(),
            ),
            marks: model(chart.marks.clone()),
            year: chart.year.as_str().into(),
            label: chart
                .label(self.focus.and_then(|f| rows.get(f)).map(|r| r.name.as_str()))
                .into(),
            days: model(
                chart
                    .days
                    .iter()
                    .map(|d| ChartDayData {
                        date: d.date.as_str().into(),
                        x: d.x,
                        card_left: d.card_left,
                        card_top: d.card_top,
                        points: model(
                            d.points
                                .iter()
                                .map(|(y, value)| ChartPointData {
                                    y: *y,
                                    value: value.as_str().into(),
                                })
                                .collect(),
                        ),
                    })
                    .collect(),
            ),
        });
        ui.set_focused_model(self.focus.map_or(-1, |f| f as i32));

        let act = view::activity(&snapshot, now.date_naive(), widget_size);
        ui.set_heat_cells(model(
            act.days
                .iter()
                .map(|d| HeatCellData {
                    level: d.level.map_or(-1, i32::from),
                    date: d.tip.date.as_str().into(),
                    tokens: d.tip.tokens.as_str().into(),
                    sessions: d.tip.sessions.as_str().into(),
                    day: d.date.format("%-d").to_string().into(),
                    weekday: d.date.format("%a").to_string().into(),
                })
                .collect(),
        ));
        ui.set_heat_months(model(
            act.months
                .iter()
                .map(|m| MonthData {
                    label: m.label.as_str().into(),
                    week: m.week as i32,
                })
                .collect(),
        ));
        ui.set_activity(ActivityData {
            kind: match act.kind {
                ActivityKind::Weeks => 0,
                ActivityKind::Month => 1,
                ActivityKind::Week => 2,
            },
            lead: act.lead as i32,
            year: act.year.into(),
            span: act.span.into(),
            older: act.older,
            newer: act.newer,
        });
        let st = view::stats(&snapshot);
        let favorite = view::favorite_color(&snapshot, &rows, &self.palette);
        let fav = favorite.unwrap_or(ThemeColor {
            light: [0; 3],
            dark: [0; 3],
        });
        ui.set_stats(StatsData {
            favorite: st.favorite.into(),
            has_favorite: favorite.is_some(),
            favorite_light: rgb(fav.light),
            favorite_dark: rgb(fav.dark),
            total: st.total.into(),
            sessions: st.sessions.into(),
            active_days: st.active_days.into(),
            span: st.span.into(),
            most_active_day: st.most_active_day.into(),
            longest_session: st.longest_session.into(),
            longest_streak: st.longest_streak.into(),
            current_streak: st.current_streak.into(),
            tokens: model(st.tokens.into_iter().map(SharedString::from).collect()),
        });
        ui.set_loading(false);
        self.show_footer(&ui);
        self.show_notice(&ui, now);
        if replay {
            ui.invoke_replay();
        }
        // Midnight is a wake time once there is history.
        self.schedule(now);
    }

    /// Limits, warning or reset line, footer time; then the timer.
    fn show_limits(&mut self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let now = now();
        let limits = self.shown_limits();
        let resets = self.resets.update(limits.as_ref(), now);
        if resets.any() {
            let shown = self
                .reset_info
                .filter(|(_, until)| now < *until)
                .map(|(r, _)| r)
                .unwrap_or_default();
            let until = now + Duration::seconds(notice::RESET_SECS);
            self.reset_info = Some((shown.or(resets), until));
        }
        if self.reset_info.is_some_and(|(_, until)| now >= until) {
            self.reset_info = None;
        }

        let (session, week) = view::limits(limits.as_ref(), now);
        let [five, seven] = limits.map_or([None; 2], |l| [l.five_hour, l.seven_day]);
        // The same rules as the banners'.
        let fast = notice::fast_session(five, self.pace.runs_out(now), now).is_some();
        let data = |l: &view::LimitView, elapsed: Option<f32>, fast: bool| {
            if self.connected { limit_data(l, elapsed, fast) } else { not_connected() }
        };
        ui.set_session(data(&session, view::elapsed(five, notice::SESSION, now), fast));
        ui.set_week(data(&week, view::elapsed(seven, notice::WEEK, now), notice::fast_week(seven, now)));
        crate::pill::update(&ui);
        self.show_notice(&ui, now);
        self.show_footer(&ui);
        self.schedule(now);
    }

    /// The banner under Models (src/notice.rs).
    fn show_notice(&mut self, ui: &AppWindow, now: DateTime<Local>) {
        if !self.connected {
            self.notice = None;
            ui.set_alert_icon(NoticeIcon::Link);
            ui.set_alert_text(view::LIMITS_NOT_CONNECTED.into());
            ui.set_alert_level(tone_level(Tone::Blue));
            return;
        }
        if self.late_night.is_some_and(|until| now >= until) {
            self.late_night = None;
        }
        let settings = crate::prefs::get();
        // Its minute starts only when someone can see it.
        let seen = ui.window().is_visible() && !crate::pill::folded() && ui.get_tab() == Tab::Usage && !ui.get_setup();
        let tonight = Some(now.date_naive());
        let facts = Facts {
            now,
            limits: self.limits,
            runs_out: self.pace.runs_out(now),
            resets: self.reset_info.map(|(r, _)| r).unwrap_or_default(),
            late_night: self.late_night.is_some()
                || (seen && settings.late_night != tonight && notice::is_late_night(self.last_event, now)),
            tip: settings.setup_done && settings.pill.is_none(),
        };
        let Some(n) = notice::choose(&facts, settings.playful, settings.size == WidgetSize::Compact) else {
            self.notice = None;
            ui.set_alert_level(0);
            return;
        };
        if n.kind == Kind::LateNight && self.late_night.is_none() {
            self.late_night = Some(now + Duration::seconds(notice::LATE_NIGHT_SECS));
            crate::prefs::update(|s| s.late_night = tonight);
        }
        let variant = match self.notice {
            Some((kind, v)) if kind == n.kind => v,
            _ => any_variant(),
        };
        self.notice = Some((n.kind, variant));
        ui.set_alert_icon(notice_icon(n.kind));
        ui.set_alert_text(n.text(settings.playful, variant).into());
        ui.set_alert_level(tone_level(n.kind.tone()));
    }

    /// "Last updated": the newer of the bridge's last limits and the newest
    /// history line, with its day unless that is today.
    fn show_footer(&self, ui: &AppWindow) {
        let newest = self.shown_limits().map(|l| l.updated_at).max(self.last_event);
        ui.set_last_updated(
            newest
                .map(|t| view::updated_text(t, now()))
                .unwrap_or_default()
                .into(),
        );
    }
}

thread_local! {
    static APP: RefCell<Option<Rc<RefCell<App>>>> = const { RefCell::new(None) };
}

/// Keeps the app state for `with_app` (UI thread only).
pub fn install(app: Rc<RefCell<App>>) {
    APP.with(|a| *a.borrow_mut() = Some(app));
}

/// Runs `f` on the app state, for work handed back to the UI thread.
/// Skipped if the state is in use (a nested call).
pub fn with_app<R>(f: impl FnOnce(&mut App) -> R) -> Option<R> {
    let app = APP.with(|a| a.borrow().clone())?;
    let mut app = app.try_borrow_mut().ok()?;
    Some(f(&mut app))
}

/// Reads `cache.json`, the JSONL history (with `reader`, which remembers
/// how far each file was read) and old days from Claude Code's
/// `stats-cache.json`, and saves the merged summary back to `cache.json`.
/// Slow with a large history: call it off the UI thread.
pub fn load_store(reader: &mut JsonlReader) -> UsageStore {
    let mut store = UsageStore::new();
    let cache_path = claude_usage::app_dir().map(|d| d.join(cache::FILE_NAME));
    if let Some(days) = cache_path.as_deref().and_then(cache::load) {
        store.set_archive(days);
    }
    if let Some(root) = claude_usage::projects_dir() {
        store.add(reader.scan_dir(&root));
    }
    if let Some(dir) = claude_usage::claude_dir() {
        store.import_missing(stats_cache::load(&dir.join(stats_cache::FILE_NAME)));
    }
    if let Some(p) = &cache_path {
        let _ = cache::save(p, store.days());
    }
    store
}

/// Limits written by the status line bridge, if any.
pub fn load_limits() -> Option<Limits> {
    claude_usage::app_dir().and_then(|d| limits::load(&d.join(limits::FILE_NAME)))
}

fn model<T: Clone + 'static>(v: Vec<T>) -> ModelRc<T> {
    ModelRc::new(VecModel::from(v))
}

fn rgb(c: [u8; 3]) -> Color {
    Color::from_rgb_u8(c[0], c[1], c[2])
}

fn level(l: Level) -> i32 {
    match l {
        Level::Normal => 0,
        Level::High => 1,
        Level::Critical => 2,
    }
}

/// `elapsed`: part of the period that is over. `fast`: going too fast.
fn limit_data(l: &view::LimitView, elapsed: Option<f32>, fast: bool) -> LimitData {
    LimitData {
        pct: l.pct as i32,
        sub: SharedString::from(l.sub.as_str()),
        level: level(l.level()),
        off: false,
        elapsed: elapsed.unwrap_or(-1.0),
        pace: if l.level() == Level::Critical { 2 } else { fast as i32 },
    }
}

/// Both limits after Skip or Disconnect.
fn not_connected() -> LimitData {
    LimitData {
        pct: 0,
        sub: view::NOT_CONNECTED.into(),
        level: 0,
        off: true,
        elapsed: -1.0,
        pace: 0,
    }
}
