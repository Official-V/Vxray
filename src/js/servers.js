// servers domain module (native ES module, split from legacy app.js).
import { PROXY_PREFIXES, S, invoke, serverList } from './state.js';
import { toggleConnection, updateConnectBtnText } from './connection.js';
import { switchTab } from './dash.js';
import { isElementLoading, pingGroup, pingSingleItem, tcpPingGroup, updateLatencyDisplay } from './latency.js';
import { deleteSubscription, executeBatchImport, openEditSubModal, openImportModal, openStatsModal, parseImportContent, refreshSubscriptions, saveCollapsedGroupsToSettings, togglePinSubscription, updateImportPreview, updateSingleSubscription } from './subscriptions.js';
import { copyToClipboard, log } from './support.js';
import { computeExpireInfo, emojiToCountryCode, escapeHtml, extractFlagEmoji, formatBytes, hashCode } from './utils.js';

export async function refreshServerList() {
  try {
    const rawData = await invoke('get_servers');
    serverList.innerHTML = '';
    const parsed = typeof rawData === 'string' ? JSON.parse(rawData) : rawData;

    let groupsMap = {};
    let pinnedList = [];
    let orderList = [];

    if (parsed.groups) {
      groupsMap = parsed.groups;
      pinnedList = parsed.pinned || [];
      orderList = parsed.order || [];
    } else {
      groupsMap = parsed;
    }

    const groupEntries = Object.entries(groupsMap);

    // Sort entries: manual first, then pinned, then ordered/default
    groupEntries.sort(([keyA], [keyB]) => {
      if (keyA === 'manual') return -1;
      if (keyB === 'manual') return 1;

      const isPinnedA = pinnedList.includes(keyA);
      const isPinnedB = pinnedList.includes(keyB);

      if (isPinnedA && !isPinnedB) return -1;
      if (!isPinnedA && isPinnedB) return 1;

      const idxA = orderList.indexOf(keyA);
      const idxB = orderList.indexOf(keyB);

      if (idxA !== -1 && idxB !== -1) return idxA - idxB;
      if (idxA !== -1) return -1;
      if (idxB !== -1) return 1;
      return 0;
    });

    for (const [groupKey, groupData] of groupEntries) {
      const servers = groupData.servers || [];
      const isCollapsed = S.collapsedGroups[groupKey] || false;
      const isPinned = pinnedList.includes(groupKey);

      // Group container
      const groupEl = document.createElement('div');
      groupEl.className = 'sub-group' + (isCollapsed ? ' collapsed' : '') + (isPinned ? ' is-pinned' : '');
      groupEl.dataset.groupKey = groupKey;

      // Group header
      const header = document.createElement('div');
      header.className = 'group-header';
      header.draggable = true;

      let currentGhost = null;

      // Drag and drop event listeners
      header.addEventListener('dragstart', (e) => {
        if (e.target.closest('.group-dropdown-menu') || e.target.closest('.group-action-btn')) {
          e.preventDefault();
          return;
        }

        // Clear any accidental text selection so browser doesn't snapshot multi-line selections
        if (window.getSelection) {
          window.getSelection().removeAllRanges();
        }

        S.isDraggingGroup = true;
        S.draggedGroupKey = groupKey;

        // Create a crisp, single-item drag preview pill
        const ghost = document.createElement('div');
        ghost.className = 'drag-ghost-pill';

        const displayName = groupData.name || 'Subscription';
        const serverCount = servers.length;

        const iconSvg = groupKey === 'manual'
          ? '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="2" y="2" width="20" height="8" rx="4" ry="4"></rect><rect x="2" y="14" width="20" height="8" rx="4" ry="4"></rect><line x1="6" y1="6" x2="6.01" y2="6"></line><line x1="6" y1="18" x2="6.01" y2="18"></line></svg>'
          : '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"></path><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"></path></svg>';

        ghost.innerHTML = `
          <div class="ghost-icon">${iconSvg}</div>
          <span class="ghost-title">${escapeHtml(displayName)}</span>
          ${isPinned ? '<span class="ghost-pin"><svg width="11" height="11" viewBox="0 0 24 24" fill="currentColor"><path d="M16 12V4H17V2H7V4H8V12L6 14V16H11V22H13V16H18V14L16 12Z"/></svg></span>' : ''}
          <span class="ghost-badge">${serverCount}</span>
        `;

        document.body.appendChild(ghost);
        currentGhost = ghost;

        // Position drag preview neatly under the mouse pointer
        e.dataTransfer.setDragImage(ghost, 24, 22);

        setTimeout(() => {
          if (ghost.parentNode) ghost.remove();
        }, 50);

        // Defer adding the class so the browser captures the original look for the drag image
        setTimeout(() => {
          groupEl.classList.add('dragging');
        }, 0);
        e.dataTransfer.effectAllowed = 'move';
        e.dataTransfer.setData('text/plain', groupKey);
      });

      header.addEventListener('dragend', () => {
        if (currentGhost && currentGhost.parentNode) {
          currentGhost.remove();
          currentGhost = null;
        }
        groupEl.classList.remove('dragging');
        document.querySelectorAll('.sub-group').forEach(el => {
          el.classList.remove('drag-target-above', 'drag-target-below');
        });
        setTimeout(() => {
          S.isDraggingGroup = false;
          S.draggedGroupKey = null;
        }, 100);
      });

      // Handle drop targets on groupEl to allow dropping anywhere in the group
      groupEl.addEventListener('dragenter', (e) => {
        if (!S.draggedGroupKey) return;
        e.preventDefault(); // Necessary for allowing drop
      });

      groupEl.addEventListener('dragover', (e) => {
        if (!S.draggedGroupKey) return;
        e.preventDefault(); // ALWAYS prevent default so the cross cursor disappears
        e.dataTransfer.dropEffect = 'move';

        if (S.draggedGroupKey === groupKey) return; // Don't draw blue lines over itself

        const rect = groupEl.getBoundingClientRect();
        const midpoint = rect.top + rect.height / 2;

        // Clear all previous targets
        document.querySelectorAll('.sub-group').forEach(el => {
          el.classList.remove('drag-target-above', 'drag-target-below');
        });

        if (e.clientY < midpoint) {
          groupEl.classList.add('drag-target-above');
        } else {
          groupEl.classList.add('drag-target-below');
        }
      });

      groupEl.addEventListener('dragleave', (e) => {
        // Prevent flickering by ensuring we actually left the group element
        if (!groupEl.contains(e.relatedTarget)) {
          groupEl.classList.remove('drag-target-above', 'drag-target-below');
        }
      });

      groupEl.addEventListener('drop', async (e) => {
        e.preventDefault();
        groupEl.classList.remove('drag-target-above', 'drag-target-below');

        if (!S.draggedGroupKey || S.draggedGroupKey === groupKey) return;

        const rect = groupEl.getBoundingClientRect();
        const midpoint = rect.top + rect.height / 2;
        const placeBefore = e.clientY < midpoint;

        // Find the dragged element securely without querySelector
        const draggedEl = Array.from(serverList.querySelectorAll('.sub-group'))
          .find(el => el.dataset.groupKey === S.draggedGroupKey);
          
        if (draggedEl && groupEl !== draggedEl) {
          if (placeBefore) {
            serverList.insertBefore(draggedEl, groupEl);
          } else {
            serverList.insertBefore(draggedEl, groupEl.nextSibling);
          }

          const newOrder = Array.from(serverList.querySelectorAll('.sub-group'))
            .map(el => el.dataset.groupKey);

          try {
            // Rust command parameter is `urls`
            await invoke('save_subscription_order', { urls: newOrder });
          } catch (_) {}
        }
      });

      // Chevron
      const chevron = document.createElement('span');
      chevron.className = 'group-chevron';
      chevron.innerHTML = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="6 9 12 15 18 9"></polyline></svg>';

      // Name
      const nameEl = document.createElement('span');
      nameEl.className = 'group-name';
      // The manual group's stored name is an English sentinel; map it at render time so
      // the header follows the interface language without touching what is persisted.
      nameEl.textContent = groupKey === 'manual'
        ? t('subs.manual_name')
        : (groupData.name || t('server.unknown_group'));

      if (isPinned) {
        const pinBadge = document.createElement('span');
        pinBadge.className = 'group-pin-badge';
        pinBadge.title = t('group.pin_to_top');
        pinBadge.innerHTML = '<svg width="12" height="12" viewBox="0 0 24 24" fill="currentColor"><path d="M16 12V4H17V2H7V4H8V12L6 14V16H11V22H13V16H18V14L16 12Z"/></svg>';
        nameEl.appendChild(pinBadge);
      }

      // Count badge
      const countEl = document.createElement('span');
      countEl.className = 'group-count';
      countEl.textContent = servers.length;

      // Actions
      const actionsEl = document.createElement('div');
      actionsEl.className = 'group-actions';

      // Hover-visible ping button on the header (available for both manual & subscription groups)
      const hoverPingBtn = document.createElement('button');
      hoverPingBtn.className = 'group-action-btn ping-all-btn';
      hoverPingBtn.title = t('group.test_latency');
      hoverPingBtn.innerHTML = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.55a11 11 0 0 1 14.08 0"></path><path d="M1.42 9a16 16 0 0 1 21.16 0"></path><path d="M8.53 16.11a6 6 0 0 1 6.95 0"></path><line x1="12" y1="20" x2="12.01" y2="20"></line></svg>';
      let groupPingActive = false;
      hoverPingBtn.addEventListener('click', async (e) => {
        e.stopPropagation();
        if (groupPingActive) {
          // Stop
          S.shouldStopTesting = true;
          invoke('cancel_latency_tests').catch(()=>{});
          hoverPingBtn.title = t('group.test_latency');
          hoverPingBtn.innerHTML = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.55a11 11 0 0 1 14.08 0"></path><path d="M1.42 9a16 16 0 0 1 21.16 0"></path><path d="M8.53 16.11a6 6 0 0 1 6.95 0"></path><line x1="12" y1="20" x2="12.01" y2="20"></line></svg>';
          groupPingActive = false;
          
          const gEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
          if (gEl) {
            gEl.querySelectorAll('.server-latency').forEach(latEl => {
              if (isElementLoading(latEl) || latEl.textContent === '...' || latEl.textContent === 'Testing...') {
                updateLatencyDisplay(latEl, '');
              }
            });
          }
          return;
        }
        groupPingActive = true;
        hoverPingBtn.title = t('group.stop');
        hoverPingBtn.innerHTML = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="6" y="6" width="12" height="12"></rect></svg>';
        await pingGroup(groupKey);
        hoverPingBtn.title = t('group.test_latency');
        hoverPingBtn.innerHTML = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.55a11 11 0 0 1 14.08 0"></path><path d="M1.42 9a16 16 0 0 1 21.16 0"></path><path d="M8.53 16.11a6 6 0 0 1 6.95 0"></path><line x1="12" y1="20" x2="12.01" y2="20"></line></svg>';
        groupPingActive = false;
      });

      const optionsBtn = document.createElement('button');
      optionsBtn.className = 'group-action-btn';
      optionsBtn.title = t('group.options');
      optionsBtn.innerHTML = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="1.5"></circle><circle cx="19" cy="12" r="1.5"></circle><circle cx="5" cy="12" r="1.5"></circle></svg>';

      const dropdownMenu = document.createElement('div');
      dropdownMenu.className = 'group-dropdown-menu';

      // View Statistic (Both)
      const statsItem = document.createElement('button');
      statsItem.className = 'dropdown-item';
      statsItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 20V10M12 20V4M6 20v-6"></path></svg> ' + t('group.menu.view_stats');
      statsItem.addEventListener('click', (e) => {
        e.stopPropagation();
        dropdownMenu.classList.remove('show');
        openStatsModal(groupKey, true, groupKey === 'manual' ? t('subs.manual_name') : (groupData.name || groupKey), groupData);
      });

      // Pin/Unpin Item (Both)
      const pinItem = document.createElement('button');
      pinItem.className = 'dropdown-item';
      pinItem.innerHTML = isPinned
        ? '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="2" y1="2" x2="22" y2="22"></line><path d="M12 17v5M9 9l-3 3v3h12v-3l-3-3M15 4a2 2 0 0 1 2 2v2H7V6a2 2 0 0 1 2-2h6z"></path></svg> ' + t('group.menu.unpin')
        : '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 17v5M9 9l-3 3v3h12v-3l-3-3M15 4a2 2 0 0 1 2 2v2H7V6a2 2 0 0 1 2-2h6z"></path></svg> ' + t('group.menu.pin');

      pinItem.addEventListener('click', (e) => {
        e.stopPropagation();
        dropdownMenu.classList.remove('show');
        togglePinSubscription(groupKey);
      });

      if (groupKey === 'manual') {
        // TCP ping test for every manually added server
        const tcpPingItem = document.createElement('button');
        tcpPingItem.className = 'dropdown-item';
        tcpPingItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12h-4l-3 9L9 3l-3 9H2"></path></svg> ' + t('group.menu.tcp_ping');
        tcpPingItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          tcpPingGroup(groupKey);
        });

        // Clear all manual servers
        const deleteItem = document.createElement('button');
        deleteItem.className = 'dropdown-item delete';
        deleteItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg> ' + t('group.menu.delete_all_servers');
        deleteItem.addEventListener('click', async (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          try {
            await invoke('clear_manual_servers');
            log(t('log.manual_deleted'));
            await refreshServerList();
          } catch (err) {
            log(t('log.clear_manual_failed', null, {err: err}));
          }
        });

        dropdownMenu.appendChild(statsItem);
        dropdownMenu.appendChild(pinItem);
        dropdownMenu.appendChild(tcpPingItem);
        dropdownMenu.appendChild(deleteItem);
      } else {
        // Edit Subscription
        const editItem = document.createElement('button');
        editItem.className = 'dropdown-item';
        editItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"></path><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"></path></svg> ' + t('common.edit');
        editItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          openEditSubModal(groupKey, groupData);
        });
        
        // Share Link
        const shareItem = document.createElement('button');
        shareItem.className = 'dropdown-item';
        shareItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="18" cy="5" r="3"></circle><circle cx="6" cy="12" r="3"></circle><circle cx="18" cy="19" r="3"></circle><line x1="8.59" y1="13.51" x2="15.42" y2="17.49"></line><line x1="15.41" y1="6.51" x2="8.59" y2="10.49"></line></svg> ' + t('group.menu.share_link');
        shareItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          copyToClipboard(groupKey);
        });

        // Auto Update Toggle
        const autoUpdateItem = document.createElement('button');
        autoUpdateItem.className = 'dropdown-item';
        const isAutoUpdate = groupData.auto_update || false;
        autoUpdateItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><path d="M20.49 15A9 9 0 0 1 3.51 9 9 9 0 0 1 20.49 15z"></path></svg> ' + t('group.menu.auto_update') + ' <span class="toggle-badge' + (isAutoUpdate ? ' active' : '') + '">' + (isAutoUpdate ? t('common.on') : t('common.off')) + '</span>';
        autoUpdateItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          invoke('toggle_auto_update', { groupKey: groupKey, enabled: !isAutoUpdate }).then(() => refreshServerList()).catch(e => console.error(e));
        });

        const updateItem = document.createElement('button');
        updateItem.className = 'dropdown-item';
        updateItem.id = `group-update-${hashCode(groupKey)}`;
        updateItem.innerHTML = '<svg class="update-svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><polyline points="1 20 1 14 7 14"></polyline><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path></svg> ' + t('common.update');
        updateItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          updateSingleSubscription(groupKey);
        });

        const deleteItem = document.createElement('button');
        deleteItem.className = 'dropdown-item delete';
        deleteItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg> ' + t('common.delete');
        deleteItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          deleteSubscription(groupKey);
        });

        // TCP ping: raw reachability of every config, no core involved, so it can run while a
        // real-delay test is mid-flight without disturbing it.
        const tcpPingItem = document.createElement('button');
        tcpPingItem.className = 'dropdown-item';
        tcpPingItem.innerHTML = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 12h-4l-3 9L9 3l-3 9H2"></path></svg> ' + t('group.menu.tcp_ping');
        tcpPingItem.addEventListener('click', (e) => {
          e.stopPropagation();
          dropdownMenu.classList.remove('show');
          tcpPingGroup(groupKey);
        });

        dropdownMenu.appendChild(editItem);
        dropdownMenu.appendChild(statsItem);
        dropdownMenu.appendChild(shareItem);
        dropdownMenu.appendChild(autoUpdateItem);
        dropdownMenu.appendChild(pinItem);
        dropdownMenu.appendChild(updateItem);
        dropdownMenu.appendChild(tcpPingItem);
        dropdownMenu.appendChild(deleteItem);
      }

      optionsBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        document.querySelectorAll('.group-dropdown-menu.show').forEach(el => {
          if (el !== dropdownMenu) el.classList.remove('show');
        });
        dropdownMenu.classList.toggle('show');
      });

      actionsEl.appendChild(optionsBtn);
      header.appendChild(dropdownMenu);

      header.appendChild(chevron);
      const infoContainer = document.createElement('div');
      infoContainer.className = 'group-info';
      infoContainer.appendChild(nameEl);
      header.appendChild(infoContainer);

      

      

      const hasDataQuota = groupKey !== 'manual' && groupData.total && groupData.total > 0;
      const hasExpireQuota = groupKey !== 'manual' && groupData.expire && groupData.expire > 0;

      if (hasDataQuota || hasExpireQuota) {
        const cluster = document.createElement('div');
        cluster.className = 'group-quota-cluster';
        const popoverSegments = [];

        if (hasDataQuota) {
          const used = (groupData.upload || 0) + (groupData.download || 0);
          const remaining = Math.max(0, groupData.total - used);
          const remainingPct = Math.max(0, Math.min(100, Math.round((remaining / groupData.total) * 100)));
          const colorClass = remainingPct <= 20 ? 'critical' : remainingPct <= 50 ? 'warning' : 'success';
          popoverSegments.push(
            `<span class="gq-seg"><span class="gq-dot ${colorClass}"></span><span class="gq-val">${escapeHtml(formatBytes(remaining))} / ${escapeHtml(formatBytes(groupData.total))}</span></span>`
          );

          const svg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
          svg.setAttribute('viewBox', '-4 -4 44 44');
          svg.setAttribute('class', 'circular-chart');

          const pathBg = document.createElementNS('http://www.w3.org/2000/svg', 'path');
          pathBg.setAttribute('class', 'circle-bg');
          pathBg.setAttribute('d', 'M18 2.0845 a 15.9155 15.9155 0 0 1 0 31.831 a 15.9155 15.9155 0 0 1 0 -31.831');

          const pathFill = document.createElementNS('http://www.w3.org/2000/svg', 'path');
          pathFill.setAttribute('class', 'circle-fill ' + colorClass);
          pathFill.setAttribute('stroke-dasharray', remainingPct + ', 100');
          pathFill.setAttribute('d', 'M18 2.0845 a 15.9155 15.9155 0 0 1 0 31.831 a 15.9155 15.9155 0 0 1 0 -31.831');

          svg.appendChild(pathBg);
          svg.appendChild(pathFill);
          cluster.appendChild(svg);
        }

        if (hasExpireQuota) {
          const expInfo = computeExpireInfo(groupData.expire);
          const dateBadge = expInfo.expired ? '' : `<span class="gq-date">${escapeHtml(expInfo.dateStr)}</span>`;
          popoverSegments.push(
            `<span class="gq-seg"><span class="gq-dot ${expInfo.statusClass}"></span><span class="gq-val">${escapeHtml(expInfo.compactText)}</span>${dateBadge}</span>`
          );

          const tSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
          tSvg.setAttribute('viewBox', '-4 -4 44 44');
          tSvg.setAttribute('class', 'circular-chart');

          const tBg = document.createElementNS('http://www.w3.org/2000/svg', 'path');
          tBg.setAttribute('class', 'circle-bg');
          tBg.setAttribute('d', 'M18 2.0845 a 15.9155 15.9155 0 0 1 0 31.831 a 15.9155 15.9155 0 0 1 0 -31.831');

          const tFill = document.createElementNS('http://www.w3.org/2000/svg', 'path');
          tFill.setAttribute('class', 'circle-fill ' + expInfo.statusClass);
          tFill.setAttribute('stroke-dasharray', expInfo.pct + ', 100');
          tFill.setAttribute('d', 'M18 2.0845 a 15.9155 15.9155 0 0 1 0 31.831 a 15.9155 15.9155 0 0 1 0 -31.831');

          tSvg.appendChild(tBg);
          tSvg.appendChild(tFill);
          cluster.appendChild(tSvg);
        }

        const popover = document.createElement('div');
        popover.className = 'group-quota-popover';
        popover.innerHTML = popoverSegments.join('<span class="gq-sep">·</span>');
        cluster.appendChild(popover);

        header.appendChild(cluster);
      }

      header.appendChild(countEl);
      if (hoverPingBtn) { header.appendChild(hoverPingBtn); }
      header.appendChild(actionsEl);

      // Click header to toggle collapse
      header.addEventListener('click', (e) => {
        if (S.isDraggingGroup || S.isDraggingServer) return;
        S.collapsedGroups[groupKey] = !S.collapsedGroups[groupKey];
        groupEl.classList.toggle('collapsed');
        saveCollapsedGroupsToSettings();
      });

      groupEl.appendChild(header);

      // Subscription announcement drawer & interactive zabooneh (pull-tab)
      if (groupData.announcement && groupData.announcement.trim()) {
        groupEl.classList.add('has-announcement');

        const assembly = document.createElement('div');
        assembly.className = 'subscription-drawer-assembly';

        // Check if user previously opened it, otherwise default to closed
        const isDrawerOpen = S.announcementOpenGroups[groupKey] || false;

        // 1. Drawer body (slides down from behind the subscription header)
        const drawerBody = document.createElement('div');
        drawerBody.className = 'subscription-drawer-body' + (isDrawerOpen ? '' : ' is-closed');
        drawerBody.addEventListener('click', (e) => e.stopPropagation());

        const content = document.createElement('div');
        content.className = 'announcement-content';

        const textEl = document.createElement('span');
        textEl.className = 'announcement-text';
        textEl.setAttribute('dir', 'auto');
        textEl.textContent = groupData.announcement.trim();
        textEl.title = groupData.announcement.trim();

        content.appendChild(textEl);
        drawerBody.appendChild(content);

        // 2. Zabooneh (Tongue / pull-tab at bottom of the drawer)
        const zaboonehWrapper = document.createElement('div');
        zaboonehWrapper.className = 'subscription-zabooneh-wrapper';

        const zabooneh = document.createElement('button');
        zabooneh.className = 'subscription-zabooneh' + (isDrawerOpen ? ' tab-open' : '');
        zabooneh.title = t('common.toggle_announcement');
        zabooneh.innerHTML = `
          <span class="ann-tab-icon">
            <svg width="13" height="13" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round">
              <path d="M11 6a13 13 0 0 0 8.4-2.8A1 1 0 0 1 21 4v12a1 1 0 0 1-1.6.8A13 13 0 0 0 11 14H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z"></path>
              <path d="M6 14a12 12 0 0 0 2.4 7.2 2 2 0 0 0 3.2-2.4A8 8 0 0 1 10 14"></path>
              <line x1="8" y1="6" x2="8" y2="14"></line>
            </svg>
          </span>
          <span class="ann-tab-label">${t('common.announcement')}</span>
          <span class="ann-tab-chevron">
            <svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.5" stroke-linecap="round" stroke-linejoin="round">
              <polyline points="6 9 12 15 18 9"></polyline>
            </svg>
          </span>
        `;

        zabooneh.addEventListener('click', (e) => {
          e.stopPropagation();
          const willOpen = drawerBody.classList.contains('is-closed');
          if (willOpen) {
            drawerBody.classList.remove('is-closed');
            zabooneh.classList.add('tab-open');
            S.announcementOpenGroups[groupKey] = true;
          } else {
            drawerBody.classList.add('is-closed');
            zabooneh.classList.remove('tab-open');
            S.announcementOpenGroups[groupKey] = false;
          }
        });

        zaboonehWrapper.appendChild(zabooneh);
        assembly.appendChild(drawerBody);
        assembly.appendChild(zaboonehWrapper);
        groupEl.appendChild(assembly);
      }

      // Servers container
      const serversContainer = document.createElement('div');
      serversContainer.className = 'group-servers';

      serversContainer.addEventListener('dragenter', (e) => {
        if (S.isDraggingServer && S.draggedServerGroup === groupKey) e.preventDefault();
      });
      serversContainer.addEventListener('dragover', (e) => {
        if (S.isDraggingServer && S.draggedServerGroup === groupKey) {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
        }
      });

      for (const s of servers) {
        const item = createServerItem(s, groupKey);
        serversContainer.appendChild(item);
      }

      groupEl.appendChild(serversContainer);
      serverList.appendChild(groupEl);
    }

    // Add dragover to the server list container itself to prevent cross cursor in gaps.
    // refreshServerList re-runs on every pin, update, delete and language change, and a plain
    // addEventListener here would stack another pair on the persistent #server-list each time.
    // The handlers are idempotent so nothing visibly breaks, but the count grows without bound
    // for the lifetime of the window.
    if (!serverList.dataset.dragWired) {
      serverList.dataset.dragWired = '1';
      serverList.addEventListener('dragenter', (e) => {
        if (S.draggedGroupKey) e.preventDefault();
      });
      serverList.addEventListener('dragover', (e) => {
        if (S.draggedGroupKey) {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
        }
      });
    }

  } catch (e) {
    log(t('log.load_servers_failed', null, {err: e}));
  }
}

export function createServerItem(serverData, groupKey) {
  const link = serverData.link;
  const remark = serverData.remark || 'Server';
  const latency = serverData.latency;

  const item = document.createElement('div');
  item.className = 'server-item';
  item.dataset.link = link;
  item.dataset.group = groupKey;

  if (link === S.selectedServerLink) {
    item.classList.add('selected');
  }
  if (link === S.connectedServerLink) {
    if (S.consecutivePingFailures >= 4) {
      item.classList.add('timeout');
    } else if (S.isConnecting) {
      item.classList.add('processing');
    } else {
      item.classList.add('connected');
    }
  }

  // Flag
  const flagEl = document.createElement('div');
  flagEl.className = 'server-flag';
  const flagEmoji = extractFlagEmoji(remark);
  if (flagEmoji) {
    const code = emojiToCountryCode(flagEmoji);
    if (code) {
      const img = document.createElement('img');
      img.src = `https://flagcdn.com/w40/${code}.png`;
      img.alt = code;
      img.onerror = () => { flagEl.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="opacity:0.7"><circle cx="12" cy="12" r="10"></circle><line x1="2" y1="12" x2="22" y2="12"></line><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"></path></svg>'; };
      flagEl.appendChild(img);
    } else {
      flagEl.textContent = flagEmoji;
    }
  } else {
    flagEl.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="opacity:0.7"><circle cx="12" cy="12" r="10"></circle><line x1="2" y1="12" x2="22" y2="12"></line><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"></path></svg>';
  }

  // Name
  const nameEl = document.createElement('div');
  nameEl.className = 'server-name';
  let cleanName = remark
    .replace(/[\uD83C][\uDDE6-\uDDFF][\uD83C][\uDDE6-\uDDFF]/g, '')
    .replace(/[\uD83C][\uDF0D-\uDF10]/g, '')
    .trim()
    .replace(/^[A-Z]{2}\b\s*[-|:]?\s*(?=\S)/, '')
    .replace(/^[-|:]\s*/, '')
    .trim();
  nameEl.textContent = cleanName || 'Server';

  // Latency
  const latencyEl = document.createElement('div');
  latencyEl.className = 'server-latency';
  latencyEl.id = `latency-${hashCode(link)}`;
  updateLatencyDisplay(latencyEl, latency, { animate: false });

  // TCP ping lives in its own chip rather than as a second number in the one above. The two
  // measure different things -- reachability of the server versus speed of a request through
  // it -- and sharing an element would mean each test overwriting the other's result.
  const tcpLatencyEl = document.createElement('div');
  tcpLatencyEl.className = 'server-latency tcp';
  tcpLatencyEl.id = `tcp-latency-${hashCode(link)}`;

  // Action Buttons
  const actionsEl = document.createElement('div');
  actionsEl.className = 'server-actions';

  actionsEl.appendChild(makeActionBtn('<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 20V10M12 20V4M6 20v-6"></path></svg>', () => openStatsModal(link, false, cleanName || 'Server', null)));
  actionsEl.appendChild(makeActionBtn('<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M5 12.55a11 11 0 0 1 14.08 0"></path><path d="M1.42 9a16 16 0 0 1 21.16 0"></path><path d="M8.53 16.11a6 6 0 0 1 6.95 0"></path><line x1="12" y1="20" x2="12.01" y2="20"></line></svg>', () => pingSingleItem(link)));
  actionsEl.appendChild(makeActionBtn('<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><rect x="9" y="9" width="13" height="13" rx="3" ry="3"></rect><path d="M5 15H4a2 2 0 0 1-2-2V4a2 2 0 0 1 2-2h9a2 2 0 0 1 2 2v1"></path></svg>', async () => {
    await copyToClipboard(link);
    showServerCopiedFeedback(item);
    log(t('log.link_copied'));
  }));
  actionsEl.appendChild(makeActionBtn('<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M12 20h9"></path><path d="M16.5 3.5a2.121 2.121 0 0 1 3 3L7 19l-4 1 1-4L16.5 3.5z"></path></svg>', () => {
    openEditServerModal(groupKey, link);
  }));
  actionsEl.appendChild(makeActionBtn('<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>', () => deleteServer(groupKey, link), true));

  // Click to select
  item.addEventListener('click', (e) => {
    if (e.target.closest('.server-action-btn')) return;
    selectServer(link);
  });

  // Double-click mirrors the connect button: connect when idle, switch when already
  // connected elsewhere, disconnect when already on this one. Selecting first keeps the
  // two paths reading the same state, so this can never disagree with the button.
  item.addEventListener('dblclick', (e) => {
    if (e.target.closest('.server-action-btn')) return;
    e.preventDefault();
    selectServer(link);
    toggleConnection();
  });

  // Discoverability: the hint lives on the item rather than in the list header so it
  // survives re-render.
  item.title = t('server.double_click_hint');

  // Server Drag & Drop for playlist reordering
  let currentServerGhost = null;
  item.draggable = true;

  item.addEventListener('dragstart', (e) => {
    if (e.target.closest('.server-action-btn') || e.target.closest('.server-actions')) {
      e.preventDefault();
      return;
    }
    e.stopPropagation();

    if (window.getSelection) {
      window.getSelection().removeAllRanges();
    }

    S.isDraggingServer = true;
    S.draggedServerLink = link;
    S.draggedServerGroup = groupKey;

    // Create custom drag ghost for this single server
    const ghost = document.createElement('div');
    ghost.className = 'drag-ghost-server';
    
    const flagHtml = flagEl.innerHTML;
    const latencyText = latencyEl.textContent ? latencyEl.textContent.trim() : '';

    ghost.innerHTML = `
      <div class="ghost-flag">${flagHtml}</div>
      <span class="ghost-name">${escapeHtml(cleanName || 'Server')}</span>
      ${latencyText ? `<span class="ghost-latency">${escapeHtml(latencyText)}</span>` : ''}
    `;

    document.body.appendChild(ghost);
    currentServerGhost = ghost;

    e.dataTransfer.setDragImage(ghost, 20, 21);

    setTimeout(() => {
      if (ghost.parentNode) ghost.remove();
    }, 50);

    setTimeout(() => {
      item.classList.add('dragging');
    }, 0);

    e.dataTransfer.effectAllowed = 'move';
    e.dataTransfer.setData('text/plain', link);
  });

  item.addEventListener('dragend', () => {
    if (currentServerGhost && currentServerGhost.parentNode) {
      currentServerGhost.remove();
      currentServerGhost = null;
    }
    item.classList.remove('dragging');
    document.querySelectorAll('.server-item').forEach(el => {
      el.classList.remove('drag-target-above', 'drag-target-below');
    });
    setTimeout(() => {
      S.isDraggingServer = false;
      S.draggedServerLink = null;
      S.draggedServerGroup = null;
    }, 100);
  });

  item.addEventListener('dragover', (e) => {
    if (!S.isDraggingServer || S.draggedServerGroup !== groupKey) return;
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = 'move';

    if (S.draggedServerLink === link) return;

    const rect = item.getBoundingClientRect();
    const midpoint = rect.top + rect.height / 2;

    document.querySelectorAll('.server-item').forEach(el => {
      el.classList.remove('drag-target-above', 'drag-target-below');
    });

    if (e.clientY < midpoint) {
      item.classList.add('drag-target-above');
    } else {
      item.classList.add('drag-target-below');
    }
  });

  item.addEventListener('dragleave', (e) => {
    if (!item.contains(e.relatedTarget)) {
      item.classList.remove('drag-target-above', 'drag-target-below');
    }
  });

  item.addEventListener('drop', async (e) => {
    if (!S.isDraggingServer || S.draggedServerGroup !== groupKey || !S.draggedServerLink) return;
    e.preventDefault();
    e.stopPropagation();

    item.classList.remove('drag-target-above', 'drag-target-below');

    if (S.draggedServerLink === link) return;

    const container = item.closest('.group-servers');
    if (!container) return;

    const draggedEl = Array.from(container.querySelectorAll('.server-item'))
      .find(el => el.dataset.link === S.draggedServerLink);

    if (!draggedEl || draggedEl === item) return;

    const rect = item.getBoundingClientRect();
    const midpoint = rect.top + rect.height / 2;
    const placeBefore = e.clientY < midpoint;

    if (placeBefore) {
      container.insertBefore(draggedEl, item);
    } else {
      container.insertBefore(draggedEl, item.nextSibling);
    }

    const orderedLinks = Array.from(container.querySelectorAll('.server-item'))
      .map(el => el.dataset.link);

    try {
      await invoke('save_server_order', { groupKey, orderedLinks });
    } catch (err) {
      console.error('Failed to save server order:', err);
    }
  });

  item.appendChild(flagEl);
  item.appendChild(nameEl);
  item.appendChild(latencyEl);
  item.appendChild(tcpLatencyEl);
  item.appendChild(actionsEl);

  return item;
}

export function makeActionBtn(icon, callback, isDelete = false) {
  const btn = document.createElement('button');
  btn.className = 'server-action-btn' + (isDelete ? ' delete' : '');
  btn.innerHTML = icon;
  btn.addEventListener('click', (e) => {
    e.stopPropagation();
    callback();
  });
  return btn;
}

export function selectServer(link) {
  S.selectedServerLink = link;
  document.querySelectorAll('.server-item').forEach(el => {
    el.classList.toggle('selected', el.dataset.link === link);
    // Clear failed state when user interacts
    if (el.dataset.link !== S.connectedServerLink) {
      el.classList.remove('failed', 'processing');
    }
  });
  updateConnectBtnText();
}

export async function handleSmartAdd() {
  const input = document.getElementById('txt-input');
  const text = input.value.trim();
  if (!text) return;

  const isProxy = PROXY_PREFIXES.some(p => text.toLowerCase().startsWith(p));

  if (text.startsWith('http') && text.includes('://') && !isProxy) {
    // Subscription URL — fetch & validate before persisting so rejected/broken URLs don't create empty cards
    try {
      await invoke('update_subscription', { url: text });
      await invoke('add_subscription', { url: text });
      input.value = '';
      await refreshServerList();
      await refreshSubscriptions();
    } catch (e) {
      log(t('log.add_sub_failed', null, {err: e}));
    }
  } else if (text.includes('://')) {
    // Single server link
    try {
      await invoke('add_server', { link: text });
      input.value = '';
      await refreshServerList();
      switchTab(0);
    } catch (e) {
      log(t('log.add_server_failed', null, {err: e}));
    }
  } else {
    // Neither a subscription URL nor a server link. Falling through silently left the text in
    // the box and no message anywhere, which reads as the button having ignored the click.
    log(t('log.add_unrecognised'));
  }
}

export async function deleteServer(groupKey, link) {
  // Find server element and trigger Telegram-style deletion animation
  const itemEl = Array.from(document.querySelectorAll('.server-item')).find(el => el.dataset.link === link);
  if (itemEl) {
    itemEl.classList.add('deleting-telegram');
  }

  // Run backend delete in parallel
  const deletePromise = invoke('delete_server', { group: groupKey, link });

  // Wait for the collapse and dissolve animation to complete
  await new Promise(r => setTimeout(r, 340));

  try {
    await deletePromise;
    if (S.selectedServerLink === link) {
      S.selectedServerLink = null;
    }
    await refreshServerList();
  } catch (e) {
    log(t('log.delete_failed', null, {err: e}));
    await refreshServerList();
  }
}

export function showServerCopiedFeedback(itemOrLink) {
  let el = null;
  if (typeof itemOrLink === 'string') {
    el = Array.from(document.querySelectorAll('.server-item')).find(item => item.dataset.link === itemOrLink);
  } else if (itemOrLink instanceof HTMLElement) {
    el = itemOrLink.closest('.server-item') || itemOrLink;
  }
  if (!el) {
    el = document.querySelector('.server-item.selected');
  }
  if (!el) return;

  const nameEl = el.querySelector('.server-name');
  if (nameEl) {
    if (nameEl.dataset.isCopying === 'true') return;
    nameEl.dataset.isCopying = 'true';
    const origHtml = nameEl.innerHTML;
    const origText = nameEl.textContent;

    // Pure glowing animated typography (exact text "Copied Link", no capsule, no box, no checkmark)
    nameEl.innerHTML = `<span class="copied-link-text">${t('common.copied_link')}</span>`;

    setTimeout(() => {
      const textSpan = nameEl.querySelector('.copied-link-text');
      if (textSpan) {
        textSpan.classList.add('fade-out');
        setTimeout(() => {
          if (nameEl && nameEl.dataset.isCopying === 'true') {
            nameEl.innerHTML = origHtml || origText;
            nameEl.style.animation = 'fancyTextIn 0.2s cubic-bezier(0.16, 1, 0.3, 1) forwards';
            setTimeout(() => {
              if (nameEl) nameEl.style.animation = '';
              delete nameEl.dataset.isCopying;
            }, 210);
          }
        }, 190);
      } else {
        nameEl.innerHTML = origHtml || origText;
        delete nameEl.dataset.isCopying;
      }
    }, 1100);
  }
}

export async function triggerCopyShortcut() {
  let targetLink = S.selectedServerLink;
  let targetItem = null;
  if (!targetLink) {
    targetItem = document.querySelector('.server-item.selected');
    if (targetItem && targetItem.dataset.link) {
      targetLink = targetItem.dataset.link;
    }
  } else {
    targetItem = Array.from(document.querySelectorAll('.server-item')).find(el => el.dataset.link === targetLink);
  }

  if (targetLink) {
    await copyToClipboard(targetLink);
    showServerCopiedFeedback(targetItem || targetLink);
    log(t('log.link_copied'));
  } else {
    log(t('log.select_server_click'));
  }
}

export async function handleGlobalPasteShortcut() {
  try {
    let text = '';
    try {
      text = await invoke('read_from_clipboard');
    } catch (_) {
      text = await navigator.clipboard.readText();
    }
    if (!text || !text.trim()) {
      openImportModal();
      return;
    }

    const { servers, subscriptions } = await parseImportContent(text);
    openImportModal();
    const textarea = document.getElementById('txt-import-content');
    if (textarea) {
      textarea.value = text.trim();
      updateImportPreview();
    }

    if (servers.length > 0 || subscriptions.length > 0) {
      await executeBatchImport();
    }
  } catch (err) {
    console.warn('Clipboard read error on Ctrl+V:', err);
    openImportModal();
  }
}

export function parseVpnLink(link) {
  if (link.startsWith('vmess://')) {
    try {
      let b64 = link.substring(8).replace(/-/g, '+').replace(/_/g, '/');
      while (b64.length % 4) b64 += '=';
      const obj = JSON.parse(decodeURIComponent(escape(window.atob(b64))));
      return { type: 'vmess', remark: obj.ps || '', address: obj.add || '', port: obj.port || '', id: obj.id || '', sni: obj.sni || '', host: obj.host || '', orig: obj };
    } catch(e) {
      console.error('VMESS parse error:', e);
      return null;
    }
  }
  try {
    const idx = link.indexOf('://');
    if (idx === -1) return null;
    
    const type = link.substring(0, idx);
    let rest = link.substring(idx + 3);
    
    let remark = '';
    const hashIdx = rest.indexOf('#');
    if (hashIdx !== -1) {
        remark = decodeURIComponent(rest.substring(hashIdx + 1));
        rest = rest.substring(0, hashIdx);
    }
    
    let query = '';
    const queryIdx = rest.indexOf('?');
    if (queryIdx !== -1) {
        query = rest.substring(queryIdx + 1);
        rest = rest.substring(0, queryIdx);
    }
    
    let id = '';
    const atIdx = rest.indexOf('@');
    if (atIdx !== -1) {
        id = rest.substring(0, atIdx);
        rest = rest.substring(atIdx + 1);
    }
    
    let address = '';
    let port = '';
    const portIdx = rest.lastIndexOf(':');
    if (portIdx !== -1 && !rest.includes(']')) {
        address = rest.substring(0, portIdx);
        port = rest.substring(portIdx + 1);
    } else if (rest.includes(']:')) {
        const split = rest.split(']:');
        address = split[0] + ']';
        port = split[1];
    } else {
        address = rest;
    }
    
    const params = new URLSearchParams(query);
    const sni = params.get('sni') || '';
    const host = params.get('host') || '';
    
    return { type, remark, address, port, id, sni, host, params };
  } catch (e) {
    console.error('VPN parse error:', e);
    return null;
  }
}

export function stringifyVpnLink(parsed) {
  if (parsed.type === 'vmess') {
    const obj = { ...parsed.orig, ps: parsed.remark, add: parsed.address, port: String(parsed.port), id: parsed.id, sni: parsed.sni, host: parsed.host };
    return 'vmess://' + window.btoa(unescape(encodeURIComponent(JSON.stringify(obj))));
  }
  if (parsed.sni) parsed.params.set('sni', parsed.sni); else parsed.params.delete('sni');
  if (parsed.host) parsed.params.set('host', parsed.host); else parsed.params.delete('host');
  
  const qs = parsed.params.toString();
  const qStr = qs ? '?' + qs : '';
  const hashStr = parsed.remark ? '#' + encodeURIComponent(parsed.remark) : '';
  const idStr = parsed.id ? parsed.id + '@' : '';
  return `${parsed.type}://${idStr}${parsed.address}${parsed.port ? ':' + parsed.port : ''}${qStr}${hashStr}`;
}

export function openEditServerModal(groupKey, link) {
  try {
    S.currentEditServerGroup = groupKey;
    S.currentEditServerLink = link;
    
    const parsed = parseVpnLink(link);
    if (!parsed) {
      alert(t('dialog.edit_link_unsupported'));
      return;
    }
    S.currentEditServerParsed = parsed;
    
    if (!document.getElementById('edit-server-modal')) {
      alert(t('dialog.dev_modal_missing'));
      return;
    }
    
    document.getElementById('edit-svr-remark').value = parsed.remark || '';
    document.getElementById('edit-svr-address').value = parsed.address || '';
    document.getElementById('edit-svr-port').value = parsed.port || '';
    document.getElementById('edit-svr-id').value = parsed.id || '';
    document.getElementById('edit-svr-sni').value = parsed.sni || '';
    document.getElementById('edit-svr-host').value = parsed.host || '';
    
    document.getElementById('edit-server-modal').style.display = 'flex';
  } catch (e) {
    alert(t('dialog.crash', null, {msg: e.message, stack: e.stack}));
  }
}

export function closeEditServerModal() {
  const modal = document.getElementById('edit-server-modal');
  if (modal) modal.style.display = 'none';
}

export async function saveServerEdits() {
  if (!S.currentEditServerParsed) return;
  
  const oldRemark = S.currentEditServerParsed.remark;
  let newRemark = document.getElementById('edit-svr-remark').value.trim();
  
  const oldFlag = extractFlagEmoji(oldRemark || '');
  const newFlag = extractFlagEmoji(newRemark);
  if (oldFlag && !newFlag) {
    newRemark = oldFlag + ' ' + newRemark;
  }
  
  S.currentEditServerParsed.remark = newRemark;
  S.currentEditServerParsed.address = document.getElementById('edit-svr-address').value.trim();
  S.currentEditServerParsed.port = document.getElementById('edit-svr-port').value.trim();
  S.currentEditServerParsed.id = document.getElementById('edit-svr-id').value.trim();
  S.currentEditServerParsed.sni = document.getElementById('edit-svr-sni').value.trim();
  S.currentEditServerParsed.host = document.getElementById('edit-svr-host').value.trim();
  
  const newLink = stringifyVpnLink(S.currentEditServerParsed);
  
  if (newLink === S.currentEditServerLink) {
    closeEditServerModal();
    return;
  }
  
  try {
    await invoke('edit_server', {
      group: S.currentEditServerGroup,
      oldLink: S.currentEditServerLink,
      newLink: newLink
    });
    
    // Update connected link if we were connected to it!
    if (S.connectedServerLink === S.currentEditServerLink) {
       S.connectedServerLink = newLink;
    }
    if (S.selectedServerLink === S.currentEditServerLink) {
       S.selectedServerLink = newLink;
    }
    
    log(t('log.server_updated'));
    closeEditServerModal();
    await refreshServerList(); // Refresh UI
  } catch (e) {
    log(t('log.edit_server_failed', null, {err: e}));
  }
}
