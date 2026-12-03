//! Tray icon with Show and Exit. A left click also shows the window.

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the tray asks the window to do.
#[derive(Clone, Copy)]
pub enum Action {
    Show,
    Exit,
}

/// Creates the icon. `on_action` runs on the UI thread. Keep the returned
/// icon alive: dropping it removes it from the tray.
pub fn create(on_action: fn(Action)) -> Option<TrayIcon> {
    let menu = Menu::new();
    let show = MenuItem::new("Show", true, None);
    let exit = MenuItem::new("Exit", true, None);
    menu.append_items(&[&show, &exit]).ok()?;
    let (show_id, exit_id) = (show.id().clone(), exit.id().clone());

    // Both handlers run inside the tray's window procedure; leave it before
    // touching the window.
    let send = move |a: Action| {
        let _ = slint::invoke_from_event_loop(move || on_action(a));
    };
    MenuEvent::set_event_handler(Some(std::sync::Arc::new(move |e: MenuEvent| {
        if e.id == show_id {
            send(Action::Show);
        } else if e.id == exit_id {
            send(Action::Exit);
        }
    })));
    TrayIconEvent::set_event_handler(Some(move |e: TrayIconEvent| {
        if let TrayIconEvent::Click {
            button: MouseButton::Left,
            button_state: MouseButtonState::Up,
            ..
        } = e
        {
            send(Action::Show);
        }
    }));

    TrayIconBuilder::new()
        .with_tooltip("Claude Usage")
        .with_icon(icon()?)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .build()
        .ok()
}

/// The logo, drawn at 32 × 32 pixels.
fn icon() -> Option<Icon> {
    let svg = include_str!("../assets/logo.svg").replacen(
        r#"width="248" height="248""#,
        r#"width="32" height="32""#,
        1,
    );
    let pixels = slint::Image::load_from_svg_data(svg.as_bytes())
        .ok()?
        .to_rgba8()?;
    Icon::from_rgba(pixels.as_bytes().to_vec(), pixels.width(), pixels.height()).ok()
}
