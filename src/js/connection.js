// connection domain module (native ES module, split from legacy app.js).
import { S, countryName, invoke, ipAddress, tunToggle } from './state.js';
import { animateIpAndFlag, animateTextChange, checkIp, syncTunSwitchFromBackend, updateSmartDash } from './dash.js';
import { refreshProcessRuleWarning } from './routing.js';
import { forceShowLogs, log, showToast } from './support.js';
import { errorTag, escapeHtml, formatBytes, hashCode } from './utils.js';

export async function toggleConnection() {
  if (!S.selectedServerLink) {
    log(t('log.select_server_first'));
    return;
  }
  
  // ALWAYS allow forced disconnect if we are running or connecting to the selected server
  if ((S.isRunning || S.isConnectToLinkActive || S.isConnecting) && (S.connectedServerLink === S.selectedServerLink || !S.connectedServerLink)) {
    log(t('log.aborting'));
    S.isInvoking = true;
    updateConnectBtnText();
    try {
      await disconnect();
    } finally {
      S.isInvoking = false;
      updateConnectBtnText();
    }
    return;
  }

  if (S.isInvoking || S.isConnectToLinkActive) {
    log(t('log.processing_ui'));
    return;
  }

  S.isInvoking = true;
  updateConnectBtnText();

  try {
    if (S.isRunning) {
      if (S.connectedServerLink === S.selectedServerLink) {
        await disconnect();
      } else {
        log(t('log.switching'));
        await connectToLink(S.selectedServerLink, true);
      }
    } else {
      await connectToLink(S.selectedServerLink, false);
    }
  } finally {
    S.isInvoking = false;
    updateConnectBtnText();
  }
}

export async function connectToLink(link, seamless) {
  if (S.isConnectToLinkActive) {
    log(t('log.in_progress'));
    return;
  }
  S.isConnectToLinkActive = true;

  if (S.connectedServerLink && S.connectedServerLink !== link) {
      const oldItem = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
      if (oldItem) oldItem.classList.remove('connected', 'processing', 'timeout');
    }

    S.connectedServerLink = link;
  log(t('log.configuring_core', null, {link: link.substring(0, 40)}));

  const tunMode = tunToggle.checked;

  S.isRunning = true;
  S.isConnecting = true;
  S.isTunRouted = false;
  S.connectStartTime = Date.now();
  updateConnectBtnText();
  
  updateSmartDash('processing');
  animateIpAndFlag('---.---.---.---', null);
  animateTextChange(document.getElementById('country-name'), t('status.checking'));
    
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
  if (item) {
    item.classList.remove('connected', 'failed', 'timeout');
    item.classList.add('processing');
  }

  if (tunMode) {
    try {
      const admin = await invoke('is_admin');
      if (!admin) {
          await invoke('toggle_tun', { enabled: true });
        
        const overlay = document.createElement('div');
        overlay.className = 'elevation-overlay';
        overlay.innerHTML = `<div class="elevation-dialog"><h3>${escapeHtml(t('tun.admin_required'))}</h3><p>${escapeHtml(t('tun.admin_required_desc'))}</p></div>`;
        document.body.appendChild(overlay);
        
        // Same handover as the TUN toggle, with the same failure mode: the promise is fired on
        // a timer nobody awaits, so a refused UAC leaves the sheet up and this connect's
        // isRunning/isConnecting flags set forever. The catch undoes both, which is also what
        // lets the user click Connect again -- with the flags still raised the button would
        // only log that a connection is already in progress.
        setTimeout(() => {
          invoke('restart_as_admin').catch((e) => {
            log(t('log.tun_elevation_failed', null, {err: e}));
            overlay.remove();
            S.isRunning = false;
            S.isConnecting = false;
            S.isConnectToLinkActive = false;
            const givingUpItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (givingUpItem) givingUpItem.classList.remove('processing');
            updateConnectBtnText();
            updateSmartDash('offline');
          });
        }, 3000);
        S.isConnectToLinkActive = false;
        return;
      }
    } catch (e) {
      // `is_admin` rejecting here used to fall through to a connect that needs elevation it
      // does not have. Report it and release the flags rather than silently connecting in
      // the wrong mode.
      log(t('log.tun_admin_check_failed', null, {err: e}));
      S.isRunning = false;
      S.isConnecting = false;
      S.isConnectToLinkActive = false;
      updateConnectBtnText();
      updateSmartDash('offline');
      return;
    }
  }

    try {
        const reuseTun = Boolean(seamless && tunMode);
        const result = await invoke('connect', { link, tunMode, reuseTun });
        
        if (!S.isRunning || S.connectedServerLink !== link) {
            log(t('log.aborted'));
            // The backend may still have brought the tunnel up by now. Leaving
            // isConnecting set here is what pinned the UI on "Connecting" after a
            // proxy-only toggle: we hold the in-progress guard, so no other
            // connect is running, and the spinner has no owner left.
            S.isConnecting = false;
            updateConnectBtnText();
            const abortedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (abortedItem) abortedItem.classList.remove('processing');
            return;
        }

        if (result === null || result === undefined || result === 'ok' || result === true) {
          log(t('log.seamless'));
          
          if (!tunMode) {
            // Instantly update UI to Connected for proxy mode
            S.isConnecting = false;
            S.isTunRouted = true;
            updateSmartDash('connected');
            
            const connectedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (connectedItem) {
              connectedItem.classList.remove('processing', 'failed', 'timeout');
              connectedItem.classList.add('connected');
            }
          } else {
            // For TUN mode, keep processing until checkIp verifies connectivity
            S.isConnecting = true;
            S.isTunRouted = false;
            updateSmartDash('processing');
            const connectedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (connectedItem) {
              connectedItem.classList.remove('connected', 'failed', 'timeout');
              connectedItem.classList.add('processing');
            }
          }
          
          // Let IP checking run in background after a healthy delay to ensure old proxy socket is fully dead
          setTimeout(() => checkIp(true), (seamless && tunMode) ? 150 : 300);
          // The new link may carry a transport the app rules cannot ride on.
          refreshProcessRuleWarning();
      try { await invoke('save_last_connection', { link, tunMode }); } catch (_) {}
      
      // Start real live traffic tracking via clash API
      startTrafficTracking(link);
    } else {
      log(t('log.failed_prefix', null, {err: result}));
      forceShowLogs();
      const item = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
      if (item) {
        item.classList.remove('processing', 'connected');
      }
      await disconnect();
    }
  } catch (e) {
    if (errorTag(e) === 'log.tun_start_failed' || errorTag(e) === 'log.tun_adapter_unstable') {
      await tunFellBackToProxy(link, e);
      return;
    }
    log(t('log.error_prefix', null, {err: e}));
    forceShowLogs();
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
    if (item) {
      item.classList.remove('processing', 'connected');
    }
    await disconnect();
  } finally {
    S.isConnectToLinkActive = false;
  }
}

export function getLocalTrafficDates() {
  const now = new Date();
  const y = now.getFullYear();
  const m = String(now.getMonth() + 1).padStart(2, '0');
  const d = String(now.getDate()).padStart(2, '0');
  return { date: `${y}-${m}-${d}`, hour: `${y}-${m}-${d} ${String(now.getHours()).padStart(2, '0')}:00` };
}

export function stopTrafficTracking() {
  if (S.trafficUnlisten) {
    try { S.trafficUnlisten(); } catch (_) {}
    S.trafficUnlisten = null;
  }
  if (S.trafficFlushTimer) {
    clearInterval(S.trafficFlushTimer);
    S.trafficFlushTimer = null;
  }
}

export async function startTrafficTracking(link) {
  stopTrafficTracking();

  // The Rust session manager owns the authenticated Clash API stream (or the local
  // mixed-relay byte counters for Xray System Proxy) and emits throttled
  // `traffic-tick` events carrying bytes/sec rates `{ up, down }`. The WebView never
  // talks HTTP to 127.0.0.1:9090 and never runs a per-second querySelectorAll scan.
  let lastTickAt = performance.now();
  let pendingDownBytes = 0;
  let pendingUpBytes = 0;
  let cachedItemEl = null;
  let cachedGroup = null;
  let lastDomLookup = 0;

  const flushUsage = () => {
    if (!S.isRunning || S.connectedServerLink !== link) {
      stopTrafficTracking();
      return;
    }
    const downBytes = Math.round(pendingDownBytes);
    const upBytes = Math.round(pendingUpBytes);
    if (downBytes <= 0 && upBytes <= 0) return;
    pendingDownBytes = 0;
    pendingUpBytes = 0;
    const { date, hour } = getLocalTrafficDates();
    invoke('add_live_traffic', {
      link,
      group: cachedGroup,
      speed: downBytes + upBytes,
      upload: upBytes,
      date,
      hour,
    }).then(res => {
      if (!res || !cachedGroup || S.connectedServerLink !== link) return;
      const groupHash = hashCode(cachedGroup);
      const usageEl = document.getElementById(`client-usage-${groupHash}`);
      if (usageEl) usageEl.textContent = formatBytes(res.group_total);
      const uploadEl = document.getElementById(`client-upload-${groupHash}`);
      if (uploadEl) uploadEl.textContent = formatBytes(res.group_upload);
    }).catch(console.error);
  };

  try {
    const unlisten = await window.__TAURI__.event.listen('traffic-tick', (ev) => {
      if (!S.isRunning || S.connectedServerLink !== link) return;
      const payload = ev && ev.payload ? ev.payload : {};
      const upRate = Math.max(0, Number(payload.up) || 0);
      const downRate = Math.max(0, Number(payload.down) || 0);
      const now = performance.now();
      const elapsedSec = Math.max(0.05, Math.min(5, (now - lastTickAt) / 1000));
      lastTickAt = now;
      pendingUpBytes += upRate * elapsedSec;
      pendingDownBytes += downRate * elapsedSec;

      if (!cachedItemEl || !cachedItemEl.isConnected || now - lastDomLookup > 3000) {
        cachedItemEl = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
        cachedGroup = cachedItemEl ? cachedItemEl.dataset.group || null : null;
        lastDomLookup = now;
      }
    });
    if (!S.isRunning || S.connectedServerLink !== link) {
      unlisten();
      return;
    }
    S.trafficUnlisten = unlisten;
    S.trafficFlushTimer = setInterval(flushUsage, 3000);
  } catch (e) {
    console.error('traffic-tick subscription failed:', e);
  }
}

export async function tunFellBackToProxy(link, e) {
  const connectedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
  if (connectedItem) connectedItem.classList.remove('processing');
  S.isRunning = true;
  S.isConnecting = false;
  S.isReconnecting = false;
  S.connectedServerLink = link;
  S.isTunRouted = false;
  updateSmartDash('connected');
  updateConnectBtnText();
  syncTunSwitchFromBackend();
  // Proxy mode can carry the per-app rules a TUN adapter could not, so a warning that was
  // showing a beat ago no longer applies.
  refreshProcessRuleWarning();
  startTrafficTracking(link);
  try { await invoke('save_last_connection', { link, tunMode: false }); } catch (_) {}
  setTimeout(() => checkIp(true), 200);
  log(e);
  forceShowLogs();
}

export async function disconnect() {
  try {
    await invoke('disconnect');
    await invoke('save_last_connection', { link: "", tunMode: false });
  } catch (_) {}

  S.isRunning = false;
  S.isConnecting = false;
  S.isReconnecting = false;
  stopTrafficTracking();
  
  if (S.connectedServerLink) {
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
    if (item) {
      item.classList.remove('connected', 'processing', 'timeout');
    }
  }
  
  S.connectedServerLink = null;
  S.consecutivePingFailures = 0;
  S.isConnectToLinkActive = false;
  // Nothing is connected, so any rule that looked inert has nothing to warn about now.
  refreshProcessRuleWarning();

  // Instantly update the UI to offline/online state
  if (S.baseIp) {
    updateSmartDash('online');
    animateIpAndFlag(S.baseIp, null);
  } else {
    updateSmartDash('offline');
    animateIpAndFlag('---.---.---.---', null);
  }
  ipAddress.title = '';

  updateConnectBtnText();
  
  // Background task: check local IP and update flag/country
  // The disconnect that fired this is not awaited anywhere, so a user who reconnects in the
  // second or two this request takes is fully connected again by the time it lands. Applying
  // the result unconditionally would then flip a live dashboard back to READY and paint the
  // unproxied IP on top of the real one, where it stays -- nothing else in the UI repaints the
  // IP on its own. Capture what was connected when this started and drop the result if it is
  // no longer this disconnect's world.
  const disconnectToken = ++S.checkIpToken;
  invoke('check_ip', { useProxy: false }).then(data => {
    if (disconnectToken !== S.checkIpToken) return;
    if (S.isRunning || S.connectedServerLink) return;
    const parsed = typeof data === 'string' ? JSON.parse(data) : data;
    if (parsed.query) {
      // The sidecar is in no hurry to die, and while it is still up this request rides it even
      // though it asked for no proxy. Painting the tunnel's exit IP as the local one would make
      // the next connect compare the real proxied IP against it and report no routing.
      if (parsed.tun_routed) return;
      animateTextChange(countryName, parsed.country || t('dock.unknown_country'));
      const code = (parsed.countryCode || '').toLowerCase();
      let flagSrc = null;
      if (code && code !== 'unknown') {
        flagSrc = `https://flagcdn.com/w40/${code}.png`;
      }
      animateIpAndFlag(parsed.query || '---.---.---.---', flagSrc);
      S.baseIp = parsed.query;
      updateSmartDash('online');
    }
  }).catch(() => {});
}

export function updateConnectBtnText() {
  const btnConnect = document.getElementById('btn-connect');
  if (!btnConnect) return;
  const textSpan = btnConnect.querySelector('.connect-text');

  if (!S.selectedServerLink) {
    // Nothing is selected. This used to early-return and keep whatever label a previous
    // selection had painted, so deleting the connected server left a button reading
    // "Disconnect" that only logged "select a server first" when clicked -- a control that
    // explains neither its state nor why it does nothing.
    if (textSpan) textSpan.textContent = t('common.connect');
    btnConnect.classList.remove('disconnect');
    const group = document.getElementById('lcd-capsule');
    if (group) group.classList.remove('disconnect');
    return;
  }

  if (S.isRunning) {
    if (S.selectedServerLink === S.connectedServerLink) {
      if (textSpan) textSpan.textContent = t('common.disconnect');
      btnConnect.classList.add('disconnect');
      const group = document.getElementById('lcd-capsule');
      if (group) group.classList.add('disconnect');
    } else {
      if (textSpan) textSpan.textContent = t('common.switch_server');
      btnConnect.classList.remove('disconnect');
      const group = document.getElementById('lcd-capsule');
      if (group) group.classList.remove('disconnect');
    }
  } else {
    if (textSpan) textSpan.textContent = t('common.connect');
    btnConnect.classList.remove('disconnect');
    const group = document.getElementById('lcd-capsule');
    if (group) group.classList.remove('disconnect');
  }
}

export async function handleConnectToFastest() {
  const btn = document.getElementById('btn-connect-fastest');
  const label = document.getElementById('btn-connect-fastest-label');
  if (btn && btn.disabled) return;
  if (btn) btn.disabled = true;
  if (label) label.textContent = t('btn.connecting_fastest');
  try {
    const bestLink = await invoke('find_fastest_server', { excludeLink: null });
    if (!bestLink) throw new Error('No reachable server');
    if (S.isRunning && S.connectedServerLink === bestLink) {
      showToast(t('status.connected'));
      return;
    }
    S.selectedServerLink = bestLink;
    log(t('log.fastest_found', null, { link: bestLink.split('#').pop() || bestLink.slice(0, 40) }));
    await connectToLink(bestLink, S.isRunning);
  } catch (e) {
    log(t('log.fastest_failed', null, { err: e }));
    showToast(t('log.fastest_failed', null, { err: e }));
  } finally {
    if (btn) btn.disabled = false;
    if (label) label.textContent = t('btn.connect_fastest');
  }
}

export async function tryAutoFailover(excludeLink) {
  if (!S.autoFailoverEnabled || S.isFailoverInFlight) return false;
  const now = Date.now();
  if (now - S.lastFailoverAt < 45000) return false;
  S.isFailoverInFlight = true;
  S.lastFailoverAt = now;
  try {
    const avoid = excludeLink || S.connectedServerLink || null;
    const bestLink = await invoke('find_fastest_server', { excludeLink: avoid });
    if (!bestLink || (S.isConnectToLinkActive && S.connectedServerLink === bestLink)) return false;
    log(t('log.failover_switching', null, { link: bestLink.split('#').pop() || bestLink.slice(0, 40) }));
    S.selectedServerLink = bestLink;
    S.connectedServerLink = null;
    await connectToLink(bestLink, false);
    return true;
  } catch (e) {
    log(t('log.fastest_failed', null, { err: e }));
    return false;
  } finally {
    S.isFailoverInFlight = false;
  }
}
