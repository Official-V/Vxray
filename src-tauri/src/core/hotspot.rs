//! True VPN Wi-Fi Personal Hotspot (Option 5).
//!
//! Creates a native Windows Mobile Hotspot (WinRT `NetworkOperatorTetheringManager`)
//! and binds Windows Internet Connection Sharing (`HNetCfg.HNetShare` COM) so that
//! the active `Vxray` Wintun TUN adapter (`ICSSHARINGTYPE_PUBLIC = 0`) is shared
//! directly to the hotspot's `Microsoft Wi-Fi Direct Virtual Adapter`
//! (`ICSSHARINGTYPE_PRIVATE = 1`).
//!
//! Phones, consoles, and Smart TVs simply connect to the Wi-Fi network (or scan
//! the generated Wi-Fi QR code) and get full VPN routing with zero manual proxy
//! configuration.
//!
//! Safety guarantees:
//! - Tracks whether Vxray started the hotspot via `MANAGED_HOTSPOT_ACTIVE`.
//!   When inactive, `stop_if_active_sync()` returns immediately with zero cost.
//! - Before tearing down `vxray-tun.exe` (disconnect, TUN off, app quit), callers
//!   invoke `stop_if_active_sync()` so ICS sharing is unbound BEFORE Wintun closes.
//! - SSID and passphrase are passed strictly via process environment variables,
//!   never interpolated into PowerShell source code.

use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

static MANAGED_HOTSPOT_ACTIVE: AtomicBool = AtomicBool::new(false);
static HOTSPOT_OP_LOCK: std::sync::OnceLock<Mutex<()>> = std::sync::OnceLock::new();

fn op_lock() -> &'static Mutex<()> {
    HOTSPOT_OP_LOCK.get_or_init(|| Mutex::new(()))
}

pub fn is_managed_active() -> bool {
    MANAGED_HOTSPOT_ACTIVE.load(Ordering::SeqCst)
}

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct HotspotStatus {
    pub supported: bool,
    pub active: bool,
    pub managed_by_vxray: bool,
    pub ics_bound: bool,
    pub ssid: String,
    pub password: String,
    pub client_count: u32,
    pub max_clients: u32,
    pub is_admin: bool,
    pub tun_active: bool,
    pub vpn_connected: bool,
    pub qr_payload: String,
    pub qr_svg: String,
    pub error: Option<String>,
}

pub fn validate_hotspot_credentials(ssid: &str, password: &str) -> Result<(String, String), String> {
    let clean_ssid = ssid.trim();
    if clean_ssid.is_empty() {
        return Err("Wi-Fi network name (SSID) cannot be empty".to_string());
    }
    if clean_ssid.len() > 32 {
        return Err("Wi-Fi network name (SSID) must be 32 bytes or fewer".to_string());
    }
    if clean_ssid.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err("Wi-Fi network name contains invalid control characters".to_string());
    }
    if password.len() < 8 || password.len() > 63 {
        return Err("Wi-Fi password must be between 8 and 63 characters".to_string());
    }
    if password.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
        return Err("Wi-Fi password contains invalid control characters".to_string());
    }
    Ok((clean_ssid.to_string(), password.to_string()))
}

/// Escapes special characters (`\`, `;`, `,`, `"`, `:`) per ZXing / iOS / Android Wi-Fi QR spec.
pub fn escape_wifi_qr_field(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 8);
    for ch in input.chars() {
        if matches!(ch, '\\' | ';' | ',' | '"' | ':') {
            out.push('\\');
        }
        out.push(ch);
    }
    out
}

pub fn build_wifi_qr_payload(ssid: &str, password: &str) -> String {
    format!(
        "WIFI:T:WPA;S:{};P:{};;",
        escape_wifi_qr_field(ssid),
        escape_wifi_qr_field(password)
    )
}

#[cfg(target_os = "windows")]
mod win_impl {
    use super::*;
    use std::os::windows::process::CommandExt;
    use std::process::Command;

    const CREATE_NO_WINDOW: u32 = 0x08000000;

    /// Shared WinRT bootstrap snippet: resolves the best tethering-capable Windows
    /// ConnectionProfile (preferring physical Wi-Fi/Ethernet when TUN is active)
    /// and exposes `Await-WinRtOp` / `Await-WinRtAction`.
    const PS_WINRT_PREAMBLE: &str = r#"
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = [System.Text.Encoding]::UTF8
Add-Type -AssemblyName System.Runtime.WindowsRuntime
$null = [Windows.Networking.Connectivity.NetworkInformation, Windows.Networking.Connectivity, ContentType=WindowsRuntime]
$null = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager, Windows.Networking.NetworkOperators, ContentType=WindowsRuntime]
$null = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringOperationResult, Windows.Networking.NetworkOperators, ContentType=WindowsRuntime]

$script:AsTaskGeneric = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncOperation`1'
})[0]
$script:AsTaskAction = ([System.WindowsRuntimeSystemExtensions].GetMethods() | Where-Object {
    $_.Name -eq 'AsTask' -and -not $_.IsGenericMethod -and $_.GetParameters().Count -eq 1 -and $_.GetParameters()[0].ParameterType.Name -eq 'IAsyncAction'
})[0]

function Await-WinRtOp($op, [Type]$resultType) {
    $task = $script:AsTaskGeneric.MakeGenericMethod($resultType).Invoke($null, @($op))
    if (-not $task.Wait(15000)) { throw "Timed out waiting for Windows Mobile Hotspot operation" }
    return $task.Result
}

function Await-WinRtAction($action) {
    $task = $script:AsTaskAction.Invoke($null, @($action))
    if (-not $task.Wait(15000)) { throw "Timed out waiting for Windows Hotspot configuration" }
}

function Get-BestTetheringManager {
    $candidates = New-Object System.Collections.ArrayList
    $all = [Windows.Networking.Connectivity.NetworkInformation]::GetConnectionProfiles()
    # 1. Prefer connected physical Wi-Fi (71) or Ethernet (6) profiles first, since
    #    GetInternetConnectionProfile() can return the Wintun TUN profile when TUN is active.
    foreach ($p in $all) {
        if ($null -ne $p -and $null -ne $p.NetworkAdapter) {
            $iana = $p.NetworkAdapter.IanaInterfaceType
            $lvl = $p.GetNetworkConnectivityLevel().ToString()
            if (($iana -eq 71 -or $iana -eq 6) -and $lvl -ne 'None') {
                [void]$candidates.Add($p)
            }
        }
    }
    $inet = [Windows.Networking.Connectivity.NetworkInformation]::GetInternetConnectionProfile()
    if ($null -ne $inet) { [void]$candidates.Add($inet) }
    foreach ($p in $all) {
        if ($null -ne $p) { [void]$candidates.Add($p) }
    }

    $lastCap = 'Unknown'
    foreach ($p in $candidates) {
        try {
            $cap = [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager]::GetTetheringCapabilityFromConnectionProfile($p)
            $lastCap = $cap.ToString()
            if ($lastCap -eq 'Enabled') {
                return [Windows.Networking.NetworkOperators.NetworkOperatorTetheringManager]::CreateFromConnectionProfile($p)
            }
        } catch {}
    }
    throw ("UNSUPPORTED:" + $lastCap)
}

function Find-IcsAdapters($hnet) {
    $vxrayConn = $null
    $apConn = $null
    $apFallback = $null
    $icsIps = @()
    try {
        $icsIps = @(Get-NetIPAddress -AddressFamily IPv4 -ErrorAction SilentlyContinue |
            Where-Object { $_.IPAddress -like '192.168.137.*' } |
            Select-Object -ExpandProperty InterfaceAlias)
    } catch {}

    foreach ($c in $hnet.EnumEveryConnection) {
        $props = $hnet.NetConnectionProps($c)
        $name = [string]$props.Name
        $dev = [string]$props.DeviceName
        $status = [int]$props.Status

        if ($name -ieq 'Vxray') {
            $vxrayConn = $c
        } elseif ($null -eq $vxrayConn -and $dev -like '*Wintun*' -and $status -eq 2) {
            $vxrayConn = $c
        }

        if ($dev -like '*Wi-Fi Direct Virtual Adapter*' -or $dev -like '*Hosted Network Virtual Adapter*') {
            if ($icsIps -contains $name) {
                $apConn = $c
            } elseif ($status -eq 2 -and $null -eq $apConn) {
                $apConn = $c
            } elseif ($null -eq $apFallback) {
                $apFallback = $c
            }
        }
    }
    if ($null -eq $apConn) { $apConn = $apFallback }
    return @{ Vxray = $vxrayConn; Ap = $apConn }
}

function Clear-AllIcsSharing($hnet) {
    foreach ($c in $hnet.EnumEveryConnection) {
        try {
            $cfg = $hnet.INetSharingConfigurationForINetConnection($c)
            if ($cfg.SharingEnabled) {
                $cfg.DisableSharing()
            }
        } catch {}
    }
}
"#;

    fn run_ps(script: &str, env_pairs: &[(&str, &str)]) -> Result<String, String> {
        let mut cmd = Command::new("powershell.exe");
        cmd.creation_flags(CREATE_NO_WINDOW)
            .args(["-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-Command", script]);
        for (k, v) in env_pairs {
            cmd.env(k, v);
        }
        let out = cmd
            .output()
            .map_err(|e| format!("Failed to invoke Windows Hotspot controller: {}", e))?;

        let stdout = String::from_utf8_lossy(&out.stdout).trim().to_string();
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if out.status.success() {
            Ok(stdout)
        } else {
            let msg = if !stdout.is_empty() {
                stdout
            } else if !stderr.is_empty() {
                stderr
            } else {
                format!("PowerShell exited with status {}", out.status)
            };
            Err(msg)
        }
    }

    pub fn query_windows_state(is_admin: bool) -> (bool, bool, bool, u32, u32, Option<String>) {
        let script = format!(
            r#"{}
try {{
    $mgr = Get-BestTetheringManager
    $state = $mgr.TetheringOperationalState.ToString()
    $clients = [int]$mgr.ClientCount
    $maxClients = [int]$mgr.MaxClientCount
    $icsBound = $false
    if ($env:VXRAY_HS_ADMIN -eq '1' -and $state -eq 'On') {{
        try {{
            $hnet = New-Object -ComObject HNetCfg.HNetShare
            $vxPub = $false
            $apPriv = $false
            foreach ($c in $hnet.EnumEveryConnection) {{
                $props = $hnet.NetConnectionProps($c)
                $cfg = $hnet.INetSharingConfigurationForINetConnection($c)
                if ($cfg.SharingEnabled) {{
                    if (($props.Name -ieq 'Vxray' -or $props.DeviceName -like '*Wintun*') -and [int]$cfg.SharingConnectionType -eq 0) {{
                        $vxPub = $true
                    }}
                    if (($props.DeviceName -like '*Wi-Fi Direct Virtual Adapter*' -or $props.DeviceName -like '*Hosted Network Virtual Adapter*') -and [int]$cfg.SharingConnectionType -eq 1) {{
                        $apPriv = $true
                    }}
                }}
            }}
            $icsBound = ($vxPub -and $apPriv)
        }} catch {{}}
    }}
    Write-Output ("OK|" + $state + "|" + $clients + "|" + $maxClients + "|" + $icsBound)
}} catch {{
    Write-Output ("ERR|" + $_.Exception.Message)
}}
"#,
            PS_WINRT_PREAMBLE
        );

        let admin_flag = if is_admin { "1" } else { "0" };
        match run_ps(&script, &[("VXRAY_HS_ADMIN", admin_flag)]) {
            Ok(out) => {
                if let Some(line) = out.lines().rev().find(|l| l.starts_with("OK|") || l.starts_with("ERR|")) {
                    let parts: Vec<&str> = line.split('|').collect();
                    if parts[0] == "OK" && parts.len() >= 5 {
                        let active = parts[1].eq_ignore_ascii_case("On");
                        let clients = parts[2].parse::<u32>().unwrap_or(0);
                        let max_clients = parts[3].parse::<u32>().unwrap_or(8);
                        let ics_bound = parts[4].eq_ignore_ascii_case("True");
                        if !active {
                            MANAGED_HOTSPOT_ACTIVE.store(false, Ordering::SeqCst);
                        }
                        return (true, active, ics_bound, clients, max_clients, None);
                    }
                    if parts[0] == "ERR" && parts.len() >= 2 {
                        let raw_err = parts[1];
                        if raw_err.contains("UNSUPPORTED:") {
                            return (false, false, false, 0, 8, Some(friendly_capability_error(raw_err)));
                        }
                        return (true, false, false, 0, 8, Some(raw_err.to_string()));
                    }
                }
                (true, false, false, 0, 8, None)
            }
            Err(e) => (false, false, false, 0, 8, Some(e)),
        }
    }

    fn friendly_capability_error(raw: &str) -> String {
        if raw.contains("DisabledByHardwareLimitation") {
            "This PC's Wi-Fi adapter does not support Windows Mobile Hotspot.".to_string()
        } else if raw.contains("DisabledByGroupPolicy") {
            "Windows Mobile Hotspot is disabled by system policy.".to_string()
        } else if raw.contains("DisabledDueToUnknownCapability") {
            "No active internet-capable Wi-Fi or Ethernet connection found for Mobile Hotspot.".to_string()
        } else {
            format!("Windows Mobile Hotspot is unavailable ({})", raw.replace("UNSUPPORTED:", ""))
        }
    }

    pub fn start_hotspot_and_ics(ssid: &str, password: &str) -> Result<(u32, u32), String> {
        let _guard = op_lock().lock().unwrap();
        let script = format!(
            r#"{}
$ssid = $env:VXRAY_HS_SSID
$pass = $env:VXRAY_HS_PASS

# Verify ICS service is not disabled
$sa = Get-Service -Name SharedAccess -ErrorAction SilentlyContinue
if ($null -ne $sa -and $sa.StartType -eq 'Disabled') {{
    throw "Windows Internet Connection Sharing (SharedAccess) service is disabled."
}}

$mgr = Get-BestTetheringManager
$apCfg = $mgr.GetCurrentAccessPointConfiguration()
$needReconfig = ($apCfg.Ssid -cne $ssid) -or ($apCfg.Passphrase -cne $pass)
$state = $mgr.TetheringOperationalState.ToString()

$hnet = New-Object -ComObject HNetCfg.HNetShare

if ($state -eq 'On' -and $needReconfig) {{
    Clear-AllIcsSharing $hnet
    Start-Sleep -Milliseconds 250
    $null = Await-WinRtOp ($mgr.StopTetheringAsync()) ([Windows.Networking.NetworkOperators.NetworkOperatorTetheringOperationResult])
    Start-Sleep -Milliseconds 500
    $state = $mgr.TetheringOperationalState.ToString()
}}

if ($needReconfig) {{
    $apCfg.Ssid = $ssid
    $apCfg.Passphrase = $pass
    Await-WinRtAction ($mgr.ConfigureAccessPointAsync($apCfg))
}}

if ($state -ne 'On') {{
    $res = Await-WinRtOp ($mgr.StartTetheringAsync()) ([Windows.Networking.NetworkOperators.NetworkOperatorTetheringOperationResult])
    if ($res.Status.ToString() -ne 'Success') {{
        throw ("Failed to start Windows Mobile Hotspot: " + $res.Status.ToString() + " " + $res.AdditionalErrorMessage)
    }}
}}

# Wait for both the Vxray Wintun adapter and the active Microsoft Wi-Fi Direct Virtual Adapter
$found = $null
for ($i = 0; $i -lt 24; $i++) {{
    $found = Find-IcsAdapters $hnet
    if ($null -ne $found.Vxray -and $null -ne $found.Ap) {{
        $apProps = $hnet.NetConnectionProps($found.Ap)
        if ([int]$apProps.Status -eq 2 -or $i -ge 8) {{
            break
        }}
    }}
    Start-Sleep -Milliseconds 350
}}

if ($null -eq $found -or $null -eq $found.Vxray) {{
    throw "Vxray TUN virtual adapter was not found. Make sure VPN is connected with TUN Mode enabled."
}}
if ($null -eq $found.Ap) {{
    throw "Windows Wi-Fi Direct Virtual Adapter did not initialize. Check that Wi-Fi is turned ON."
}}

# Bind Windows ICS: Public = Vxray Wintun TUN, Private = Wi-Fi Direct Virtual Adapter
$vxCfg = $hnet.INetSharingConfigurationForINetConnection($found.Vxray)
$apShareCfg = $hnet.INetSharingConfigurationForINetConnection($found.Ap)

$alreadyBound = ($vxCfg.SharingEnabled -and [int]$vxCfg.SharingConnectionType -eq 0 -and
                 $apShareCfg.SharingEnabled -and [int]$apShareCfg.SharingConnectionType -eq 1)

if (-not $alreadyBound) {{
    Clear-AllIcsSharing $hnet
    Start-Sleep -Milliseconds 250
    $vxCfg.EnableSharing(0)
    $apShareCfg.EnableSharing(1)
}}

Write-Output ("STARTED|" + [int]$mgr.ClientCount + "|" + [int]$mgr.MaxClientCount)
"#,
            PS_WINRT_PREAMBLE
        );

        let out = run_ps(
            &script,
            &[("VXRAY_HS_SSID", ssid), ("VXRAY_HS_PASS", password)],
        )
        .map_err(|e| {
            if e.contains("UNSUPPORTED:") {
                friendly_capability_error(&e)
            } else {
                e
            }
        })?;

        if let Some(line) = out.lines().rev().find(|l| l.starts_with("STARTED|")) {
            let parts: Vec<&str> = line.split('|').collect();
            let clients = parts.get(1).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let max_clients = parts.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(8);
            MANAGED_HOTSPOT_ACTIVE.store(true, Ordering::SeqCst);
            return Ok((clients, max_clients));
        }

        MANAGED_HOTSPOT_ACTIVE.store(true, Ordering::SeqCst);
        Ok((0, 8))
    }

    /// Unbinds Windows ICS only (keeping the Wi-Fi SoftAP alive) before recreating `vxray-tun.exe`.
    pub fn unbind_ics_only() {
        if !MANAGED_HOTSPOT_ACTIVE.load(Ordering::SeqCst) {
            return;
        }
        let _guard = op_lock().lock().unwrap();
        let script = r#"
$ErrorActionPreference = 'SilentlyContinue'
$hnet = New-Object -ComObject HNetCfg.HNetShare
foreach ($c in $hnet.EnumEveryConnection) {
    $cfg = $hnet.INetSharingConfigurationForINetConnection($c)
    if ($cfg.SharingEnabled) { $cfg.DisableSharing() }
}
"#;
        let _ = run_ps(script, &[]);
    }

    /// Re-binds Windows ICS to a newly recreated `Vxray` Wintun adapter after routing changes.
    /// If re-binding fails, stops the hotspot cleanly so phones are never silently routed unencrypted.
    pub fn rebind_ics_after_tun_restart() -> bool {
        if !MANAGED_HOTSPOT_ACTIVE.load(Ordering::SeqCst) {
            return false;
        }
        let _guard = op_lock().lock().unwrap();
        let script = format!(
            r#"{}
$hnet = New-Object -ComObject HNetCfg.HNetShare
$found = $null
for ($i = 0; $i -lt 16; $i++) {{
    $found = Find-IcsAdapters $hnet
    if ($null -ne $found.Vxray -and $null -ne $found.Ap) {{ break }}
    Start-Sleep -Milliseconds 300
}}
if ($null -eq $found -or $null -eq $found.Vxray -or $null -eq $found.Ap) {{
    throw "REBIND_FAILED"
}}
Clear-AllIcsSharing $hnet
Start-Sleep -Milliseconds 200
$hnet.INetSharingConfigurationForINetConnection($found.Vxray).EnableSharing(0)
$hnet.INetSharingConfigurationForINetConnection($found.Ap).EnableSharing(1)
Write-Output "REBOUND"
"#,
            PS_WINRT_PREAMBLE
        );
        match run_ps(&script, &[]) {
            Ok(out) if out.contains("REBOUND") => true,
            _ => {
                drop(_guard);
                let _ = stop_hotspot_and_ics();
                false
            }
        }
    }

    pub fn stop_hotspot_and_ics() -> Result<(), String> {
        let _guard = op_lock().lock().unwrap();
        let script = format!(
            r#"{}
try {{
    $hnet = New-Object -ComObject HNetCfg.HNetShare
    Clear-AllIcsSharing $hnet
}} catch {{}}
Start-Sleep -Milliseconds 200
try {{
    $mgr = Get-BestTetheringManager
    if ($mgr.TetheringOperationalState.ToString() -ne 'Off') {{
        $null = Await-WinRtOp ($mgr.StopTetheringAsync()) ([Windows.Networking.NetworkOperators.NetworkOperatorTetheringOperationResult])
    }}
}} catch {{}}
Write-Output "STOPPED"
"#,
            PS_WINRT_PREAMBLE
        );
        let res = run_ps(&script, &[]);
        MANAGED_HOTSPOT_ACTIVE.store(false, Ordering::SeqCst);
        res.map(|_| ())
    }
}

pub fn get_status(
    ssid: String,
    password: String,
    is_admin: bool,
    vpn_connected: bool,
    tun_active: bool,
) -> HotspotStatus {
    let qr_payload = build_wifi_qr_payload(&ssid, &password);
    let qr_svg = render_wifi_qr_svg(&qr_payload).unwrap_or_default();

    #[cfg(target_os = "windows")]
    {
        let (supported, active, ics_bound, client_count, max_clients, error) =
            win_impl::query_windows_state(is_admin);
        HotspotStatus {
            supported,
            active,
            managed_by_vxray: is_managed_active(),
            ics_bound,
            ssid,
            password,
            client_count,
            max_clients,
            is_admin,
            tun_active,
            vpn_connected,
            qr_payload,
            qr_svg,
            error,
        }
    }

    #[cfg(not(target_os = "windows"))]
    {
        HotspotStatus {
            supported: false,
            active: false,
            managed_by_vxray: false,
            ics_bound: false,
            ssid,
            password,
            client_count: 0,
            max_clients: 0,
            is_admin,
            tun_active,
            vpn_connected,
            qr_payload,
            qr_svg,
            error: Some("VPN Wi-Fi Hotspot is currently supported on Windows 10/11.".to_string()),
        }
    }
}

pub fn start_vpn_hotspot(
    ssid: &str,
    password: &str,
    is_admin: bool,
    vpn_connected: bool,
    tun_active: bool,
) -> Result<HotspotStatus, String> {
    let (clean_ssid, clean_pass) = validate_hotspot_credentials(ssid, password)?;
    if !is_admin {
        return Err("Administrator privileges are required to share VPN over Wi-Fi Hotspot.".to_string());
    }
    if !vpn_connected {
        return Err("Connect to a VPN server first before starting VPN Wi-Fi Hotspot.".to_string());
    }
    if !tun_active {
        return Err("TUN Mode must be enabled so Wi-Fi devices route directly through the VPN tunnel.".to_string());
    }

    #[cfg(target_os = "windows")]
    {
        let (client_count, max_clients) = win_impl::start_hotspot_and_ics(&clean_ssid, &clean_pass)?;
        let qr_payload = build_wifi_qr_payload(&clean_ssid, &clean_pass);
        let qr_svg = render_wifi_qr_svg(&qr_payload).unwrap_or_default();
        Ok(HotspotStatus {
            supported: true,
            active: true,
            managed_by_vxray: true,
            ics_bound: true,
            ssid: clean_ssid,
            password: clean_pass,
            client_count,
            max_clients,
            is_admin,
            tun_active,
            vpn_connected,
            qr_payload,
            qr_svg,
            error: None,
        })
    }

    #[cfg(not(target_os = "windows"))]
    {
        let _ = (clean_ssid, clean_pass);
        Err("VPN Wi-Fi Hotspot is currently supported on Windows 10/11.".to_string())
    }
}

pub fn stop_vpn_hotspot() -> Result<(), String> {
    #[cfg(target_os = "windows")]
    {
        win_impl::stop_hotspot_and_ics()
    }
    #[cfg(not(target_os = "windows"))]
    {
        MANAGED_HOTSPOT_ACTIVE.store(false, Ordering::SeqCst);
        Ok(())
    }
}

/// Fast-path synchronous teardown called BEFORE killing `vxray-tun.exe` on Disconnect,
/// TUN toggle off, or app Quit. Returns immediately (0ms) when Vxray did not start a hotspot.
pub fn stop_if_active_sync() {
    if !is_managed_active() {
        return;
    }
    let _ = stop_vpn_hotspot();
}

pub fn unbind_ics_before_tun_restart_sync() {
    #[cfg(target_os = "windows")]
    win_impl::unbind_ics_only();
}

pub fn rebind_ics_after_tun_restart_sync() -> bool {
    #[cfg(target_os = "windows")]
    {
        win_impl::rebind_ics_after_tun_restart()
    }
    #[cfg(not(target_os = "windows"))]
    {
        false
    }
}

// ============================================================================
// Pure-Rust ISO/IEC 18004 QR Code Generator (Byte mode, EC Level M, V1..V9)
// Zero external crate or CDN dependencies; crisp SVG output for Wi-Fi join QR.
// ============================================================================

struct QrVersionSpec {
    version: usize,
    total_codewords: usize,
    ec_per_block: usize,
    num_blocks: usize,
    data_capacity_bytes: usize,
    align_centers: &'static [usize],
}

// Standard ISO/IEC 18004 Level M parameters for Versions 1..9
const QR_M_SPECS: &[QrVersionSpec] = &[
    QrVersionSpec { version: 1, total_codewords: 26,  ec_per_block: 10, num_blocks: 1, data_capacity_bytes: 14,  align_centers: &[] },
    QrVersionSpec { version: 2, total_codewords: 44,  ec_per_block: 16, num_blocks: 1, data_capacity_bytes: 26,  align_centers: &[6, 18] },
    QrVersionSpec { version: 3, total_codewords: 70,  ec_per_block: 26, num_blocks: 1, data_capacity_bytes: 42,  align_centers: &[6, 22] },
    QrVersionSpec { version: 4, total_codewords: 100, ec_per_block: 18, num_blocks: 2, data_capacity_bytes: 62,  align_centers: &[6, 26] },
    QrVersionSpec { version: 5, total_codewords: 134, ec_per_block: 24, num_blocks: 2, data_capacity_bytes: 84,  align_centers: &[6, 30] },
    QrVersionSpec { version: 6, total_codewords: 172, ec_per_block: 16, num_blocks: 4, data_capacity_bytes: 106, align_centers: &[6, 34] },
    QrVersionSpec { version: 7, total_codewords: 196, ec_per_block: 18, num_blocks: 4, data_capacity_bytes: 122, align_centers: &[6, 22, 38] },
    QrVersionSpec { version: 8, total_codewords: 242, ec_per_block: 22, num_blocks: 4, data_capacity_bytes: 152, align_centers: &[6, 24, 42] },
    QrVersionSpec { version: 9, total_codewords: 292, ec_per_block: 22, num_blocks: 5, data_capacity_bytes: 180, align_centers: &[6, 26, 46] },
];

fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut res = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            res ^= a;
        }
        let hi = (a & 0x80) != 0;
        a <<= 1;
        if hi {
            a ^= 0x1d; // x^8 + x^4 + x^3 + x^2 + 1
        }
        b >>= 1;
    }
    res
}

fn rs_generator_poly(degree: usize) -> Vec<u8> {
    let mut poly = vec![1u8];
    let mut root = 1u8;
    for _ in 0..degree {
        let mut next = vec![0u8; poly.len() + 1];
        for (i, &c) in poly.iter().enumerate() {
            next[i] ^= c;
            next[i + 1] ^= gf_mul(c, root);
        }
        poly = next;
        root = gf_mul(root, 2);
    }
    poly
}

fn rs_remainder(data: &[u8], ec_len: usize) -> Vec<u8> {
    let gen = rs_generator_poly(ec_len);
    let mut rem = vec![0u8; ec_len];
    for &byte in data {
        let factor = byte ^ rem[0];
        rem.rotate_left(1);
        rem[ec_len - 1] = 0;
        for i in 0..ec_len {
            rem[i] ^= gf_mul(gen[i + 1], factor);
        }
    }
    rem
}

fn push_bits(buf: &mut Vec<u8>, bit_len: &mut usize, val: u32, count: usize) {
    for i in (0..count).rev() {
        let bit = ((val >> i) & 1) as u8;
        let byte_idx = *bit_len / 8;
        let bit_pos = 7 - (*bit_len % 8);
        if byte_idx >= buf.len() {
            buf.push(0);
        }
        buf[byte_idx] |= bit << bit_pos;
        *bit_len += 1;
    }
}

pub fn encode_qr_matrix(text: &str) -> Result<(usize, Vec<bool>), String> {
    let payload = text.as_bytes();
    let spec = QR_M_SPECS
        .iter()
        .find(|s| payload.len() <= s.data_capacity_bytes)
        .ok_or_else(|| "QR payload too long".to_string())?;

    let total_data_cw = spec.total_codewords - spec.ec_per_block * spec.num_blocks;

    // 1. Encode Byte mode bit stream (V1..V9 uses 8-bit character count indicator)
    let mut data_cw: Vec<u8> = Vec::with_capacity(total_data_cw);
    let mut bit_len = 0usize;
    push_bits(&mut data_cw, &mut bit_len, 0b0100, 4); // Byte mode
    push_bits(&mut data_cw, &mut bit_len, payload.len() as u32, 8);
    for &b in payload {
        push_bits(&mut data_cw, &mut bit_len, b as u32, 8);
    }
    let cap_bits = total_data_cw * 8;
    let term = (cap_bits - bit_len).min(4);
    push_bits(&mut data_cw, &mut bit_len, 0, term);
    while bit_len % 8 != 0 {
        push_bits(&mut data_cw, &mut bit_len, 0, 1);
    }
    let mut pad_idx = 0usize;
    while data_cw.len() < total_data_cw {
        data_cw.push(if pad_idx % 2 == 0 { 0xEC } else { 0x11 });
        pad_idx += 1;
    }

    // 2. Split into Reed-Solomon blocks (handles uneven group sizes cleanly, e.g., V5/V7/V9)
    let num_short_blocks = spec.num_blocks - (spec.total_codewords % spec.num_blocks);
    let short_block_len = spec.total_codewords / spec.num_blocks;
    let short_data_len = short_block_len - spec.ec_per_block;

    let mut data_blocks: Vec<Vec<u8>> = Vec::with_capacity(spec.num_blocks);
    let mut ec_blocks: Vec<Vec<u8>> = Vec::with_capacity(spec.num_blocks);
    let mut offset = 0usize;
    for b in 0..spec.num_blocks {
        let len = if b < num_short_blocks {
            short_data_len
        } else {
            short_data_len + 1
        };
        let slice = data_cw[offset..offset + len].to_vec();
        offset += len;
        let ec = rs_remainder(&slice, spec.ec_per_block);
        data_blocks.push(slice);
        ec_blocks.push(ec);
    }

    // Interleave data codewords, then EC codewords
    let mut final_cw = Vec::with_capacity(spec.total_codewords);
    let max_data_len = short_data_len + if num_short_blocks < spec.num_blocks { 1 } else { 0 };
    for i in 0..max_data_len {
        for blk in &data_blocks {
            if i < blk.len() {
                final_cw.push(blk[i]);
            }
        }
    }
    for i in 0..spec.ec_per_block {
        for ec in &ec_blocks {
            final_cw.push(ec[i]);
        }
    }

    // 3. Build module grid & function patterns
    let size = spec.version * 4 + 17;
    let mut modules = vec![false; size * size];
    let mut is_func = vec![false; size * size];

    let set_func = |mods: &mut [bool], func: &mut [bool], x: usize, y: usize, dark: bool| {
        let idx = y * size + x;
        mods[idx] = dark;
        func[idx] = true;
    };

    // Finder patterns + separators
    for &(fx, fy) in &[(0usize, 0usize), (size - 7, 0), (0, size - 7)] {
        for dy in -1i32..=7 {
            for dx in -1i32..=7 {
                let x = fx as i32 + dx;
                let y = fy as i32 + dy;
                if x < 0 || y < 0 || x >= size as i32 || y >= size as i32 {
                    continue;
                }
                let in_finder = dx >= 0 && dx <= 6 && dy >= 0 && dy <= 6;
                let dark = in_finder
                    && (dx == 0
                        || dx == 6
                        || dy == 0
                        || dy == 6
                        || (dx >= 2 && dx <= 4 && dy >= 2 && dy <= 4));
                set_func(&mut modules, &mut is_func, x as usize, y as usize, dark);
            }
        }
    }

    // Alignment patterns
    for &cy in spec.align_centers {
        for &cx in spec.align_centers {
            // Skip corners overlapping the 3 finder patterns
            let overlaps_finder = (cx <= 8 && cy <= 8)
                || (cx >= size - 9 && cy <= 8)
                || (cx <= 8 && cy >= size - 9);
            if overlaps_finder {
                continue;
            }
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let dist = dx.abs().max(dy.abs());
                    let dark = dist != 1;
                    set_func(
                        &mut modules,
                        &mut is_func,
                        (cx as i32 + dx) as usize,
                        (cy as i32 + dy) as usize,
                        dark,
                    );
                }
            }
        }
    }

    // Timing patterns
    for i in 8..(size - 8) {
        if !is_func[6 * size + i] {
            set_func(&mut modules, &mut is_func, i, 6, i % 2 == 0);
        }
        if !is_func[i * size + 6] {
            set_func(&mut modules, &mut is_func, 6, i, i % 2 == 0);
        }
    }

    // Reserve format information areas + dark module
    for i in 0..=8 {
        if i != 6 {
            is_func[8 * size + i] = true;
            is_func[i * size + 8] = true;
        }
    }
    for i in (size - 8)..size {
        is_func[8 * size + i] = true;
    }
    for i in (size - 7)..size {
        is_func[i * size + 8] = true;
    }
    set_func(&mut modules, &mut is_func, 8, size - 8, true);

    // Reserve & draw version information for Version >= 7
    if spec.version >= 7 {
        let mut v_bits = (spec.version as u32) << 12;
        let mut rem = v_bits;
        for i in (12..=17).rev() {
            if ((rem >> i) & 1) != 0 {
                rem ^= 0x1F25 << (i - 12);
            }
        }
        v_bits |= rem;
        for i in 0..18 {
            let dark = ((v_bits >> i) & 1) != 0;
            let a = size - 11 + (i % 3);
            let b = i / 3;
            set_func(&mut modules, &mut is_func, a, b, dark);
            set_func(&mut modules, &mut is_func, b, a, dark);
        }
    }

    // 4. Zig-zag data bit placement
    let mut bit_idx = 0usize;
    let total_bits = final_cw.len() * 8;
    let mut right = (size as i32) - 1;
    let mut upward = true;
    while right >= 1 {
        if right == 6 {
            right -= 1;
        }
        for step in 0..size {
            let y = if upward { size - 1 - step } else { step };
            for dx in 0..2 {
                let x = (right - dx) as usize;
                let idx = y * size + x;
                if !is_func[idx] {
                    let dark = if bit_idx < total_bits {
                        let byte = final_cw[bit_idx / 8];
                        ((byte >> (7 - (bit_idx % 8))) & 1) != 0
                    } else {
                        false
                    };
                    modules[idx] = dark;
                    bit_idx += 1;
                }
            }
        }
        upward = !upward;
        right -= 2;
    }

    // 5. Evaluate all 8 mask patterns and pick the lowest penalty score
    let mut best_mask = 0u8;
    let mut best_penalty = u32::MAX;
    let mut best_modules = modules.clone();

    for mask in 0u8..8 {
        let mut candidate = modules.clone();
        for y in 0..size {
            for x in 0..size {
                let idx = y * size + x;
                if is_func[idx] {
                    continue;
                }
                let invert = match mask {
                    0 => (x + y) % 2 == 0,
                    1 => y % 2 == 0,
                    2 => x % 3 == 0,
                    3 => (x + y) % 3 == 0,
                    4 => ((y / 2) + (x / 3)) % 2 == 0,
                    5 => ((x * y) % 2) + ((x * y) % 3) == 0,
                    6 => (((x * y) % 2) + ((x * y) % 3)) % 2 == 0,
                    _ => (((x + y) % 2) + ((x * y) % 3)) % 2 == 0,
                };
                if invert {
                    candidate[idx] = !candidate[idx];
                }
            }
        }
        write_format_bits(&mut candidate, size, mask);
        let pen = qr_penalty(&candidate, size);
        if pen < best_penalty {
            best_penalty = pen;
            best_mask = mask;
            best_modules = candidate;
        }
    }
    let _ = best_mask;

    Ok((size, best_modules))
}

fn write_format_bits(modules: &mut [bool], size: usize, mask: u8) {
    // EC Level M = 0b00, 3-bit mask -> 5-bit data
    let data = ((0b00u32) << 3) | (mask as u32);
    let mut rem = data << 10;
    for i in (10..=14).rev() {
        if ((rem >> i) & 1) != 0 {
            rem ^= 0x537 << (i - 10);
        }
    }
    let bits = ((data << 10) | rem) ^ 0x5412;

    // Copy 1: around top-left finder
    for i in 0..6 {
        modules[i * size + 8] = ((bits >> i) & 1) != 0;
    }
    modules[7 * size + 8] = ((bits >> 6) & 1) != 0;
    modules[8 * size + 8] = ((bits >> 7) & 1) != 0;
    modules[8 * size + 7] = ((bits >> 8) & 1) != 0;
    for i in 9..15 {
        modules[8 * size + (14 - i)] = ((bits >> i) & 1) != 0;
    }

    // Copy 2: bottom-left & top-right
    for i in 0..8 {
        modules[8 * size + (size - 1 - i)] = ((bits >> i) & 1) != 0;
    }
    for i in 8..15 {
        modules[(size - 15 + i) * size + 8] = ((bits >> i) & 1) != 0;
    }
}

fn qr_penalty(modules: &[bool], size: usize) -> u32 {
    let mut score = 0u32;
    // Rule 1: runs of 5+ identical modules in rows & cols
    for y in 0..size {
        let mut run_len = 1u32;
        for x in 1..size {
            if modules[y * size + x] == modules[y * size + x - 1] {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    score += run_len - 2;
                }
                run_len = 1;
            }
        }
        if run_len >= 5 {
            score += run_len - 2;
        }
    }
    for x in 0..size {
        let mut run_len = 1u32;
        for y in 1..size {
            if modules[y * size + x] == modules[(y - 1) * size + x] {
                run_len += 1;
            } else {
                if run_len >= 5 {
                    score += run_len - 2;
                }
                run_len = 1;
            }
        }
        if run_len >= 5 {
            score += run_len - 2;
        }
    }
    // Rule 2: 2x2 blocks
    for y in 0..(size - 1) {
        for x in 0..(size - 1) {
            let c = modules[y * size + x];
            if c == modules[y * size + x + 1]
                && c == modules[(y + 1) * size + x]
                && c == modules[(y + 1) * size + x + 1]
            {
                score += 3;
            }
        }
    }
    // Rule 4: dark ratio balance
    let dark = modules.iter().filter(|&&b| b).count();
    let total = size * size;
    let pct = (dark * 100) / total;
    let diff = pct.abs_diff(50) / 5;
    score += (diff as u32) * 10;
    score
}

pub fn render_wifi_qr_svg(payload: &str) -> Result<String, String> {
    let (size, modules) = encode_qr_matrix(payload)?;
    let quiet = 3usize;
    let vb = size + quiet * 2;
    let mut path = String::with_capacity(size * size * 6);
    for y in 0..size {
        let mut x = 0usize;
        while x < size {
            if modules[y * size + x] {
                let start = x;
                while x < size && modules[y * size + x] {
                    x += 1;
                }
                let run = x - start;
                path.push_str(&format!("M{} {}h{}v1h-{}z", start + quiet, y + quiet, run, run));
            } else {
                x += 1;
            }
        }
    }
    Ok(format!(
        r##"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 {vb} {vb}" shape-rendering="crispEdges" role="img" aria-label="Wi-Fi QR Code"><rect width="{vb}" height="{vb}" rx="2" fill="#FFFFFF"/><path d="{path}" fill="#0D0F12"/></svg>"##
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validate_hotspot_credentials_enforces_wpa2_rules() {
        assert!(validate_hotspot_credentials("", "12345678").is_err());
        assert!(validate_hotspot_credentials("Vxray-VPN", "short").is_err());
        assert!(validate_hotspot_credentials(&"A".repeat(33), "12345678").is_err());
        assert!(validate_hotspot_credentials("Vxray\nBad", "12345678").is_err());
        assert!(validate_hotspot_credentials("Vxray-VPN", &"x".repeat(64)).is_err());
        let (s, p) = validate_hotspot_credentials("  Vxray-VPN  ", "Vxray2026!").unwrap();
        assert_eq!(s, "Vxray-VPN");
        assert_eq!(p, "Vxray2026!");
    }

    #[test]
    fn wifi_qr_payload_escapes_reserved_delimiters() {
        let payload = build_wifi_qr_payload(r#"My;Wi:Fi,"Net\"#, r#"p@ss;w:rd\1"#);
        assert_eq!(
            payload,
            r#"WIFI:T:WPA;S:My\;Wi\:Fi\,\"Net\\;P:p@ss\;w\:rd\\1;;"#
        );
    }

    #[test]
    fn qr_encoder_builds_valid_finder_patterns_and_svg_for_short_and_long_wifi() {
        let short_payload = build_wifi_qr_payload("Vxray-VPN", "Vxray2026!");
        let (size, mods) = encode_qr_matrix(&short_payload).unwrap();
        assert!(size >= 25 && size % 4 == 1);
        assert_eq!(mods.len(), size * size);
        // Top-left 7x7 finder outer ring and 3x3 center must be dark
        assert!(mods[0]);
        assert!(mods[6]);
        assert!(mods[3 * size + 3]);
        assert!(!mods[1 * size + 1]); // inner white ring
        // Dark module at (8, size - 8)
        assert!(mods[(size - 8) * size + 8]);

        let svg = render_wifi_qr_svg(&short_payload).unwrap();
        assert!(svg.starts_with("<svg "));
        assert!(svg.contains("fill=\"#0D0F12\""));

        // Max realistic WPA2 credentials (~112 chars -> Version 7+)
        let long_payload = build_wifi_qr_payload(&"V".repeat(32), &"P".repeat(63));
        let (lsize, lmods) = encode_qr_matrix(&long_payload).unwrap();
        assert!(lsize >= 45);
        assert_eq!(lmods.len(), lsize * lsize);
    }
}
