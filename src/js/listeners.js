// listeners domain module (native ES module, split from legacy app.js).
import { closeHelp } from './help.js';
import { initRoutingPresets, primeRecommendedApps, refreshRoutingRules } from './routing.js';
import { initSettingsListeners, loadSettingsValues } from './settings.js';
import { loadCollapsedGroupsFromSettings, refreshSubscriptions, scheduleNextSubscriptionSweep } from './subscriptions.js';

document.addEventListener('click', (e) => {
  // Close any open dropdown menus if clicking outside
  if (!e.target.closest('.group-dropdown-menu') && !e.target.closest('.group-action-btn')) {
    document.querySelectorAll('.group-dropdown-menu.show').forEach(el => {
      el.classList.remove('show');
    });
  }
});

document.addEventListener("DOMContentLoaded", () => {
    refreshSubscriptions();
});

document.addEventListener("DOMContentLoaded", () => {
  refreshSubscriptions();
  loadCollapsedGroupsFromSettings();
  initRoutingPresets();
  initSettingsListeners();
  loadSettingsValues();
  refreshRoutingRules();
  primeRecommendedApps();
  scheduleNextSubscriptionSweep();
});

document.addEventListener('click', (e) => {
  const modal = document.getElementById('help-modal');
  if (e.target === modal) {
    closeHelp();
  }
});

document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    const modal = document.getElementById('help-modal');
    if (modal && modal.style.display !== 'none') {
      closeHelp();
    }
  }
});
