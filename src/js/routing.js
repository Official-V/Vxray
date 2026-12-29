// routing domain module (native ES module, split from legacy app.js).
import { PROCESS_RULE_REASONS, S, invoke, recommendedLoaded, routingSubTab, tunToggle } from './state.js';
import { connectToLink } from './connection.js';
import { updateSmartDash } from './dash.js';
import { cleanRoutingPattern, escapeHtml } from './utils.js';

export function handleAddRoutingRule(action) {
    const inputId = action === 'proxy' ? 'txt-proxy-pattern' : 'txt-bypass-pattern';
    const rawPattern = document.getElementById(inputId).value;
    if (!rawPattern.trim()) return;
    // An executable pasted into the domain box is a process rule. The backend reclassifies it
    // too, but going through cleanRoutingPattern first would destroy the path, and the row
    // would render in the domain list instead of the application list. Hand the path to the
    // exe box and let the normal handler run -- it owns the optimistic row and the in-flight
    // guard, which this path needs for the same reasons the picker does.
    if (/\.exe$/i.test(rawPattern.trim())) {
      const exeInput = document.getElementById('txt-' + action + '-exe');
      if (exeInput) exeInput.value = rawPattern.trim();
      document.getElementById(inputId).value = '';
      handleAddProcessRule(action);
      return;
    }
    const pattern = cleanRoutingPattern(rawPattern);
    if (!pattern) return;
    const rule = {
      id: 'rule_' + Date.now() + '_' + Math.random().toString(36).substr(2, 5),
      pattern: pattern,
      action: action,
      enabled: true,
    };
    invoke('add_routing_rule', { rule: rule }).then((reloaded) => {
        document.getElementById(inputId).value = '';
        refreshRoutingRules();
        if(!reloaded && window.restartConnectionIfActive) window.restartConnectionIfActive();
    }).catch(e => console.error(e));
}

export function switchRoutingTab(tabId) {
  document.querySelectorAll('.routing-tab-btn').forEach(btn => btn.classList.remove('active'));
  document.querySelectorAll('.routing-pane').forEach(pane => pane.classList.remove('active'));
  document.querySelectorAll('.routing-tab-btn').forEach(btn => {
    if (btn.getAttribute('data-rtab') === tabId) btn.classList.add('active');
  });
  const pane = document.getElementById('routing-pane-' + tabId);
  if (pane) pane.classList.add('active');
  // A sub-pane only displays while it holds `active`, and switching sub-tabs takes that class
  // off the half being left. Without restoring the mode's remembered half here, the pane would
  // come up empty -- the app list a user had just filled in would look like it had vanished,
  // and would only come back after clicking the sub-tab they were already on.
  switchRoutingSubTab(tabId, routingSubTab[tabId] || 'domains');
  // Each mode describes itself; the paragraph above the tabs follows the selection.
  const desc = document.getElementById('routing-mode-desc');
  if (desc) {
    const key = tabId === 'proxy' ? 'routing.mode.proxy_only.desc' : 'routing.mode.bypass.desc';
    desc.dataset.i18n = key;
    desc.textContent = t(key);
    desc.dir = 'auto';
  }
}

export function switchRoutingSubTab(mode, subTab) {
  routingSubTab[mode] = subTab;
  document.querySelectorAll('.routing-subtab-btn[data-rsubfor="' + mode + '"]')
    .forEach(btn => btn.classList.toggle('active', btn.getAttribute('data-rsub') === subTab));
  // Only this mode's two halves are touched. Clearing every sub-pane on the page -- which a
  // bare querySelectorAll('.routing-subpane') does -- also strips the other mode's open half,
  // and nothing ever gave it back, so visiting Applications under one mode blanked the other
  // mode's pane until you re-clicked its sub-tab.
  ['domains', 'apps'].forEach(s => {
    const sub = document.getElementById('routing-sub-' + mode + '-' + s);
    if (sub) sub.classList.toggle('active', s === subTab);
  });
  if (subTab === 'apps') loadRecommendedApps(mode);
}

export function scanRecommendedApps(force = false) {
  if (S.recommendedScan && !force) return S.recommendedScan;
  const loadCache = S.recommendedCache && !force
    ? Promise.resolve()
    : invoke('cached_installed_apps')
        .catch(e => {
          console.error('Failed to read the cached app list:', e);
          return null;
        })
        .then(cached => {
          if (cached && cached.length) {
            S.recommendedCache = cached;
            repaintRecommended();
          }
        });

  S.recommendedScan = loadCache
    .then(() => invoke('detect_installed_apps', { force }).catch(e => {
      console.error('Failed to detect installed apps:', e);
      return S.recommendedCache || [];
    }))
    .then(apps => {
      S.recommendedFreshChecked = true;
      S.recommendedCache = apps;
      repaintRecommended();
      return apps;
    });
  return S.recommendedScan;
}

export function repaintRecommended() {
  ['bypass', 'proxy'].forEach(mode => {
    if (!recommendedLoaded[mode]) return;
    const host = document.getElementById(mode + '-recommended');
    if (!host) return;
    if (S.recommendedCache) renderRecommendedInto(host, mode, S.recommendedCache);
    else renderRecommendedPlaceholder(host);
  });
}

export function renderRecommendedPlaceholder(host) {
  host.innerHTML = '';
  const ph = document.createElement('span');
  ph.className = 'routing-recommended-label routing-scanning';
  ph.textContent = t('routing.apps.scanning');
  ph.dir = 'auto';
  host.appendChild(ph);
}

export async function loadRecommendedApps(mode) {
  const host = document.getElementById(mode + '-recommended');
  if (!host) return;
  if (!recommendedLoaded[mode]) {
    recommendedLoaded[mode] = true;
    if (S.recommendedCache) repaintRecommended();
    else renderRecommendedPlaceholder(host);
  }
  if (!S.recommendedFreshChecked) {
    scanRecommendedApps(false);
    return;
  }
  // Coming back to a half that finished scanning while it was hidden.
  repaintRecommended();
}

export function primeRecommendedApps() {
  invoke('cached_installed_apps')
    .catch(e => {
      console.error('Failed to read the cached app list:', e);
      return null;
    })
    .then(cached => {
      if (cached && cached.length) {
        S.recommendedCache = cached;
        ['bypass', 'proxy'].forEach(mode => {
          recommendedLoaded[mode] = true;
        });
        repaintRecommended();
      }
    });
}

export function renderRecommendedInto(host, mode, apps) {
  host.innerHTML = '';
  if (!apps.length) return;

  const label = document.createElement('span');
  label.className = 'routing-recommended-label';
  label.textContent = t('routing.apps.recommended');
  label.dir = 'auto';
  host.appendChild(label);

  // Already-added rules read as "Added" chips, so the recommendation does not offer the
  // same .exe twice.
  const existing = (window.__vxrayProcessRules || {})[mode] || [];

  apps.forEach(app => {
    const chip = document.createElement('button');
    chip.className = 'routing-rec-chip';
    chip.type = 'button';
    const isAdded = existing.some(p => sameExePath(p, app.exe_path));

    const initial = (app.name.trim()[0] || '?').toUpperCase();
    chip.innerHTML =
      '<span class="routing-rec-avatar" aria-hidden="true">' + escapeHtml(initial) + '</span>' +
      '<span class="routing-rec-name">' + escapeHtml(app.name) + '</span>' +
      '<span class="routing-rec-state">' + (isAdded ? t('routing.apps.added') : '+') + '</span>';
    chip.title = app.exe_path;
    if (isAdded) chip.classList.add('added');
    else chip.addEventListener('click', () => addProcessRule(mode, app.exe_path, chip));
    host.appendChild(chip);
  });
}

export function sameExePath(a, b) {
  return (a || '').toLowerCase().replace(/\//g, '\\') === (b || '').toLowerCase().replace(/\//g, '\\');
}

export async function browseExecutable(mode) {
  try {
    const path = await invoke('browse_executable');
    if (!path) return; // cancel
    // The ids in index.html are "txt-bypass-exe" / "txt-proxy-exe". This used to look them up
    // without the "txt-" prefix, so the picked path was written to a null element and the
    // button did nothing at all.
    const el = document.getElementById('txt-' + mode + '-exe');
    if (el) el.value = path;
  } catch (e) {
    console.error('Failed to pick an executable:', e);
  }
}

export function handleAddProcessRule(mode) {
  const inputId = 'txt-' + mode + '-exe';
  const el = document.getElementById(inputId);
  const raw = (el && el.value || '').trim();
  if (!raw) return;
  addProcessRule(mode, raw);
}

export function paintPendingAppRow(mode, exePath) {
  const listEl = document.getElementById(mode + '-apps-list');
  if (!listEl) return null;
  // An empty list shows its placeholder; a pending row has to displace it or the two stack.
  const placeholder = listEl.querySelector('.routing-empty-hint');
  if (placeholder) placeholder.remove();

  const fileName = exePath.split('\\').pop().split('/').pop() || exePath;
  const initial = (fileName.trim()[0] || '?').toUpperCase();
  const item = document.createElement('div');
  item.className = 'routing-rule-item routing-app-item';
  item.dataset.pending = '1';
  item.innerHTML = `
    <div style="display: flex; align-items: center; gap: 10px; flex: 1; overflow: hidden;">
      <span class="routing-app-icon" aria-hidden="true">${escapeHtml(initial)}</span>
      <span style="display: flex; flex-direction: column; min-width: 0; flex: 1;">
        <span class="routing-rule-pattern routing-app-name">${escapeHtml(fileName)}</span>
        <span class="routing-app-path">${escapeHtml(exePath)}</span>
      </span>
    </div>
    <div style="display: flex; align-items: center; gap: 8px; flex-shrink: 0;">
      <span class="routing-app-pending">${t('routing.apps.adding')}</span>
    </div>
  `;
  listEl.appendChild(item);
  return item;
}

export function addProcessRule(mode, exePath, chip) {
  if (S.processRuleAddInFlight) return;
  // An .exe path is never a domain, so it must not go through cleanRoutingPattern --
  // that helper strips ports, paths and drive letters and would destroy the value.
  if (!/\.exe$/i.test(exePath)) {
    console.error('Refusing to add a non-executable process rule:', exePath);
    return;
  }
  S.processRuleAddInFlight = true;
  if (chip) chip.disabled = true;

  // The row appears now, and the status capsule shows the adapter restart the backend is about
  // to perform -- without either, "add" looks like it did nothing for the second or two the
  // reload takes, which is the "the app freezes and I cannot add another" report.
  const pendingRow = paintPendingAppRow(mode, exePath);
  const wasRunning = S.isRunning;
  if (wasRunning) updateSmartDash('processing');

  const rule = {
    id: 'rule_' + Date.now() + '_' + Math.random().toString(36).substr(2, 5),
    pattern: exePath,
    action: mode,           // "bypass" or "proxy" -- the pane it was added from
    kind: 'process',
    enabled: true,
  };
  invoke('add_routing_rule', { rule: rule }).then((reloaded) => {
    const el = document.getElementById('txt-' + mode + '-exe');
    if (el) el.value = '';
    if (chip) {
      chip.classList.add('added');
      const state = chip.querySelector('.routing-rec-state');
      if (state) state.textContent = t('routing.apps.added');
      chip.disabled = true;
    }
    refreshRoutingRules();
    // The adapter restart finished, so the capsule can leave its processing state. Restoring
    // here rather than waiting on the health poll is what keeps it from sitting on a spinner
    // after the tunnel is already back up.
    if (wasRunning && reloaded) updateSmartDash('connected');
    if (!reloaded && window.restartConnectionIfActive) window.restartConnectionIfActive();
  }).catch(e => {
    console.error(e);
    // The rule never landed, so hand the chip back to the user instead of leaving it stuck
    // disabled on a failure it cannot see.
    if (pendingRow) pendingRow.remove();
    if (chip) {
      chip.disabled = false;
      chip.classList.remove('added');
      const state = chip.querySelector('.routing-rec-state');
      if (state) state.textContent = '+';
    }
    if (wasRunning) updateSmartDash('connected');
  }).finally(() => {
    S.processRuleAddInFlight = false;
  });
}

export function initRoutingPresets() {
  const iranToggle = document.getElementById('toggle-preset-iran');
  const lanToggle = document.getElementById('toggle-preset-lan');
  const adsToggle = document.getElementById('toggle-preset-ads');
  
  if (iranToggle) iranToggle.addEventListener('change', () => {
    invoke('update_routing_preset', { preset: 'bypass_iran', enabled: iranToggle.checked })
      .then((reloaded) => { if(!reloaded && window.restartConnectionIfActive) window.restartConnectionIfActive(); })
      .catch(e => console.error(e));
  });
  if (lanToggle) lanToggle.addEventListener('change', () => {
    invoke('update_routing_preset', { preset: 'bypass_lan', enabled: lanToggle.checked })
      .then((reloaded) => { if(!reloaded && window.restartConnectionIfActive) window.restartConnectionIfActive(); })
      .catch(e => console.error(e));
  });
  if (adsToggle) adsToggle.addEventListener('change', () => {
    invoke('update_routing_preset', { preset: 'block_ads', enabled: adsToggle.checked })
      .then((reloaded) => { if(!reloaded && window.restartConnectionIfActive) window.restartConnectionIfActive(); })
      .catch(e => console.error(e));
  });
  // The proxy-only control is the same small switch the TUN toggle is. A checkbox has already
  // flipped `.checked` by the time `change` fires, so a handler that re-reads it and compares it
  // against itself always bails out and the toggle silently does nothing -- the mode is never
  // written and the restart never runs. The three toggles above send `.checked` straight to the
  // invoke, so this one does too; a duplicate restart is already collapsed by the debounce in
  // restartConnectionIfActive.
  const proxyOnlyToggle = document.getElementById('toggle-preset-proxy-only');
  if (proxyOnlyToggle) {
    proxyOnlyToggle.addEventListener('change', async () => {
      const enabled = proxyOnlyToggle.checked;
      try {
        await invoke('update_routing_preset', { preset: 'proxy_only_mode', enabled });
        applyProxyOnlyMode(enabled);
        // Proxy-only flips TUN default route AND changes which process rules
        // matter, so the virtual adapter MUST fully restart.  Skip the 800 ms
        // debounce that restartConnectionIfActive uses -- go straight to the
        // reconnect so the user sees the switch happen immediately.
        if (S.isRunning && S.connectedServerLink) {
          const link = S.connectedServerLink;
          S.connectedServerLink = null;
          S.isRunning = false;
          S.isConnecting = false;
          refreshProcessRuleWarning();
          await connectToLink(link, false);
        }
      } catch (e) {
        console.error('Failed to toggle proxy-only mode:', e);
        proxyOnlyToggle.checked = !enabled;
      }
    });
  }

  // Load initial preset states
  invoke('get_routing_settings').then(data => {
    if (iranToggle) iranToggle.checked = !!data.bypass_iran;
    if (lanToggle) lanToggle.checked = !!data.bypass_lan;
    if (adsToggle) adsToggle.checked = !!data.block_ads;
    if (proxyOnlyToggle) {
      proxyOnlyToggle.checked = !!data.proxy_only_mode;
      applyProxyOnlyMode(!!data.proxy_only_mode);
    }
  }).catch(e => console.error('Failed to load routing presets:', e));
}

export function setRuleActionDropdown(value) {
  const actionSelect = document.getElementById('select-rule-action');
  const opt = document.querySelector('#action-dropdown .custom-dropdown-option[data-value="' + value + '"]');
  if (!actionSelect || !opt) return;
  const selected = document.getElementById('action-dropdown-selected');
  if (selected) selected.innerHTML = '<span class="dropdown-value">' + opt.innerHTML + '</span>';
  document.querySelectorAll('#action-dropdown .custom-dropdown-option').forEach(o => o.classList.toggle('active', o === opt));
  actionSelect.value = value;
}

export function applyProxyOnlyMode(on) {
  const hint = document.getElementById('proxy-only-hint');
  if (hint) hint.classList.toggle('visible', on);

  const bypassSection = document.getElementById('routing-section-bypass');
  const proxySection = document.getElementById('routing-section-proxy');
  if (bypassSection) bypassSection.classList.toggle('mode-inactive', on);
  if (proxySection) proxySection.classList.toggle('mode-inactive', !on);

  // The Applications halves sit in the same panes and follow the same rule: a bypass app
  // rule emits "direct", which is already the default while Proxy-Only is on, so leaving
  // them at full opacity would imply they still have an effect.
  const bypassApps = document.getElementById('routing-sub-bypass-apps');
  const proxyApps = document.getElementById('routing-sub-proxy-apps');
  if (bypassApps) bypassApps.classList.toggle('mode-inactive', on);
  if (proxyApps) proxyApps.classList.toggle('mode-inactive', !on);

  // The dim alone does not say where to put the app, so the half that is out of force
  // explains itself. `hidden` keeps the note off the page in the mode where this list is the
  // one doing the work; the text itself follows the language pass like every other label.
  const bypassNote = document.getElementById('bypass-apps-mode-note');
  const proxyNote = document.getElementById('proxy-apps-mode-note');
  if (bypassNote) bypassNote.hidden = !on;
  if (proxyNote) proxyNote.hidden = on;

  // The lists now live on separate tabs, so the dim has to reach the tab bar too --
  // otherwise the mode is invisible until you open the other list.
  const bypassTab = document.querySelector('.routing-tab-btn[data-rtab="bypass"]');
  const proxyTab = document.querySelector('.routing-tab-btn[data-rtab="proxy"]');
  if (bypassTab) bypassTab.classList.toggle('mode-inactive', on);
  if (proxyTab) proxyTab.classList.toggle('mode-inactive', !on);

  // The pills are keyed so a language change re-renders them without our help.
  setPill(document.getElementById('bypass-mode-pill'), !on);
  setPill(document.getElementById('proxy-mode-pill'), on);
}

export function setPill(pill, active) {
  if (!pill) return;
  const key = active ? 'routing.proxy_only.active' : 'routing.proxy_only.inactive';
  pill.classList.toggle('inactive', !active);
  pill.setAttribute('data-i18n', key);
  pill.textContent = t(key);
}

export function refreshProcessRuleWarning() {
  const els = ['bypass-apps-rule-warning', 'proxy-apps-rule-warning']
    .map(id => document.getElementById(id))
    .filter(Boolean);
  const hide = () => els.forEach(el => {
    el.hidden = true;
    el.textContent = '';
    el.removeAttribute('data-i18n');
  });
  hide();
  // Nothing is connected, so no config is generated and no rule is being dropped.
  // This is the module-scoped binding, not a window property: app.js loads as a classic
  // script, so a top-level `let` is a global lexical binding and `window.connectedServerLink`
  // is permanently undefined -- which silently held this warning closed forever.
  if (!S.connectedServerLink) return;
  const link = S.connectedServerLink;
  invoke('process_rule_status', { link, tunMode: !!(tunToggle && tunToggle.checked) })
    .then(code => {
      const key = PROCESS_RULE_REASONS[code];
      if (!key) return;
      els.forEach(el => {
        // Carrying data-i18n lets the language pass re-translate this without our help,
        // the same way the mode pills do.
        el.setAttribute('data-i18n', key);
        el.textContent = t(key);
        el.hidden = false;
      });
    })
    .catch(e => console.error('process_rule_status failed:', e));
}

export async function refreshRoutingRules() {
  try {
    const result = await invoke('get_routing_rules');
    const rules = result.rules || result || [];

    const BYPASS_ICON = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="15 14 20 9 15 4"></polyline><path d="M4 20v-7a4 4 0 0 1 4-4h12"></path></svg>';
    const PROXY_ICON = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="2" y1="12" x2="22" y2="12"></line><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"></path></svg>';
    const BLOCK_ICON = '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="4.93" y1="4.93" x2="19.07" y2="19.07"></line></svg>';
    // Actions the backend understands. An unknown value is shown as-is rather than
    // collapsed to Bypass, so a future action never silently changes meaning.
    const KNOWN_ACTIONS = {
      bypass: { icon: BYPASS_ICON, label: t('routing.action.bypass') },
      proxy: { icon: PROXY_ICON, label: t('routing.action.proxy') },
      block: { icon: BLOCK_ICON, label: t('routing.action.block') },
    };

    // The list is split by action into the two sections the UI shows, so the mode
    // toggle and the rules a user sees always agree. Process rules go to the
    // Applications half of the same pane; they are a different engine concept and get
    // their own rendering with an icon and a file name instead of a bare pattern.
    const byAction = (action) => (Array.isArray(rules) ? rules : []).filter(r => r.action === action);
    const isProcess = (r) => (r.kind || 'domain') === 'process';
    const byKind = (action, kind) => byAction(action).filter(r => kind === 'process' ? isProcess(r) : !isProcess(r));

    renderRulesInto(byKind('bypass', 'domain'), 'bypass-rules-list', KNOWN_ACTIONS, 'bypass');
    renderRulesInto(byKind('proxy', 'domain'), 'proxy-rules-list', KNOWN_ACTIONS, 'proxy');
    renderRulesInto(byKind('block', 'domain'), 'block-rules-list', KNOWN_ACTIONS, 'block');
    renderProcessRulesInto(byKind('bypass', 'process'), 'bypass-apps-list', 'bypass');
    renderProcessRulesInto(byKind('proxy', 'process'), 'proxy-apps-list', 'proxy');

    // The recommended chips mark the ones already in the list, so publish the current set
    // before they re-render. Repainting is safe now -- a scan still in flight keeps its
    // placeholder instead of being wiped to empty.
    window.__vxrayProcessRules = {
      bypass: byKind('bypass', 'process').map(r => r.pattern),
      proxy: byKind('proxy', 'process').map(r => r.pattern),
    };
    repaintRecommended();

    const count = (action, kind) => byKind(action, kind).length;
    for (const [action, id] of [['bypass','bypass-count'], ['proxy','proxy-count'], ['block','block-count']]) {
      const el = document.getElementById(id);
      if (el) el.textContent = count(action, 'domain');
    }
    for (const [action, id] of [['bypass','bypass-apps-count'], ['proxy','proxy-apps-count']]) {
      const el = document.getElementById(id);
      if (el) el.textContent = count(action, 'process');
    }
    // Legacy block rules have no add-control anymore, so the section only shows up
    // if some are actually stored.
    const blockSection = document.getElementById('routing-section-block');
    if (blockSection) blockSection.style.display = count('block', 'domain') ? '' : 'none';

    // An .exe rule the connected server cannot carry is still listed and still enabled, so it
    // has to be flagged where it sits -- otherwise it reads as a toggle that does nothing.
    refreshProcessRuleWarning();
  } catch (e) {
    console.error('Failed to load routing rules:', e);
  }
}

export function renderRulesInto(rules, listId, KNOWN_ACTIONS, action) {
  const listEl = document.getElementById(listId);
  if (!listEl) return;
  listEl.innerHTML = '';

  if (!rules.length) {
    const empty = document.createElement('div');
    empty.className = 'routing-empty-hint';
    empty.dataset.i18n = 'routing.empty.' + action;
    empty.textContent = t('routing.empty.' + action);
    empty.dir = 'auto';
    listEl.appendChild(empty);
    return;
  }

  rules.forEach(rule => {
    const item = document.createElement('div');
    item.className = 'routing-rule-item';
    const ruleId = String(rule.id == null ? '' : rule.id);
    const actionKey = metaKeyForRule(rule.action, KNOWN_ACTIONS);
    const meta = KNOWN_ACTIONS[actionKey] || KNOWN_ACTIONS.block;
    const isEnabled = rule.enabled !== false;

    const left = document.createElement('div');
    left.style.cssText = 'display: flex; align-items: center; gap: 8px; flex: 1; overflow: hidden;';
    const patternEl = document.createElement('span');
    patternEl.className = 'routing-rule-pattern';
    if (!isEnabled) patternEl.style.cssText = 'opacity: 0.4; text-decoration: line-through;';
    patternEl.textContent = String(rule.pattern == null ? '' : rule.pattern);
    const actionEl = document.createElement('span');
    actionEl.className = `routing-rule-action ${actionKey}`;
    if (!isEnabled) actionEl.style.opacity = '0.4';
    actionEl.innerHTML = meta.icon;
    actionEl.appendChild(document.createTextNode(' ' + meta.label));
    left.appendChild(patternEl);
    left.appendChild(actionEl);

    item.appendChild(left);
    item.appendChild(buildRuleControls(ruleId, isEnabled));
    listEl.appendChild(item);
  });
}

export function metaKeyForRule(rawAction, knownActions) {
  const a = String(rawAction || '');
  return Object.prototype.hasOwnProperty.call(knownActions, a) ? a : 'block';
}

export function buildRuleControls(ruleId, isEnabled) {
  const right = document.createElement('div');
  right.style.cssText = 'display: flex; align-items: center; gap: 8px; flex-shrink: 0;';
  const label = document.createElement('label');
  label.className = 'toggle-switch';
  label.style.cssText = 'transform: scale(0.65); margin: 0;';
  label.title = t('routing.rule.toggle');
  const checkbox = document.createElement('input');
  checkbox.type = 'checkbox';
  checkbox.checked = isEnabled;
  checkbox.addEventListener('change', () => handleToggleRoutingRule(ruleId, checkbox.checked));
  const slider = document.createElement('span');
  slider.className = 'toggle-slider';
  label.appendChild(checkbox);
  label.appendChild(slider);

  const delBtn = document.createElement('button');
  delBtn.type = 'button';
  delBtn.className = 'routing-rule-delete';
  delBtn.title = t('routing.rule.delete');
  delBtn.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>';
  delBtn.addEventListener('click', () => handleDeleteRoutingRule(ruleId));

  right.appendChild(label);
  right.appendChild(delBtn);
  return right;
}

export function renderProcessRulesInto(rules, listId, mode) {
  const listEl = document.getElementById(listId);
  if (!listEl) return;
  listEl.innerHTML = '';

  if (!rules.length) {
    const empty = document.createElement('div');
    empty.className = 'routing-empty-hint';
    empty.dataset.i18n = 'routing.apps.empty_' + mode;
    empty.textContent = t('routing.apps.empty_' + mode);
    empty.dir = 'auto';
    listEl.appendChild(empty);
    return;
  }

  rules.forEach(rule => {
    const item = document.createElement('div');
    item.className = 'routing-rule-item routing-app-item';
    const ruleId = String(rule.id == null ? '' : rule.id);
    const isEnabled = rule.enabled !== false;
    const pattern = String(rule.pattern || '');
    const fileName = pattern.split('\\').pop().split('/').pop() || pattern;
    const initial = (fileName.trim()[0] || '?').toUpperCase();

    const left = document.createElement('div');
    left.style.cssText = 'display: flex; align-items: center; gap: 10px; flex: 1; overflow: hidden;';
    const icon = document.createElement('span');
    icon.className = 'routing-app-icon';
    if (!isEnabled) icon.style.opacity = '0.4';
    icon.setAttribute('aria-hidden', 'true');
    icon.textContent = initial;
    const col = document.createElement('span');
    col.style.cssText = 'display: flex; flex-direction: column; min-width: 0; flex: 1;';
    const nameEl = document.createElement('span');
    nameEl.className = 'routing-rule-pattern routing-app-name';
    if (!isEnabled) nameEl.style.cssText = 'opacity: 0.4; text-decoration: line-through;';
    nameEl.title = pattern;
    nameEl.textContent = fileName;
    const pathEl = document.createElement('span');
    pathEl.className = 'routing-app-path';
    pathEl.textContent = pattern;
    col.appendChild(nameEl);
    col.appendChild(pathEl);
    left.appendChild(icon);
    left.appendChild(col);

    item.appendChild(left);
    item.appendChild(buildRuleControls(ruleId, isEnabled));
    listEl.appendChild(item);
  });
}

export async function handleToggleRoutingRule(id, enabled) {
  try {
    const reloaded = await invoke('toggle_routing_rule', { id: id, enabled: enabled });
    refreshRoutingRules();
    if (!reloaded && window.restartConnectionIfActive) await window.restartConnectionIfActive();
  } catch (e) {
    console.error('Failed to toggle routing rule:', e);
  }
}

export async function handleDeleteRoutingRule(id) {
  try {
    const reloaded = await invoke('delete_routing_rule', { id: id });
    refreshRoutingRules();
    if (!reloaded && window.restartConnectionIfActive) await window.restartConnectionIfActive();
  } catch (e) {
    console.error(e);
  }
}
