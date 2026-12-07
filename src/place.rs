//! Keeps the widget on the screen: the panel and the pill always stay inside
//! the work area (taskbar excluded) of their monitor. Physical pixels; each
//! monitor's own scale. Checked when the panel opens, at the end of a drag,
//! when its height changes, and when the monitors or the taskbar change
//! (then also against an edge less than 8 px away, as a drag let go:
//! src/drag.rs). UI thread only.

use crate::{pill, scale, window, AppWindow};
use slint::{ComponentHandle, PhysicalPosition};
use std::cell::Cell;
use std::time::Duration;
use windows::core::w;
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, RegisterClassW, SPI_SETWORKAREA, WINDOW_EX_STYLE, WM_DISPLAYCHANGE,
    WM_POWERBROADCAST, WM_SETTINGCHANGE, WM_TIMECHANGE, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

/// left, top, right, bottom.
pub type Area = (i32, i32, i32, i32);

thread_local! {
    /// Windows is moving one of the windows with the mouse.
    static DRAGGING: Cell<bool> = const { Cell::new(false) };
    /// Where the panel was before it moved up for its menu, and where to.
    static BEFORE_MENU: Cell<Option<((i32, i32), (i32, i32))>> = const { Cell::new(None) };
    /// The hidden window of `watch_screens`.
    static SCREENS: Cell<Option<HWND>> = const { Cell::new(None) };
}

/// Where a window of `size` goes so it stays inside `area`, as close to
/// `pos` as possible. One that is too big keeps its top-left corner (the
/// header) inside.
pub fn fit(pos: (i32, i32), size: (i32, i32), area: Area) -> (i32, i32) {
    let (left, top, right, bottom) = area;
    (
        pos.0.min(right - size.0).max(left),
        pos.1.min(bottom - size.1).max(top),
    )
}

/// A corner of the screen, of the panel or of the pill: where the panel
/// shrinks into the pill and grows out of it again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub struct Corner {
    pub left: bool,
    pub bottom: bool,
}

impl Corner {
    pub const TOP_RIGHT: Corner = Corner { left: false, bottom: false };

    #[cfg(any(test, feature = "selftest"))]
    pub fn name(self) -> &'static str {
        match (self.left, self.bottom) {
            (false, false) => "top right",
            (true, false) => "top left",
            (false, true) => "bottom right",
            (true, true) => "bottom left",
        }
    }
}

/// The corner of `area` nearest to the middle of `rect` (both left, top,
/// right, bottom): left or right of the area's middle, above or below it.
/// Right on the middle counts as right and top, the default place.
pub fn nearest(rect: Area, area: Area) -> Corner {
    Corner {
        left: rect.0 + rect.2 < area.0 + area.2,
        bottom: rect.1 + rect.3 > area.1 + area.3,
    }
}

/// `nearest` in the work area of the monitor that shows most of `rect`.
pub fn nearest_on_screen(rect: Area) -> Corner {
    let size = (rect.2 - rect.0, rect.3 - rect.1);
    match window::work_area_of((rect.0, rect.1), size) {
        Some(area) => nearest(rect, area),
        None => Corner::TOP_RIGHT,
    }
}

/// That corner of `rect`.
pub fn point(rect: Area, c: Corner) -> (i32, i32) {
    (if c.left { rect.0 } else { rect.2 }, if c.bottom { rect.3 } else { rect.1 })
}

/// Top-left corner of a rectangle of `size` whose corner `c` is at `at`.
pub fn top_left(at: (i32, i32), size: (i32, i32), c: Corner) -> (i32, i32) {
    (
        if c.left { at.0 } else { at.0 - size.0 },
        if c.bottom { at.1 - size.1 } else { at.1 },
    )
}

/// A point one pixel inside a rectangle's corner `c` at `at`: on the
/// rectangle's monitor even when the corner is on the edge to the next one.
pub fn inside(at: (i32, i32), c: Corner) -> (i32, i32) {
    (at.0 + if c.left { 1 } else { -1 }, at.1 + if c.bottom { -1 } else { 1 })
}

/// `fit` inside the monitor that shows most of the rectangle.
pub fn fit_on_screen(pos: (i32, i32), size: (i32, i32)) -> (i32, i32) {
    match window::work_area_of(pos, size) {
        Some(area) => fit(pos, size, area),
        None => pos,
    }
}

/// `fit_on_screen`, or with `snap` (at `scale`) as a drag let go there
/// (`drag::settle`): also against each edge closer than 8 px.
pub fn keep_on_screen(pos: (i32, i32), size: (i32, i32), snap: bool, scale: f32) -> (i32, i32) {
    if !snap {
        return fit_on_screen(pos, size);
    }
    match window::work_area_of(pos, size) {
        Some(area) => {
            let body = (pos.0, pos.1, pos.0 + size.0, pos.1 + size.1);
            crate::drag::settle(body, area, (crate::drag::SNAP * scale).round() as i32)
        }
        None => pos,
    }
}

/// Physical size of the main window at `scale` (src/scale.rs), from its
/// content (known before the window is shown).
pub fn main_size(ui: &AppWindow, scale: f32) -> (i32, i32) {
    (
        (ui.get_content_width() * scale).round() as i32,
        (ui.get_content_height() * scale).round() as i32,
    )
}

/// Where the main window goes for a saved position (its own window may not
/// exist yet).
pub fn main_start(ui: &AppWindow, x: i32, y: i32) -> PhysicalPosition {
    let (x, y) = fit_on_screen((x, y), main_size(ui, scale::at(x, y)));
    PhysicalPosition::new(x, y)
}

/// Where the main window goes when the pill opens: its corner `c` on the
/// pill's corner `at`, so it grows away from the screen's edges; moved as
/// far as needed to be whole inside the pill's monitor.
pub fn main_at_pill(ui: &AppWindow, at: (i32, i32), c: Corner) -> PhysicalPosition {
    let (x, y) = inside(at, c);
    let size = main_size(ui, scale::at(x, y));
    let mut pos = top_left(at, size, c);
    if let Some(area) = window::work_area_at(x, y) {
        pos = fit(pos, size, area);
    }
    PhysicalPosition::new(pos.0, pos.1)
}

/// The main window in its default place: the top-right corner.
pub fn main_default(ui: &AppWindow) -> Option<PhysicalPosition> {
    let (right, top, _) = window::top_right()?;
    let size = main_size(ui, scale::at(right, top));
    Some(PhysicalPosition::new(right - size.0, top))
}

/// Gives the main window its size and moves it back inside its monitor, if it
/// is shown.
pub fn fit_main(ui: &AppWindow) {
    fit_main_with(ui, false);
}

/// `fit_main`; `snap`: also against an edge closer than 8 px.
fn fit_main_with(ui: &AppWindow, snap: bool) {
    let win = ui.window();
    if !win.is_visible() || pill::folded() || DRAGGING.with(|d| d.get()) {
        return;
    }
    scale::apply(ui);
    let p = win.position();
    let mut at = (p.x, p.y);
    // The room for the menu makes the window higher than the panel. A move
    // made only for that is undone once the room is gone; a move the panel
    // itself needs is not.
    let grown = ui.get_menu_grown() && ui.get_content_height() > ui.get_panel_height();
    if !grown {
        // The panel is no longer longer than its content: back to its place.
        if let Some((before, _)) = BEFORE_MENU.with(|b| b.take()).filter(|b| b.1 == at) {
            at = before;
        }
    }
    let to = keep_on_screen(at, main_size(ui, win.scale_factor()), snap, win.scale_factor());
    if grown && to != at {
        let before = BEFORE_MENU.with(|b| b.get()).map_or(at, |b| b.0);
        BEFORE_MENU.with(|b| b.set(Some((before, to))));
    }
    if to != (p.x, p.y) {
        win.set_position(PhysicalPosition::new(to.0, to.1));
    }
}

/// The panel was put somewhere else: that is its place now.
pub fn forget_menu() {
    BEFORE_MENU.with(|b| b.set(None));
}

/// The panel's own place: where it was before it moved up for its menu, if
/// it is still where that move left it.
fn home(at: (i32, i32)) -> (i32, i32) {
    BEFORE_MENU.with(|b| b.get()).filter(|b| b.1 == at).map_or(at, |b| b.0)
}

/// Where the panel goes when it changes from `width` to `new_width`: its
/// top-right corner stays, then it is moved sideways inside `area`. Up or
/// down is `fit_main`'s, once the new height is known.
pub fn same_corner(at: (i32, i32), width: i32, new_width: i32, area: Option<Area>) -> (i32, i32) {
    let x = at.0 + width - new_width;
    match area {
        Some((left, _, right, _)) => (x.min(right - new_width).max(left), at.1),
        None => (x, at.1),
    }
}

/// `change` gives the panel another size or layout (Size and Display in the
/// menu): its top-right corner stays where it is, then the panel is kept
/// inside the work area.
///
/// Only the width is used here. The height Slint gives right after the
/// change is not always the final one (a new layout can still grow), and
/// moving the panel up for a height it will not have would lose its place:
/// the content's new height calls `fit_main` (`content-resized`), which
/// moves it up as far as needed.
pub fn keep_corner(ui: &AppWindow, change: impl FnOnce()) {
    let win = ui.window();
    let p = win.position();
    let at = home((p.x, p.y));
    let width = (ui.get_content_width() * win.scale_factor()).round() as i32;
    change();
    forget_menu();
    scale::apply(ui);
    let new_width = (ui.get_content_width() * win.scale_factor()).round() as i32;
    let area = window::work_area_of((at.0 + width - new_width, at.1), main_size(ui, win.scale_factor()));
    let (x, y) = same_corner(at, width, new_width, area);
    win.set_position(PhysicalPosition::new(x, y));
}

/// The panel's own place, as it should be saved: not where it moved up to
/// for its menu. `None` while it is hidden, collapsed or dragged.
pub fn own_place(ui: &AppWindow) -> Option<PhysicalPosition> {
    let win = ui.window();
    if !win.is_visible() || pill::folded() || DRAGGING.with(|d| d.get()) {
        return None;
    }
    let p = win.position();
    let (x, y) = home((p.x, p.y));
    Some(PhysicalPosition::new(x, y))
}

/// Whichever of the two is shown.
pub fn fit_shown() {
    fit_shown_with(false);
}

/// `fit_shown`; `snap`: also against an edge closer than 8 px.
fn fit_shown_with(snap: bool) {
    if DRAGGING.with(|d| d.get()) {
        return;
    }
    if pill::folded() {
        pill::fit_with(snap);
    } else if let Some(ui) = crate::ui() {
        fit_main_with(&ui, snap);
    }
}

/// A drag (src/drag.rs) runs: the window is the drag's to move.
pub fn set_dragging(on: bool) {
    DRAGGING.with(|d| d.set(on));
}

/// A drag ended with the window where it is now: that is its place, kept
/// inside the screen, and `save` keeps it.
pub fn dropped(save: fn()) {
    DRAGGING.with(|d| d.set(false));
    forget_menu();
    fit_shown();
    save();
}

/// Monitors, resolution, scale or taskbar changed (auto-hide turned off or
/// on): pulled into the new work area as a drag let go there, at once.
/// Windows moves windows itself for a moment afterwards, so it is checked
/// again. A taskbar that only shows for a moment (auto-hide) changes no
/// work area: nothing moves.
fn screens_changed() {
    let settle = || fit_shown_with(true);
    settle();
    for ms in [300, 1500] {
        slint::Timer::single_shot(Duration::from_millis(ms), settle);
    }
}

unsafe extern "system" fn messages(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    // Back to the event loop first: these can arrive in the middle of a
    // call into Windows.
    if msg == WM_DISPLAYCHANGE || (msg == WM_SETTINGCHANGE && w.0 as u32 == SPI_SETWORKAREA.0) {
        let _ = slint::invoke_from_event_loop(screens_changed);
    }
    // The clock was set, or the computer woke up: texts that depend on the
    // time may be old.
    if msg == WM_TIMECHANGE || msg == WM_POWERBROADCAST {
        let _ = slint::invoke_from_event_loop(|| {
            crate::app::with_app(crate::app::App::wake);
        });
    }
    unsafe { DefWindowProcW(hwnd, msg, w, l) }
}

/// Creates a hidden window that Windows tells about changed screens. Not a
/// message-only window: those get no broadcasts.
pub fn watch_screens() {
    let hwnd = screens_hwnd();
    SCREENS.with(|s| s.set(hwnd));
}

#[cfg(feature = "selftest")]
pub fn screens_window() -> Option<HWND> {
    SCREENS.with(|s| s.get())
}

fn screens_hwnd() -> Option<HWND> {
    unsafe {
        let module = GetModuleHandleW(None).ok()?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(messages),
            hInstance: module,
            lpszClassName: w!("ClaudeUsageScreens"),
            ..Default::default()
        };
        RegisterClassW(&class);
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOOLWINDOW.0),
            w!("ClaudeUsageScreens"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(module),
            None,
        )
        .ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PANEL: (i32, i32) = (475, 944);
    /// 1920 × 1080 with a 60 px taskbar at the bottom.
    const MAIN: Area = (0, 0, 1920, 1020);

    #[test]
    fn inside_stays() {
        assert_eq!(fit((100, 50), PANEL, MAIN), (100, 50));
    }

    #[test]
    fn every_edge() {
        assert_eq!(fit((1800, 10), PANEL, MAIN), (1445, 10));
        assert_eq!(fit((-300, 10), PANEL, MAIN), (0, 10));
        assert_eq!(fit((10, 900), PANEL, MAIN), (10, 76));
        assert_eq!(fit((10, -40), PANEL, MAIN), (10, 0));
    }

    #[test]
    fn second_monitor_left_of_the_first() {
        let left = (-2560, -200, 0, 1200);
        assert_eq!(fit((-100, 1100), PANEL, left), (-475, 256));
        assert_eq!(fit((-3000, -500), PANEL, left), (-2560, -200));
    }

    #[test]
    fn the_top_right_corner_stays() {
        // Standard (350) to Spacious (500) and back, in the middle.
        assert_eq!(same_corner((1000, 100), 350, 500, Some(MAIN)), (850, 100));
        assert_eq!(same_corner((850, 100), 500, 350, Some(MAIN)), (1000, 100));
        // Compact (300) at the left edge: wider, so it is moved right.
        assert_eq!(same_corner((0, 300), 300, 500, Some(MAIN)), (0, 300));
        assert_eq!(same_corner((100, 300), 300, 500, Some(MAIN)), (0, 300));
        // Right edge on the screen's edge: it stays there.
        assert_eq!(same_corner((1620, 0), 300, 500, Some(MAIN)), (1420, 0));
        // A panel partly off the right edge comes back inside.
        assert_eq!(same_corner((1700, 0), 300, 350, Some(MAIN)), (1570, 0));
        // The top never moves here: that is fit_main's, with the new height.
        assert_eq!(same_corner((1570, 900), 350, 350, Some(MAIN)), (1570, 900));
        // On a second monitor left of the first.
        assert_eq!(same_corner((-400, 50), 350, 500, Some((-2560, 0, 0, 1400))), (-550, 50));
        // No monitor known: only the corner.
        assert_eq!(same_corner((10, 10), 350, 300, None), (60, 10));
    }

    #[test]
    fn nearest_corner_from_the_middle() {
        let rect = |x: i32, y: i32| (x, y, x + 350, y + 755);
        let c = |left, bottom| Corner { left, bottom };
        assert_eq!(nearest(rect(1554, 16), MAIN), Corner::TOP_RIGHT);
        assert_eq!(nearest(rect(0, 0), MAIN), c(true, false));
        assert_eq!(nearest(rect(1570, 265), MAIN), c(false, true));
        assert_eq!(nearest(rect(10, 265), MAIN), c(true, true));
        // A pill (130 × 42) exactly in the middle: right and top, as the
        // default place. One pixel off the middle: left and bottom.
        assert_eq!(nearest((895, 489, 1025, 531), MAIN), Corner::TOP_RIGHT);
        assert_eq!(nearest((894, 490, 1024, 532), MAIN), c(true, true));
        // The pill (130 × 42) on a second monitor left of the first: its own
        // work area, not the first one's.
        let left = (-2560, -200, 0, 1200);
        assert_eq!(nearest((-200, 1100, -70, 1142), left), c(false, true));
        assert_eq!(nearest((-2500, -150, -2370, -108), left), c(true, false));
    }

    #[test]
    fn corners_of_a_rectangle() {
        let r = (100, 50, 450, 805);
        let all = [
            (Corner::TOP_RIGHT, (450, 50)),
            (Corner { left: true, bottom: false }, (100, 50)),
            (Corner { left: false, bottom: true }, (450, 805)),
            (Corner { left: true, bottom: true }, (100, 805)),
        ];
        for (c, at) in all {
            assert_eq!(point(r, c), at, "{}", c.name());
            assert_eq!(top_left(at, (350, 755), c), (100, 50), "{}", c.name());
            let (x, y) = inside(at, c);
            assert!(x > r.0 && x < r.2 && y > r.1 && y < r.3, "{}", c.name());
        }
    }

    #[test]
    fn opens_from_the_corner_and_moves_only_to_fit() {
        // The pill touches the bottom-left corner: the panel's bottom-left
        // corner is there too, and it grows up and right.
        let c = Corner { left: true, bottom: true };
        assert_eq!(fit(top_left((0, 1020), PANEL, c), PANEL, MAIN), (0, 76));
        // Too low a pill for the panel above it: moved down to the top.
        assert_eq!(fit(top_left((0, 600), PANEL, c), PANEL, MAIN), (0, 0));
        // Bottom right, flush: nothing moves.
        let c = Corner { left: false, bottom: true };
        assert_eq!(fit(top_left((1920, 1020), PANEL, c), PANEL, MAIN), (1445, 76));
    }

    #[test]
    fn touches_every_edge() {
        // The visible panel goes right up to each edge of the work area.
        for at in [(0, 30), (1445, 30), (300, 0), (300, 76), (0, 0), (1445, 76)] {
            assert_eq!(fit(at, PANEL, MAIN), at);
        }
        // The pill too (its shadow is not part of its size).
        let pill = (130, 42);
        for at in [(0, 500), (1790, 500), (800, 0), (800, 978)] {
            assert_eq!(fit(at, pill, MAIN), at);
        }
        assert_eq!(fit((1795, 990), pill, MAIN), (1790, 978));
    }

    #[test]
    fn too_high_for_the_screen_keeps_the_header() {
        assert_eq!(fit((10, 300), (475, 944), (0, 40, 1366, 768)), (10, 40));
    }
}
