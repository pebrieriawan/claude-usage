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

/// The tray's icon: the logo without a background, not the
/// exe's icon. Group 2 of the exe's resources (build.rs, `assets/logo.ico`),
/// so Windows picks 16, 20, 24 or 32 px for the screen's scale. Without it
/// (a build without resources), the logo drawn at 32 px.
fn icon() -> Option<Icon> {
    if let Ok(icon) = Icon::from_resource(TRAY_ICON, None) {
        return Some(icon);
    }
    let pixels = svg_rgba(include_str!("../assets/logo.svg"), 32)?;
    Icon::from_rgba(pixels.as_bytes().to_vec(), pixels.width(), pixels.height()).ok()
}

/// Resource id of the tray's icon group in claude-usage.exe (build.rs).
const TRAY_ICON: u16 = 2;

/// An SVG of this folder at `size` × `size` pixels, RGBA. Its first
/// `width` and `height` are replaced.
fn svg_rgba(svg: &str, size: u32) -> Option<slint::SharedPixelBuffer<slint::Rgba8Pixel>> {
    let start = svg.find(r#"width=""#)?;
    let end = start + svg[start..].find(r#"" height=""#)? + r#"" height=""#.len();
    let end = end + svg[end..].find('"')? + 1;
    let svg = format!(r#"{}width="{size}" height="{size}"{}"#, &svg[..start], &svg[end..]);
    slint::Image::load_from_svg_data(svg.as_bytes()).ok()?.to_rgba8()
}

/// The icons build.rs puts into the exes are made here from the SVGs, the way
/// the tray draws them (Slint's renderer, no other crate). Run the tests with
/// `WRITE_ICONS=1` to write them again after an SVG changed.
///
/// - `assets/app.ico`: the app's icon on its cream square:
///   the exes (Start menu, Settings → Apps, Task
///   Manager, Explorer) and the installer. 16, 20 and 24 px from
///   `app-icon-small.svg` (the logo at 80 %, to stay readable), 32 to 256 px
///   from `app-icon.svg` (64 %).
/// - `assets/logo.ico`: the logo alone, for the tray at 100 to 200 %.
#[cfg(test)]
mod tests {
    use super::svg_rgba;

    const APP: &str = include_str!("../assets/app-icon.svg");
    const APP_SMALL: &str = include_str!("../assets/app-icon-small.svg");
    const LOGO: &str = include_str!("../assets/logo.svg");

    /// One image of the icon: a 32-bit DIB (bottom-up BGRA, then an empty AND
    /// mask) below 256 px, PNG at 256 px.
    fn image(svg: &str, size: u32) -> Vec<u8> {
        let px = svg_rgba(svg, size).expect("icon drawn");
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

    /// An .ico file of these images: each SVG at its sizes.
    fn ico(parts: &[(&str, &[u32])]) -> Vec<u8> {
        let images: Vec<(u32, Vec<u8>)> = parts
            .iter()
            .flat_map(|(svg, sizes)| sizes.iter().map(move |&s| (s, image(svg, s))))
            .collect();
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

    fn same_as_file(name: &str, want: Vec<u8>) {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("assets").join(name);
        if std::env::var_os("WRITE_ICONS").is_some() {
            std::fs::write(&path, &want).unwrap();
        }
        let have = std::fs::read(&path).unwrap_or_default();
        assert!(have == want, "assets/{name} is not made from its SVGs: run this test with WRITE_ICONS=1");
    }

    #[test]
    fn app_ico_is_the_app_icon() {
        same_as_file("app.ico", ico(&[(APP_SMALL, &[16, 20, 24]), (APP, &[32, 40, 48, 64, 256])]));
    }

    #[test]
    fn logo_ico_is_the_logo() {
        same_as_file("logo.ico", ico(&[(LOGO, &[16, 20, 24, 32])]));
    }

    #[test]
    fn svgs_get_their_size() {
        for (svg, size) in [(APP, 40), (APP_SMALL, 20), (LOGO, 24)] {
            let px = svg_rgba(svg, size).unwrap();
            assert_eq!((px.width(), px.height()), (size, size));
        }
        // The app icon is the design's: cream square, logo in the middle.
        let px = svg_rgba(APP, 64).unwrap();
        let at = |x: usize, y: usize| px.as_slice()[y * 64 + x];
        let cream = at(32, 6);
        assert_eq!((cream.r, cream.g, cream.b, cream.a), (0xF0, 0xEE, 0xE6, 255));
        let corner = at(0, 0);
        assert_eq!(corner.a, 0);
    }
}
