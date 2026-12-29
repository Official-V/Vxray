use std::collections::VecDeque;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

pub const MAX_RING_LINES: usize = 500;
const MAX_LOG_FILE_BYTES: u64 = 4 * 1024 * 1024; // 4 MB cap before rotation on startup
const TAIL_CHUNK_BYTES: u64 = 64 * 1024;

/// Bounded in-memory ring buffer of recent core log lines (oldest evicted first).
pub struct LogRing {
    lines: Mutex<VecDeque<String>>,
    capacity: usize,
}

impl Default for LogRing {
    fn default() -> Self {
        Self::new()
    }
}

impl LogRing {
    pub fn new() -> Self {
        Self {
            lines: Mutex::new(VecDeque::with_capacity(MAX_RING_LINES)),
            capacity: MAX_RING_LINES,
        }
    }

    pub fn push(&self, line: &str) {
        let trimmed = line.trim_end_matches(['\r', '\n']);
        if trimmed.is_empty() {
            return;
        }
        if let Ok(mut guard) = self.lines.lock() {
            if guard.len() == self.capacity {
                guard.pop_front();
            }
            guard.push_back(trimmed.chars().take(2048).collect());
        }
    }

    pub fn push_many<'a, I: IntoIterator<Item = &'a str>>(&self, lines: I) {
        if let Ok(mut guard) = self.lines.lock() {
            for line in lines {
                let trimmed = line.trim_end_matches(['\r', '\n']);
                if trimmed.is_empty() {
                    continue;
                }
                if guard.len() == self.capacity {
                    guard.pop_front();
                }
                guard.push_back(trimmed.chars().take(2048).collect());
            }
        }
    }

    pub fn recent(&self) -> Vec<String> {
        self.lines
            .lock()
            .map(|g| g.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn clear(&self) {
        if let Ok(mut g) = self.lines.lock() {
            g.clear();
        }
    }
}

/// Rotates an oversized log file to `<name>.old` before a core restarts so disk usage
/// stays bounded and each session starts with a fresh log.
pub fn rotate_oversized_log(path: &Path) {
    let Ok(meta) = std::fs::metadata(path) else {
        return;
    };
    if meta.len() > MAX_LOG_FILE_BYTES {
        let mut old = path.as_os_str().to_os_string();
        old.push(".old");
        let old_path = PathBuf::from(old);
        let _ = std::fs::remove_file(&old_path);
        let _ = std::fs::rename(path, old_path);
    }
}

/// Reads the last `max_lines` non-empty lines of a log file (at most 64 KB from the end).
pub fn tail_log_file(path: &Path, max_lines: usize) -> Vec<String> {
    let Ok(mut f) = std::fs::File::open(path) else {
        return Vec::new();
    };
    let Ok(len) = f.metadata().map(|m| m.len()) else {
        return Vec::new();
    };
    let start = len.saturating_sub(TAIL_CHUNK_BYTES);
    if f.seek(SeekFrom::Start(start)).is_err() {
        return Vec::new();
    }
    let mut buf = Vec::with_capacity((len - start) as usize);
    if f.read_to_end(&mut buf).is_err() {
        return Vec::new();
    }
    let text = String::from_utf8_lossy(&buf);
    let mut lines: Vec<String> = text
        .lines()
        .map(|l| l.trim())
        .filter(|l| !l.is_empty())
        .map(|l| l.chars().take(2048).collect())
        .collect();
    if lines.len() > max_lines {
        lines = lines.split_off(lines.len() - max_lines);
    }
    lines
}

/// Incrementally tails core.log and tun.log into a LogRing and emits new lines via a callback.
/// Runs on a plain OS thread so it never blocks a tokio worker and survives across runtime pauses.
pub fn spawn_log_tailer(
    data_dir: PathBuf,
    ring: std::sync::Arc<LogRing>,
    on_new: std::sync::Arc<dyn Fn(Vec<String>) + Send + Sync>,
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
) {
    std::thread::spawn(move || {
        let files = [data_dir.join("core.log"), data_dir.join("tun.log")];
        let mut offsets: [u64; 2] = [
            std::fs::metadata(&files[0]).map(|m| m.len()).unwrap_or(0),
            std::fs::metadata(&files[1]).map(|m| m.len()).unwrap_or(0),
        ];
        // Seed the ring with the tail of any logs already written before we started tailing.
        for f in &files {
            let lines: Vec<String> = tail_log_file(f, 60)
                .iter()
                .map(|l| redact_secrets(l))
                .collect();
            ring.push_many(lines.iter().map(|s| s.as_str()));
        }

        while !stop.load(std::sync::atomic::Ordering::SeqCst) {
            let mut batch: Vec<String> = Vec::new();
            for (idx, path) in files.iter().enumerate() {
                let Ok(meta) = std::fs::metadata(path) else {
                    continue;
                };
                let len = meta.len();
                if len < offsets[idx] {
                    // File was recreated/truncated on a core restart.
                    offsets[idx] = 0;
                }
                if len == offsets[idx] {
                    continue;
                }
                // Avoid unbounded reads if a huge burst lands at once.
                let to_read = (len - offsets[idx]).min(256 * 1024);
                let start = len - to_read;
                if let Ok(mut f) = std::fs::File::open(path) {
                    use std::io::SeekFrom as SF;
                    if f.seek(SF::Start(start)).is_ok() {
                        let mut buf = vec![0u8; to_read as usize];
                        if let Ok(n) = f.read(&mut buf) {
                            let text = String::from_utf8_lossy(&buf[..n]);
                            for l in text.lines() {
                                let trimmed = l.trim();
                                if !trimmed.is_empty() {
                                    let raw = trimmed.chars().take(2048).collect::<String>();
                                    let s = redact_secrets(&raw);
                                    ring.push(&s);
                                    batch.push(s);
                                }
                            }
                        }
                    }
                }
                offsets[idx] = len;
            }
            if !batch.is_empty() {
                // Cap a single emission burst so the WebView is never flooded.
                let emit_lines: Vec<String> = if batch.len() > 60 {
                    batch.split_off(batch.len() - 60)
                } else {
                    batch
                };
                on_new(emit_lines);
            }
            std::thread::sleep(std::time::Duration::from_millis(700));
        }
    });
}

/// Redacts UUIDs, proxy URI credentials, JSON password/uuid fields and token query parameters
/// so logs can be shared in a diagnostic bundle without leaking account secrets.
pub fn redact_secrets(text: &str) -> String {
    // Regexes are compiled once and cached.
    static UUID_RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
        regex::Regex::new(r"(?i)\b[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}\b")
            .unwrap()
    });
    static URI_CREDS_RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
        regex::Regex::new(r"(?i)\b(vless|vmess|trojan|ss|hysteria2|hy2|tuic)://[^\s@#]+@").unwrap()
    });
    static KV_SECRET_RE: once_cell::sync::Lazy<regex::Regex> = once_cell::sync::Lazy::new(|| {
        regex::Regex::new(
            r#"(?i)("?(?:password|passwd|uuid|private_key|private-key|token|secret|pre_shared_key)"?\s*[:=]\s*"?)([^"\s,}]+)"#,
        )
        .unwrap()
    });

    let s = UUID_RE.replace_all(text, "<UUID>");
    let s = URI_CREDS_RE.replace_all(&s, "${1}://<CREDENTIALS>@");
    let s = KV_SECRET_RE.replace_all(&s, "${1}<REDACTED>");
    s.into_owned()
}

/// Builds a shareable diagnostic bundle (system summary + settings flags + redacted log tail).
pub fn build_diagnostic_bundle(
    app_version: &str,
    settings_summary: &str,
    ring: &LogRing,
    extra_tails: &[String],
) -> String {
    let mut out = String::new();
    out.push_str(&format!("Vxray Diagnostic Bundle (v{})\n", app_version));
    out.push_str(&format!(
        "OS: {} ({})\n",
        std::env::consts::OS,
        std::env::consts::ARCH
    ));
    out.push_str(&format!("Settings: {}\n", redact_secrets(settings_summary)));
    out.push_str("\n--- Recent core logs (redacted) ---\n");
    let recent = ring.recent();
    for line in recent
        .iter()
        .rev()
        .take(MAX_RING_LINES)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
    {
        out.push_str(&redact_secrets(line));
        out.push('\n');
    }
    for tail in extra_tails {
        out.push_str("\n--- Log tail ---\n");
        out.push_str(&redact_secrets(tail));
        out.push('\n');
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ring_buffer_evicts_oldest_and_keeps_capacity() {
        let ring = LogRing::new();
        for i in 0..600 {
            ring.push(&format!("line-{}", i));
        }
        let recent = ring.recent();
        assert_eq!(recent.len(), MAX_RING_LINES);
        assert_eq!(recent.first().map(|s| s.as_str()), Some("line-100"));
        assert_eq!(recent.last().map(|s| s.as_str()), Some("line-599"));
    }

    #[test]
    fn redaction_hides_uuids_passwords_and_uri_credentials() {
        let raw = "connect uuid=11111111-1111-1111-1111-111111111111 password=\"topsecret\" vless://user%40x:pass@example.com:443?security=tls \"private_key\":\"abc123\"";
        let red = redact_secrets(raw);
        assert!(!red.contains("11111111-1111-1111-1111-111111111111"));
        assert!(!red.contains("topsecret"));
        assert!(!red.contains("abc123"));
        assert!(!red.contains("user%40x:pass"));
        assert!(red.contains("example.com"));
    }

    #[test]
    fn tail_log_file_returns_last_lines() {
        let dir = std::env::temp_dir().join(format!("vxray_logtest_{}", std::process::id()));
        let _ = std::fs::create_dir_all(&dir);
        let p = dir.join("core.log");
        let content: String = (0..100).map(|i| format!("entry {}\n", i)).collect();
        std::fs::write(&p, content).unwrap();
        let tail = tail_log_file(&p, 5);
        assert_eq!(tail.len(), 5);
        assert_eq!(tail[0], "entry 95");
        assert_eq!(tail[4], "entry 99");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
