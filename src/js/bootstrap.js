// bootstrap domain module (native ES module, split from legacy app.js).
import { initApp, initStaticActions } from './lifecycle.js';

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', initApp);
} else {
  initApp();
}

initStaticActions();
