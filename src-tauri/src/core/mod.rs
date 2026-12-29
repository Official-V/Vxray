pub mod apps;
pub mod config;
pub mod logs;
pub mod manager;
pub mod settings;
pub mod traffic;
pub mod update;
pub mod watchdog;

/// Acquires a Mutex guard even if a previous holder panicked, instead of poisoning
/// every subsequent command for the rest of the process lifetime.
pub fn lock_unpoisoned<T>(m: &std::sync::Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}

/// Generates a cryptographically random hex secret using OS-seeded RandomState keys
/// (SipHash-1-3 with random keys drawn from the OS CSPRNG on each RandomState::new()).
pub fn random_hex_secret() -> String {
    use std::hash::{BuildHasher, Hasher};
    let mut out = String::with_capacity(64);
    for _ in 0..4 {
        let rs = std::collections::hash_map::RandomState::new();
        let mut h1 = rs.build_hasher();
        h1.write_u64(
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map(|d| d.as_nanos() as u64)
                .unwrap_or(0),
        );
        let v1 = h1.finish();
        let rs2 = std::collections::hash_map::RandomState::new();
        let mut h2 = rs2.build_hasher();
        h2.write_u64(v1 ^ u64::from_le_bytes(*b"vx22key!"));
        out.push_str(
            &format!("{:016x}{:016x}", v1, h2.finish())
                .chars()
                .take(16)
                .collect::<String>(),
        );
    }
    out
}
