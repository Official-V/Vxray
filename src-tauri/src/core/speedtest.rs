// ===== Native Multi-Stream Speed Test Engine =====
//
// Replaces the single-stream WebView2 JS `fetch()` test (which was locked to a single
// `speed.cloudflare.com` endpoint, suffered from CORS/HTTP2 single-TCP bottlenecks,
// allocated a 200 MB JS buffer on upload, and frequently stalled on Direct ISP routes).
//
// Architecture:
//   1. Route-aware client builder: routes through `127.0.0.1:2080` when VPN is active
//      (covering both System Proxy and TUN modes) or strictly `.no_proxy()` on Direct.
//   2. Concurrent server discovery & ranking: races a curated pool of 10–100 Gbps global
//      and regional (Direct-only) endpoints, measures true keep-alive HTTP RTT, and ranks
//      the fastest reachable servers with automatic failover on download/upload stall.
//   3. Warmed keep-alive Ping & RFC 3550 Jitter (6 probes over an already-open socket).
//   4. 4-stream parallel HTTP/1.1 Download (independent TCP congestion windows) with
//      1.2 s warm-up exclusion and 1.0 s sliding-window real-time telemetry.
//   5. 4-stream parallel HTTP/1.1 chunked Upload using a tiny incompressible 64 KB block
//      (< 2 MB RAM total) with warm-up exclusion and automatic endpoint failover.

use futures_util::StreamExt;
use once_cell::sync::Lazy;
use serde::Serialize;
use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

const USER_AGENT: &str = "Vxray-SpeedTest/2.3";
const DOWNLOAD_STREAMS: usize = 4;
const UPLOAD_STREAMS: usize = 4;
const PHASE_DURATION: Duration = Duration::from_secs(8);
const WARMUP_DURATION: Duration = Duration::from_millis(1200);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(150);
const SLIDING_WINDOW: Duration = Duration::from_millis(1000);
const UPLOAD_BLOCK_SIZE: usize = 64 * 1024; // 64 KB incompressible chunk

static SPEEDTEST_GEN: AtomicU64 = AtomicU64::new(0);
static SPEEDTEST_CANCEL: Lazy<tokio::sync::watch::Sender<u64>> = Lazy::new(|| {
    let (tx, _rx) = tokio::sync::watch::channel(0u64);
    tx
});

// Pre-generated 64 KB pseudo-random payload (xorshift64) so proxies/modems cannot
// compress upload streams and inflate results while keeping total RAM < 1 MB.
static UPLOAD_BLOCK: Lazy<Arc<Vec<u8>>> = Lazy::new(|| {
    let mut buf = vec![0u8; UPLOAD_BLOCK_SIZE];
    let mut state: u64 = 0x9E37_79B9_7F4A_7C15;
    for chunk in buf.chunks_exact_mut(8) {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        chunk.copy_from_slice(&state.to_le_bytes());
    }
    Arc::new(buf)
});

#[derive(Clone, Copy, Debug)]
struct SpeedServer {
    id: &'static str,
    name: &'static str,
    direct_only: bool,
    ping_url: &'static str,
    dl_url: &'static str,
    ul_url: &'static str,
}

const SPEED_SERVERS: &[SpeedServer] = &[
    // Global Anycast Edge (300+ cities — fastest globally when unthrottled)
    SpeedServer {
        id: "cloudflare",
        name: "Cloudflare Edge",
        direct_only: false,
        ping_url: "https://speed.cloudflare.com/__down?bytes=0",
        dl_url: "https://speed.cloudflare.com/__down?bytes=25000000",
        ul_url: "https://speed.cloudflare.com/__up",
    },
    // Europe 10-100 Gbps Tier-1 Backbone (ideal for EU VPN exits & EU/ME Direct)
    SpeedServer {
        id: "clouvider-fra",
        name: "Frankfurt · Clouvider",
        direct_only: false,
        ping_url: "https://fra.speedtest.clouvider.net/backend/empty.php",
        dl_url: "https://fra.speedtest.clouvider.net/backend/garbage.php?ckSize=25",
        ul_url: "https://fra.speedtest.clouvider.net/backend/empty.php",
    },
    SpeedServer {
        id: "clouvider-ams",
        name: "Amsterdam · Clouvider",
        direct_only: false,
        ping_url: "https://ams.speedtest.clouvider.net/backend/empty.php",
        dl_url: "https://ams.speedtest.clouvider.net/backend/garbage.php?ckSize=25",
        ul_url: "https://ams.speedtest.clouvider.net/backend/empty.php",
    },
    SpeedServer {
        id: "clouvider-lon",
        name: "London · Clouvider",
        direct_only: false,
        ping_url: "https://lon.speedtest.clouvider.net/backend/empty.php",
        dl_url: "https://lon.speedtest.clouvider.net/backend/garbage.php?ckSize=25",
        ul_url: "https://lon.speedtest.clouvider.net/backend/empty.php",
    },
    SpeedServer {
        id: "hetzner-hel",
        name: "Helsinki · Hetzner",
        direct_only: false,
        ping_url: "https://www.librespeed.fi/backend/empty.php",
        dl_url: "https://www.librespeed.fi/backend/garbage.php?ckSize=25",
        ul_url: "https://www.librespeed.fi/backend/empty.php",
    },
    SpeedServer {
        id: "cesnet-prg",
        name: "Prague · CESNET",
        direct_only: false,
        ping_url: "https://speedtest.cesnet.cz/backend/empty.php",
        dl_url: "https://speedtest.cesnet.cz/backend/garbage.php?ckSize=25",
        ul_url: "https://speedtest.cesnet.cz/backend/empty.php",
    },
    // North America & Asia 10 Gbps (ideal for US / Asia VPN exits)
    SpeedServer {
        id: "clouvider-nyc",
        name: "New York · Clouvider",
        direct_only: false,
        ping_url: "https://nyc.speedtest.clouvider.net/backend/empty.php",
        dl_url: "https://nyc.speedtest.clouvider.net/backend/garbage.php?ckSize=25",
        ul_url: "https://nyc.speedtest.clouvider.net/backend/empty.php",
    },
    SpeedServer {
        id: "clouvider-la",
        name: "Los Angeles · Clouvider",
        direct_only: false,
        ping_url: "https://la.speedtest.clouvider.net/backend/empty.php",
        dl_url: "https://la.speedtest.clouvider.net/backend/garbage.php?ckSize=25",
        ul_url: "https://la.speedtest.clouvider.net/backend/empty.php",
    },
    SpeedServer {
        id: "a573-tyo",
        name: "Tokyo · A573",
        direct_only: false,
        ping_url: "https://librespeed.a573.net/backend/empty.php",
        dl_url: "https://librespeed.a573.net/backend/garbage.php?ckSize=25",
        ul_url: "https://librespeed.a573.net/backend/empty.php",
    },
    // Regional Direct-only National IXP nodes (never selected when VPN is active)
    SpeedServer {
        id: "tci-thr",
        name: "Tehran · TCI",
        direct_only: true,
        ping_url: "https://speedtest.tci.ir/backend/empty.php",
        dl_url: "https://speedtest.tci.ir/backend/garbage.php?ckSize=16",
        ul_url: "https://speedtest.tci.ir/backend/empty.php",
    },
    SpeedServer {
        id: "hiweb-thr",
        name: "Tehran · HiWEB",
        direct_only: true,
        ping_url: "https://speedtest.hiweb.ir/backend/empty.php",
        dl_url: "https://speedtest.hiweb.ir/backend/garbage.php?ckSize=16",
        ul_url: "https://speedtest.hiweb.ir/backend/empty.php",
    },
];

#[derive(Serialize, Clone, Default)]
pub struct SpeedTestEvent {
    pub run_id: u64,
    pub phase: String,
    pub server_name: Option<String>,
    pub ping_ms: Option<u64>,
    pub jitter_ms: Option<u64>,
    pub current_mbps: Option<f64>,
    pub download_mbps: Option<f64>,
    pub upload_mbps: Option<f64>,
    pub error: Option<String>,
}

#[derive(Serialize, Clone, Default)]
pub struct SpeedTestResult {
    pub server_name: String,
    pub ping_ms: Option<u64>,
    pub jitter_ms: Option<u64>,
    pub download_mbps: f64,
    pub upload_mbps: f64,
}

fn emit_event(app: &AppHandle, ev: SpeedTestEvent) {
    let _ = app.emit("speedtest-event", ev);
}

fn is_cancelled(gen: u64) -> bool {
    SPEEDTEST_GEN.load(Ordering::SeqCst) != gen
}

fn local_proxy_alive() -> bool {
    let addr: std::net::SocketAddr = "127.0.0.1:2080".parse().unwrap();
    std::net::TcpStream::connect_timeout(&addr, Duration::from_millis(180)).is_ok()
}

fn candidate_servers_for(use_vpn: bool) -> Vec<&'static SpeedServer> {
    SPEED_SERVERS
        .iter()
        .filter(|s| !use_vpn || !s.direct_only)
        .collect()
}

fn build_http1_client(
    use_local_proxy: bool,
    connect_timeout: Duration,
    read_timeout: Duration,
) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .http1_only()
        .pool_max_idle_per_host(2)
        .tcp_nodelay(true)
        .connect_timeout(connect_timeout)
        .read_timeout(read_timeout);
    if use_local_proxy {
        let proxy = reqwest::Proxy::all("http://127.0.0.1:2080").map_err(|e| e.to_string())?;
        builder = builder.proxy(proxy);
    } else {
        builder = builder.no_proxy();
    }
    builder.build().map_err(|e| e.to_string())
}

fn append_cache_buster(base: &str, nonce: u64) -> String {
    if base.contains('?') {
        format!("{base}&r={nonce}")
    } else {
        format!("{base}?r={nonce}")
    }
}

fn compute_jitter(samples: &[u64]) -> u64 {
    if samples.len() < 2 {
        return 0;
    }
    let diff_sum: u64 = samples
        .windows(2)
        .map(|w| w[1].abs_diff(w[0]))
        .sum();
    (diff_sum as f64 / (samples.len() - 1) as f64).round() as u64
}

fn bytes_per_sec_to_mbps(bytes: u64, secs: f64) -> f64 {
    if secs <= 0.001 {
        return 0.0;
    }
    (bytes as f64 * 8.0) / (secs * 1_000_000.0)
}

/// Computes sliding-window instantaneous Mbps from recent `(elapsed, cumulative_bytes)` snapshots.
fn sliding_window_mbps(window: &VecDeque<(Duration, u64)>) -> f64 {
    let (Some(&(t0, b0)), Some(&(t1, b1))) = (window.front(), window.back()) else {
        return 0.0;
    };
    let dt = t1.saturating_sub(t0).as_secs_f64();
    let db = b1.saturating_sub(b0);
    bytes_per_sec_to_mbps(db, dt)
}

/// Races all route-appropriate servers in parallel, measuring warmed keep-alive HTTP RTT,
/// and returns healthy servers sorted fastest-first.
async fn select_best_servers(
    gen: u64,
    use_vpn: bool,
    use_local_proxy: bool,
) -> Vec<(&'static SpeedServer, u64)> {
    let candidates = candidate_servers_for(use_vpn);
    let (tx, mut rx) = tokio::sync::mpsc::channel::<(&'static SpeedServer, u64)>(candidates.len());

    for (idx, &srv) in candidates.iter().enumerate() {
        let tx = tx.clone();
        tokio::spawn(async move {
            let Ok(client) = build_http1_client(
                use_local_proxy,
                Duration::from_millis(2200),
                Duration::from_millis(2200),
            ) else {
                return;
            };
            if is_cancelled(gen) {
                return;
            }
            // Probe 1: warm up DNS + TCP + TLS on this keep-alive socket
            let warm_url = append_cache_buster(srv.ping_url, (gen << 8) + idx as u64);
            let warm = client
                .get(&warm_url)
                .header(reqwest::header::ACCEPT_ENCODING, "identity")
                .send()
                .await;
            let Ok(resp) = warm else {
                return;
            };
            if !resp.status().is_success() {
                return;
            }
            let _ = resp.bytes().await;

            if is_cancelled(gen) {
                return;
            }
            // Probe 2: true warmed HTTP RTT over the open TLS socket
            let t0 = Instant::now();
            let probe_url = append_cache_buster(srv.ping_url, (gen << 8) + 100 + idx as u64);
            let probe = client
                .get(&probe_url)
                .header(reqwest::header::ACCEPT_ENCODING, "identity")
                .send()
                .await;
            let Ok(resp2) = probe else {
                return;
            };
            if !resp2.status().is_success() {
                return;
            }
            let _ = resp2.bytes().await;
            let rtt_ms = t0.elapsed().as_millis().max(1) as u64;
            let _ = tx.send((srv, rtt_ms)).await;
        });
    }
    drop(tx);

    let mut ranked: Vec<(&'static SpeedServer, u64)> = Vec::new();
    let hard_deadline = Instant::now() + Duration::from_millis(3200);
    let mut soft_deadline: Option<Instant> = None;

    loop {
        if is_cancelled(gen) {
            return Vec::new();
        }
        let now = Instant::now();
        let wait_until = soft_deadline.map_or(hard_deadline, |s| s.min(hard_deadline));
        if now >= wait_until {
            break;
        }
        let remain = wait_until.saturating_duration_since(now);
        match tokio::time::timeout(remain, rx.recv()).await {
            Ok(Some(item)) => {
                ranked.push(item);
                if ranked.len() == 1 {
                    // Once the fastest server answers, give nearby peers 900ms to finish racing
                    soft_deadline = Some(Instant::now() + Duration::from_millis(900));
                } else if ranked.len() >= 4 {
                    // Already have 4 healthy servers ranked — start immediately
                    break;
                }
            }
            Ok(None) | Err(_) => break,
        }
    }

    ranked.sort_by_key(|(_, ms)| *ms);
    ranked
}

/// Runs 6 rapid warmed keep-alive ping probes on the selected server and emits live updates.
async fn run_ping_phase(
    app: &AppHandle,
    gen: u64,
    server: &'static SpeedServer,
    seed_rtt_ms: Option<u64>,
    use_local_proxy: bool,
) -> Result<(Option<u64>, Option<u64>), String> {
    let client = build_http1_client(
        use_local_proxy,
        Duration::from_secs(4),
        Duration::from_secs(4),
    )?;

    // Warm one keep-alive connection for clean RTT measurements
    let warm_url = append_cache_buster(server.ping_url, (gen << 8) + 200);
    if let Ok(resp) = client
        .get(&warm_url)
        .header(reqwest::header::ACCEPT_ENCODING, "identity")
        .send()
        .await
    {
        let _ = resp.bytes().await;
    }

    let mut samples: Vec<u64> = Vec::with_capacity(6);
    if let Some(seed) = seed_rtt_ms {
        emit_event(
            app,
            SpeedTestEvent {
                run_id: gen,
                phase: "ping".into(),
                server_name: Some(server.name.into()),
                ping_ms: Some(seed),
                ..Default::default()
            },
        );
    }

    for i in 0..6u64 {
        if is_cancelled(gen) {
            return Err("CANCELLED".into());
        }
        let t0 = Instant::now();
        let url = append_cache_buster(server.ping_url, (gen << 8) + 210 + i);
        if let Ok(resp) = client
            .get(&url)
            .header(reqwest::header::ACCEPT_ENCODING, "identity")
            .send()
            .await
        {
            if resp.status().is_success() {
                let _ = resp.bytes().await;
                let ms = t0.elapsed().as_millis().max(1) as u64;
                samples.push(ms);
                let best = samples.iter().copied().min();
                let jit = if samples.len() >= 2 {
                    Some(compute_jitter(&samples))
                } else {
                    None
                };
                emit_event(
                    app,
                    SpeedTestEvent {
                        run_id: gen,
                        phase: "ping".into(),
                        server_name: Some(server.name.into()),
                        ping_ms: best,
                        jitter_ms: jit,
                        ..Default::default()
                    },
                );
            }
        }
        if i < 5 {
            tokio::time::sleep(Duration::from_millis(75)).await;
        }
    }

    if samples.is_empty() {
        if let Some(seed) = seed_rtt_ms {
            return Ok((Some(seed), Some(0)));
        }
        return Ok((None, None));
    }
    let best = samples.iter().copied().min();
    let jitter = Some(compute_jitter(&samples));
    Ok((best, jitter))
}

/// Runs a 4-stream parallel HTTP/1.1 download benchmark against one server.
/// Returns `Ok(Some(mbps))` on healthy transfer, `Ok(None)` if server stalled early (trigger failover).
async fn run_download_on_server(
    app: &AppHandle,
    gen: u64,
    server: &'static SpeedServer,
    use_local_proxy: bool,
    ping_ms: Option<u64>,
    jitter_ms: Option<u64>,
) -> Result<Option<f64>, String> {
    let total_bytes = Arc::new(AtomicU64::new(0));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let mut workers = Vec::with_capacity(DOWNLOAD_STREAMS);

    for w_idx in 0..DOWNLOAD_STREAMS {
        let bytes_counter = total_bytes.clone();
        let stop = stop_flag.clone();
        let dl_url = server.dl_url;
        workers.push(tokio::spawn(async move {
            let Ok(client) = build_http1_client(
                use_local_proxy,
                Duration::from_secs(5),
                Duration::from_secs(6),
            ) else {
                return;
            };
            let mut req_idx = 0u64;
            while !stop.load(Ordering::Relaxed) && !is_cancelled(gen) {
                req_idx += 1;
                let url = append_cache_buster(dl_url, (gen << 12) + (w_idx as u64 * 100) + req_idx);
                let resp = match client
                    .get(&url)
                    .header(reqwest::header::ACCEPT_ENCODING, "identity")
                    .send()
                    .await
                {
                    Ok(r) if r.status().is_success() => r,
                    _ => {
                        tokio::time::sleep(Duration::from_millis(120)).await;
                        continue;
                    }
                };
                let mut stream = resp.bytes_stream();
                while !stop.load(Ordering::Relaxed) && !is_cancelled(gen) {
                    match tokio::time::timeout(Duration::from_secs(4), stream.next()).await {
                        Ok(Some(Ok(chunk))) => {
                            bytes_counter.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                        }
                        _ => break,
                    }
                }
            }
        }));
    }

    let start = Instant::now();
    let mut window: VecDeque<(Duration, u64)> = VecDeque::with_capacity(16);
    window.push_back((Duration::ZERO, 0));

    let mut warmup_mark: Option<(Duration, u64)> = None;
    let mut stalled_early = false;

    loop {
        tokio::time::sleep(SAMPLE_INTERVAL).await;
        if is_cancelled(gen) {
            stop_flag.store(true, Ordering::Relaxed);
            for w in workers {
                w.abort();
            }
            return Err("CANCELLED".into());
        }

        let elapsed = start.elapsed();
        let bytes = total_bytes.load(Ordering::Relaxed);

        // Fast failover detection: if a server transfers < 32 KB after 2.0s, switch to backup server
        if elapsed >= Duration::from_millis(2000) && bytes < 32 * 1024 {
            stalled_early = true;
            break;
        }

        if warmup_mark.is_none() && elapsed >= WARMUP_DURATION {
            warmup_mark = Some((elapsed, bytes));
        }

        window.push_back((elapsed, bytes));
        while window.len() > 2 {
            if let Some(&(t_front, _)) = window.front() {
                if elapsed.saturating_sub(t_front) > SLIDING_WINDOW {
                    window.pop_front();
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        let live_mbps = sliding_window_mbps(&window);
        let steady_mbps = if let Some((wt, wb)) = warmup_mark {
            let dt = elapsed.saturating_sub(wt).as_secs_f64();
            if dt >= 0.3 {
                bytes_per_sec_to_mbps(bytes.saturating_sub(wb), dt)
            } else {
                live_mbps
            }
        } else {
            live_mbps
        };

        emit_event(
            app,
            SpeedTestEvent {
                run_id: gen,
                phase: "download".into(),
                server_name: Some(server.name.into()),
                ping_ms,
                jitter_ms,
                current_mbps: Some(live_mbps),
                download_mbps: Some(steady_mbps),
                ..Default::default()
            },
        );

        if elapsed >= PHASE_DURATION {
            break;
        }
    }

    stop_flag.store(true, Ordering::Relaxed);
    let end_elapsed = start.elapsed();
    let end_bytes = total_bytes.load(Ordering::Relaxed);
    for w in workers {
        w.abort();
    }

    if stalled_early || end_bytes < 32 * 1024 {
        return Ok(None);
    }

    let final_mbps = if let Some((wt, wb)) = warmup_mark {
        let dt = end_elapsed.saturating_sub(wt).as_secs_f64();
        let db = end_bytes.saturating_sub(wb);
        if dt >= 0.5 && db > 0 {
            bytes_per_sec_to_mbps(db, dt)
        } else {
            bytes_per_sec_to_mbps(end_bytes, end_elapsed.as_secs_f64())
        }
    } else {
        bytes_per_sec_to_mbps(end_bytes, end_elapsed.as_secs_f64())
    };

    Ok(Some(final_mbps))
}

/// Runs a 4-stream parallel HTTP/1.1 streaming upload benchmark against one server.
/// Uses a single shared 64 KB incompressible buffer (< 2 MB RAM total) and scales POST
/// chunk sizes dynamically (1 MB -> 4 MB) so both slow and fast links measure accurately.
async fn run_upload_on_server(
    app: &AppHandle,
    gen: u64,
    server: &'static SpeedServer,
    use_local_proxy: bool,
    ping_ms: Option<u64>,
    jitter_ms: Option<u64>,
    download_mbps: f64,
) -> Result<Option<f64>, String> {
    let total_bytes = Arc::new(AtomicU64::new(0));
    let ok_responses = Arc::new(AtomicU64::new(0));
    let failed_responses = Arc::new(AtomicU64::new(0));
    let stop_flag = Arc::new(AtomicBool::new(false));
    let mut workers = Vec::with_capacity(UPLOAD_STREAMS);

    // Choose POST payload size per request from observed download tier so slow uplinks
    // confirm multiple HTTP 200 chunks while fast uplinks avoid per-request overhead.
    let blocks_per_post: usize = if download_mbps >= 80.0 {
        64 // 4 MB per POST
    } else if download_mbps >= 15.0 {
        32 // 2 MB per POST
    } else {
        8 // 512 KB per POST (fast confirmation even on 1-5 Mbps uplinks)
    };

    for w_idx in 0..UPLOAD_STREAMS {
        let bytes_counter = total_bytes.clone();
        let ok_counter = ok_responses.clone();
        let fail_counter = failed_responses.clone();
        let stop = stop_flag.clone();
        let ul_url = server.ul_url;
        let block_template = UPLOAD_BLOCK.clone();

        workers.push(tokio::spawn(async move {
            let Ok(client) = build_http1_client(
                use_local_proxy,
                Duration::from_secs(5),
                Duration::from_secs(10),
            ) else {
                return;
            };
            let mut req_idx = 0u64;
            while !stop.load(Ordering::Relaxed) && !is_cancelled(gen) {
                req_idx += 1;
                let url = append_cache_buster(ul_url, (gen << 12) + 500 + (w_idx as u64 * 100) + req_idx);
                let c_bytes = bytes_counter.clone();
                let c_stop = stop.clone();
                let c_block = block_template.clone();

                let body_stream = futures_util::stream::unfold(0usize, move |sent_blocks| {
                    let c_bytes = c_bytes.clone();
                    let c_stop = c_stop.clone();
                    let c_block = c_block.clone();
                    async move {
                        if sent_blocks >= blocks_per_post
                            || c_stop.load(Ordering::Relaxed)
                            || is_cancelled(gen)
                        {
                            return None;
                        }
                        let chunk = (*c_block).clone();
                        c_bytes.fetch_add(chunk.len() as u64, Ordering::Relaxed);
                        Some((Ok::<Vec<u8>, std::io::Error>(chunk), sent_blocks + 1))
                    }
                });

                let expected_len = (blocks_per_post * UPLOAD_BLOCK_SIZE) as u64;
                let res = client
                    .post(&url)
                    .header(reqwest::header::CONTENT_TYPE, "application/octet-stream")
                    .header(reqwest::header::CONTENT_LENGTH, expected_len)
                    .body(reqwest::Body::wrap_stream(body_stream))
                    .send()
                    .await;

                match res {
                    Ok(r) if r.status().is_success() => {
                        ok_counter.fetch_add(1, Ordering::Relaxed);
                        let _ = r.bytes().await;
                    }
                    _ => {
                        fail_counter.fetch_add(1, Ordering::Relaxed);
                        tokio::time::sleep(Duration::from_millis(200)).await;
                    }
                }
            }
        }));
    }

    let start = Instant::now();
    let mut window: VecDeque<(Duration, u64)> = VecDeque::with_capacity(16);
    window.push_back((Duration::ZERO, 0));

    let mut warmup_mark: Option<(Duration, u64)> = None;
    let mut stalled_early = false;

    loop {
        tokio::time::sleep(SAMPLE_INTERVAL).await;
        if is_cancelled(gen) {
            stop_flag.store(true, Ordering::Relaxed);
            for w in workers {
                w.abort();
            }
            return Err("CANCELLED".into());
        }

        let elapsed = start.elapsed();
        let bytes = total_bytes.load(Ordering::Relaxed);

        // Immediate failover if every worker gets rejected by the upload endpoint (403/405/413)
        // or if the endpoint fails to move data after 2.6s.
        let oks = ok_responses.load(Ordering::Relaxed);
        let fails = failed_responses.load(Ordering::Relaxed);
        if (oks == 0 && fails >= UPLOAD_STREAMS as u64)
            || (elapsed >= Duration::from_millis(2600)
                && (bytes < 64 * 1024 || (oks == 0 && bytes < 256 * 1024)))
        {
            stalled_early = true;
            break;
        }

        if warmup_mark.is_none() && elapsed >= WARMUP_DURATION {
            warmup_mark = Some((elapsed, bytes));
        }

        window.push_back((elapsed, bytes));
        while window.len() > 2 {
            if let Some(&(t_front, _)) = window.front() {
                if elapsed.saturating_sub(t_front) > SLIDING_WINDOW {
                    window.pop_front();
                } else {
                    break;
                }
            } else {
                break;
            }
        }

        let live_mbps = sliding_window_mbps(&window);
        let steady_mbps = if let Some((wt, wb)) = warmup_mark {
            let dt = elapsed.saturating_sub(wt).as_secs_f64();
            if dt >= 0.3 {
                bytes_per_sec_to_mbps(bytes.saturating_sub(wb), dt)
            } else {
                live_mbps
            }
        } else {
            live_mbps
        };

        emit_event(
            app,
            SpeedTestEvent {
                run_id: gen,
                phase: "upload".into(),
                server_name: Some(server.name.into()),
                ping_ms,
                jitter_ms,
                current_mbps: Some(live_mbps),
                download_mbps: Some(download_mbps),
                upload_mbps: Some(steady_mbps),
                ..Default::default()
            },
        );

        if elapsed >= PHASE_DURATION {
            break;
        }
    }

    stop_flag.store(true, Ordering::Relaxed);
    let end_elapsed = start.elapsed();
    let end_bytes = total_bytes.load(Ordering::Relaxed);
    for w in workers {
        w.abort();
    }

    if stalled_early || end_bytes < 64 * 1024 || ok_responses.load(Ordering::Relaxed) == 0 {
        return Ok(None);
    }

    let final_mbps = if let Some((wt, wb)) = warmup_mark {
        let dt = end_elapsed.saturating_sub(wt).as_secs_f64();
        let db = end_bytes.saturating_sub(wb);
        if dt >= 0.5 && db > 0 {
            bytes_per_sec_to_mbps(db, dt)
        } else {
            bytes_per_sec_to_mbps(end_bytes, end_elapsed.as_secs_f64())
        }
    } else {
        bytes_per_sec_to_mbps(end_bytes, end_elapsed.as_secs_f64())
    };

    Ok(Some(final_mbps))
}

#[tauri::command]
pub fn cancel_speed_test() -> Result<(), String> {
    let gen = SPEEDTEST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = SPEEDTEST_CANCEL.send_replace(gen);
    Ok(())
}

#[tauri::command]
pub async fn run_speed_test(app: AppHandle, use_vpn: bool) -> Result<SpeedTestResult, String> {
    let my_gen = SPEEDTEST_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let _ = SPEEDTEST_CANCEL.send_replace(my_gen);

    // When VPN is active and the local mixed proxy (127.0.0.1:2080) is listening, route
    // explicitly through it so both System Proxy and TUN sessions test the VPN pipe cleanly.
    // On Direct mode, force `.no_proxy()` so OS proxy leftovers never interfere.
    let use_local_proxy = use_vpn && local_proxy_alive();

    emit_event(
        &app,
        SpeedTestEvent {
            run_id: my_gen,
            phase: "selecting".into(),
            ..Default::default()
        },
    );

    // 1. Concurrent Server Selection
    let mut ranked = select_best_servers(my_gen, use_vpn, use_local_proxy).await;
    if is_cancelled(my_gen) {
        return Err("CANCELLED".into());
    }

    if ranked.is_empty() {
        // Fallback default ordering if all fast discovery probes timed out on a very high-latency link
        for srv in candidate_servers_for(use_vpn).into_iter().take(4) {
            ranked.push((srv, 0));
        }
    }

    let (primary_server, seed_rtt) = ranked[0];
    let seed_opt = if seed_rtt > 0 { Some(seed_rtt) } else { None };

    // 2. Ping & Jitter
    emit_event(
        &app,
        SpeedTestEvent {
            run_id: my_gen,
            phase: "ping".into(),
            server_name: Some(primary_server.name.into()),
            ping_ms: seed_opt,
            ..Default::default()
        },
    );
    let (ping_ms, jitter_ms) =
        run_ping_phase(&app, my_gen, primary_server, seed_opt, use_local_proxy).await?;

    if is_cancelled(my_gen) {
        return Err("CANCELLED".into());
    }

    // 3. Multi-Stream Download (with automatic failover across top 3 ranked servers)
    let mut active_server = primary_server;
    let mut dl_mbps = 0.0;
    let mut dl_succeeded = false;

    for &(cand, _) in ranked.iter().take(3) {
        emit_event(
            &app,
            SpeedTestEvent {
                run_id: my_gen,
                phase: "download".into(),
                server_name: Some(cand.name.into()),
                ping_ms,
                jitter_ms,
                current_mbps: Some(0.0),
                ..Default::default()
            },
        );
        match run_download_on_server(&app, my_gen, cand, use_local_proxy, ping_ms, jitter_ms).await?
        {
            Some(mbps) => {
                active_server = cand;
                dl_mbps = mbps;
                dl_succeeded = true;
                break;
            }
            None => continue,
        }
    }

    if !dl_succeeded {
        return Err("All speed test servers failed to stream download data".into());
    }

    if is_cancelled(my_gen) {
        return Err("CANCELLED".into());
    }

    // Brief settle pause between download and upload so dial clears cleanly
    tokio::time::sleep(Duration::from_millis(450)).await;
    if is_cancelled(my_gen) {
        return Err("CANCELLED".into());
    }

    // 4. Multi-Stream Upload (prefer the winning download server first, fail over to next ranked)
    let mut ul_order: Vec<&'static SpeedServer> = vec![active_server];
    for &(cand, _) in ranked.iter().take(4) {
        if cand.id != active_server.id {
            ul_order.push(cand);
        }
    }

    let mut ul_mbps = 0.0;
    let mut ul_succeeded = false;
    for cand in ul_order.into_iter().take(3) {
        emit_event(
            &app,
            SpeedTestEvent {
                run_id: my_gen,
                phase: "upload".into(),
                server_name: Some(cand.name.into()),
                ping_ms,
                jitter_ms,
                current_mbps: Some(0.0),
                download_mbps: Some(dl_mbps),
                ..Default::default()
            },
        );
        match run_upload_on_server(
            &app,
            my_gen,
            cand,
            use_local_proxy,
            ping_ms,
            jitter_ms,
            dl_mbps,
        )
        .await?
        {
            Some(mbps) => {
                ul_mbps = mbps;
                ul_succeeded = true;
                break;
            }
            None => continue,
        }
    }

    if !ul_succeeded {
        return Err("All speed test servers failed to receive upload data".into());
    }

    let result = SpeedTestResult {
        server_name: active_server.name.to_string(),
        ping_ms,
        jitter_ms,
        download_mbps: dl_mbps,
        upload_mbps: ul_mbps,
    };

    emit_event(
        &app,
        SpeedTestEvent {
            run_id: my_gen,
            phase: "done".into(),
            server_name: Some(result.server_name.clone()),
            ping_ms: result.ping_ms,
            jitter_ms: result.jitter_ms,
            current_mbps: Some(0.0),
            download_mbps: Some(result.download_mbps),
            upload_mbps: Some(result.upload_mbps),
            error: None,
        },
    );

    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vpn_route_excludes_direct_only_regional_servers() {
        let vpn_pool = candidate_servers_for(true);
        let direct_pool = candidate_servers_for(false);
        assert!(vpn_pool.iter().all(|s| !s.direct_only));
        assert!(direct_pool.iter().any(|s| s.direct_only));
        assert!(direct_pool.len() > vpn_pool.len());
    }

    #[test]
    fn jitter_and_sliding_window_math_are_accurate() {
        assert_eq!(compute_jitter(&[]), 0);
        assert_eq!(compute_jitter(&[42]), 0);
        // |20-10|=10, |14-20|=6, |18-14|=4 => avg 20/3 = 6.67 => 7 ms
        assert_eq!(compute_jitter(&[10, 20, 14, 18]), 7);

        let mut win = VecDeque::new();
        win.push_back((Duration::from_millis(1000), 1_000_000));
        win.push_back((Duration::from_millis(2000), 13_500_000)); // +12.5 MB in 1.0 s = 100 Mbps
        let mbps = sliding_window_mbps(&win);
        assert!((mbps - 100.0).abs() < 0.01);
    }

    #[test]
    fn upload_block_is_incompressible_and_exact_size() {
        assert_eq!(UPLOAD_BLOCK.len(), UPLOAD_BLOCK_SIZE);
        // Distinct bytes should span almost the full 0..=255 range
        let mut seen = [false; 256];
        for &b in UPLOAD_BLOCK.iter().take(4096) {
            seen[b as usize] = true;
        }
        let unique = seen.iter().filter(|&&v| v).count();
        assert!(unique > 250);
    }
}
