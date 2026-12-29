// dash domain module (native ES module, split from legacy app.js).
import { S, countryName, invoke, logViewer, tunToggle } from './state.js';
import { connectToLink, disconnect, startTrafficTracking, tryAutoFailover, tunFellBackToProxy } from './connection.js';
import { pingSingleItem } from './latency.js';
import { refreshSubscriptions } from './subscriptions.js';
import { log } from './support.js';
import { errorTag, escapeHtml } from './utils.js';

export function applyTheme(theme) {
  if (theme !== 'light' && theme !== 'dark') theme = 'dark';
  document.documentElement.setAttribute('data-theme', theme);
  try { localStorage.setItem('vxray_theme', theme); } catch (_) {}
  const toggle = document.getElementById('toggle-light-theme');
  if (toggle && toggle.checked !== (theme === 'light')) toggle.checked = (theme === 'light');
}

export function animateTextChange(element, newText) {
  if (!element || element.textContent === newText) return;
  element.style.transition = 'opacity 0.2s ease-in-out';
  element.style.opacity = '0';
  setTimeout(() => {
    element.textContent = newText;
    element.style.opacity = '1';
    if (newText.length > 15) element.title = newText;
  }, 200);
}

export function animateIpAndFlag(newIp, newFlagSrc) {
  const ipAddress = document.getElementById('ip-address');
  const flagImg = document.getElementById('flag-img');
  if (!ipAddress || !flagImg) return;

  if (ipAddress.textContent === newIp && flagImg.src === newFlagSrc) return;

  // Cleanup old transitions so they don't fight with Web Animations API
  ipAddress.style.transition = 'none';
  flagImg.style.transition = 'none';

  const animOut = [
    { opacity: 1, transform: 'translateY(0) scale(1) rotateX(0deg)', filter: 'blur(0px)' },
    { opacity: 0, transform: 'translateY(-15px) scale(0.9) rotateX(45deg)', filter: 'blur(8px)' }
  ];
  
  const animIn = [
    { opacity: 0, transform: 'translateY(15px) scale(0.9) rotateX(-45deg)', filter: 'blur(8px)' },
    { opacity: 1, transform: 'translateY(0) scale(1) rotateX(0deg)', filter: 'blur(0px)' }
  ];
  
  const options = { duration: 600, easing: 'cubic-bezier(0.68, -0.55, 0.265, 1.55)', fill: 'forwards' };

  const p1 = ipAddress.animate(animOut, { ...options, duration: 400, easing: 'ease-in' }).finished;
  const p2 = flagImg.animate(animOut, { ...options, duration: 400, easing: 'ease-in' }).finished;

  Promise.all([p1, p2]).then(() => {
    ipAddress.textContent = newIp;
    if (newIp.length > 15) ipAddress.title = newIp;

    if (newFlagSrc) {
      flagImg.src = newFlagSrc;
      flagImg.style.display = 'inline';
    } else {
      flagImg.style.display = 'none';
      flagImg.src = '';
    }

    const ipIn = ipAddress.animate(animIn, options);
    const flagIn = flagImg.animate(animIn, options);

    // A forwards fill pins filter:blur(0) on the element forever, which outranks the
    // .spoiler class and would stop the IP blur toggle from ever applying. Commit the
    // end state by hand instead.
    ipIn.onfinish = () => ipIn.cancel();
    flagIn.onfinish = () => flagIn.cancel();
  }).catch(() => {});
}

export function updateSmartDash(state, pingMs = null) {
  S._lastDashState = state;
  S._lastDashPing = pingMs;

  const dash = document.getElementById('lcd-network');
  const capsule = document.getElementById('lcd-capsule');

  const icon = document.getElementById('dash-icon');
  const title = document.getElementById('dash-title');
  const subtitle = document.getElementById('dash-subtitle');
  const rimPing = document.getElementById('live-ping-rim');
  
  if (!dash || !icon || !title || !subtitle) return;
  
  dash.classList.remove('offline', 'online', 'processing', 'connected', 'timeout');
  dash.classList.add(state);
  if (capsule) {
    capsule.classList.remove('offline', 'online', 'processing', 'connected', 'timeout');
    capsule.classList.add(state);
  }
  
  const IOS_SPINNER_HTML = `<div class="ios-spinner"><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div></div>`;

  const setCapsuleBadge = (text, color = null, bg = null) => {
    if (rimPing) {
      rimPing.textContent = text;
      rimPing.style.color = color || 'var(--ov-04)';
      rimPing.style.background = bg || 'var(--ov-006)';
      rimPing.style.border = '1px solid var(--ov-008)';
      rimPing.style.boxShadow = 'inset 0 1px 2px rgba(0,0,0,0.12)';
      rimPing.style.minWidth = '48px';
    }
  };
  
  if (state === 'offline') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="15" y1="9" x2="9" y2="15"></line><line x1="9" y1="9" x2="15" y2="15"></line></svg>';
    title.textContent = t('status.offline');
    subtitle.textContent = t('status.waiting_network');
    setCapsuleBadge('OFF', 'var(--ov-03)');
  } else if (state === 'online') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"></path><polyline points="22 4 12 14.01 9 11.01"></polyline></svg>';
    title.textContent = t('status.system_ready');
    subtitle.textContent = t('status.idle');
    setCapsuleBadge('READY', 'var(--ov-045)');
  } else if (state === 'processing') {
    icon.innerHTML = IOS_SPINNER_HTML;
    title.textContent = t('status.processing');
    subtitle.textContent = t('status.connecting_server');
    if (rimPing) {
      rimPing.innerHTML = IOS_SPINNER_HTML;
      rimPing.style.background = 'var(--ov-008)';
      rimPing.style.border = '1px solid var(--ov-018)';
      rimPing.style.boxShadow = 'inset 0 1px 2px rgba(0,0,0,0.12), 0 0 14px var(--ov-018)';
      rimPing.style.minWidth = '48px';
    }
  } else if (state === 'timeout') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="12" y1="8" x2="12" y2="12"></line><line x1="12" y1="16" x2="12.01" y2="16"></line></svg>';
    title.textContent = t('status.timeout');

    const livePingToggle = document.getElementById('toggle-live-ping');
    const isPingEnabled = livePingToggle ? livePingToggle.checked : true;
    const tunSwitch = document.getElementById('tun-toggle');
    const isTun = tunSwitch ? tunSwitch.checked : false;

    subtitle.textContent = t(isTun ? 'status.global_tunnel' : 'status.system_proxy');
    subtitle.style.color = 'var(--text-secondary)';

    setCapsuleBadge('ERR', '#fbbf24', 'rgba(251,191,36,0.1)');
  } else if (state === 'connected') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="pulse"><path d="M22 12h-4l-3 9L9 3l-3 9H2"></path></svg>';
    title.textContent = t('status.connected');
    
    const livePingToggle = document.getElementById('toggle-live-ping');
    const isPingEnabled = livePingToggle ? livePingToggle.checked : true;
    const tunSwitch = document.getElementById('tun-toggle');
    const isTun = tunSwitch ? tunSwitch.checked : false;
    
    subtitle.textContent = t(isTun ? 'status.global_tunnel' : 'status.system_proxy');
    subtitle.style.color = 'var(--text-secondary)';

    if (pingMs === 'Timeout') {
      setCapsuleBadge('ERR', '#ef4444', 'rgba(239,68,68,0.1)');
    } else if (!isPingEnabled) {
      setCapsuleBadge('LIVE', '#4ade80', 'rgba(74,222,128,0.1)');
    } else {
      if (pingMs === null) {
        if (rimPing && rimPing.textContent && rimPing.textContent.includes('ms')) {
          // Preserve the last known ping value during transient updates
        } else {
          setCapsuleBadge('PING', 'var(--ov-04)');
        }
      } else {
        const pingColor = pingMs < 500 ? '#4ade80' : '#fbbf24';
        setCapsuleBadge(pingMs + ' ms', pingColor, 'var(--ov-006)');
      }
    }
  }
}

export function updateTunUIState() {
  const tunSwitch = document.getElementById('tun-toggle');
  if (!tunSwitch) return;
  
  const microCheckbox = document.getElementById('micro-tun-checkbox');
  if (microCheckbox) {
      microCheckbox.checked = tunSwitch.checked;
  }
}

export function toggleMicroDrawer() {
  const sidebar = document.getElementById('sidebar');
  const drawer = document.getElementById('lcd-network');
  
  if (sidebar && sidebar.classList.contains('collapsed')) {
    sidebar.classList.remove('collapsed');
    if (drawer) {
      drawer.classList.add('open');
      localStorage.setItem('drawerOpen', 'true');
    }
    return;
  }
  
  if (drawer) {
    const isOpen = drawer.classList.toggle('open');
    localStorage.setItem('drawerOpen', isOpen ? 'true' : 'false');
  }
}

export function toggleTunUI() {
  const tunSwitch = document.getElementById('tun-toggle');
  if (!tunSwitch) return;
  tunSwitch.checked = !tunSwitch.checked;
  const e = new Event('change');
  tunSwitch.dispatchEvent(e);
}

export function toggleSidebar() {
  document.getElementById('sidebar').classList.toggle('collapsed');
}

export function switchTab(index) {
  document.getElementById('tab-servers').classList.toggle('active', index === 0);
  document.getElementById('tab-subscriptions')?.classList.toggle('active', index === 1);
  document.getElementById('tab-routing')?.classList.toggle('active', index === 2);
  document.getElementById('tab-settings').classList.toggle('active', index === 3);
  document.getElementById('tab-speedtest')?.classList.toggle('active', index === 4);
  
  document.getElementById('page-servers').classList.toggle('active', index === 0);
  document.getElementById('page-subscriptions')?.classList.toggle('active', index === 1);
  document.getElementById('page-routing')?.classList.toggle('active', index === 2);
  document.getElementById('page-settings').classList.toggle('active', index === 3);
  document.getElementById('page-speedtest')?.classList.toggle('active', index === 4);

  // Only show log button on Servers tab
  const logBtn = document.getElementById('btn-logs');
  if (logBtn) {
    logBtn.style.display = index === 0 ? '' : 'none';
    if (index !== 0 && S.logsOpen) {
      S.logsOpen = false;
      logViewer.classList.remove('open');
      logBtn.classList.remove('active');
    }
  }

  if (index === 1) {
    refreshSubscriptions();
  }
}

export async function checkIp(useProxy) {
  if (useProxy && !S.isRunning) return;

  const myToken = ++S.checkIpToken;
  try {
    const data = await invoke('check_ip', { useProxy });
    if (useProxy && !S.isRunning) return; // Disconnected while awaiting
    if (myToken !== S.checkIpToken) return; // A later connect or disconnect superseded this one
    
    const parsed = typeof data === 'string' ? JSON.parse(data) : data;

    if (parsed.error) {
      if (S.isRunning && S.isConnecting) {
        if (Date.now() - S.connectStartTime > 15000) {
          log(t('log.timeout_unreachable'));
          S.isConnecting = false;
          S.consecutivePingFailures = 4; // Force ping failure state so it matches
          updateSmartDash('timeout');
          
          if (S.connectedServerLink) {
            const item = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
            if (item) {
              item.classList.remove('processing', 'connected');
              item.classList.add('timeout');
            }
          }
          return;
        }
        const pollInterval = (Date.now() - S.connectStartTime < 3000) ? 250 : 500;
        setTimeout(() => checkIp(useProxy), pollInterval);
        return;
      }
      animateTextChange(countryName, t('dock.ip_failed'));
      animateIpAndFlag(t('dock.ip_failed'), 'data:image/svg+xml;charset=utf-8,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 viewBox=%220 0 24 24%22 fill=%22%2394a3b8%22%3E%3Cpath d=%22M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39z%22/%3E%3C/svg%3E');
      return;
    }

    if (S.isRunning && S.isConnecting) {
      // A TUN adapter routes the app's own unproxied requests too, so this probe reports the
      // tunnel's exit IP and the comparison underneath can only ever agree. In that mode "traffic
      // is not being routed" is undecidable from two IPs that cannot differ, so the test is
      // skipped rather than allowed to call a working tunnel a timeout.
      if (!useProxy && !parsed.tun_routed && S.baseIp && parsed.query === S.baseIp) {
        if (Date.now() - S.connectStartTime > 15000) {
          log(t('log.timeout_routing'));
          S.isConnecting = false;
          S.consecutivePingFailures = 4;
          updateSmartDash('timeout');
          
          if (S.connectedServerLink) {
            const item = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
            if (item) {
              item.classList.remove('processing', 'connected');
              item.classList.add('timeout');
            }
          }
          return;
        }
        const pollInterval2 = (Date.now() - S.connectStartTime < 3000) ? 250 : 500;
        setTimeout(() => checkIp(useProxy), pollInterval2);
        return;
      }

      if (!S.isTunRouted) {
        S.isTunRouted = true;
        runLivePing();
      }
    }

    if (S.isRunning) {
      if (!useProxy) {
        // The probe that asks for no proxy still rides a live TUN adapter, so in that mode its
        // address is the tunnel's exit and storing it here would poison the comparison above
        // for the whole session.
        if (parsed.query && !S.baseIp && !parsed.tun_routed) S.baseIp = parsed.query;
        return; // Prevent delayed local IP check from overwriting VPN IP
      }

      if (S.isConnecting && S.isTunRouted) {
        S.consecutiveReconnects = 0;
        log(t('log.connected_ip', null, {ip: parsed.query}));
      } else if (!S.isConnecting && !S.testingActive) {
        // Do not overwrite ping
      }
    } else {
      // Not connected but got an IP — we're online (just idle)
      if (!useProxy) {
        // A sidecar still winding down answers this probe through the tunnel, so the address is
        // not the machine's own. Leaving baseIp empty shows no IP rather than recording one the
        // next connect would compare its proxied IP against.
        if (!parsed.tun_routed) {
          updateSmartDash('online');
          S.baseIp = parsed.query;
        }
      }
    }

    animateTextChange(countryName, parsed.country || t('dock.unknown_country'));
    const code = (parsed.countryCode || '').toLowerCase();
    let flagSrc = null;
    if (code && code !== 'unknown') {
      flagSrc = `https://flagcdn.com/w40/${code}.png`;
    }
    animateIpAndFlag(parsed.query || '---.---.---.---', flagSrc);
  } catch (e) {
    if (S.isRunning && S.isConnecting) {
      if (Date.now() - S.connectStartTime > 5000) {
        log(t('log.timeout_network'));
        S.isConnecting = false;
        S.consecutivePingFailures = 4;
        updateSmartDash('timeout');
        
        if (S.connectedServerLink) {
          const item = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
          if (item) {
            item.classList.remove('processing', 'connected');
            item.classList.add('timeout');
          }
        }
        return;
      }
      const pollInterval3 = (Date.now() - S.connectStartTime < 3000) ? 250 : 500;
      setTimeout(() => checkIp(useProxy), pollInterval3);
    }
  }
}

export function applyLivePingToggle() {
  updateSmartDash(S._lastDashState, S._lastDashPing);
}

export async function runLivePing() {
  if (!S.isRunning || !S.connectedServerLink) {
    updateLivePingLabel(null);
    return;
  }

  const currentLink = S.connectedServerLink;
  const pingStartTime = Date.now();
  try {
    const latency = await invoke('get_live_ping', { link: currentLink });
    if (currentLink === S.connectedServerLink && S.connectStartTime <= pingStartTime) {
      updateLivePingLabel(latency);
    }
  } catch (_) {
    if (currentLink === S.connectedServerLink && S.connectStartTime <= pingStartTime) {
      updateLivePingLabel(null);
    }
  }
}

export function updateLivePingLabel(latency) {
  if (!S.isRunning) {
    S.consecutivePingFailures = 0;
    return;
  }

  if (latency === null || latency === 'Timeout' || latency === undefined) {
    S.consecutivePingFailures++;
    
    if (S.consecutivePingFailures >= 4) {
      log(t('log.may_be_unreachable'));
      if (S.isConnecting) {
        S.isConnecting = false; // Give up loading state and show timeout visually
      }
      updateSmartDash('timeout');
      
      if (S.connectedServerLink) {
        const item = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
        if (item) {
          item.classList.remove('processing');
          item.classList.remove('connected');
          item.classList.add('timeout');
        }
      }
    } else {
      if (S.isConnecting) {
        updateSmartDash('processing');
      } else {
        // Suppress transient 'Timeout' error state to prevent UI flashing.
        // It smoothly preserves the last known ping value until the max failure limit is reached.
        updateSmartDash('connected', null);
      }
    }
    return;
  }

  S.consecutivePingFailures = 0;

  const ms = typeof latency === 'number' ? latency : parseInt(latency);
  
  if (S.connectedServerLink && (!S.isConnecting || S.isTunRouted)) {
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
    if (item) {
      item.classList.remove('processing');
      item.classList.remove('timeout');
      item.classList.add('connected');
    }
  }
  
  if (S.isConnecting) {
    if (S.isTunRouted) {
      S.isConnecting = false;
      updateSmartDash('connected', ms);
    } else {
      updateSmartDash('processing');
    }
  } else {
    updateSmartDash('connected', ms);
  }
}

export async function checkCoreHealth() {
  // A mode switch holds the backend's reload lock for as long as it is bringing the adapter up,
  // and `revive_tun` takes the same lock. A beat that fires mid-switch queues a repair behind a
  // supervised bring-up that will report its own outcome, and the next beat queues another. Each
  // one then runs its own reload once the lock is free, so a slow adapter stopped being slow and
  // became a freeze. `isConnecting` is set for the whole switch in `handleTunToggle` and cleared
  // on every path out of it.
  if (!S.isRunning || S.isReconnecting || S.isConnectToLinkActive || S.isConnecting) return;

  try {
    const alive = await invoke('is_core_alive');
      if (!alive) {
        // A TUN session is two processes: the adapter and the core beneath it. Losing the adapter
        // used to be answered by reconnecting, which kills the core as well -- the session dies
        // over one replaceable process, and that is the "the connection dies" half of TUN mode.
        // Ask for the adapter alone back first. It reports whether the session survived without a
        // reconnect; a session it cannot repair returns false and takes the reconnect below.
        let revived = false;
        try {
          revived = await invoke('revive_tun');
        } catch (e) {
          // The reload lands in proxy mode when the adapter will not stay up, and the backend tags
          // the error for a human message. Log it and let the reconnect decide whether it is still
          // needed -- the liveness re-check below is what stops a needless one.
          log(e);
          // The backend cleared its TUN flag on the way down, and the switch has to agree before
          // the reconnect below reads it: `connectToLink` takes its mode from this checkbox, so a
          // stale ON sends the repair straight back into the same adapter that just failed.
          await syncTunSwitchFromBackend();
          revived = false;
        }

        if (revived) {
          // The adapter is a new process, so the routes it published are new too; the dashboard is
          // otherwise showing the latency of an adapter that no longer exists.
          S.isTunRouted = true;
          S.consecutivePingFailures = 0;
          // `revive_tun` reports success only once the adapter has installed a default route, so
          // the dashboard can settle on the real state right away rather than on a process that
          // is alive but still coming up. Without this the poll's next beat would repaint a
          // latency for a tunnel that is not carrying anything yet.
          updateSmartDash('connected');
          return;
        }

        // The session really is gone, or the reload could not save it. Re-check liveness before
        // reconnecting: a sidecar the reload repaired between the two calls leaves nothing to do,
        // and reconnecting anyway is the needless disconnect this whole branch exists to avoid.
        if (await invoke('is_core_alive')) {
          // The reload put the session into proxy mode when it could not bring the adapter back,
          // and this is the only path that knows. `isTunRouted` is still true from before and the
          // ping label below believes it, so the dashboard keeps advertising a tunnel over a
          // machine that routes through the system proxy.
          if (S.isTunRouted) {
            S.isTunRouted = false;
            await syncTunSwitchFromBackend();
          }
          return;
        }

        // Save the link before any state changes
        const savedLink = S.connectedServerLink;
        if (!savedLink) return;
        
        S.isReconnecting = true;
        S.consecutiveReconnects++;
        updateSmartDash('processing');
        
        if (S.consecutiveReconnects > 3) {
          if (S.autoFailoverEnabled && await tryAutoFailover(savedLink)) {
            S.consecutiveReconnects = 0;
            S.isReconnecting = false;
            return;
          }
          log(t('log.core_start_failed', null, {count: S.consecutiveReconnects}));
          S.isReconnecting = false;
          S.isRunning = false;
          // Cleared before the disconnect is awaited rather than after: until that async call
          // lands, isRunning is still true, so the next 2s poll saw a dead core and started
          // another reconnect cycle on top of this give-up -- the two took turns logging
          // "failed" and "reconnecting" indefinitely.
          await disconnect();
          return;
        }

        log(t('log.core_reconnecting', null, {count: S.consecutiveReconnects, link: savedLink.substring(0, 40)}));
        
        // Wait a moment then reconnect
        setTimeout(async () => {
          if (S.isConnectToLinkActive || !S.isReconnecting) {
              log(t('log.reconnect_aborted'));
              S.isReconnecting = false;
              return;
          }
          try {
            S.connectedServerLink = null; // Reset so connectToLink works clean
            S.isRunning = false;
            S.isConnecting = false;
            S.selectedServerLink = savedLink;
            await connectToLink(savedLink, false);
            S.isReconnecting = false;
            // We do not reset consecutiveReconnects here; we wait for a successful connection to do it.
          } catch (e) {
            log(t('log.reconnect_failed', null, {err: e}));
            // Restore state for next retry attempt
            S.connectedServerLink = savedLink;
            S.isRunning = true; // Keep health check alive
            S.isReconnecting = false;
            // The next health check (every 2s) will detect core is dead and retry
          }
        }, 2000);
      }
  } catch (_) {}
}

export async function syncTunSwitchFromBackend() {
  try {
    const enabled = await invoke('get_tun_enabled');
    if (tunToggle) {
      tunToggle.checked = !!enabled;
      updateTunUIState();
    }
  } catch (_) {}
}

export async function handleTunToggle() {
  // The chip has no debounce of its own: each click dispatches a fresh `change`, and a mode
  // switch costs up to the readiness window. A second click while the first is still in flight
  // does not cancel it -- `switch_tun_mode` holds the reload lock for its whole run, so the two
  // serialize and the second one kills a sidecar the first one only just started, over a link the
  // user may have changed in between. Refusing the click is the only safe answer, and the flag is
  // cleared on every way out below rather than at one site.
  if (S.isTunSwitching) {
    log(t('log.processing_ui'));
    return;
  }
  S.isTunSwitching = true;
  const done = () => { S.isTunSwitching = false; };

  const checked = tunToggle.checked;
  // Instantly update the visual micro-checkbox so the UI feels smooth and responsive
  updateTunUIState();

  if (checked) {
    try {
      const admin = await invoke('is_admin');
      if (!admin) {
        await invoke('toggle_tun', { enabled: true });

        const overlay = document.createElement('div');
        overlay.className = 'elevation-overlay';
        overlay.innerHTML = `<div class="elevation-dialog"><h3>${escapeHtml(t('tun.admin_required'))}</h3><p>${escapeHtml(t('tun.admin_required_desc'))}</p></div>`;
        document.body.appendChild(overlay);

        // The restart is fired on a timer rather than awaited, so a refused UAC or a backend
        // error rejects a promise nobody is watching and the sheet above is the last thing
        // painted. Attach the catch here so the failure is visible instead of permanent: the
        // overlay comes down, the switch goes back to the state the backend is actually in, and
        // the dashboard is not left pinned on a spinner for a restart that will not happen.
        setTimeout(() => {
          invoke('restart_as_admin').catch(async (e) => {
            log(t('log.tun_elevation_failed', null, {err: e}));
            overlay.remove();
            try { await invoke('toggle_tun', { enabled: false }); } catch (_) {}
            await syncTunSwitchFromBackend();
            if (S.isRunning || S.isConnecting) updateSmartDash('connected');
          });
        }, 3000);
        done();
        return;
      }
    } catch (e) {
      // `is_admin` itself can reject. Without this the toggle falls through to the plain
      // invoke below and silently tries to enable TUN without the elevation it needs.
      log(t('log.tun_admin_check_failed', null, {err: e}));
      syncTunSwitchFromBackend();
      done();
      return;
    }
  }

  try {
    await invoke('toggle_tun', { enabled: checked });
  } catch (e) {
    // The switch was flipped optimistically at the top of this function. A rejected write
    // leaves it showing the mode the backend never entered, and nothing else in the app
    // re-reads the setting after startup, so the disagreement would survive until restart.
    log(t('log.tun_toggle_failed', null, {err: e}));
    syncTunSwitchFromBackend();
    done();
    return;
  }

  // If connected, reconnect with new mode
  if (S.isRunning && S.connectedServerLink) {
    const modeStr = checked ? 'TUN' : 'System Proxy';
    log(t('log.switching_mode', null, {mode: modeStr}));
    
    const activeItem = document.querySelector(`.server-item[data-link="${CSS.escape(S.connectedServerLink)}"]`);
    if (activeItem) {
      activeItem.classList.remove('connected', 'failed', 'timeout');
      activeItem.classList.add('processing');
    }
    updateSmartDash('processing');
    try {
      const linkToReconnect = S.connectedServerLink;
      
      S.isConnecting = true;
      S.isTunRouted = false;
      S.connectStartTime = Date.now();
      S.consecutivePingFailures = 0;
      
      try {
        await invoke('switch_tun_mode', { tunMode: checked, link: linkToReconnect });
        
        if (!S.isRunning || S.connectedServerLink !== linkToReconnect) {
            log(t('log.tun_switch_aborted'));
            S.isConnecting = false;
            done();
            return;
        }

        if (checked) {
          // In TUN mode: keep processing state on both the slot and dashboard until checkIp verifies connectivity!
          S.isConnecting = true;
          S.isTunRouted = false;
          updateSmartDash('processing');
          if (activeItem) {
            activeItem.classList.remove('connected', 'failed', 'timeout');
            activeItem.classList.add('processing');
          }
        } else {
          // Switched to proxy mode: system proxy is immediately active
          S.isConnecting = false;
          S.isTunRouted = true;
          updateSmartDash('connected');
          if (activeItem) {
            activeItem.classList.remove('processing', 'failed', 'timeout');
            activeItem.classList.add('connected');
          }
        }
        done();

        setTimeout(() => checkIp(true), 300);

        // Restart traffic tracking after seamless reconnect
        startTrafficTracking(linkToReconnect);
      } catch (e) {
        if (errorTag(e) === 'log.tun_start_failed' || errorTag(e) === 'log.tun_adapter_unstable') {
          await tunFellBackToProxy(linkToReconnect, e);
          done();
          return;
        }
        log(t('log.tun_switch_conn_failed', null, {err: e}));
        S.isConnecting = false;
        disconnect();
      } finally {
        S.isConnectToLinkActive = false;
      }
    } catch (e) {
      S.isConnecting = false;
      log(t('log.tun_switch_failed', null, {err: e}));
      if (S.consecutivePingFailures >= 4) {
        updateSmartDash('timeout');
      } else {
        updateSmartDash('connected'); // Revert to connected on failure
      }
      done();
    }
  }

  // The two paths above that fall out of the reconnect block instead of returning -- a toggle while
  // not connected, and a switch failure that is not the TUN-start fallback -- reach the end of the
  // function without passing any of the done() calls above. Re-clearing here is a no-op on the
  // paths that already cleared it, and it is the difference between a chip that recovers and one
  // that stays dead for the rest of the session.
  done();
}

export function triggerPingTestShortcut() {
  // Check if a server is selected (has white glowing plate / selectedServerLink)
  let targetLink = S.selectedServerLink;
  if (!targetLink) {
    const selectedItem = document.querySelector('.server-item.selected');
    if (selectedItem && selectedItem.dataset.link) {
      targetLink = selectedItem.dataset.link;
    }
  }

  if (targetLink) {
    // Only test the single server that was clicked/selected
    pingSingleItem(targetLink);
  } else {
    log(t('log.select_server_click'));
  }
}
