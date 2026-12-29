//! Replaces the WebView `fetch('http://127.0.0.1:9090/traffic')` stream (which leaked the
//! unauthenticated Clash API to any script in the WebView) and replaces `stat-tracker.exe`
//! (a second full 33 MB sing-box process) for Xray System Proxy statistics.

use serde_json::json;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tauri::{AppHandle, Emitter};

#[derive(Default)]
struct ByteCounters {
    up: Arc<AtomicU64>,
    down: Arc<AtomicU64>,
}

/// Starts a background reader for `http://127.0.0.1:<port>/traffic` authenticated with the
/// per-session random Bearer `secret`. Emits throttled `traffic-tick` events with `{up, down}`.
pub fn start_clash_traffic_reader(
    app: AppHandle,
    port: u16,
    secret: String,
    stop: Arc<AtomicBool>,
) {
    tauri::async_runtime::spawn(async move {
        use futures_util::StreamExt;

        let client = match reqwest::Client::builder()
            .no_proxy()
            .connect_timeout(Duration::from_secs(2))
            .build()
        {
            Ok(c) => c,
            Err(_) => return,
        };
        let url = format!("http://127.0.0.1:{}/traffic", port);
        let mut consecutive_errors: u32 = 0;

        while !stop.load(Ordering::SeqCst) {
            let mut req = client.get(&url);
            if !secret.is_empty() {
                req = req.bearer_auth(&secret);
            }
            match req.send().await {
                Ok(resp) if resp.status().is_success() => {
                    consecutive_errors = 0;
                    let mut stream = resp.bytes_stream();
                    let mut buf: Vec<u8> = Vec::with_capacity(4096);
                    let mut last_emit = Instant::now();
                    let mut pending: Option<(u64, u64)> = None;

                    while !stop.load(Ordering::SeqCst) {
                        let next =
                            tokio::time::timeout(Duration::from_secs(5), stream.next()).await;
                        let Ok(Some(item)) = next else { break };
                        let Ok(bytes) = item else { break };
                        buf.extend_from_slice(&bytes);
                        if buf.len() > 64 * 1024 {
                            buf.clear();
                            continue;
                        }
                        while let Some(pos) = buf.iter().position(|b| *b == b'\n') {
                            let line: Vec<u8> = buf.drain(..=pos).collect();
                            if let Ok(val) = serde_json::from_slice::<serde_json::Value>(&line) {
                                let up = val.get("up").and_then(|v| v.as_u64()).unwrap_or(0);
                                let down = val.get("down").and_then(|v| v.as_u64()).unwrap_or(0);
                                pending = Some((up, down));
                            }
                        }
                        if last_emit.elapsed() >= Duration::from_millis(400) {
                            if let Some((up, down)) = pending.take() {
                                let _ = app.emit("traffic-tick", json!({ "up": up, "down": down }));
                            }
                            last_emit = Instant::now();
                        }
                    }
                }
                _ => {
                    consecutive_errors += 1;
                    if consecutive_errors > 60 {
                        break;
                    }
                }
            }
            if !stop.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(1000)).await;
            }
        }
    });
}

struct CountingWriter<W> {
    inner: W,
    counter: Arc<AtomicU64>,
}

impl<W: tokio::io::AsyncWrite + Unpin> tokio::io::AsyncWrite for CountingWriter<W> {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<std::io::Result<usize>> {
        let n = std::pin::Pin::new(&mut self.inner).poll_write(cx, buf);
        if let std::task::Poll::Ready(Ok(written)) = &n {
            self.counter.fetch_add(*written as u64, Ordering::Relaxed);
        }
        n
    }
    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_flush(cx)
    }
    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.inner).poll_shutdown(cx)
    }
}

/// Connects to the local Xray SOCKS5 inbound and requests a CONNECT tunnel to `host:port`.
async fn open_upstream_tunnel(
    target_socks_port: u16,
    host: &str,
    port: u16,
) -> std::io::Result<tokio::net::TcpStream> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut s = tokio::time::timeout(
        Duration::from_secs(10),
        tokio::net::TcpStream::connect(("127.0.0.1", target_socks_port)),
    )
    .await
    .map_err(|_| std::io::Error::new(std::io::ErrorKind::TimedOut, "upstream connect timeout"))??;
    s.write_all(&[0x05, 0x01, 0x00]).await?;
    let mut auth = [0u8; 2];
    s.read_exact(&mut auth).await?;
    if auth[1] != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::PermissionDenied,
            "upstream SOCKS5 auth unsupported",
        ));
    }

    let mut req = vec![0x05, 0x01, 0x00];
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                req.push(0x01);
                req.extend_from_slice(&v4.octets());
            }
            std::net::IpAddr::V6(v6) => {
                req.push(0x04);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        if host.len() > 255 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "hostname too long",
            ));
        }
        req.push(0x03);
        req.push(host.len() as u8);
        req.extend_from_slice(host.as_bytes());
    }
    req.extend_from_slice(&port.to_be_bytes());
    s.write_all(&req).await?;

    let mut hdr = [0u8; 4];
    s.read_exact(&mut hdr).await?;
    if hdr[1] != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::ConnectionRefused,
            "upstream CONNECT refused",
        ));
    }
    let addr_len = match hdr[3] {
        0x01 => 4,
        0x04 => 16,
        0x03 => {
            let mut l = [0u8; 1];
            s.read_exact(&mut l).await?;
            l[0] as usize
        }
        _ => 0,
    };
    let mut skip = vec![0u8; addr_len + 2];
    s.read_exact(&mut skip).await?;
    Ok(s)
}

async fn handle_relay_client(
    mut client: tokio::net::TcpStream,
    target_socks_port: u16,
    counters: Arc<ByteCounters>,
) -> std::io::Result<()> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let mut peek = [0u8; 1];
    client.peek(&mut peek).await?;

    if peek[0] == 0x05 {
        // SOCKS5 client handshake: no authentication
        let mut greeting = [0u8; 257];
        let n = client.read(&mut greeting).await?;
        if n < 2 {
            return Ok(());
        }
        client.write_all(&[0x05, 0x00]).await?;

        let mut hdr = [0u8; 4];
        client.read_exact(&mut hdr).await?;
        let host = match hdr[3] {
            0x01 => {
                let mut a = [0u8; 4];
                client.read_exact(&mut a).await?;
                std::net::Ipv4Addr::from(a).to_string()
            }
            0x04 => {
                let mut a = [0u8; 16];
                client.read_exact(&mut a).await?;
                std::net::Ipv6Addr::from(a).to_string()
            }
            0x03 => {
                let mut l = [0u8; 1];
                client.read_exact(&mut l).await?;
                let mut b = vec![0u8; l[0] as usize];
                client.read_exact(&mut b).await?;
                String::from_utf8_lossy(&b).to_string()
            }
            _ => return Ok(()),
        };
        let mut pb = [0u8; 2];
        client.read_exact(&mut pb).await?;
        let port = u16::from_be_bytes(pb);

        if hdr[1] != 0x01 {
            client
                .write_all(&[0x05, 0x07, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
                .await?;
            return Ok(());
        }
        let upstream = open_upstream_tunnel(target_socks_port, &host, port).await?;
        client
            .write_all(&[0x05, 0x00, 0x00, 0x01, 0, 0, 0, 0, 0, 0])
            .await?;
        let counters_up = counters.up.clone();
        let counters_down = counters.down.clone();
        let (mut cr, cw) = tokio::io::split(client);
        let (mut ur, uw) = tokio::io::split(upstream);
        let mut up_writer = CountingWriter {
            inner: uw,
            counter: counters_up,
        };
        let mut down_writer = CountingWriter {
            inner: cw,
            counter: counters_down,
        };
        let _ = tokio::try_join!(
            async { tokio::io::copy(&mut cr, &mut up_writer).await.map(|_| ()) },
            async { tokio::io::copy(&mut ur, &mut down_writer).await.map(|_| ()) },
        );
        let _ = tokio::io::AsyncWriteExt::shutdown(&mut up_writer).await;
        let _ = tokio::io::AsyncWriteExt::shutdown(&mut down_writer).await;
        return Ok(());
    }

    // HTTP proxy protocol (CONNECT for HTTPS, absolute-URI for plain HTTP)
    let mut buf = Vec::with_capacity(1024);
    let mut tmp = [0u8; 1024];
    let header_end = loop {
        let n = client.read(&mut tmp).await?;
        if n == 0 {
            return Ok(());
        }
        buf.extend_from_slice(&tmp[..n]);
        if buf.windows(4).any(|w| w == b"\r\n\r\n") {
            break buf.windows(4).position(|w| w == b"\r\n\r\n").unwrap() + 4;
        }
        if buf.len() > 32 * 1024 {
            return Ok(());
        }
    };

    let header_text = String::from_utf8_lossy(&buf[..header_end]).to_string();
    let first_line = header_text.lines().next().unwrap_or("").to_string();
    let parts: Vec<&str> = first_line.split_whitespace().collect();
    if parts.len() < 2 {
        return Ok(());
    }
    let method = parts[0].to_ascii_uppercase();

    let leftover = buf[header_end..].to_vec();
    let (mut upstream, prefix_to_send): (tokio::net::TcpStream, Vec<u8>) = if method == "CONNECT" {
        let (host, port) = parts[1].rsplit_once(':').unwrap_or((parts[1], "443"));
        let port_num = port.trim_matches(['[', ']']).parse::<u16>().unwrap_or(443);
        let host_clean = host.trim_start_matches('[').trim_end_matches(']');
        let s = open_upstream_tunnel(target_socks_port, host_clean, port_num).await?;
        client
            .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
            .await?;
        (s, leftover)
    } else {
        let uri = parts[1];
        let stripped = uri.strip_prefix("http://").unwrap_or(uri);
        let (host_port, path_part) = match stripped.split_once('/') {
            Some((hp, p)) => (hp, format!("/{}", p)),
            None => (stripped, "/".to_string()),
        };
        let (host, port) = if let Some((h, p)) = host_port.rsplit_once(':') {
            (h.to_string(), p.parse::<u16>().unwrap_or(80))
        } else {
            (host_port.trim_matches(['[', ']']).to_string(), 80)
        };
        let s = open_upstream_tunnel(target_socks_port, &host, port).await?;
        // Rewrite absolute-form request line to origin-form before forwarding to upstream SOCKS tunnel.
        let mut head = header_text.replacen(parts[1], &path_part, 1).into_bytes();
        head.extend_from_slice(&leftover);
        (s, head)
    };

    if !prefix_to_send.is_empty() {
        upstream.write_all(&prefix_to_send).await?;
    }
    let counters_up = counters.up.clone();
    let counters_down = counters.down.clone();
    let (mut cr, mut cw) = tokio::io::split(client);
    let (mut ur, mut uw) = tokio::io::split(upstream);
    let mut up_writer = CountingWriter {
        inner: &mut uw,
        counter: counters_up,
    };
    let mut down_writer = CountingWriter {
        inner: &mut cw,
        counter: counters_down,
    };
    let _ = tokio::try_join!(
        async { tokio::io::copy(&mut cr, &mut up_writer).await.map(|_| ()) },
        async { tokio::io::copy(&mut ur, &mut down_writer).await.map(|_| ()) },
    );
    let _ = tokio::io::AsyncWriteExt::shutdown(&mut uw).await;
    let _ = tokio::io::AsyncWriteExt::shutdown(&mut cw).await;
    Ok(())
}

/// Starts a lightweight tokio mixed HTTP/SOCKS5 proxy on `listen_port` forwarding to Xray's
/// SOCKS5 listener on `target_socks_port`. Zero extra processes; counts bytes in Rust and emits
/// throttled `traffic-tick` events. Binds synchronously so port collisions return an error early.
pub fn start_mixed_relay(
    app: AppHandle,
    listen_port: u16,
    target_socks_port: u16,
    allow_lan: bool,
    stop: Arc<AtomicBool>,
    emit_traffic: Arc<AtomicBool>,
) -> Result<(), String> {
    let bind_addr = if allow_lan { "0.0.0.0" } else { "127.0.0.1" };
    let listener = std::net::TcpListener::bind((bind_addr, listen_port))
        .map_err(|e| format!("Failed to bind local relay on {}: {}", listen_port, e))?;
    listener.set_nonblocking(true).map_err(|e| e.to_string())?;

    tauri::async_runtime::spawn(async move {
        let listener = match tokio::net::TcpListener::from_std(listener) {
            Ok(l) => l,
            Err(_) => return,
        };
        let counters = Arc::new(ByteCounters::default());

        // Throttled stats emitter (500 ms)
        let counters_tick = counters.clone();
        let app_tick = app.clone();
        let stop_tick = stop.clone();
        tauri::async_runtime::spawn(async move {
            let mut prev_up = 0u64;
            let mut prev_down = 0u64;
            while !stop_tick.load(Ordering::SeqCst) {
                tokio::time::sleep(Duration::from_millis(500)).await;
                let up_total = counters_tick.up.load(Ordering::Relaxed);
                let down_total = counters_tick.down.load(Ordering::Relaxed);
                let up_rate = (up_total.saturating_sub(prev_up)) * 2;
                let down_rate = (down_total.saturating_sub(prev_down)) * 2;
                prev_up = up_total;
                prev_down = down_total;
                // In TUN mode the authenticated Clash API reader owns `traffic-tick` so that
                // local relay probes never interleave zero-rate ticks into TUN throughput.
                if emit_traffic.load(Ordering::SeqCst) {
                    let _ =
                        app_tick.emit("traffic-tick", json!({ "up": up_rate, "down": down_rate }));
                }
            }
        });

        loop {
            if stop.load(Ordering::SeqCst) {
                break;
            }
            let accept = tokio::time::timeout(Duration::from_millis(500), listener.accept()).await;
            if let Ok(Ok((stream, _))) = accept {
                let counters = counters.clone();
                tauri::async_runtime::spawn(async move {
                    let _ = handle_relay_client(stream, target_socks_port, counters).await;
                });
            }
        }
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn upstream_socks5_tunnel_handshake_works() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut g = [0u8; 3];
            s.read_exact(&mut g).await.unwrap();
            assert_eq!(g, [5, 1, 0]);
            s.write_all(&[5, 0]).await.unwrap();
            let mut hdr = [0u8; 4];
            s.read_exact(&mut hdr).await.unwrap();
            assert_eq!(hdr, [5, 1, 0, 3]);
            let mut l = [0u8; 1];
            s.read_exact(&mut l).await.unwrap();
            let mut domain = vec![0u8; l[0] as usize];
            s.read_exact(&mut domain).await.unwrap();
            assert_eq!(String::from_utf8_lossy(&domain), "example.com");
            let mut p = [0u8; 2];
            s.read_exact(&mut p).await.unwrap();
            assert_eq!(u16::from_be_bytes(p), 443);
            s.write_all(&[5, 0, 0, 1, 127, 0, 0, 1, 0, 1])
                .await
                .unwrap();
            s.write_all(b"HELLO").await.unwrap();
        });
        let mut s = open_upstream_tunnel(port, "example.com", 443)
            .await
            .unwrap();
        let mut b = [0u8; 5];
        s.read_exact(&mut b).await.unwrap();
        assert_eq!(&b, b"HELLO");
        server.await.unwrap();
    }
}
