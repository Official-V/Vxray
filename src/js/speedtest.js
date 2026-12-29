// speedtest domain module (native ES module, split from legacy app.js).
import { S, invoke } from './state.js';
import { log } from './support.js';

export function updateSpeedGaugeScale(mbps) {
  const scales = [100, 250, 500, 1000, 2000];
  const wanted = scales.find(s => mbps <= s) || 2000;
  if (wanted > S.stGaugeMax) S.stGaugeMax = wanted;
}

export async function startSpeedTest() {
  const btnGo = document.getElementById('st-btn-go-large');
  const btnStop = document.getElementById('st-btn-stop');
  const gaugeArea = document.getElementById('st-gauge-area');
  const resultsArea = document.getElementById('st-results');

  if (S.stActive) {
    if (S.stAbortController) {
      S.stAbortController.abort();
      S.stAbortController = null;
    }
    return;
  }

  S.stActive = true;
  S.stUiGeneration++;
  S.stGaugeMax = 100;
  S.stAbortController = new AbortController();
  const signal = S.stAbortController.signal;

  btnGo.style.opacity = '0';
  btnGo.style.pointerEvents = 'none';
  setTimeout(() => {
    btnGo.style.display = 'none';
    gaugeArea.style.display = 'flex';
    btnStop.style.display = 'block';
    setTimeout(() => {
      gaugeArea.style.opacity = '1';
      resultsArea.style.opacity = '1';
    }, 50);
  }, 300);

  document.getElementById('st-val-ping').textContent = '---';
  document.getElementById('st-val-download').textContent = '---';
  document.getElementById('st-val-upload').textContent = '---';
  setGauge(0);

  const irPingUrl = 'https://www.aparat.com/favicon.ico';
  const DURATION_MS = 8000;
  const WARMUP_MS = 600;
  const STREAMS = 3;

  async function iranPing(sig) {
    const t0 = performance.now();
    await fetch(`${irPingUrl}?_=${Date.now()}`, { cache: 'no-store', mode: 'no-cors', signal: sig });
    return Math.round(performance.now() - t0);
  }

  // Concurrent streaming download: no large buffers are allocated. Stream chunks are
  // read and immediately dropped; streams are re-issued if they finish early.
  async function runDownloadStreams(durationMs, onSample) {
    const dlStart = performance.now();
    let measuredBytes = 0;
    let warmupEnded = false;
    let lastUiUpdate = 0;

    const worker = async () => {
      while (!signal.aborted && performance.now() - dlStart < durationMs) {
        const url = `https://speed.cloudflare.com/__down?bytes=25000000&_=${Date.now()}`;
        try {
          const resp = await fetch(url, { cache: 'no-store', signal });
          if (!resp.ok || !resp.body) break;
          const reader = resp.body.getReader();
          try {
            while (!signal.aborted) {
              const { done, value } = await reader.read();
              if (done || !value) break;
              const now = performance.now() - dlStart;
              if (!warmupEnded && now >= WARMUP_MS) warmupEnded = true;
              if (warmupEnded) measuredBytes += value.byteLength;

              if (now >= durationMs) {
                try { await reader.cancel(); } catch (_) {}
                break;
              }
              if (now >= 100 && now - lastUiUpdate >= 200) {
                lastUiUpdate = now;
                const measureWindowSec = Math.max(0.05, (now - Math.min(now, WARMUP_MS)) / 1000);
                const mbps = (measuredBytes * 8) / measureWindowSec / 1e6;
                onSample(mbps, now);
              }
            }
          } finally {
            try { reader.releaseLock(); } catch (_) {}
          }
        } catch (e) {
          if (signal.aborted || e.name === 'AbortError') break;
          await new Promise(r => setTimeout(r, 300));
        }
      }
    };

    await Promise.all(Array.from({ length: STREAMS }, () => worker()));
    const totalMs = performance.now() - dlStart;
    const measuredSec = Math.max(0.1, (totalMs - Math.min(totalMs, WARMUP_MS)) / 1000);
    return (measuredBytes * 8) / measuredSec / 1e6;
  }

  // Concurrent upload with ONE reusable 2 MB buffer shared by 3 XHR workers (~2 MB
  // total RAM instead of the old 200 MB allocation that OOM'd low-memory machines).
  function runUploadStreams(durationMs, onSample) {
    return new Promise((resolve) => {
      const ulStart = performance.now();
      const chunk = new Uint8Array(2 * 1024 * 1024);
      chunk.fill(0x5A);
      const xhrs = new Set();
      let activeTotalLoaded = 0;
      let measureBaseLoaded = 0;
      let measureBaseMs = 0;
      let lastUiUpdate = 0;
      let settled = false;
      let timerId = null;

      const finish = (err) => {
        if (settled) return;
        settled = true;
        if (timerId) clearTimeout(timerId);
        xhrs.forEach(x => { try { x.abort(); } catch (_) {} });
        xhrs.clear();
        const totalMs = performance.now() - ulStart;
        const sec = Math.max(0.1, (totalMs - measureBaseMs) / 1000);
        const mbps = (activeTotalLoaded * 8) / sec / 1e6;
        if (err) resolve(0);
        else resolve(mbps);
      };

      signal.addEventListener('abort', () => finish(new Error('Aborted')), { once: true });

      const launch = () => {
        if (settled || signal.aborted) return;
        if (performance.now() - ulStart >= durationMs) { finish(null); return; }
        const xhr = new XMLHttpRequest();
        xhrs.add(xhr);
        let lastLoaded = 0;
        xhr.open('POST', 'https://speed.cloudflare.com/__up', true);
        xhr.upload.onprogress = (e) => {
          if (settled) return;
          const delta = Math.max(0, e.loaded - lastLoaded);
          lastLoaded = e.loaded;
          activeTotalLoaded += delta;
          const elapsed = performance.now() - ulStart;
          if (measureBaseMs === 0 && elapsed >= WARMUP_MS) {
            measureBaseMs = elapsed;
            measureBaseLoaded = activeTotalLoaded;
          }
          if (elapsed >= 100 && elapsed - lastUiUpdate >= 200) {
            lastUiUpdate = elapsed;
            const winMs = measureBaseMs > 0 ? elapsed - measureBaseMs : elapsed;
            const winBytes = measureBaseMs > 0 ? activeTotalLoaded - measureBaseLoaded : activeTotalLoaded;
            const mbps = (winBytes * 8) / Math.max(0.05, winMs / 1000) / 1e6;
            onSample(mbps, elapsed);
          }
        };
        const onDone = () => {
          xhrs.delete(xhr);
          if (settled) return;
          if (performance.now() - ulStart >= durationMs) finish(null);
          else launch();
        };
        xhr.onload = onDone;
        xhr.onerror = onDone;
        xhr.onabort = () => { xhrs.delete(xhr); };
        xhr.send(chunk);
      };

      for (let i = 0; i < STREAMS; i++) launch();
      timerId = setTimeout(() => {
        const totalMs = performance.now() - ulStart;
        const sec = Math.max(0.1, (totalMs - measureBaseMs) / 1000);
        const bytes = measureBaseMs > 0 ? activeTotalLoaded - measureBaseLoaded : activeTotalLoaded;
        const mbps = (bytes * 8) / sec / 1e6;
        settled = true;
        if (timerId) clearTimeout(timerId);
        xhrs.forEach(x => { try { x.abort(); } catch (_) {} });
        xhrs.clear();
        resolve(mbps);
      }, durationMs);
    });
  }

  let dlAvgMbps = 0;
  let ulAvgMbps = 0;
  try {
    let pingMs;
    if (S.isRunning && S.connectedServerLink) {
      try {
        const rawLat = await invoke('get_live_ping', { link: S.connectedServerLink });
        pingMs = typeof rawLat === 'number' ? rawLat : parseInt(rawLat);
      } catch (_) {
        pingMs = 'Error';
      }
    } else {
      try { pingMs = await iranPing(signal); } catch (e) {
        if (e.name === 'AbortError') throw e;
        pingMs = 'Error';
      }
    }
    document.getElementById('st-val-ping').textContent = (typeof pingMs === 'number' ? pingMs + ' ms' : pingMs);

    if (signal.aborted) throw new Error('Aborted');
    dlAvgMbps = await runDownloadStreams(DURATION_MS, (mbps) => {
      setGauge(mbps);
      document.getElementById('st-val-download').textContent = mbps.toFixed(2);
    });
    if (signal.aborted) throw new Error('Aborted');
    document.getElementById('st-val-download').textContent = dlAvgMbps.toFixed(2);

    await new Promise(r => setTimeout(r, 600));
    if (signal.aborted) throw new Error('Aborted');
    setGauge(0);

    ulAvgMbps = await runUploadStreams(DURATION_MS, (mbps) => {
      setGauge(mbps);
      document.getElementById('st-val-upload').textContent = mbps.toFixed(2);
    });
    if (signal.aborted) throw new Error('Aborted');
    document.getElementById('st-val-upload').textContent = ulAvgMbps.toFixed(2);
    log(t('log.speedtest_done', null, { dl: dlAvgMbps.toFixed(2), ul: ulAvgMbps.toFixed(2) }));
  } catch (e) {
    if (e.name === 'AbortError' || e.message === 'Aborted') {
      log(t('log.stopped_by_user'));
    } else {
      log(t('log.speedtest_failed', null, { err: e }));
    }
  } finally {
    S.stActive = false;
    S.stAbortController = null;
    setGauge(0);
    document.getElementById('st-speed-value').textContent = '0.00';

    const myGeneration = S.stUiGeneration;
    setTimeout(() => {
      if (myGeneration !== S.stUiGeneration) return;
      gaugeArea.style.opacity = '0';
      btnStop.style.display = 'none';
      setTimeout(() => {
        if (myGeneration !== S.stUiGeneration) return;
        gaugeArea.style.display = 'none';
        btnGo.style.display = 'block';
        setTimeout(() => {
          if (myGeneration !== S.stUiGeneration) return;
          btnGo.style.opacity = '1';
          btnGo.style.pointerEvents = 'auto';
        }, 50);
      }, 500);
    }, 1500);
  }
}

export function setGauge(mbps) {
  const value = Math.max(0, Number(mbps) || 0);
  updateSpeedGaugeScale(value);
  const pct = Math.min(1, value / S.stGaugeMax);
  const offset = 251 - (251 * pct);
  const elFill = document.getElementById('st-gauge-fill');
  if (elFill) elFill.style.strokeDashoffset = offset;
  const deg = -90 + (180 * pct);
  const elNeedle = document.getElementById('st-gauge-needle');
  if (elNeedle) elNeedle.style.transform = 'rotate(' + deg + 'deg)';
  const elVal = document.getElementById('st-speed-value');
  if (elVal) elVal.textContent = value.toFixed(2);
}
