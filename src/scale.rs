//! How big the panel is drawn: Windows' scale of the monitor times the
//! widget's own: 1, less when the highest panel of the chosen "Widget size"
//! would not fit the screen. The
//! pill only follows Windows. UI thread only.
//!
//! Slint's own scale factor carries both, so everything is laid out as at
//! 100 % and drawn sharp. Windows and winit know only their half of it:
//! that is why the window has no fixed size in ui/app.slint and gets it from
//! here, in physical pixels.

use crate::place::{self, Area};
use crate::{prefs, window, AppWindow};
use slint::platform::WindowEvent;
use slint::winit_030::{winit, EventResult, WinitWindowAccessor};
use slint::{ComponentHandle, PhysicalSize};
use std::time::Duration;

/// Kept free besides the panel, logical pixels.
const MARGIN: f32 = 8.0;
const SMALLEST: f32 = 0.75;

/// The Connect screen, with an error: no widget size, 100 % where it fits.
pub const CONNECT: f32 = 600.0;

/// The widget's own scale: 1, unless a panel of `tallest` would not fit.
/// `height`: the work area's, in logical pixels.
pub fn fit(tallest: f32, height: f32) -> f32 {
    ((height - MARGIN) / tallest).clamp(SMALLEST, 1.0)
}

/// The highest panel there can be now.
fn tallest() -> f32 {
    match crate::ui() {
        Some(ui) if ui.get_setup() => CONNECT,
        _ => prefs::get().size.tallest(),
    }
}

/// Scale of the panel on a screen with this work area and Windows scale.
fn total(dpi: f32, area: Option<Area>) -> f32 {
    dpi * area.map_or(1.0, |a| fit(tallest(), (a.3 - a.1) as f32 / dpi))
}

/// Scale of the panel on the screen at (or nearest to) the point.
pub fn at(x: i32, y: i32) -> f32 {
    total(window::scale_at(x, y), window::work_area_at(x, y))
}

/// The screen that shows most of the window: a point on it.
fn screen_point(win: &slint::Window) -> (i32, i32) {
    let (p, s) = (win.position(), win.size());
    match window::work_area_of((p.x, p.y), (s.width as i32, s.height as i32)) {
        Some(a) => ((a.0 + a.2) / 2, (a.1 + a.3) / 2),
        None => (p.x, p.y),
    }
}

thread_local! {
    /// The main window's size last asked for.
    static ASKED: std::cell::Cell<Option<PhysicalSize>> = const { std::cell::Cell::new(None) };
}

/// Draws the panel at the right scale for the screen it is on, and gives the
/// window the size of its content.
pub fn apply(ui: &AppWindow) {
    let (x, y) = screen_point(ui.window());
    set(ui, at(x, y));
}

/// Like `apply`, for the screen the panel is about to open on.
pub fn set(ui: &AppWindow, scale: f32) {
    let win = ui.window();
    if (win.scale_factor() - scale).abs() > 1e-4 {
        win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
    }
    let (w, h) = place::main_size(ui, scale);
    let want = PhysicalSize::new(w as u32, h as u32);
    // `size()` changes only once Windows' resize comes back through the
    // event loop: after two changes in one turn of it (higher, then back),
    // it still shows the size from before both, and the first request would
    // stay. So the size last asked for counts too.
    let asked = ASKED.with(|a| a.replace(Some(want)));
    if win.size() != want || asked.is_some_and(|a| a != want) {
        win.set_size(want);
    }
    // Slint makes a window without a fixed size one that the user can resize.
    win.with_winit_window(|w| {
        if w.is_resizable() {
            w.set_resizable(false);
        }
    });
}

/// Follows Windows' scale. Call once, before the window is shown.
pub fn watch(ui: &AppWindow) {
    ui.set_ready(false);
    let weak = ui.as_weak();
    ui.window().on_winit_window_event(move |win, event| {
        let winit::event::WindowEvent::ScaleFactorChanged { scale_factor, inner_size_writer } = event else {
            return EventResult::Propagate;
        };
        let Some(ui) = weak.upgrade() else { return EventResult::Propagate };
        // Moved to another monitor (or the scale was changed): right from the
        // first frame there.
        let (p, s) = (win.position(), win.size());
        let area = window::work_area_of((p.x, p.y), (s.width as i32, s.height as i32));
        let scale = total(*scale_factor as f32, area);
        win.dispatch_event(WindowEvent::ScaleFactorChanged { scale_factor: scale });
        let (w, h) = place::main_size(&ui, scale);
        let size = winit::dpi::PhysicalSize::new(w as u32, h as u32);
        let _ = inner_size_writer.clone().request_inner_size(size);
        EventResult::PreventDefault
    });
    created(ui.as_weak());
}

/// The native window starts at Windows' scale: sets the widget's as soon as
/// it exists (right after the event loop starts), and shows the panel.
fn created(weak: slint::Weak<AppWindow>) {
    slint::Timer::single_shot(Duration::from_millis(1), move || {
        let Some(ui) = weak.upgrade() else { return };
        if ui.window().has_winit_window() {
            apply(&ui);
            ui.set_ready(true);
        } else {
            created(weak);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_highest_panel_fits() {
        use claude_usage::settings::WidgetSize;
        let fit = |s: WidgetSize, height| fit(s.tallest(), height);
        use WidgetSize::{Compact, Spacious, Standard};
        for s in [Compact, Standard, Spacious] {
            assert_eq!(fit(s, 1032.0), 1.0);
            // 1366 × 768 at 100 %.
            assert_eq!(fit(s, 768.0), 1.0);
        }
        // 1920 × 1080 at 150 %: 720 px.
        assert_eq!(fit(Compact, 720.0), 1.0);
        assert!((fit(Standard, 720.0) - 712.0 / 760.0).abs() < 1e-4);
        assert_eq!(fit(Spacious, 720.0), 1.0);
        // With a taskbar of 48 px.
        assert!((fit(Compact, 672.0) - 664.0 / 700.0).abs() < 1e-4);
        assert!((fit(Standard, 672.0) - 664.0 / 760.0).abs() < 1e-4);
        assert!((fit(Spacious, 672.0) - 664.0 / 690.0).abs() < 1e-4);
        // Never below 75 %.
        assert_eq!(fit(Standard, 500.0), 0.75);
        // The Connect screen keeps its size on all of these.
        assert_eq!(super::fit(CONNECT, 672.0), 1.0);
    }
}
