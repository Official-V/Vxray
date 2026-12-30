#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod commands;
mod core;

use core::manager::CoreManager;
use core::settings::SettingsManager;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering};
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

pub static HANDING_OFF_TO_ELEVATED: AtomicBool = AtomicBool::new(false);
static JOB_HANDLE: AtomicIsize = AtomicIsize::new(0);
static LAST_TRAY_OPEN_MS: AtomicU64 = AtomicU64::new(0);
static LAST_TRAY_HIDE_MS: AtomicU64 = AtomicU64::new(0);
static TRAY_WATCHER_GEN: AtomicU64 = AtomicU64::new(0);

const TRAY_POPUP_LOGICAL_WIDTH: f64 = 236.0;
const TRAY_POPUP_DEFAULT_HEIGHT: f64 = 272.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ScreenRect {
    left: i32,
    top: i32,
    right: i32,
    bottom: i32,
}

impl ScreenRect {
    fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.left && x <= self.right && y >= self.top && y <= self.bottom
    }
}

#[derive(Clone, Copy, Debug)]
struct TrayAnchorContext {
    click_x: i32,
    click_y: i32,
    icon_rect: Option<ScreenRect>,
}

pub struct TrayTelemetryState {
    pub snapshot: Mutex<serde_json::Value>,
    pub(crate) last_anchor: Mutex<Option<TrayAnchorContext>>,
    pub logical_height: Mutex<f64>,
}

use tauri::{
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
    Emitter, Manager,
};

#[cfg(not(windows))]
use tauri::menu::{Menu, MenuItem};

fn now_epoch_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

/// Computes exact native-feeling top-left coordinates (physical screen pixels) for
/// the tray popup window:
/// - Horizontally anchored cleanly over the tray icon / click point, clamped inside the
///   monitor's work area with a clean margin from screen edges.
/// - For bottom taskbars (including auto-hide taskbars): strictly ABOVE both the taskbar
///   (`Shell_TrayWnd`) and the click cursor so it never covers taskbar icons and never
///   opens underneath the pointer.
/// - For top taskbars: strictly BELOW both the taskbar and the click cursor.
fn compute_tray_popup_position(
    click_x: i32,
    click_y: i32,
    icon_rect: Option<ScreenRect>,
    taskbar_rect: Option<ScreenRect>,
    popup_w: i32,
    popup_h: i32,
    work: ScreenRect,
    margin: i32,
) -> (i32, i32) {
    let min_x = work.left + margin;
    let max_x = (work.right - popup_w - margin).max(min_x);
    let min_y = work.top + margin;
    let max_y = (work.bottom - popup_h - margin).max(min_y);

    let anchor_cx = icon_rect
        .filter(|r| r.right > r.left)
        .map(|r| (r.left + r.right) / 2)
        .unwrap_or(click_x);
    let x = (anchor_cx - popup_w / 2).clamp(min_x, max_x);

    let work_mid_y = work.top + (work.bottom - work.top) / 2;
    let desired_y = if click_y >= work_mid_y {
        // Bottom taskbar: stay strictly above BOTH the work-area bottom / Shell_TrayWnd top
        // AND above the click cursor (so overflow-tray clicks open cleanly upward above cursor).
        let ceiling = taskbar_rect
            .filter(|tb| tb.top >= work_mid_y)
            .map(|tb| work.bottom.min(tb.top))
            .unwrap_or(work.bottom);
        (ceiling - popup_h - margin).min(click_y - popup_h - margin)
    } else {
        // Top taskbar: stay strictly below BOTH the work-area top / Shell_TrayWnd bottom
        // AND below the click cursor.
        let floor = taskbar_rect
            .filter(|tb| tb.bottom <= work_mid_y)
            .map(|tb| work.top.max(tb.bottom))
            .unwrap_or(work.top);
        (floor + margin).max(click_y + margin)
    };
    let y = desired_y.clamp(min_y, max_y);
    (x, y)
}

fn hide_tray_popup(app: &tauri::AppHandle, record_hide_time: bool) {
    TRAY_WATCHER_GEN.fetch_add(1, Ordering::SeqCst);
    if record_hide_time {
        LAST_TRAY_HIDE_MS.store(now_epoch_ms(), Ordering::SeqCst);
    }
    let app_clone = app.clone();
    let _ = app.run_on_main_thread(move || {
        if let Some(tray_win) = app_clone.get_webview_window("tray-popup") {
            let _ = tray_win.hide();
        }
    });
}

fn show_main_window(app: &tauri::AppHandle) {
    hide_tray_popup(app, false);
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn quit_app_cleanly(app: &tauri::AppHandle) {
    hide_tray_popup(app, false);
    // Cleanly tear down managed VPN Wi-Fi Hotspot & ICS BEFORE killing the Wintun TUN adapter.
    crate::core::hotspot::stop_if_active_sync();
    {
        let settings_state = app.state::<Mutex<SettingsManager>>();
        if let Ok(s) = settings_state.lock() {
            s.flush_stats_if_dirty();
        };
    }
    let state = app.state::<Mutex<CoreManager>>();
    let (core_p, tracker_p, tun_p) = {
        let mut core = state.lock().unwrap();
        core.clear_proxy_if(true);
        core.clear_server_host_route();
        (
            core.take_core_process(),
            core.take_tracker_process(),
            core.take_tun_process(),
        )
    };
    if let Some(mut p) = core_p {
        let _ = p.kill();
        let _ = p.wait();
    }
    if let Some(mut p) = tracker_p {
        let _ = p.kill();
        let _ = p.wait();
    }
    if let Some(mut p) = tun_p {
        let _ = p.kill();
        let _ = p.wait();
    }
    std::process::exit(0);
}

#[cfg(windows)]
fn get_monitor_work_area(px: i32, py: i32) -> Option<ScreenRect> {
    unsafe {
        use windows_sys::Win32::Foundation::POINT;
        use windows_sys::Win32::Graphics::Gdi::{
            GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTONEAREST,
        };
        let pt = POINT { x: px, y: py };
        let hmon = MonitorFromPoint(pt, MONITOR_DEFAULTTONEAREST);
        if hmon == 0 {
            return None;
        }
        let mut mi: MONITORINFO = std::mem::zeroed();
        mi.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(hmon, &mut mi) == 0 {
            return None;
        }
        Some(ScreenRect {
            left: mi.rcWork.left,
            top: mi.rcWork.top,
            right: mi.rcWork.right,
            bottom: mi.rcWork.bottom,
        })
    }
}

#[cfg(windows)]
fn find_visible_window_rect(class_name: &str) -> Option<ScreenRect> {
    use std::os::windows::ffi::OsStrExt;
    unsafe {
        use windows_sys::Win32::Foundation::RECT;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, GetWindowRect, IsWindowVisible,
        };
        let wide: Vec<u16> = std::ffi::OsStr::new(class_name)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let hwnd = FindWindowW(wide.as_ptr(), std::ptr::null());
        if hwnd == 0 || IsWindowVisible(hwnd) == 0 {
            return None;
        }
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
        if r.right <= r.left || r.bottom <= r.top {
            return None;
        }
        Some(ScreenRect {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        })
    }
}

#[cfg(windows)]
fn get_taskbar_rect() -> Option<ScreenRect> {
    find_visible_window_rect("Shell_TrayWnd")
}

/// Marks `tray-popup` with `WS_EX_TOOLWINDOW` (and clears `WS_EX_APPWINDOW`) so Windows
/// treats it as a true native floating flyout: never appears in Alt+Tab or the taskbar,
/// while still supporting full native focus & `Focused(false)` auto-dismiss.
#[cfg(windows)]
fn apply_tray_toolwindow_style(tray_win: &tauri::WebviewWindow) {
    if let Ok(hwnd) = tray_win.hwnd() {
        unsafe {
            use windows_sys::Win32::UI::WindowsAndMessaging::{
                GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_APPWINDOW,
                WS_EX_TOOLWINDOW,
            };
            let h = hwnd.0 as isize;
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as isize;
            let next = (ex | (WS_EX_TOOLWINDOW as isize)) & !(WS_EX_APPWINDOW as isize);
            if next != ex {
                SetWindowLongPtrW(h, GWL_EXSTYLE, next as _);
            }
        }
    }
}

#[cfg(windows)]
fn is_any_mouse_button_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetAsyncKeyState, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
    };
    unsafe {
        ((GetAsyncKeyState(VK_LBUTTON as i32) as u16 & 0x8000) != 0)
            || ((GetAsyncKeyState(VK_RBUTTON as i32) as u16 & 0x8000) != 0)
            || ((GetAsyncKeyState(VK_MBUTTON as i32) as u16 & 0x8000) != 0)
    }
}

/// Pure read-only Win32 safety watcher while `tray-popup` is visible. Makes zero Tauri
/// window calls off the UI thread; posts `hide_tray_popup` back to the main thread on
/// foreground loss, Escape/Win key, or a fresh mouse-down edge outside the popup rect.
#[cfg(windows)]
fn start_tray_safety_dismiss_watcher(app: tauri::AppHandle, tray_hwnd: isize) {
    if tray_hwnd == 0 {
        return;
    }
    let gen = TRAY_WATCHER_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    std::thread::spawn(move || {
        use windows_sys::Win32::Foundation::{POINT, RECT};
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_ESCAPE, VK_LWIN, VK_RWIN,
        };
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetCursorPos, GetForegroundWindow, GetWindowRect, IsWindowVisible,
        };

        // Brief grace period so the triggering right-click does not dismiss immediately
        std::thread::sleep(std::time::Duration::from_millis(140));

        let mut had_foreground = false;
        let mut prev_mouse_down = is_any_mouse_button_down();

        loop {
            if TRAY_WATCHER_GEN.load(Ordering::SeqCst) != gen {
                break;
            }
            if unsafe { IsWindowVisible(tray_hwnd) } == 0 {
                break;
            }

            let fg = unsafe { GetForegroundWindow() };
            if fg == tray_hwnd {
                had_foreground = true;
            } else if had_foreground {
                // Focus moved to another window (desktop, another app, taskbar, Alt+Tab)
                hide_tray_popup(&app, true);
                break;
            }

            // Dismiss immediately on Escape or Windows key even if Windows withheld foreground
            let dismiss_key = unsafe {
                ((GetAsyncKeyState(VK_ESCAPE as i32) as u16 & 0x8000) != 0)
                    || ((GetAsyncKeyState(VK_LWIN as i32) as u16 & 0x8000) != 0)
                    || ((GetAsyncKeyState(VK_RWIN as i32) as u16 & 0x8000) != 0)
            };
            if dismiss_key {
                hide_tray_popup(&app, true);
                break;
            }

            // Edge-triggered outside-click detection (UP -> DOWN while cursor is outside popup).
            // Never uses the shared 0x0001 LSB bit so clicking inside & flicking outside never misfires.
            let now_mouse_down = is_any_mouse_button_down();
            if now_mouse_down && !prev_mouse_down {
                let mut pt = POINT { x: 0, y: 0 };
                let mut r: RECT = unsafe { std::mem::zeroed() };
                if unsafe { GetCursorPos(&mut pt) } != 0
                    && unsafe { GetWindowRect(tray_hwnd, &mut r) } != 0
                {
                    let sr = ScreenRect {
                        left: r.left,
                        top: r.top,
                        right: r.right,
                        bottom: r.bottom,
                    };
                    if !sr.contains(pt.x, pt.y) {
                        hide_tray_popup(&app, true);
                        break;
                    }
                }
            }
            prev_mouse_down = now_mouse_down;

            std::thread::sleep(std::time::Duration::from_millis(16));
        }
    });
}

#[cfg(windows)]
fn position_and_toggle_tray_popup(
    app: &tauri::AppHandle,
    click_x: f64,
    click_y: f64,
    tray_rect: tauri::Rect,
) {
    // If the popup was JUST dismissed by clicking the tray icon itself (< 320ms ago),
    // treat this click as the close click instead of immediately reopening it.
    let since_hide = now_epoch_ms().saturating_sub(LAST_TRAY_HIDE_MS.load(Ordering::SeqCst));
    if since_hide < 320 {
        return;
    }

    let app_handle = app.clone();
    let _ = app.run_on_main_thread(move || {
        let Some(tray_win) = app_handle.get_webview_window("tray-popup") else {
            return;
        };

        if tray_win.is_visible().unwrap_or(false) {
            hide_tray_popup(&app_handle, true);
            return;
        }

        let scale = tray_win.scale_factor().unwrap_or(1.0);
        let logical_h = {
            let tray_state = app_handle.state::<TrayTelemetryState>();
            tray_state
                .logical_height
                .lock()
                .map(|h| *h)
                .unwrap_or(TRAY_POPUP_DEFAULT_HEIGHT)
        };
        let popup_w = (TRAY_POPUP_LOGICAL_WIDTH * scale).round() as i32;
        let popup_h = (logical_h * scale).round() as i32;

        let cx = click_x.round() as i32;
        let cy = click_y.round() as i32;
        let margin = (8.0 * scale).round() as i32;

        let icon_pos = tray_rect.position.to_physical::<i32>(scale);
        let icon_sz = tray_rect.size.to_physical::<i32>(scale);
        let icon_rect = if icon_sz.width > 0 && icon_sz.height > 0 {
            Some(ScreenRect {
                left: icon_pos.x,
                top: icon_pos.y,
                right: icon_pos.x + icon_sz.width,
                bottom: icon_pos.y + icon_sz.height,
            })
        } else {
            None
        };

        let taskbar_rect = get_taskbar_rect();

        {
            let tray_state = app_handle.state::<TrayTelemetryState>();
            if let Ok(mut guard) = tray_state.last_anchor.lock() {
                *guard = Some(TrayAnchorContext {
                    click_x: cx,
                    click_y: cy,
                    icon_rect,
                });
            };
        }

        let _ = tray_win.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
            TRAY_POPUP_LOGICAL_WIDTH,
            logical_h,
        )));

        if let Some(work) = get_monitor_work_area(cx, cy) {
            let (x, y) = compute_tray_popup_position(
                cx,
                cy,
                icon_rect,
                taskbar_rect,
                popup_w,
                popup_h,
                work,
                margin,
            );
            let _ = tray_win.set_position(tauri::Position::Physical(tauri::PhysicalPosition::new(
                x, y,
            )));
        }

        LAST_TRAY_OPEN_MS.store(now_epoch_ms(), Ordering::SeqCst);
        apply_tray_toolwindow_style(&tray_win);
        let _ = tray_win.show();
        let _ = tray_win.set_always_on_top(true);

        // Give the tray popup real native foreground focus (just like Windows native tray menus)
        // so clicking anywhere outside immediately fires Focused(false) & window blur.
        let tray_hwnd = tray_win.hwnd().ok().map(|h| h.0 as isize).unwrap_or(0);
        if tray_hwnd != 0 {
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(tray_hwnd);
            }
        }
        let _ = tray_win.set_focus();
        let _ = app_handle.emit_to("tray-popup", "tray-popup-shown", ());
        start_tray_safety_dismiss_watcher(app_handle.clone(), tray_hwnd);
    });
}

#[tauri::command]
fn update_tray_state(
    app: tauri::AppHandle,
    state: tauri::State<'_, TrayTelemetryState>,
    snapshot: serde_json::Value,
) {
    if let Ok(mut guard) = state.snapshot.lock() {
        *guard = snapshot.clone();
    }
    let _ = app.emit_to("tray-popup", "tray-state-update", &snapshot);
}

#[tauri::command]
fn get_tray_state(state: tauri::State<'_, TrayTelemetryState>) -> serde_json::Value {
    state
        .snapshot
        .lock()
        .map(|g| g.clone())
        .unwrap_or_else(|_| serde_json::json!({ "state": "offline" }))
}

#[tauri::command]
fn tray_action(
    app: tauri::AppHandle,
    state: tauri::State<'_, TrayTelemetryState>,
    action: String,
) {
    if let Some(h_str) = action.strip_prefix("resize:") {
        if let Ok(logical_h) = h_str.parse::<f64>() {
            let clamped_h = logical_h.clamp(160.0, 380.0);
            if let Ok(mut h_guard) = state.logical_height.lock() {
                *h_guard = clamped_h;
            }
            let app_clone = app.clone();
            let anchor = state.last_anchor.lock().ok().and_then(|g| *g);
            let _ = app.run_on_main_thread(move || {
                if let Some(tray_win) = app_clone.get_webview_window("tray-popup") {
                    let _ = tray_win.set_size(tauri::Size::Logical(tauri::LogicalSize::new(
                        TRAY_POPUP_LOGICAL_WIDTH,
                        clamped_h,
                    )));
                    #[cfg(windows)]
                    if let Some(ctx) = anchor {
                        let scale = tray_win.scale_factor().unwrap_or(1.0);
                        let popup_w = (TRAY_POPUP_LOGICAL_WIDTH * scale).round() as i32;
                        let popup_h = (clamped_h * scale).round() as i32;
                        let margin = (8.0 * scale).round() as i32;
                        if let Some(work) = get_monitor_work_area(ctx.click_x, ctx.click_y) {
                            let (x, y) = compute_tray_popup_position(
                                ctx.click_x,
                                ctx.click_y,
                                ctx.icon_rect,
                                get_taskbar_rect(),
                                popup_w,
                                popup_h,
                                work,
                                margin,
                            );
                            let _ = tray_win.set_position(tauri::Position::Physical(
                                tauri::PhysicalPosition::new(x, y),
                            ));
                        }
                    }
                }
            });
        }
        return;
    }

    match action.as_str() {
        "show" => show_main_window(&app),
        "quit" => quit_app_cleanly(&app),
        "hide" => hide_tray_popup(&app, true),
        "blur_hide" => {
            let elapsed = now_epoch_ms().saturating_sub(LAST_TRAY_OPEN_MS.load(Ordering::SeqCst));
            if elapsed > 140 {
                hide_tray_popup(&app, true);
            }
        }
        "toggle_tun" => {
            let _ = app.emit_to("main", "tray-toggle-tun", ());
        }
        _ => {}
    }
}

fn setup_job_object() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            CreateJobObjectW, SetInformationJobObject, JobObjectExtendedLimitInformation,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            AssignProcessToJobObject, JOB_OBJECT_LIMIT_BREAKAWAY_OK
        };
        use windows_sys::Win32::System::Threading::GetCurrentProcess;

        let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            AssignProcessToJobObject(job, GetCurrentProcess());
            JOB_HANDLE.store(job, Ordering::SeqCst);
        }
    }
}

/// Toggles `JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE` on the process job object.
/// Only used as a fallback when an outer job blocks `CREATE_BREAKAWAY_FROM_JOB`.
pub fn set_job_kill_on_close(enabled: bool) {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::JobObjects::{
            JobObjectExtendedLimitInformation, SetInformationJobObject,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_BREAKAWAY_OK,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        let job = JOB_HANDLE.load(Ordering::SeqCst);
        if job != 0 {
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            info.BasicLimitInformation.LimitFlags = if enabled {
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK
            } else {
                JOB_OBJECT_LIMIT_BREAKAWAY_OK
            };
            SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
        }
    }
    #[cfg(not(windows))]
    let _ = enabled;
}

fn parse_handoff_args(args: &[String]) -> (u32, bool) {
    let parent_pid = args
        .iter()
        .position(|a| a == "--elevator-handoff")
        .and_then(|idx| args.get(idx + 1))
        .and_then(|s| s.parse::<u32>().ok())
        .unwrap_or(0);
    let forward_autostart = args.iter().any(|a| a == "--autostart");
    (parent_pid, forward_autostart)
}

/// Runs inside a breakaway helper (`--elevator-handoff <parent_pid> [--autostart]`)
/// completely outside the parent's `KILL_ON_JOB_CLOSE` job object so Windows Appinfo
/// does not assign the elevated child into the exiting parent's job.
#[cfg(windows)]
fn run_elevator_handoff(args: &[String]) -> ! {
    use std::io::Write;
    use std::os::windows::ffi::OsStrExt;

    let (parent_pid, forward_autostart) = parse_handoff_args(args);

    let exe = match std::env::current_exe() {
        Ok(p) => p,
        Err(e) => {
            println!("ERR:{}", e);
            let _ = std::io::stdout().flush();
            std::process::exit(0);
        }
    };
    let dir = exe.parent().map(|p| p.to_path_buf());
    let mut params = format!("--wait-elevate {}", parent_pid);
    if forward_autostart {
        params.push_str(" --autostart");
    }

    let hinst = unsafe {
        let _ = windows_sys::Win32::System::Com::CoInitializeEx(
            std::ptr::null(),
            (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE) as u32,
        );
        let exe_wide: Vec<u16> = exe
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let params_wide: Vec<u16> = std::ffi::OsStr::new(&params)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let dir_wide: Option<Vec<u16>> = dir
            .as_ref()
            .map(|p| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect());
        let verb: Vec<u16> = std::ffi::OsStr::new("runas")
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();

        let res = windows_sys::Win32::UI::Shell::ShellExecuteW(
            0 as isize,
            verb.as_ptr(),
            exe_wide.as_ptr(),
            params_wide.as_ptr(),
            dir_wide.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
            windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL as i32,
        );
        windows_sys::Win32::System::Com::CoUninitialize();
        res
    };

    if hinst > 32 {
        println!("OK");
        let _ = std::io::stdout().flush();
        std::thread::sleep(std::time::Duration::from_millis(300));
    } else {
        println!("ERR:{}", hinst);
        let _ = std::io::stdout().flush();
    }
    std::process::exit(0);
}

#[cfg(windows)]
fn wait_for_parent_exit(parent_pid: u32) {
    unsafe {
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{
            OpenProcess, WaitForSingleObject, PROCESS_SYNCHRONIZE,
        };
        let handle = OpenProcess(PROCESS_SYNCHRONIZE, 0, parent_pid);
        if handle != 0 {
            let _ = WaitForSingleObject(handle, 15000);
            CloseHandle(handle);
            // Brief settle so kernel finishes tearing down WebView2/single-instance handles.
            std::thread::sleep(std::time::Duration::from_millis(100));
        } else {
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
}

#[cfg(not(windows))]
fn wait_for_parent_exit(_parent_pid: u32) {
    std::thread::sleep(std::time::Duration::from_millis(300));
}

fn check_single_instance(elevate_parent_pid: Option<u32>) -> bool {
    use std::io::{Read, Write};
    use std::net::TcpStream;
    use std::time::Duration;

    let max_attempts = if elevate_parent_pid.is_some() { 50 } else { 1 };
    let addr = "127.0.0.1:51337".parse().unwrap();

    for attempt in 0..max_attempts {
        match TcpStream::connect_timeout(&addr, Duration::from_millis(500)) {
            Ok(mut stream) => {
                let _ = stream.set_write_timeout(Some(Duration::from_millis(500)));
                let _ = stream.set_read_timeout(Some(Duration::from_millis(500)));
                if stream.write_all(b"WAKEUP_VXRAY").is_ok() {
                    let mut buf = [0u8; 32];
                    if let Ok(sz) = stream.read(&mut buf) {
                        let response = String::from_utf8_lossy(&buf[..sz]);
                        if response.starts_with("EXITING") {
                            if attempt + 1 < max_attempts {
                                std::thread::sleep(std::time::Duration::from_millis(100));
                                continue;
                            }
                            return false;
                        }
                        if response.starts_with("OK:") {
                            if let Ok(pid) = response[3..].trim_end_matches('!').parse::<u32>() {
                                if elevate_parent_pid == Some(pid) && attempt + 1 < max_attempts {
                                    std::thread::sleep(std::time::Duration::from_millis(100));
                                    continue;
                                }
                                #[cfg(windows)]
                                unsafe {
                                    windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(pid);
                                }
                            }
                            return true;
                        }
                    }
                }
                return false;
            }
            Err(_) => return false,
        }
    }
    false
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    #[cfg(windows)]
    if args.iter().any(|a| a == "--elevator-handoff") {
        run_elevator_handoff(&args);
    }

    let elevate_parent_pid = args
        .iter()
        .position(|a| a == "--wait-elevate")
        .and_then(|idx| args.get(idx + 1))
        .and_then(|s| s.parse::<u32>().ok());
    let has_wait_elevate = args.iter().any(|a| a == "--wait-elevate");

    if has_wait_elevate {
        if let Some(pid) = elevate_parent_pid {
            wait_for_parent_exit(pid);
        } else {
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    }

    if check_single_instance(elevate_parent_pid) {
        std::process::exit(0);
    }

    setup_job_object();

    let core_manager = CoreManager::new();
    let settings_manager = SettingsManager::new();

    #[cfg(windows)]
    {
        let is_autostart_launch = args.iter().any(|arg| arg == "--autostart");
        if !is_autostart_launch || has_wait_elevate {
            let _ = commands::sync_windows_autostart(settings_manager.settings.ui.auto_start);
            if !has_wait_elevate {
                std::thread::spawn(|| {
                    CoreManager::deduplicate_firewall_rules();
                });
            }
        }
    }

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _args, _cwd| {
            if let Some(window) = app.get_webview_window("main") {
                let _ = window.show();
                let _ = window.unminimize();
                let _ = window.set_focus();
            }
        }))
        .plugin(tauri_plugin_shell::init())
        .manage(Mutex::new(core_manager))
        .manage(Mutex::new(settings_manager))
        .manage(TrayTelemetryState {
            snapshot: Mutex::new(serde_json::json!({ "state": "offline" })),
            last_anchor: Mutex::new(None),
            logical_height: Mutex::new(TRAY_POPUP_DEFAULT_HEIGHT),
        })
        .setup(|app| {
            let app_handle = app.handle().clone();
            std::thread::spawn(move || {
                use std::io::{Read, Write};
                let listener = std::net::TcpListener::bind("127.0.0.1:51337");
                if let Ok(listener) = listener {
                    for stream in listener.incoming() {
                        if let Ok(mut s) = stream {
                            let mut buf = [0u8; 12];
                            let _ = s.set_read_timeout(Some(std::time::Duration::from_millis(500)));
                            if s.read_exact(&mut buf).is_ok() && &buf == b"WAKEUP_VXRAY" {
                                if HANDING_OFF_TO_ELEVATED.load(Ordering::SeqCst) {
                                    let _ = s.write_all(b"EXITING!");
                                    continue;
                                }
                                let pid = std::process::id();
                                let response = format!("OK:{}!", pid);
                                let _ = s.write_all(response.as_bytes());
                                
                                let app_clone = app_handle.clone();
                                tauri::async_runtime::spawn(async move {
                                    if let Some(window) = app_clone.get_webview_window("main") {
                                        let _ = window.show();
                                        let _ = window.unminimize();
                                        let _ = window.set_focus();
                                    }
                                });
                            }
                        }
                    }
                }
            });

            // Clear the installer that just updated us (and any older leftovers) from %TEMP%,
            // keeping a resumable partial download of a newer release.
            std::thread::spawn(crate::core::update::prune_stale_installers);

            // Cleanup orphaned cores and proxy settings. Done here so secondary instances (which exit early) don't trigger it.
            {
                let state = app.state::<Mutex<CoreManager>>();
                let core = state.lock().unwrap();
                core.kill_all_cores();
                core.clear_system_proxy();
            }

            #[cfg(windows)]
            if let Some(tray_win) = app.get_webview_window("tray-popup") {
                apply_tray_toolwindow_style(&tray_win);
            }

            let startup_icon_theme = {
                let settings_state = app.state::<Mutex<SettingsManager>>();
                let s = settings_state.lock().unwrap();
                if s.settings.ui.match_icon_with_theme {
                    crate::core::theme_icons::normalize_theme_id(&s.settings.ui.theme).to_string()
                } else {
                    "dark".to_string()
                }
            };
            let initial_tray_icon =
                crate::core::theme_icons::load_tray_theme_icon(&startup_icon_theme)
                    .ok()
                    .or_else(|| app.default_window_icon().cloned())
                    .unwrap();

            crate::core::theme_icons::apply_startup_window_and_shortcuts(
                app.handle(),
                &startup_icon_theme,
            );

            #[cfg(windows)]
            let _tray = TrayIconBuilder::with_id(crate::core::theme_icons::MAIN_TRAY_ID)
                .icon(initial_tray_icon)
                .tooltip("Vxray")
                .on_tray_icon_event(|tray, event| {
                    if let TrayIconEvent::Click {
                        button,
                        button_state: MouseButtonState::Up,
                        position,
                        rect,
                        ..
                    } = event
                    {
                        match button {
                            MouseButton::Left => show_main_window(tray.app_handle()),
                            MouseButton::Right => {
                                position_and_toggle_tray_popup(
                                    tray.app_handle(),
                                    position.x,
                                    position.y,
                                    rect,
                                );
                            }
                            _ => {}
                        }
                    }
                })
                .build(app)?;

            #[cfg(not(windows))]
            let _tray = {
                let quit_i = MenuItem::with_id(app, "quit", "Quit", true, None::<&str>)?;
                let show_i = MenuItem::with_id(app, "show", "Show", true, None::<&str>)?;
                let menu = Menu::with_items(app, &[&show_i, &quit_i])?;
                TrayIconBuilder::with_id(crate::core::theme_icons::MAIN_TRAY_ID)
                    .menu(&menu)
                    .icon(initial_tray_icon)
                    .on_menu_event(|app, event| match event.id.as_ref() {
                        "quit" => quit_app_cleanly(app),
                        "show" => show_main_window(app),
                        _ => {}
                    })
                    .on_tray_icon_event(|tray, event| {
                        if let TrayIconEvent::Click {
                            button: MouseButton::Left,
                            button_state: MouseButtonState::Up,
                            ..
                        } = event
                        {
                            show_main_window(tray.app_handle());
                        }
                    })
                    .build(app)?
            };

            // Handle start-minimized: if auto_start + start_minimized are both on AND launched via --autostart, hide the window
            {
                let settings_state = app.state::<Mutex<SettingsManager>>();
                let s = settings_state.lock().unwrap();
                let is_autostart_launch = std::env::args().any(|arg| arg == "--autostart");

                let should_hide = s.settings.ui.auto_start
                    && s.settings.ui.start_minimized
                    && is_autostart_launch;
                if !should_hide {
                    if let Some(window) = app.get_webview_window("main") {
                        let _ = window.show();
                        let _ = window.unminimize();
                        let _ = window.set_focus();
                    }
                }
            }

            Ok(())
        })
        .on_window_event(|window, event| match event {
            tauri::WindowEvent::CloseRequested { api, .. } => {
                let _ = window.hide();
                api.prevent_close();
            }
            tauri::WindowEvent::Focused(false) if window.label() == "tray-popup" => {
                let elapsed = now_epoch_ms().saturating_sub(LAST_TRAY_OPEN_MS.load(Ordering::SeqCst));
                if elapsed > 140 {
                    hide_tray_popup(window.app_handle(), true);
                }
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_item_stats,
            commands::switch_tun_mode,
            commands::delete_manual_server,
            commands::get_routing_rules,
            commands::add_live_traffic,
            commands::get_routing_settings,
            commands::add_routing_rule,
            commands::delete_routing_rule,
            commands::toggle_routing_rule,
            commands::update_routing_preset,
            commands::update_dns_settings,
            commands::is_start_minimized,
            commands::minimize_window,
            commands::close_window,
            commands::drag_window,
            commands::get_servers,
            commands::add_server,
            commands::add_servers,
            commands::get_subscriptions,
            commands::add_subscription,
            commands::toggle_auto_update,
            commands::delete_server,
            commands::edit_server,
            commands::delete_subscription,
            commands::edit_subscription,
            commands::update_subscription,
            commands::connect,
            commands::disconnect,
            commands::check_ip,
            commands::test_all_latency,
            commands::test_single_latency,
            commands::cancel_latency_tests,
            commands::start_latency_tests,
            commands::get_live_ping,
            commands::maximize_window,
            commands::set_auto_update_subs,
            commands::set_live_ping_enabled,
            commands::set_auto_reconnect,
            commands::set_auto_start,
            commands::set_start_minimized,
            commands::save_last_connection,
            commands::get_auto_reconnect_info,
            commands::update_core_settings,
            commands::get_core_settings,
            commands::restart_as_admin,
            commands::toggle_tun,
            commands::is_admin,
            commands::clear_data,
            commands::is_core_alive,
            commands::get_tun_enabled,
            commands::get_startup_settings,
            commands::toggle_pin_subscription,
            commands::save_subscription_order,
            commands::save_server_order,
            commands::is_tracker_running,
            commands::copy_to_clipboard,
            commands::read_from_clipboard,
            commands::clear_manual_servers
        ,
            commands::get_dns_settings,
            commands::set_theme,
            commands::set_match_icon_with_theme,
            commands::set_server_layout,
            commands::set_language,
            commands::get_language,
            commands::browse_executable,
            commands::detect_installed_apps,
            commands::cached_installed_apps,
            commands::process_rule_status,
            commands::xray_configs_to_links,
            commands::revive_tun,
            commands::test_all_tcp_ping,
            commands::get_live_connections,
            commands::close_live_connection,
            commands::close_all_live_connections,
            commands::export_config_backup,
            commands::import_config_backup,
            commands::get_hotspot_status,
            commands::save_hotspot_config,
            commands::start_vpn_hotspot,
            commands::stop_vpn_hotspot,
            crate::core::update::check_for_updates,
            crate::core::update::get_release_notes,
            crate::core::update::download_update,
            crate::core::update::pause_update_download,
            crate::core::update::cancel_update_download,
            crate::core::update::get_update_download_state,
            crate::core::update::install_update,
            crate::core::update::get_system_info,
            crate::core::update::get_app_version,
            crate::core::update::open_external_url,
            crate::core::speedtest::run_speed_test,
            crate::core::speedtest::cancel_speed_test,
            update_tray_state,
            get_tray_state,
            tray_action])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}

#[cfg(test)]
mod tests {
    use super::{compute_tray_popup_position, parse_handoff_args, ScreenRect};

    #[test]
    fn parse_handoff_args_extracts_pid_and_autostart() {
        let a = vec![
            "vxray-rust.exe".to_string(),
            "--elevator-handoff".to_string(),
            "4242".to_string(),
        ];
        assert_eq!(parse_handoff_args(&a), (4242, false));

        let b = vec![
            "vxray-rust.exe".to_string(),
            "--elevator-handoff".to_string(),
            "9001".to_string(),
            "--autostart".to_string(),
        ];
        assert_eq!(parse_handoff_args(&b), (9001, true));
    }

    #[test]
    fn tray_popup_never_covers_overflow_tray_or_taskbar() {
        let work = ScreenRect { left: 0, top: 0, right: 1920, bottom: 1020 };
        let taskbar = Some(ScreenRect { left: 0, top: 1020, right: 1920, bottom: 1080 });

        // 1. Right-click inside Windows 11 overflow flyout (^): opens cleanly above click cursor
        let (ox, oy) = compute_tray_popup_position(
            1740, 940, None, taskbar, 236, 272, work, 8,
        );
        assert_eq!(ox, 1740 - 118);      // horizontally centered right over click point
        assert_eq!(oy + 272 + 8, 940);   // strictly above click cursor & well above taskbar

        // 2. Right-click on taskbar-pinned icon: sits strictly ABOVE taskbar
        let icon = Some(ScreenRect { left: 1680, top: 1028, right: 1720, bottom: 1072 });
        let (tx, ty) = compute_tray_popup_position(
            1700, 1050, icon, taskbar, 236, 272, work, 8,
        );
        assert_eq!(tx, 1700 - 118);
        assert_eq!(ty + 272 + 8, 1020);  // strictly above taskbar

        // 3. Auto-hide bottom taskbar (work.bottom == 1080, taskbar.top == 1032): still clears taskbar
        let auto_work = ScreenRect { left: 0, top: 0, right: 1920, bottom: 1080 };
        let auto_tb = Some(ScreenRect { left: 0, top: 1032, right: 1920, bottom: 1080 });
        let (_ax, ay) = compute_tray_popup_position(
            1850, 1055, None, auto_tb, 236, 272, auto_work, 8,
        );
        assert_eq!(ay + 272 + 8, 1032);

        // 4. Top taskbar click: sits strictly BELOW top taskbar
        let top_work = ScreenRect { left: 0, top: 48, right: 1920, bottom: 1080 };
        let top_tb = Some(ScreenRect { left: 0, top: 0, right: 1920, bottom: 48 });
        let (bx, by) = compute_tray_popup_position(
            1600, 22, None, top_tb, 236, 272, top_work, 8,
        );
        assert_eq!(bx, 1600 - 118);
        assert_eq!(by, 56);
    }
}
