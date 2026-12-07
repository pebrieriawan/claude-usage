//! Tray icon: the widget's only button, as the panel and the pill
//! have none on the taskbar. A left click shows or hides the widget; the
//! right click's menu has "Show widget" and "Exit".

use tray_icon::menu::{Menu, MenuEvent, MenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

/// What the tray asks the window to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Left click: hide the widget if it shows, else show it.
    Toggle,
    /// "Show widget": show it as it was left (panel or pill), or bring it
    /// to the front. Also a second start of the exe.
    Show,
    Exit,
}

/// Creates the icon. `on_action` runs on the UI thread. Keep the returned
/// icon alive: dropping it removes it from the tray.
pub fn create(on_action: fn(Action)) -> Option<TrayIcon> {
    let menu = Menu::new();
    let show = MenuItem::new("Show widget", true, None);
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
            send(Action::Toggle);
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
    let pixels = logo_rgba(32)?;
    Icon::from_rgba(pixels.as_bytes().to_vec(), pixels.width(), pixels.height()).ok()
}

/// The logo at `size` × `size` pixels, RGBA.
fn logo_rgba(size: u32) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let svg = include_str!("../assets/logo.svg").replacen(
        r#"width="248" height="248""#,
        &format!(r#"width="{size}" height="{size}""#),
        1,
    );
    slint::Image::load_from_svg_data(svg.as_bytes()).ok()?.to_rgba8()
}

/// `assets/logo.ico`, the exe's icon (build.rs) and the installer's, is
/// made from `assets/logo.svg` here, the way the tray draws it. Run the
/// test with `WRITE_LOGO_ICO=1` to write it after the logo changed.
#[cfg(test)]
mod tests {
    use super::logo_rgba;

    /// Sizes Windows picks from: small icons at 100-250% scale, the Start
    /// menu and Settings, and 256 for large views.
    const SIZES: [u32; 8] = [16, 20, 24, 32, 40, 48, 64, 256];

    /// One image of the icon: a 32-bit DIB (bottom-up BGRA, then an empty AND
    /// mask) below 256 px, PNG at 256 px.
    fn image(size: u32) -> Vec<u8> {
        let px = logo_rgba(size).expect("logo drawn");
        assert_eq!((px.width(), px.height()), (size, size));
        let rgba = px.as_bytes();
        if size == 256 {
            let mut out = Vec::new();
            let mut enc = png::Encoder::new(&mut out, size, size);
            enc.set_color(png::ColorType::Rgba);
            enc.set_depth(png::BitDepth::Eight);
            enc.write_header().unwrap().write_image_data(rgba).unwrap();
            return out;
        }
        let mask_row = size.div_ceil(32) * 4;
        let mut out = Vec::new();
        for v in [40u32, size, size * 2] {
            out.extend_from_slice(&v.to_le_bytes());
        }
        out.extend_from_slice(&1u16.to_le_bytes());
        out.extend_from_slice(&32u16.to_le_bytes());
        out.extend_from_slice(&0u32.to_le_bytes());
        out.extend_from_slice(&(size * size * 4 + mask_row * size).to_le_bytes());
        out.extend_from_slice(&[0; 16]);
        for y in (0..size).rev() {
            for x in 0..size {
                let i = ((y * size + x) * 4) as usize;
                out.extend_from_slice(&[rgba[i + 2], rgba[i + 1], rgba[i], rgba[i + 3]]);
            }
        }
        out.extend(std::iter::repeat_n(0u8, (mask_row * size) as usize));
        out
    }

    fn ico() -> Vec<u8> {
        let images: Vec<(u32, Vec<u8>)> = SIZES.iter().map(|&s| (s, image(s))).collect();
        let mut out = Vec::new();
        out.extend_from_slice(&[0, 0, 1, 0]);
        out.extend_from_slice(&(images.len() as u16).to_le_bytes());
        let mut offset = 6 + 16 * images.len() as u32;
        for (size, data) in &images {
            let side = if *size >= 256 { 0 } else { *size as u8 };
            out.extend_from_slice(&[side, side, 0, 0]);
            out.extend_from_slice(&1u16.to_le_bytes());
            out.extend_from_slice(&32u16.to_le_bytes());
            out.extend_from_slice(&(data.len() as u32).to_le_bytes());
            out.extend_from_slice(&offset.to_le_bytes());
            offset += data.len() as u32;
        }
        for (_, data) in &images {
            out.extend_from_slice(data);
        }
        out
    }

    #[test]
    fn logo_ico_is_the_logo() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/assets/logo.ico");
        let want = ico();
        if std::env::var_os("WRITE_LOGO_ICO").is_some() {
            std::fs::write(path, &want).unwrap();
        }
        let have = std::fs::read(path).unwrap_or_default();
        assert!(have == want, "assets/logo.ico is not assets/logo.svg: run this test with WRITE_LOGO_ICO=1");
    }
}
