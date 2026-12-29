// settings domain module (native ES module, split from legacy app.js).
import { NET_SETTING_CONTROLS, S, invoke } from './state.js';
import { connectToLink } from './connection.js';
import { applyLivePingToggle, applyTheme } from './dash.js';
import { refreshProcessRuleWarning, refreshRoutingRules } from './routing.js';
import { refreshServerList } from './servers.js';
import { refreshStatsData, refreshSubscriptions } from './subscriptions.js';
import { copyToClipboard, log, onSupportTabOpen, showToast } from './support.js';
import { formatBytes } from './utils.js';

export async function clearData() {
  const ok = confirm(t('settings.clear_data.confirm'));
  if (!ok) return;

  try {
    await invoke('clear_data');
    await refreshServerList();
    await refreshSubscriptions();
    await refreshRoutingRules();
    await refreshStatsData();
    await loadSettingsValues();
    log(t('log.data_cleared'));
  } catch (e) {
    log(t('log.clear_failed', null, {err: e}));
  }
}

export function switchSettingsTab(tabId) {
  document.querySelectorAll('.settings-tab-btn').forEach(btn => {
    btn.classList.remove('active');
  });
  document.querySelectorAll('#page-settings .settings-pane').forEach(pane => {
    pane.classList.remove('active');
  });

  // Match on data-tab, not textContent -- the label is translated, so a text match
  // breaks the moment the language changes.
  document.querySelectorAll('.settings-tab-btn').forEach(btn => {
    if (btn.getAttribute('data-tab') === tabId) {
      btn.classList.add('active');
    }
  });
  const pane = document.getElementById('settings-' + tabId);
  if (pane) pane.classList.add('active');

  // The support tab's content is fetched on first open rather than at startup: probing
  // the cores for their versions and hitting GitHub belong on demand, not on launch.
  if (tabId === 'support') onSupportTabOpen();
}

export function initSettingsListeners() {

  const toggleBlurIp = document.getElementById('toggle-blur-ip');
  const ipAddress = document.getElementById('ip-address');
  if (toggleBlurIp && ipAddress) {
    const isBlur = localStorage.getItem('blur_ip') === 'true';
    toggleBlurIp.checked = isBlur;
    if (isBlur) ipAddress.classList.add('spoiler');
    toggleBlurIp.addEventListener('change', (e) => {
      localStorage.setItem('blur_ip', e.target.checked);
      if (e.target.checked) ipAddress.classList.add('spoiler');
      else ipAddress.classList.remove('spoiler');
    });
  }

  const autoStart = document.getElementById('toggle-auto-start');
  const startMin = document.getElementById('toggle-start-minimized');
  const autoUpdate = document.getElementById('toggle-auto-update-subs');
  const autoReconnect = document.getElementById('toggle-auto-reconnect');
  const livePing = document.getElementById('toggle-live-ping');
  const tlsFragment = document.getElementById('toggle-tls-fragment');
  const remoteDns = document.getElementById('input-remote-dns');
  const localDns = document.getElementById('input-local-dns');
  const coreSelect = document.getElementById('select-core');

  // Light theme. The whole palette is one html[data-theme] attribute -- the stylesheet
  // carries the inverted values -- so applying it is an attribute set, not a class swap.
  const lightThemeToggle = document.getElementById('toggle-light-theme');
  if (lightThemeToggle) {
    lightThemeToggle.addEventListener('change', (e) => {
      applyTheme(e.target.checked ? 'light' : 'dark');
      invoke('set_theme', { theme: e.target.checked ? 'light' : 'dark' })
        .catch((err) => console.error('Failed to save theme:', err));
    });
  }
  
  if (autoStart) autoStart.addEventListener('change', async () => {
    const enabled = autoStart.checked;
    const minRow = document.getElementById('toggle-start-minimized');
    const syncMinRow = (on) => {
      if (minRow) {
        minRow.closest('.setting-item').style.opacity = on ? '1' : '0.4';
        minRow.closest('.setting-item').style.pointerEvents = on ? 'auto' : 'none';
      }
    };
    syncMinRow(enabled);
    try {
      await invoke('set_auto_start', { enabled });
    } catch (e) {
      console.error('Failed to update auto start:', e);
      log('Auto start failed: ' + e);
      autoStart.checked = !enabled;
      syncMinRow(!enabled);
    }
  });
  if (startMin) startMin.addEventListener('change', () => {
    invoke('set_start_minimized', { enabled: startMin.checked }).catch(e => console.error(e));
  });
  if (autoUpdate) autoUpdate.addEventListener('change', () => {
    invoke('set_auto_update_subs', { enabled: autoUpdate.checked }).catch(e => console.error(e));
  });
  if (tlsFragment) tlsFragment.addEventListener('change', updateCoreSettings);
  
  const strictRoute = document.getElementById('toggle-strict-route');
  if (strictRoute) strictRoute.addEventListener('change', updateCoreSettings);

  // Custom Dropdown Logic
  const coreDropdown = document.getElementById('core-dropdown');
  const coreDropdownSelected = document.getElementById('core-dropdown-selected');
  const coreDropdownOptions = document.querySelectorAll('#core-dropdown .custom-dropdown-option');
  
  if (coreDropdown && coreDropdownSelected && coreSelect) {
    // Toggle dropdown
    coreDropdownSelected.addEventListener('click', (e) => {
      e.stopPropagation();
      coreDropdown.classList.toggle('open');
    });

    // Close when clicking outside
    document.addEventListener('click', () => {
      coreDropdown.classList.remove('open');
    });

    // Handle option click
    coreDropdownOptions.forEach(opt => {
      opt.addEventListener('click', (e) => {
        e.stopPropagation();
        const val = opt.getAttribute('data-value');

        // Copy the markup, not just text -- the option carries its own data-i18n hook,
        // so the selected label keeps translating after a language switch.
        coreDropdownSelected.innerHTML = opt.innerHTML;
        coreDropdownOptions.forEach(o => o.classList.remove('active'));
        opt.classList.add('active');
        
        // Update hidden input and trigger change
        coreSelect.value = val;
        coreDropdown.classList.remove('open');
        updateCoreSettings();
      });
    });
  }

  // Custom Dropdown Logic for Action
  const actionDropdown = document.getElementById('action-dropdown');
  const actionDropdownSelected = document.getElementById('action-dropdown-selected');
  const actionDropdownOptions = document.querySelectorAll('#action-dropdown .custom-dropdown-option');
  const actionSelect = document.getElementById('select-rule-action');

  if (actionDropdown && actionDropdownSelected && actionSelect) {
    actionDropdownSelected.addEventListener('click', (e) => {
      e.stopPropagation();
      actionDropdown.classList.toggle('open');
    });

    document.addEventListener('click', () => {
      actionDropdown.classList.remove('open');
    });

    actionDropdownOptions.forEach(opt => {
      opt.addEventListener('click', (e) => {
        e.stopPropagation();
        const val = opt.getAttribute('data-value');
        
        actionDropdownSelected.innerHTML = `<span class="dropdown-value">${opt.innerHTML}</span>`;
        actionDropdownOptions.forEach(o => o.classList.remove('active'));
        opt.classList.add('active');
        
        actionSelect.value = val;
        actionDropdown.classList.remove('open');
      });
    });
  }

  // Fallback native listener just in case
  if (coreSelect) coreSelect.addEventListener('change', updateCoreSettings);

  // Language dropdown
  const langDropdown = document.getElementById('language-dropdown');
  const langDropdownSelected = document.getElementById('language-dropdown-selected');
  const langSelect = document.getElementById('select-language');

  if (langDropdown && langDropdownSelected && langSelect) {
    langDropdownSelected.addEventListener('click', (e) => {
      e.stopPropagation();
      langDropdown.classList.toggle('open');
    });

    document.addEventListener('click', () => {
      langDropdown.classList.remove('open');
    });

    langDropdown.querySelectorAll('.custom-dropdown-option').forEach(opt => {
      opt.addEventListener('click', async (e) => {
        e.stopPropagation();
        const val = opt.getAttribute('data-value');

        langDropdownSelected.textContent = opt.textContent.trim();
        langDropdown.querySelectorAll('.custom-dropdown-option').forEach(o => o.classList.remove('active'));
        opt.classList.add('active');

        langSelect.value = val;
        langDropdown.classList.remove('open');

        await changeLanguage(val);
      });
    });
  }

  let restartDebounceTimer = null;
  let restartAttempts = 0;

  // Changing a routing preset rewrites the core config, which only takes effect on
  // the next connect. The restart has to survive a connect that is already in
  // flight: connectToLink refuses to run two at once, so handing the request to it
  // while one is running got the request dropped on the floor -- the first connect
  // would then abort against the state this function had already cleared and leave
  // the app stuck on "Connecting".
  async function restartConnectionIfActive() {
    if (restartDebounceTimer) clearTimeout(restartDebounceTimer);
    restartAttempts = 0;
    restartDebounceTimer = setTimeout(restartConnectionNow, 800);
  }

  async function restartConnectionNow() {
    if (!S.isRunning || !S.connectedServerLink) return;

    const link = S.connectedServerLink;
    if (S.isConnectToLinkActive) {
      // A connect is still settling. Loop back around instead of giving up: a
      // dropped restart is exactly what strands the connection mid-switch.
      if (restartAttempts++ >= 10) {
        restartAttempts = 0;
        return;
      }
      restartDebounceTimer = setTimeout(restartConnectionNow, 400);
      return;
    }
    restartAttempts = 0;

    console.log('Routing/Core settings changed. Reconnecting automatically...');
    S.connectedServerLink = null; // Clean state for a fresh connectToLink
    S.isRunning = false;
    S.isConnecting = false;
    refreshProcessRuleWarning();
    await connectToLink(link, false);
  }

  // Export for global access by inline onclicks
  window.restartConnectionIfActive = restartConnectionIfActive;

  function updateCoreSettings() {
    const frag = tlsFragment ? tlsFragment.checked : false;
    const strict = strictRoute ? strictRoute.checked : false;
    const core = coreSelect ? coreSelect.value : 'auto';
    invoke('update_core_settings', { fragment: frag, strictRoute: strict, coreChoice: core })
      .then(() => restartConnectionIfActive())
      .catch(e => console.error(e));
  }
  if (autoReconnect) autoReconnect.addEventListener('change', () => {
    invoke('set_auto_reconnect', { enabled: autoReconnect.checked }).catch(e => console.error(e));
  });
    if (livePing) livePing.addEventListener('change', () => {
    invoke('set_live_ping_enabled', { enabled: livePing.checked }).catch(e => console.error(e));
    applyLivePingToggle();
  });
  // Duplicate listeners removed — updateCoreSettings already handles these via lines 1716/1721
  if (remoteDns) remoteDns.addEventListener('change', () => {
    const local = localDns ? localDns.value : 'local';
    // Resolvers are baked into the config at build time, so a change made while connected
    // silently kept using the old one. Every other control in this tab restarts the
    // connection for exactly this reason; these two were the only ones that did not.
    invoke('update_dns_settings', { remote: remoteDns.value, local: local })
      .then((reloaded) => { if(!reloaded && restartConnectionIfActive) restartConnectionIfActive(); })
      .catch(e => console.error(e));
  });
  if (localDns) localDns.addEventListener('change', () => {
    const remote = remoteDns ? remoteDns.value : 'https://8.8.8.8/dns-query';
    invoke('update_dns_settings', { remote: remote, local: localDns.value })
      .then((reloaded) => { if(!reloaded && restartConnectionIfActive) restartConnectionIfActive(); })
      .catch(e => console.error(e));
  });
}

export async function loadSettingsValues() {
  try {
    const settings = await invoke('get_startup_settings');
    if (!settings) return;
    
    const setChecked = (id, val) => { const el = document.getElementById(id); if (el) el.checked = !!val; };
    setChecked('toggle-auto-start', settings.auto_start);
    setChecked('toggle-start-minimized', settings.start_minimized);
    setChecked('toggle-auto-update-subs', settings.auto_update_subs);
    setChecked('toggle-auto-reconnect', settings.auto_reconnect);
        setChecked('toggle-live-ping', settings.live_ping_enabled);
    applyLivePingToggle();
    
    // Disable start minimized if auto start is off
    const minItem = document.getElementById('toggle-start-minimized');
    if (minItem && !settings.auto_start) {
      minItem.closest('.setting-item').style.opacity = '0.4';
      minItem.closest('.setting-item').style.pointerEvents = 'none';
    }
  } catch (e) {
    console.error('Failed to load settings:', e);
  }
  
  // Load core settings (core_choice, tls_fragment, strict_route)
  try {
    const coreSettings = await invoke('get_core_settings');
    if (coreSettings) {
      const coreEl = document.getElementById('select-core');
      if (coreEl) {
        coreEl.value = coreSettings.core_choice || 'auto';
        
        // Update custom dropdown UI
        const coreDropdownSelected = document.getElementById('core-dropdown-selected');
        const options = document.querySelectorAll('#core-dropdown .custom-dropdown-option');
        options.forEach(opt => {
          if (opt.getAttribute('data-value') === coreEl.value) {
            opt.classList.add('active');
            // Copy the markup, not the text -- the option's data-i18n hook has to ride
            // along or the label stops translating after this load.
            if (coreDropdownSelected) coreDropdownSelected.innerHTML = opt.innerHTML;
          } else {
            opt.classList.remove('active');
          }
        });
      }
      
      const fragEl = document.getElementById('toggle-tls-fragment');
      if (fragEl) fragEl.checked = !!coreSettings.tls_fragment;
      const strictEl = document.getElementById('toggle-strict-route');
      if (strictEl) strictEl.checked = !!coreSettings.strict_route;
    }
  } catch (_) {}

  // Otherwise the inputs keep showing the hardcoded HTML default and silently
  // disagree with the resolver the core is actually using.
  try {
    const dns = await invoke('get_dns_settings');
    if (dns) {
      const rd = document.getElementById('input-remote-dns');
      if (rd) rd.value = dns.remote_dns || '';
      const ld = document.getElementById('input-local-dns');
      if (ld) ld.value = dns.local_dns || '';
    }
  } catch (_) {}
  loadNetworkSettings();
}

export async function loadNetworkSettings() {
  try {
    const ns = await invoke('get_network_settings');
    if (!ns) return;
    S.autoFailoverEnabled = !!ns.auto_failover;
    for (const c of NET_SETTING_CONTROLS) {
      const el = document.getElementById(c.id);
      if (!el) continue;
      if (c.kind === 'bool') el.checked = !!ns[c.key];
      else el.value = String(ns[c.key]);
    }
  } catch (e) {
    console.error('get_network_settings failed:', e);
  }
}

export function initNetworkSettingsListeners() {
  let reconnectTimer = null;
  for (const c of NET_SETTING_CONTROLS) {
    const el = document.getElementById(c.id);
    if (!el) continue;
    el.addEventListener('change', async () => {
      let val;
      if (c.kind === 'bool') val = el.checked;
      else if (c.kind === 'number') val = parseInt(el.value, 10);
      else val = el.value;
      if (c.kind === 'number') {
        const minV = el.min !== '' ? Number(el.min) : 1024;
        const maxV = el.max !== '' ? Number(el.max) : 65535;
        if (!Number.isFinite(val) || val < minV || val > maxV) {
          await loadNetworkSettings();
          return;
        }
      }
      try {
        await invoke('update_network_settings', { [c.key]: val });
        if (c.key === 'auto_failover') S.autoFailoverEnabled = !!val;
        if (c.reconnect && S.isRunning && S.connectedServerLink && !S.isConnecting && !S.isConnectToLinkActive) {
          showToast(t('settings.net.saved_reconnect'));
          log(t('settings.net.saved_reconnect'));
          clearTimeout(reconnectTimer);
          reconnectTimer = setTimeout(() => {
            if (S.isRunning && S.connectedServerLink && !S.isConnectToLinkActive) {
              connectToLink(S.connectedServerLink, false);
            }
          }, 600);
        } else {
          showToast(t('settings.net.saved'));
        }
      } catch (e) {
        log(String(e));
        showToast(String(e));
        await loadNetworkSettings();
      }
    });
  }

  const geoBtn = document.getElementById('btn-update-geo');
  if (geoBtn) geoBtn.addEventListener('click', async () => {
    if (geoBtn.disabled) return;
    geoBtn.disabled = true;
    try {
      const res = await invoke('update_geo_rules');
      const n = Array.isArray(res?.updated) ? res.updated.length : 0;
      const sizeText = formatBytes(Number(res?.bytes) || 0);
      const msg = t('geo.updated', null, { n, size: sizeText });
      showToast(msg);
      log(msg);
    } catch (e) {
      const msg = t('geo.update_failed', null, { err: e });
      showToast(msg);
      log(msg);
    } finally {
      geoBtn.disabled = false;
    }
  });

  const diagBtn = document.getElementById('btn-copy-diagnostics');
  if (diagBtn) diagBtn.addEventListener('click', async () => {
    diagBtn.disabled = true;
    try {
      const bundle = await invoke('get_diagnostic_bundle');
      await copyToClipboard(String(bundle || ''));
      showToast(t('diag.copied'));
    } catch (e) {
      log(String(e));
    } finally {
      diagBtn.disabled = false;
    }
  });
}
