// subscriptions domain module (native ES module, split from legacy app.js).
import { PROXY_PREFIXES, S, invoke, subDueTimes } from './state.js';
import { switchTab } from './dash.js';
import { createGlowLoaderMarkup } from './latency.js';
import { refreshServerList } from './servers.js';
import { copyToClipboard, log } from './support.js';
import { computeExpireInfo, escapeHtml, formatBytes, hashCode, subEl, subIconSvg } from './utils.js';

export async function togglePinSubscription(groupKey) {
  try {
    // Rust command parameter is `url` (the subscription URL, which is the group key)
    await invoke('toggle_pin_subscription', { url: groupKey });
    await refreshServerList();
  } catch (e) {
    log(t('log.pin_failed', null, {err: e}));
  }
}

export async function updateAllSubscriptions(force) {
  const btn = document.getElementById('btn-update-subs');
  const allBtn = document.getElementById('btn-update-all-subs');
  if (btn) { btn.disabled = true; btn.textContent = t('log.updating'); }
  if (allBtn) {
    allBtn.disabled = true;
    const svg = allBtn.querySelector('.update-all-svg');
    if (svg) svg.classList.add('spin');
  }

  // Counted rather than assumed: the loop below swallows every per-subscription failure, so a
  // provider that blocks every fetch used to end with "subscriptions updated" logged anyway and
  // the stale lists left looking fresh. The message is only honest when something actually ran.
  let attempted = 0;
  let failed = 0;

  try {
    const subsRaw = await invoke('get_subscriptions');
    const subs = typeof subsRaw === 'string' ? JSON.parse(subsRaw) : subsRaw;

    if (Array.isArray(subs)) {
      for (const sub of subs) {
        const u = typeof sub === 'string' ? sub : (sub.url || sub);
        // A subscription the user set to Manual must be skipped by the automatic
        // refresh; only an explicit "Update All" press overrides it.
        if (u && u !== 'manual' && (force || sub.auto_update !== false)) {
          attempted++;
          try {
            await invoke('update_subscription', { url: u });
          } catch (e) {
            failed++;
            console.error('Failed to update ' + u + ': ' + e);
            log(t('log.update_failed', null, { err: e }));
          }
        }
      }
    }
    await refreshServerList();
    await refreshSubscriptions();
    if (attempted === 0) {
      log(t('log.subs_nothing_to_update'));
    } else if (failed === attempted) {
      log(t('log.subs_updated_none'));
    } else if (failed > 0) {
      log(t('log.subs_updated_partial', null, {ok: attempted - failed, fail: failed}));
    } else {
      log(t('log.subs_updated'));
    }
  } catch (e) {
    log(t('log.update_failed', null, {err: e}));
  } finally {
    if (btn) {
      btn.disabled = false;
      btn.textContent = t('page.subscriptions.update_all');
    }
    if (allBtn) {
      allBtn.disabled = false;
      const svg = allBtn.querySelector('.update-all-svg');
      if (svg) svg.classList.remove('spin');
    }
  }
}

export async function deleteSubscription(groupKey) {
  try {
    await invoke('delete_subscription', { groupKey });
    log(t('log.sub_removed'));
    await refreshServerList();
  } catch (e) {
    log(t('log.delete_sub_failed', null, {err: e}));
  }
}

export async function updateSingleSubscription(groupKey) {
  const btnId = `group-update-${hashCode(groupKey)}`;
  const btn = document.getElementById(btnId);
  if (btn) btn.classList.add('updating');

  const groupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  const headerEl = groupEl ? groupEl.querySelector('.group-header') : null;
  let headerSpinner = null;
  if (headerEl && !headerEl.querySelector('.group-refresh-spinner')) {
    headerEl.classList.add('is-updating');
    headerSpinner = document.createElement('span');
    headerSpinner.className = 'group-refresh-spinner';
    headerSpinner.innerHTML = createGlowLoaderMarkup();
    const countNode = headerEl.querySelector('.group-count');
    if (countNode) headerEl.insertBefore(headerSpinner, countNode);
    else headerEl.appendChild(headerSpinner);
  }

  try {
    await invoke('update_subscription', { url: groupKey });
    await refreshServerList();
    log(t('log.sub_updated', null, {name: (groupKey.split('/')[2] || groupKey)}));
  } catch (e) {
    log(t('log.update_failed', null, {err: e}));
  }

  if (headerSpinner && headerSpinner.parentNode) headerSpinner.remove();
  if (headerEl) headerEl.classList.remove('is-updating');
  if (btn) btn.classList.remove('updating');
}

export function buildSubTimeBar(expireTs) {
  const expInfo = computeExpireInfo(expireTs);
  const row = subEl('div', 'sub-time-bar-row');
  row.title = expInfo.fullTitle;
  const label = subEl('span', `sub-time-bar-label ${expInfo.statusClass}`);
  label.appendChild(subIconSvg('clock'));
  label.appendChild(document.createTextNode(' ' + expInfo.compactText));
  const wrapper = subEl('div', 'sub-quota-bar-wrapper');
  wrapper.style.flex = '1';
  wrapper.style.marginTop = '0';
  const fill = subEl('div', `sub-quota-bar-fill ${expInfo.statusClass}`);
  fill.style.width = `${expInfo.pct}%`;
  wrapper.appendChild(fill);
  row.appendChild(label);
  row.appendChild(wrapper);
  return row;
}

export function buildSubQuotaBox(sub) {
  const box = subEl('div', 'sub-quota-box');
  const header = subEl('div', 'sub-quota-header');
  if (sub.total && Number(sub.total) > 0) {
    const total = Number(sub.total);
    const used = Number(sub.upload || 0) + Number(sub.download || 0);
    const rem = Math.max(0, total - used);
    const pct = Math.min(100, Math.max(0, Math.round((used / total) * 100)));
    const barClass = pct >= 90 ? 'critical' : (pct >= 70 ? 'warning' : 'success');
    header.appendChild(subEl('span', 'sub-quota-used', `${formatBytes(used)} / ${formatBytes(total)} (${pct}%)`));
    header.appendChild(subEl('span', 'sub-quota-expire', `${formatBytes(rem)} ${t('stats.traffic_left')}`));
    box.appendChild(header);
    const wrapper = subEl('div', 'sub-quota-bar-wrapper');
    const fill = subEl('div', `sub-quota-bar-fill ${barClass}`);
    fill.style.width = `${pct}%`;
    wrapper.appendChild(fill);
    box.appendChild(wrapper);
    if (sub.expire) box.appendChild(buildSubTimeBar(sub.expire));
  } else {
    header.appendChild(subEl('span', 'sub-quota-used', t('subs.quota.unlimited')));
    box.appendChild(header);
    if (sub.expire) box.appendChild(buildSubTimeBar(sub.expire));
  }
  return box;
}

export async function refreshSubscriptions() {
  try {
    const subsRaw = await invoke('get_subscriptions');
    const subs = typeof subsRaw === 'string' ? JSON.parse(subsRaw) : subsRaw;
    const listEl = document.getElementById('subscriptions-list');
    if (!listEl) return;
    listEl.replaceChildren();

    if (!subs || !Array.isArray(subs) || subs.length === 0) {
      const empty = subEl('div');
      empty.style.cssText = 'text-align: center; padding: 48px 20px; color: var(--text-secondary); background: var(--ov-003); border: 1px dashed var(--ov-012); border-radius: 14px;';
      const title = subEl('div');
      title.style.cssText = 'font-size: 15px; font-weight: 600; color: var(--text-strong); margin-bottom: 4px;';
      title.textContent = t('subs.empty.title');
      const desc = subEl('div');
      desc.style.cssText = 'font-size: 12px; color: var(--text-faint);';
      desc.textContent = t('subs.empty.desc');
      empty.appendChild(title);
      empty.appendChild(desc);
      listEl.appendChild(empty);
      return;
    }

    subs.forEach(sub => {
      const url = String(sub.url || '');
      const hash = hashCode(url);
      const card = subEl('div', 'sub-manage-card');
      card.dataset.url = url;

      const header = subEl('div', 'sub-card-header');
      const titleGroup = subEl('div', 'sub-card-title-group');
      const title = subEl('h3', 'sub-card-title', sub.name || url);
      title.title = String(sub.name || url);
      const badges = subEl('div', 'sub-badges');
      badges.appendChild(subEl('span', 'sub-badge servers-badge', t('common.servers_n', null, { count: Number(sub.servers_count) || 0, n: Number(sub.servers_count) || 0 })));
      if (sub.auto_update) {
        badges.appendChild(subEl('span', 'sub-badge update-badge', t('subs.badge.auto_interval', null, { n: Number(sub.update_interval) || 24 })));
      } else {
        badges.appendChild(subEl('span', 'sub-badge off-badge', t('subs.badge.manual')));
      }
      if (sub.pinned) badges.appendChild(subEl('span', 'sub-badge pin-badge', t('subs.badge.pinned')));
      titleGroup.appendChild(title);
      titleGroup.appendChild(badges);

      const actions = subEl('div', 'sub-card-actions');
      const mkBtn = (cls, id, titleKey, iconKey, onClick) => {
        const b = subEl('button', cls);
        b.type = 'button';
        if (id) b.id = id;
        b.title = t(titleKey);
        b.appendChild(subIconSvg(iconKey));
        b.addEventListener('click', () => onClick(b));
        return b;
      };
      actions.appendChild(mkBtn('sub-act-btn btn-update', `sub-update-btn-${hash}`, 'subs.tooltip.update_now', 'refresh', btn => updateSingleSubscriptionCard(url, btn)));
      actions.appendChild(mkBtn('sub-act-btn btn-stats-toggle', `sub-stats-toggle-${hash}`, 'subs.tooltip.analytics', 'stats', btn => toggleCardStats(url, btn)));
      actions.appendChild(mkBtn('sub-act-btn btn-edit', '', 'modal.edit_sub.title', 'edit', () => openEditSubModal(url, sub)));
      actions.appendChild(mkBtn('sub-act-btn btn-delete', '', 'subs.tooltip.delete', 'trash', () => deleteSubscriptionFromTab(url)));
      header.appendChild(titleGroup);
      header.appendChild(actions);

      const body = subEl('div', 'sub-card-body');
      const urlRow = subEl('div', 'sub-url-row');
      urlRow.title = t('subs.tooltip.copy_url');
      urlRow.appendChild(subIconSvg('link'));
      urlRow.appendChild(subEl('span', 'sub-url-text', url));
      urlRow.appendChild(subEl('span', 'sub-copy-hint', t('subs.copy_hint')));
      urlRow.addEventListener('click', () => copyToClipboard(url));
      body.appendChild(urlRow);

      if ((sub.total && Number(sub.total) > 0) || sub.expire) {
        body.appendChild(buildSubQuotaBox(sub));
      }
      if (sub.announcement) {
        const strip = subEl('div', 'sub-announcement-strip');
        const pill = subEl('span', 'announcement-badge-pill');
        pill.appendChild(subIconSvg('speaker'));
        pill.appendChild(subEl('span', 'announcement-badge-label', t('subs.badge.announcement')));
        const text = subEl('span', '', sub.announcement);
        text.style.flex = '1';
        text.style.color = 'var(--text-strong)';
        strip.appendChild(pill);
        strip.appendChild(text);
        strip.appendChild(subEl('span', 'announcement-live-dot'));
        body.appendChild(strip);
      }

      const pings = Array.isArray(sub.stats?.ping_history) ? sub.stats.ping_history : [];
      const avgPing = pings.length > 0 ? Math.round(pings.reduce((a, b) => a + Number(b || 0), 0) / pings.length) + ' ms' : '- ms';
      const remainingQuotaText = (sub.total && Number(sub.total) > 0)
        ? formatBytes(Math.max(0, Number(sub.total) - (Number(sub.upload || 0) + Number(sub.download || 0))))
        : '-';
      const drawer = subEl('div', 'sub-card-stats-drawer');
      drawer.id = `stats-drawer-${hash}`;
      drawer.style.display = 'none';
      const metrics = subEl('div', 'sub-stats-metrics');
      const metricDefs = [
        ['subs.metric.client_usage', formatBytes(sub.stats?.total_used || 0), `client-usage-${hash}`],
        ['subs.metric.client_upload', formatBytes(sub.stats?.total_upload || 0), `client-upload-${hash}`],
        ['subs.metric.avg_ping', avgPing, null],
        ['subs.metric.remaining_data', remainingQuotaText, null],
        ['edit_sub.auto_update', sub.auto_update ? `${Number(sub.update_interval) || 24}h` : t('subs.badge.manual'), null],
      ];
      metricDefs.forEach(([labelKey, valueText, valId]) => {
        const mc = subEl('div', 'sub-metric-card');
        mc.appendChild(subEl('span', 'sub-metric-label', t(labelKey)));
        const val = subEl('span', 'sub-metric-value', valueText);
        if (valId) val.id = valId;
        mc.appendChild(val);
        metrics.appendChild(mc);
      });
      const chartWrap = subEl('div', 'sub-stats-chart-wrapper');
      const canvas = document.createElement('canvas');
      canvas.id = `sub-chart-${hash}`;
      canvas.className = 'sub-canvas';
      canvas.width = 550;
      canvas.height = 130;
      chartWrap.appendChild(canvas);
      drawer.appendChild(metrics);
      drawer.appendChild(chartWrap);

      card.appendChild(header);
      card.appendChild(body);
      card.appendChild(drawer);
      listEl.appendChild(card);
    });
  } catch (e) {
    console.error("Failed to load subs:", e);
  }
}

export async function updateSingleSubscriptionCard(url, btn) {
  const svg = btn ? btn.querySelector('.sub-act-svg') : null;
  if (svg) svg.classList.add('spin');
  try {
    await invoke('update_subscription', { url });
    await refreshSubscriptions();
    await refreshServerList();
  } catch (e) {
    console.error('Update failed:', e);
  } finally {
    if (svg) svg.classList.remove('spin');
  }
}

export async function deleteSubscriptionFromTab(url) {
  try {
    await invoke('delete_subscription', { groupKey: url });
    await refreshSubscriptions();
    await refreshServerList();
  } catch (e) {
    console.error('Delete failed:', e);
  }
}

export async function toggleCardStats(url, btn) {
  const hash = hashCode(url);
  const drawer = document.getElementById(`stats-drawer-${hash}`);
  if (!drawer) return;
  const isHidden = drawer.style.display === 'none';
  drawer.style.display = isHidden ? 'flex' : 'none';
  if (btn) btn.classList.toggle('active', isHidden);

  if (isHidden) {
    try {
      const stats = await invoke('get_item_stats', { isGroup: true, key: url });
      const canvas = document.getElementById(`sub-chart-${hash}`);
      if (canvas && stats) {
        setTimeout(() => renderDailyUsageGraph(canvas, stats.daily_usage || {}, stats.hourly_usage || {}), 50);
      }
      const usageEl = document.getElementById(`client-usage-${hash}`);
      if (usageEl && stats) {
        usageEl.textContent = formatBytes(stats.total_used || 0);
      }
    } catch (e) {
      console.error(e);
    }
  }
}

export function selectIntervalChip(hours) {
  const input = document.getElementById('edit-sub-interval');
  if (input) input.value = hours;
  document.querySelectorAll('.interval-chip').forEach(chip => {
    chip.classList.toggle('active', parseInt(chip.getAttribute('data-hours')) === hours);
  });
}

export function copyCurrentEditUrl() {
  if (S.currentEditSubKey) {
    copyToClipboard(S.currentEditSubKey);
    const btn = document.getElementById('btn-edit-copy-url');
    if (btn) {
      const span = btn.querySelector('span');
      if (span) {
        const orig = span.textContent;
        span.textContent = t('common.copied');
        setTimeout(() => span.textContent = orig, 1500);
      }
    }
  }
}

export function openStatsModal(key, isGroup, title, groupData) {
  S.currentStatsKey = key;
  S.currentStatsIsGroup = isGroup;
  S.currentStatsGroupData = groupData;
  const modal = document.getElementById('stats-modal');
  const titleEl = document.getElementById('stats-modal-title');
  if (titleEl) titleEl.textContent = title || 'Statistics';
  
  // Show/hide traffic and expire cards for subscriptions
  const trafficCard = document.getElementById('stats-traffic-card');
  const expireCard = document.getElementById('stats-expire-card');
  if (trafficCard) {
    if (isGroup && groupData && groupData.total) {
      trafficCard.style.display = '';
      const used = (groupData.upload || 0) + (groupData.download || 0);
      const left = groupData.total - used;
      document.getElementById('stats-traffic-left').textContent = formatBytes(Math.max(0, left));
    } else {
      trafficCard.style.display = 'none';
    }
  }
  if (expireCard) {
    if (isGroup && groupData && groupData.expire) {
      expireCard.style.display = '';
      const expInfo = computeExpireInfo(groupData.expire);
      document.getElementById('stats-days-left').textContent = expInfo.compactText;
      expireCard.title = expInfo.fullTitle;
    } else {
      expireCard.style.display = 'none';
      expireCard.title = '';
    }
  }

  resetUsageGraphInteraction(document.getElementById('stats-canvas'));
  modal.style.display = 'flex';
  refreshStatsData();
  S.statsModalInterval = setInterval(refreshStatsData, 1000);
}

export function closeStatsModal() {
  const modal = document.getElementById('stats-modal');
  modal.style.display = 'none';
  if (S.statsModalInterval) { clearInterval(S.statsModalInterval); S.statsModalInterval = null; }
  resetUsageGraphInteraction(document.getElementById('stats-canvas'));
  S.currentStatsKey = null;
}

export function openEditSubModal(groupKey, groupData) {
  S.currentEditSubKey = groupKey;
  const modal = document.getElementById('edit-sub-modal');
  if (modal) modal.style.display = 'flex';

  const nameInput = document.getElementById('edit-sub-name');
  if (nameInput) nameInput.value = groupData.name || groupKey;
  
  const urlInput = document.getElementById('edit-sub-url');
  if (urlInput) urlInput.value = groupKey;

  const countEl = document.getElementById('edit-sub-server-count');
  if (countEl) {
    const c = (groupData.servers ? groupData.servers.length : groupData.servers_count) || 0;
    countEl.textContent = t('common.servers_n', null, { count: c, n: c });
  }

  const autoToggle = document.getElementById('edit-sub-auto-update');
  if (autoToggle) autoToggle.checked = groupData.auto_update !== false;

  const interval = groupData.update_interval || 24;
  const intervalInput = document.getElementById('edit-sub-interval');
  if (intervalInput) intervalInput.value = interval;

  selectIntervalChip(interval);

  // Populate Quota & Expiry in Edit Modal
  const trafficLeftEl = document.getElementById('edit-sub-traffic-left');
  if (trafficLeftEl) {
    if (groupData.total) {
      const used = (groupData.upload || 0) + (groupData.download || 0);
      const left = groupData.total - used;
      trafficLeftEl.textContent = formatBytes(Math.max(0, left));
    } else {
      trafficLeftEl.textContent = '-';
    }
  }

  const daysLeftEl = document.getElementById('edit-sub-days-left');
  if (daysLeftEl) {
    if (groupData.expire) {
      const expInfo = computeExpireInfo(groupData.expire);
      daysLeftEl.textContent = expInfo.compactText;
      daysLeftEl.title = expInfo.fullTitle;
    } else {
      daysLeftEl.textContent = '-';
      daysLeftEl.title = '';
    }
  }

  // Populate Total Used, Average Ping & Render Interactive Daily/Hourly Graph
  const updateModalStats = (stats) => {
    if (!stats) return;
    const totalEl = document.getElementById('edit-sub-total-used');
    if (totalEl) totalEl.textContent = formatBytes(stats.total_used || 0);

    const uploadEl = document.getElementById('edit-sub-total-upload');
    if (uploadEl) uploadEl.textContent = formatBytes(stats.total_upload || 0);

    const pingEl = document.getElementById('edit-sub-avg-ping');
    if (pingEl) {
      const pings = stats.ping_history || [];
      if (pings.length > 0) {
        pingEl.textContent = Math.round(pings.reduce((a, b) => a + b, 0) / pings.length) + ' ms';
      } else {
        pingEl.textContent = '- ms';
      }
    }

    const editChart = document.getElementById('edit-sub-chart');
    if (editChart) {
      setTimeout(() => renderDailyUsageGraph(editChart, stats.daily_usage || {}, stats.hourly_usage || {}), 40);
    }
  };

  if (groupData.stats) {
    updateModalStats(groupData.stats);
  }
  invoke('get_item_stats', { isGroup: true, key: groupKey }).then(stats => {
    if (stats) updateModalStats(stats);
  }).catch(() => {});
}

export function closeEditSubModal() {
  const modal = document.getElementById('edit-sub-modal');
  if (modal) modal.style.display = 'none';
  resetUsageGraphInteraction(document.getElementById('edit-sub-chart'));
  S.currentEditSubKey = null;
}

export async function saveSubscriptionEdits() {
  if (!S.currentEditSubKey) return;
  const name = document.getElementById('edit-sub-name').value.trim();
  const new_url = document.getElementById('edit-sub-url').value.trim();
  const auto_update = document.getElementById('edit-sub-auto-update').checked;
  const update_interval = parseInt(document.getElementById('edit-sub-interval').value) || 24;
  
  const urlChanged = new_url && new_url !== S.currentEditSubKey;

  try {
    await invoke('edit_subscription', {
      url: S.currentEditSubKey,
      newUrl: urlChanged ? new_url : null,
      name,
      autoUpdate: auto_update,
      updateInterval: update_interval
    });
    closeEditSubModal();
    if (urlChanged) {
      // Sync fresh configs for the updated subscription URL in background
      invoke('update_subscription', { url: new_url }).catch(e => console.error(e));
    }
    await refreshServerList();
    await refreshSubscriptions();
  } catch (e) {
    log(t('log.save_sub_failed', null, {err: e}));
  }
}

export async function refreshStatsData() {
  if (!S.currentStatsKey) return;
  try {
    let aggregatedStats = { total_used: 0, total_upload: 0, daily_usage: {}, hourly_usage: {}, ping_history: [] };

    if (S.currentStatsIsGroup) {
      const labelEl = document.querySelector('#stats-total-used').previousElementSibling;
      if (labelEl) labelEl.textContent = t('stats.total_in_client');

      const groupStats = await invoke('get_item_stats', { isGroup: true, key: S.currentStatsKey });
      const hasNativeGroupStats = groupStats && (groupStats.total_used > 0 || groupStats.total_upload > 0 || Object.keys(groupStats.daily_usage || {}).length > 0);

      if (hasNativeGroupStats) {
        aggregatedStats.total_used = groupStats.total_used || 0;
        aggregatedStats.total_upload = groupStats.total_upload || 0;
        aggregatedStats.daily_usage = { ...(groupStats.daily_usage || {}) };
        aggregatedStats.hourly_usage = { ...(groupStats.hourly_usage || {}) };
      }

      if (S.currentStatsGroupData && S.currentStatsGroupData.servers) {
        let allPings = [];

        // Fetch stats concurrently to avoid blocking the UI thread for 100+ servers
        const statPromises = S.currentStatsGroupData.servers.map(server => {
          const lUrl = typeof server === 'string' ? server : server.link || server.url;
          return invoke('get_item_stats', { isGroup: false, key: lUrl }).catch(() => null);
        });
        const statResults = await Promise.all(statPromises);

        for (const s of statResults) {
          if (s) {
            if (s.ping_history) allPings.push(...s.ping_history);

            // Only aggregate traffic if we don't have native group stats (legacy fallback)
            if (!hasNativeGroupStats) {
              aggregatedStats.total_used += (s.total_used || 0);
              aggregatedStats.total_upload += (s.total_upload || 0);
              if (s.daily_usage) {
                for (const [date, bytes] of Object.entries(s.daily_usage)) {
                  aggregatedStats.daily_usage[date] = (aggregatedStats.daily_usage[date] || 0) + bytes;
                }
              }
              if (s.hourly_usage) {
                for (const [hr, bytes] of Object.entries(s.hourly_usage)) {
                  aggregatedStats.hourly_usage[hr] = (aggregatedStats.hourly_usage[hr] || 0) + bytes;
                }
              }
            }
          }
        }
        aggregatedStats.ping_history = allPings;
      }
    } else {
      const labelEl = document.querySelector('#stats-total-used').previousElementSibling;
      if (labelEl) labelEl.textContent = t('stats.total_used');

      const stats = await invoke('get_item_stats', { isGroup: false, key: S.currentStatsKey });
      if (stats) aggregatedStats = stats;
    }

    // Check if never connected (all stats empty)
    const hasData = (aggregatedStats.total_used && aggregatedStats.total_used > 0) ||
                    (aggregatedStats.total_upload && aggregatedStats.total_upload > 0) ||
                    (aggregatedStats.daily_usage && Object.keys(aggregatedStats.daily_usage).length > 0) ||
                    (aggregatedStats.ping_history && aggregatedStats.ping_history.length > 0);

    if (!hasData) {
      document.getElementById('stats-total-used').textContent = t('stats.waiting_connection');
      document.getElementById('stats-total-upload').textContent = t('stats.waiting_connection');
      document.getElementById('stats-avg-ping').textContent = '- ms';
    } else {
      // Update total used
      document.getElementById('stats-total-used').textContent = formatBytes(aggregatedStats.total_used || 0);
      document.getElementById('stats-total-upload').textContent = formatBytes(aggregatedStats.total_upload || 0);
      
      // Update average ping
      const pings = aggregatedStats.ping_history || [];
      if (pings.length > 0) {
        const avg = Math.round(pings.reduce((a, b) => a + b, 0) / pings.length);
        document.getElementById('stats-avg-ping').textContent = avg + ' ms';
      } else {
        document.getElementById('stats-avg-ping').textContent = '- ms';
      }
    }
    
    // Draw interactive graph
    drawStatsGraph(aggregatedStats.daily_usage || {}, aggregatedStats.hourly_usage || {});
  } catch (e) {
    console.error('Stats refresh error:', e);
  }
}

export function buildUsageSeries(dailyUsage, hourlyUsage, mode) {
  const dailyMap = { ...(dailyUsage || {}) };
  const hourlyMap = { ...(hourlyUsage || {}) };

  if (mode === 'hourly') {
    const rawKeys = Object.keys(hourlyMap).sort();
    if (rawKeys.length === 0) return [];

    const parseHourKey = (k) => {
      const [datePart, timePart] = k.split(' ');
      const [y, m, d] = (datePart || '').split('-').map(Number);
      const [hh] = (timePart || '00:00').split(':').map(Number);
      return new Date(y, (m || 1) - 1, d || 1, hh || 0, 0, 0, 0);
    };
    const fmtHourKey = (dt) => {
      const y = dt.getFullYear();
      const m = String(dt.getMonth() + 1).padStart(2, '0');
      const d = String(dt.getDate()).padStart(2, '0');
      const hh = String(dt.getHours()).padStart(2, '0');
      return `${y}-${m}-${d} ${hh}:00`;
    };

    let keys = rawKeys.slice();
    if (keys.length === 1) {
      const prev = parseHourKey(keys[0]);
      prev.setHours(prev.getHours() - 1);
      const prevKey = fmtHourKey(prev);
      hourlyMap[prevKey] = 0;
      keys.unshift(prevKey);
    } else {
      const firstDt = parseHourKey(keys[0]);
      const lastDt = parseHourKey(keys[keys.length - 1]);
      const spanHours = Math.round((lastDt - firstDt) / 3600000);
      if (spanHours > 0 && spanHours <= 72) {
        const filled = [];
        const cur = new Date(firstDt.getTime());
        while (cur <= lastDt) {
          filled.push(fmtHourKey(cur));
          cur.setHours(cur.getHours() + 1);
        }
        keys = filled;
      }
    }

    const firstDayPart = (keys[0] || '').split(' ')[0];
    const lastDayPart = (keys[keys.length - 1] || '').split(' ')[0];
    const multiDay = firstDayPart !== lastDayPart;

    return keys.map(k => {
      const dt = parseHourKey(k);
      const hStart = String(dt.getHours()).padStart(2, '0') + ':00';
      const shortDate = dt.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
      return {
        key: k,
        value: hourlyMap[k] || 0,
        axisLabel: multiDay ? `${shortDate} ${hStart}` : hStart,
        fullLabel: `${shortDate}, ${hStart}`,
      };
    });
  }

  // Daily mode
  const rawDates = Object.keys(dailyMap).sort();
  if (rawDates.length === 0) return [];

  const parseDateKey = (k) => {
    const [y, m, d] = k.split('-').map(Number);
    return new Date(y, m - 1, d);
  };
  const fmtDateKey = (dt) => {
    return `${dt.getFullYear()}-${String(dt.getMonth() + 1).padStart(2, '0')}-${String(dt.getDate()).padStart(2, '0')}`;
  };

  let dates = rawDates.slice();
  if (dates.length === 1) {
    const prev = parseDateKey(dates[0]);
    prev.setDate(prev.getDate() - 1);
    const prevKey = fmtDateKey(prev);
    dailyMap[prevKey] = 0;
    dates.unshift(prevKey);
  } else {
    // Fill missing calendar days cleanly when span is <= 45 days so walking between dates is continuous
    const firstDt = parseDateKey(dates[0]);
    const lastDt = parseDateKey(dates[dates.length - 1]);
    const spanDays = Math.round((lastDt - firstDt) / 86400000);
    if (spanDays > 0 && spanDays <= 45) {
      const filled = [];
      const cur = new Date(firstDt.getTime());
      while (cur <= lastDt) {
        filled.push(fmtDateKey(cur));
        cur.setDate(cur.getDate() + 1);
      }
      dates = filled;
    }
  }

  return dates.map(dateStr => {
    const dt = parseDateKey(dateStr);
    const axisLabel = dt.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
    return {
      key: dateStr,
      value: dailyMap[dateStr] || 0,
      axisLabel,
      fullLabel: axisLabel,
    };
  });
}

export function ensureUsageGraphChrome(canvas) {
  if (canvas._ugChrome) return canvas._ugChrome;
  const parent = canvas.parentElement;
  if (!parent) return null;

  const modeSwitch = document.createElement('div');
  modeSwitch.className = 'usage-mode-switch';
  modeSwitch.style.display = 'none';

  const btnDaily = document.createElement('button');
  btnDaily.type = 'button';
  btnDaily.className = 'usage-mode-btn active';
  btnDaily.dataset.mode = 'daily';
  btnDaily.textContent = t('stats.daily');

  const btnHourly = document.createElement('button');
  btnHourly.type = 'button';
  btnHourly.className = 'usage-mode-btn';
  btnHourly.dataset.mode = 'hourly';
  btnHourly.textContent = t('stats.hourly');

  modeSwitch.appendChild(btnDaily);
  modeSwitch.appendChild(btnHourly);

  const stage = document.createElement('div');
  stage.className = 'usage-graph-stage';

  const tooltip = document.createElement('div');
  tooltip.className = 'usage-graph-tooltip';

  parent.insertBefore(stage, canvas);
  stage.appendChild(canvas);
  stage.appendChild(modeSwitch);
  stage.appendChild(tooltip);

  const chrome = { modeSwitch, btnDaily, btnHourly, stage, tooltip };
  canvas._ugChrome = chrome;

  const state = {
    mode: 'daily',
    dailyUsage: {},
    hourlyUsage: {},
    series: [],
    points: [],
    layout: null,
    colors: null,
    cachedW: 0,
    cachedH: 0,
    cachedDpr: 0,
    dataDirty: true,
    rafId: 0,
    activeIndex: -1,
    pinnedIndex: -1,
    isDragging: false,
  };
  canvas._ugState = state;

  const schedulePaint = () => {
    if (state.rafId) return;
    state.rafId = requestAnimationFrame(() => {
      state.rafId = 0;
      paintUsageGraph(canvas);
    });
  };

  const setMode = (nextMode) => {
    if (state.mode === nextMode) return;
    state.mode = nextMode;
    state.activeIndex = -1;
    state.pinnedIndex = -1;
    state.dataDirty = true;
    btnDaily.classList.toggle('active', nextMode === 'daily');
    btnHourly.classList.toggle('active', nextMode === 'hourly');
    paintUsageGraph(canvas);
  };
  btnDaily.addEventListener('click', (e) => { e.stopPropagation(); setMode('daily'); });
  btnHourly.addEventListener('click', (e) => { e.stopPropagation(); setMode('hourly'); });

  const pickIndexFromClientX = (clientX) => {
    if (!state.points.length || !state.layout) return -1;
    const rect = canvas.getBoundingClientRect();
    const localX = clientX - rect.left;
    const { padLeft, graphW } = state.layout;
    const clampedX = Math.max(padLeft, Math.min(padLeft + graphW, localX));
    if (state.points.length === 1) return 0;
    const ratio = (clampedX - padLeft) / graphW;
    return Math.max(0, Math.min(state.points.length - 1, Math.round(ratio * (state.points.length - 1))));
  };

  canvas.addEventListener('pointerdown', (e) => {
    if (!state.points.length) return;
    e.stopPropagation();
    const idx = pickIndexFromClientX(e.clientX);
    if (idx < 0) return;
    state.isDragging = true;
    state.activeIndex = idx;
    state.pinnedIndex = idx;
    stage.classList.add('is-dragging');
    try { canvas.setPointerCapture(e.pointerId); } catch (_) {}
    schedulePaint();
  });

  canvas.addEventListener('pointermove', (e) => {
    if (!state.points.length) return;
    const idx = pickIndexFromClientX(e.clientX);
    if (idx < 0 || idx === state.activeIndex) return;
    state.activeIndex = idx;
    if (state.isDragging) state.pinnedIndex = idx;
    schedulePaint();
  });

  const endDrag = (e) => {
    if (!state.isDragging) return;
    state.isDragging = false;
    stage.classList.remove('is-dragging');
    try { canvas.releasePointerCapture(e.pointerId); } catch (_) {}
    schedulePaint();
  };
  canvas.addEventListener('pointerup', endDrag);
  canvas.addEventListener('pointercancel', endDrag);

  canvas.addEventListener('pointerleave', () => {
    if (state.isDragging) return;
    const nextIdx = (state.pinnedIndex >= 0 && state.pinnedIndex < state.points.length) ? state.pinnedIndex : -1;
    if (nextIdx === state.activeIndex) return;
    state.activeIndex = nextIdx;
    schedulePaint();
  });

  return chrome;
}

export function paintUsageGraph(canvas) {
  if (!canvas || !canvas._ugState || !canvas._ugChrome) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const state = canvas._ugState;
  const chrome = canvas._ugChrome;

  const dpr = window.devicePixelRatio || 1;
  const w = Math.max(180, Math.round(chrome.stage.clientWidth) || 520);
  const h = Math.max(110, Math.round(chrome.stage.clientHeight) || 150);
  const themeKey = document.documentElement.getAttribute('data-theme') || 'dark';
  const sizeChanged = (w !== state.cachedW || h !== state.cachedH || dpr !== state.cachedDpr);

  if (state.dataDirty || sizeChanged || !state.colors || themeKey !== state.cachedTheme) {
    state.cachedTheme = themeKey;
    chrome.btnDaily.textContent = t('stats.daily');
    chrome.btnHourly.textContent = t('stats.hourly');
    const hasHourly = Object.keys(state.hourlyUsage || {}).length > 0;
    chrome.modeSwitch.style.display = hasHourly ? 'inline-flex' : 'none';
    if (!hasHourly && state.mode === 'hourly') state.mode = 'daily';
    chrome.btnDaily.classList.toggle('active', state.mode === 'daily');
    chrome.btnHourly.classList.toggle('active', state.mode === 'hourly');

    const rootStyle = getComputedStyle(document.documentElement);
    state.colors = {
      grid: rootStyle.getPropertyValue('--ov-006').trim() || 'rgba(255,255,255,0.06)',
      axis: rootStyle.getPropertyValue('--text-faint').trim() || '#888888',
      dotFill: rootStyle.getPropertyValue('--solid-inv').trim() || '#000000',
      crosshair: rootStyle.getPropertyValue('--ov-035').trim() || 'rgba(255,255,255,0.35)',
    };

    state.series = buildUsageSeries(state.dailyUsage, state.hourlyUsage, state.mode);

    if (sizeChanged) {
      state.cachedW = w;
      state.cachedH = h;
      state.cachedDpr = dpr;
      canvas.width = Math.round(w * dpr);
      canvas.height = Math.round(h * dpr);
    }

    const padBottom = 24;
    const padTop = 14;
    const padLeft = 58;
    const padRight = 18;
    const graphW = Math.max(10, w - padLeft - padRight);
    const graphH = Math.max(10, h - padBottom - padTop);
    const maxUsage = state.series.length ? (Math.max(...state.series.map(s => s.value)) * 1.15 || 1) : 1;
    const stepX = state.series.length > 1 ? (graphW / (state.series.length - 1)) : 0;
    state.layout = { w, h, padLeft, padRight, padTop, padBottom, graphW, graphH, maxUsage, stepX };
    state.points = state.series.map((item, i) => ({
      x: padLeft + (i * stepX),
      y: padTop + graphH - ((item.value / maxUsage) * graphH),
    }));
    state.dataDirty = false;
  }

  const { grid, axis, dotFill, crosshair } = state.colors;
  const lineColor = 'rgba(74, 222, 128, 1)';
  const series = state.series;
  const points = state.points;
  const { padLeft, padTop, graphW, graphH, maxUsage, stepX } = state.layout;

  ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
  ctx.clearRect(0, 0, w, h);

  if (series.length === 0) {
    chrome.tooltip.classList.remove('visible');
    ctx.strokeStyle = grid;
    ctx.beginPath();
    ctx.moveTo(30, h - 24);
    ctx.lineTo(w - 30, h - 24);
    ctx.stroke();

    ctx.fillStyle = axis;
    ctx.font = '12px Inter, sans-serif';
    ctx.textAlign = 'center';
    ctx.textBaseline = 'middle';
    ctx.fillText(t('stats.no_traffic_data'), w / 2, h / 2);
    return;
  }

  // Horizontal grid & Y-axis labels
  ctx.strokeStyle = grid;
  ctx.lineWidth = 1;
  ctx.fillStyle = axis;
  ctx.font = '10px Inter, sans-serif';
  ctx.textAlign = 'right';
  ctx.textBaseline = 'middle';

  const ySteps = 3;
  for (let i = 0; i <= ySteps; i++) {
    const yVal = maxUsage * (i / ySteps);
    const yPos = padTop + graphH - (graphH * (i / ySteps));
    ctx.beginPath();
    ctx.moveTo(padLeft, yPos);
    ctx.lineTo(padLeft + graphW, yPos);
    ctx.stroke();
    ctx.fillText(formatBytes(yVal), padLeft - 7, yPos);
  }

  if (state.activeIndex >= points.length) state.activeIndex = points.length - 1;
  if (state.pinnedIndex >= points.length) state.pinnedIndex = -1;

  const traceSmooth = () => {
    if (points.length === 2) {
      ctx.lineTo(points[1].x, points[1].y);
      return;
    }
    const baseBottom = padTop + graphH;
    for (let i = 0; i < points.length - 1; i++) {
      const p0 = points[Math.max(0, i - 1)];
      const p1 = points[i];
      const p2 = points[i + 1];
      const p3 = points[Math.min(points.length - 1, i + 2)];
      const cp1x = p1.x + (p2.x - p0.x) / 6;
      const cp1y = Math.max(padTop, Math.min(baseBottom, p1.y + (p2.y - p0.y) / 6));
      const cp2x = p2.x - (p3.x - p1.x) / 6;
      const cp2y = Math.max(padTop, Math.min(baseBottom, p2.y - (p3.y - p1.y) / 6));
      ctx.bezierCurveTo(cp1x, cp1y, cp2x, cp2y, p2.x, p2.y);
    }
  };

  // Gradient fill under smooth curve
  const gradient = ctx.createLinearGradient(0, padTop, 0, padTop + graphH);
  gradient.addColorStop(0, 'rgba(74, 222, 128, 0.28)');
  gradient.addColorStop(1, 'rgba(74, 222, 128, 0.0)');

  ctx.beginPath();
  ctx.moveTo(points[0].x, padTop + graphH);
  ctx.lineTo(points[0].x, points[0].y);
  traceSmooth();
  ctx.lineTo(points[points.length - 1].x, padTop + graphH);
  ctx.closePath();
  ctx.fillStyle = gradient;
  ctx.fill();

  // Stroke the smooth curve
  ctx.beginPath();
  ctx.moveTo(points[0].x, points[0].y);
  traceSmooth();
  ctx.strokeStyle = lineColor;
  ctx.lineWidth = 2;
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';
  ctx.stroke();

  const activeIdx = state.activeIndex;

  // Vertical dashed scrub guide on walked point
  if (activeIdx >= 0 && activeIdx < points.length) {
    const ap = points[activeIdx];
    ctx.save();
    ctx.beginPath();
    ctx.setLineDash([3, 3]);
    ctx.moveTo(ap.x, padTop);
    ctx.lineTo(ap.x, padTop + graphH);
    ctx.strokeStyle = crosshair;
    ctx.lineWidth = 1.2;
    ctx.stroke();
    ctx.restore();
  }

  // Data dots and non-overlapping X-axis date labels
  ctx.textBaseline = 'top';
  const minLabelGap = state.mode === 'hourly' ? 64 : 46;
  const labelStride = stepX > 0 ? Math.max(1, Math.ceil(minLabelGap / stepX)) : 1;
  const lastX = points[points.length - 1].x;
  let lastLabelX = -Infinity;

  for (let i = 0; i < points.length; i++) {
    const p = points[i];
    const isActive = i === activeIdx;
    if (isActive) {
      ctx.beginPath();
      ctx.arc(p.x, p.y, 8, 0, 2 * Math.PI);
      ctx.fillStyle = 'rgba(74, 222, 128, 0.22)';
      ctx.fill();

      ctx.beginPath();
      ctx.arc(p.x, p.y, 4, 0, 2 * Math.PI);
      ctx.fillStyle = '#4ade80';
      ctx.fill();
      ctx.lineWidth = 1.8;
      ctx.strokeStyle = '#ffffff';
      ctx.stroke();
    } else if (points.length <= 24 || i === 0 || i === points.length - 1 || series[i].value > 0) {
      ctx.beginPath();
      ctx.arc(p.x, p.y, 2.5, 0, 2 * Math.PI);
      ctx.fillStyle = dotFill;
      ctx.fill();
      ctx.lineWidth = 1.5;
      ctx.strokeStyle = lineColor;
      ctx.stroke();
    }

    const isLast = i === points.length - 1;
    const isCandidate = i === 0 || isLast || (i % labelStride === 0 && (lastX - p.x) >= minLabelGap);
    if (isCandidate && (isLast || (p.x - lastLabelX) >= minLabelGap)) {
      ctx.textAlign = isLast ? 'right' : 'center';
      ctx.fillStyle = isActive ? '#4ade80' : axis;
      ctx.font = isActive ? '600 10px Inter, sans-serif' : '10px Inter, sans-serif';
      ctx.fillText(series[i].axisLabel, p.x, padTop + graphH + 7);
      lastLabelX = p.x;
    }
  }

  // Crisp single-row floating tooltip using GPU translate3d
  if (activeIdx >= 0 && activeIdx < series.length) {
    const item = series[activeIdx];
    const ap = points[activeIdx];
    chrome.tooltip.innerHTML = `<div class="ug-tip-row"><span class="ug-tip-dot"></span><span class="ug-tip-date">${escapeHtml(item.fullLabel)}</span><span class="ug-tip-val">${escapeHtml(formatBytes(item.value))}</span></div>`;
    chrome.tooltip.classList.add('visible');

    const tipW = chrome.tooltip.offsetWidth || 120;
    const tipH = chrome.tooltip.offsetHeight || 28;
    const left = Math.round(Math.max(6, Math.min(w - tipW - 6, ap.x - tipW / 2)));
    let top = Math.round(ap.y - tipH - 10);
    if (top < 4) top = Math.round(Math.min(h - tipH - 4, ap.y + 12));
    chrome.tooltip.style.transform = `translate3d(${left}px, ${top}px, 0)`;
  } else {
    chrome.tooltip.classList.remove('visible');
  }
}

export function resetUsageGraphInteraction(canvas) {
  if (!canvas || !canvas._ugState) return;
  canvas._ugState.activeIndex = -1;
  canvas._ugState.pinnedIndex = -1;
  canvas._ugState.isDragging = false;
  canvas._ugState.dataDirty = true;
  if (canvas._ugChrome) {
    canvas._ugChrome.tooltip.classList.remove('visible');
    canvas._ugChrome.stage.classList.remove('is-dragging');
  }
}

export function renderDailyUsageGraph(canvas, dailyUsage, hourlyUsage = {}) {
  if (!canvas) return;
  const chrome = ensureUsageGraphChrome(canvas);
  if (!chrome || !canvas._ugState) return;
  canvas._ugState.dailyUsage = dailyUsage || {};
  canvas._ugState.hourlyUsage = hourlyUsage || {};
  canvas._ugState.dataDirty = true;
  paintUsageGraph(canvas);
}

export function drawStatsGraph(dailyUsage, hourlyUsage) {
  renderDailyUsageGraph(document.getElementById('stats-canvas'), dailyUsage, hourlyUsage);
}

export async function saveCollapsedGroupsToSettings() {
  try {
    localStorage.setItem('vxray_collapsed_groups', JSON.stringify(S.collapsedGroups));
  } catch (e) {}
}

export function loadCollapsedGroupsFromSettings() {
  try {
    const saved = localStorage.getItem('vxray_collapsed_groups');
    if (saved) {
      const parsed = JSON.parse(saved);
      Object.assign(S.collapsedGroups, parsed);
    }
  } catch (e) {}
}

export function scheduleNextSubscriptionSweep() {
  if (S.autoUpdateTimer) clearInterval(S.autoUpdateTimer);
  // A 10-minute sweep is the resolution floor: anything finer would hammer a provider for a
  // 1h subscription that is already due, and the stored intervals are all an hour or more.
  S.autoUpdateTimer = setInterval(refreshDueSubscriptions, 10 * 60 * 1000);
  // The first check runs immediately rather than after the whole interval, so a launch that
  // missed a scheduled refresh while closed does not wait an arbitrary extra 10 minutes.
  refreshDueSubscriptions();
}

export async function refreshDueSubscriptions() {
  try {
    const settings = await invoke('get_startup_settings');
    if (!settings || !settings.auto_update_subs) return;

    const subsRaw = await invoke('get_subscriptions');
    const subs = typeof subsRaw === 'string' ? JSON.parse(subsRaw) : subsRaw;
    if (!Array.isArray(subs)) return;

    const now = Date.now();
    for (const sub of subs) {
      if (typeof sub === 'string') continue;
      if (sub.auto_update === false || !sub.url || sub.url === 'manual') continue;

      const hours = Number(sub.update_interval) > 0 ? Number(sub.update_interval) : 24;
      const due = subDueTimes.get(sub.url);
      if (due !== undefined && due > now) continue;

      subDueTimes.set(sub.url, now + hours * 60 * 60 * 1000);
      try {
        await invoke('update_subscription', { url: sub.url });
        await refreshServerList();
        await refreshSubscriptions();
      } catch (e) {
        console.error('Failed to auto-update ' + sub.url + ': ' + e);
      }
    }
  } catch (e) { console.error(e); }
}

export function openImportModal() {
  const modal = document.getElementById('import-modal');
  if (modal) modal.style.display = 'flex';
  
  const textarea = document.getElementById('txt-import-content');
  const banner = document.getElementById('import-status-banner');
  if (banner) {
    banner.style.display = 'none';
    banner.textContent = '';
  }
  
  if (textarea) {
    textarea.focus();
    updateImportPreview();
  }
}

export function closeImportModal() {
  const modal = document.getElementById('import-modal');
  if (modal) modal.style.display = 'none';
  const banner = document.getElementById('import-status-banner');
  if (banner) banner.style.display = 'none';
}

export function clearImportText() {
  const textarea = document.getElementById('txt-import-content');
  if (textarea) {
    textarea.value = '';
    textarea.focus();
  }
  updateImportPreview();
}

export async function pasteFromClipboard() {
  try {
    let text = '';
    try {
      text = await invoke('read_from_clipboard');
    } catch (_) {
      text = await navigator.clipboard.readText();
    }
    if (text) {
      const textarea = document.getElementById('txt-import-content');
      if (textarea) {
        if (textarea.value.trim().length > 0) {
          textarea.value = textarea.value.trim() + '\n\n' + text.trim();
        } else {
          textarea.value = text.trim();
        }
        textarea.focus();
        updateImportPreview();
      }
    }
  } catch (err) {
    console.warn('Clipboard read error:', err);
  }
}

export async function parseImportContent(rawText) {
  if (!rawText) return { servers: [], subscriptions: [] };
  let text = rawText.trim();

  // Try decoding base64 content if the block is pure base64 (e.g. copied from telegram)
  const compact = text.replace(/\s+/g, '');
  if (/^[A-Za-z0-9+/=]{40,}$/.test(compact)) {
    try {
      const decoded = atob(compact);
      if (decoded.includes('://')) {
        text = decoded;
      }
    } catch (e) {}
  }

  if (text.startsWith('[')) {
    try {
      const links = await invoke('xray_configs_to_links', { text });
      if (links.length) {
        return { servers: links, subscriptions: [] };
      }
    } catch (e) {}
  }

  const lines = text.split(/[\r\n]+/);
  const serverSet = new Set();
  const subSet = new Set();

  for (let line of lines) {
    const trimmedLine = line.trim();
    if (!trimmedLine) continue;

    // Handle multiple tokens/links on a single line separated by whitespace
    const tokens = trimmedLine.split(/\s+/);
    for (const token of tokens) {
      const t = token.trim();
      if (!t) continue;

      const isProxy = PROXY_PREFIXES.some(p => t.toLowerCase().startsWith(p));
      if (isProxy) {
        serverSet.add(t);
      } else if (t.startsWith('http://') || t.startsWith('https://')) {
        subSet.add(t);
      }
    }
  }

  return {
    servers: Array.from(serverSet),
    subscriptions: Array.from(subSet)
  };
}

export async function updateImportPreview() {
  const textarea = document.getElementById('txt-import-content');
  const badge = document.getElementById('import-preview-badge');
  const btn = document.getElementById('btn-do-import');
  if (!textarea || !badge || !btn) return;

  const { servers, subscriptions } = await parseImportContent(textarea.value);
  const total = servers.length + subscriptions.length;

  if (total === 0) {
    badge.className = 'import-preview-badge';
    badge.textContent = t('import.waiting');
    btn.disabled = true;
    btn.textContent = t('import.import');
  } else {
    badge.className = 'import-preview-badge has-items';
    const parts = [];
    if (servers.length > 0) parts.push(t('common.servers_n', null, {count: servers.length, n: servers.length}));
    if (subscriptions.length > 0) parts.push(t('common.subscriptions_n', null, {count: subscriptions.length, n: subscriptions.length}));
    badge.textContent = t('import.recognized', null, {parts: parts.join(', ')});
    btn.disabled = false;
    btn.textContent = t('import.import_count', null, {count: total, n: total});
  }
}

export async function executeBatchImport() {
  const textarea = document.getElementById('txt-import-content');
  const btn = document.getElementById('btn-do-import');
  const banner = document.getElementById('import-status-banner');
  if (!textarea || !btn) return;

  const { servers, subscriptions } = await parseImportContent(textarea.value);
  const total = servers.length + subscriptions.length;
  if (total === 0) return;

  btn.disabled = true;
  btn.textContent = t('import.importing');

  if (banner) {
    banner.style.display = 'flex';
    banner.style.background = 'var(--ov-008)';
    banner.style.color = 'var(--text-strong)';
    banner.style.border = '1px solid var(--ov-015)';
    banner.textContent = t('import.processing', null, {n: total});
  }

  let importedServers = 0;
  let importedSubs = 0;
  const errors = [];

  try {
    // 1. Import manual servers in batch
    if (servers.length > 0) {
      try {
        importedServers = await invoke('add_servers', { links: servers });
      } catch (e) {
        console.error('Failed to add servers in batch, falling back to sequential:', e);
        for (const s of servers) {
          try {
            await invoke('add_server', { link: s });
            importedServers++;
          } catch (err) {
            errors.push(err);
          }
        }
      }
    }

    // 2. Import subscriptions and immediately update them
    if (subscriptions.length > 0) {
      for (const subUrl of subscriptions) {
        try {
          await invoke('update_subscription', { url: subUrl });
          await invoke('add_subscription', { url: subUrl });
          importedSubs++;
        } catch (e) {
          console.error(`Failed to add/update subscription ${subUrl}:`, e);
          log(t('log.update_failed', null, { err: e }));
          errors.push(e);
        }
      }
    }

    // 3. Refresh UI
    await refreshServerList();
    await refreshSubscriptions();

    if (importedServers === 0 && importedSubs === 0 && errors.length > 0) {
      throw errors[0];
    }

    if (banner) {
      if (errors.length > 0) {
        banner.style.background = 'rgba(251, 191, 36, 0.15)';
        banner.style.color = '#fbbf24';
        banner.style.border = '1px solid rgba(251, 191, 36, 0.3)';
      } else {
        banner.style.background = 'rgba(74, 222, 128, 0.15)';
        banner.style.color = '#4ade80';
        banner.style.border = '1px solid rgba(74, 222, 128, 0.3)';
      }
      const msgParts = [];
      if (importedServers > 0) msgParts.push(t('common.servers_n', null, {count: importedServers, n: importedServers}));
      if (importedSubs > 0) msgParts.push(t('common.subscriptions_n', null, {count: importedSubs, n: importedSubs}));
      banner.textContent = t('import.success', null, {parts: msgParts.join(t('import.and'))});
    }

    // Auto-close after brief delay
    setTimeout(() => {
      closeImportModal();
      textarea.value = '';
      updateImportPreview();
      // If only subscriptions were added, switch to Subscriptions tab; otherwise Server tab
      if (importedServers > 0) {
        switchTab(0);
      } else if (importedSubs > 0) {
        switchTab(1);
      }
    }, 1200);

  } catch (err) {
    console.error('Batch import failed:', err);
    if (banner) {
      banner.style.background = 'rgba(248, 113, 113, 0.15)';
      banner.style.color = '#f87171';
      banner.style.border = '1px solid rgba(248, 113, 113, 0.3)';
      banner.textContent = t('import.failed', null, {err: String(err)});
    }
    btn.disabled = false;
    btn.textContent = t('import.try_again');
  }
}
