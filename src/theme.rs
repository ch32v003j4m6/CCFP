//! Colours and metrics of the Ubuntu desktop (Yaru): rounded controls,
//! the accent colour of the system, Ubuntu Sans, in a light and a dark
//! variant that follow the system's colour scheme
//! (`org.freedesktop.appearance color-scheme`, read by GPUI) while the
//! program runs.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};

use gpui::{Hsla, Rgba, WindowAppearance, rgb, rgba};

/// Body text (about 10 pt).
pub const TEXT: f32 = 13.0;
pub const SMALL: f32 = 12.0;
/// Height of an edit / combo row.
pub const ROW_H: f32 = 26.0;
/// Corner radius of buttons, entries and combos.
pub const RADIUS: f32 = 6.0;
/// The font when the desktop's one cannot be read.
pub const FONT: &str = "Ubuntu Sans";

static DARK: AtomicBool = AtomicBool::new(false);
/// Ubuntu orange until the desktop's accent is known.
static ACCENT: AtomicU32 = AtomicU32::new(0xE95420);

/// Follows the window's appearance; true when the palette changed.
pub fn set_appearance(appearance: WindowAppearance) -> bool {
    let dark = matches!(
        appearance,
        WindowAppearance::Dark | WindowAppearance::VibrantDark
    );
    DARK.swap(dark, Ordering::Relaxed) != dark
}

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}

/// The Yaru colour of a GNOME accent name (`org.gnome.desktop.interface
/// accent-color`) or of the accent part of a Yaru theme name.
pub fn accent_by_name(name: &str) -> Option<u32> {
    Some(match name {
        "orange" | "default" | "" => 0xE95420,
        "blue" => 0x0073E5,
        "teal" | "prussiangreen" => 0x308280,
        "green" | "viridian" => 0x03875B,
        "olive" => 0x4B8501,
        "yellow" => 0xC88800,
        "red" => 0xDA3450,
        "pink" | "magenta" => 0xB34CB3,
        "purple" => 0x7764D8,
        "slate" | "sage" => 0x657B69,
        "bark" => 0x787859,
        _ => return None,
    })
}

/// Reads the desktop's accent colour (GNOME 47+ `accent-color`, or the
/// accent of the Yaru theme name like `Yaru-blue-dark`).
pub fn read_accent() {
    let get = |key: &str| -> Option<String> {
        let out = std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", key])
            .output()
            .ok()?;
        out.status.success().then(|| {
            String::from_utf8_lossy(&out.stdout)
                .trim()
                .trim_matches('\'')
                .to_string()
        })
    };
    let from_theme = get("gtk-theme").and_then(|t| {
        let t = t.strip_prefix("Yaru")?;
        let part = t
            .trim_start_matches('-')
            .trim_end_matches("dark")
            .trim_end_matches('-');
        accent_by_name(part)
    });
    let accent = from_theme.or_else(|| get("accent-color").and_then(|a| accent_by_name(&a)));
    if let Some(a) = accent {
        ACCENT.store(a, Ordering::Relaxed);
    }
}

/// The family of the desktop's interface font (`Ubuntu Sans 11`).
pub fn desktop_font() -> Option<String> {
    let out = std::process::Command::new("gsettings")
        .args(["get", "org.gnome.desktop.interface", "font-name"])
        .output()
        .ok()?;
    let name = String::from_utf8_lossy(&out.stdout)
        .trim()
        .trim_matches('\'')
        .to_string();
    let family = name
        .rsplit_once(' ')
        .filter(|(_, size)| size.parse::<f32>().is_ok())
        .map(|(f, _)| f.to_string())
        .unwrap_or(name);
    (!family.is_empty()).then_some(family)
}

/// `light` or `dark` (RGB).
fn c(light: u32, dark: u32) -> Hsla {
    let x: Rgba = rgb(if is_dark() { dark } else { light });
    x.into()
}

/// `light` or `dark` (RGBA).
fn ca(light: u32, dark: u32) -> Hsla {
    let x: Rgba = rgba(if is_dark() { dark } else { light });
    x.into()
}

/// The window background.
pub fn face() -> Hsla {
    c(0xfafafa, 0x2c2c2c)
}
/// Entries, lists, the status field.
pub fn field() -> Hsla {
    c(0xffffff, 0x1f1f1f)
}
/// Insensitive entries.
pub fn field_disabled() -> Hsla {
    c(0xf2f2f2, 0x272727)
}
pub fn border() -> Hsla {
    c(0xcdcdcd, 0x1b1b1b)
}
/// Frames and separators.
pub fn light_border() -> Hsla {
    c(0xdedede, 0x3c3c3c)
}
pub fn text() -> Hsla {
    c(0x3d3d3d, 0xf7f7f7)
}
pub fn grey_text() -> Hsla {
    c(0xa0a0a0, 0x7f7f7f)
}
/// Column titles and group titles.
pub fn dim_text() -> Hsla {
    c(0x6f6f6f, 0xb5b5b5)
}
pub fn accent() -> Hsla {
    let x: Rgba = rgb(ACCENT.load(Ordering::Relaxed));
    x.into()
}
pub fn accent_text() -> Hsla {
    c(0xffffff, 0xffffff)
}
pub fn selected() -> Hsla {
    accent()
}
pub fn selected_text() -> Hsla {
    accent_text()
}
pub fn selection() -> Hsla {
    let mut a = accent();
    a.a = 0.35;
    a
}
/// Hover over list rows and menu items.
pub fn hover() -> Hsla {
    ca(0x0000000d, 0xffffff12)
}
/// Push buttons and combos: rest, hover, pressed.
pub fn button() -> Hsla {
    c(0xebebeb, 0x404040)
}
pub fn button_hover() -> Hsla {
    c(0xe0e0e0, 0x4a4a4a)
}
pub fn button_pressed() -> Hsla {
    c(0xd2d2d2, 0x555555)
}
pub fn button_disabled() -> Hsla {
    c(0xf2f2f2, 0x353535)
}
/// Check box and radio button frames.
pub fn check_border() -> Hsla {
    c(0xb6b6b6, 0x6a6a6a)
}
/// The status field of a failure (Ubuntu red, white text).
pub fn error_bg() -> Hsla {
    c(0xc7162b, 0xc01c28)
}
/// The "connected" dot of the status bar (GNOME green).
pub fn success() -> Hsla {
    c(0x26a269, 0x2ec27e)
}
/// The "no access" dot of the status bar (GNOME yellow).
pub fn warning() -> Hsla {
    c(0xe5a50a, 0xf6d32d)
}
/// The popovers of combos and menus.
pub fn popover() -> Hsla {
    c(0xffffff, 0x383838)
}
/// Tooltips: dark in both variants, like GNOME's.
pub fn tooltip() -> Hsla {
    ca(0x000000e0, 0x000000e6)
}
pub fn tooltip_text() -> Hsla {
    c(0xffffff, 0xffffff)
}
/// The layer under a dialog.
pub fn backdrop() -> Hsla {
    ca(0x00000030, 0x00000060)
}

/// Window frame and title bar (client-side decorations).
pub fn window_border() -> Hsla {
    c(0xc0c0c0, 0x111111)
}
pub fn title_bar() -> Hsla {
    c(0xebebeb, 0x303030)
}
pub fn title_bar_border() -> Hsla {
    c(0xd6d6d6, 0x1f1f1f)
}
/// Round title bar buttons: rest, hover, pressed.
pub fn title_button() -> [Hsla; 3] {
    if is_dark() {
        [ca(0, 0xffffff1a), ca(0, 0xffffff30), ca(0, 0xffffff4a)]
    } else {
        [ca(0x0000000f, 0), ca(0x00000024, 0), ca(0x00000040, 0)]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accents() {
        assert_eq!(accent_by_name("blue"), Some(0x0073E5));
        assert_eq!(accent_by_name("orange"), Some(0xE95420));
        assert_eq!(accent_by_name("nope"), None);
    }
}
