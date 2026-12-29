// latency domain module (native ES module, split from legacy app.js).
import { S, btnTest, invoke } from './state.js';
import { log } from './support.js';
import { hashCode } from './utils.js';

export async function testAllLatency() {
  if (S.testingActive) {
    S.shouldStopTesting = true;
    invoke('cancel_latency_tests').catch(()=>{});
    if (btnTest) { btnTest.textContent = t('ping.stopping'); btnTest.disabled = true; }
    return;
  }

  S.testingActive = true;
  S.shouldStopTesting = false;
  await invoke('start_latency_tests').catch(()=>{});
  if (btnTest) btnTest.textContent = t('ping.stop_testing');

  const links = [];
  document.querySelectorAll('.server-item').forEach(item => {
    links.push(item.dataset.link);
    const latEl = item.querySelector('.server-latency');
    if (latEl) updateLatencyDisplay(latEl, t('ping.testing'));
  });

  if (links.length === 0) {
    S.testingActive = false;
    S.shouldStopTesting = false;
    if (btnTest) { btnTest.disabled = false; btnTest.textContent = t('group.test_latency'); }
    return;
  }

  const maxConcurrency = 5;
  let currentIndex = 0;
  
  async function worker() {
    while (currentIndex < links.length && !S.shouldStopTesting) {
      const index = currentIndex++;
      const link = links[index];
      
      updateLatencyUi(link, 'Testing...');
      try {
        const result = await invoke('test_single_latency', { link });
        if (S.shouldStopTesting) { updateLatencyUi(link, ''); return; }
        const parsed = typeof result === 'string' ? JSON.parse(result) : result;
        const latency = parsed.latency !== undefined ? parsed.latency : parsed;
        updateLatencyUi(link, (typeof latency === 'number' && latency > 0) ? latency : -1);
      } catch (e) {
        if (!S.shouldStopTesting) updateLatencyUi(link, -1);
      }
    }
  }

  const workers = [];
  for (let i = 0; i < maxConcurrency; i++) {
    workers.push(worker());
  }

  await Promise.all(workers);

  if (S.shouldStopTesting) {
    const placeholder = t('ping.testing');
    document.querySelectorAll('.server-item').forEach(item => {
      const latEl = item.querySelector('.server-latency');
      if (latEl && (isElementLoading(latEl) || latEl.textContent === placeholder || latEl.textContent === '...')) {
        updateLatencyDisplay(latEl, '');
      }
    });
  }

  // The flags have to reset on every exit path, not just the stop path. This used to call a
  // `finishLatencyTest` that does not exist anywhere in the app, so the normal completion threw
  // here, `testingActive` stayed true, and pingSingleItem/pingGroup have been silently refusing
  // to run ever after -- they gate on that flag.
  S.testingActive = false;
  S.shouldStopTesting = false;
}

export function isLatencyLoadingValue(val) {
  if (typeof val !== 'string') return false;
  const trimmed = val.trim();
  return trimmed === '...' || trimmed === 'Testing...' || trimmed === t('ping.testing') || trimmed === '__loading__';
}

export function isElementLoading(el) {
  return !!(el && el.classList && el.classList.contains('is-loading'));
}

export function createGlowLoaderMarkup() {
  return '<span class="latency-spinner-wrap" aria-hidden="true"><span class="latency-spinner-track"></span><span class="latency-spinner"></span></span>';
}

export async function pingSingleItem(link) {
  // Allow concurrent single-server pings (don't block on testingActive)
  // Only block if a full testAllLatency is in progress
  if (S.testingActive) return;
  await invoke('start_latency_tests').catch(() => {});
  updateLatencyUi(link, '__loading__');

  try {
    const result = await invoke('test_single_latency', { link });
    const parsed = typeof result === 'string' ? JSON.parse(result) : result;
    const latency = parsed.latency !== undefined ? parsed.latency : parsed;
    updateLatencyUi(link, (typeof latency === 'number' && latency > 0) ? latency : -1);
  } catch (e) {
    updateLatencyUi(link, -1);
  }
}

export function updateLatencyUi(link, latency) {
  const hash = hashCode(link);
  const el = document.getElementById(`latency-${hash}`);
  if (el) updateLatencyDisplay(el, latency, { animate: true });
}

export function updateLatencyDisplay(el, latency, opts = {}) {
  if (!el) return;
  const animate = opts.animate !== false;
  const wantLoading = isLatencyLoadingValue(latency);

  if (wantLoading) {
    if (isElementLoading(el)) return;
    el.className = 'server-latency is-loading';
    el.innerHTML = createGlowLoaderMarkup();
    return;
  }

  // Always update synchronously so cleanup loops never mistake an answered chip for still-loading.
  if (latency === null || latency === undefined || latency === '') {
    el.textContent = '';
    el.className = 'server-latency';
    return;
  }

  let colorCls = 'red';
  let text = '-1 ms';
  if (typeof latency === 'number') {
    if (latency <= 0) {
      text = '-1 ms';
      colorCls = 'red';
    } else if (latency < 500) {
      text = `${latency} ms`;
      colorCls = 'green';
    } else {
      text = `${latency} ms`;
      colorCls = 'yellow';
    }
  } else {
    const raw = String(latency).trim();
    text = raw.toLowerCase() === 'error' ? '-1 ms' : raw;
    colorCls = 'red';
  }

  el.textContent = text;
  el.className = `server-latency ${colorCls}` + (animate ? ' latency-fade-in' : '');
}

export async function pingGroup(groupKey) {
  if (S.testingActive) return;
  S.testingActive = true;
  S.shouldStopTesting = false;
  await invoke('start_latency_tests').catch(()=>{});

  const groupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  if (!groupEl) { S.testingActive = false; return; }

  // Expand if collapsed
  if (groupEl.classList.contains('collapsed')) {
    S.collapsedGroups[groupKey] = false;
    groupEl.classList.remove('collapsed');
  }

  const items = groupEl.querySelectorAll('.server-item');
  const links = [];
  items.forEach(item => {
    links.push(item.dataset.link);
    const latEl = item.querySelector('.server-latency');
    if (latEl) updateLatencyDisplay(latEl, '__loading__', { animate: true });
  });

  const answered = new Set();
  try {
    const results = await invoke('test_all_latency', { links });
    const parsed = typeof results === 'string' ? JSON.parse(results) : results;

    for (const [link, latency] of Object.entries(parsed)) {
      answered.add(link);
      updateLatencyUi(link, latency);
    }
  } catch (e) {
    if (!S.shouldStopTesting) {
      links.forEach(link => {
        answered.add(link);
        updateLatencyUi(link, -1);
      });
    }
  }

  // Only clear chips that truly received no answer from the backend.
  items.forEach(item => {
    if (answered.has(item.dataset.link)) return;
    const latEl = item.querySelector('.server-latency');
    if (latEl && isElementLoading(latEl)) {
      updateLatencyDisplay(latEl, '', { animate: false });
    }
  });

  S.testingActive = false;
  S.shouldStopTesting = false;
}

export async function tcpPingGroup(groupKey) {
  if (S.tcpTestingActive) return;
  S.tcpTestingActive = true;

  try {
    const groupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
    if (!groupEl) return;

    if (groupEl.classList.contains('collapsed')) {
      S.collapsedGroups[groupKey] = false;
      groupEl.classList.remove('collapsed');
    }

    const items = groupEl.querySelectorAll('.server-item');
    const links = [];
    items.forEach(item => {
      links.push(item.dataset.link);
      updateTcpLatencyUi(item.dataset.link, '__loading__');
    });

    const results = await invoke('test_all_tcp_ping', { links });
    const parsed = typeof results === 'string' ? JSON.parse(results) : results;
    const answered = new Set();

    for (const [link, ms] of Object.entries(parsed)) {
      answered.add(link);
      updateTcpLatencyUi(link, ms);
    }
    items.forEach(item => {
      if (answered.has(item.dataset.link)) return;
      const latEl = document.getElementById(`tcp-latency-${hashCode(item.dataset.link)}`);
      if (latEl && isElementLoading(latEl)) {
        updateTcpLatencyDisplay(latEl, -1, { animate: true });
      }
    });
    log(t('log.tcp_ping_done'));
  } catch (e) {
    console.error('TCP ping test failed:', e);
  } finally {
    S.tcpTestingActive = false;
  }
}

export function updateTcpLatencyUi(link, ms) {
  const el = document.getElementById(`tcp-latency-${hashCode(link)}`);
  if (el) updateTcpLatencyDisplay(el, ms, { animate: true });
}

export function updateTcpLatencyDisplay(el, ms, opts = {}) {
  if (!el) return;
  const animate = opts.animate !== false;
  const wantLoading = isLatencyLoadingValue(ms);

  if (wantLoading) {
    if (isElementLoading(el)) return;
    el.className = 'server-latency tcp is-loading';
    el.innerHTML = createGlowLoaderMarkup();
    return;
  }

  if (ms === null || ms === undefined || ms === '') {
    el.textContent = '';
    el.className = 'server-latency tcp';
    return;
  }

  if (typeof ms === 'number') {
    if (ms < 0) {
      el.textContent = 'TCP —';
      el.className = 'server-latency tcp red' + (animate ? ' latency-fade-in' : '');
    } else {
      el.textContent = `TCP ${ms} ms`;
      el.className = 'server-latency tcp ' + (ms < 500 ? 'green' : 'yellow') + (animate ? ' latency-fade-in' : '');
    }
  } else {
    el.textContent = String(ms);
    el.className = 'server-latency tcp red' + (animate ? ' latency-fade-in' : '');
  }
}
