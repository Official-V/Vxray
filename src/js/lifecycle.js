// lifecycle domain module (native ES module, split from legacy app.js).
import { S, invoke, rowStartMinimized, toggleAutoReconnect, toggleAutoStart, toggleStartMinimized, tunToggle } from './state.js';
import { connectToLink, disconnect, handleConnectToFastest, startTrafficTracking, toggleConnection, updateConnectBtnText } from './connection.js';
import { applyTheme, checkCoreHealth, checkIp, handleTunToggle, runLivePing, switchTab, syncTunSwitchFromBackend, toggleSidebar, toggleTunUI, updateSmartDash, updateTunUIState } from './dash.js';
import { closeHelp, showHelp, switchHelpLang } from './help.js';
import { browseExecutable, handleAddProcessRule, handleAddRoutingRule, refreshProcessRuleWarning, switchRoutingSubTab, switchRoutingTab } from './routing.js';
import { closeEditServerModal, handleSmartAdd, refreshServerList, saveServerEdits } from './servers.js';
import { clearData, initNetworkSettingsListeners, loadNetworkSettings, switchSettingsTab } from './settings.js';
import { startSpeedTest } from './speedtest.js';
import { clearImportText, closeEditSubModal, closeImportModal, closeStatsModal, copyCurrentEditUrl, executeBatchImport, openImportModal, pasteFromClipboard, saveSubscriptionEdits, selectIntervalChip, updateAllSubscriptions, updateImportPreview } from './subscriptions.js';
import { checkForUpdates, copySystemInfo, initCoreLogsViewer, installDownloadedUpdate, log, openSupportUrl, renderSupportVersion, toggleLogs } from './support.js';

export async function initApp() {
  checkIp(false);

  // Titlebar controls
  const minBtn = document.getElementById('titlebar-minimize');
  if (minBtn) minBtn.addEventListener('click', () => invoke('minimize_window'));

  const maxBtn = document.getElementById('titlebar-maximize');
  if (maxBtn) maxBtn.addEventListener('click', () => invoke('maximize_window'));

  const closeBtn = document.getElementById('titlebar-close');
  if (closeBtn) {
    closeBtn.addEventListener('mouseenter', () => closeBtn.classList.add('is-hovered'));
    closeBtn.addEventListener('mouseleave', () => closeBtn.classList.remove('is-hovered'));
    closeBtn.addEventListener('click', () => {
        closeBtn.classList.remove('is-hovered');
        invoke('close_window');
    });
  }

  // Restore drawer state from memory
  const savedDrawerState = localStorage.getItem('drawerOpen');
  if (savedDrawerState === 'true') {
    const drawer = document.getElementById('lcd-network');
    if (drawer) drawer.classList.add('open');
  }

  // Hover tracking for dock capsule shadow
  const dock = document.getElementById('lcd-network');
  if (dock) {
    dock.addEventListener('mousemove', (e) => {
      const rect = dock.getBoundingClientRect();
      dock.style.setProperty('--mouse-x', `${(e.clientX - rect.left).toFixed(1)}px`);
      dock.style.setProperty('--mouse-y', `${(e.clientY - rect.top).toFixed(1)}px`);
    });
  }

  // Hover tracking for connect button & tabs (dynamic island specular hover)
  const connectBtn = document.getElementById('btn-connect');
  if (connectBtn) {
    connectBtn.addEventListener('mousemove', (e) => {
      const rect = connectBtn.getBoundingClientRect();
      connectBtn.style.setProperty('--mouse-x', `${(e.clientX - rect.left).toFixed(1)}px`);
      connectBtn.style.setProperty('--mouse-y', `${(e.clientY - rect.top).toFixed(1)}px`);
    });
  }

  document.querySelectorAll('.tab-btn').forEach((tab) => {
    tab.addEventListener('mousemove', (e) => {
      const rect = tab.getBoundingClientRect();
      tab.style.setProperty('--mouse-x', `${(e.clientX - rect.left).toFixed(1)}px`);
      tab.style.setProperty('--mouse-y', `${(e.clientY - rect.top).toFixed(1)}px`);
    });
  });

  // Load TUN state
  try {
    const tunEnabled = await invoke('get_tun_enabled');
    if (tunToggle) { tunToggle.checked = tunEnabled; updateTunUIState(); }
      updateSmartDash('offline');
  } catch (_) {}
  // Restore interface language before the dynamic lists render, so the first paint
  // is already translated instead of flashing English and swapping.
  try {
    const lang = await invoke('get_language');
    applyLanguage(lang);
    const langSelectEl = document.getElementById('select-language');
    if (langSelectEl && lang) {
      langSelectEl.value = lang;
      const sel = document.getElementById('language-dropdown-selected');
      const dd = document.getElementById('language-dropdown');
      if (dd && sel) {
        dd.querySelectorAll('.custom-dropdown-option').forEach(o => {
          const on = o.getAttribute('data-value') === lang;
          o.classList.toggle('active', on);
          if (on) sel.textContent = o.textContent.trim();
        });
      }
    }
  } catch (_) {}

  // Load Startup Settings
  let startupSettings = null;
  try {
    startupSettings = await invoke('get_startup_settings');
    if (startupSettings) {
      if (toggleAutoReconnect) toggleAutoReconnect.checked = startupSettings.auto_reconnect;
      if (toggleAutoStart) toggleAutoStart.checked = startupSettings.auto_start;
      if (toggleStartMinimized) toggleStartMinimized.checked = startupSettings.start_minimized;
      if (startupSettings.auto_start && rowStartMinimized) {
        rowStartMinimized.classList.add('enabled');
      }
      applyTheme(startupSettings.theme);
    }
  } catch (_) {}

  // The switch ships checked in index.html, so without this the TUN preference is whatever the
  // markup happened to say rather than what the user last chose. The auto-reconnect below reads
  // this checkbox for its mode, so a stale ON made a user who had switched TUN off reconnect
  // through a tunnel -- and on a non-elevated launch that also triggered the elevation restart
  // they had already declined.
  await syncTunSwitchFromBackend();

  // Auto Reconnect Logic
  try {
    const info = await invoke('get_auto_reconnect_info');
    if (info.auto_reconnect && info.link && info.link !== "") {
      setTimeout(() => {
        S.selectedServerLink = info.link;
        connectToLink(info.link, false);
      }, 500);
    }
  } catch (_) {}

  // Toggles handlers
  if (tunToggle) tunToggle.addEventListener('change', handleTunToggle);

  // The three General toggles are wired once, in initSettingsListeners, which also handles the
  // dimming of Start Minimized. Attaching them here as well meant every flip invoked the
  // backend twice, and these copies awaited an invoke with no catch -- a rejection became an
  // unhandled promise rejection and the checkbox stayed flipped with no message. The branch
  // below that toggled `.enabled` on #row-start-minimized was dead too: that id is not in
  // index.html, so only the opacity/pointerEvents treatment in the other listener ever applied.

  // Load servers
  setTimeout(refreshServerList, 50);
  setTimeout(() => checkIp(false), 300);
  setTimeout(runLivePing, 600);
  if (!startupSettings || startupSettings.auto_update_subs !== false) {
    setTimeout(updateAllSubscriptions, 2000);
  }

  // Start timers
  S.livePingInterval = setInterval(runLivePing, 4000);
  S.crashCheckInterval = setInterval(checkCoreHealth, 2000);

  // The backend reaps a core that died on its own and clears the system proxy it was
  // carrying. It announces that here. checkCoreHealth owns the reconnect attempt and the
  // back-off counters around it, and its guard is `if (!isRunning ...) return` -- so this
  // listener must not touch isRunning, or the next poll would find the flag already cleared
  // and never reconnect at all. It paints nothing either, for the same reason: a spinner set
  // here would spin forever on the one path where that poll bails out early. Logging is safe.
  window.__TAURI__.event.listen('core-died', () => {
    log(t('log.core_died'));
  }).catch(e => console.error('could not subscribe to core-died:', e));

  // Global drag handling to absolutely prevent the "not allowed" cross cursor anywhere in the window
  document.addEventListener('dragenter', (e) => {
    if (S.isDraggingGroup || S.isDraggingServer) {
      e.preventDefault();
    }
  });
  
  document.addEventListener('dragover', (e) => {
    if (S.isDraggingGroup || S.isDraggingServer) {
      e.preventDefault();
      e.dataTransfer.dropEffect = 'move';
    }
  });

  document.addEventListener('drop', (e) => {
    if (S.isDraggingGroup || S.isDraggingServer) {
      e.preventDefault();
    }
  });

  // Version badge next to the logo. Read straight from the binary -- it is the one
  // number the updater compares against, so it must not drift from the package metadata.
  renderSupportVersion();

  // Silent release check. A user behind a restricted route sees nothing of a failure
  // here: only a found update lights the badges, and the card is left untouched until
  // the user actually opens the tab and asks.
  setTimeout(() => { checkForUpdates(false); }, 3000);
}

export function initSessionAndNetworkEvents() {
  window.__TAURI__.event.listen('session-changed', (ev) => {
    const p = ev && ev.payload ? ev.payload : {};
    if (S.isConnectToLinkActive) return;
    if (p.connected && p.link) {
      if (S.connectedServerLink === p.link && S.isRunning && !S.isConnecting) return;
      S.connectedServerLink = p.link;
      S.selectedServerLink = p.link;
      S.isRunning = true;
      S.isConnecting = false;
      S.isTunRouted = !!p.tun_mode;
      if (tunToggle) tunToggle.checked = !!p.tun_mode;
      const item = document.querySelector(`.server-item[data-link="${CSS.escape(p.link)}"]`);
      if (item) {
        item.classList.remove('processing', 'failed', 'timeout');
        item.classList.add('connected');
      }
      updateSmartDash('connected');
      updateConnectBtnText();
      startTrafficTracking(p.link);
      refreshProcessRuleWarning();
      setTimeout(() => checkIp(true), 300);
    } else if (!p.connected && S.isRunning && !S.isConnecting) {
      disconnect().catch(() => {});
    }
  }).catch(e => console.error('session-changed subscription failed:', e));

  window.__TAURI__.event.listen('network-changed', () => {
    clearTimeout(S.networkChangedTimer);
    S.networkChangedTimer = setTimeout(() => {
      if (!S.isRunning || S.isConnecting || S.isConnectToLinkActive) return;
      log(t('log.network_changed'));
      checkIp(true).catch(() => {});
      syncTunSwitchFromBackend().catch(() => {});
    }, 1500);
  }).catch(e => console.error('network-changed subscription failed:', e));
}

export const STATIC_ACTIONS = {
  "browseExecutable('bypass')": (el, event) => { browseExecutable('bypass'); },
  "browseExecutable('proxy')": (el, event) => { browseExecutable('proxy'); },
  "checkForUpdates(true)": (el, event) => { checkForUpdates(true); },
  "clearData()": (el, event) => { clearData(); },
  "clearImportText()": (el, event) => { clearImportText(); },
  "closeEditServerModal()": (el, event) => { closeEditServerModal(); },
  "closeEditSubModal()": (el, event) => { closeEditSubModal(); },
  "closeHelp()": (el, event) => { closeHelp(); },
  "closeImportModal()": (el, event) => { closeImportModal(); },
  "closeStatsModal()": (el, event) => { closeStatsModal(); },
  "copyCurrentEditUrl()": (el, event) => { copyCurrentEditUrl(); },
  "copySystemInfo()": (el, event) => { copySystemInfo(); },
  "event.stopPropagation(); toggleTunUI()": (el, event) => { event.stopPropagation(); toggleTunUI(); },
  "executeBatchImport()": (el, event) => { executeBatchImport(); },
  "handleAddProcessRule('bypass')": (el, event) => { handleAddProcessRule('bypass'); },
  "handleAddProcessRule('proxy')": (el, event) => { handleAddProcessRule('proxy'); },
  "handleAddRoutingRule('bypass')": (el, event) => { handleAddRoutingRule('bypass'); },
  "handleAddRoutingRule('proxy')": (el, event) => { handleAddRoutingRule('proxy'); },
  "handleSmartAdd()": (el, event) => { handleSmartAdd(); },
  "installDownloadedUpdate()": (el, event) => { installDownloadedUpdate(); },
  "openImportModal()": (el, event) => { openImportModal(); },
  "openSupportUrl('https://github.com/Official-V/Vxray')": (el, event) => { openSupportUrl('https://github.com/Official-V/Vxray'); },
  "openSupportUrl('https://github.com/Official-V/Vxray/issues')": (el, event) => { openSupportUrl('https://github.com/Official-V/Vxray/issues'); },
  "openSupportUrl('https://t.me/ProjectVxray')": (el, event) => { openSupportUrl('https://t.me/ProjectVxray'); },
  "pasteFromClipboard()": (el, event) => { pasteFromClipboard(); },
  "saveServerEdits()": (el, event) => { saveServerEdits(); },
  "saveSubscriptionEdits()": (el, event) => { saveSubscriptionEdits(); },
  "selectIntervalChip(1)": (el, event) => { selectIntervalChip(1); },
  "selectIntervalChip(12)": (el, event) => { selectIntervalChip(12); },
  "selectIntervalChip(24)": (el, event) => { selectIntervalChip(24); },
  "selectIntervalChip(4)": (el, event) => { selectIntervalChip(4); },
  "selectIntervalChip(48)": (el, event) => { selectIntervalChip(48); },
  "showHelp('block_ads')": (el, event) => { showHelp('block_ads'); },
  "showHelp('bypass_iran')": (el, event) => { showHelp('bypass_iran'); },
  "showHelp('bypass_lan')": (el, event) => { showHelp('bypass_lan'); },
  "showHelp('core_selection')": (el, event) => { showHelp('core_selection'); },
  "showHelp('local_dns')": (el, event) => { showHelp('local_dns'); },
  "showHelp('quick_connect')": (el, event) => { showHelp('quick_connect'); },
  "showHelp('remote_dns')": (el, event) => { showHelp('remote_dns'); },
  "showHelp('routing')": (el, event) => { showHelp('routing'); },
  "showHelp('strict_route')": (el, event) => { showHelp('strict_route'); },
  "showHelp('subscriptions')": (el, event) => { showHelp('subscriptions'); },
  "showHelp('tls_fragment')": (el, event) => { showHelp('tls_fragment'); },
  "startSpeedTest()": (el, event) => { startSpeedTest(); },
  "switchHelpLang('en')": (el, event) => { switchHelpLang('en'); },
  "switchHelpLang('fa')": (el, event) => { switchHelpLang('fa'); },
  "switchHelpLang('ru')": (el, event) => { switchHelpLang('ru'); },
  "switchHelpLang('tr')": (el, event) => { switchHelpLang('tr'); },
  "switchHelpLang('zh')": (el, event) => { switchHelpLang('zh'); },
  "switchRoutingSubTab('bypass','apps')": (el, event) => { switchRoutingSubTab('bypass','apps'); },
  "switchRoutingSubTab('bypass','domains')": (el, event) => { switchRoutingSubTab('bypass','domains'); },
  "switchRoutingSubTab('proxy','apps')": (el, event) => { switchRoutingSubTab('proxy','apps'); },
  "switchRoutingSubTab('proxy','domains')": (el, event) => { switchRoutingSubTab('proxy','domains'); },
  "switchRoutingTab('bypass')": (el, event) => { switchRoutingTab('bypass'); },
  "switchRoutingTab('proxy')": (el, event) => { switchRoutingTab('proxy'); },
  "switchSettingsTab('advanced')": (el, event) => { switchSettingsTab('advanced'); },
  "switchSettingsTab('appearance')": (el, event) => { switchSettingsTab('appearance'); },
  "switchSettingsTab('general')": (el, event) => { switchSettingsTab('general'); },
  "switchSettingsTab('support')": (el, event) => { switchSettingsTab('support'); },
  "switchTab(0)": (el, event) => { switchTab(0); },
  "switchTab(1)": (el, event) => { switchTab(1); },
  "switchTab(2)": (el, event) => { switchTab(2); },
  "switchTab(3)": (el, event) => { switchTab(3); },
  "switchTab(4)": (el, event) => { switchTab(4); },
  "toggleConnection()": (el, event) => { toggleConnection(); },
  "toggleLogs()": (el, event) => { toggleLogs(); },
  "toggleSidebar()": (el, event) => { toggleSidebar(); },
  "updateAllSubscriptions(true)": (el, event) => { updateAllSubscriptions(true); },
};

export function initStaticActions() {
  document.addEventListener('click', (ev) => {
    const target = ev.target instanceof Element ? ev.target.closest('[data-action]') : null;
    if (!target) return;
    const fn = STATIC_ACTIONS[target.getAttribute('data-action')];
    if (fn) fn(target, ev);
  });

  const importTextarea = document.getElementById('txt-import-content');
  if (importTextarea) importTextarea.addEventListener('input', () => updateImportPreview());

  const fastestBtn = document.getElementById('btn-connect-fastest');
  if (fastestBtn) fastestBtn.addEventListener('click', handleConnectToFastest);

  initNetworkSettingsListeners();
  initCoreLogsViewer();
  initSessionAndNetworkEvents();
  loadNetworkSettings();
}
