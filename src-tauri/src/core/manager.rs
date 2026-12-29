use serde_json::{json, Value};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
#[cfg(windows)]
use winreg::enums::*;
#[cfg(windows)]
use winreg::RegKey;

#[cfg(windows)]
pub const EXE_EXT: &str = ".exe";
#[cfg(not(windows))]
pub const EXE_EXT: &str = "";

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x08000000;

fn spawn_cmd(#[allow(unused_mut)] mut cmd: Command) -> Result<std::process::Child, std::io::Error> {
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    cmd.spawn()
}

pub struct CoreManager {
    pub bin_dir: PathBuf,
    pub data_dir: PathBuf,
    pub current_server_ip: Option<String>,
    pub process: Option<std::process::Child>,
    pub test_process: Option<std::process::Child>,
    pub tun_process: Option<std::process::Child>,
    /// Kept for state shape compatibility with older callers; never spawned anymore.
    pub tracker_process: Option<std::process::Child>,
    pub intentional_stop: Arc<AtomicBool>,
    pub traffic_stop: Option<Arc<AtomicBool>>,
    /// Dedicated stop flag for the Xray HTTP/SOCKS local relay so it survives TUN fallback
    /// and is only torn down on session teardown/disconnect.
    pub relay_stop: Option<Arc<AtomicBool>>,
    /// Local port currently bound by our mixed relay, if any.
    pub mixed_relay_port: Option<u16>,
    /// When false, the relay forwards traffic silently and lets the Clash API reader emit `traffic-tick`.
    pub relay_emit_traffic: Arc<AtomicBool>,
    pub clash_port: u16,
    pub clash_secret: String,
    pub local_port: u16,
    /// True when this session runs TUN (either unified sing-box TUN or a TUN sidecar).
    pub tun_expected: bool,
    /// Whether the active main core is Xray (determines sidecar vs unified TUN repair).
    pub last_is_xray: bool,
}

#[cfg(windows)]
static FIREWALL_RULES_ENSURED: std::sync::OnceLock<
    std::sync::Mutex<std::collections::HashSet<String>>,
> = std::sync::OnceLock::new();

fn pids_file(data_dir: &Path) -> PathBuf {
    data_dir.join("pids.json")
}

fn read_tracked_pids(data_dir: &Path) -> Vec<(u32, String)> {
    let raw = std::fs::read_to_string(pids_file(data_dir)).unwrap_or_default();
    let arr: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
    arr.into_iter()
        .filter_map(|v| {
            let pid = v.get("pid")?.as_u64()? as u32;
            let exe = v.get("exe")?.as_str()?.to_string();
            Some((pid, exe))
        })
        .collect()
}

fn write_tracked_pids(data_dir: &Path, pids: &[(u32, String)]) {
    let arr: Vec<Value> = pids
        .iter()
        .map(|(pid, exe)| json!({ "pid": pid, "exe": exe }))
        .collect();
    let path = pids_file(data_dir);
    let tmp = data_dir.join("pids.json.tmp");
    if std::fs::write(&tmp, serde_json::to_string_pretty(&arr).unwrap_or_default()).is_ok() {
        let _ = std::fs::rename(&tmp, &path).or_else(|_| {
            std::fs::write(
                &path,
                serde_json::to_string_pretty(&arr).unwrap_or_default(),
            )
        });
    }
}

#[cfg(target_os = "windows")]
fn process_image_path(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::{CloseHandle, MAX_PATH};
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if h == 0 {
            return None;
        }
        let mut buf = [0u16; MAX_PATH as usize];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(h, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(h);
        if ok == 0 || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

#[cfg(target_os = "windows")]
fn terminate_pid(pid: u32) {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
    unsafe {
        let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
        if h != 0 {
            TerminateProcess(h, 1);
            CloseHandle(h);
        }
    }
}

#[cfg(target_os = "linux")]
fn process_image_path(pid: u32) -> Option<String> {
    std::fs::read_link(format!("/proc/{}/exe", pid))
        .ok()
        .map(|p| p.to_string_lossy().to_string())
}

#[cfg(target_os = "linux")]
fn terminate_pid(pid: u32) {
    let _ = Command::new("kill").args(["-9", &pid.to_string()]).output();
}

#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn process_image_path(_pid: u32) -> Option<String> {
    None
}
#[cfg(not(any(target_os = "windows", target_os = "linux")))]
fn terminate_pid(_pid: u32) {}

fn canonical_str(p: &Path) -> String {
    p.canonicalize()
        .unwrap_or_else(|_| p.to_path_buf())
        .to_string_lossy()
        .replace('/', "\\")
        .to_ascii_lowercase()
}

impl CoreManager {
    pub fn new() -> Self {
        let exe_path = std::env::current_exe().unwrap_or_else(|_| PathBuf::from("."));
        let app_dir = exe_path
            .parent()
            .unwrap_or_else(|| std::path::Path::new("."))
            .to_path_buf();

        let sb_bin = format!("sing-box{}", EXE_EXT);
        let mut candidates: Vec<PathBuf> =
            vec![app_dir.join("bin"), app_dir.join("_up_").join("bin")];
        #[cfg(target_os = "linux")]
        {
            if let Some(parent) = app_dir.parent() {
                candidates.push(parent.join("lib").join("Vxray").join("bin"));
                candidates.push(parent.join("lib").join("vxray").join("bin"));
            }
            candidates.push(PathBuf::from("/usr/lib/Vxray/bin"));
            candidates.push(PathBuf::from("/usr/lib/vxray/bin"));
        }
        let current_dir = std::env::current_dir().unwrap_or_default();
        candidates.push(current_dir.join("bin"));
        if let Some(parent) = current_dir.parent() {
            candidates.push(parent.join("bin"));
        }
        let bin_dir = candidates
            .into_iter()
            .find(|d| d.join(&sb_bin).exists())
            .unwrap_or_else(|| app_dir.join("bin"));

        let mut data_dir = dirs::config_dir().unwrap_or_else(|| app_dir.clone());
        data_dir.push("Vxray");
        data_dir.push("data");
        if !data_dir.exists() {
            let _ = std::fs::create_dir_all(&data_dir);
        }
        // Best-effort cleanup of legacy 3-process artifacts left behind by pre-upgrade builds.
        // Locked running executables simply fail removal harmlessly and are retried next start.
        for legacy in ["vxray-tun.exe", "stat-tracker.exe", "tracker_config.json"] {
            let _ = std::fs::remove_file(data_dir.join(legacy));
        }

        Self {
            bin_dir,
            data_dir,
            current_server_ip: None,
            process: None,
            test_process: None,
            tun_process: None,
            tracker_process: None,
            intentional_stop: Arc::new(AtomicBool::new(false)),
            traffic_stop: None,
            relay_stop: None,
            mixed_relay_port: None,
            relay_emit_traffic: Arc::new(AtomicBool::new(true)),
            clash_port: 9090,
            clash_secret: String::new(),
            local_port: 2080,
            tun_expected: false,
            last_is_xray: false,
        }
    }

    pub fn record_pid_with_exe(&self, pid: u32, exe: &Path) {
        let mut list = read_tracked_pids(&self.data_dir);
        let key = canonical_str(exe);
        list.retain(|(p, _)| {
            *p != pid && (process_image_path(*p).is_some() || *p == std::process::id())
        });
        list.push((pid, key));
        write_tracked_pids(&self.data_dir, &list);
    }

    pub fn remove_tracked_pid(&self, pid: u32) {
        let mut list = read_tracked_pids(&self.data_dir);
        list.retain(|(p, _)| *p != pid);
        write_tracked_pids(&self.data_dir, &list);
    }

    pub fn remove_tracked_process_pid(&self, child: &std::process::Child) {
        self.remove_tracked_pid(child.id());
    }

    pub fn stop_traffic_monitor(&mut self) {
        if let Some(flag) = self.traffic_stop.take() {
            flag.store(true, Ordering::SeqCst);
        }
    }

    pub fn stop_mixed_relay(&mut self) {
        if let Some(flag) = self.relay_stop.take() {
            flag.store(true, Ordering::SeqCst);
        }
        self.mixed_relay_port = None;
    }

    /// Ensures the local HTTP/SOCKS mixed relay is listening on `self.local_port` forwarding
    /// to Xray's SOCKS5 on `local_port + 1`. Safe to call repeatedly (idempotent per port).
    pub fn ensure_mixed_relay(
        &mut self,
        app: tauri::AppHandle,
        allow_lan: bool,
        emit_traffic: bool,
    ) -> Result<(), String> {
        self.relay_emit_traffic
            .store(emit_traffic, Ordering::SeqCst);
        if self.mixed_relay_port == Some(self.local_port) {
            return Ok(());
        }
        self.stop_mixed_relay();
        let flag = Arc::new(AtomicBool::new(false));
        let mut last_err = None;
        // Previous relay listener may still be closing asynchronously; retry briefly.
        for _ in 0..20 {
            match crate::core::traffic::start_mixed_relay(
                app.clone(),
                self.local_port,
                self.local_port.saturating_add(1),
                allow_lan,
                flag.clone(),
                self.relay_emit_traffic.clone(),
            ) {
                Ok(()) => {
                    self.relay_stop = Some(flag);
                    self.mixed_relay_port = Some(self.local_port);
                    return Ok(());
                }
                Err(e) => {
                    last_err = Some(e);
                    std::thread::sleep(std::time::Duration::from_millis(100));
                }
            }
        }
        Err(last_err.unwrap_or_else(|| "failed to bind local relay".to_string()))
    }

    pub fn is_admin() -> bool {
        #[cfg(target_os = "windows")]
        {
            use std::mem;
            use windows_sys::Win32::Foundation::HANDLE;
            use windows_sys::Win32::Security::{
                GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
            };
            use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

            unsafe {
                let mut token: HANDLE = 0 as HANDLE;
                if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) != 0 {
                    let mut elevation: TOKEN_ELEVATION = mem::zeroed();
                    let mut size = mem::size_of::<TOKEN_ELEVATION>() as u32;
                    let success = GetTokenInformation(
                        token,
                        TokenElevation,
                        &mut elevation as *mut _ as *mut _,
                        size,
                        &mut size,
                    );
                    windows_sys::Win32::Foundation::CloseHandle(token);
                    if success != 0 {
                        return elevation.TokenIsElevated != 0;
                    }
                }
            }
            false
        }

        #[cfg(not(target_os = "windows"))]
        {
            if std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open("/dev/net/tun")
                .is_ok()
            {
                return true;
            }
            if let Ok(out) = std::process::Command::new("id").arg("-u").output() {
                if String::from_utf8_lossy(&out.stdout).trim() == "0" {
                    return true;
                }
            }
            false
        }
    }

    pub fn is_tracker_running(&mut self) -> bool {
        false
    }

    pub fn get_tun_enabled(&self) -> bool {
        self.tun_process.is_some() || self.tun_expected
    }

    pub fn is_tun_alive(&mut self) -> bool {
        if let Some(p) = self.tun_process.as_mut() {
            matches!(p.try_wait(), Ok(None))
        } else {
            // Unified single-process TUN: main process alive means TUN process component is alive.
            self.tun_expected && self.is_main_core_alive()
        }
    }

    pub fn is_tun_operational(&mut self) -> bool {
        self.is_tun_alive() && crate::core::config::tun_adapter_ready()
    }

    pub fn is_main_core_alive(&mut self) -> bool {
        if let Some(p) = self.process.as_mut() {
            matches!(p.try_wait(), Ok(None))
        } else {
            false
        }
    }

    pub fn tun_adapter_ready() -> bool {
        crate::core::config::tun_adapter_ready()
    }

    pub fn reap_dead_core(&mut self) {
        let mut dead_pid = None;
        if let Some(p) = self.process.as_mut() {
            if let Ok(Some(_)) = p.try_wait() {
                dead_pid = Some(p.id());
            }
        }
        if let Some(pid) = dead_pid {
            self.remove_tracked_pid(pid);
        }
    }

    pub fn clear_system_proxy_if_vxray_leftover(&self) {
        self.clear_system_proxy();
    }

    #[cfg(not(target_os = "windows"))]
    fn allow_firewall(_exe_path: &std::path::Path) {}

    #[cfg(not(target_os = "windows"))]
    pub fn deduplicate_firewall_rules() {}

    #[cfg(target_os = "windows")]
    pub fn clear_server_host_route(&mut self) {
        if let Some(ip) = self.current_server_ip.take() {
            if ip.parse::<std::net::Ipv4Addr>().is_ok() {
                let _ = Command::new("route")
                    .creation_flags(CREATE_NO_WINDOW)
                    .args(["delete", &ip])
                    .output();
            }
        }
    }

    #[cfg(target_os = "linux")]
    pub fn clear_server_host_route(&mut self) {
        if let Some(ip) = self.current_server_ip.take() {
            if ip.parse::<std::net::Ipv4Addr>().is_ok() {
                let _ = Command::new("ip")
                    .args(["route", "del", &format!("{}/32", ip)])
                    .output();
            }
        }
    }

    #[cfg(not(any(target_os = "windows", target_os = "linux")))]
    pub fn clear_server_host_route(&mut self) {}

    #[cfg(target_os = "windows")]
    fn inspect_firewall_rule(rule_name: &str, exe_path_str: &str) -> (usize, bool) {
        let Ok(fw_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules")
        else {
            return (0, false);
        };
        let target_name = format!("Name={}|", rule_name);
        let target_app = format!("App={}|", exe_path_str.to_ascii_lowercase());
        let mut count = 0usize;
        let mut has_in = false;
        let mut has_out = false;
        for (_, val) in fw_key.enum_values().flatten() {
            let s = val.to_string();
            if s.contains(&target_name) {
                count += 1;
                let lower = s.to_ascii_lowercase();
                if lower.contains(&target_app) {
                    if lower.contains("|dir=in|") {
                        has_in = true;
                    } else if lower.contains("|dir=out|") {
                        has_out = true;
                    }
                }
            }
        }
        (count, count == 2 && has_in && has_out)
    }

    #[cfg(target_os = "windows")]
    pub fn deduplicate_firewall_rules() {
        if !Self::is_admin() {
            return;
        }
        let Ok(fw_key) = RegKey::predef(HKEY_LOCAL_MACHINE)
            .open_subkey(r"SYSTEM\CurrentControlSet\Services\SharedAccess\Parameters\FirewallPolicy\FirewallRules")
        else {
            return;
        };
        let mut bloated_names = std::collections::HashMap::<String, usize>::new();
        for (_, val) in fw_key.enum_values().flatten() {
            let s = val.to_string();
            if let Some(idx) = s.find("Name=Vxray Core (") {
                let rest = &s[idx + 5..];
                let name = rest.split('|').next().unwrap_or("");
                if !name.is_empty() {
                    *bloated_names.entry(name.to_string()).or_insert(0) += 1;
                }
            }
        }
        for (rule_name, count) in bloated_names {
            if count > 2 {
                let _ = Command::new("netsh")
                    .args([
                        "advfirewall",
                        "firewall",
                        "delete",
                        "rule",
                        &format!("name={}", rule_name),
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
        }
    }

    #[cfg(target_os = "windows")]
    fn allow_firewall(exe_path: &std::path::Path) {
        if !Self::is_admin() {
            return;
        }
        let Some(path_str) = exe_path.to_str() else {
            return;
        };
        let cache_key = path_str.to_ascii_lowercase();
        let cache = FIREWALL_RULES_ENSURED
            .get_or_init(|| std::sync::Mutex::new(std::collections::HashSet::new()));
        if crate::core::lock_unpoisoned(cache).contains(&cache_key) {
            return;
        }
        let rule_name = format!(
            "Vxray Core ({})",
            exe_path.file_name().unwrap_or_default().to_string_lossy()
        );
        let (count, clean) = Self::inspect_firewall_rule(&rule_name, path_str);
        if !clean {
            if count > 0 {
                let _ = Command::new("netsh")
                    .args([
                        "advfirewall",
                        "firewall",
                        "delete",
                        "rule",
                        &format!("name={}", rule_name),
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
            for dir in ["in", "out"] {
                let _ = Command::new("netsh")
                    .args([
                        "advfirewall",
                        "firewall",
                        "add",
                        "rule",
                        &format!("name={}", rule_name),
                        &format!("dir={}", dir),
                        "action=allow",
                        &format!("program={}", path_str),
                        "enable=yes",
                    ])
                    .creation_flags(CREATE_NO_WINDOW)
                    .output();
            }
        }
        crate::core::lock_unpoisoned(cache).insert(cache_key);
    }

    pub fn is_alive(&mut self) -> bool {
        if !self.is_main_core_alive() {
            return false;
        }
        if self.tun_process.is_some() && !self.is_tun_alive() {
            return false;
        }
        true
    }

    #[cfg(windows)]
    fn refresh_wininet(&self) {
        std::thread::spawn(|| unsafe {
            std::thread::sleep(std::time::Duration::from_millis(10));
            windows_sys::Win32::Networking::WinInet::InternetSetOptionW(
                std::ptr::null_mut(),
                windows_sys::Win32::Networking::WinInet::INTERNET_OPTION_SETTINGS_CHANGED,
                std::ptr::null_mut(),
                0,
            );
            windows_sys::Win32::Networking::WinInet::InternetSetOptionW(
                std::ptr::null_mut(),
                windows_sys::Win32::Networking::WinInet::INTERNET_OPTION_REFRESH,
                std::ptr::null_mut(),
                0,
            );
        });
    }

    #[cfg(not(windows))]
    fn refresh_wininet(&self) {}

    #[cfg(windows)]
    pub fn set_system_proxy(&self, host: &str, port: u16) {
        if let Ok(hkcu) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            KEY_WRITE,
        ) {
            let proxy_server = format!("{}:{}", host, port);
            let _ = hkcu.set_value("ProxyEnable", &1u32);
            let _ = hkcu.set_value("ProxyServer", &proxy_server);
            let _ = hkcu.set_value("ProxyOverride", &"<local>");
            let _ = hkcu.delete_value("AutoConfigURL");
            self.refresh_wininet();
        }
    }

    #[cfg(target_os = "linux")]
    fn run_desktop_proxy_cmds(args_list: &[Vec<&str>]) {
        for args in args_list {
            let _ = Command::new(args[0]).args(&args[1..]).output();
        }
    }

    #[cfg(target_os = "linux")]
    pub fn set_system_proxy(&self, host: &str, port: u16) {
        let p = port.to_string();
        let hp = format!("{}:{}", host, port);
        let http_url = format!("http://{}:{}", host, port);
        let socks_url = format!("socks5://{}:{}", host, port);
        Self::run_desktop_proxy_cmds(&[
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy",
                "mode",
                "manual",
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.http",
                "host",
                host,
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.http",
                "port",
                &p,
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.https",
                "host",
                host,
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.https",
                "port",
                &p,
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.socks",
                "host",
                host,
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.socks",
                "port",
                &p,
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy",
                "ignore-hosts",
                "['localhost', '127.0.0.0/8', '::1']",
            ],
        ]);
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if desktop.contains("kde") || std::env::var("KDE_FULL_SESSION").is_ok() {
            for kw in ["kwriteconfig6", "kwriteconfig5"] {
                if Command::new(kw)
                    .arg("--version")
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false)
                {
                    Self::run_desktop_proxy_cmds(&[
                        vec![
                            kw,
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy",
                            "--key",
                            "ProxyType",
                            "1",
                        ],
                        vec![
                            kw,
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy",
                            "--key",
                            "httpProxy",
                            &http_url,
                        ],
                        vec![
                            kw,
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy",
                            "--key",
                            "httpsProxy",
                            &http_url,
                        ],
                        vec![
                            kw,
                            "--file",
                            "kioslaverc",
                            "--group",
                            "Proxy",
                            "--key",
                            "socksProxy",
                            &socks_url,
                        ],
                    ]);
                    break;
                }
            }
        }
        let _ = hp;
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    pub fn set_system_proxy(&self, _host: &str, _port: u16) {}

    #[cfg(windows)]
    pub fn clear_system_proxy(&self) {
        if let Ok(hkcu) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
            "Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings",
            KEY_WRITE,
        ) {
            let _ = hkcu.set_value("ProxyEnable", &0u32);
            let _ = hkcu.delete_value("ProxyServer");
            self.refresh_wininet();
        }
    }

    #[cfg(target_os = "linux")]
    pub fn clear_system_proxy(&self) {
        Self::run_desktop_proxy_cmds(&[
            vec!["gsettings", "set", "org.gnome.system.proxy", "mode", "none"],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.http",
                "host",
                "",
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.https",
                "host",
                "",
            ],
            vec![
                "gsettings",
                "set",
                "org.gnome.system.proxy.socks",
                "host",
                "",
            ],
        ]);
        let desktop = std::env::var("XDG_CURRENT_DESKTOP")
            .unwrap_or_default()
            .to_ascii_lowercase();
        if desktop.contains("kde") || std::env::var("KDE_FULL_SESSION").is_ok() {
            for kw in ["kwriteconfig6", "kwriteconfig5"] {
                if Command::new(kw)
                    .arg("--version")
                    .output()
                    .map(|o| o.status.success())
                    .unwrap_or(false)
                {
                    Self::run_desktop_proxy_cmds(&[vec![
                        kw,
                        "--file",
                        "kioslaverc",
                        "--group",
                        "Proxy",
                        "--key",
                        "ProxyType",
                        "0",
                    ]]);
                    break;
                }
            }
        }
    }

    #[cfg(not(any(windows, target_os = "linux")))]
    pub fn clear_system_proxy(&self) {}

    /// Kills ONLY processes recorded in `pids.json` whose current executable path still
    /// matches the recorded path and whose image is sing-box or xray. Never runs blind
    /// `taskkill /IM` or `pkill -f`, which used to kill other users' proxies.
    pub fn kill_all_cores(&self) {
        let entries = read_tracked_pids(&self.data_dir);
        for (pid, expected_exe) in entries {
            if pid == std::process::id() {
                continue;
            }
            let lower_expected = expected_exe.to_ascii_lowercase();
            let is_core_name = lower_expected.ends_with("sing-box.exe")
                || lower_expected.ends_with("xray.exe")
                || lower_expected.ends_with("sing-box")
                || lower_expected.ends_with("xray")
                || lower_expected.contains("vxray-tun")
                || lower_expected.contains("stat-tracker");
            if !is_core_name {
                continue;
            }
            if let Some(actual_exe) = process_image_path(pid) {
                if canonical_str(Path::new(&actual_exe)) == expected_exe
                    || actual_exe.to_ascii_lowercase() == expected_exe
                {
                    terminate_pid(pid);
                }
            }
        }
        write_tracked_pids(&self.data_dir, &[]);
    }

    /// Backwards-compatible helper when callers hold `&mut self` and want to stop live children.
    pub fn stop_live_children(&mut self) {
        self.intentional_stop.store(true, Ordering::SeqCst);
        self.stop_traffic_monitor();
        let mut removed_pids = Vec::new();
        for child_opt in [
            &mut self.process,
            &mut self.tun_process,
            &mut self.tracker_process,
        ] {
            if let Some(mut c) = child_opt.take() {
                let pid = c.id();
                let _ = c.kill();
                let _ = c.wait();
                removed_pids.push(pid);
            }
        }
        for pid in removed_pids {
            self.remove_tracked_pid(pid);
        }
    }

    pub fn start_core(&mut self, mut config: Value) -> Result<(), String> {
        self.intentional_stop.store(false, Ordering::SeqCst);
        let sb_name = format!("sing-box{}", EXE_EXT);
        let xr_name = format!("xray{}", EXE_EXT);
        let mut exe_name = sb_name.as_str();
        if let Some(core_type) = config.get("__core__").and_then(|v| v.as_str()) {
            if core_type == "xray" {
                exe_name = xr_name.as_str();
            }
        }
        if let Some(obj) = config.as_object_mut() {
            obj.remove("__core__");
        }

        if !self.data_dir.exists() {
            let _ = std::fs::create_dir_all(&self.data_dir);
        }
        let config_path = self.data_dir.join("config.json");
        std::fs::write(
            &config_path,
            serde_json::to_string_pretty(&config).unwrap_or_else(|_| config.to_string()),
        )
        .map_err(|e| e.to_string())?;

        let log_path = self.data_dir.join("core.log");
        crate::core::logs::rotate_oversized_log(&log_path);
        let log_file = std::fs::File::create(&log_path).map_err(|e| e.to_string())?;

        let exe_path = self.bin_dir.join(exe_name);
        if !exe_path.exists() {
            return Err(format!("Core binary not found: {}", exe_path.display()));
        }
        Self::allow_firewall(&exe_path);

        let mut cmd = Command::new(&exe_path);
        cmd.current_dir(&self.bin_dir)
            .args(["run", "-c", &config_path.to_string_lossy()])
            .stdout(log_file.try_clone().map_err(|e| e.to_string())?)
            .stderr(log_file);
        let child = spawn_cmd(cmd).map_err(|e| e.to_string())?;
        self.record_pid_with_exe(child.id(), &exe_path);
        self.process = Some(child);
        Ok(())
    }

    pub fn take_core_process(&mut self) -> Option<std::process::Child> {
        self.process.take()
    }

    pub fn clear_proxy_if(&self, clear_proxy: bool) {
        if clear_proxy {
            self.clear_system_proxy();
        }
    }

    pub fn start_test_core(&mut self, mut config: Value) -> Result<(), String> {
        self.stop_test_core();

        let sb_name = format!("sing-box{}", EXE_EXT);
        let xr_name = format!("xray{}", EXE_EXT);
        let mut exe_name = sb_name.as_str();
        if let Some(core_type) = config.get("__core__").and_then(|v| v.as_str()) {
            if core_type == "xray" {
                exe_name = xr_name.as_str();
            }
        }
        if let Some(obj) = config.as_object_mut() {
            obj.remove("__core__");
        }

        if !self.data_dir.exists() {
            let _ = std::fs::create_dir_all(&self.data_dir);
        }
        let config_path = self.data_dir.join("test_config.json");
        std::fs::write(&config_path, config.to_string()).map_err(|e| e.to_string())?;

        let exe_path = self.bin_dir.join(exe_name);
        let mut cmd = Command::new(&exe_path);
        cmd.current_dir(&self.bin_dir)
            .args(["run", "-c", &config_path.to_string_lossy()])
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        let child = spawn_cmd(cmd).map_err(|e| e.to_string())?;
        self.test_process = Some(child);
        Ok(())
    }

    pub fn stop_test_core(&mut self) {
        if let Some(mut p) = self.test_process.take() {
            let _ = p.kill();
            let _ = p.wait();
        }
    }

    /// Starts the sing-box TUN sidecar directly from `bin_dir/sing-box[.exe]` (no 33 MB copies
    /// to `vxray-tun.exe` in data_dir). `wintun.dll` is resolved from `bin_dir` via current_dir.
    pub fn start_tun_core(&mut self, config: Value, _is_xray: bool) -> Result<(), String> {
        if let Some(mut old) = self.tun_process.take() {
            let _ = old.kill();
            let _ = old.wait();
        }
        if !self.data_dir.exists() {
            let _ = std::fs::create_dir_all(&self.data_dir);
        }
        let config_path = self.data_dir.join("tun_config.json");
        std::fs::write(
            &config_path,
            serde_json::to_string_pretty(&config).unwrap_or_else(|_| config.to_string()),
        )
        .map_err(|e| e.to_string())?;

        let log_path = self.data_dir.join("tun.log");
        crate::core::logs::rotate_oversized_log(&log_path);
        let log_file = std::fs::File::create(&log_path).map_err(|e| e.to_string())?;

        let source_name = format!("sing-box{}", EXE_EXT);
        let exe_path = self.bin_dir.join(&source_name);
        if !exe_path.exists() {
            return Err(format!("sing-box binary not found: {}", exe_path.display()));
        }
        Self::allow_firewall(&exe_path);

        let mut cmd = Command::new(&exe_path);
        cmd.current_dir(&self.bin_dir)
            .args(["run", "-c", &config_path.to_string_lossy()])
            .stdout(log_file.try_clone().map_err(|e| e.to_string())?)
            .stderr(log_file);
        let child = spawn_cmd(cmd).map_err(|e| e.to_string())?;
        self.record_pid_with_exe(child.id(), &exe_path);
        self.tun_process = Some(child);
        Ok(())
    }

    pub fn take_tun_process(&mut self) -> Option<std::process::Child> {
        self.tun_process.take()
    }

    /// Legacy method retained so older callers compile; never spawns a 3rd core process.
    pub fn start_tracker_core(&mut self, _config: Value) -> Result<(), String> {
        Ok(())
    }

    pub fn take_tracker_process(&mut self) -> Option<std::process::Child> {
        self.tracker_process.take()
    }
}

impl Default for CoreManager {
    fn default() -> Self {
        Self::new()
    }
}

/// Picks a free local TCP port, preferring `preferred` if it is currently bindable.
pub fn pick_free_port(preferred: u16) -> u16 {
    if preferred > 0 && std::net::TcpListener::bind(("127.0.0.1", preferred)).is_ok() {
        return preferred;
    }
    std::net::TcpListener::bind(("127.0.0.1", 0))
        .and_then(|l| l.local_addr())
        .map(|a| a.port())
        .unwrap_or(preferred)
}

pub fn set_job_handle(_handle: usize) {}
/// Windows Wintun driver load + adapter creation + strict_route kernel route installation
/// routinely takes 4-10 seconds on first run or under load; 3s caused false fallbacks.
pub const TUN_READY_WINDOW: std::time::Duration = std::time::Duration::from_secs(12);
