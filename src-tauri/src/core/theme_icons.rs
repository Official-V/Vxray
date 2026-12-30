use std::path::PathBuf;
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

/// Returns the bundled 9-resolution (16..256px) multi-DPI `.ico` bytes for the given theme.
pub fn theme_ico_bytes(theme: &str) -> &'static [u8] {
    match normalize_theme_id(theme) {
        "dark" => include_bytes!("../../icons/themes/dark.ico"),
        "light" => include_bytes!("../../icons/themes/light.ico"),
        "silver-steel" => include_bytes!("../../icons/themes/silver-steel.ico"),
        "carbon" => include_bytes!("../../icons/themes/carbon.ico"),
        "crimson" => include_bytes!("../../icons/themes/crimson.ico"),
        "oxblood" => include_bytes!("../../icons/themes/oxblood.ico"),
        "phthalo" => include_bytes!("../../icons/themes/phthalo.ico"),
        "viridian" => include_bytes!("../../icons/themes/viridian.ico"),
        "petrol" => include_bytes!("../../icons/themes/petrol.ico"),
        "prussian" => include_bytes!("../../icons/themes/prussian.ico"),
        "cobalt" => include_bytes!("../../icons/themes/cobalt.ico"),
        "amethyst" => include_bytes!("../../icons/themes/amethyst.ico"),
        "sakura" => include_bytes!("../../icons/themes/sakura.ico"),
        "blush" => include_bytes!("../../icons/themes/blush.ico"),
        "mauve-taupe" => include_bytes!("../../icons/themes/mauve-taupe.ico"),
        _ => include_bytes!("../../icons/themes/dark.ico"),
    }
}

/// Extracts the best-matching PNG frame from a multi-resolution PNG-in-ICO container.
/// Picks an exact size match first, otherwise the smallest frame >= `preferred_size`,
/// otherwise the largest available frame.
pub fn extract_ico_png_frame(ico: &[u8], preferred_size: u32) -> Option<&[u8]> {
    if ico.len() < 6 {
        return None;
    }
    let count = u16::from_le_bytes([ico[4], ico[5]]) as usize;
    if count == 0 || ico.len() < 6 + count * 16 {
        return None;
    }

    let mut frames: Vec<(u32, &[u8])> = Vec::with_capacity(count);
    for i in 0..count {
        let base = 6 + i * 16;
        let w = if ico[base] == 0 { 256 } else { ico[base] as u32 };
        let size = u32::from_le_bytes([ico[base + 8], ico[base + 9], ico[base + 10], ico[base + 11]]) as usize;
        let offset = u32::from_le_bytes([ico[base + 12], ico[base + 13], ico[base + 14], ico[base + 15]]) as usize;
        let end = offset.checked_add(size)?;
        if end <= ico.len() && size >= 8 && &ico[offset..offset + 8] == b"\x89PNG\r\n\x1a\n" {
            frames.push((w, &ico[offset..end]));
        }
    }
    if frames.is_empty() {
        return None;
    }

    if let Some((_, exact)) = frames.iter().find(|(w, _)| *w == preferred_size) {
        return Some(*exact);
    }
    if let Some((_, ge)) = frames
        .iter()
        .filter(|(w, _)| *w >= preferred_size)
        .min_by_key(|(w, _)| *w)
    {
        return Some(*ge);
    }
    frames.iter().max_by_key(|(w, _)| *w).map(|(_, b)| *b)
}

pub fn load_theme_icon_for_size(theme: &str, preferred_size: u32) -> Result<Image<'static>, String> {
    let ico = theme_ico_bytes(theme);
    let png = extract_ico_png_frame(ico, preferred_size)
        .ok_or_else(|| format!("No PNG frame for theme '{}' (size {})", theme, preferred_size))?;
    Image::from_bytes(png)
        .map(|img| img.to_owned())
        .map_err(|e| format!("Failed to decode theme icon '{}': {}", theme, e))
}

/// Loads the exact OS-DPI system tray icon frame (16px @ 100%, 20px @ 125%, 24px @ 150%, 32px @ 200%).
pub fn load_tray_theme_icon(theme: &str) -> Result<Image<'static>, String> {
    #[cfg(windows)]
    let target = unsafe {
        let sm = windows_sys::Win32::UI::WindowsAndMessaging::GetSystemMetrics(
            windows_sys::Win32::UI::WindowsAndMessaging::SM_CXSMICON,
        );
        if sm > 0 { sm as u32 } else { 32 }
    };
    #[cfg(not(windows))]
    let target = 32u32;

    load_theme_icon_for_size(theme, target)
}

/// Writes the theme's unique multi-DPI `.ico` file under `%APPDATA%\Vxray\icons\vxray-<theme>-hd.ico`.
/// Each theme has its own filename (and `-hd` suffix to bust any cached legacy 1-frame icon)
/// so Windows Explorer always loads the exact native multi-DPI frames immediately.
pub fn ensure_theme_ico_file(theme: &str) -> Result<PathBuf, String> {
    let id = normalize_theme_id(theme);
    let mut dir = dirs::config_dir().ok_or_else(|| "No config directory found".to_string())?;
    dir.push("Vxray");
    dir.push("icons");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;

    // Clean up legacy single-resolution `vxray-<theme>.ico` files so only HD multi-DPI icons remain.
    if let Ok(entries) = std::fs::read_dir(&dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if name.starts_with("vxray-") && name.ends_with(".ico") && !name.ends_with("-hd.ico") {
                    let _ = std::fs::remove_file(&p);
                }
            }
        }
    }

    let ico_path = dir.join(format!("vxray-{}-hd.ico", id));
    let ico_bytes = theme_ico_bytes(id);

    let needs_write = match std::fs::read(&ico_path) {
        Ok(existing) => existing != ico_bytes,
        Err(_) => true,
    };

    if needs_write {
        let tmp_path = dir.join(format!("vxray-{}-hd.ico.tmp", id));
        std::fs::write(&tmp_path, ico_bytes).map_err(|e| e.to_string())?;
        if let Err(_) = std::fs::rename(&tmp_path, &ico_path) {
            let _ = std::fs::write(&ico_path, ico_bytes);
            let _ = std::fs::remove_file(&tmp_path);
        }
    }

    Ok(ico_path)
}

/// Applies the active theme's native multi-DPI `V^X` icon to:
/// 1. Live main window (Taskbar & Alt+Tab via Win32 `LoadImageW` at exact OS `SM_CXICON` / `SM_CXSMICON`)
/// 2. Live system tray icon (`main-tray` at exact OS `SM_CXSMICON` DPI frame)
/// 3. Windows Desktop, Start Menu, and Pinned Taskbar `.lnk` shortcuts (background thread)
pub fn apply_theme_icon(app: &tauri::AppHandle, theme: &str) {
    let id = normalize_theme_id(theme);

    #[cfg(windows)]
    {
        if let Ok(ico_path) = ensure_theme_ico_file(id) {
            if let Some(main_win) = app.get_webview_window("main") {
                win_shortcuts::apply_native_window_ico(&main_win, &ico_path);
            }
        }
    }

    #[cfg(not(windows))]
    {
        if let Ok(win_icon) = load_theme_icon_for_size(id, 128) {
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.set_icon(win_icon);
            }
        }
    }

    if let Ok(tray_icon) = load_tray_theme_icon(id) {
        if let Some(tray) = app.tray_by_id(MAIN_TRAY_ID) {
            let _ = tray.set_icon(Some(tray_icon));
        }
    }

    #[cfg(windows)]
    {
        let theme_id = id.to_string();
        std::thread::spawn(move || {
            win_shortcuts::sync_windows_shortcuts_for_theme(&theme_id);
        });
    }
}

/// Applies the startup window native multi-DPI `.ico` and syncs Windows shortcuts in the background.
pub fn apply_startup_window_and_shortcuts(app: &tauri::AppHandle, theme: &str) {
    let id = normalize_theme_id(theme);

    #[cfg(windows)]
    {
        if let Ok(ico_path) = ensure_theme_ico_file(id) {
            if let Some(main_win) = app.get_webview_window("main") {
                win_shortcuts::apply_native_window_ico(&main_win, &ico_path);
            }
        }
        let theme_id = id.to_string();
        std::thread::spawn(move || {
            win_shortcuts::sync_windows_shortcuts_for_theme(&theme_id);
        });
    }

    #[cfg(not(windows))]
    {
        if let Ok(win_icon) = load_theme_icon_for_size(id, 128) {
            if let Some(main_win) = app.get_webview_window("main") {
                let _ = main_win.set_icon(win_icon);
            }
        }
    }
}

#[cfg(windows)]
mod win_shortcuts {
    use std::collections::HashSet;
    use std::ffi::{c_void, OsStr, OsString};
    use std::os::windows::ffi::{OsStrExt, OsStringExt};
    use std::path::{Path, PathBuf};
    use std::sync::Mutex;

    use windows_sys::core::GUID;
    use windows_sys::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    };
    use windows_sys::Win32::UI::Shell::{
        SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNE_UPDATEDIR, SHCNE_UPDATEITEM, SHCNF_IDLIST,
        SHCNF_PATHW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        DestroyIcon, GetSystemMetrics, LoadImageW, SendMessageW, ICON_BIG, ICON_SMALL, IMAGE_ICON,
        LR_LOADFROMFILE, SM_CXICON, SM_CXSMICON, SM_CYICON, SM_CYSMICON, WM_SETICON,
    };

    static SHORTCUT_SYNC_LOCK: Mutex<()> = Mutex::new(());
    static ACTIVE_HICONS: Mutex<(isize, isize)> = Mutex::new((0, 0));

    /// Loads exact OS-DPI `ICON_BIG` (Taskbar/Alt+Tab) and `ICON_SMALL` handles directly from our
    /// 9-frame multi-resolution `.ico` file so Windows renders 1:1 native sharpness with zero blur.
    pub(super) fn apply_native_window_ico(window: &tauri::WebviewWindow, ico_path: &Path) {
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        let hwnd_raw = hwnd.0 as isize;
        let wide = to_wide(ico_path.as_os_str());

        unsafe {
            let big_w = GetSystemMetrics(SM_CXICON).max(32);
            let big_h = GetSystemMetrics(SM_CYICON).max(32);
            let sm_w = GetSystemMetrics(SM_CXSMICON).max(16);
            let sm_h = GetSystemMetrics(SM_CYSMICON).max(16);

            let h_big = LoadImageW(0, wide.as_ptr(), IMAGE_ICON, big_w, big_h, LR_LOADFROMFILE) as isize;
            let h_small = LoadImageW(0, wide.as_ptr(), IMAGE_ICON, sm_w, sm_h, LR_LOADFROMFILE) as isize;

            if h_big != 0 {
                SendMessageW(hwnd_raw, WM_SETICON, ICON_BIG as usize, h_big);
            }
            if h_small != 0 {
                SendMessageW(hwnd_raw, WM_SETICON, ICON_SMALL as usize, h_small);
            }

            if let Ok(mut prev) = ACTIVE_HICONS.lock() {
                let (old_big, old_small) = *prev;
                if h_big != 0 {
                    prev.0 = h_big;
                    if old_big != 0 {
                        DestroyIcon(old_big);
                    }
                }
                if h_small != 0 {
                    prev.1 = h_small;
                    if old_small != 0 {
                        DestroyIcon(old_small);
                    }
                }
            }
        }
    }

    const CLSID_SHELL_LINK: GUID = GUID {
        data1: 0x00021401,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    const IID_ISHELL_LINK_W: GUID = GUID {
        data1: 0x000214F9,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    const IID_IPERSIST_FILE: GUID = GUID {
        data1: 0x0000010B,
        data2: 0x0000,
        data3: 0x0000,
        data4: [0xC0, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x46],
    };

    const STGM_READ: u32 = 0x0000_0000;
    const STGM_READWRITE: u32 = 0x0000_0002;
    const SLGP_RAWPATH: u32 = 0x0004;

    #[repr(C)]
    struct IShellLinkW {
        lp_vtbl: *const IShellLinkWVtbl,
    }

    #[repr(C)]
    struct IShellLinkWVtbl {
        query_interface: unsafe extern "system" fn(*mut IShellLinkW, *const GUID, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut IShellLinkW) -> u32,
        release: unsafe extern "system" fn(*mut IShellLinkW) -> u32,
        get_path: unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32, *mut c_void, u32) -> i32,
        _get_id_list: *const c_void,
        _set_id_list: *const c_void,
        _get_description: *const c_void,
        _set_description: *const c_void,
        _get_working_directory: *const c_void,
        _set_working_directory: *const c_void,
        _get_arguments: *const c_void,
        _set_arguments: *const c_void,
        _get_hotkey: *const c_void,
        _set_hotkey: *const c_void,
        _get_show_cmd: *const c_void,
        _set_show_cmd: *const c_void,
        get_icon_location: unsafe extern "system" fn(*mut IShellLinkW, *mut u16, i32, *mut i32) -> i32,
        set_icon_location: unsafe extern "system" fn(*mut IShellLinkW, *const u16, i32) -> i32,
        _set_relative_path: *const c_void,
        _resolve: *const c_void,
        set_path: unsafe extern "system" fn(*mut IShellLinkW, *const u16) -> i32,
    }

    #[repr(C)]
    struct IPersistFile {
        lp_vtbl: *const IPersistFileVtbl,
    }

    #[repr(C)]
    struct IPersistFileVtbl {
        query_interface: unsafe extern "system" fn(*mut IPersistFile, *const GUID, *mut *mut c_void) -> i32,
        add_ref: unsafe extern "system" fn(*mut IPersistFile) -> u32,
        release: unsafe extern "system" fn(*mut IPersistFile) -> u32,
        _get_class_id: *const c_void,
        _is_dirty: *const c_void,
        load: unsafe extern "system" fn(*mut IPersistFile, *const u16, u32) -> i32,
        save: unsafe extern "system" fn(*mut IPersistFile, *const u16, i32) -> i32,
        _save_completed: *const c_void,
        _get_cur_file: *const c_void,
    }

    fn to_wide(s: &OsStr) -> Vec<u16> {
        s.encode_wide().chain(std::iter::once(0)).collect()
    }

    fn from_wide_buf(buf: &[u16]) -> String {
        let len = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        OsString::from_wide(&buf[..len]).to_string_lossy().into_owned()
    }

    fn is_vxray_shortcut_target(target_path: &str, current_exe_lower: &str) -> bool {
        let lower = target_path.trim().to_ascii_lowercase();
        if lower.is_empty() {
            return false;
        }
        if !current_exe_lower.is_empty() && lower == current_exe_lower {
            return true;
        }
        let file_name = Path::new(&lower)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("");
        file_name == "vxray-rust.exe" || file_name == "vxray.exe"
    }

    /// Updates a single `.lnk` shortcut's icon if it targets Vxray and does not already point
    /// to `ico_path`. Returns `Ok(true)` if modified, `Ok(false)` if untouched.
    pub(super) fn update_shortcut_icon_at_path(
        lnk_path: &Path,
        ico_path: &Path,
        current_exe_lower: &str,
        require_vxray_target: bool,
    ) -> Result<bool, String> {
        let lnk_wide = to_wide(lnk_path.as_os_str());
        let ico_wide = to_wide(ico_path.as_os_str());
        let ico_str = ico_path.to_string_lossy();

        unsafe {
            let mut sl_ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl_ptr,
            );
            if hr < 0 || sl_ptr.is_null() {
                return Err(format!("CoCreateInstance(IShellLinkW) failed: 0x{:08x}", hr));
            }
            let sl = sl_ptr as *mut IShellLinkW;

            let mut pf_ptr: *mut c_void = std::ptr::null_mut();
            let hr_qi = ((*(*sl).lp_vtbl).query_interface)(sl, &IID_IPERSIST_FILE, &mut pf_ptr);
            if hr_qi < 0 || pf_ptr.is_null() {
                ((*(*sl).lp_vtbl).release)(sl);
                return Err(format!("QueryInterface(IPersistFile) failed: 0x{:08x}", hr_qi));
            }
            let pf = pf_ptr as *mut IPersistFile;

            let res = (|| -> Result<bool, String> {
                let hr_load = ((*(*pf).lp_vtbl).load)(pf, lnk_wide.as_ptr(), STGM_READ);
                if hr_load < 0 {
                    return Ok(false);
                }

                if require_vxray_target {
                    let mut target_buf = [0u16; 1024];
                    let _ = ((*(*sl).lp_vtbl).get_path)(
                        sl,
                        target_buf.as_mut_ptr(),
                        target_buf.len() as i32,
                        std::ptr::null_mut(),
                        SLGP_RAWPATH,
                    );
                    let target_str = from_wide_buf(&target_buf);
                    if !is_vxray_shortcut_target(&target_str, current_exe_lower) {
                        return Ok(false);
                    }
                }

                let mut cur_icon_buf = [0u16; 1024];
                let mut cur_icon_idx: i32 = 0;
                let hr_gi = ((*(*sl).lp_vtbl).get_icon_location)(
                    sl,
                    cur_icon_buf.as_mut_ptr(),
                    cur_icon_buf.len() as i32,
                    &mut cur_icon_idx,
                );
                if hr_gi >= 0 {
                    let cur_icon_str = from_wide_buf(&cur_icon_buf);
                    if cur_icon_idx == 0 && cur_icon_str.eq_ignore_ascii_case(&ico_str) {
                        return Ok(false);
                    }
                }

                let hr_rw = ((*(*pf).lp_vtbl).load)(pf, lnk_wide.as_ptr(), STGM_READWRITE);
                if hr_rw < 0 {
                    return Ok(false);
                }
                let hr_set = ((*(*sl).lp_vtbl).set_icon_location)(sl, ico_wide.as_ptr(), 0);
                if hr_set < 0 {
                    return Err(format!("SetIconLocation failed: 0x{:08x}", hr_set));
                }
                let hr_save = ((*(*pf).lp_vtbl).save)(pf, lnk_wide.as_ptr(), 1);
                if hr_save < 0 {
                    return Ok(false);
                }
                Ok(true)
            })();

            ((*(*pf).lp_vtbl).release)(pf);
            ((*(*sl).lp_vtbl).release)(sl);
            res
        }
    }

    fn collect_shortcut_dirs() -> Vec<PathBuf> {
        let mut dirs_out: Vec<PathBuf> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();

        let mut push_dir = |p: PathBuf| {
            if p.is_dir() {
                let key = p.to_string_lossy().to_ascii_lowercase();
                if seen.insert(key) {
                    dirs_out.push(p);
                }
            }
        };

        if let Some(d) = dirs::desktop_dir() {
            push_dir(d);
        }
        if let Ok(profile) = std::env::var("USERPROFILE") {
            let p = PathBuf::from(&profile);
            push_dir(p.join("Desktop"));
            push_dir(p.join("OneDrive").join("Desktop"));
        }
        if let Ok(public) = std::env::var("PUBLIC") {
            push_dir(PathBuf::from(public).join("Desktop"));
        }

        if let Ok(appdata) = std::env::var("APPDATA") {
            let ap = PathBuf::from(&appdata);
            let sm = ap.join("Microsoft").join("Windows").join("Start Menu").join("Programs");
            push_dir(sm.join("Vxray"));
            push_dir(sm);
            push_dir(
                ap.join("Microsoft")
                    .join("Internet Explorer")
                    .join("Quick Launch")
                    .join("User Pinned")
                    .join("TaskBar"),
            );
        }
        if let Ok(progdata) = std::env::var("PROGRAMDATA") {
            let sm = PathBuf::from(progdata)
                .join("Microsoft")
                .join("Windows")
                .join("Start Menu")
                .join("Programs");
            push_dir(sm.join("Vxray"));
            push_dir(sm);
        }

        dirs_out
    }

    pub(super) fn sync_windows_shortcuts_for_theme(theme: &str) {
        let Ok(_guard) = SHORTCUT_SYNC_LOCK.lock() else {
            return;
        };

        let Ok(ico_path) = super::ensure_theme_ico_file(theme) else {
            return;
        };

        let current_exe_lower = std::env::current_exe()
            .ok()
            .map(|p| p.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();

        unsafe {
            let hr_init = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            let must_uninit = hr_init >= 0;

            let mut updated_dirs: HashSet<PathBuf> = HashSet::new();
            let mut any_updated = false;
            for dir in collect_shortcut_dirs() {
                let Ok(entries) = std::fs::read_dir(&dir) else {
                    continue;
                };
                for entry in entries.flatten() {
                    let path = entry.path();
                    let is_lnk = path
                        .extension()
                        .and_then(|e| e.to_str())
                        .map(|e| e.eq_ignore_ascii_case("lnk"))
                        .unwrap_or(false);
                    if !is_lnk {
                        continue;
                    }
                    if let Ok(true) =
                        update_shortcut_icon_at_path(&path, &ico_path, &current_exe_lower, true)
                    {
                        let wide = to_wide(path.as_os_str());
                        SHChangeNotify(
                            SHCNE_UPDATEITEM as i32,
                            SHCNF_PATHW,
                            wide.as_ptr() as *const c_void,
                            std::ptr::null(),
                        );
                        if let Some(parent) = path.parent() {
                            updated_dirs.insert(parent.to_path_buf());
                        }
                        any_updated = true;
                    }
                }
            }

            for dir in &updated_dirs {
                let wide_dir = to_wide(dir.as_os_str());
                SHChangeNotify(
                    SHCNE_UPDATEDIR as i32,
                    SHCNF_PATHW,
                    wide_dir.as_ptr() as *const c_void,
                    std::ptr::null(),
                );
            }

            if any_updated {
                SHChangeNotify(
                    SHCNE_ASSOCCHANGED as i32,
                    SHCNF_IDLIST,
                    std::ptr::null(),
                    std::ptr::null(),
                );
            }

            if must_uninit {
                CoUninitialize();
            }
        }
    }

    #[cfg(test)]
    pub(super) fn create_test_shortcut(lnk_path: &Path, target_exe: &Path, icon_path: &Path) -> Result<(), String> {
        let lnk_wide = to_wide(lnk_path.as_os_str());
        let target_wide = to_wide(target_exe.as_os_str());
        let icon_wide = to_wide(icon_path.as_os_str());
        unsafe {
            let mut sl_ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl_ptr,
            );
            if hr < 0 || sl_ptr.is_null() {
                return Err(format!("CoCreateInstance failed: 0x{:08x}", hr));
            }
            let sl = sl_ptr as *mut IShellLinkW;
            let mut pf_ptr: *mut c_void = std::ptr::null_mut();
            let hr_qi = ((*(*sl).lp_vtbl).query_interface)(sl, &IID_IPERSIST_FILE, &mut pf_ptr);
            if hr_qi < 0 || pf_ptr.is_null() {
                ((*(*sl).lp_vtbl).release)(sl);
                return Err(format!("QI failed: 0x{:08x}", hr_qi));
            }
            let pf = pf_ptr as *mut IPersistFile;

            let hr1 = ((*(*sl).lp_vtbl).set_path)(sl, target_wide.as_ptr());
            let hr2 = ((*(*sl).lp_vtbl).set_icon_location)(sl, icon_wide.as_ptr(), 0);
            let hr3 = ((*(*pf).lp_vtbl).save)(pf, lnk_wide.as_ptr(), 1);

            ((*(*pf).lp_vtbl).release)(pf);
            ((*(*sl).lp_vtbl).release)(sl);
            if hr1 < 0 || hr2 < 0 || hr3 < 0 {
                return Err(format!("create_test_shortcut failed: {:x} {:x} {:x}", hr1, hr2, hr3));
            }
            Ok(())
        }
    }

    #[cfg(test)]
    pub(super) fn read_test_shortcut(lnk_path: &Path) -> Result<(String, String, i32), String> {
        let lnk_wide = to_wide(lnk_path.as_os_str());
        unsafe {
            let mut sl_ptr: *mut c_void = std::ptr::null_mut();
            let hr = CoCreateInstance(
                &CLSID_SHELL_LINK,
                std::ptr::null_mut(),
                CLSCTX_INPROC_SERVER,
                &IID_ISHELL_LINK_W,
                &mut sl_ptr,
            );
            if hr < 0 || sl_ptr.is_null() {
                return Err(format!("CoCreateInstance failed: 0x{:08x}", hr));
            }
            let sl = sl_ptr as *mut IShellLinkW;
            let mut pf_ptr: *mut c_void = std::ptr::null_mut();
            let hr_qi = ((*(*sl).lp_vtbl).query_interface)(sl, &IID_IPERSIST_FILE, &mut pf_ptr);
            if hr_qi < 0 || pf_ptr.is_null() {
                ((*(*sl).lp_vtbl).release)(sl);
                return Err(format!("QI failed: 0x{:08x}", hr_qi));
            }
            let pf = pf_ptr as *mut IPersistFile;

            let hr_load = ((*(*pf).lp_vtbl).load)(pf, lnk_wide.as_ptr(), STGM_READ);
            let mut target_buf = [0u16; 1024];
            let mut icon_buf = [0u16; 1024];
            let mut icon_idx = -1i32;
            if hr_load >= 0 {
                let _ = ((*(*sl).lp_vtbl).get_path)(
                    sl,
                    target_buf.as_mut_ptr(),
                    target_buf.len() as i32,
                    std::ptr::null_mut(),
                    SLGP_RAWPATH,
                );
                let _ = ((*(*sl).lp_vtbl).get_icon_location)(
                    sl,
                    icon_buf.as_mut_ptr(),
                    icon_buf.len() as i32,
                    &mut icon_idx,
                );
            }
            ((*(*pf).lp_vtbl).release)(pf);
            ((*(*sl).lp_vtbl).release)(sl);
            if hr_load < 0 {
                return Err(format!("load failed: 0x{:08x}", hr_load));
            }
            Ok((from_wide_buf(&target_buf), from_wide_buf(&icon_buf), icon_idx))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_fifteen_multi_dpi_icos_have_nine_clean_png_frames() {
        assert_eq!(VALID_THEMES.len(), 15);
        for &id in VALID_THEMES {
            let ico = theme_ico_bytes(id);
            assert_eq!(&ico[0..4], &[0, 0, 1, 0], "bad ICO header for {}", id);
            let count = u16::from_le_bytes([ico[4], ico[5]]);
            assert_eq!(count, 9, "expected 9 DPI frames for {}", id);
            for sz in [16u32, 20, 24, 32, 48, 128, 256] {
                let img = load_theme_icon_for_size(id, sz)
                    .unwrap_or_else(|e| panic!("{} @ {}px failed: {}", id, sz, e));
                assert_eq!(img.width(), sz, "width mismatch for {} @ {}", id, sz);
                assert_eq!(img.height(), sz, "height mismatch for {} @ {}", id, sz);
            }
        }
    }

    #[test]
    fn normalize_theme_id_falls_back_cleanly_to_dark() {
        assert_eq!(normalize_theme_id("petrol"), "petrol");
        assert_eq!(normalize_theme_id("silver-steel"), "silver-steel");
        assert_eq!(normalize_theme_id("unknown-garbage"), "dark");
    }

    #[cfg(windows)]
    #[test]
    fn shortcut_round_trip_updates_icon_location_and_skips_unrelated_links() {
        use windows_sys::Win32::System::Com::{
            CoInitializeEx, CoUninitialize, COINIT_APARTMENTTHREADED,
        };

        let tmp = std::env::temp_dir().join(format!("vxray_lnk_test_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&tmp);
        let vx_lnk = tmp.join("Vxray.lnk");
        let other_lnk = tmp.join("Other.lnk");
        let fake_vx_exe = tmp.join("vxray-rust.exe");
        let fake_other_exe = tmp.join("notepad.exe");
        let old_ico = tmp.join("vxray-dark-hd.ico");
        let new_ico = tmp.join("vxray-petrol-hd.ico");
        let _ = std::fs::write(&fake_vx_exe, b"");
        let _ = std::fs::write(&fake_other_exe, b"");
        let _ = std::fs::write(&old_ico, theme_ico_bytes("dark"));
        let _ = std::fs::write(&new_ico, theme_ico_bytes("petrol"));

        unsafe {
            let hr = CoInitializeEx(std::ptr::null(), COINIT_APARTMENTTHREADED as u32);
            win_shortcuts::create_test_shortcut(&vx_lnk, &fake_vx_exe, &old_ico).expect("create vx lnk");
            win_shortcuts::create_test_shortcut(&other_lnk, &fake_other_exe, &old_ico).expect("create other lnk");

            let changed = win_shortcuts::update_shortcut_icon_at_path(&vx_lnk, &new_ico, "", true)
                .expect("update vx lnk");
            assert!(changed, "expected Vxray.lnk icon to update");

            let (target, icon, idx) = win_shortcuts::read_test_shortcut(&vx_lnk).expect("read vx lnk");
            assert!(target.to_ascii_lowercase().ends_with("vxray-rust.exe"));
            assert!(icon.eq_ignore_ascii_case(&new_ico.to_string_lossy()));
            assert_eq!(idx, 0);

            let changed_again = win_shortcuts::update_shortcut_icon_at_path(&vx_lnk, &new_ico, "", true)
                .expect("idempotent check");
            assert!(!changed_again, "expected identical icon to skip write");

            let other_changed = win_shortcuts::update_shortcut_icon_at_path(&other_lnk, &new_ico, "", true)
                .expect("unrelated check");
            assert!(!other_changed, "must never modify non-Vxray shortcuts");
            let (_, other_icon, _) = win_shortcuts::read_test_shortcut(&other_lnk).expect("read other lnk");
            assert!(other_icon.eq_ignore_ascii_case(&old_ico.to_string_lossy()));

            if hr >= 0 {
                CoUninitialize();
            }
        }

        let _ = std::fs::remove_dir_all(&tmp);
    }
}
