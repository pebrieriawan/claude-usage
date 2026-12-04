//! How big the panel is drawn: Windows' scale of the monitor times the
//! widget's own (less when the highest panel would not fit
//! the screen). The pill only
//! follows Windows. UI thread only.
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

/// The highest panel (ring view, models and a banner), logical pixels.
pub const TALLEST: f32 = 755.0;
/// Kept free besides it, logical pixels.
const MARGIN: f32 = 8.0;
const SMALLEST: f32 = 0.75;

/// The widget's own scale: the chosen one, unless the highest panel would
/// not fit. `height`: the work area's, in logical pixels.
pub fn fit(choice: f32, height: f32) -> f32 {
    ((height - MARGIN) / TALLEST).min(choice).max(SMALLEST)
}

/// Scale of the panel on a screen with this work area and Windows scale.
fn total(dpi: f32, area: Option<Area>) -> f32 {
    let choice = prefs::get().size.factor();
    dpi * area.map_or(choice, |a| fit(choice, (a.3 - a.1) as f32 / dpi))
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
    if win.size() != want {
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
        // Room for it: the choice.
        for c in [0.85, 1.0, 1.15] {
            assert_eq!(fit(c, 1032.0), c);
        }
        // 1366 × 768 at 100 %, and with a taskbar.
        assert_eq!(fit(1.0, 768.0), 1.0);
        assert!((fit(1.15, 768.0) - 760.0 / 755.0).abs() < 1e-4);
        assert!((fit(1.0, 720.0) - 0.943).abs() < 1e-3);
        // 1920 × 1080 at 150 % with a 40 px taskbar: 89 %.
        assert!((fit(1.15, 680.0) - 0.89).abs() < 1e-3);
        assert_eq!(fit(0.85, 680.0), 0.85);
        // Never below 75 %.
        assert_eq!(fit(1.0, 500.0), 0.75);
    }
}
