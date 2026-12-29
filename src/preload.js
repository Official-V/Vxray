    // Intercept Ctrl+R and F5 at earliest capture phase to prevent WebView2 page reload
    window.addEventListener('keydown', function(e) {
      var isCtrlOrCmd = e.ctrlKey || e.metaKey;
      var isKeyR = e.code === 'KeyR' || e.keyCode === 82 || (e.key && e.key.toLowerCase() === 'r') || e.key === 'ق';
      var isF5 = e.key === 'F5' || e.keyCode === 116 || e.code === 'F5';
      if ((isCtrlOrCmd && isKeyR) || isF5) {
        e.preventDefault();
        e.stopPropagation();
        e.stopImmediatePropagation();
        if (typeof window.triggerPingTestShortcut === 'function') {
          window.triggerPingTestShortcut();
        }
      }
    }, { capture: true, passive: false });

    // Apply the saved theme before the body paints. Without this the window opens dark and
    // flips to light once app.js reads the setting back from the backend; a mirror in
    // localStorage is the only store readable this early. app.js reconciles from the
    // backend afterwards, so a stale or empty mirror can never strand the user in the
    // wrong theme.
    try {
      var savedTheme = localStorage.getItem('vxray_theme');
      if (savedTheme === 'light' || savedTheme === 'dark') {
        document.documentElement.setAttribute('data-theme', savedTheme);
      }
    } catch (_) {}
