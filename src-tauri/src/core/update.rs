// ===== In-app update pipeline =====
//
// GitHub is the only release source, and the app ships as an NSIS setup.exe, so an
// "update" is really "fetch the next setup.exe and hand the process over to it": there
// is no patching and the install itself stays the installer's job. The commands here
// cover what the UI needs -- look, fetch, hand over -- plus the system summary the
// support card shows.
//
// Every step is best-effort. A user on a flaky link gets a plain error string back, not
// a panic, and a failed check must never stop the app from working: the UI calls these
// on demand and degrades to a "check failed" card.

use once_cell::sync::Lazy;
use serde::{Deserialize, Serialize};
#[cfg(windows)]
use std::os::windows::process::CommandExt;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

const LATEST_API: &str = "https://api.github.com/repos/Official-V/Vxray/releases/latest";
// GitHub rejects requests without a User-Agent, so identify ourselves.
const USER_AGENT: &str = "Vxray-Updater (github.com/Official-V/Vxray)";

const DL_IDLE: u8 = 0;
const DL_RUNNING: u8 = 1;
const DL_PAUSED: u8 = 2;
const DL_CANCELLED: u8 = 3;

const MIN_VALID_INSTALLER_BYTES: u64 = 512 * 1024; // 512 KB floor rejects HTML error pages

static DOWNLOAD_GEN: AtomicU64 = AtomicU64::new(0);
static DOWNLOAD_CMD: Lazy<tokio::sync::watch::Sender<(u64, u8)>> = Lazy::new(|| {
    let (tx, _rx) = tokio::sync::watch::channel((0u64, DL_IDLE));
    tx
});
// Serializes `.part` file ownership across overlapping download/cancel calls so a cancelled
// download always flushes and closes its Windows file handle before a cancel deletes `.part`
// or a fresh Resume/Download reopens it.
static DOWNLOAD_LOCK: Lazy<tokio::sync::Mutex<()>> = Lazy::new(|| tokio::sync::Mutex::new(()));

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct UpdateInfo {
    pub update_available: bool,
    pub current_version: String,
    pub latest_version: String,
    pub release_title: String,
    pub release_notes: String,
    pub release_url: String,
    pub download_url: Option<String>,
    pub download_size: u64,
    pub published_at: String,
}

#[derive(Serialize, Deserialize, Clone, Default)]
pub struct DownloadProgress {
    pub state: String,
    pub downloaded: u64,
    pub total: u64,
    pub percent: u64,
    pub speed_bps: u64,
    pub eta_secs: Option<u64>,
    pub route: String,
    pub filename: String,
    pub file_path: Option<String>,
    pub error: Option<String>,
}

#[derive(Serialize, Deserialize, Default)]
struct PartialDownloadMeta {
    url: String,
    total: u64,
}

#[derive(Deserialize)]
struct GhRelease {
    tag_name: String,
    name: Option<String>,
    body: Option<String>,
    html_url: String,
    published_at: Option<String>,
    assets: Vec<GhAsset>,
}

#[derive(Deserialize)]
struct GhAsset {
    name: String,
    browser_download_url: String,
    size: u64,
}

// The project releases with two-part numbers (2.1, 2.2 ...) but older tags used three
// (2.0.1), so the comparison has to tolerate both: compare numerically part by part,
// treating a missing part as 0. Anything that fails to parse is not "newer".
fn parse_version(v: &str) -> Vec<u64> {
    v.trim()
        .trim_start_matches(|c: char| c == 'v' || c == 'V')
        .split('.')
        .filter_map(|part| {
            // Keep the leading digits of a part ("2rc1" -> 2).
            let digits: String = part.chars().take_while(|c| c.is_ascii_digit()).collect();
            digits.parse::<u64>().ok()
        })
        .collect()
}

fn is_newer(latest: &str, current: &str) -> bool {
    let l = parse_version(latest);
    let c = parse_version(current);
    let n = l.len().max(c.len());
    for i in 0..n {
        let a = l.get(i).copied().unwrap_or(0);
        let b = c.get(i).copied().unwrap_or(0);
        if a != b {
            return a > b;
        }
    }
    false
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchFamily {
    X64,
    X32,
    Arm64,
    Universal,
}

fn target_arch_family(arch: &str) -> Option<ArchFamily> {
    match arch.to_ascii_lowercase().as_str() {
        "x86_64" | "amd64" | "x64" => Some(ArchFamily::X64),
        "x86" | "i686" | "i386" | "x32" => Some(ArchFamily::X32),
        "aarch64" | "arm64" => Some(ArchFamily::Arm64),
        _ => None,
    }
}

fn name_tokens(name: &str) -> Vec<String> {
    let norm = name
        .to_ascii_lowercase()
        .replace("x86_64", "x8664")
        .replace("x86-64", "x8664")
        .replace("win32", "x32")
        .replace("win64", "x64");
    norm.split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|t| !t.is_empty())
        .map(|t| t.to_string())
        .collect()
}

fn detect_asset_arch(tokens: &[String]) -> Option<ArchFamily> {
    if tokens.iter().any(|t| matches!(t.as_str(), "x64" | "amd64" | "x8664")) {
        Some(ArchFamily::X64)
    } else if tokens
        .iter()
        .any(|t| matches!(t.as_str(), "x32" | "x86" | "i686" | "i386" | "ia32"))
    {
        Some(ArchFamily::X32)
    } else if tokens.iter().any(|t| matches!(t.as_str(), "arm64" | "aarch64")) {
        Some(ArchFamily::Arm64)
    } else if tokens.iter().any(|t| t == "universal") {
        Some(ArchFamily::Universal)
    } else {
        None
    }
}

fn pick_asset_for<'a>(
    assets: &'a [GhAsset],
    os: &str,
    arch: &str,
    prefer_appimage: bool,
    is_debian: bool,
) -> Option<&'a GhAsset> {
    let target_arch = target_arch_family(arch);
    let parsed: Vec<(&GhAsset, String, Vec<String>, Option<ArchFamily>)> = assets
        .iter()
        .map(|a| {
            let low = a.name.to_ascii_lowercase();
            let toks = name_tokens(&low);
            let a_arch = detect_asset_arch(&toks);
            (a, low, toks, a_arch)
        })
        .collect();

    let is_exact_arch = |a_arch: Option<ArchFamily>| target_arch.is_some() && a_arch == target_arch;
    let is_untagged = |a_arch: Option<ArchFamily>| a_arch.is_none();
    let is_universal = |a_arch: Option<ArchFamily>| a_arch == Some(ArchFamily::Universal);
    let has_tok = |toks: &[String], needle: &str| toks.iter().any(|t| t == needle);

    match os {
        "windows" => {
            let non_portable_exe = |low: &str, toks: &[String]| {
                low.ends_with(".exe") && !has_tok(toks, "portable")
            };
            let tiers: [&dyn Fn(&str, &[String], Option<ArchFamily>) -> bool; 6] = [
                &|low, toks, a| low.ends_with(".exe") && has_tok(toks, "setup") && is_exact_arch(a),
                &|low, _toks, a| low.ends_with(".msi") && is_exact_arch(a),
                &|low, toks, a| non_portable_exe(low, toks) && is_exact_arch(a),
                &|low, toks, a| low.ends_with(".exe") && has_tok(toks, "setup") && is_untagged(a),
                &|low, _toks, a| low.ends_with(".msi") && is_untagged(a),
                &|low, toks, a| non_portable_exe(low, toks) && is_untagged(a),
            ];
            for pred in tiers {
                if let Some((a, _, _, _)) = parsed.iter().find(|(_, l, t, arch)| pred(l, t, *arch)) {
                    return Some(a);
                }
            }
            None
        }
        "macos" => {
            let is_archive = |low: &str| low.ends_with(".app.tar.gz") || low.ends_with(".tar.gz") || low.ends_with(".zip");
            let tiers: [&dyn Fn(&str, &[String], Option<ArchFamily>) -> bool; 9] = [
                &|low, _t, a| low.ends_with(".dmg") && is_exact_arch(a),
                &|low, _t, a| low.ends_with(".dmg") && is_universal(a),
                &|low, _t, a| low.ends_with(".dmg") && is_untagged(a),
                &|low, _t, a| low.ends_with(".pkg") && is_exact_arch(a),
                &|low, _t, a| low.ends_with(".pkg") && is_universal(a),
                &|low, _t, a| low.ends_with(".pkg") && is_untagged(a),
                &|low, _t, a| is_archive(low) && is_exact_arch(a),
                &|low, _t, a| is_archive(low) && is_universal(a),
                &|low, _t, a| is_archive(low) && is_untagged(a),
            ];
            for pred in tiers {
                if let Some((a, _, _, _)) = parsed.iter().find(|(_, l, t, arch)| pred(l, t, *arch)) {
                    return Some(a);
                }
            }
            None
        }
        _ => {
            // Linux: match running packaging format (AppImage vs .deb) without ever crossing architectures.
            let prefer_deb = !prefer_appimage && is_debian;
            let tiers: [&dyn Fn(&str, &[String], Option<ArchFamily>) -> bool; 4] = if prefer_deb {
                [
                    &|low, _t, a| low.ends_with(".deb") && is_exact_arch(a),
                    &|low, _t, a| low.ends_with(".deb") && is_untagged(a),
                    &|low, _t, a| low.ends_with(".appimage") && is_exact_arch(a),
                    &|low, _t, a| low.ends_with(".appimage") && is_untagged(a),
                ]
            } else {
                [
                    &|low, _t, a| low.ends_with(".appimage") && is_exact_arch(a),
                    &|low, _t, a| low.ends_with(".appimage") && is_untagged(a),
                    &|low, _t, a| low.ends_with(".deb") && is_exact_arch(a),
                    &|low, _t, a| low.ends_with(".deb") && is_untagged(a),
                ]
            };
            for pred in tiers {
                if let Some((a, _, _, _)) = parsed.iter().find(|(_, l, t, arch)| pred(l, t, *arch)) {
                    return Some(a);
                }
            }
            None
        }
    }
}

fn pick_asset(assets: &[GhAsset]) -> Option<&GhAsset> {
    let prefer_appimage = std::env::var_os("APPIMAGE").is_some();
    let is_debian = cfg!(target_os = "linux") && std::path::Path::new("/etc/debian_version").exists();
    pick_asset_for(
        assets,
        std::env::consts::OS,
        std::env::consts::ARCH,
        prefer_appimage,
        is_debian,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn two_part_release_matches_three_part_manifest() {
        // The release tag is "2.1" and the manifest carries "2.1.0"; that is the same
        // release, not an update.
        assert!(!is_newer("2.1", "2.1.0"));
        assert!(!is_newer("v2.1", "2.1.0"));
    }

    #[test]
    fn next_release_is_detected() {
        assert!(is_newer("2.2", "2.1.0"));
        assert!(is_newer("2.1.1", "2.1.0"));
        assert!(is_newer("3.0", "2.9"));
    }

    #[test]
    fn older_release_is_not_an_update() {
        assert!(!is_newer("2.0", "2.1.0"));
        assert!(!is_newer("2.1", "2.2"));
    }

    #[test]
    fn unparseable_tag_is_not_treated_as_newer() {
        assert!(!is_newer("not-a-version", "2.1.0"));
    }

    #[test]
    fn display_drops_trailing_zero() {
        assert_eq!(display_version("2.1.0"), "2.1");
        assert_eq!(display_version("2.1"), "2.1");
        // A real patch number survives.
        assert_eq!(display_version("2.1.5"), "2.1.5");
    }

    #[test]
    fn prefers_a_setup_tagged_for_the_running_architecture() {
        let assets = [
            GhAsset { name: "Vxray_portable.zip".into(), browser_download_url: "a".into(), size: 1 },
            GhAsset { name: "Vxray_setup.exe".into(), browser_download_url: "b".into(), size: 2 },
            GhAsset { name: "Vxray-2.2_x64-setup.exe".into(), browser_download_url: "c".into(), size: 3 },
            GhAsset { name: "Vxray-2.2_x32-setup.exe".into(), browser_download_url: "d".into(), size: 4 },
            GhAsset { name: "Vxray_2.2_amd64.AppImage".into(), browser_download_url: "e".into(), size: 5 },
            GhAsset { name: "Vxray_2.2_amd64.deb".into(), browser_download_url: "f".into(), size: 6 },
            GhAsset { name: "Vxray_2.2_aarch64.dmg".into(), browser_download_url: "g".into(), size: 7 },
            GhAsset { name: "Vxray_2.2_x86_64.dmg".into(), browser_download_url: "h".into(), size: 8 },
        ];
        // Windows x64 vs x32 (must never pick wrong arch)
        assert_eq!(pick_asset_for(&assets, "windows", "x86_64", false, false).unwrap().name, "Vxray-2.2_x64-setup.exe");
        assert_eq!(pick_asset_for(&assets, "windows", "x86", false, false).unwrap().name, "Vxray-2.2_x32-setup.exe");
        assert!(pick_asset_for(&assets, "windows", "aarch64", false, false).is_some()); // falls back to untagged Vxray_setup.exe

        // Linux: AppImage runtime vs Debian native vs unsupported arch
        assert_eq!(pick_asset_for(&assets, "linux", "x86_64", true, true).unwrap().name, "Vxray_2.2_amd64.AppImage");
        assert_eq!(pick_asset_for(&assets, "linux", "x86_64", false, true).unwrap().name, "Vxray_2.2_amd64.deb");
        assert_eq!(pick_asset_for(&assets, "linux", "x86_64", false, false).unwrap().name, "Vxray_2.2_amd64.AppImage");
        assert!(pick_asset_for(&assets, "linux", "aarch64", false, false).is_none());

        // macOS: Apple Silicon vs Intel x86_64 (x86_64 must NOT mis-match x86/x32!)
        assert_eq!(pick_asset_for(&assets, "macos", "aarch64", false, false).unwrap().name, "Vxray_2.2_aarch64.dmg");
        assert_eq!(pick_asset_for(&assets, "macos", "x86_64", false, false).unwrap().name, "Vxray_2.2_x86_64.dmg");

        // Universal macOS fallback
        let uni = [GhAsset { name: "Vxray_2.2_universal.dmg".into(), browser_download_url: "u".into(), size: 9 }];
        assert_eq!(pick_asset_for(&uni, "macos", "aarch64", false, false).unwrap().name, "Vxray_2.2_universal.dmg");

        // Untagged Windows fallback
        let fallback = [GhAsset { name: "Vxray_setup.exe".into(), browser_download_url: "b".into(), size: 2 }];
        assert_eq!(pick_asset_for(&fallback, "windows", "x86_64", false, false).unwrap().name, "Vxray_setup.exe");
    }

    #[test]
    fn sanitize_filename_strips_query_and_traversal() {
        assert_eq!(
            clean_filename_from_url("https://github.com/Official-V/Vxray/releases/download/v2.3/Vxray_2.3_x64-setup.exe?token=abc"),
            "Vxray_2.3_x64-setup.exe"
        );
        assert_eq!(
            clean_filename_from_url("https://example.com/..%2Fevil/installer.exe#frag"),
            "installer.exe"
        );
        assert_eq!(clean_filename_from_url("https://example.com/"), "vxray-installer.exe");
    }

    #[test]
    fn validate_installer_rejects_html_and_truncated_files() {
        let tmp = std::env::temp_dir().join("vxray_update_validate_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let html_file = tmp.join("fake-setup.exe");
        let mut fake_html = b"<html><body>502 Bad Gateway</body></html>".to_vec();
        fake_html.resize((MIN_VALID_INSTALLER_BYTES + 16) as usize, b' ');
        std::fs::write(&html_file, &fake_html).unwrap();
        #[cfg(windows)]
        assert!(validate_installer_file(&html_file, None).is_err());

        let valid_pe = tmp.join("valid-setup.exe");
        let mut mz = vec![0u8; (MIN_VALID_INSTALLER_BYTES + 64) as usize];
        mz[0] = b'M';
        mz[1] = b'Z';
        std::fs::write(&valid_pe, &mz).unwrap();
        assert!(validate_installer_file(&valid_pe, Some(mz.len() as u64)).is_ok());
        // Mismatched expected size must fail
        assert!(validate_installer_file(&valid_pe, Some(mz.len() as u64 + 1024)).is_err());

        let tiny = tmp.join("tiny-setup.exe");
        std::fs::write(&tiny, b"MZtiny").unwrap();
        assert!(validate_installer_file(&tiny, None).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn download_cmd_watch_updates_with_zero_subscribers() {
        let gen = DOWNLOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = DOWNLOAD_CMD.send_replace((gen, DL_RUNNING));
        let rx = DOWNLOAD_CMD.subscribe();
        assert_eq!(*rx.borrow(), (gen, DL_RUNNING));
        let _ = DOWNLOAD_CMD.send_replace((gen, DL_PAUSED));
        assert_eq!(*rx.borrow(), (gen, DL_PAUSED));
        let _ = DOWNLOAD_CMD.send_replace((gen, DL_CANCELLED));
        assert_eq!(*rx.borrow(), (gen, DL_CANCELLED));
    }

    #[test]
    fn running_guard_resets_stale_running_but_preserves_paused() {
        let gen = DOWNLOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = DOWNLOAD_CMD.send_replace((gen, DL_RUNNING));
        {
            let _g = DownloadRunningGuard(gen);
        }
        assert_eq!(*DOWNLOAD_CMD.borrow(), (gen, DL_IDLE));

        let gen2 = DOWNLOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
        let _ = DOWNLOAD_CMD.send_replace((gen2, DL_RUNNING));
        {
            let _g = DownloadRunningGuard(gen2);
            let _ = DOWNLOAD_CMD.send_replace((gen2, DL_PAUSED));
        }
        assert_eq!(*DOWNLOAD_CMD.borrow(), (gen2, DL_PAUSED));
    }

    #[test]
    fn prune_stale_installers_keeps_newer_partials_and_drops_older_or_current() {
        let tmp = std::env::temp_dir().join("vxray_prune_stale_test");
        let _ = std::fs::remove_dir_all(&tmp);
        std::fs::create_dir_all(&tmp).unwrap();

        let old_exe = tmp.join("Vxray_2.2_x64-setup.exe");
        let cur_exe = tmp.join("Vxray_2.3_x64-setup.exe");
        let next_part = tmp.join("Vxray_2.4_x64-setup.exe.part");
        let next_meta = tmp.join("Vxray_2.4_x64-setup.exe.meta.json");
        std::fs::write(&old_exe, b"old").unwrap();
        std::fs::write(&cur_exe, b"cur").unwrap();
        std::fs::write(&next_part, b"partial").unwrap();
        std::fs::write(&next_meta, b"{}").unwrap();

        prune_stale_installers_in_dir(&tmp, "2.3.0");

        assert!(!old_exe.exists());
        assert!(!cur_exe.exists());
        assert!(next_part.exists());
        assert!(next_meta.exists());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn download_url_validator_pins_official_vxray_github_releases_only() {
        assert!(validate_update_download_url(
            "https://github.com/Official-V/Vxray/releases/download/v2.3/Vxray_2.3_x64-setup.exe"
        )
        .is_ok());
        assert!(validate_update_download_url(
            "https://github.com/Official-V/Vxray/releases/download/v2.3/Vxray_2.3_amd64.AppImage"
        )
        .is_ok());
        assert!(validate_update_download_url(
            "http://github.com/Official-V/Vxray/releases/download/v2.3/Vxray_2.3_x64-setup.exe"
        )
        .is_err());
        assert!(validate_update_download_url(
            "https://evil.com/Official-V/Vxray/releases/download/v2.3/Vxray_2.3_x64-setup.exe"
        )
        .is_err());
        assert!(validate_update_download_url(
            "https://github.com/Attacker/Vxray/releases/download/v2.3/Vxray_2.3_x64-setup.exe"
        )
        .is_err());
        assert!(validate_update_download_url(
            "https://github.com/Official-V/Vxray/releases/download/v2.3/malware.bat"
        )
        .is_err());
        assert!(validate_update_download_url(
            "https://github.com/Official-V/Vxray/releases/download/v2.3/../other/setup.exe"
        )
        .is_err());
    }

    #[test]
    fn installer_path_containment_blocks_outside_and_non_installer_files() {
        let tmp = std::env::temp_dir().join("vxray_install_contain_test");
        let _ = std::fs::remove_dir_all(&tmp);
        let allowed = tmp.join("VxrayUpdate");
        let outside = tmp.join("Outside");
        std::fs::create_dir_all(&allowed).unwrap();
        std::fs::create_dir_all(&outside).unwrap();

        let good = allowed.join("Vxray_2.3_x64-setup.exe");
        let bad_ext = allowed.join("payload.bat");
        let bad_dir = outside.join("Vxray_2.3_x64-setup.exe");
        std::fs::write(&good, b"MZ").unwrap();
        std::fs::write(&bad_ext, b"echo hi").unwrap();
        std::fs::write(&bad_dir, b"MZ").unwrap();

        assert!(validate_installer_path_in_dir(&good, &allowed).is_ok());
        assert!(validate_installer_path_in_dir(&bad_ext, &allowed).is_err());
        assert!(validate_installer_path_in_dir(&bad_dir, &allowed).is_err());

        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn sha256_hex_matches_nist_vectors() {
        assert_eq!(
            sha256_hex(b""),
            "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855"
        );
        assert_eq!(
            sha256_hex(b"abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
    }
}

const ALLOWED_INSTALLER_EXTS: &[&str] = &[".exe", ".msi", ".appimage", ".deb", ".dmg", ".pkg"];

fn has_allowed_installer_extension(name_lower: &str) -> bool {
    ALLOWED_INSTALLER_EXTS.iter().any(|ext| name_lower.ends_with(ext))
}

/// Only HTTPS GitHub release downloads belonging to `Official-V/Vxray` with an
/// allowed installer file extension are accepted.
fn validate_update_download_url(raw: &str) -> Result<(), String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err("no download URL for this release".into());
    }
    let raw_lower = trimmed.to_ascii_lowercase();
    if raw_lower.contains("..") || raw_lower.contains("%2e%2e") || trimmed.contains('\\') {
        return Err("invalid release asset path".into());
    }
    let parsed = url::Url::parse(trimmed).map_err(|_| "invalid update download URL".to_string())?;
    if parsed.scheme() != "https" {
        return Err("update download URL must use HTTPS".into());
    }
    if parsed.host_str() != Some("github.com") {
        return Err("update download host must be github.com".into());
    }
    let path = parsed.path();
    let Some(rest) = path.strip_prefix("/Official-V/Vxray/releases/download/") else {
        return Err("update download URL must belong to Official-V/Vxray releases".into());
    };
    let mut segs = rest.split('/');
    let tag = segs.next().unwrap_or("");
    let filename = segs.next().unwrap_or("");
    if tag.is_empty() || filename.is_empty() || segs.next().is_some() {
        return Err("invalid release asset path".into());
    }
    if !has_allowed_installer_extension(&filename.to_ascii_lowercase()) {
        return Err("release asset is not a supported installer format".into());
    }
    Ok(())
}

fn is_allowed_download_redirect_host(host: &str) -> bool {
    matches!(
        host.to_ascii_lowercase().as_str(),
        "github.com"
            | "objects.githubusercontent.com"
            | "release-assets.githubusercontent.com"
            | "github-releases.githubusercontent.com"
            | "codeload.github.com"
    )
}

/// Ensures `install_update` can only ever execute a real canonicalized installer
/// file living directly inside `VxrayUpdate` with an allowed installer extension.
fn validate_installer_path_in_dir(
    path: &std::path::Path,
    allowed_dir: &std::path::Path,
) -> Result<std::path::PathBuf, String> {
    let canon_dir = std::fs::canonicalize(allowed_dir)
        .map_err(|_| "update directory is not accessible".to_string())?;
    let canon_file = std::fs::canonicalize(path)
        .map_err(|_| "installer file was not found".to_string())?;
    if !canon_file.starts_with(&canon_dir) || canon_file.parent() != Some(canon_dir.as_path()) {
        return Err("refused to launch installer outside the VxrayUpdate folder".into());
    }
    let fname = canon_file
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    if !has_allowed_installer_extension(&fname) {
        return Err("refused to launch unsupported file type".into());
    }
    Ok(canon_file)
}

/// Pure-Rust FIPS 180-4 SHA-256 (zero extra crates) for optional release checksum verification.
fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4,
        0xab1c5ed5, 0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe,
        0x9bdc06a7, 0xc19bf174, 0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f,
        0x4a7484aa, 0x5cb0a9dc, 0x76f988da, 0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7,
        0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967, 0x27b70a85, 0x2e1b2138, 0x4d2c6dfc,
        0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85, 0xa2bfe8a1, 0xa81a664b,
        0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070, 0x19a4c116,
        0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7,
        0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab,
        0x5be0cd19,
    ];
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut padded = data.to_vec();
    padded.push(0x80);
    while (padded.len() % 64) != 56 {
        padded.push(0);
    }
    padded.extend_from_slice(&bit_len.to_be_bytes());

    for chunk in padded.chunks_exact(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes([
                chunk[i * 4],
                chunk[i * 4 + 1],
                chunk[i * 4 + 2],
                chunk[i * 4 + 3],
            ]);
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16]
                .wrapping_add(s0)
                .wrapping_add(w[i - 7])
                .wrapping_add(s1);
        }
        let [mut a, mut b, mut c, mut d, mut e, mut f, mut g, mut hh] = h;
        for i in 0..64 {
            let s1 = e.rotate_right(6) ^ e.rotate_right(11) ^ e.rotate_right(25);
            let ch = (e & f) ^ ((!e) & g);
            let temp1 = hh
                .wrapping_add(s1)
                .wrapping_add(ch)
                .wrapping_add(K[i])
                .wrapping_add(w[i]);
            let s0 = a.rotate_right(2) ^ a.rotate_right(13) ^ a.rotate_right(22);
            let maj = (a & b) ^ (a & c) ^ (b & c);
            let temp2 = s0.wrapping_add(maj);

            hh = g;
            g = f;
            f = e;
            e = d.wrapping_add(temp1);
            d = c;
            c = b;
            b = a;
            a = temp1.wrapping_add(temp2);
        }
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
        h[5] = h[5].wrapping_add(f);
        h[6] = h[6].wrapping_add(g);
        h[7] = h[7].wrapping_add(hh);
    }

    let mut out = String::with_capacity(64);
    for word in h {
        out.push_str(&format!("{:08x}", word));
    }
    out
}

fn extract_release_tag_from_url(raw: &str) -> Option<String> {
    let parsed = url::Url::parse(raw.trim()).ok()?;
    let rest = parsed.path().strip_prefix("/Official-V/Vxray/releases/download/")?;
    let tag = rest.split('/').next()?.trim();
    if tag.is_empty() { None } else { Some(tag.to_string()) }
}

/// Checks if the GitHub release publishes a SHA-256 checksum asset for `filename`.
/// Returns `Ok(None)` when no checksum file is published (so releases without checksum
/// files continue to update normally) or `Ok(Some(expected_hex))` when present.
async fn fetch_expected_sha256_for_asset(
    release_url: &str,
    filename: &str,
    use_proxy: bool,
) -> Result<Option<String>, String> {
    let Some(tag) = extract_release_tag_from_url(release_url) else {
        return Ok(None);
    };
    let api_url = format!(
        "https://api.github.com/repos/Official-V/Vxray/releases/tags/{}",
        urlencoding::encode(&tag)
    );
    let Ok(Some(rel)) = fetch_release_json(&api_url).await else {
        return Ok(None);
    };
    let lower_target = filename.to_ascii_lowercase();
    let per_file_names = [
        format!("{}.sha256", lower_target),
        format!("{}.sha256sum", lower_target),
        format!("{}.sha256.txt", lower_target),
    ];
    let checksum_asset = rel.assets.iter().find(|a| {
        let n = a.name.to_ascii_lowercase();
        per_file_names.iter().any(|p| p == &n)
            || matches!(
                n.as_str(),
                "sha256sums"
                    | "sha256sums.txt"
                    | "checksums"
                    | "checksums.txt"
                    | "sha256sums.sha256"
            )
    });
    let Some(asset) = checksum_asset else {
        return Ok(None);
    };
    if asset.size == 0 || asset.size > 128 * 1024 {
        return Ok(None);
    }
    let client = build_download_client(use_proxy)?;
    let Ok(resp) = client.get(&asset.browser_download_url).send().await else {
        return Ok(None);
    };
    if !resp.status().is_success() {
        return Ok(None);
    }
    let Ok(text) = resp.text().await else {
        return Ok(None);
    };
    let is_single_file = per_file_names
        .iter()
        .any(|p| p == &asset.name.to_ascii_lowercase());
    for line in text.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() || trimmed.starts_with('#') {
            continue;
        }
        let mut parts = trimmed.split_whitespace();
        let Some(hash_tok) = parts.next() else { continue };
        if hash_tok.len() != 64 || !hash_tok.chars().all(|c| c.is_ascii_hexdigit()) {
            continue;
        }
        let name_tok = parts
            .next()
            .map(|s| s.trim_start_matches('*').rsplit(['/', '\\']).next().unwrap_or(s).to_ascii_lowercase());
        if let Some(listed) = name_tok {
            if listed == lower_target {
                return Ok(Some(hash_tok.to_ascii_lowercase()));
            }
        } else if is_single_file {
            return Ok(Some(hash_tok.to_ascii_lowercase()));
        }
    }
    Ok(None)
}

fn local_proxy_alive() -> bool {
    let addr: std::net::SocketAddr = "127.0.0.1:2080".parse().unwrap();
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(150)).is_ok()
}

fn build_api_client(use_local_proxy: bool) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .connect_timeout(Duration::from_secs(12))
        .timeout(Duration::from_secs(25));
    if use_local_proxy {
        let proxy = reqwest::Proxy::all("http://127.0.0.1:2080").map_err(|e| e.to_string())?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|e| e.to_string())
}

fn build_download_client(use_local_proxy: bool) -> Result<reqwest::Client, String> {
    let redirect_policy = reqwest::redirect::Policy::custom(|attempt| {
        if attempt.previous().len() >= 10 {
            return attempt.error("too many redirects");
        }
        let url = attempt.url();
        let ok_scheme = url.scheme() == "https";
        let ok_host = url
            .host_str()
            .map(is_allowed_download_redirect_host)
            .unwrap_or(false);
        if ok_scheme && ok_host {
            attempt.follow()
        } else {
            attempt.error("blocked redirect to untrusted host")
        }
    });
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .redirect(redirect_policy)
        .connect_timeout(Duration::from_secs(20))
        .read_timeout(Duration::from_secs(45));
    if use_local_proxy {
        let proxy = reqwest::Proxy::all("http://127.0.0.1:2080").map_err(|e| e.to_string())?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|e| e.to_string())
}

async fn fetch_release_json(api_url: &str) -> Result<Option<GhRelease>, String> {
    let try_once = |use_proxy: bool| {
        let url = api_url.to_string();
        async move {
            let client = build_api_client(use_proxy)?;
            let resp = client
                .get(&url)
                .header(reqwest::header::ACCEPT_ENCODING, "identity")
                .send()
                .await
                .map_err(|e| format!("network error: {e}"))?;
            if resp.status() == reqwest::StatusCode::NOT_FOUND {
                return Ok(None);
            }
            if !resp.status().is_success() {
                return Err(format!("GitHub returned HTTP {}", resp.status()));
            }
            let bytes = resp
                .bytes()
                .await
                .map_err(|e| format!("network error: {e}"))?;
            let rel: GhRelease = serde_json::from_slice(&bytes)
                .map_err(|e| format!("could not parse release: {e}"))?;
            Ok(Some(rel))
        }
    };

    // Prefer the active local Vxray proxy first when connected so users on filtered networks
    // get instant update checks instead of waiting 12-25s for a direct timeout; automatically
    // fail over to direct if the proxy stalls or fails.
    if local_proxy_alive() {
        match try_once(true).await {
            Ok(res) => Ok(res),
            Err(proxy_err) => try_once(false).await.map_err(|_| proxy_err),
        }
    } else {
        try_once(false).await
    }
}

// The manifest must carry a three-part semver ("2.1.0") because that is what cargo and the
// Windows version-info resource parse, but the releases are published as two-part numbers
// ("2.1"). Dropping a trailing .0 is what keeps the number the user reads in the app and
// the tag they compare it against the same shape.
fn display_version(v: &str) -> String {
    let v = v.trim();
    if v.ends_with(".0") {
        v[..v.len() - 2].to_string()
    } else {
        v.to_string()
    }
}

#[tauri::command]
pub async fn check_for_updates() -> Result<UpdateInfo, String> {
    let rel = fetch_release_json(LATEST_API)
        .await?
        .ok_or_else(|| "GitHub returned HTTP 404".to_string())?;

    let current = env!("CARGO_PKG_VERSION").to_string();
    let asset = pick_asset(&rel.assets);
    Ok(UpdateInfo {
        update_available: is_newer(&rel.tag_name, &current),
        current_version: display_version(&current),
        latest_version: rel.tag_name,
        release_title: rel.name.unwrap_or_default(),
        release_notes: rel.body.unwrap_or_default(),
        release_url: rel.html_url,
        download_url: asset.map(|a| a.browser_download_url.clone()),
        download_size: asset.map(|a| a.size).unwrap_or(0),
        published_at: rel.published_at.unwrap_or_default(),
    })
}

// The "What's new" button on the Support card is labelled against the version the user is
// actually running, but `check_for_updates` can only describe the *latest* release. When the
// installed build is ahead of what GitHub has published -- which is the normal state in the
// days between a build and its release -- those two are different releases, and reusing the
// latest one would answer "what's new in 2.1" with 2.0's notes. This fetches the specific tag
// instead, so the card can never show a version's notes under another version's name.
#[tauri::command]
pub async fn get_release_notes(version: String) -> Result<String, String> {
    let tag = version.trim();
    if tag.is_empty() {
        return Err("no version given".into());
    }
    let url = format!(
        "https://api.github.com/repos/Official-V/Vxray/releases/tags/v{}",
        tag.trim_start_matches('v')
    );
    match fetch_release_json(&url).await? {
        Some(rel) => Ok(rel.body.unwrap_or_default()),
        // A build that has not been published yet has no notes to show.
        None => Ok(String::new()),
    }
}

// Where a finished download lands. A dedicated folder keeps it out of the root of %TEMP%
// and makes the leftovers of an interrupted or completed update easy to remove on the
// next start -- the installer cannot delete itself while it is running.
pub fn update_temp_dir() -> std::path::PathBuf {
    let mut p = std::env::temp_dir();
    p.push("VxrayUpdate");
    let _ = std::fs::create_dir_all(&p);
    p
}

// Runs once at startup on a background thread. Removes installers (and their `.part` /
// `.meta.json` companions) for any version that is not newer than the one now running --
// i.e. the setup.exe that just updated us, or a stale older download -- so %TEMP% does not
// collect a 25 MB file per release. A partial download of a *newer* release is kept so the
// user can still Resume it after restarting the app. Unrecognised leftovers older than three
// days are cleared too. Every step is best-effort; a locked file simply waits for next launch.
pub fn prune_stale_installers() {
    prune_stale_installers_in_dir(&update_temp_dir(), env!("CARGO_PKG_VERSION"));
}

fn prune_stale_installers_in_dir(dir: &std::path::Path, current: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let version_re = regex::Regex::new(r"(\d+(?:\.\d+)+)").ok();
    let max_age = Duration::from_secs(3 * 24 * 3600);
    for entry in entries.flatten() {
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let version = version_re
            .as_ref()
            .and_then(|re| re.captures(&name))
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string());
        let stale = match version {
            Some(v) => !is_newer(&v, current),
            None => entry
                .metadata()
                .and_then(|m| m.modified())
                .ok()
                .and_then(|t| t.elapsed().ok())
                .map(|age| age > max_age)
                .unwrap_or(false),
        };
        if stale {
            let _ = std::fs::remove_file(&path);
        }
    }
}

// Clears the RUNNING flag when a download task ends by any route (error, retries exhausted,
// early `?` return). Without it the shared command channel stayed RUNNING after a failure,
// so reopening the Update Center reported a phantom "downloading" state with no task behind
// it and hid both the Retry button and an already-completed installer. Pause and Cancel set
// their own state first, so this only ever downgrades a stale RUNNING of *this* generation.
struct DownloadRunningGuard(u64);

impl Drop for DownloadRunningGuard {
    fn drop(&mut self) {
        let cur = *DOWNLOAD_CMD.borrow();
        if cur == (self.0, DL_RUNNING) {
            let _ = DOWNLOAD_CMD.send_replace((self.0, DL_IDLE));
        }
    }
}

// Drop the previous run's installer. Best-effort: a locked file just waits for the next
// launch, and a missing folder is not an error.
pub fn cleanup_old_installer() {
    let dir = update_temp_dir();
    let _ = std::fs::remove_dir_all(&dir);
    let _ = std::fs::create_dir_all(&dir);
}

fn parse_content_range_total(header_val: Option<&reqwest::header::HeaderValue>) -> Option<u64> {
    let s = header_val?.to_str().ok()?;
    let (_, total_str) = s.rsplit_once('/')?;
    total_str.trim().parse::<u64>().ok()
}

fn clean_filename_from_url(url: &str) -> String {
    let raw_name = url.rsplit('/').next().unwrap_or("");
    let stripped = raw_name
        .split(['?', '#'])
        .next()
        .unwrap_or("")
        .trim();
    let safe: String = stripped
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-' | '_'))
        .collect();
    if safe.is_empty() || safe == "." || safe == ".." || safe.starts_with('.') {
        if cfg!(windows) {
            "vxray-installer.exe".to_string()
        } else {
            "vxray-installer".to_string()
        }
    } else {
        safe
    }
}

fn part_and_meta_paths(dest: &std::path::Path) -> (std::path::PathBuf, std::path::PathBuf) {
    let base = dest.to_string_lossy();
    (
        std::path::PathBuf::from(format!("{base}.part")),
        std::path::PathBuf::from(format!("{base}.meta.json")),
    )
}

fn read_partial_meta(meta_path: &std::path::Path) -> Option<PartialDownloadMeta> {
    let bytes = std::fs::read(meta_path).ok()?;
    serde_json::from_slice(&bytes).ok()
}

fn write_partial_meta(meta_path: &std::path::Path, url: &str, total: u64) {
    let meta = PartialDownloadMeta {
        url: url.to_string(),
        total,
    };
    if let Ok(bytes) = serde_json::to_vec(&meta) {
        let _ = std::fs::write(meta_path, bytes);
    }
}

fn validate_installer_file(path: &std::path::Path, expected_size: Option<u64>) -> Result<(), String> {
    let meta = std::fs::metadata(path).map_err(|_| "installer file is missing".to_string())?;
    let size = meta.len();
    if size < MIN_VALID_INSTALLER_BYTES {
        return Err("downloaded installer is incomplete or corrupted".to_string());
    }
    if let Some(exp) = expected_size.filter(|&n| n >= MIN_VALID_INSTALLER_BYTES) {
        if size != exp {
            return Err(format!(
                "downloaded size mismatch ({} / {} bytes)",
                size, exp
            ));
        }
    }

    use std::io::Read;
    let mut f = std::fs::File::open(path).map_err(|e| format!("cannot read installer: {e}"))?;
    let mut header = [0u8; 8];
    let n = f.read(&mut header).map_err(|e| format!("cannot read installer: {e}"))?;
    let lower = path.to_string_lossy().to_ascii_lowercase();

    #[cfg(windows)]
    {
        if lower.ends_with(".exe") && (n < 2 || &header[..2] != b"MZ") {
            return Err("downloaded file is not a valid Windows installer".to_string());
        }
    }
    #[cfg(target_os = "linux")]
    {
        if lower.ends_with(".appimage") && (n < 4 || &header[..4] != b"\x7fELF") {
            return Err("downloaded file is not a valid AppImage binary".to_string());
        }
        if lower.ends_with(".deb") && (n < 8 || &header[..8] != b"!<arch>\n") {
            return Err("downloaded file is not a valid .deb package".to_string());
        }
    }
    let _ = (n, lower, header);
    Ok(())
}

fn emit_progress(app: &AppHandle, progress: DownloadProgress) {
    let _ = app.emit("update-download-progress", progress);
}

#[tauri::command]
pub fn get_update_download_state(url: String, expected_size: Option<u64>) -> DownloadProgress {
    let filename = clean_filename_from_url(&url);
    if url.is_empty() {
        return DownloadProgress {
            state: "idle".to_string(),
            filename,
            ..Default::default()
        };
    }

    let dest = update_temp_dir().join(&filename);
    let (part_path, meta_path) = part_and_meta_paths(&dest);
    let (_, active_cmd) = *DOWNLOAD_CMD.borrow();

    // Check if an already-completed, valid installer is ready on disk
    if active_cmd != DL_RUNNING && dest.exists() && validate_installer_file(&dest, expected_size).is_ok() {
        let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        return DownloadProgress {
            state: "completed".to_string(),
            downloaded: size,
            total: size,
            percent: 100,
            speed_bps: 0,
            eta_secs: Some(0),
            route: String::new(),
            filename,
            file_path: Some(dest.to_string_lossy().into_owned()),
            error: None,
        };
    }

    // Check if a resumable `.part` file exists for this exact URL
    if part_path.exists() {
        let meta = read_partial_meta(&meta_path);
        let url_matches = meta.as_ref().map(|m| m.url == url).unwrap_or(false);
        if url_matches {
            let downloaded = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            let total = meta
                .as_ref()
                .map(|m| m.total)
                .filter(|&t| t > 0)
                .or(expected_size)
                .unwrap_or(0);
            if downloaded > 0 {
                let percent = if total > 0 {
                    downloaded.min(total) * 100 / total
                } else {
                    0
                };
                return DownloadProgress {
                    state: if active_cmd == DL_RUNNING {
                        "downloading".to_string()
                    } else {
                        "paused".to_string()
                    },
                    downloaded,
                    total,
                    percent,
                    speed_bps: 0,
                    eta_secs: None,
                    route: String::new(),
                    filename,
                    file_path: None,
                    error: None,
                };
            }
        }
    }

    DownloadProgress {
        state: "idle".to_string(),
        downloaded: 0,
        total: expected_size.unwrap_or(0),
        percent: 0,
        speed_bps: 0,
        eta_secs: None,
        route: String::new(),
        filename,
        file_path: None,
        error: None,
    }
}

#[tauri::command]
pub fn pause_update_download() -> Result<(), String> {
    let gen = DOWNLOAD_GEN.load(Ordering::SeqCst);
    let _ = DOWNLOAD_CMD.send_replace((gen, DL_PAUSED));
    Ok(())
}

#[tauri::command]
pub async fn cancel_update_download(app: AppHandle, url: Option<String>) -> Result<(), String> {
    let gen = DOWNLOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = DOWNLOAD_CMD.send_replace((gen, DL_CANCELLED));

    // Wait for any active download task to notice DL_CANCELLED and drop its Windows file handle
    // on `.part` so `remove_file` never hits ERROR_SHARING_VIOLATION.
    let _dl_guard = DOWNLOAD_LOCK.lock().await;
    if DOWNLOAD_GEN.load(Ordering::SeqCst) != gen {
        // A newer download already started after this cancel; do not touch its files.
        return Ok(());
    }

    if let Some(u) = url.filter(|s| !s.is_empty()) {
        let filename = clean_filename_from_url(&u);
        let dest = update_temp_dir().join(&filename);
        let (part_path, meta_path) = part_and_meta_paths(&dest);
        let _ = std::fs::remove_file(&part_path);
        let _ = std::fs::remove_file(&meta_path);
        let _ = std::fs::remove_file(&dest);
        emit_progress(
            &app,
            DownloadProgress {
                state: "cancelled".to_string(),
                filename,
                ..Default::default()
            },
        );
    } else {
        cleanup_old_installer();
        emit_progress(
            &app,
            DownloadProgress {
                state: "cancelled".to_string(),
                ..Default::default()
            },
        );
    }
    Ok(())
}

#[tauri::command]
pub async fn download_update(
    app: AppHandle,
    url: String,
    expected_size: Option<u64>,
) -> Result<String, String> {
    validate_update_download_url(&url)?;

    let filename = clean_filename_from_url(&url);
    let dest = update_temp_dir().join(&filename);
    let (part_path, meta_path) = part_and_meta_paths(&dest);

    // Start a brand-new active download generation (immediately wakes and stops any overlapping
    // download so it drops its Windows file handle before we acquire DOWNLOAD_LOCK).
    let my_gen = DOWNLOAD_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = DOWNLOAD_CMD.send_replace((my_gen, DL_RUNNING));
    let mut cmd_rx = DOWNLOAD_CMD.subscribe();
    let _running_guard = DownloadRunningGuard(my_gen);

    let _dl_guard = DOWNLOAD_LOCK.lock().await;
    if DOWNLOAD_GEN.load(Ordering::SeqCst) != my_gen {
        return Err("CANCELLED".to_string());
    }

    // Re-check final artifact under the lock in case an earlier download just completed
    if dest.exists() && validate_installer_file(&dest, expected_size).is_ok() {
        let size = std::fs::metadata(&dest).map(|m| m.len()).unwrap_or(0);
        let path_str = dest.to_string_lossy().into_owned();
        emit_progress(
            &app,
            DownloadProgress {
                state: "completed".to_string(),
                downloaded: size,
                total: size,
                percent: 100,
                speed_bps: 0,
                eta_secs: Some(0),
                route: String::new(),
                filename,
                file_path: Some(path_str.clone()),
                error: None,
            },
        );
        return Ok(path_str);
    } else if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }

    // Resume existing `.part` if it matches this exact URL; otherwise start clean
    let mut total: u64 = expected_size.unwrap_or(0);
    let mut downloaded: u64 = 0;
    if part_path.exists() {
        let meta = read_partial_meta(&meta_path);
        if meta.as_ref().map(|m| m.url == url).unwrap_or(false) {
            downloaded = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            if total == 0 {
                total = meta.as_ref().map(|m| m.total).unwrap_or(0);
            }
            if total > 0 && downloaded > total {
                downloaded = 0;
                let _ = std::fs::remove_file(&part_path);
            }
        } else {
            let _ = std::fs::remove_file(&part_path);
            let _ = std::fs::remove_file(&meta_path);
        }
    }

    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;

    // Prefer the active local Vxray proxy first when connected (avoids ISP throttling on
    // GitHub's release CDN) and automatically fail over to direct if proxy stalls/drops.
    let mut use_proxy = local_proxy_alive();
    let mut last_err = String::new();
    let mut ewma_speed_bps: f64 = 0.0;

    let check_signal = |rx: &tokio::sync::watch::Receiver<(u64, u8)>| -> Option<u8> {
        let (g, st) = *rx.borrow();
        if g != my_gen {
            return Some(DL_CANCELLED);
        }
        if st == DL_PAUSED || st == DL_CANCELLED {
            Some(st)
        } else {
            None
        }
    };

    emit_progress(
        &app,
        DownloadProgress {
            state: "downloading".to_string(),
            downloaded,
            total,
            percent: if total > 0 { downloaded.min(total) * 100 / total } else { 0 },
            speed_bps: 0,
            eta_secs: None,
            route: if use_proxy { "proxy".into() } else { "direct".into() },
            filename: filename.clone(),
            file_path: None,
            error: None,
        },
    );

    let cleanup_if_cancelled = || {
        let (_, cur_state) = *DOWNLOAD_CMD.borrow();
        if cur_state == DL_CANCELLED {
            let _ = std::fs::remove_file(&part_path);
            let _ = std::fs::remove_file(&meta_path);
        }
    };

    for attempt in 0..8u32 {
        if let Some(sig) = check_signal(&cmd_rx) {
            if sig == DL_PAUSED {
                emit_progress(
                    &app,
                    DownloadProgress {
                        state: "paused".to_string(),
                        downloaded,
                        total,
                        percent: if total > 0 { downloaded.min(total) * 100 / total } else { 0 },
                        speed_bps: 0,
                        eta_secs: None,
                        route: if use_proxy { "proxy".into() } else { "direct".into() },
                        filename: filename.clone(),
                        file_path: None,
                        error: None,
                    },
                );
                return Err("PAUSED".to_string());
            }
            cleanup_if_cancelled();
            return Err("CANCELLED".to_string());
        }

        // Keep `downloaded` strictly synced to the actual bytes flushed on disk before issuing
        // a Range request so a partial write error can never desync the offset.
        if attempt > 0 {
            downloaded = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
            if total > 0 && downloaded > total {
                downloaded = 0;
                let _ = std::fs::remove_file(&part_path);
            }
        }

        let route_label = if use_proxy { "proxy" } else { "direct" }.to_string();
        let client = build_download_client(use_proxy)?;
        let mut req = client
            .get(&url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity");
        if downloaded > 0 {
            req = req.header(reqwest::header::RANGE, format!("bytes={}-", downloaded));
        }

        let send_fut = req.send();
        let resp_res = tokio::select! {
            r = send_fut => Some(r),
            _ = async {
                loop {
                    if check_signal(&cmd_rx).is_some() { break; }
                    if cmd_rx.changed().await.is_err() { break; }
                }
            } => None,
        };

        let Some(resp_result) = resp_res else {
            if let Some(sig) = check_signal(&cmd_rx) {
                if sig == DL_PAUSED {
                    emit_progress(
                        &app,
                        DownloadProgress {
                            state: "paused".to_string(),
                            downloaded,
                            total,
                            percent: if total > 0 { downloaded.min(total) * 100 / total } else { 0 },
                            speed_bps: 0,
                            eta_secs: None,
                            route: route_label,
                            filename: filename.clone(),
                            file_path: None,
                            error: None,
                        },
                    );
                    return Err("PAUSED".to_string());
                }
                cleanup_if_cancelled();
                return Err("CANCELLED".to_string());
            }
            continue;
        };

        let resp = match resp_result {
            Ok(r) => r,
            Err(e) => {
                last_err = format!("network error: {e}");
                use_proxy = if use_proxy { false } else { local_proxy_alive() };
                let backoff_ms = (500u64 * (attempt as u64 + 1)).min(3000);
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                    _ = cmd_rx.changed() => {}
                }
                continue;
            }
        };

        let status = resp.status();
        if status == reqwest::StatusCode::RANGE_NOT_SATISFIABLE && downloaded > 0 {
            if total > 0 && downloaded >= total {
                // Already fully downloaded in `.part` — jump to verification!
                break;
            }
            downloaded = 0;
            let _ = std::fs::remove_file(&part_path);
            continue;
        }
        if !status.is_success() {
            last_err = format!("download failed: HTTP {}", status);
            if status.is_server_error() || status == reqwest::StatusCode::TOO_MANY_REQUESTS {
                use_proxy = if use_proxy { false } else { local_proxy_alive() };
                tokio::select! {
                    _ = tokio::time::sleep(Duration::from_millis(900)) => {}
                    _ = cmd_rx.changed() => {}
                }
                continue;
            }
            emit_progress(
                &app,
                DownloadProgress {
                    state: "error".to_string(),
                    downloaded,
                    total,
                    percent: if total > 0 { downloaded.min(total) * 100 / total } else { 0 },
                    speed_bps: 0,
                    eta_secs: None,
                    route: route_label,
                    filename: filename.clone(),
                    file_path: None,
                    error: Some(last_err.clone()),
                },
            );
            return Err(last_err);
        }

        let is_partial = status == reqwest::StatusCode::PARTIAL_CONTENT && downloaded > 0;
        if is_partial {
            if let Some(cr_total) =
                parse_content_range_total(resp.headers().get(reqwest::header::CONTENT_RANGE))
            {
                total = cr_total;
            } else if total == 0 {
                total = downloaded.saturating_add(resp.content_length().unwrap_or(0));
            }
        } else {
            downloaded = 0;
            total = resp.content_length().or(expected_size).unwrap_or(0);
        }
        write_partial_meta(&meta_path, &url, total);

        let mut file = if is_partial {
            tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&part_path)
                .await
                .map_err(|e| format!("cannot write to temp folder: {e}"))?
        } else {
            tokio::fs::File::create(&part_path)
                .await
                .map_err(|e| format!("cannot write to temp folder: {e}"))?
        };

        let mut stream = resp.bytes_stream();
        let mut stream_err: Option<String> = None;
        let mut paused_or_cancelled: Option<u8> = None;
        let mut last_emit = Instant::now();
        let mut window_start = Instant::now();
        let mut window_bytes: u64 = 0;

        loop {
            if let Some(sig) = check_signal(&cmd_rx) {
                paused_or_cancelled = Some(sig);
                break;
            }

            let next_chunk = tokio::select! {
                res = tokio::time::timeout(Duration::from_secs(15), stream.next()) => Some(res),
                _ = async {
                    loop {
                        if check_signal(&cmd_rx).is_some() { break; }
                        if cmd_rx.changed().await.is_err() { break; }
                    }
                } => None,
            };

            let Some(timed) = next_chunk else {
                paused_or_cancelled = check_signal(&cmd_rx).or(Some(DL_CANCELLED));
                break;
            };

            match timed {
                Ok(Some(Ok(chunk))) => {
                    if let Err(e) = file.write_all(&chunk).await {
                        stream_err = Some(format!("disk write failed: {e}"));
                        break;
                    }
                    let n = chunk.len() as u64;
                    downloaded = downloaded.saturating_add(n);
                    window_bytes = window_bytes.saturating_add(n);

                    let now = Instant::now();
                    let elapsed = now.duration_since(last_emit);
                    if elapsed >= Duration::from_millis(150) || (total > 0 && downloaded >= total) {
                        let win_secs = now.duration_since(window_start).as_secs_f64();
                        if win_secs >= 0.25 {
                            let inst_speed = window_bytes as f64 / win_secs;
                            ewma_speed_bps = if ewma_speed_bps <= 1.0 {
                                inst_speed
                            } else {
                                ewma_speed_bps * 0.65 + inst_speed * 0.35
                            };
                            window_start = now;
                            window_bytes = 0;
                        }
                        let speed_bps = ewma_speed_bps.max(0.0) as u64;
                        let percent = if total > 0 {
                            downloaded.min(total) * 100 / total
                        } else {
                            0
                        };
                        let eta_secs = if total > downloaded && speed_bps > 1024 {
                            Some((total - downloaded) / speed_bps)
                        } else {
                            None
                        };
                        emit_progress(
                            &app,
                            DownloadProgress {
                                state: "downloading".to_string(),
                                downloaded,
                                total,
                                percent,
                                speed_bps,
                                eta_secs,
                                route: route_label.clone(),
                                filename: filename.clone(),
                                file_path: None,
                                error: None,
                            },
                        );
                        last_emit = now;
                    }
                }
                Ok(Some(Err(e))) => {
                    stream_err = Some(format!("download interrupted: {e}"));
                    break;
                }
                Ok(None) => {
                    // Clean EOF
                    break;
                }
                Err(_) => {
                    stream_err = Some("connection stalled, retrying...".to_string());
                    break;
                }
            }
        }

        let _ = file.flush().await;
        drop(file);

        if let Some(sig) = paused_or_cancelled {
            if sig == DL_PAUSED {
                emit_progress(
                    &app,
                    DownloadProgress {
                        state: "paused".to_string(),
                        downloaded,
                        total,
                        percent: if total > 0 { downloaded.min(total) * 100 / total } else { 0 },
                        speed_bps: 0,
                        eta_secs: None,
                        route: route_label,
                        filename: filename.clone(),
                        file_path: None,
                        error: None,
                    },
                );
                return Err("PAUSED".to_string());
            }
            cleanup_if_cancelled();
            return Err("CANCELLED".to_string());
        }

        if let Some(err) = stream_err {
            last_err = err;
            // Toggle proxy vs direct on stall/drop while preserving every downloaded byte in `.part`
            use_proxy = if use_proxy { false } else { local_proxy_alive() };
            let backoff_ms = (500u64 * (attempt as u64 + 1)).min(3000);
            tokio::select! {
                _ = tokio::time::sleep(Duration::from_millis(backoff_ms)) => {}
                _ = cmd_rx.changed() => {}
            }
            continue;
        }

        if total == 0 || downloaded >= total {
            break;
        }

        last_err = "download incomplete, resuming...".to_string();
        use_proxy = if use_proxy { false } else { local_proxy_alive() };
        tokio::select! {
            _ = tokio::time::sleep(Duration::from_millis(600)) => {}
            _ = cmd_rx.changed() => {}
        }
    }

    // Handle pause/cancel that arrived during the final attempt's backoff sleep
    if let Some(sig) = check_signal(&cmd_rx) {
        if sig == DL_PAUSED {
            let cur_size = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(downloaded);
            emit_progress(
                &app,
                DownloadProgress {
                    state: "paused".to_string(),
                    downloaded: cur_size,
                    total,
                    percent: if total > 0 { cur_size.min(total) * 100 / total } else { 0 },
                    speed_bps: 0,
                    eta_secs: None,
                    route: if use_proxy { "proxy".into() } else { "direct".into() },
                    filename: filename.clone(),
                    file_path: None,
                    error: None,
                },
            );
            return Err("PAUSED".to_string());
        }
        cleanup_if_cancelled();
        return Err("CANCELLED".to_string());
    }

    // Verify integrity before moving `.part` into final installer path
    let final_size = std::fs::metadata(&part_path).map(|m| m.len()).unwrap_or(0);
    if final_size == 0 || (total > 0 && final_size < total) {
        // Retries are exhausted at this point, so an in-progress hint like "retrying..." would
        // be a lie. Every byte so far is kept in `.part`, so Retry resumes from here.
        let msg = if last_err.is_empty()
            || last_err.ends_with("retrying...")
            || last_err.ends_with("resuming...")
        {
            "connection lost — click Retry to resume where it stopped".to_string()
        } else {
            last_err
        };
        emit_progress(
            &app,
            DownloadProgress {
                state: "error".to_string(),
                downloaded: final_size,
                total,
                percent: if total > 0 { final_size.min(total) * 100 / total } else { 0 },
                speed_bps: 0,
                eta_secs: None,
                route: if use_proxy { "proxy".into() } else { "direct".into() },
                filename: filename.clone(),
                file_path: None,
                error: Some(msg.clone()),
            },
        );
        return Err(msg);
    }

    emit_progress(
        &app,
        DownloadProgress {
            state: "verifying".to_string(),
            downloaded: final_size,
            total: total.max(final_size),
            percent: 100,
            speed_bps: 0,
            eta_secs: Some(0),
            route: if use_proxy { "proxy".into() } else { "direct".into() },
            filename: filename.clone(),
            file_path: None,
            error: None,
        },
    );

    let check_expected = if total > 0 { Some(total) } else { expected_size };
    if let Err(e) = validate_installer_file(&part_path, check_expected) {
        // Corrupt file cannot be resumed safely — wipe `.part` so Retry starts clean
        let _ = std::fs::remove_file(&part_path);
        let _ = std::fs::remove_file(&meta_path);
        emit_progress(
            &app,
            DownloadProgress {
                state: "error".to_string(),
                downloaded: 0,
                total,
                percent: 0,
                speed_bps: 0,
                eta_secs: None,
                route: if use_proxy { "proxy".into() } else { "direct".into() },
                filename: filename.clone(),
                file_path: None,
                error: Some(e.clone()),
            },
        );
        return Err(e);
    }

    // Optional SHA-256 verification when the GitHub release publishes a checksum asset.
    if let Ok(Some(expected_sha)) =
        fetch_expected_sha256_for_asset(&url, &filename, use_proxy).await
    {
        let part_for_hash = part_path.clone();
        let actual_sha = tokio::task::spawn_blocking(move || {
            std::fs::read(&part_for_hash).map(|bytes| sha256_hex(&bytes))
        })
        .await
        .map_err(|e| format!("checksum verification task failed: {e}"))?
        .map_err(|e| format!("could not read installer for checksum: {e}"))?;

        if actual_sha != expected_sha {
            let _ = std::fs::remove_file(&part_path);
            let _ = std::fs::remove_file(&meta_path);
            let msg = "Downloaded installer failed SHA-256 integrity check".to_string();
            emit_progress(
                &app,
                DownloadProgress {
                    state: "error".to_string(),
                    downloaded: 0,
                    total,
                    percent: 0,
                    speed_bps: 0,
                    eta_secs: None,
                    route: if use_proxy { "proxy".into() } else { "direct".into() },
                    filename: filename.clone(),
                    file_path: None,
                    error: Some(msg.clone()),
                },
            );
            return Err(msg);
        }
    }

    if dest.exists() {
        let _ = std::fs::remove_file(&dest);
    }
    if let Err(e) = std::fs::rename(&part_path, &dest) {
        // Cross-device or antivirus brief lock fallback: copy then remove `.part`
        std::fs::copy(&part_path, &dest)
            .map_err(|ce| format!("failed to finalize installer ({e}; {ce})"))?;
        let _ = std::fs::remove_file(&part_path);
    }
    let _ = std::fs::remove_file(&meta_path);

    let _ = DOWNLOAD_CMD.send_replace((my_gen, DL_IDLE));
    let path_str = dest.to_string_lossy().into_owned();
    emit_progress(
        &app,
        DownloadProgress {
            state: "completed".to_string(),
            downloaded: final_size,
            total: final_size,
            percent: 100,
            speed_bps: 0,
            eta_secs: Some(0),
            route: if use_proxy { "proxy".into() } else { "direct".into() },
            filename,
            file_path: Some(path_str.clone()),
            error: None,
        },
    );
    Ok(path_str)
}

// Launch the installer cleanly outside our Job Object and exit smoothly so NSIS can
// replace the installed files without colliding with locked binaries or crashing the UI.
#[tauri::command]
pub async fn install_update(
    app: AppHandle,
    core: tauri::State<'_, std::sync::Mutex<crate::core::manager::CoreManager>>,
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
    path: String,
) -> Result<(), String> {
    let installer = validate_installer_path_in_dir(std::path::Path::new(&path), &update_temp_dir())?;
    validate_installer_file(&installer, None)?;

    // Flush settings and usage stats cleanly before teardown so zero user data is ever lost.
    if let Ok(s) = settings.lock() {
        let _ = s.save();
        s.flush_stats_if_dirty();
    }

    // Release proxy, routes, and core locks on a blocking thread so the UI IPC thread stays responsive.
    let (core_p, tracker_p, tun_p, bin_dir) = {
        let mut c = core.lock().unwrap();
        c.clear_proxy_if(true);
        c.clear_server_host_route();
        (
            c.take_core_process(),
            c.take_tracker_process(),
            c.take_tun_process(),
            c.bin_dir.clone(),
        )
    };
    let _ = bin_dir;

    let _ = tokio::task::spawn_blocking(move || {
        // Tear down any managed VPN Wi-Fi Hotspot & ICS cleanly BEFORE killing Wintun.
        crate::core::hotspot::stop_if_active_sync();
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
    })
    .await;
    {
        let c = core.lock().unwrap();
        c.kill_all_cores();
    }

    // Mark handoff and disable KILL_ON_JOB_CLOSE on our Windows Job Object BEFORE launching
    // the installer. Previously, when Vxray ran elevated or inside an outer job blocking
    // CREATE_BREAKAWAY_FROM_JOB, ShellExecuteW spawned setup.exe as a direct child inside our
    // job and `std::process::exit(0)` immediately killed setup.exe mid-launch!
    crate::HANDING_OFF_TO_ELEVATED.store(true, Ordering::SeqCst);
    crate::set_job_kill_on_close(false);

    let installer_clone = installer.clone();
    let launch_res: Result<(), String> = tokio::task::spawn_blocking(move || {
        #[cfg(windows)]
        {
            use std::os::windows::ffi::OsStrExt;
            const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

            let parent_dir = installer_clone.parent().map(|p| p.to_path_buf());
            let already_admin = crate::core::manager::CoreManager::is_admin();

            // Allow the spawned NSIS installer to take foreground focus cleanly instead of
            // flashing behind other windows in the taskbar.
            unsafe {
                windows_sys::Win32::UI::WindowsAndMessaging::AllowSetForegroundWindow(u32::MAX);
            }

            if already_admin {
                // Already elevated: launch GUI NSIS installer directly (NEVER pass CREATE_NO_WINDOW
                // to a GUI setup executable!) broken away from any job object.
                let mut cmd = std::process::Command::new(&installer_clone);
                if let Some(ref dir) = parent_dir {
                    cmd.current_dir(dir);
                }
                if cmd
                    .creation_flags(CREATE_BREAKAWAY_FROM_JOB)
                    .spawn()
                    .is_ok()
                {
                    return Ok(());
                }
            }

            // Use ShellExecuteW ("open" when already elevated, "runas" when elevation is needed)
            // on a clean COM apartment that is always properly uninitialized on exit.
            let wide: Vec<u16> = installer_clone
                .as_os_str()
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            let dir_wide: Option<Vec<u16>> = parent_dir
                .as_ref()
                .map(|p| p.as_os_str().encode_wide().chain(std::iter::once(0)).collect());
            let verb_str = if already_admin { "open" } else { "runas" };
            let verb_wide: Vec<u16> = std::ffi::OsStr::new(verb_str)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();

            let hinst = unsafe {
                let com_hr = windows_sys::Win32::System::Com::CoInitializeEx(
                    std::ptr::null(),
                    (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                        | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE) as u32,
                );
                let res = windows_sys::Win32::UI::Shell::ShellExecuteW(
                    0 as isize,
                    verb_wide.as_ptr(),
                    wide.as_ptr(),
                    std::ptr::null(),
                    dir_wide.as_ref().map_or(std::ptr::null(), |v| v.as_ptr()),
                    windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL as i32,
                );
                if com_hr >= 0 {
                    windows_sys::Win32::System::Com::CoUninitialize();
                }
                res
            };

            if hinst as usize <= 32 {
                let code = hinst as usize;
                if code == 5 || code == 1223 {
                    return Err("Administrator permission was cancelled. Click Restart & Install to try again.".to_string());
                }
                return Err(format!("Could not start the installer (Windows error {code})"));
            }
            Ok(())
        }

        #[cfg(target_os = "linux")]
        {
            use std::os::unix::fs::PermissionsExt;
            let path_lower = installer_clone.to_string_lossy().to_ascii_lowercase();
            if path_lower.ends_with(".appimage") {
                let _ = std::fs::set_permissions(&installer_clone, std::fs::Permissions::from_mode(0o755));
                let mut launch_target = installer_clone.clone();
                if let Some(current_appimage) = std::env::var_os("APPIMAGE") {
                    let current_path = std::path::PathBuf::from(current_appimage);
                    if let Some(parent) = current_path.parent() {
                        let staged = parent.join(format!(
                            ".{}.new",
                            current_path
                                .file_name()
                                .and_then(|n| n.to_str())
                                .unwrap_or("Vxray.AppImage")
                        ));
                        if std::fs::copy(&installer_clone, &staged).is_ok() {
                            let _ = std::fs::set_permissions(
                                &staged,
                                std::fs::Permissions::from_mode(0o755),
                            );
                            if std::fs::rename(&staged, &current_path).is_ok() {
                                launch_target = current_path;
                            } else {
                                let _ = std::fs::remove_file(&staged);
                            }
                        }
                    }
                }
                std::process::Command::new(&launch_target)
                    .stdin(std::process::Stdio::null())
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null())
                    .spawn()
                    .map_err(|e| format!("could not launch new AppImage: {e}"))?;
            } else if path_lower.ends_with(".deb") {
                let deb_res = std::process::Command::new("pkexec")
                    .args(["dpkg", "-i"])
                    .arg(&installer_clone)
                    .spawn();
                if deb_res.is_err() {
                    let _ = std::process::Command::new("xdg-open").arg(&installer_clone).spawn();
                }
            } else if let Some(dir) = installer_clone.parent() {
                let _ = std::process::Command::new("xdg-open").arg(dir).spawn();
            }
            Ok(())
        }

        #[cfg(target_os = "macos")]
        {
            let path_lower = installer_clone.to_string_lossy().to_ascii_lowercase();
            if path_lower.ends_with(".dmg") || path_lower.ends_with(".pkg") {
                let _ = std::process::Command::new("open").arg(&installer_clone).spawn();
            } else {
                let _ = std::process::Command::new("open").arg("-R").arg(&installer_clone).spawn();
            }
            Ok(())
        }
    })
    .await
    .map_err(|e| format!("installer launch task failed: {e}"))?;

    if let Err(err) = launch_res {
        // Handover did not happen (e.g. user clicked No on UAC) — restore job protection cleanly!
        crate::HANDING_OFF_TO_ELEVATED.store(false, Ordering::SeqCst);
        crate::set_job_kill_on_close(true);
        return Err(err);
    }

    // Return Ok(()) cleanly so WebView resolves the IPC invoke without crashing, then exit gracefully
    // on a detached thread so the NSIS installer has exclusive access to replace binaries.
    let app_for_exit = app.clone();
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_millis(450));
        app_for_exit.exit(0);
        std::thread::sleep(Duration::from_millis(600));
        std::process::exit(0);
    });

    Ok(())
}

#[derive(Serialize)]
pub struct SystemInfo {
    pub app_version: String,
    pub os_name: String,
    pub os_arch: String,
    pub singbox_version: Option<String>,
    pub xray_version: Option<String>,
    pub core_type: String,
}

// Reads the version the bundled cores report for themselves. Falling back to "unknown"
// keeps the support card usable when a binary is missing or the AV stalls it.
//
// This is called from an async command on the same runtime as `check_for_updates`, so it uses
// the async process API under a hard deadline. A synchronous `output()` would park a tokio
// worker for as long as the binary stalls -- an antivirus holding the file, a hung exe, a
// dialog it wants answered -- and this command runs on the very tab open that also triggers
// the update check; a parked worker is how a slow spinner becomes a permanently stuck one.
async fn core_version(bin_dir: &std::path::Path, exe: &str) -> Option<String> {
    let path = bin_dir.join(exe);
    if !path.exists() {
        return None;
    }

    let mut cmd = tokio::process::Command::new(&path);
    cmd.arg("version")
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::null())
        .stdin(std::process::Stdio::null());
    #[cfg(windows)]
    cmd.creation_flags(CREATE_NO_WINDOW);
    let child = cmd
        .kill_on_drop(true)
        .spawn()
        .ok()?;

    // `child` moves into the future, so the deadline below is the only thing standing between
    // this call and a worker parked for the life of the binary.
    let out = match tokio::time::timeout(Duration::from_secs(8), child.wait_with_output()).await {
        Ok(Ok(o)) => o,
        // The binary ran and still failed, or its output could not be read. Either way the
        // version is simply not available, and kill_on_drop has already cleaned up.
        _ => return None,
    };

    if !out.status.success() {
        return None;
    }
    let first = String::from_utf8_lossy(&out.stdout)
        .lines()
        .next()?
        .to_string();
    // "sing-box version 1.11.0" / "Xray 1.8.0 (Xray, Inc.)" -> the bare number.
    let num = first
        .split_whitespace()
        .find(|tok| tok.chars().next().is_some_and(|c| c.is_ascii_digit()))?;
    Some(num.to_string())
}

// Derives the marketing name from the registry.
//
// The obvious value, ProductName, is not trustworthy: setup media for Windows 11
// populated it with the Windows 10 edition table, so a Windows 11 machine happily reports
// "Windows 10 Pro" (verified on build 26200). GetVersionEx then lies the other way once an
// app is not manifested for the newest OS. The one stable signal is the build number:
// major 10 with a build at or above 22000 is Windows 11, and anything below is Windows 10.
// The edition ("Pro") is taken from the tail of ProductName, which is the part of it that
// is actually correct.
#[cfg(windows)]
fn os_name() -> String {
    use winreg::enums::*;
    use winreg::RegKey;
    let hklm = RegKey::predef(HKEY_LOCAL_MACHINE);
    let nt = hklm
        .open_subkey("SOFTWARE\\Microsoft\\Windows NT\\CurrentVersion")
        .ok();

    let Some(nt) = nt else {
        return "Windows".to_string();
    };

    let product: Option<String> = nt.get_value("ProductName").ok();
    let display: Option<String> = nt.get_value("DisplayVersion").ok();
    let major: Option<u32> = nt.get_value("CurrentMajorVersionNumber").ok();
    let build: Option<String> = nt.get_value("CurrentBuild").ok();
    let ubr: Option<u32> = nt.get_value("UBR").ok();

    // "Windows 10 Pro" -> "Pro"; falls back to the whole value when the shape differs.
    let edition = product.as_deref().and_then(|p| {
        let rest = p.strip_prefix("Windows 10 ").or_else(|| p.strip_prefix("Windows 11 "))?;
        Some(rest.to_string())
    });

    let major = major.unwrap_or(10);
    let build_no = build.as_deref().and_then(|b| b.parse::<u32>().ok()).unwrap_or(0);

    let version_name = if major >= 11 || (major == 10 && build_no >= 22000) {
        "Windows 11"
    } else if major == 10 {
        "Windows 10"
    } else {
        "Windows"
    };

    let mut s = version_name.to_string();
    if let Some(ed) = edition {
        s = format!("{s} {ed}");
    }
    if let Some(d) = display {
        s = format!("{s} {d}");
    }
    // The full build number is what identifies the exact cumulative update, so include
    // UBR when it is present.
    match (build.as_deref(), ubr) {
        (Some(b), Some(u)) => s = format!("{s} (build {b}.{u})"),
        (Some(b), None) => s = format!("{s} (build {b})"),
        _ => {}
    }
    s
}

#[cfg(target_os = "macos")]
fn os_name() -> String {
    if let Ok(out) = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .output()
    {
        if out.status.success() {
            let ver = String::from_utf8_lossy(&out.stdout).trim().to_string();
            if !ver.is_empty() {
                return format!("macOS {ver}");
            }
        }
    }
    "macOS".to_string()
}

#[cfg(all(not(windows), not(target_os = "macos")))]
fn os_name() -> String {
    if let Ok(content) = std::fs::read_to_string("/etc/os-release") {
        for line in content.lines() {
            if let Some(val) = line.strip_prefix("PRETTY_NAME=") {
                let clean = val.trim().trim_matches('"');
                if !clean.is_empty() {
                    return clean.to_string();
                }
            }
        }
    }
    "Linux".to_string()
}

// Same resolution CoreManager uses: beside the installed exe, with the _up_ and dev
// fallbacks for a run from the build tree.
fn resolve_bin_dir() -> std::path::PathBuf {
    let app_dir = match std::env::current_exe() {
        Ok(e) => match e.parent() {
            Some(p) => p.to_path_buf(),
            None => return std::path::PathBuf::new(),
        },
        Err(_) => return std::path::PathBuf::new(),
    };
    let mut bin_dir = app_dir.join("bin");
    if !bin_dir.exists() {
        let up = app_dir.join("_up_").join("bin");
        if up.exists() {
            bin_dir = up;
        } else {
            let cwd = std::env::current_dir().unwrap_or_default();
            if cwd.join("bin").exists() {
                bin_dir = cwd.join("bin");
            } else if cwd.parent().map(|p| p.join("bin").exists()).unwrap_or(false) {
                bin_dir = cwd.parent().unwrap().join("bin");
            }
        }
    }
    bin_dir
}

#[tauri::command]
pub async fn get_system_info(
    settings: tauri::State<'_, std::sync::Mutex<crate::core::settings::SettingsManager>>,
) -> Result<SystemInfo, String> {
    let core_type = settings.lock().unwrap().settings.core_choice.clone();
    let bin_dir = resolve_bin_dir();
    // Both cores are asked together: a stalled binary costs its own eight seconds either way,
    // and they are independent of each other.
    let sb_bin = format!("sing-box{}", crate::core::manager::EXE_EXT);
    let xr_bin = format!("xray{}", crate::core::manager::EXE_EXT);
    let (singbox_version, xray_version) = tokio::join!(
        core_version(&bin_dir, &sb_bin),
        core_version(&bin_dir, &xr_bin),
    );
    Ok(SystemInfo {
        app_version: display_version(env!("CARGO_PKG_VERSION")),
        os_name: os_name(),
        os_arch: std::env::consts::ARCH.to_string(),
        singbox_version,
        xray_version,
        core_type,
    })
}

// Cheap version read for the hero badge -- get_system_info also returns this but it
// shells out to both cores, and the badge wants a value long before anyone opens the
// System & Engine card.
#[tauri::command]
pub fn get_app_version() -> String {
    display_version(env!("CARGO_PKG_VERSION"))
}

// Opens a link in the user's browser. Tauri's shell plugin would need a capability entry
// to be callable from the webview, and the project ships without one, so shell-execute
// it from here instead.
#[tauri::command]
pub fn open_external_url(url: String) -> Result<(), String> {
    if !url.starts_with("https://") && !url.starts_with("http://") {
        return Err("only http(s) links may be opened".into());
    }
    #[cfg(windows)]
    {
        use std::os::windows::ffi::OsStrExt;
        let wide: Vec<u16> = std::ffi::OsStr::new(&url)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        unsafe {
            let _ = windows_sys::Win32::System::Com::CoInitializeEx(
                std::ptr::null(),
                (windows_sys::Win32::System::Com::COINIT_APARTMENTTHREADED
                    | windows_sys::Win32::System::Com::COINIT_DISABLE_OLE1DDE) as u32,
            );
            windows_sys::Win32::UI::Shell::ShellExecuteW(
                0 as isize,
                std::ptr::null(),
                wide.as_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL as i32,
            );
        }
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(&url).spawn();
        return Ok(());
    }
    #[cfg(all(not(windows), not(target_os = "macos")))]
    {
        let _ = std::process::Command::new("xdg-open").arg(&url).spawn();
        return Ok(());
    }
}
