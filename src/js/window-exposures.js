// window-exposures domain module (native ES module, split from legacy app.js).
import { S } from './state.js';
import { updateConnectBtnText } from './connection.js';
import { triggerPingTestShortcut, updateSmartDash } from './dash.js';
import { closeHelp, showHelp, switchHelpLang } from './help.js';
import { browseExecutable, handleAddProcessRule, handleDeleteRoutingRule, refreshRoutingRules, switchRoutingSubTab, switchRoutingTab } from './routing.js';
import { closeEditServerModal, handleGlobalPasteShortcut, handleSmartAdd, refreshServerList, saveServerEdits, showServerCopiedFeedback, triggerCopyShortcut } from './servers.js';
import { switchSettingsTab } from './settings.js';
import { clearImportText, closeEditSubModal, closeImportModal, closeStatsModal, copyCurrentEditUrl, deleteSubscriptionFromTab, executeBatchImport, openEditSubModal, openImportModal, pasteFromClipboard, refreshStatsData, refreshSubscriptions, saveSubscriptionEdits, selectIntervalChip, toggleCardStats, updateAllSubscriptions, updateImportPreview, updateSingleSubscriptionCard } from './subscriptions.js';
import { checkForUpdates, copySystemInfo, installDownloadedUpdate, openSupportUrl, renderSupportVersion, renderSystemInfo, renderUpdateCard, startUpdateDownload } from './support.js';

window.addEventListener('contextmenu', (e) => {
  e.preventDefault();

  const groupHeader = e.target.closest('.group-header');
  if (groupHeader && !e.target.closest('.group-dropdown-menu')) {
    e.stopPropagation();
    const dropdownMenu = groupHeader.querySelector('.group-dropdown-menu');
    if (dropdownMenu) {
      document.querySelectorAll('.group-dropdown-menu.show').forEach(el => {
        if (el !== dropdownMenu) el.classList.remove('show');
      });
      dropdownMenu.classList.toggle('show');
    }
  }
});

window.addEventListener('keydown', async (e) => {
  const isCtrlOrCmd = e.ctrlKey || e.metaKey;
  const isKeyR = e.code === 'KeyR' || e.keyCode === 82 || e.which === 82 || (e.key && e.key.toLowerCase() === 'r') || e.key === 'ق';
  const isKeyV = e.code === 'KeyV' || e.keyCode === 86 || e.which === 86 || (e.key && e.key.toLowerCase() === 'v') || e.key === 'ر';
  const isKeyC = e.code === 'KeyC' || e.keyCode === 67 || e.which === 67 || (e.key && e.key.toLowerCase() === 'c') || e.key === 'ژ' || e.key === 'ز';
  const isF5 = e.key === 'F5' || e.keyCode === 116 || e.code === 'F5';

  // 1. Enter in subscription add input
  if (e.key === 'Enter' && document.activeElement?.id === 'txt-input') {
    handleSmartAdd();
    return;
  }

  // 2. Escape to close any open modal
  if (e.key === 'Escape' || e.keyCode === 27) {
    closeImportModal();
    closeEditSubModal();
    closeEditServerModal();
    closeStatsModal();
    return;
  }

  // 3. Ctrl+R / Cmd+R / F5: Test real delay ping of ONLY the selected server (disable browser reload)
  if ((isCtrlOrCmd && isKeyR) || isF5) {
    e.preventDefault();
    e.stopPropagation();
    e.stopImmediatePropagation();
    triggerPingTestShortcut();
    return;
  }

  // 4. Ctrl+C / Cmd+C: Copy link of the selected server
  if (isCtrlOrCmd && isKeyC) {
    const selection = window.getSelection()?.toString();
    const active = document.activeElement;
    const isInput = active && (active.tagName === 'INPUT' || active.tagName === 'TEXTAREA' || active.isContentEditable);

    // If user has highlighted text or is selecting text inside an input, preserve normal copy
    if ((selection && selection.trim().length > 0) || (isInput && active.selectionStart !== active.selectionEnd)) {
      return;
    }

    let targetLink = S.selectedServerLink || document.querySelector('.server-item.selected')?.dataset.link;
    if (targetLink) {
      e.preventDefault();
      e.stopPropagation();
      e.stopImmediatePropagation();
      await triggerCopyShortcut();
    }
    return;
  }

  // 5. Ctrl+V / Cmd+V: Global paste to import servers or subscriptions
  if (isCtrlOrCmd && isKeyV) {
    const active = document.activeElement;
    const isInput = active && (active.tagName === 'INPUT' || active.tagName === 'TEXTAREA' || active.isContentEditable);
    
    // If typing in another input (e.g. search, renaming), let browser handle normal paste
    if (isInput && active.id !== 'txt-import-content') {
      return;
    }

    // If already inside the import textarea, let normal paste happen and update preview
    if (active && active.id === 'txt-import-content') {
      setTimeout(updateImportPreview, 20);
      return;
    }

    // Global paste triggered from outside inputs
    e.preventDefault();
    e.stopPropagation();
    await handleGlobalPasteShortcut();
  }
}, { capture: true, passive: false });

window.switchSettingsTab = switchSettingsTab;

window.switchRoutingTab = switchRoutingTab;

window.switchRoutingSubTab = switchRoutingSubTab;

window.browseExecutable = browseExecutable;

window.handleAddProcessRule = handleAddProcessRule;

window.checkForUpdates = checkForUpdates;

window.startUpdateDownload = startUpdateDownload;

window.installDownloadedUpdate = installDownloadedUpdate;

window.copySystemInfo = copySystemInfo;

window.openSupportUrl = openSupportUrl;

window.closeStatsModal = closeStatsModal;

window.closeEditSubModal = closeEditSubModal;

window.saveSubscriptionEdits = saveSubscriptionEdits;

window.handleDeleteRoutingRule = handleDeleteRoutingRule;

window.openEditSubModal = openEditSubModal;

window.selectIntervalChip = selectIntervalChip;

window.copyCurrentEditUrl = copyCurrentEditUrl;

window.toggleCardStats = toggleCardStats;

window.updateSingleSubscriptionCard = updateSingleSubscriptionCard;

window.deleteSubscriptionFromTab = deleteSubscriptionFromTab;

window.updateAllSubscriptions = updateAllSubscriptions;

window.refreshSubscriptions = refreshSubscriptions;

window.openImportModal = openImportModal;

window.closeImportModal = closeImportModal;

window.clearImportText = clearImportText;

window.pasteFromClipboard = pasteFromClipboard;

window.updateImportPreview = updateImportPreview;

window.executeBatchImport = executeBatchImport;

window.handleGlobalPasteShortcut = handleGlobalPasteShortcut;

window.triggerPingTestShortcut = triggerPingTestShortcut;

window.triggerCopyShortcut = triggerCopyShortcut;

window.showServerCopiedFeedback = showServerCopiedFeedback;

window.closeEditServerModal = closeEditServerModal;

window.saveServerEdits = saveServerEdits;

window.addEventListener('vxray-language-changed', () => {
  updateSmartDash(S._lastDashState, S._lastDashPing);
  updateConnectBtnText();
  refreshServerList().catch(() => {});
  refreshSubscriptions().catch(() => {});
  refreshRoutingRules().catch(() => {});
  // No data-i18n hooks here -- the labels are assigned imperatively, so they need the
  // same re-render the other dynamic views already get.
  refreshStatsData().catch(() => {});
  // The version badge, the update card and the system row are all JS-rendered too.
  renderSupportVersion();
  renderUpdateCard();
  if (S.systemInfoLoaded) renderSystemInfo();
});

window.showHelp = showHelp;

window.switchHelpLang = switchHelpLang;

window.closeHelp = closeHelp;
