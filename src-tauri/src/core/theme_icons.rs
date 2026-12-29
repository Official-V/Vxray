use tauri::image::Image;
use tauri::Manager;

pub const MAIN_TRAY_ID: &str = "main-tray";

pub const VALID_THEMES: &[&str] = &[
    "dark",
    "light",
    "silver-steel",
    "carbon",
    "crimson",
    "oxblood",
    "phthalo",
    "viridian",
    "petrol",
    "prussian",
    "cobalt",
    "amethyst",
    "sakura",
    "blush",
    "mauve-taupe",
];

pub fn normalize_theme_id(raw: &str) -> &'static str {
    let trimmed = raw.trim();
    for &id in VALID_THEMES {
        if id == trimmed {
            return id;
        }
    }
    "dark"
}

pub fn theme_icon_bytes(theme: &str) -> &'static [u8] {
    match normalize_theme_id(theme) {
        "dark" => include_bytes!("../../icons/themes/dark.png"),
        "light" => include_bytes!("../../icons/themes/light.png"),
        "silver-steel" => include_bytes!("../../icons/themes/silver-steel.png"),
        "carbon" => include_bytes!("../../icons/themes/carbon.png"),
        "crimson" => include_bytes!("../../icons/themes/crimson.png"),
        "oxblood" => include_bytes!("../../icons/themes/oxblood.png"),
        "phthalo" => include_bytes!("../../icons/themes/phthalo.png"),
        "viridian" => include_bytes!("../../icons/themes/viridian.png"),
        "petrol" => include_bytes!("../../icons/themes/petrol.png"),
        "prussian" => include_bytes!("../../icons/themes/prussian.png"),
        "cobalt" => include_bytes!("../../icons/themes/cobalt.png"),
        "amethyst" => include_bytes!("../../icons/themes/amethyst.png"),
        "sakura" => include_bytes!("../../icons/themes/sakura.png"),
        "blush" => include_bytes!("../../icons/themes/blush.png"),
        "mauve-taupe" => include_bytes!("../../icons/themes/mauve-taupe.png"),
        _ => include_bytes!("../../icons/themes/dark.png"),
    }
}

pub fn load_theme_icon(theme: &str) -> Result<Image<'static>, String> {
    Image::from_bytes(theme_icon_bytes(theme))
        .map(|img| img.to_owned())
        .map_err(|e| format!("Failed to decode theme icon '{}': {}", theme, e))
}

/// Applies the active theme's custom V^X icon to BOTH the live main window (taskbar / Alt+Tab)
/// and the live system tray icon (`main-tray`).
pub fn apply_theme_icon(app: &tauri::AppHandle, theme: &str) {
    let Ok(icon) = load_theme_icon(theme) else {
        return;
    };

    if let Some(main_win) = app.get_webview_window("main") {
        let _ = main_win.set_icon(icon.clone());
    }

    if let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) {
        let _ = tray.set_icon(Some(icon));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fifteen_theme_icons_decode_as_valid_128x128_rgba() {
        assert_eq!(VALID_THEMES.len(), 15);
        for &id in VALID_THEMES {
            let img = load_theme_icon(id).unwrap_or_else(|e| panic!("{} failed: {}", id, e));
            assert_eq!(img.width(), 128, "width mismatch for {}", id);
            assert_eq!(img.height(), 128, "height mismatch for {}", id);
            assert_eq!(img.rgba().len(), 128 * 128 * 4, "rgba len mismatch for {}", id);
        }
    }

    #[test]
    fn normalize_theme_id_falls_back_cleanly_to_dark() {
        assert_eq!(normalize_theme_id("petrol"), "petrol");
        assert_eq!(normalize_theme_id("silver-steel"), "silver-steel");
        assert_eq!(normalize_theme_id("unknown-garbage"), "dark");
    }
}
