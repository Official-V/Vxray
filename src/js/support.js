// support domain module (native ES module, split from legacy app.js).
import { CORE_LOG_MAX_LINES, S, btnLogs, invoke, logViewer } from './state.js';
import { errorTag, formatBytes } from './utils.js';

export function toggleLogs() {
  S.logsOpen = !S.logsOpen;
  logViewer.classList.toggle('open', S.logsOpen);
  if (btnLogs) btnLogs.classList.toggle('active', S.logsOpen);
}

export function forceShowLogs() {
  S.logsOpen = true;
  logViewer.classList.add('open');
  if (btnLogs) btnLogs.classList.add('active');
}

export function log(msg) {
  const line = document.createElement('div');
  // A message the backend tagged is already a complete, translated sentence; resolving it
  // here keeps every log() call site free of the tag protocol.
  line.textContent = errorTag(msg) && window.resolveTaggedError ? window.resolveTaggedError(msg) : msg;
  logViewer.appendChild(line);
  while (logViewer.childElementCount > 500) logViewer.removeChild(logViewer.firstElementChild);
  logViewer.scrollTop = logViewer.scrollHeight;
}

export function showToast(msg) {
  let toast = document.getElementById('copy-toast');
  if (!toast) {
    toast = document.createElement('div');
    toast.id = 'copy-toast';
    toast.className = 'copy-toast';
    document.body.appendChild(toast);
  }
  toast.textContent = msg;
  toast.classList.remove('show');
  void toast.offsetWidth; // restart the entry transition on rapid re-copies
  toast.classList.add('show');
  clearTimeout(S.copyToastTimer);
  S.copyToastTimer = setTimeout(() => toast.classList.remove('show'), 1800);
}

export async function copyToClipboard(text) {
  let ok = false;
  try {
    await invoke('copy_to_clipboard', { text });
    ok = true;
  } catch (err) {
    console.warn('Native clipboard copy failed, falling back:', err);
    try {
      await navigator.clipboard.writeText(text);
      ok = true;
    } catch (_) {
      // Fallback
      const ta = document.createElement('textarea');
      ta.value = text;
      document.body.appendChild(ta);
      ta.select();
      ok = document.execCommand('copy');
      document.body.removeChild(ta);
    }
  }
  if (ok) showToast(t('common.copied'));
}

export async function checkForUpdates(manual) {
  if (S.updateChecking) {
    if (manual) S.updatePendingManual = true;
    return;
  }
  S.updateChecking = true;
  S.updateCheckError = null;

  const btn = document.getElementById('btn-check-updates');
  const label = document.getElementById('support-check-label');
  // Only a check the user asked for owns the button. The startup probe used to disable it and
  // relabel it for up to thirty seconds, so on a network that will not answer the control sat
  // there greyed out and unresponsive, reading as "stuck on checking".
  if (manual) {
    if (btn) { btn.disabled = true; btn.classList.add('spinning'); }
    if (label) { label.textContent = t('support.checking'); label.dir = 'auto'; }
  }
  if (manual) renderUpdateCard();

  try {
    S.lastUpdateInfo = await invoke('check_for_updates');
  } catch (e) {
    if (manual) {
      S.updateCheckError = (e && e.message) ? e.message : String(e);
      S.lastUpdateInfo = null;
    } else {
      console.error('silent update check failed:', e);
    }
  } finally {
    S.updateChecking = false;
    if (btn) { btn.disabled = false; btn.classList.remove('spinning'); }
    if (label) { label.textContent = t('support.check_button'); label.dir = 'auto'; }

    const available = !!(S.lastUpdateInfo && S.lastUpdateInfo.update_available);
    setUpdateBadges(available);
    // Repaint regardless of who asked. Gating this on `manual || available` left the card
    // pulsing forever after a silent check came back empty: opening the tab had already painted
    // the checking state, and nothing in that branch ever replaced it.
    renderUpdateCard();

    if (S.updatePendingManual) {
      S.updatePendingManual = false;
      checkForUpdates(true);
    }
  }
}

export function setUpdateBadges(visible) {
  const nav = document.getElementById('nav-update-badge');
  const tab = document.getElementById('support-tab-update-badge');
  if (nav) nav.style.display = visible ? '' : 'none';
  if (tab) tab.style.display = visible ? '' : 'none';
}

export async function renderSupportVersion() {
  if (!S.appVersion) {
    try { S.appVersion = await invoke('get_app_version'); } catch (e) { return; }
  }
  const el = document.getElementById('support-current-version');
  if (el) {
    el.textContent = t('support.hero.version_badge', null, { version: S.appVersion });
    el.dir = 'auto';
  }
}

export function renderUpdateCard() {
  const card = document.getElementById('support-update-card');
  if (!card) return;

  const leaf = (text, extra) => {
    const s = document.createElement('span');
    s.textContent = text;
    s.dir = 'auto';
    if (extra) for (const k in extra) s.classList.add(extra[k]);
    return s;
  };

  const reset = (cls) => {
    card.className = 'support-card ' + cls;
    card.innerHTML = '';
    return card;
  };

  if (S.updateChecking) {
    reset('checking');
    const head = document.createElement('div');
    head.className = 'support-card-head';
    head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
    head.appendChild(leaf(t('support.checking'), ['support-card-title']));
    card.appendChild(head);
    return;
  }

  if (S.updateCheckError) {
    reset('failed');
    const head = document.createElement('div');
    head.className = 'support-card-head';
    head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
    head.appendChild(leaf(t('support.check_failed'), ['support-card-title']));
    card.appendChild(head);
    card.appendChild(leaf(S.updateCheckError, ['support-card-desc']));
    return;
  }

  if (!S.lastUpdateInfo) { reset('empty'); return; }

  if (!S.lastUpdateInfo.update_available) {
    reset('up-to-date');
    const head = document.createElement('div');
    head.className = 'support-card-head';
    head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
    head.appendChild(leaf(t('support.up_to_date'), ['support-card-title']));
    card.appendChild(head);
    card.appendChild(leaf(t('support.up_to_date_desc'), ['support-card-desc']));

    // The button is only offered here, when the installed version is the latest one, because
    // the notes for a pending release are already shown in the card above.
    //
    // `lastUpdateInfo` describes the *latest* GitHub release, which is not necessarily this
    // build: between a build and its release the installed version runs ahead of what has
    // been published, and reusing those notes would answer "what's new in 2.1" with 2.0's
    // changelog. The notes are fetched for the version the card actually names, on demand --
    // the anonymous API is rate-limited hard enough that fetching them on every tab open
    // would be the difference between a button that works and one that rate-limits.
    const myVersion = (S.lastUpdateInfo.current_version || '').trim();
    if (myVersion) {
      const actions = document.createElement('div');
      actions.className = 'support-card-actions';
      const btn = document.createElement('button');
      btn.className = 'support-gh-btn';
      btn.type = 'button';
      btn.textContent = t('support.patch_notes');
      btn.dir = 'auto';
      // Toggle rather than navigate: the notes belong with the rest of the card, and a panel here
      // reuses the exact styling the available-update branch already paints its notes with.
      btn.addEventListener('click', async () => {
        const existing = card.querySelector('.support-notes');
        if (existing) {
          existing.remove();
          return;
        }
        const box = document.createElement('div');
        box.className = 'support-notes';
        box.dir = 'auto';
        card.appendChild(box);
        try {
          // A version that has not been published yet has no notes on GitHub; the backend
          // reports that as an empty string rather than an error, and an empty body is the
          // same as no button at all.
          const notes = (await invoke('get_release_notes', { version: myVersion }) || '').trim();
          // Remote content: assigned, never parsed as markup.
          box.textContent = notes || t('support.no_patch_notes');
        } catch (err) {
          box.textContent = t('support.no_patch_notes');
        }
      });
      actions.appendChild(btn);
      card.appendChild(actions);
    }
    return;
  }

  reset('available');
  const tag = S.lastUpdateInfo.latest_version.replace(/^v+/i, '');

  const head = document.createElement('div');
  head.className = 'support-card-head';
  head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
  head.appendChild(leaf(t('support.update_available_title', null, { version: tag }), ['support-card-title']));
  card.appendChild(head);
  card.appendChild(leaf(t('support.update_available_desc'), ['support-card-desc']));

  const notes = (S.lastUpdateInfo.release_notes || '').trim();
  if (notes) {
    card.appendChild(leaf(t('support.release_notes'), ['support-notes-title']));
    const box = document.createElement('div');
    box.className = 'support-notes';
    box.dir = 'auto';
    box.textContent = notes;
    card.appendChild(box);
  }

  const actions = document.createElement('div');
  actions.className = 'support-card-actions';

  if (S.lastUpdateInfo.download_url) {
    const dl = document.createElement('button');
    dl.className = 'support-download-btn';
    dl.textContent = S.updateDownloading ? t('support.downloading') : t('support.download_install');
    dl.dir = 'auto';
    dl.disabled = S.updateDownloading;
    dl.addEventListener('click', () => startUpdateDownload());
    actions.appendChild(dl);
  } else {
    card.appendChild(leaf(t('support.no_installer'), ['support-card-desc']));
  }

  const gh = document.createElement('button');
  gh.className = 'support-gh-btn';
  gh.textContent = t('support.view_release');
  gh.dir = 'auto';
  gh.addEventListener('click', () => openSupportUrl(S.lastUpdateInfo.release_url));
  actions.appendChild(gh);
  card.appendChild(actions);
}

export async function startUpdateDownload() {
  if (S.updateDownloading || !S.lastUpdateInfo || !S.lastUpdateInfo.download_url) return;
  S.updateDownloading = true;
  renderUpdateCard();

  const wrap = document.getElementById('support-progress-wrap');
  const fill = document.getElementById('support-progress-fill');
  const pct = document.getElementById('support-progress-percent');
  const size = document.getElementById('support-progress-size');
  const label = document.getElementById('support-progress-label');
  const installRow = document.getElementById('support-install-row');

  if (fill) fill.style.width = '0%';
  if (pct) pct.textContent = '0%';
  if (size) size.textContent = '';
  if (label) { label.textContent = t('support.downloading'); label.dir = 'auto'; label.classList.remove('error'); }
  if (installRow) installRow.classList.remove('visible');
  if (wrap) wrap.classList.add('visible');

  // Percent events come from the backend as it streams; only the newest subscription is
  // wanted, so the previous listener is dropped before attaching a new one.
  try {
    if (S.updateProgressUnlisten) { S.updateProgressUnlisten(); S.updateProgressUnlisten = null; }
    S.updateProgressUnlisten = await window.__TAURI__.event.listen('update-download-progress', (e) => {
      const p = (e && e.payload) || {};
      const pc = Math.max(0, Math.min(100, Math.round(p.percent || 0)));
      if (fill) fill.style.width = pc + '%';
      if (pct) pct.textContent = pc + '%';
      if (size) {
        size.textContent = p.total > 0
          ? formatBytes(p.downloaded) + ' / ' + formatBytes(p.total)
          : formatBytes(p.downloaded);
      }
    });
  } catch (e) {
    console.error('could not subscribe to download progress:', e);
  }

  try {
    S.downloadedInstallerPath = await invoke('download_update', { url: S.lastUpdateInfo.download_url });
    if (wrap) wrap.classList.remove('visible');
    if (installRow) installRow.classList.add('visible');
    const ready = document.getElementById('support-ready-text');
    if (ready) { ready.classList.remove('error'); ready.dir = 'auto'; }
  } catch (e) {
    // A failed download is not a failed check: keep the card in its "available" state so
    // the button is live for a retry, and put the reason where the bar was.
    console.error('update download failed:', e);
    if (label) {
      label.textContent = (e && e.message) ? e.message : String(e);
      label.classList.add('error');
    }
  } finally {
    if (S.updateProgressUnlisten) { S.updateProgressUnlisten(); S.updateProgressUnlisten = null; }
    S.updateDownloading = false;
    renderUpdateCard();
  }
}

export async function installDownloadedUpdate() {
  if (!S.downloadedInstallerPath) return;
  const btn = document.getElementById('btn-restart-install');
  if (btn) { btn.disabled = true; }
  try {
    await invoke('install_update', { path: S.downloadedInstallerPath });
  } catch (e) {
    // Success never returns: the process hands over to the installer and quits. Reaching
    // here means the handover itself was refused, so put the reason where the prompt was
    // and leave the button live for another attempt.
    console.error('install handover failed:', e);
    if (btn) { btn.disabled = false; }
    const ready = document.getElementById('support-ready-text');
    if (ready) {
      ready.textContent = (e && e.message) ? e.message : String(e);
      ready.classList.add('error');
    }
  }
}

export function openSupportUrl(url) {
  invoke('open_external_url', { url }).catch(e => console.error('could not open url:', e));
}

export function onSupportTabOpen() {
  renderSupportVersion();
  renderUpdateCard();
  if (!S.systemInfoLoaded) loadSystemInfo();
}

export async function loadSystemInfo() {
  ['sysinfo-app', 'sysinfo-os', 'sysinfo-core'].forEach(id => {
    const el = document.getElementById(id);
    if (el) el.textContent = '…';
  });
  try {
    S.lastSystemInfo = await invoke('get_system_info');
    S.systemInfoLoaded = true;
    renderSystemInfo();
  } catch (e) {
    console.error('could not read system info:', e);
    ['sysinfo-app', 'sysinfo-os', 'sysinfo-core'].forEach(id => {
      const el = document.getElementById(id);
      if (el) el.textContent = t('support.sysinfo.unknown');
    });
  }
}

export function renderSystemInfo() {
  if (!S.lastSystemInfo) return;
  const set = (id, text) => {
    const el = document.getElementById(id);
    if (el) { el.textContent = text; el.dir = 'auto'; }
  };
  set('sysinfo-app', S.lastSystemInfo.app_version || t('support.sysinfo.unknown'));
  set('sysinfo-os', S.lastSystemInfo.os_name + ' (' + S.lastSystemInfo.os_arch + ')');
  const sb = S.lastSystemInfo.singbox_version || t('support.sysinfo.unknown');
  const xr = S.lastSystemInfo.xray_version || t('support.sysinfo.unknown');
  set('sysinfo-core', 'Sing-Box ' + sb + ' • Xray ' + xr);
}

export function copySystemInfo() {
  if (!S.lastSystemInfo) return;
  const unknown = t('support.sysinfo.unknown');
  const text = [
    'Vxray — system info',
    'App version: ' + (S.lastSystemInfo.app_version || unknown),
    'OS: ' + S.lastSystemInfo.os_name + ' (' + S.lastSystemInfo.os_arch + ')',
    'Selected core: ' + (S.lastSystemInfo.core_type || 'auto'),
    'Sing-Box: ' + (S.lastSystemInfo.singbox_version || unknown),
    'Xray: ' + (S.lastSystemInfo.xray_version || unknown)
  ].join('\n');
  invoke('copy_to_clipboard', { text }).then(() => {
    const btn = document.getElementById('btn-copy-sysinfo');
    if (btn) {
      btn.textContent = t('support.sysinfo.copied');
      btn.dir = 'auto';
      setTimeout(() => { btn.textContent = t('support.sysinfo.copy'); }, 1600);
    }
  }).catch(e => console.error('clipboard write failed:', e));
}

export function appendCoreLogLines(lines) {
  const viewer = document.getElementById('core-logs-viewer');
  if (!viewer || !Array.isArray(lines) || lines.length === 0) return;
  const stickToBottom = viewer.scrollHeight - viewer.scrollTop - viewer.clientHeight < 40;
  const frag = document.createDocumentFragment();
  for (const raw of lines) {
    const line = document.createElement('div');
    line.textContent = String(raw == null ? '' : raw);
    frag.appendChild(line);
  }
  viewer.appendChild(frag);
  while (viewer.childElementCount > CORE_LOG_MAX_LINES) viewer.removeChild(viewer.firstElementChild);
  if (stickToBottom) viewer.scrollTop = viewer.scrollHeight;
}

export async function initCoreLogsViewer() {
  const viewer = document.getElementById('core-logs-viewer');
  if (!viewer) return;
  try {
    const initial = await invoke('get_recent_logs');
    viewer.replaceChildren();
    appendCoreLogLines(initial || []);
  } catch (e) {
    console.error('get_recent_logs failed:', e);
  }
  try {
    await window.__TAURI__.event.listen('core-log', (ev) => {
      const lines = ev && ev.payload ? ev.payload.lines : null;
      appendCoreLogLines(lines || []);
    });
  } catch (e) {
    console.error('core-log subscription failed:', e);
  }
}
