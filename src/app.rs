//! Glue between the data layer and the window: loads the history on a
//! background thread, keeps the range and model focus, and fills the
//! Usage and Stats tabs from a `Snapshot`.

use crate::{
    AppWindow, ChartData, ChartLineData, LimitData, ModelRowData, MonthData, StatsData, TickData,
};
use chrono::Local;
use claude_usage::cache;
use claude_usage::collector::limits::{self, Limits};
use claude_usage::collector::{jsonl::JsonlReader, stats_cache};
use claude_usage::colors::{Palette, ThemeColor};
use claude_usage::store::{Range, UsageStore};
use claude_usage::view::{self, Level};
use slint::{Color, ComponentHandle, ModelRc, SharedString, VecModel};
use std::cell::RefCell;
use std::rc::Rc;

/// What the window shows and the choices that shape it.
pub struct App {
    ui: slint::Weak<AppWindow>,
    store: Option<UsageStore>,
    palette: Palette,
    limits: Option<Limits>,
    range: Range,
    /// Focused model, as an index into the current snapshot's models.
    focus: Option<usize>,
}

impl App {
    /// Sets up the window's callbacks. Data arrives with `set_store`.
    pub fn new(ui: &AppWindow, limits: Option<Limits>, range: Range) -> Rc<RefCell<App>> {
        ui.set_range_label(range.label().into());
        let app = Rc::new(RefCell::new(App {
            ui: ui.as_weak(),
            store: None,
            palette: Palette::default(),
            limits,
            range,
            focus: None,
        }));

        let a = app.clone();
        ui.on_cycle_range(move || {
            let mut app = a.borrow_mut();
            app.range = app.range.next();
            app.focus = None;
            let range = app.range;
            crate::prefs::update(|s| s.range = range);
            app.refresh(true);
        });
        let a = app.clone();
        ui.on_toggle_focus(move |i| {
            let mut app = a.borrow_mut();
            let i = usize::try_from(i).ok();
            app.focus = if app.focus == i { None } else { i };
            app.refresh(true);
        });

        app.borrow().show_limits();
        app
    }

    /// Takes the loaded history and shows it.
    pub fn set_store(&mut self, store: UsageStore) {
        self.palette = Palette::new(store.model_ids());
        self.store = Some(store);
        self.refresh(true);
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
        let now = Local::now();
        let snapshot = store.snapshot(self.limits, self.range, now);
        if self.focus.is_some_and(|f| f >= snapshot.models.len()) {
            self.focus = None;
        }

        let rows = view::model_rows(&snapshot.models, &self.palette);
        let chart = view::chart(&snapshot.daily, snapshot.models.len(), self.focus);
        let color_of = |m: usize| {
            snapshot
                .models
                .get(m)
                .map(|row| self.palette.get(&row.model))
                .unwrap_or(ThemeColor {
                    light: [0; 3],
                    dark: [0; 3],
                })
        };

        ui.set_range_label(self.range.label().into());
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
            lines: model(
                chart
                    .lines
                    .iter()
                    .map(|l| {
                        let c = color_of(l.model);
                        ChartLineData {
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
                    })
                    .collect(),
            ),
        });
        ui.set_focused_model(self.focus.map_or(-1, |f| f as i32));

        let heat = view::heatmap(&snapshot.heatmap, snapshot.heatmap_start, now.date_naive());
        ui.set_heat_cells(model(
            heat.cells.iter().map(|c| c.map_or(-1, i32::from)).collect(),
        ));
        ui.set_heat_months(model(
            heat.months
                .iter()
                .map(|m| MonthData {
                    label: m.label.as_str().into(),
                    week: m.week as i32,
                })
                .collect(),
        ));
        let st = view::stats(&snapshot);
        let favorite = snapshot.models.first().map(|m| self.palette.get(&m.model));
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
        if replay {
            ui.invoke_replay();
        }
    }

    /// Limits, warning line and footer time.
    fn show_limits(&self) {
        let Some(ui) = self.ui.upgrade() else { return };
        let now = Local::now();
        let (session, week) = view::limits(self.limits.as_ref(), now);
        ui.set_session(limit_data(&session));
        ui.set_week(limit_data(&week));
        crate::pill::update(&ui);
        match view::alert(session.pct, week.pct) {
            Some(a) => {
                ui.set_alert_level(level(a.level));
                ui.set_alert_text(a.text.into());
            }
            None => ui.set_alert_level(0),
        }
        ui.set_last_updated(
            self.limits
                .map(|l| l.updated_at.format("%-I:%M %p").to_string())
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
pub fn with_app(f: impl FnOnce(&mut App)) {
    let app = APP.with(|a| a.borrow().clone());
    if let Some(app) = app {
        f(&mut app.borrow_mut());
    }
}

/// Reads `cache.json`, the JSONL history and old days from Claude Code's
/// `stats-cache.json`, and saves the merged summary back to `cache.json`.
/// Slow with a large history: call it off the UI thread.
pub fn load_store() -> UsageStore {
    let mut store = UsageStore::new();
    let cache_path = claude_usage::app_dir().map(|d| d.join(cache::FILE_NAME));
    if let Some(days) = cache_path.as_deref().and_then(cache::load) {
        store.set_archive(days);
    }
    if let Some(root) = claude_usage::projects_dir() {
        store.add(JsonlReader::new().scan_dir(&root));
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

fn limit_data(l: &view::LimitView) -> LimitData {
    LimitData {
        pct: l.pct as i32,
        sub: SharedString::from(l.sub.as_str()),
        level: level(l.level()),
    }
}
