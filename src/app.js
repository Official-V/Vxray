const { invoke } = window.__TAURI__.core;

// ===== State =====
let selectedServerLink = null;
let connectedServerLink = null;
let isRunning = false;
let isConnecting = false;
let isInvoking = false;
let testingActive = false;
let logsOpen = false;
let livePingInterval = null;
let crashCheckInterval = null;
let connectStartTime = 0;
let consecutivePingFailures = 0;
let baseIp = null;
let isTunRouted = false;
let isDraggingGroup = false;
let isDraggingServer = false;
let draggedServerLink = null;
let draggedServerGroup = null;

// ===== DOM Refs =====
const serverList = document.getElementById('server-list');
const logViewer = document.getElementById('log-viewer');
const btnConnect = document.getElementById('btn-connect');
const btnTest = document.getElementById('btn-test');
const btnLogs = document.getElementById('btn-logs');
const statusLabel = document.getElementById('status-label');

// 15 signature palettes (names stay strictly untranslated across all locales)
const THEME_CATALOG = [
  { id: 'dark', name: 'Obsidian', light: false, swatch: '#131313', accent: '#ffffff', iconBg1: '#1c1c20', iconBg2: '#050506', iconRim: 'rgba(255,255,255,0.22)', iconFg1: '#ffffff', iconFg2: '#e4e4e7' },
  { id: 'light', name: 'Alabaster', light: true, swatch: '#f8fafc', accent: '#0f172a', iconBg1: '#ffffff', iconBg2: '#dde3ec', iconRim: 'rgba(15,23,42,0.22)', iconFg1: '#0f172a', iconFg2: '#334155' },
  { id: 'silver-steel', name: 'Silver', light: true, swatch: '#dcdee0', accent: '#111214', iconBg1: '#f3f6fa', iconBgMid: '#9ba5b5', iconBg2: '#758092', iconRim: 'rgba(255,255,255,0.75)', iconFg1: '#090b0e', iconFg2: '#1e2532' },
  { id: 'carbon', name: 'Carbon', light: false, swatch: '#20252c', accent: '#ffffff', iconBg1: '#3d4451', iconBg2: '#111317', iconRim: 'rgba(255,255,255,0.28)', iconFg1: '#ffffff', iconFg2: '#cbd5e1' },
  { id: 'crimson', name: 'Crimson Velvet', light: false, swatch: '#290c13', accent: '#ffffff', iconBg1: '#a31b24', iconBg2: '#2a0609', iconRim: 'rgba(254,202,202,0.34)', iconFg1: '#ffffff', iconFg2: '#fecaca' },
  { id: 'oxblood', name: 'Oxblood', light: false, swatch: '#220e11', accent: '#fbf5ee', iconBg1: '#5c141c', iconBg2: '#160406', iconRim: 'rgba(236,192,184,0.32)', iconFg1: '#fbf5ee', iconFg2: '#e6beb7' },
  { id: 'phthalo', name: 'Phthalo Green', light: false, swatch: '#0f2e1f', accent: '#ffffff', iconBg1: '#174e34', iconBg2: '#04120b', iconRim: 'rgba(255,255,255,0.30)', iconFg1: '#ffffff', iconFg2: '#e6f5ed' },
  { id: 'viridian', name: 'Viridian Green', light: false, swatch: '#184640', accent: '#ffffff', iconBg1: '#40826d', iconBg2: '#0c2b25', iconRim: 'rgba(255,255,255,0.34)', iconFg1: '#ffffff', iconFg2: '#e6fbf6' },
  { id: 'petrol', name: 'Petrol Blue', light: false, swatch: '#0f3846', accent: '#ffffff', iconBg1: '#17596b', iconBg2: '#051921', iconRim: 'rgba(186,236,248,0.34)', iconFg1: '#ffffff', iconFg2: '#cff4fc' },
  { id: 'prussian', name: 'Prussian Blue', light: false, swatch: '#0c2b46', accent: '#ffffff', iconBg1: '#004b80', iconBg2: '#021324', iconRim: 'rgba(186,230,253,0.34)', iconFg1: '#ffffff', iconFg2: '#bae6fd' },
  { id: 'cobalt', name: 'Cobalt Abyss', light: false, swatch: '#111c31', accent: '#7dd3fc', iconBg1: '#102e5e', iconBg2: '#050c1a', iconRim: 'rgba(125,211,252,0.34)', iconFg1: '#f0f9ff', iconFg2: '#38bdf8' },
  { id: 'amethyst', name: 'Amethyst Velvet', light: false, swatch: '#17132b', accent: '#c4b5fd', iconBg1: '#331d70', iconBg2: '#0d0820', iconRim: 'rgba(196,181,253,0.34)', iconFg1: '#f5f3ff', iconFg2: '#a78bfa' },
  { id: 'sakura', name: 'Sakura Silk', light: false, swatch: '#1c1119', accent: '#f9a8d4', iconBg1: '#451432', iconBg2: '#14060f', iconRim: 'rgba(249,168,212,0.34)', iconFg1: '#fff1f7', iconFg2: '#f472b6' },
  { id: 'blush', name: 'Blush Cloud', light: true, swatch: '#ffeef4', accent: '#be185d', iconBg1: '#ffe5f0', iconBg2: '#f9c5df', iconRim: 'rgba(190,24,93,0.28)', iconFg1: '#9d174d', iconFg2: '#db2777' },
  { id: 'mauve-taupe', name: 'Mauve Taupe', light: false, swatch: '#33292d', accent: '#faf6f7', iconBg1: '#915f6d', iconBg2: '#2e2025', iconRim: 'rgba(245,228,233,0.32)', iconFg1: '#fff9fa', iconFg2: '#e9d6dc' },
];

const VALID_THEMES = new Set(THEME_CATALOG.map((t) => t.id));
const LIGHT_THEMES = new Set(THEME_CATALOG.filter((t) => t.light).map((t) => t.id));

function isLightThemeMode() {
  return document.documentElement.getAttribute('data-theme-mode') === 'light';
}

function getThemePaletteColors() {
  const cs = getComputedStyle(document.documentElement);
  const isLight = isLightThemeMode();
  return {
    isLight,
    good: cs.getPropertyValue('--success').trim() || (isLight ? '#16a34a' : '#4ade80'),
    goodRgb: cs.getPropertyValue('--success-rgb').trim() || (isLight ? '22, 163, 74' : '74, 222, 128'),
    warn: cs.getPropertyValue('--warning').trim() || (isLight ? '#b45309' : '#facc15'),
    warnRgb: cs.getPropertyValue('--warning-rgb').trim() || (isLight ? '180, 83, 9' : '250, 204, 21'),
    bad: cs.getPropertyValue('--error').trim() || (isLight ? '#dc2626' : '#f87171'),
    badRgb: cs.getPropertyValue('--error-rgb').trim() || (isLight ? '220, 38, 38' : '248, 113, 113'),
    solid: cs.getPropertyValue('--solid').trim() || (isLight ? '#0a0a0a' : '#ffffff'),
    solidRgb: cs.getPropertyValue('--solid-rgb').trim() || (isLight ? '15, 23, 42' : '255, 255, 255'),
    grid: cs.getPropertyValue('--ov-006').trim() || (isLight ? 'rgba(15, 23, 42, 0.08)' : 'rgba(255, 255, 255, 0.06)'),
  };
}

function buildThemeIconSvg(t) {
  const uid = 'vxti-' + t.id;
  const stops = t.iconBgMid
    ? `<stop offset="0%" stop-color="${t.iconBg1}"/><stop offset="44%" stop-color="${t.iconBgMid}"/><stop offset="72%" stop-color="${t.iconBg1}"/><stop offset="100%" stop-color="${t.iconBg2}"/>`
    : `<stop offset="0%" stop-color="${t.iconBg1}"/><stop offset="100%" stop-color="${t.iconBg2}"/>`;
  return `<svg viewBox="0 0 100 100" width="28" height="28" aria-hidden="true" xmlns="http://www.w3.org/2000/svg">` +
    `<defs>` +
    `<linearGradient id="${uid}-bg" x1="10%" y1="6%" x2="90%" y2="94%">${stops}</linearGradient>` +
    `<linearGradient id="${uid}-fg" x1="20%" y1="15%" x2="80%" y2="85%"><stop offset="0%" stop-color="${t.iconFg1}"/><stop offset="100%" stop-color="${t.iconFg2}"/></linearGradient>` +
    `</defs>` +
    `<rect x="0" y="0" width="100" height="100" rx="23.5" fill="url(#${uid}-bg)"/>` +
    `<g fill="url(#${uid}-fg)">` +
    `<polygon points="18.5,28.5 30.8,28.5 42.6,59.5 54.4,28.5 66.2,28.5 46.9,74.5 38.3,74.5"/>` +
    `<polygon points="70.5,28.5 75.2,28.5 78.7,34 82.2,28.5 86.9,28.5 81.1,37.2 87.3,46.2 82.6,46.2 78.7,40.3 74.8,46.2 70.1,46.2 76.3,37.2"/>` +
    `</g></svg>`;
}

function renderThemePicker() {
  const grid = document.getElementById('theme-picker-grid');
  if (!grid || grid.dataset.rendered === '1') return;
  const active = document.documentElement.getAttribute('data-theme') || 'dark';
  const frag = document.createDocumentFragment();
  for (const theme of THEME_CATALOG) {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'theme-option-card' + (theme.id === active ? ' active' : '');
    btn.setAttribute('data-theme-id', theme.id);
    btn.setAttribute('role', 'radio');
    btn.setAttribute('aria-checked', theme.id === active ? 'true' : 'false');
    btn.onclick = () => selectTheme(theme.id);
    const labelKey = 'theme.name.' + theme.id;
    const labelText = typeof t === 'function' ? t(labelKey) : theme.name;
    btn.innerHTML =
      `<div class="theme-card-top">` +
      `<span class="theme-card-icon">${buildThemeIconSvg(theme)}</span>` +
      `<span class="theme-card-swatches"><i style="background:${theme.swatch}"></i><b style="background:${theme.accent}"></b></span>` +
      `</div>` +
      `<span class="theme-card-name" data-i18n="${labelKey}" dir="auto">${labelText}</span>` +
      `<span class="theme-card-check" aria-hidden="true"><svg width="10" height="10" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="3.2" stroke-linecap="round" stroke-linejoin="round"><polyline points="20 6 9 17 4 12"></polyline></svg></span>`;
    frag.appendChild(btn);
  }
  grid.appendChild(frag);
  grid.dataset.rendered = '1';
}

// Sets html[data-theme] + html[data-theme-mode] and mirrors to localStorage so the
// pre-paint script in index.html restores the exact theme on next launch with zero flash.
function applyTheme(theme) {
  const id = VALID_THEMES.has(theme) ? theme : 'dark';
  const mode = LIGHT_THEMES.has(id) ? 'light' : 'dark';
  document.documentElement.setAttribute('data-theme', id);
  document.documentElement.setAttribute('data-theme-mode', mode);
  try { localStorage.setItem('vxray_theme', id); } catch (_) {}
  renderThemePicker();
  document.querySelectorAll('#theme-picker-grid .theme-option-card').forEach((card) => {
    const isActive = card.getAttribute('data-theme-id') === id;
    card.classList.toggle('active', isActive);
    card.setAttribute('aria-checked', isActive ? 'true' : 'false');
  });
  if (typeof updateSmartDash === 'function') updateSmartDash(_lastDashState, _lastDashPing);
  if (typeof drawSpeedSparkline === 'function') drawSpeedSparkline();
  if (typeof drawDownloadWave === 'function') drawDownloadWave();
}

function selectTheme(theme) {
  const id = VALID_THEMES.has(theme) ? theme : 'dark';
  applyTheme(id);
  invoke('set_theme', { theme: id })
    .catch((err) => console.error('Failed to save theme:', err));
}

const VALID_SERVER_LAYOUTS = new Set(['comfortable', 'compact', 'list', 'grid']);

function applyServerLayout(layout) {
  const mode = VALID_SERVER_LAYOUTS.has(layout) ? layout : 'comfortable';
  document.documentElement.setAttribute('data-server-layout', mode);
  try { localStorage.setItem('vxray_server_layout', mode); } catch (_) {}
  document.querySelectorAll('#server-layout-grid .layout-option-card').forEach((card) => {
    const isActive = card.getAttribute('data-layout') === mode;
    card.classList.toggle('active', isActive);
    card.setAttribute('aria-checked', isActive ? 'true' : 'false');
  });
}

function selectServerLayout(layout) {
  applyServerLayout(layout);
  const mode = VALID_SERVER_LAYOUTS.has(layout) ? layout : 'comfortable';
  invoke('set_server_layout', { layout: mode })
    .catch((err) => console.error('Failed to save server layout:', err));
}

function animateTextChange(element, newText) {
  if (!element || element.textContent === newText) return;
  element.style.transition = 'opacity 0.2s ease-in-out';
  element.style.opacity = '0';
  setTimeout(() => {
    element.textContent = newText;
    element.style.opacity = '1';
    if (newText.length > 15) element.title = newText;
  }, 200);
}

function animateIpAndFlag(newIp, newFlagSrc) {
  const ipAddress = document.getElementById('ip-address');
  const flagImg = document.getElementById('flag-img');
  if (!ipAddress || !flagImg) return;

  if (ipAddress.textContent === newIp && flagImg.src === newFlagSrc) return;

  // Cleanup old transitions so they don't fight with Web Animations API
  ipAddress.style.transition = 'none';
  flagImg.style.transition = 'none';

  const animOut = [
    { opacity: 1, transform: 'translateY(0) scale(1) rotateX(0deg)', filter: 'blur(0px)' },
    { opacity: 0, transform: 'translateY(-15px) scale(0.9) rotateX(45deg)', filter: 'blur(8px)' }
  ];
  
  const animIn = [
    { opacity: 0, transform: 'translateY(15px) scale(0.9) rotateX(-45deg)', filter: 'blur(8px)' },
    { opacity: 1, transform: 'translateY(0) scale(1) rotateX(0deg)', filter: 'blur(0px)' }
  ];
  
  const options = { duration: 600, easing: 'cubic-bezier(0.68, -0.55, 0.265, 1.55)', fill: 'forwards' };

  const p1 = ipAddress.animate(animOut, { ...options, duration: 400, easing: 'ease-in' }).finished;
  const p2 = flagImg.animate(animOut, { ...options, duration: 400, easing: 'ease-in' }).finished;

  Promise.all([p1, p2]).then(() => {
    ipAddress.textContent = newIp;
    if (newIp.length > 15) ipAddress.title = newIp;

    if (newFlagSrc) {
      flagImg.src = newFlagSrc;
      flagImg.style.display = 'inline';
    } else {
      flagImg.style.display = 'none';
      flagImg.src = '';
    }
    if (typeof syncTrayPopupState === 'function') syncTrayPopupState();

    const ipIn = ipAddress.animate(animIn, options);
    const flagIn = flagImg.animate(animIn, options);

    // A forwards fill pins filter:blur(0) on the element forever, which outranks the
    // .spoiler class and would stop the IP blur toggle from ever applying. Commit the
    // end state by hand instead.
    ipIn.onfinish = () => ipIn.cancel();
    flagIn.onfinish = () => flagIn.cancel();
  }).catch(() => {});
}

let _lastDashState = 'offline';
let _lastDashPing = null;

function updateSmartDash(state, pingMs = null) {
  const prevState = _lastDashState;
  _lastDashState = state;
  _lastDashPing = (state === 'offline' || state === 'online') ? null : pingMs;
  if (typeof refreshSpeedTestRouteUi === 'function') refreshSpeedTestRouteUi();
  if (prevState !== state && (state === 'connected' || state === 'online' || state === 'offline')) {
    const onSettingsGeneral =
      document.getElementById('page-settings')?.classList.contains('active') &&
      document.getElementById('settings-general')?.classList.contains('active');
    if (onSettingsGeneral && typeof refreshHotspotStatus === 'function') {
      setTimeout(() => refreshHotspotStatus(false), 350);
    }
  }

  const dash = document.getElementById('lcd-network');
  const capsule = document.getElementById('lcd-capsule');

  const icon = document.getElementById('dash-icon');
  const title = document.getElementById('dash-title');
  const popStatus = document.getElementById('tb-pop-status');
  const subtitle = document.getElementById('dash-subtitle');
  const rimPing = document.getElementById('live-ping-rim');
  
  if (!dash || !icon || !title || !subtitle) return;
  
  dash.classList.remove('offline', 'online', 'processing', 'connected', 'timeout');
  dash.classList.add(state);
  if (capsule) {
    capsule.classList.remove('offline', 'online', 'processing', 'connected', 'timeout');
    capsule.classList.add(state);
  }
  
  const IOS_SPINNER_HTML = `<div class="ios-spinner"><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div><div class="blade"></div></div>`;

  const setStatusLabel = (text) => {
    title.textContent = text;
    if (popStatus) popStatus.textContent = text;
  };

  const setTitlebarPing = (text, color = null) => {
    if (rimPing) {
      rimPing.textContent = text;
      rimPing.style.color = color || 'var(--text-faint)';
      rimPing.style.display = text ? 'inline-flex' : 'none';
    }
  };

  const tunSwitch = document.getElementById('tun-toggle');
  const isTun = tunSwitch ? tunSwitch.checked : false;
  
  if (state === 'offline') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="15" y1="9" x2="9" y2="15"></line><line x1="9" y1="9" x2="15" y2="15"></line></svg>';
    setStatusLabel(t('status.offline'));
    subtitle.textContent = t('status.waiting_network');
    setTitlebarPing('', 'var(--text-faint)');
    if (typeof resetTelemetryHistory === 'function') resetTelemetryHistory();
  } else if (state === 'online') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M22 11.08V12a10 10 0 1 1-5.93-9.14"></path><polyline points="22 4 12 14.01 9 11.01"></polyline></svg>';
    setStatusLabel(t('status.system_ready'));
    subtitle.textContent = t('status.idle');
    setTitlebarPing('', 'var(--text-faint)');
    if (typeof resetTelemetryHistory === 'function') resetTelemetryHistory();
  } else if (state === 'processing') {
    icon.innerHTML = IOS_SPINNER_HTML;
    setStatusLabel(t('status.processing'));
    subtitle.textContent = t('status.connecting_server');
    if (rimPing) {
      rimPing.style.display = 'inline-flex';
      rimPing.innerHTML = IOS_SPINNER_HTML;
      rimPing.style.color = 'var(--text-strong)';
    }
  } else if (state === 'timeout') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><line x1="12" y1="8" x2="12" y2="12"></line><line x1="12" y1="16" x2="12.01" y2="16"></line></svg>';
    setStatusLabel(t('status.timeout'));
    subtitle.textContent = t(isTun ? 'status.global_tunnel' : 'status.system_proxy');
    setTitlebarPing('ERR', '#f87171');
  } else if (state === 'connected') {
    icon.innerHTML = '<svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" class="pulse"><path d="M22 12h-4l-3 9L9 3l-3 9H2"></path></svg>';
    setStatusLabel(t('status.connected'));
    
    const livePingToggle = document.getElementById('toggle-live-ping');
    const isPingEnabled = livePingToggle ? livePingToggle.checked : true;
    const activeName = typeof getActiveServerDisplayName === 'function' ? getActiveServerDisplayName() : '';
    subtitle.textContent = activeName || t(isTun ? 'status.global_tunnel' : 'status.system_proxy');

    if (pingMs === 'Timeout') {
      const pal = getThemePaletteColors();
      setTitlebarPing('ERR', pal.bad);
    } else if (!isPingEnabled) {
      const pal = getThemePaletteColors();
      setTitlebarPing('', pal.good);
    } else {
      if (pingMs === null) {
        if (rimPing && rimPing.textContent && rimPing.textContent.includes('ms')) {
          rimPing.style.display = 'inline-flex';
        } else {
          setTitlebarPing('···', 'var(--text-faint)');
        }
      } else {
        const pal = getThemePaletteColors();
        const pingColor = pingMs < 250 ? pal.good : (pingMs < 500 ? pal.warn : pal.bad);
        setTitlebarPing(pingMs + ' ms', pingColor);
      }
    }
  }

  if (typeof refreshTitlebarTelemetryView === 'function') refreshTitlebarTelemetryView();
  if (typeof syncTrayPopupState === 'function') syncTrayPopupState();
}


const livePing = document.getElementById('live-ping');
const flagImg = document.getElementById('flag-img');
const locPrefix = document.getElementById('loc-prefix');
const countryName = document.getElementById('country-name');
const ipAddress = document.getElementById('ip-address');
const tunToggle = document.getElementById('tun-toggle');
const btnUpdateSubs = document.getElementById('btn-update-subs');
const toggleAutoReconnect = document.getElementById('toggle-auto-reconnect');
const toggleAutoStart = document.getElementById('toggle-auto-start');
const toggleStartMinimized = document.getElementById('toggle-start-minimized');
const rowStartMinimized = document.getElementById('row-start-minimized');

// ===== Initialization =====

function updateTunUIState() {
  const tunSwitch = document.getElementById('tun-toggle');
  if (!tunSwitch) return;

  const isTun = !!tunSwitch.checked;
  const microCheckbox = document.getElementById('micro-tun-checkbox');
  if (microCheckbox) {
    microCheckbox.checked = isTun;
  }

  const sidebarTunRow = document.getElementById('sidebar-tun-btn');
  if (sidebarTunRow) {
    sidebarTunRow.classList.toggle('is-active', isTun);
    sidebarTunRow.setAttribute('aria-pressed', isTun ? 'true' : 'false');
  }

  if (typeof syncTrayPopupState === 'function') syncTrayPopupState();
}

function toggleMicroDrawer() {
  const sidebar = document.getElementById('sidebar');
  const drawer = document.getElementById('lcd-network');
  
  if (sidebar && sidebar.classList.contains('collapsed')) {
    sidebar.classList.remove('collapsed');
    if (drawer) {
      drawer.classList.add('open');
      localStorage.setItem('drawerOpen', 'true');
    }
    return;
  }
  
  if (drawer) {
    const isOpen = drawer.classList.toggle('open');
    localStorage.setItem('drawerOpen', isOpen ? 'true' : 'false');
  }
}

function toggleTunUI() {
  const tunSwitch = document.getElementById('tun-toggle');
  if (!tunSwitch) return;
  tunSwitch.checked = !tunSwitch.checked;
  const e = new Event('change');
  tunSwitch.dispatchEvent(e);
}

async function initApp() {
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

  // Titlebar Discord-style telemetry popover: redraw HiDPI graph on hover
  const tbStatus = document.getElementById('lcd-network');
  if (tbStatus) {
    tbStatus.addEventListener('mouseenter', () => {
      if (typeof refreshTitlebarTelemetryView === 'function') refreshTitlebarTelemetryView();
    });
  }

  // Listen for TUN toggle triggered from the System Tray popup window
  if (window.__TAURI__ && window.__TAURI__.event && window.__TAURI__.event.listen) {
    window.__TAURI__.event.listen('tray-toggle-tun', () => {
      toggleTunUI();
    }).catch(() => {});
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
      applyServerLayout(startupSettings.server_layout);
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
        selectedServerLink = info.link;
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
  livePingInterval = setInterval(runLivePing, 4000);
  crashCheckInterval = setInterval(checkCoreHealth, 2000);

  // Immediately refresh live ping when the user returns to the window (e.g. restored from tray
  // after WebView2 throttled background timers), so stale idle readings self-heal right away.
  document.addEventListener('visibilitychange', () => {
    if (document.visibilityState === 'visible' && isRunning && !isConnecting && !livePingInFlight) {
      runLivePing();
    }
  });

  // The backend reaps a core that died on its own and clears the system proxy it was
  // carrying. It announces that here. checkCoreHealth owns the reconnect attempt and the
  // back-off counters around it, and its guard is `if (!isRunning ...) return` -- so this
  // listener must not touch isRunning, or the next poll would find the flag already cleared
  // and never reconnect at all. It paints nothing either, for the same reason: a spinner set
  // here would spin forever on the one path where that poll bails out early. Logging is safe.
  window.__TAURI__.event.listen('core-died', () => {
    log(t('log.core_died'));
  }).catch(e => console.error('could not subscribe to core-died:', e));

  // Stream per-server latency results into the active group as soon as each probe finishes,
  // instead of waiting for every dead/slow server to time out before updating the UI.
  window.__TAURI__.event.listen('latency-result', (event) => {
    const payload = event && event.payload;
    if (!payload || payload.runId !== activePingRunId || !activePingGroupKey) return;
    activePingAnswered.add(payload.link);
    activePingResults.set(payload.link, payload.latency);
    updateGroupLatencyUi(activePingGroupKey, payload.link, payload.latency);
  }).catch(e => console.error('could not subscribe to latency-result:', e));

  // Global drag handling to absolutely prevent the "not allowed" cross cursor anywhere in the window
  document.addEventListener('dragenter', (e) => {
    if (isDraggingGroup || isDraggingServer) {
      e.preventDefault();
    }
  });
  
  document.addEventListener('dragover', (e) => {
    if (isDraggingGroup || isDraggingServer) {
      e.preventDefault();
      e.dataTransfer.dropEffect = 'move';
    }
  });

  document.addEventListener('drop', (e) => {
    if (isDraggingGroup || isDraggingServer) {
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

if (document.readyState === 'loading') {
  document.addEventListener('DOMContentLoaded', initApp);
} else {
  initApp();
}

// ===== Sidebar Toggle =====
function toggleSidebar() {
  document.getElementById('sidebar').classList.toggle('collapsed');
}

// ===== Tab Switching =====
function switchTab(index) {
  document.getElementById('tab-servers').classList.toggle('active', index === 0);
  document.getElementById('tab-subscriptions')?.classList.toggle('active', index === 1);
  document.getElementById('tab-routing')?.classList.toggle('active', index === 2);
  document.getElementById('tab-settings').classList.toggle('active', index === 3);
  document.getElementById('tab-speedtest')?.classList.toggle('active', index === 4);
  
  document.getElementById('page-servers').classList.toggle('active', index === 0);
  document.getElementById('page-subscriptions')?.classList.toggle('active', index === 1);
  document.getElementById('page-routing')?.classList.toggle('active', index === 2);
  document.getElementById('page-settings').classList.toggle('active', index === 3);
  document.getElementById('page-speedtest')?.classList.toggle('active', index === 4);

  // Only show log button on Servers tab
  const logBtn = document.getElementById('btn-logs');
  if (logBtn) {
    logBtn.style.display = index === 0 ? '' : 'none';
    if (index !== 0 && logsOpen) {
      logsOpen = false;
      logViewer.classList.remove('open');
      logBtn.classList.remove('active');
    }
  }

  if (index === 1) {
    refreshSubscriptions();
  }
  if (index === 2 && currentRoutingTab === 'monitor') {
    startLiveMonitorPolling();
  } else {
    stopLiveMonitorPolling();
  }
  if (index === 3) {
    refreshHotspotStatus(false);
  } else {
    stopHotspotPolling();
  }
  if (index === 4) {
    initSpeedTestDial();
    refreshSpeedTestRouteUi();
  }
}

// ===== Server List =====
let collapsedGroups = {};
let announcementOpenGroups = {};
let draggedGroupKey = null;

async function togglePinSubscription(groupKey) {
  try {
    // Rust command parameter is `url` (the subscription URL, which is the group key)
    await invoke('toggle_pin_subscription', { url: groupKey });
    await refreshServerList();
  } catch (e) {
    log(t('log.pin_failed', null, {err: e}));
  }
}

async function refreshServerList() {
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

    const listFrag = document.createDocumentFragment();
    for (const [groupKey, groupData] of groupEntries) {
      const servers = groupData.servers || [];
      const isCollapsed = collapsedGroups[groupKey] || false;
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

        isDraggingGroup = true;
        draggedGroupKey = groupKey;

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
          <span class="ghost-title">${displayName}</span>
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
          isDraggingGroup = false;
          draggedGroupKey = null;
        }, 100);
      });

      // Handle drop targets on groupEl to allow dropping anywhere in the group
      groupEl.addEventListener('dragenter', (e) => {
        if (!draggedGroupKey) return;
        e.preventDefault(); // Necessary for allowing drop
      });

      groupEl.addEventListener('dragover', (e) => {
        if (!draggedGroupKey) return;
        e.preventDefault(); // ALWAYS prevent default so the cross cursor disappears
        e.dataTransfer.dropEffect = 'move';

        if (draggedGroupKey === groupKey) return; // Don't draw blue lines over itself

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

        if (!draggedGroupKey || draggedGroupKey === groupKey) return;

        const rect = groupEl.getBoundingClientRect();
        const midpoint = rect.top + rect.height / 2;
        const placeBefore = e.clientY < midpoint;

        // Find the dragged element securely without querySelector
        const draggedEl = Array.from(serverList.querySelectorAll('.sub-group'))
          .find(el => el.dataset.groupKey === draggedGroupKey);
          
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

      // Quick-update subscription button on header bar (beside latency antenna button)
      let hoverUpdateBtn = null;
      if (groupKey !== 'manual') {
        hoverUpdateBtn = document.createElement('button');
        hoverUpdateBtn.className = 'group-action-btn group-update-btn' + (updatingSubGroups.has(groupKey) ? ' is-updating' : '');
        hoverUpdateBtn.title = t('group.update_sub');
        hoverUpdateBtn.innerHTML = GROUP_UPDATE_ICON_SVG;
        hoverUpdateBtn.addEventListener('click', (e) => {
          e.stopPropagation();
          if (updatingSubGroups.has(groupKey)) return;
          updateSingleSubscription(groupKey);
        });
      }

      // Latency test button on the header (iOS antenna icon; smooth orbital ring while testing)
      const hoverPingBtn = document.createElement('button');
      hoverPingBtn.className = 'group-action-btn ping-all-btn';
      setGroupPingBtnVisual(hoverPingBtn, activePingGroupKey === groupKey);
      hoverPingBtn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (activePingGroupKey === groupKey) {
          stopActiveGroupPing();
          return;
        }
        pingGroup(groupKey);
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
      if (hoverUpdateBtn) { header.appendChild(hoverUpdateBtn); }
      if (hoverPingBtn) { header.appendChild(hoverPingBtn); }
      header.appendChild(actionsEl);

      // Click header to toggle collapse
      header.addEventListener('click', (e) => {
        if (isDraggingGroup || isDraggingServer) return;
        collapsedGroups[groupKey] = !collapsedGroups[groupKey];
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
        const isDrawerOpen = announcementOpenGroups[groupKey] || false;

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
            announcementOpenGroups[groupKey] = true;
          } else {
            drawerBody.classList.add('is-closed');
            zabooneh.classList.remove('tab-open');
            announcementOpenGroups[groupKey] = false;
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
        if (isDraggingServer && draggedServerGroup === groupKey) e.preventDefault();
      });
      serversContainer.addEventListener('dragover', (e) => {
        if (isDraggingServer && draggedServerGroup === groupKey) {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
        }
      });

      const serversFrag = document.createDocumentFragment();
      for (const s of servers) {
        const item = createServerItem(s, groupKey);
        serversFrag.appendChild(item);
      }
      serversContainer.appendChild(serversFrag);

      groupEl.appendChild(serversContainer);
      listFrag.appendChild(groupEl);
    }
    serverList.appendChild(listFrag);

    // Add dragover to the server list container itself to prevent cross cursor in gaps.
    // refreshServerList re-runs on every pin, update, delete and language change, and a plain
    // addEventListener here would stack another pair on the persistent #server-list each time.
    // The handlers are idempotent so nothing visibly breaks, but the count grows without bound
    // for the lifetime of the window.
    if (!serverList.dataset.dragWired) {
      serverList.dataset.dragWired = '1';
      serverList.addEventListener('dragenter', (e) => {
        if (draggedGroupKey) e.preventDefault();
      });
      serverList.addEventListener('dragover', (e) => {
        if (draggedGroupKey) {
          e.preventDefault();
          e.dataTransfer.dropEffect = 'move';
        }
      });
    }

  } catch (e) {
    log(t('log.load_servers_failed', null, {err: e}));
  }
}

function createServerItem(serverData, groupKey) {
  const link = serverData.link;
  const remark = serverData.remark || 'Server';
  const latency = serverData.latency;

  const item = document.createElement('div');
  item.className = 'server-item';
  item.dataset.link = link;
  item.dataset.group = groupKey;

  if (link === selectedServerLink) {
    item.classList.add('selected');
  }
  if (link === connectedServerLink) {
    if (consecutivePingFailures >= 4) {
      item.classList.add('timeout');
    } else if (isConnecting) {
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
      img.width = 30;
      img.height = 18;
      img.loading = 'lazy';
      img.decoding = 'async';
      img.onerror = () => { flagEl.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="opacity:0.7"><circle cx="12" cy="12" r="10"></circle><line x1="2" y1="12" x2="22" y2="12"></line><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"></path></svg>'; };
      flagEl.appendChild(img);
    } else {
      flagEl.textContent = flagEmoji;
    }
  } else {
    flagEl.innerHTML = '<svg xmlns="http://www.w3.org/2000/svg" width="20" height="20" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" style="opacity:0.7"><circle cx="12" cy="12" r="10"></circle><line x1="2" y1="12" x2="22" y2="12"></line><path d="M12 2a15.3 15.3 0 0 1 4 10 15.3 15.3 0 0 1-4 10 15.3 15.3 0 0 1-4-10 15.3 15.3 0 0 1 4-10z"></path></svg>';
  }

  // Name + Protocol Micro-Badge
  const identityEl = document.createElement('div');
  identityEl.className = 'server-identity';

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
  identityEl.appendChild(nameEl);

  const rawScheme = (typeof link === 'string' ? link.split('://')[0] : '').toLowerCase();
  const protoLabels = {
    vless: 'VLESS',
    vmess: 'VMESS',
    trojan: 'TROJAN',
    ss: 'SS',
    ssr: 'SSR',
    hysteria2: 'HY2',
    hy2: 'HY2',
    hysteria: 'HY',
    tuic: 'TUIC',
    wireguard: 'WG',
    wg: 'WG',
    socks: 'SOCKS',
    socks5: 'SOCKS5',
    http: 'HTTP'
  };
  const protoText = protoLabels[rawScheme] || (rawScheme && rawScheme.length <= 7 ? rawScheme.toUpperCase() : '');
  if (protoText) {
    const protoEl = document.createElement('span');
    protoEl.className = 'server-proto-tag';
    protoEl.textContent = protoText;
    identityEl.appendChild(protoEl);
  }

  // Latency
  const latencyEl = document.createElement('div');
  latencyEl.className = 'server-latency';
  latencyEl.id = `latency-${hashCode(link)}`;
  if (activePingGroupKey === groupKey && activePingResults.has(link)) {
    updateLatencyDisplay(latencyEl, activePingResults.get(link), { animate: false });
  } else if (activePingGroupKey === groupKey && activePingLinks.has(link)) {
    updateLatencyDisplay(latencyEl, '__loading__', { animate: false });
  } else {
    updateLatencyDisplay(latencyEl, latency, { animate: false });
  }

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

    isDraggingServer = true;
    draggedServerLink = link;
    draggedServerGroup = groupKey;

    // Create custom drag ghost for this single server
    const ghost = document.createElement('div');
    ghost.className = 'drag-ghost-server';
    
    const flagHtml = flagEl.innerHTML;
    const latencyText = latencyEl.textContent ? latencyEl.textContent.trim() : '';

    ghost.innerHTML = `
      <div class="ghost-flag">${flagHtml}</div>
      <span class="ghost-name">${cleanName || 'Server'}</span>
      ${latencyText ? `<span class="ghost-latency">${latencyText}</span>` : ''}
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
      isDraggingServer = false;
      draggedServerLink = null;
      draggedServerGroup = null;
    }, 100);
  });

  item.addEventListener('dragover', (e) => {
    if (!isDraggingServer || draggedServerGroup !== groupKey) return;
    e.preventDefault();
    e.stopPropagation();
    e.dataTransfer.dropEffect = 'move';

    if (draggedServerLink === link) return;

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
    if (!isDraggingServer || draggedServerGroup !== groupKey || !draggedServerLink) return;
    e.preventDefault();
    e.stopPropagation();

    item.classList.remove('drag-target-above', 'drag-target-below');

    if (draggedServerLink === link) return;

    const container = item.closest('.group-servers');
    if (!container) return;

    const draggedEl = Array.from(container.querySelectorAll('.server-item'))
      .find(el => el.dataset.link === draggedServerLink);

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
  item.appendChild(identityEl);
  item.appendChild(latencyEl);
  item.appendChild(tcpLatencyEl);
  item.appendChild(actionsEl);

  return item;
}

function makeActionBtn(icon, callback, isDelete = false) {
  const btn = document.createElement('button');
  btn.className = 'server-action-btn' + (isDelete ? ' delete' : '');
  btn.innerHTML = icon;
  btn.addEventListener('click', (e) => {
    e.stopPropagation();
    callback();
  });
  return btn;
}

function selectServer(link) {
  selectedServerLink = link;
  document.querySelectorAll('.server-item').forEach(el => {
    el.classList.toggle('selected', el.dataset.link === link);
    // Clear failed state when user interacts
    if (el.dataset.link !== connectedServerLink) {
      el.classList.remove('failed', 'processing');
    }
  });
  updateConnectBtnText();
}

// ===== Connection =====
let isConnectToLinkActive = false;

async function toggleConnection() {
  if (!selectedServerLink) {
    log(t('log.select_server_first'));
    return;
  }
  
  // ALWAYS allow forced disconnect if we are running or connecting to the selected server
  if ((isRunning || isConnectToLinkActive || isConnecting) && (connectedServerLink === selectedServerLink || !connectedServerLink)) {
    log(t('log.aborting'));
    isInvoking = true;
    updateConnectBtnText();
    try {
      await disconnect();
    } finally {
      isInvoking = false;
      updateConnectBtnText();
    }
    return;
  }

  if (isInvoking || isConnectToLinkActive) {
    log(t('log.processing_ui'));
    return;
  }

  isInvoking = true;
  updateConnectBtnText();

  try {
    if (isRunning) {
      if (connectedServerLink === selectedServerLink) {
        await disconnect();
      } else {
        log(t('log.switching'));
        await connectToLink(selectedServerLink, true);
      }
    } else {
      await connectToLink(selectedServerLink, false);
    }
  } finally {
    isInvoking = false;
    updateConnectBtnText();
  }
}

  async function connectToLink(link, seamless) {
  if (isConnectToLinkActive) {
    log(t('log.in_progress'));
    return;
  }
  isConnectToLinkActive = true;

  if (connectedServerLink && connectedServerLink !== link) {
      const oldItem = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
      if (oldItem) oldItem.classList.remove('connected', 'processing', 'timeout');
      if (typeof resetTelemetryHistory === 'function') resetTelemetryHistory();
    }

    connectedServerLink = link;
  log(t('log.configuring_core', null, {link: link.substring(0, 40)}));

  const tunMode = tunToggle.checked;

  isRunning = true;
  isConnecting = true;
  isTunRouted = false;
  connectStartTime = Date.now();
  updateConnectBtnText();
  
  updateSmartDash('processing');
  animateIpAndFlag('---.---.---.---', null);
  animateTextChange(document.getElementById('country-name'), t('status.checking'));
    
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
  if (item) {
    item.classList.remove('connected', 'failed', 'timeout');
    item.classList.add('processing');
  }

  if (tunMode) {
    try {
      const admin = await invoke('is_admin');
      if (!admin) {
          await invoke('toggle_tun', { enabled: true });
        
        const overlay = document.createElement('div');
        overlay.className = 'elevation-overlay';
        overlay.innerHTML = `<div class="elevation-dialog"><h3>${t('tun.admin_required')}</h3><p>${t('tun.admin_required_desc')}</p></div>`;
        document.body.appendChild(overlay);
        
        // Same handover as the TUN toggle, with the same failure mode: the promise is fired on
        // a timer nobody awaits, so a refused UAC leaves the sheet up and this connect's
        // isRunning/isConnecting flags set forever. The catch undoes both, which is also what
        // lets the user click Connect again -- with the flags still raised the button would
        // only log that a connection is already in progress.
        setTimeout(() => {
          invoke('restart_as_admin').catch((e) => {
            log(t('log.tun_elevation_failed', null, {err: e}));
            overlay.remove();
            isRunning = false;
            isConnecting = false;
            isConnectToLinkActive = false;
            const givingUpItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (givingUpItem) givingUpItem.classList.remove('processing');
            updateConnectBtnText();
            updateSmartDash('offline');
          });
        }, 3000);
        isConnectToLinkActive = false;
        return;
      }
    } catch (e) {
      // `is_admin` rejecting here used to fall through to a connect that needs elevation it
      // does not have. Report it and release the flags rather than silently connecting in
      // the wrong mode.
      log(t('log.tun_admin_check_failed', null, {err: e}));
      isRunning = false;
      isConnecting = false;
      isConnectToLinkActive = false;
      updateConnectBtnText();
      updateSmartDash('offline');
      return;
    }
  }

    try {
        const reuseTun = Boolean(seamless && tunMode);
        const result = await invoke('connect', { link, tunMode, reuseTun });
        
        if (!isRunning || connectedServerLink !== link) {
            log(t('log.aborted'));
            // The backend may still have brought the tunnel up by now. Leaving
            // isConnecting set here is what pinned the UI on "Connecting" after a
            // proxy-only toggle: we hold the in-progress guard, so no other
            // connect is running, and the spinner has no owner left.
            isConnecting = false;
            updateConnectBtnText();
            const abortedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (abortedItem) abortedItem.classList.remove('processing');
            return;
        }

        if (result === null || result === undefined || result === 'ok' || result === true) {
          log(t('log.seamless'));
          
          if (!tunMode) {
            // Instantly update UI to Connected for proxy mode
            isConnecting = false;
            isTunRouted = true;
            updateSmartDash('connected');
            
            const connectedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (connectedItem) {
              connectedItem.classList.remove('processing', 'failed', 'timeout');
              connectedItem.classList.add('connected');
            }
          } else {
            // For TUN mode, keep processing until checkIp verifies connectivity
            isConnecting = true;
            isTunRouted = false;
            updateSmartDash('processing');
            const connectedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
            if (connectedItem) {
              connectedItem.classList.remove('connected', 'failed', 'timeout');
              connectedItem.classList.add('processing');
            }
          }
          
          // Backend already awaited old-core exit, verified port 2080/2081 readiness, and reset
          // the pooled client — fire IP geolocation and live ping immediately in parallel so
          // both Proxy and TUN modes flip to Connected + real ms without waiting for the 4s timer.
          checkIp(true);
          runLivePing();
          // The new link may carry a transport the app rules cannot ride on.
          refreshProcessRuleWarning();
      try { await invoke('save_last_connection', { link, tunMode }); } catch (_) {}
      
      // Start real live traffic tracking via clash API
      startTrafficTracking(link);
    } else {
      log(t('log.failed_prefix', null, {err: result}));
      forceShowLogs();
      const item = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
      if (item) {
        item.classList.remove('processing', 'connected');
      }
      await disconnect();
    }
  } catch (e) {
    if (errorTag(e) === 'log.tun_start_failed' || errorTag(e) === 'log.tun_adapter_unstable') {
      await tunFellBackToProxy(link, e);
      return;
    }
    log(t('log.error_prefix', null, {err: e}));
    forceShowLogs();
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
    if (item) {
      item.classList.remove('processing', 'connected');
    }
    await disconnect();
  } finally {
    isConnectToLinkActive = false;
  }
}

let trafficController = null;

async function startTrafficTracking(link) {
  if (trafficController) {
    trafficController.abort();
  }
  trafficController = new AbortController();
  
  // Helper: get local YYYY-MM-DD date string (not UTC)
  function getLocalDate() {
    const now = new Date();
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, '0');
    const d = String(now.getDate()).padStart(2, '0');
    return `${y}-${m}-${d}`;
  }
  function getLocalHour() {
    const now = new Date();
    const y = now.getFullYear();
    const m = String(now.getMonth() + 1).padStart(2, '0');
    const d = String(now.getDate()).padStart(2, '0');
    const h = String(now.getHours()).padStart(2, '0');
    return `${y}-${m}-${d} ${h}:00`;
  }
  
  let retryCount = 0;
  const maxRetries = 15; // Up to 15 seconds of retrying
  
  const connectAndRead = async () => {
    try {
      const response = await fetch('http://127.0.0.1:9090/traffic', { signal: trafficController.signal });
      retryCount = 0; // Connected successfully, reset
      const reader = response.body.getReader();
      const decoder = new TextDecoder();
      
      while (isRunning && connectedServerLink === link) {
        const { done, value } = await reader.read();
        if (done) break;
        const chunks = decoder.decode(value, { stream: true }).split('\n');
        for (const chunk of chunks) {
          if (!chunk.trim()) continue;
          try {
            const data = JSON.parse(chunk);
              const speed = data.up + data.down;
              const up = data.up || 0;
              if (speed > 0) {
                const date = getLocalDate();
                const hour = getLocalHour();
                const item = Array.from(document.querySelectorAll('.server-item')).find(el => el.dataset.link === link);
                const group = item ? item.dataset.group : null;
                invoke('add_live_traffic', { link, group, speed, upload: up, date, hour }).then(res => {
                  if (res) {
                    // Update group (subscription) UI live
                    if (group) {
                      const hash = hashCode(group);
                      const usageEl = document.getElementById(`client-usage-${hash}`);
                      if (usageEl) {
                        usageEl.textContent = formatBytes(res.group_total);
                      }
                      const uploadEl = document.getElementById(`client-upload-${hash}`);
                      if (uploadEl) {
                        uploadEl.textContent = formatBytes(res.group_upload);
                      }
                    }
                  }
                }).catch(console.error);
                
                // Update Smart Dash live speed
                const dashStats = document.getElementById('smart-dash-stats');
                if (dashStats) {
                  const currentTotalMatch = dashStats.textContent.match(/Total: (.*?)(?: \||$)/);
                  if (currentTotalMatch) {
                    // Visual estimation for dash, actual precise update happens periodically
                  }
                }
              }
          } catch (e) {}
        }
      }
    } catch (err) {
      if (err.name === 'AbortError' || !isRunning || connectedServerLink !== link) return;
      // Retry: the clash_api may not be ready yet (core startup delay)
      if (retryCount < maxRetries) {
        retryCount++;
        setTimeout(connectAndRead, 1000);
      }
    }
  };
  
  connectAndRead();
}

// The backend tags the errors it raises after already saving the session: "i18n:<key>" for
// a self-contained message, or "i18n:<key>|<detail>" when it also has a raw cause to show.
// i18n.js owns the protocol; this is the read side for the error handlers below.
function errorTag(e) {
  return isTaggedError(e) ? e.slice(5).split('|', 2)[0] : null;
}

// A TUN failure that reaches the frontend is not a failed connection: the backend fell back
// to the system proxy and the core is up, so disconnecting here would hang up a working
// session one line after telling the user it still works. Settle the UI into the state the
// machine is actually in -- proxy mode, TUN switch off -- and leave the session alone.
async function tunFellBackToProxy(link, e) {
  const connectedItem = document.querySelector(`.server-item[data-link="${CSS.escape(link)}"]`);
  if (connectedItem) connectedItem.classList.remove('processing');
  isRunning = true;
  isConnecting = false;
  isReconnecting = false;
  connectedServerLink = link;
  isTunRouted = false;
  updateSmartDash('connected');
  updateConnectBtnText();
  syncTunSwitchFromBackend();
  // Proxy mode can carry the per-app rules a TUN adapter could not, so a warning that was
  // showing a beat ago no longer applies.
  refreshProcessRuleWarning();
  startTrafficTracking(link);
  try { await invoke('save_last_connection', { link, tunMode: false }); } catch (_) {}
  setTimeout(() => checkIp(true), 200);
  log(e);
  forceShowLogs();
}

async function disconnect() {
  try {
    await invoke('disconnect');
    await invoke('save_last_connection', { link: "", tunMode: false });
  } catch (_) {}

  isRunning = false;
  isConnecting = false;
  isReconnecting = false;
  if (trafficController) trafficController.abort();
  
  if (connectedServerLink) {
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
    if (item) {
      item.classList.remove('connected', 'processing', 'timeout');
    }
  }
  
  connectedServerLink = null;
  consecutivePingFailures = 0;
  isConnectToLinkActive = false;
  // Nothing is connected, so any rule that looked inert has nothing to warn about now.
  refreshProcessRuleWarning();

  // Instantly update the UI to offline/online state
  if (baseIp) {
    updateSmartDash('online');
    animateIpAndFlag(baseIp, null);
  } else {
    updateSmartDash('offline');
    animateIpAndFlag('---.---.---.---', null);
  }
  ipAddress.title = '';

  updateConnectBtnText();
  
  // Background task: check local IP and update flag/country
  // The disconnect that fired this is not awaited anywhere, so a user who reconnects in the
  // second or two this request takes is fully connected again by the time it lands. Applying
  // the result unconditionally would then flip a live dashboard back to READY and paint the
  // unproxied IP on top of the real one, where it stays -- nothing else in the UI repaints the
  // IP on its own. Capture what was connected when this started and drop the result if it is
  // no longer this disconnect's world.
  const disconnectToken = ++checkIpToken;
  invoke('check_ip', { useProxy: false }).then(data => {
    if (disconnectToken !== checkIpToken) return;
    if (isRunning || connectedServerLink) return;
    const parsed = typeof data === 'string' ? JSON.parse(data) : data;
    if (parsed.query) {
      // The sidecar is in no hurry to die, and while it is still up this request rides it even
      // though it asked for no proxy. Painting the tunnel's exit IP as the local one would make
      // the next connect compare the real proxied IP against it and report no routing.
      if (parsed.tun_routed) return;
      animateTextChange(countryName, parsed.country || t('dock.unknown_country'));
      const code = (parsed.countryCode || '').toLowerCase();
      let flagSrc = null;
      if (code && code !== 'unknown') {
        flagSrc = `https://flagcdn.com/w40/${code}.png`;
      }
      animateIpAndFlag(parsed.query || '---.---.---.---', flagSrc);
      baseIp = parsed.query;
      updateSmartDash('online');
    }
  }).catch(() => {});
}

function updateConnectBtnText() {
  const btnConnect = document.getElementById('btn-connect');
  if (!btnConnect) return;
  const textSpan = btnConnect.querySelector('.connect-text');

  if (!selectedServerLink) {
    // Nothing is selected. This used to early-return and keep whatever label a previous
    // selection had painted, so deleting the connected server left a button reading
    // "Disconnect" that only logged "select a server first" when clicked -- a control that
    // explains neither its state nor why it does nothing.
    if (textSpan) textSpan.textContent = t('common.connect');
    btnConnect.classList.remove('disconnect');
    const group = document.getElementById('lcd-capsule');
    if (group) group.classList.remove('disconnect');
    return;
  }

  if (isRunning) {
    if (selectedServerLink === connectedServerLink) {
      if (textSpan) textSpan.textContent = t('common.disconnect');
      btnConnect.classList.add('disconnect');
      const group = document.getElementById('lcd-capsule');
      if (group) group.classList.add('disconnect');
    } else {
      if (textSpan) textSpan.textContent = t('common.switch_server');
      btnConnect.classList.remove('disconnect');
      const group = document.getElementById('lcd-capsule');
      if (group) group.classList.remove('disconnect');
    }
  } else {
    if (textSpan) textSpan.textContent = t('common.connect');
    btnConnect.classList.remove('disconnect');
    const group = document.getElementById('lcd-capsule');
    if (group) group.classList.remove('disconnect');
  }
}

// ===== IP Check =====
// Bumped by every connect and every disconnect, so an in-flight `check_ip` can tell whether
// the state it was launched against is still the state on screen. See `disconnect` for why a
// late result is worse than no result.
let checkIpToken = 0;

async function checkIp(useProxy) {
  if (useProxy && !isRunning) return;

  const myToken = ++checkIpToken;
  try {
    const data = await invoke('check_ip', { useProxy });
    if (useProxy && !isRunning) return; // Disconnected while awaiting
    if (myToken !== checkIpToken) return; // A later connect or disconnect superseded this one
    
    const parsed = typeof data === 'string' ? JSON.parse(data) : data;

    if (parsed.error) {
      if (isRunning && isConnecting) {
        if (Date.now() - connectStartTime > 15000) {
          log(t('log.timeout_unreachable'));
          isConnecting = false;
          consecutivePingFailures = 4; // Force ping failure state so it matches
          updateSmartDash('timeout');
          
          if (connectedServerLink) {
            const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
            if (item) {
              item.classList.remove('processing', 'connected');
              item.classList.add('timeout');
            }
          }
          return;
        }
        const pollInterval = (Date.now() - connectStartTime < 3000) ? 250 : 500;
        setTimeout(() => checkIp(useProxy), pollInterval);
        return;
      }
      animateTextChange(countryName, t('dock.ip_failed'));
      animateIpAndFlag(t('dock.ip_failed'), 'data:image/svg+xml;charset=utf-8,%3Csvg xmlns=%22http://www.w3.org/2000/svg%22 viewBox=%220 0 24 24%22 fill=%22%2394a3b8%22%3E%3Cpath d=%22M12 2C6.48 2 2 6.48 2 12s4.48 10 10 10 10-4.48 10-10S17.52 2 12 2zm-1 17.93c-3.95-.49-7-3.85-7-7.93 0-.62.08-1.21.21-1.79L9 15v1c0 1.1.9 2 2 2v1.93zm6.9-2.54c-.26-.81-1-1.39-1.9-1.39h-1v-3c0-.55-.45-1-1-1H8v-2h2c.55 0 1-.45 1-1V7h2c1.1 0 2-.9 2-2v-.41c2.93 1.19 5 4.06 5 7.41 0 2.08-.8 3.97-2.1 5.39z%22/%3E%3C/svg%3E');
      return;
    }

    if (isRunning && isConnecting) {
      // A TUN adapter routes the app's own unproxied requests too, so this probe reports the
      // tunnel's exit IP and the comparison underneath can only ever agree. In that mode "traffic
      // is not being routed" is undecidable from two IPs that cannot differ, so the test is
      // skipped rather than allowed to call a working tunnel a timeout.
      if (!useProxy && !parsed.tun_routed && baseIp && parsed.query === baseIp) {
        if (Date.now() - connectStartTime > 15000) {
          log(t('log.timeout_routing'));
          isConnecting = false;
          consecutivePingFailures = 4;
          updateSmartDash('timeout');
          
          if (connectedServerLink) {
            const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
            if (item) {
              item.classList.remove('processing', 'connected');
              item.classList.add('timeout');
            }
          }
          return;
        }
        const pollInterval2 = (Date.now() - connectStartTime < 3000) ? 250 : 500;
        setTimeout(() => checkIp(useProxy), pollInterval2);
        return;
      }

      if (!isTunRouted) {
        isTunRouted = true;
        runLivePing();
      }
    }

    if (isRunning) {
      if (!useProxy) {
        // The probe that asks for no proxy still rides a live TUN adapter, so in that mode its
        // address is the tunnel's exit and storing it here would poison the comparison above
        // for the whole session.
        if (parsed.query && !baseIp && !parsed.tun_routed) baseIp = parsed.query;
        return; // Prevent delayed local IP check from overwriting VPN IP
      }

      if (isConnecting && isTunRouted) {
        consecutiveReconnects = 0;
        log(t('log.connected_ip', null, {ip: parsed.query}));
      } else if (!isConnecting && !testingActive) {
        // Do not overwrite ping
      }
    } else {
      // Not connected but got an IP — we're online (just idle)
      if (!useProxy) {
        // A sidecar still winding down answers this probe through the tunnel, so the address is
        // not the machine's own. Leaving baseIp empty shows no IP rather than recording one the
        // next connect would compare its proxied IP against.
        if (!parsed.tun_routed) {
          updateSmartDash('online');
          baseIp = parsed.query;
        }
      }
    }

    animateTextChange(countryName, parsed.country || t('dock.unknown_country'));
    const code = (parsed.countryCode || '').toLowerCase();
    let flagSrc = null;
    if (code && code !== 'unknown') {
      flagSrc = `https://flagcdn.com/w40/${code}.png`;
    }
    animateIpAndFlag(parsed.query || '---.---.---.---', flagSrc);
  } catch (e) {
    if (isRunning && isConnecting) {
      if (Date.now() - connectStartTime > 12000) {
        log(t('log.timeout_network'));
        isConnecting = false;
        consecutivePingFailures = 4;
        updateSmartDash('timeout');
        
        if (connectedServerLink) {
          const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
          if (item) {
            item.classList.remove('processing', 'connected');
            item.classList.add('timeout');
          }
        }
        return;
      }
      const pollInterval3 = (Date.now() - connectStartTime < 3000) ? 250 : 500;
      setTimeout(() => checkIp(useProxy), pollInterval3);
    }
  }
}

// ===== Live Ping =====
// The `.ping-off` class this used to toggle has no CSS rule, so it did nothing. The
// badge actually reflects the setting inside updateSmartDash (static "LIVE" vs. the
// live ms value), so re-rendering the dash is what makes the toggle visible.
function applyLivePingToggle() {
  updateSmartDash(_lastDashState, _lastDashPing);
}

let livePingInFlight = false;
let livePingInFlightSince = 0;

async function runLivePing() {
  if (!isRunning || !connectedServerLink) {
    updateLivePingLabel(null);
    return;
  }

  // Prevent overlapping live-ping probes (e.g. when WebView2 unthrottles background timers
  // on window restore or a slow probe crosses the 4s tick) from stacking consecutive failures.
  if (livePingInFlight && Date.now() - livePingInFlightSince < 12000) {
    return;
  }
  livePingInFlight = true;
  livePingInFlightSince = Date.now();

  const currentLink = connectedServerLink;
  const pingStartTime = Date.now();
  try {
    const latency = await invoke('get_live_ping', { link: currentLink });
    if (currentLink === connectedServerLink && connectStartTime <= pingStartTime) {
      updateLivePingLabel(latency);
    }
  } catch (_) {
    if (currentLink === connectedServerLink && connectStartTime <= pingStartTime) {
      updateLivePingLabel(null);
    }
  } finally {
    livePingInFlight = false;
  }
}

function updateLivePingLabel(latency) {
  if (!isRunning || !connectedServerLink) {
    consecutivePingFailures = 0;
    return;
  }

  if (latency === null || latency === 'Timeout' || latency === undefined) {
    consecutivePingFailures++;
    if (!isConnecting && typeof recordTelemetrySample === 'function') {
      recordTelemetrySample(false, null);
    }
    
    if (consecutivePingFailures >= 4) {
      log(t('log.may_be_unreachable'));
      if (isConnecting) {
        isConnecting = false; // Give up loading state and show timeout visually
      }
      updateSmartDash('timeout');
      
      if (connectedServerLink) {
        const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
        if (item) {
          item.classList.remove('processing');
          item.classList.remove('connected');
          item.classList.add('timeout');
        }
      }
    } else {
      if (isConnecting) {
        updateSmartDash('processing');
      } else {
        // Suppress transient 'Timeout' error state to prevent UI flashing.
        // It smoothly preserves the last known ping value until the max failure limit is reached.
        updateSmartDash('connected', null);
      }
    }
    return;
  }

  const wasTimedOut = consecutivePingFailures >= 4;
  consecutivePingFailures = 0;

  const ms = typeof latency === 'number' ? latency : parseInt(latency);
  if (Number.isFinite(ms) && ms > 0 && typeof recordTelemetrySample === 'function') {
    recordTelemetrySample(true, ms);
  }

  if (wasTimedOut) {
    // Auto-refresh IP/country badge if we just recovered from a transient timeout state
    const curIp = document.getElementById('ip-address')?.textContent || '';
    if (!curIp || curIp.includes('---') || curIp === t('dock.ip_failed')) {
      checkIp(true);
    }
  }
  
  if (connectedServerLink && (!isConnecting || isTunRouted)) {
    const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
    if (item) {
      item.classList.remove('processing');
      item.classList.remove('timeout');
      item.classList.add('connected');
    }
  }
  
  if (isConnecting) {
    // A valid positive latency proves end-to-end HTTPS traffic is already flowing through the
    // new tunnel — flip to Connected + live ms immediately while checkIp updates the IP/country badge.
    isTunRouted = true;
    isConnecting = false;
    if (connectedServerLink) {
      const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
      if (item) {
        item.classList.remove('processing');
        item.classList.remove('timeout');
        item.classList.add('connected');
      }
    }
    updateSmartDash('connected', ms);
  } else {
    updateSmartDash('connected', ms);
  }
}

// ===== Crash Monitor =====
let isReconnecting = false;
let consecutiveReconnects = 0;

async function checkCoreHealth() {
  // A mode switch holds the backend's reload lock for as long as it is bringing the adapter up,
  // and `revive_tun` takes the same lock. A beat that fires mid-switch queues a repair behind a
  // supervised bring-up that will report its own outcome, and the next beat queues another. Each
  // one then runs its own reload once the lock is free, so a slow adapter stopped being slow and
  // became a freeze. `isConnecting` is set for the whole switch in `handleTunToggle` and cleared
  // on every path out of it.
  if (!isRunning || isReconnecting || isConnectToLinkActive || isConnecting) return;

  try {
    const alive = await invoke('is_core_alive');
      if (!alive) {
        // A TUN session is two processes: the adapter and the core beneath it. Losing the adapter
        // used to be answered by reconnecting, which kills the core as well -- the session dies
        // over one replaceable process, and that is the "the connection dies" half of TUN mode.
        // Ask for the adapter alone back first. It reports whether the session survived without a
        // reconnect; a session it cannot repair returns false and takes the reconnect below.
        let revived = false;
        try {
          revived = await invoke('revive_tun');
        } catch (e) {
          // The reload lands in proxy mode when the adapter will not stay up, and the backend tags
          // the error for a human message. Log it and let the reconnect decide whether it is still
          // needed -- the liveness re-check below is what stops a needless one.
          log(e);
          // The backend cleared its TUN flag on the way down, and the switch has to agree before
          // the reconnect below reads it: `connectToLink` takes its mode from this checkbox, so a
          // stale ON sends the repair straight back into the same adapter that just failed.
          await syncTunSwitchFromBackend();
          revived = false;
        }

        if (revived) {
          // The adapter is a new process, so the routes it published are new too; the dashboard is
          // otherwise showing the latency of an adapter that no longer exists.
          isTunRouted = true;
          consecutivePingFailures = 0;
          // `revive_tun` reports success only once the adapter has installed a default route, so
          // the dashboard can settle on the real state right away rather than on a process that
          // is alive but still coming up. Without this the poll's next beat would repaint a
          // latency for a tunnel that is not carrying anything yet.
          updateSmartDash('connected');
          return;
        }

        // The session really is gone, or the reload could not save it. Re-check liveness before
        // reconnecting: a sidecar the reload repaired between the two calls leaves nothing to do,
        // and reconnecting anyway is the needless disconnect this whole branch exists to avoid.
        if (await invoke('is_core_alive')) {
          // The reload put the session into proxy mode when it could not bring the adapter back,
          // and this is the only path that knows. `isTunRouted` is still true from before and the
          // ping label below believes it, so the dashboard keeps advertising a tunnel over a
          // machine that routes through the system proxy.
          if (isTunRouted) {
            isTunRouted = false;
            await syncTunSwitchFromBackend();
          }
          return;
        }

        // Save the link before any state changes
        const savedLink = connectedServerLink;
        if (!savedLink) return;
        
        isReconnecting = true;
        consecutiveReconnects++;
        updateSmartDash('processing');
        
        if (consecutiveReconnects > 3) {
          log(t('log.core_start_failed', null, {count: consecutiveReconnects}));
          isReconnecting = false;
          isRunning = false;
          // Cleared before the disconnect is awaited rather than after: until that async call
          // lands, isRunning is still true, so the next 2s poll saw a dead core and started
          // another reconnect cycle on top of this give-up -- the two took turns logging
          // "failed" and "reconnecting" indefinitely.
          await disconnect();
          return;
        }

        log(t('log.core_reconnecting', null, {count: consecutiveReconnects, link: savedLink.substring(0, 40)}));
        
        // Wait a moment then reconnect
        setTimeout(async () => {
          if (isConnectToLinkActive || !isReconnecting) {
              log(t('log.reconnect_aborted'));
              isReconnecting = false;
              return;
          }
          try {
            connectedServerLink = null; // Reset so connectToLink works clean
            isRunning = false;
            isConnecting = false;
            selectedServerLink = savedLink;
            await connectToLink(savedLink, false);
            isReconnecting = false;
            // We do not reset consecutiveReconnects here; we wait for a successful connection to do it.
          } catch (e) {
            log(t('log.reconnect_failed', null, {err: e}));
            // Restore state for next retry attempt
            connectedServerLink = savedLink;
            isRunning = true; // Keep health check alive
            isReconnecting = false;
            // The next health check (every 2s) will detect core is dead and retry
          }
        }, 2000);
      }
  } catch (_) {}
}

// ===== Latency Testing =====
let shouldStopTesting = false;

async function testAllLatency() {
  if (testingActive) {
    shouldStopTesting = true;
    invoke('cancel_latency_tests').catch(()=>{});
    if (btnTest) { btnTest.textContent = t('ping.stopping'); btnTest.disabled = true; }
    return;
  }

  testingActive = true;
  shouldStopTesting = false;
  await invoke('start_latency_tests').catch(()=>{});
  if (btnTest) btnTest.textContent = t('ping.stop_testing');

  const links = [];
  document.querySelectorAll('.server-item').forEach(item => {
    links.push(item.dataset.link);
    const latEl = item.querySelector('.server-latency');
    if (latEl) updateLatencyDisplay(latEl, t('ping.testing'));
  });

  if (links.length === 0) {
    testingActive = false;
    shouldStopTesting = false;
    if (btnTest) { btnTest.disabled = false; btnTest.textContent = t('group.test_latency'); }
    return;
  }

  const maxConcurrency = 5;
  let currentIndex = 0;
  
  async function worker() {
    while (currentIndex < links.length && !shouldStopTesting) {
      const index = currentIndex++;
      const link = links[index];
      
      updateLatencyUi(link, 'Testing...');
      try {
        const result = await invoke('test_single_latency', { link });
        if (shouldStopTesting) { updateLatencyUi(link, ''); return; }
        const parsed = typeof result === 'string' ? JSON.parse(result) : result;
        const latency = parsed.latency !== undefined ? parsed.latency : parsed;
        updateLatencyUi(link, (typeof latency === 'number' && latency > 0) ? latency : -1);
      } catch (e) {
        if (!shouldStopTesting) updateLatencyUi(link, -1);
      }
    }
  }

  const workers = [];
  for (let i = 0; i < maxConcurrency; i++) {
    workers.push(worker());
  }

  await Promise.all(workers);

  if (shouldStopTesting) {
    const placeholder = t('ping.testing');
    document.querySelectorAll('.server-item').forEach(item => {
      const latEl = item.querySelector('.server-latency');
      if (latEl && (isElementLoading(latEl) || latEl.textContent === placeholder || latEl.textContent === '...')) {
        updateLatencyDisplay(latEl, '');
      }
    });
  }

  // The flags have to reset on every exit path, not just the stop path. This used to call a
  // `finishLatencyTest` that does not exist anywhere in the app, so the normal completion threw
  // here, `testingActive` stayed true, and pingSingleItem/pingGroup have been silently refusing
  // to run ever after -- they gate on that flag.
  testingActive = false;
  shouldStopTesting = false;
}

function isLatencyLoadingValue(val) {
  if (typeof val !== 'string') return false;
  const trimmed = val.trim();
  return trimmed === '...' || trimmed === 'Testing...' || trimmed === t('ping.testing') || trimmed === '__loading__';
}

function isElementLoading(el) {
  return !!(el && el.classList && el.classList.contains('is-loading'));
}

function createGlowLoaderMarkup() {
  return '<span class="latency-spinner-wrap" aria-hidden="true"><span class="latency-spinner-track"></span><span class="latency-spinner"></span></span>';
}

// iPhone-style 4 ascending cellular signal bars for group latency test
const GROUP_PING_ICON_SVG = '<svg width="15" height="15" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true"><rect x="3" y="15.5" width="3" height="5.5" rx="1.2"></rect><rect x="8" y="12" width="3" height="9" rx="1.2"></rect><rect x="13" y="8" width="3" height="13" rx="1.2"></rect><rect x="18" y="3.5" width="3" height="17.5" rx="1.2"></rect></svg>';
// Sleek orbital radar ring with subtle center stop glyph while testing (no flashing red square)
const GROUP_TESTING_ICON_SVG = '<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-linecap="round"><circle cx="12" cy="12" r="8.5" stroke-width="1.75" opacity="0.2"></circle><path class="ping-orbit-ring" d="M12 3.5a8.5 8.5 0 0 1 8.1 5.95" stroke-width="2.1"></path><rect class="ping-orbit-core" x="9.5" y="9.5" width="5" height="5" rx="1.2" fill="currentColor" stroke="none"></rect></svg>';
// Crisp circular refresh icon for one-click subscription update beside latency antenna
const GROUP_UPDATE_ICON_SVG = '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M21 12a9 9 0 0 0-9-9 9.75 9.75 0 0 0-6.74 2.74L3 8"></path><path d="M3 3v5h5"></path><path d="M3 12a9 9 0 0 0 9 9 9.75 9.75 0 0 0 6.74-2.74L21 16"></path><path d="M16 16h5v5"></path></svg>';

let updatingSubGroups = new Set();
let activePingRunId = 0;
let activePingGroupKey = null;
let activePingAnswered = new Set();
let activePingLinks = new Set();
let activePingResults = new Map();

function setGroupPingBtnVisual(btn, isActive) {
  if (!btn) return;
  btn.classList.toggle('is-testing', !!isActive);
  btn.title = isActive ? t('group.stop') : t('group.test_latency');
  btn.innerHTML = isActive ? GROUP_TESTING_ICON_SVG : GROUP_PING_ICON_SVG;
}

function updateGroupPingBtnByKey(groupKey, isActive) {
  if (!groupKey) return;
  const gEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  if (!gEl) return;
  setGroupPingBtnVisual(gEl.querySelector('.ping-all-btn'), isActive);
}

function clearLoadingSpinnersInGroup(groupKey, keepAnsweredSet = null) {
  if (!groupKey) return;
  const gEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  if (!gEl) return;
  gEl.querySelectorAll('.server-item').forEach(item => {
    if (keepAnsweredSet && keepAnsweredSet.has(item.dataset.link)) return;
    const latEl = item.querySelector('.server-latency:not(.tcp)');
    if (latEl && (isElementLoading(latEl) || latEl.textContent === '...' || latEl.textContent === 'Testing...')) {
      updateLatencyDisplay(latEl, '', { animate: false });
    }
  });
}

function stopActiveGroupPing() {
  const prevGroup = activePingGroupKey;
  activePingRunId++;
  activePingGroupKey = null;
  activePingAnswered = new Set();
  activePingLinks = new Set();
  activePingResults = new Map();
  testingActive = false;
  shouldStopTesting = true;
  invoke('cancel_latency_tests').catch(() => {});
  if (prevGroup) {
    updateGroupPingBtnByKey(prevGroup, false);
    clearLoadingSpinnersInGroup(prevGroup, null);
  }
}

async function pingSingleItem(link) {
  // Single-server pings run on isolated OS-allocated ports and are independent of group tests.
  updateLatencyUi(link, '__loading__');

  try {
    const result = await invoke('test_single_latency', { link });
    const parsed = typeof result === 'string' ? JSON.parse(result) : result;
    const latency = parsed.latency !== undefined ? parsed.latency : parsed;
    updateLatencyUi(link, (typeof latency === 'number' && latency > 0) ? latency : -1);
  } catch (e) {
    updateLatencyUi(link, -1);
  }
}

function updateGroupLatencyUi(groupKey, link, latency) {
  const gEl = groupKey
    ? document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`)
    : null;
  if (!gEl) {
    updateLatencyUi(link, latency);
    return;
  }
  let matched = false;
  gEl.querySelectorAll('.server-item').forEach(item => {
    if (item.dataset.link !== link) return;
    const latEl = item.querySelector('.server-latency:not(.tcp)');
    if (latEl) {
      updateLatencyDisplay(latEl, latency, { animate: true });
      matched = true;
    }
  });
  if (!matched) {
    updateLatencyUi(link, latency);
  }
}

function updateLatencyUi(link, latency) {
  let matched = false;
  document.querySelectorAll('.server-item').forEach(item => {
    if (item.dataset.link !== link) return;
    const latEl = item.querySelector('.server-latency:not(.tcp)');
    if (latEl) {
      updateLatencyDisplay(latEl, latency, { animate: true });
      matched = true;
    }
  });
  if (!matched) {
    const hash = hashCode(link);
    const el = document.getElementById(`latency-${hash}`);
    if (el) updateLatencyDisplay(el, latency, { animate: true });
  }
}

function updateLatencyDisplay(el, latency, opts = {}) {
  if (!el) return;
  const animate = opts.animate !== false;
  const wantLoading = isLatencyLoadingValue(latency);

  if (wantLoading) {
    if (isElementLoading(el)) return;
    el.className = 'server-latency is-loading';
    el.innerHTML = createGlowLoaderMarkup();
    return;
  }

  // Always update synchronously so cleanup loops never mistake an answered chip for still-loading.
  if (latency === null || latency === undefined || latency === '') {
    el.textContent = '';
    el.className = 'server-latency';
    return;
  }

  let colorCls = 'red';
  let text = '-1 ms';
  if (typeof latency === 'number') {
    if (latency <= 0) {
      text = '-1 ms';
      colorCls = 'red';
    } else if (latency < 500) {
      text = `${latency} ms`;
      colorCls = 'green';
    } else {
      text = `${latency} ms`;
      colorCls = 'yellow';
    }
  } else {
    const raw = String(latency).trim();
    text = raw.toLowerCase() === 'error' ? '-1 ms' : raw;
    colorCls = 'red';
  }

  el.textContent = text;
  el.className = `server-latency ${colorCls}` + (animate ? ' latency-fade-in' : '');
}

// ===== Settings =====
// The one list of schemes this client can import. Both the smart-add box and the import modal
// classify pasted text against it, so a second copy anywhere would drift and silently stop
// recognising a scheme the parser still accepts.
const PROXY_PREFIXES = ['vless://', 'vmess://', 'ss://', 'trojan://', 'hy2://', 'hysteria2://', 'tuic://'];

async function handleSmartAdd() {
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

async function updateAllSubscriptions(force) {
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

async function deleteServer(groupKey, link) {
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
    if (selectedServerLink === link) {
      selectedServerLink = null;
    }
    await refreshServerList();
  } catch (e) {
    log(t('log.delete_failed', null, {err: e}));
    await refreshServerList();
  }
}

async function deleteSubscription(groupKey) {
  try {
    await invoke('delete_subscription', { groupKey });
    log(t('log.sub_removed'));
    await refreshServerList();
  } catch (e) {
    log(t('log.delete_sub_failed', null, {err: e}));
  }
}

async function updateSingleSubscription(groupKey) {
  if (updatingSubGroups.has(groupKey)) return;
  updatingSubGroups.add(groupKey);

  const btnId = `group-update-${hashCode(groupKey)}`;
  const btn = document.getElementById(btnId);
  if (btn) btn.classList.add('updating');

  const groupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  const headerEl = groupEl ? groupEl.querySelector('.group-header') : null;
  const headerUpdateBtn = headerEl ? headerEl.querySelector('.group-update-btn') : null;
  if (headerEl) headerEl.classList.add('is-updating');
  if (headerUpdateBtn) headerUpdateBtn.classList.add('is-updating');

  try {
    await invoke('update_subscription', { url: groupKey });
    updatingSubGroups.delete(groupKey);
    await refreshServerList();
    log(t('log.sub_updated', null, {name: (groupKey.split('/')[2] || groupKey)}));
  } catch (e) {
    updatingSubGroups.delete(groupKey);
    log(t('log.update_failed', null, {err: e}));
  }

  const freshGroupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  const freshHeader = freshGroupEl ? freshGroupEl.querySelector('.group-header') : null;
  const freshHeaderBtn = freshHeader ? freshHeader.querySelector('.group-update-btn') : null;
  if (freshHeader) freshHeader.classList.remove('is-updating');
  if (freshHeaderBtn) freshHeaderBtn.classList.remove('is-updating');
  if (headerEl) headerEl.classList.remove('is-updating');
  if (headerUpdateBtn) headerUpdateBtn.classList.remove('is-updating');
  if (btn) btn.classList.remove('updating');
}

async function pingGroup(groupKey) {
  // If another group test is currently running, cleanly cancel it first so switching
  // groups or restarting immediately after Stop never locks up or hangs.
  if (activePingGroupKey !== null) {
    stopActiveGroupPing();
  }

  const groupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
  if (!groupEl) return;

  // Expand if collapsed
  if (groupEl.classList.contains('collapsed')) {
    collapsedGroups[groupKey] = false;
    groupEl.classList.remove('collapsed');
  }

  const items = groupEl.querySelectorAll('.server-item');
  const links = [];
  items.forEach(item => {
    links.push(item.dataset.link);
    const latEl = item.querySelector('.server-latency:not(.tcp)');
    if (latEl) updateLatencyDisplay(latEl, '__loading__', { animate: true });
  });

  if (links.length === 0) return;

  const runId = ++activePingRunId;
  activePingGroupKey = groupKey;
  activePingAnswered = new Set();
  activePingLinks = new Set(links);
  activePingResults = new Map();
  testingActive = true;
  shouldStopTesting = false;
  updateGroupPingBtnByKey(groupKey, true);

  try {
    const results = await invoke('test_all_latency', { links, runId });
    if (runId !== activePingRunId) return; // Cancelled or superseded while in flight

    const parsed = typeof results === 'string' ? JSON.parse(results) : results;
    for (const [link, latency] of Object.entries(parsed)) {
      if (!activePingAnswered.has(link) || (latency > 0 && (activePingResults.get(link) || -1) <= 0)) {
        activePingAnswered.add(link);
        activePingResults.set(link, latency);
        updateGroupLatencyUi(groupKey, link, latency);
      }
    }
    // Never leave an unanswered server stuck blank if the batch run finished cleanly without cancellation.
    for (const link of links) {
      if (!activePingAnswered.has(link)) {
        activePingAnswered.add(link);
        activePingResults.set(link, -1);
        updateGroupLatencyUi(groupKey, link, -1);
      }
    }
  } catch (e) {
    console.error('Multi-server latency test failed:', e);
    log(`Latency test error: ${e}`);
    if (runId !== activePingRunId) return;
    links.forEach(link => {
      if (!activePingAnswered.has(link)) {
        activePingAnswered.add(link);
        activePingResults.set(link, -1);
        updateGroupLatencyUi(groupKey, link, -1);
      }
    });
  } finally {
    if (runId === activePingRunId) {
      clearLoadingSpinnersInGroup(groupKey, activePingAnswered);
      updateGroupPingBtnByKey(groupKey, false);
      activePingGroupKey = null;
      activePingLinks = new Set();
      activePingResults = new Map();
      testingActive = false;
      shouldStopTesting = false;
    }
  }
}

// Reachability of every server in a group, measured by a raw TCP connect. Deliberately touches
// none of the state the real-delay path uses: `testingActive`, `shouldStopTesting` and the
// backend's CANCEL_TESTS all gate that path, and setting them here would cut short a real-delay
// test running at the same time. The backend bounds each connect itself, so there is no stop
// button to wire and no flag to leave stuck at true if this throws.
let tcpTestingActive = false;

async function tcpPingGroup(groupKey) {
  if (tcpTestingActive) return;
  tcpTestingActive = true;

  try {
    const groupEl = document.querySelector(`.sub-group[data-group-key="${CSS.escape(groupKey)}"]`);
    if (!groupEl) return;

    if (groupEl.classList.contains('collapsed')) {
      collapsedGroups[groupKey] = false;
      groupEl.classList.remove('collapsed');
    }

    const items = groupEl.querySelectorAll('.server-item');
    const links = [];
    items.forEach(item => {
      links.push(item.dataset.link);
      const latEl = item.querySelector('.server-latency.tcp');
      if (latEl) updateTcpLatencyDisplay(latEl, '__loading__', { animate: true });
    });

    const results = await invoke('test_all_tcp_ping', { links });
    const parsed = typeof results === 'string' ? JSON.parse(results) : results;
    const answered = new Set();

    const updateGroupTcp = (link, ms) => {
      let matched = false;
      groupEl.querySelectorAll('.server-item').forEach(item => {
        if (item.dataset.link !== link) return;
        const latEl = item.querySelector('.server-latency.tcp');
        if (latEl) {
          updateTcpLatencyDisplay(latEl, ms, { animate: true });
          matched = true;
        }
      });
      if (!matched) updateTcpLatencyUi(link, ms);
    };

    for (const [link, ms] of Object.entries(parsed)) {
      answered.add(link);
      updateGroupTcp(link, ms);
    }
    items.forEach(item => {
      if (answered.has(item.dataset.link)) return;
      const latEl = item.querySelector('.server-latency.tcp');
      if (latEl && isElementLoading(latEl)) {
        updateTcpLatencyDisplay(latEl, -1, { animate: true });
      }
    });
    log(t('log.tcp_ping_done'));
  } catch (e) {
    console.error('TCP ping test failed:', e);
  } finally {
    tcpTestingActive = false;
  }
}

function updateTcpLatencyUi(link, ms) {
  const el = document.getElementById(`tcp-latency-${hashCode(link)}`);
  if (el) updateTcpLatencyDisplay(el, ms, { animate: true });
}

function updateTcpLatencyDisplay(el, ms, opts = {}) {
  if (!el) return;
  const animate = opts.animate !== false;
  const wantLoading = isLatencyLoadingValue(ms);

  if (wantLoading) {
    if (isElementLoading(el)) return;
    el.className = 'server-latency tcp is-loading';
    el.innerHTML = createGlowLoaderMarkup();
    return;
  }

  if (ms === null || ms === undefined || ms === '') {
    el.textContent = '';
    el.className = 'server-latency tcp';
    return;
  }

  if (typeof ms === 'number') {
    if (ms < 0) {
      el.textContent = 'TCP —';
      el.className = 'server-latency tcp red' + (animate ? ' latency-fade-in' : '');
    } else {
      el.textContent = `TCP ${ms} ms`;
      el.className = 'server-latency tcp ' + (ms < 500 ? 'green' : 'yellow') + (animate ? ' latency-fade-in' : '');
    }
  } else {
    el.textContent = String(ms);
    el.className = 'server-latency tcp red' + (animate ? ' latency-fade-in' : '');
  }
}

async function clearData() {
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

// ===== TUN Toggle =====
let isTunSwitching = false;

// Puts the switch back where the backend actually has it. Every toggle flips the checkbox
// optimistically, and several paths below can fail after the flip; without this the control
// shows a mode the app never entered, and `get_tun_enabled` is otherwise read only once at
// startup, so the disagreement outlives the window.
async function syncTunSwitchFromBackend() {
  try {
    const enabled = await invoke('get_tun_enabled');
    if (tunToggle) {
      tunToggle.checked = !!enabled;
      updateTunUIState();
    }
  } catch (_) {}
}

async function handleTunToggle() {
  // The chip has no debounce of its own: each click dispatches a fresh `change`, and a mode
  // switch costs up to the readiness window. A second click while the first is still in flight
  // does not cancel it -- `switch_tun_mode` holds the reload lock for its whole run, so the two
  // serialize and the second one kills a sidecar the first one only just started, over a link the
  // user may have changed in between. Refusing the click is the only safe answer, and the flag is
  // cleared on every way out below rather than at one site.
  if (isTunSwitching) {
    log(t('log.processing_ui'));
    if (typeof syncTrayPopupState === 'function') syncTrayPopupState();
    return;
  }
  isTunSwitching = true;
  const done = () => { isTunSwitching = false; };

  const checked = tunToggle.checked;
  // Instantly update the visual micro-checkbox so the UI feels smooth and responsive
  updateTunUIState();

  if (checked) {
    try {
      const admin = await invoke('is_admin');
      if (!admin) {
        await invoke('toggle_tun', { enabled: true });
        // If toggled from the system tray while minimized, bring the main window up
        // so the elevation overlay is immediately visible instead of hidden behind tray.
        invoke('tray_action', { action: 'show' }).catch(() => {});

        const overlay = document.createElement('div');
        overlay.className = 'elevation-overlay';
        overlay.innerHTML = `<div class="elevation-dialog"><h3>${t('tun.admin_required')}</h3><p>${t('tun.admin_required_desc')}</p></div>`;
        document.body.appendChild(overlay);

        // The restart is fired on a timer rather than awaited, so a refused UAC or a backend
        // error rejects a promise nobody is watching and the sheet above is the last thing
        // painted. Attach the catch here so the failure is visible instead of permanent: the
        // overlay comes down, the switch goes back to the state the backend is actually in, and
        // the dashboard is not left pinned on a spinner for a restart that will not happen.
        setTimeout(() => {
          invoke('restart_as_admin').catch(async (e) => {
            log(t('log.tun_elevation_failed', null, {err: e}));
            overlay.remove();
            try { await invoke('toggle_tun', { enabled: false }); } catch (_) {}
            await syncTunSwitchFromBackend();
            if (isRunning || isConnecting) updateSmartDash('connected');
          });
        }, 3000);
        done();
        return;
      }
    } catch (e) {
      // `is_admin` itself can reject. Without this the toggle falls through to the plain
      // invoke below and silently tries to enable TUN without the elevation it needs.
      log(t('log.tun_admin_check_failed', null, {err: e}));
      syncTunSwitchFromBackend();
      done();
      return;
    }
  }

  try {
    await invoke('toggle_tun', { enabled: checked });
  } catch (e) {
    // The switch was flipped optimistically at the top of this function. A rejected write
    // leaves it showing the mode the backend never entered, and nothing else in the app
    // re-reads the setting after startup, so the disagreement would survive until restart.
    log(t('log.tun_toggle_failed', null, {err: e}));
    syncTunSwitchFromBackend();
    done();
    return;
  }

  // If connected, reconnect with new mode
  if (isRunning && connectedServerLink) {
    const modeStr = checked ? 'TUN' : 'System Proxy';
    log(t('log.switching_mode', null, {mode: modeStr}));
    
    const activeItem = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
    if (activeItem) {
      activeItem.classList.remove('connected', 'failed', 'timeout');
      activeItem.classList.add('processing');
    }
    updateSmartDash('processing');
    try {
      const linkToReconnect = connectedServerLink;
      
      isConnecting = true;
      isTunRouted = false;
      connectStartTime = Date.now();
      consecutivePingFailures = 0;
      
      try {
        await invoke('switch_tun_mode', { tunMode: checked, link: linkToReconnect });
        
        if (!isRunning || connectedServerLink !== linkToReconnect) {
            log(t('log.tun_switch_aborted'));
            isConnecting = false;
            done();
            return;
        }

        if (checked) {
          // In TUN mode: keep processing state on both the slot and dashboard until checkIp verifies connectivity!
          isConnecting = true;
          isTunRouted = false;
          updateSmartDash('processing');
          if (activeItem) {
            activeItem.classList.remove('connected', 'failed', 'timeout');
            activeItem.classList.add('processing');
          }
        } else {
          // Switched to proxy mode: system proxy is immediately active
          isConnecting = false;
          isTunRouted = true;
          updateSmartDash('connected');
          if (activeItem) {
            activeItem.classList.remove('processing', 'failed', 'timeout');
            activeItem.classList.add('connected');
          }
        }
        done();

        setTimeout(() => checkIp(true), 300);

        // Restart traffic tracking after seamless reconnect
        startTrafficTracking(linkToReconnect);
      } catch (e) {
        if (errorTag(e) === 'log.tun_start_failed' || errorTag(e) === 'log.tun_adapter_unstable') {
          await tunFellBackToProxy(linkToReconnect, e);
          done();
          return;
        }
        log(t('log.tun_switch_conn_failed', null, {err: e}));
        isConnecting = false;
        disconnect();
      } finally {
        isConnectToLinkActive = false;
      }
    } catch (e) {
      isConnecting = false;
      log(t('log.tun_switch_failed', null, {err: e}));
      if (consecutivePingFailures >= 4) {
        updateSmartDash('timeout');
      } else {
        updateSmartDash('connected'); // Revert to connected on failure
      }
      done();
    }
  }

  // The two paths above that fall out of the reconnect block instead of returning -- a toggle while
  // not connected, and a switch failure that is not the TUN-start fallback -- reach the end of the
  // function without passing any of the done() calls above. Re-clearing here is a no-op on the
  // paths that already cleared it, and it is the difference between a chip that recovers and one
  // that stays dead for the rest of the session.
  done();
}

// ===== Logs =====
function toggleLogs() {
  logsOpen = !logsOpen;
  logViewer.classList.toggle('open', logsOpen);
  if (btnLogs) btnLogs.classList.toggle('active', logsOpen);
}

function forceShowLogs() {
  logsOpen = true;
  logViewer.classList.add('open');
  if (btnLogs) btnLogs.classList.add('active');
}

function log(msg) {
  const line = document.createElement('div');
  // A message the backend tagged is already a complete, translated sentence; resolving it
  // here keeps every log() call site free of the tag protocol.
  line.textContent = errorTag(msg) ? resolveTagged(msg) : msg;
  logViewer.appendChild(line);
  logViewer.scrollTop = logViewer.scrollHeight;
}

// ===== Clipboard =====
// Fires the write and then confirms it, so the copy buttons do not look dead.
let copyToastTimer = null;
function showToast(msg) {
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
  clearTimeout(copyToastTimer);
  copyToastTimer = setTimeout(() => toast.classList.remove('show'), 1800);
}

async function copyToClipboard(text) {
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

// ===== Helpers =====
function extractFlagEmoji(text) {
  const match = text.match(/[\uD83C][\uDDE6-\uDDFF][\uD83C][\uDDE6-\uDDFF]/);
  return match ? match[0] : null;
}

function emojiToCountryCode(emoji) {
  try {
    const codePoints = [...emoji].map(c => c.codePointAt(0));
    return codePoints.map(cp => String.fromCharCode(cp - 0x1F1E6 + 0x61)).join('');
  } catch (_) {
    return null;
  }
}

function hashCode(str) {
  let hash = 0;
  for (let i = 0; i < str.length; i++) {
    const char = str.charCodeAt(i);
    hash = ((hash << 5) - hash) + char;
    hash = hash & hash; // Convert to 32-bit integer
  }
  return Math.abs(hash);
}

// ===== Global Events =====
document.addEventListener('click', (e) => {
  // Close any open dropdown menus if clicking outside
  if (!e.target.closest('.group-dropdown-menu') && !e.target.closest('.group-action-btn')) {
    document.querySelectorAll('.group-dropdown-menu.show').forEach(el => {
      el.classList.remove('show');
    });
  }
});

// Disable default right-click across the entire application.
// Only right-clicking on a subscription header opens its 3-dots dropdown menu.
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

// ===== Selected Server Ping Shortcut =====
function triggerPingTestShortcut() {
  // Check if a server is selected (has white glowing plate / selectedServerLink)
  let targetLink = selectedServerLink;
  if (!targetLink) {
    const selectedItem = document.querySelector('.server-item.selected');
    if (selectedItem && selectedItem.dataset.link) {
      targetLink = selectedItem.dataset.link;
    }
  }

  if (targetLink) {
    // Only test the single server that was clicked/selected
    pingSingleItem(targetLink);
  } else {
    log(t('log.select_server_click'));
  }
}

// ===== Server Copied Visual Feedback =====
function showServerCopiedFeedback(itemOrLink) {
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

// ===== Selected Server Copy Shortcut =====
async function triggerCopyShortcut() {
  let targetLink = selectedServerLink;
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

// ===== Global Keyboard Shortcuts =====
// The Persian layout labels these keys with Persian letters (V -> ر, C -> ز, R -> ق),
// so the e.key comparisons need the Persian glyph to work on a Persian keyboard.
// Written as escapes because the raw glyphs were once mangled into mojibake by a
// bad codepage round-trip, and the escapes cannot decay that way.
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

    let targetLink = selectedServerLink || document.querySelector('.server-item.selected')?.dataset.link;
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

async function handleGlobalPasteShortcut() {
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


function escapeHtml(str) {
  return String(str == null ? '' : str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;')
    .replace(/`/g, '&#96;');
}

function computeExpireInfo(expireTs) {
  const now = Math.floor(Date.now() / 1000);
  const secsLeft = Math.max(0, expireTs - now);
  const expired = secsLeft <= 0;
  const daysExact = secsLeft / 86400;
  const daysFloor = Math.floor(secsLeft / 86400);
  const hoursRem = Math.floor((secsLeft % 86400) / 3600);
  const minsRem = Math.max(1, Math.floor((secsLeft % 3600) / 60));

  const cycleDays = daysExact <= 30 ? 30 : (daysExact <= 90 ? 90 : (daysExact <= 180 ? 180 : 365));
  const pct = expired ? 0 : Math.max(4, Math.min(100, Math.round((daysExact / cycleDays) * 100)));
  const statusClass = (expired || daysExact <= 2) ? 'critical' : (daysExact <= 7 ? 'warning' : 'time-healthy');

  let compactText;
  let ringShort;
  if (expired) {
    compactText = t('subs.expired');
    ringShort = '0d';
  } else if (daysFloor >= 1) {
    compactText = t('subs.time_left_days', null, { d: daysFloor });
    ringShort = daysFloor > 99 ? '99+' : `${daysFloor}d`;
  } else if (hoursRem >= 1) {
    compactText = t('subs.time_left_hours', null, { h: hoursRem });
    ringShort = `${hoursRem}h`;
  } else {
    compactText = t('subs.time_left_mins', null, { m: minsRem });
    ringShort = `${minsRem}m`;
  }

  const expDate = new Date(expireTs * 1000);
  const dateStr = expDate.toLocaleDateString(undefined, { month: 'short', day: 'numeric' });
  const detailLeft = expired
    ? t('subs.expired')
    : (daysFloor >= 1
      ? `${daysFloor}d ${hoursRem}h`
      : (hoursRem >= 1 ? `${hoursRem}h ${minsRem}m` : `${minsRem}m`));
  const fullTitle = `${detailLeft} · ${dateStr}`;

  return { secsLeft, expired, daysFloor, hoursRem, minsRem, pct, statusClass, compactText, ringShort, dateStr, fullTitle };
}

async function refreshSubscriptions() {
  try {
    const subsRaw = await invoke('get_subscriptions');
    const subs = typeof subsRaw === 'string' ? JSON.parse(subsRaw) : subsRaw;
    const listEl = document.getElementById('subscriptions-list');
    if (!listEl) return;
    listEl.innerHTML = '';

    if (!subs || !Array.isArray(subs) || subs.length === 0) {
      listEl.innerHTML = `
        <div style="text-align: center; padding: 48px 20px; color: var(--text-secondary); background: var(--ov-003); border: 1px dashed var(--ov-012); border-radius: 14px;">
          <svg width="36" height="36" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.5" stroke-linecap="round" stroke-linejoin="round" style="opacity: 0.4; margin-bottom: 10px;"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"></path><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"></path></svg>
          <div style="font-size: 15px; font-weight: 600; color: var(--text-strong); margin-bottom: 4px;">${t('subs.empty.title')}</div>
          <div style="font-size: 12px; color: var(--text-faint);">${t('subs.empty.desc')}</div>
        </div>
      `;
      return;
    }

    subs.forEach(sub => {
      const url = sub.url;
      const hash = hashCode(url);
      const card = document.createElement('div');
      card.className = 'sub-manage-card';
      card.dataset.url = url;

      // Split telemetry tiles (Data Usage + Time Left)
      let quotaHtml = '';
      let remainingQuotaText = '-';
      const hasTotal = !!(sub.total && sub.total > 0);
      const hasExpire = !!sub.expire;

      let dataTileHtml = '';
      if (hasTotal) {
        const used = (sub.upload || 0) + (sub.download || 0);
        const rem = Math.max(0, sub.total - used);
        remainingQuotaText = formatBytes(rem);
        const pct = Math.min(100, Math.max(0, Math.round((used / sub.total) * 100)));
        const barClass = pct >= 90 ? 'critical' : (pct >= 70 ? 'warning' : 'success');

        dataTileHtml = `
          <div class="sub-telemetry-tile sub-tile-data ${barClass}">
            <div class="sub-tile-top">
              <span class="sub-tile-eyebrow">${t('subs.telemetry.data')}</span>
              <span class="sub-tile-right">${formatBytes(rem)} ${t('stats.traffic_left')}</span>
            </div>
            <div class="sub-tile-figure-row">
              <span class="sub-tile-primary">${formatBytes(used)} <span class="sub-tile-denom">/ ${formatBytes(sub.total)}</span></span>
              <span class="sub-tile-pct ${barClass}">${pct}%</span>
            </div>
            <div class="sub-quota-bar-wrapper">
              <div class="sub-quota-bar-fill ${barClass}" style="width: ${pct}%;"></div>
            </div>
          </div>
        `;
      } else if (hasExpire) {
        dataTileHtml = `
          <div class="sub-telemetry-tile sub-tile-data unlimited">
            <div class="sub-tile-top">
              <span class="sub-tile-eyebrow">${t('subs.telemetry.data')}</span>
              <span class="sub-tile-right">∞</span>
            </div>
            <div class="sub-tile-figure-row">
              <span class="sub-tile-primary">${t('subs.quota.unlimited')}</span>
            </div>
            <div class="sub-quota-bar-wrapper">
              <div class="sub-quota-bar-fill success" style="width: 100%; opacity: 0.35;"></div>
            </div>
          </div>
        `;
      }

      let timeTileHtml = '';
      if (hasExpire) {
        const expInfo = computeExpireInfo(sub.expire);
        timeTileHtml = `
          <div class="sub-telemetry-tile sub-tile-time ${expInfo.statusClass}" title="${escapeHtml(expInfo.fullTitle)}">
            <div class="sub-tile-top">
              <span class="sub-tile-eyebrow">
                <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><polyline points="12 6 12 12 16 14"></polyline></svg>
                ${t('subs.telemetry.time')}
              </span>
              <span class="sub-tile-right">${escapeHtml(expInfo.dateStr)}</span>
            </div>
            <div class="sub-tile-figure-row">
              <span class="sub-tile-primary ${expInfo.statusClass}">${escapeHtml(expInfo.compactText)}</span>
              <span class="sub-tile-pct ${expInfo.statusClass}">${expInfo.pct}%</span>
            </div>
            <div class="sub-quota-bar-wrapper">
              <div class="sub-quota-bar-fill ${expInfo.statusClass}" style="width: ${expInfo.pct}%;"></div>
            </div>
          </div>
        `;
      }

      if (dataTileHtml || timeTileHtml) {
        const gridClass = (dataTileHtml && timeTileHtml) ? 'sub-telemetry-grid two-col' : 'sub-telemetry-grid one-col';
        quotaHtml = `<div class="${gridClass}">${dataTileHtml}${timeTileHtml}</div>`;
      }

      // Latency calculation
      const pings = sub.stats?.ping_history || [];
      const avgPing = pings.length > 0 ? Math.round(pings.reduce((a, b) => a + b, 0) / pings.length) + ' ms' : '- ms';

      card.innerHTML = `
        <div class="sub-card-header">
          <div class="sub-card-title-group">
            <h3 class="sub-card-title" title="${escapeHtml(sub.name || url)}">${escapeHtml(sub.name || url)}</h3>
            <div class="sub-badges">
              <span class="sub-badge servers-badge"><span class="sub-badge-dot"></span>${t('common.servers_n', null, {count: sub.servers_count || 0, n: sub.servers_count || 0})}</span>
              ${sub.auto_update ? `<span class="sub-badge update-badge"><span class="sub-badge-dot"></span>${t('subs.badge.auto_interval', null, {n: sub.update_interval || 24})}</span>` : `<span class="sub-badge off-badge"><span class="sub-badge-dot"></span>${t('subs.badge.manual')}</span>`}
              ${sub.pinned ? `<span class="sub-badge pin-badge">${t('subs.badge.pinned')}</span>` : ''}
            </div>
          </div>
          <div class="sub-card-actions">
            <button type="button" class="sub-act-btn btn-update" id="sub-update-btn-${hash}" title="${escapeHtml(t('subs.tooltip.update_now'))}">
              <svg class="sub-act-svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><polyline points="1 20 1 14 7 14"></polyline><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path></svg>
            </button>
            <button type="button" class="sub-act-btn btn-stats-toggle" id="sub-stats-toggle-${hash}" title="${escapeHtml(t('subs.tooltip.analytics'))}">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 20V10M12 20V4M6 20v-6"></path></svg>
            </button>
            <button type="button" class="sub-act-btn btn-edit" title="${escapeHtml(t('modal.edit_sub.title'))}">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 4H4a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h14a2 2 0 0 0 2-2v-7"></path><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"></path></svg>
            </button>
            <button type="button" class="sub-act-btn btn-delete" title="${escapeHtml(t('subs.tooltip.delete'))}">
              <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>
            </button>
          </div>
        </div>

        <div class="sub-card-body">
          ${quotaHtml}
          <div class="sub-url-row" title="${escapeHtml(t('subs.tooltip.copy_url'))}">
            <svg class="sub-url-icon" width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"></path><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"></path></svg>
            <span class="sub-url-text">${escapeHtml(url)}</span>
            <span class="sub-copy-hint">${t('subs.copy_hint')}</span>
          </div>
          ${sub.announcement ? `
            <div class="sub-announcement-strip">
              <span class="announcement-badge-pill">
                <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round">
                  <path d="M11 5L6 9H2v6h4l5 4V5z"></path>
                  <path d="M15.54 8.46a5 5 0 0 1 0 7.07"></path>
                  <path d="M19.07 4.93a10 10 0 0 1 0 14.14"></path>
                </svg>
                <span class="announcement-badge-label">${t('subs.badge.announcement')}</span>
              </span>
              <span class="sub-announcement-text" dir="auto">${escapeHtml(sub.announcement)}</span>
              <span class="announcement-live-dot"></span>
            </div>
          ` : ''}
        </div>

        <!-- Embedded Live Analytics Drawer -->
        <div class="sub-card-stats-drawer" id="stats-drawer-${hash}" style="display: none;">
          <div class="sub-stats-metrics">
            <div class="sub-metric-card">
              <span class="sub-metric-label">${t('subs.metric.client_usage')}</span>
              <span class="sub-metric-value" id="client-usage-${hash}">${formatBytes(sub.stats?.total_used || 0)}</span>
            </div>
            <div class="sub-metric-card">
              <span class="sub-metric-label">${t('subs.metric.client_upload')}</span>
              <span class="sub-metric-value" id="client-upload-${hash}">${formatBytes(sub.stats?.total_upload || 0)}</span>
            </div>
            <div class="sub-metric-card">
              <span class="sub-metric-label">${t('subs.metric.avg_ping')}</span>
              <span class="sub-metric-value">${avgPing}</span>
            </div>
            <div class="sub-metric-card">
              <span class="sub-metric-label">${t('subs.metric.remaining_data')}</span>
              <span class="sub-metric-value">${remainingQuotaText}</span>
            </div>
            <div class="sub-metric-card">
              <span class="sub-metric-label">${t('edit_sub.auto_update')}</span>
              <span class="sub-metric-value">${sub.auto_update ? sub.update_interval + 'h' : t('subs.badge.manual')}</span>
            </div>
          </div>
          <div class="sub-stats-chart-wrapper">
            <canvas id="sub-chart-${hash}" class="sub-canvas" width="550" height="130"></canvas>
          </div>
        </div>
      `;

      // Bind handlers via DOM closures instead of inline onclick string interpolation
      // so untrusted remote profile titles, URLs, or announcements can never inject JS.
      const btnUpdate = card.querySelector('.btn-update');
      if (btnUpdate) btnUpdate.addEventListener('click', () => updateSingleSubscriptionCard(url, btnUpdate));
      const btnStats = card.querySelector('.btn-stats-toggle');
      if (btnStats) btnStats.addEventListener('click', () => toggleCardStats(url, btnStats));
      const btnEdit = card.querySelector('.btn-edit');
      if (btnEdit) btnEdit.addEventListener('click', () => openEditSubModal(url, sub));
      const btnDelete = card.querySelector('.btn-delete');
      if (btnDelete) btnDelete.addEventListener('click', () => deleteSubscriptionFromTab(url));
      const urlRow = card.querySelector('.sub-url-row');
      if (urlRow) urlRow.addEventListener('click', () => copySubUrlRow(urlRow));

      listEl.appendChild(card);
    });
  } catch (e) {
    console.error("Failed to load subs:", e);
  }
}

function copySubUrlRow(rowEl) {
  const card = rowEl && rowEl.closest('.sub-manage-card');
  const url = card ? card.dataset.url : '';
  if (!url) return;
  copyToClipboard(url);
  const hint = rowEl.querySelector('.sub-copy-hint');
  if (hint) {
    if (rowEl._copyTimer) clearTimeout(rowEl._copyTimer);
    hint.textContent = t('dock.copied_ip');
    hint.classList.add('copied');
    rowEl._copyTimer = setTimeout(() => {
      hint.textContent = t('subs.copy_hint');
      hint.classList.remove('copied');
    }, 1300);
  }
}

async function updateSingleSubscriptionCard(url, btn) {
  const svg = btn ? btn.querySelector('.sub-act-svg') : null;
  if (btn) btn.classList.add('is-updating');
  if (svg) svg.classList.add('spin');
  try {
    await invoke('update_subscription', { url });
    await refreshSubscriptions();
    await refreshServerList();
  } catch (e) {
    console.error('Update failed:', e);
  } finally {
    if (btn) btn.classList.remove('is-updating');
    if (svg) svg.classList.remove('spin');
  }
}

async function deleteSubscriptionFromTab(url) {
  try {
    await invoke('delete_subscription', { groupKey: url });
    await refreshSubscriptions();
    await refreshServerList();
  } catch (e) {
    console.error('Delete failed:', e);
  }
}

async function toggleCardStats(url, btn) {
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

function selectIntervalChip(hours) {
  const input = document.getElementById('edit-sub-interval');
  if (input) input.value = hours;
  document.querySelectorAll('.interval-chip').forEach(chip => {
    chip.classList.toggle('active', parseInt(chip.getAttribute('data-hours')) === hours);
  });
}

function copyCurrentEditUrl() {
  if (currentEditSubKey) {
    copyToClipboard(currentEditSubKey);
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

// An IP or a CIDR range is not a hostname: the stripping below would turn "192.168.1.1:80"
// into "192.168.1" and "10.0.0.0/8" into "10", both of which match nothing and read exactly
// like a working rule. Anything that parses as an address is handed through untouched.
function looksLikeAddress(p) {
    if (/^\d{1,3}(\.\d{1,3}){3}$/.test(p)) return true;         // 192.168.1.1
    if (/^\d{1,3}(\.\d{1,3}){3}\/\d{1,2}$/.test(p)) return true; // 10.0.0.0/8
    if (/^[0-9a-fA-F:]+$/.test(p) && p.includes(':')) return true; // IPv6, ::/0
    return false;
}

function cleanRoutingPattern(raw) {
    let p = raw.trim();
    if (looksLikeAddress(p)) return p;
    // Strip protocol
    p = p.replace(/^https?:\/\//i, '');
    // Strip trailing slashes and paths
    p = p.replace(/\/.*$/, '');
    // Strip port
    p = p.replace(/:\d+$/, '');
    // Strip leading/trailing dots
    p = p.replace(/^\.+|\.+$/g, '');
    return p;
}

// Each section has its own input, so the action comes from the section the user is
// typing into rather than from a dropdown that can disagree with the visible list.
function handleAddRoutingRule(action) {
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

document.addEventListener("DOMContentLoaded", () => {
    refreshSubscriptions();
});

function switchSettingsTab(tabId) {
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
  if (tabId === 'general') {
    refreshHotspotStatus(false);
  } else {
    stopHotspotPolling();
  }
}

// ===== App & Support: update center =====
//
// The UI half of core/update.rs. The backend owns the network and the handover to the
// installer; this owns the states the user sees -- nothing checked yet, checking, up to
// date, an update waiting, or the check failed -- plus the download progress bar.

let lastUpdateInfo = null;       // result of the most recent check_for_updates
let updateChecking = false;
let updateDownloading = false;
let updateCheckError = null;     // only set when a check the user asked for failed
let downloadedInstallerPath = null;
let updateProgressUnlisten = null;
let updateDownloadSeq = 0;       // monotonic token so a cancelled download can never clobber a newer one
let dlSpeedHistory = [];         // rolling speed samples (bytes/sec) for the live speed wave canvas
let updateDownloadState = {
  state: 'idle',                 // 'idle' | 'downloading' | 'paused' | 'verifying' | 'completed' | 'error'
  downloaded: 0,
  total: 0,
  percent: 0,
  speed_bps: 0,
  eta_secs: null,
  route: '',
  filename: '',
  error: null
};
let patchNotesOpen = false;
let cachedPatchNotesByVersion = {};
let appVersion = '';
let systemInfoLoaded = false;
let lastSystemInfo = null;

function formatBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n <= 0) return '0 MB';
  if (n < 1024 * 1024) return Math.max(1, Math.round(n / 1024)) + ' KB';
  const mb = n / (1024 * 1024);
  return mb < 10 ? mb.toFixed(1) + ' MB' : Math.round(mb) + ' MB';
}

function formatDownloadSpeed(bps) {
  const n = Number(bps) || 0;
  if (n <= 0) return '';
  if (n >= 1024 * 1024) return (n / (1024 * 1024)).toFixed(1) + ' MB/s';
  return Math.max(1, Math.round(n / 1024)) + ' KB/s';
}

function formatEtaDuration(secs) {
  if (secs === null || secs === undefined || !isFinite(secs) || secs <= 0) return '';
  const s = Math.ceil(secs);
  if (s < 60) return s + 's';
  const m = Math.floor(s / 60);
  const rem = s % 60;
  return rem > 0 ? `${m}m ${rem}s` : `${m}m`;
}

// Extracts a localized section from a GitHub Release body formatted with optional invisible
// HTML comments:
//   <!-- vxray-i18n:fa
//   ... Persian notes ...
//   -->
// GitHub visitors see clean English only, while Vxray automatically renders the user's
// selected language and falls back cleanly to built-in translations or English.
function extractLocalizedReleaseNotes(rawBody, lang) {
  const raw = (rawBody || '').trim();
  const targetLang = (lang || getCurrentLang() || 'en').toLowerCase();
  if (!raw) return { text: '', localizedFound: false };

  const blockRe = /<!--\s*vxray-i18n:([a-zA-Z0-9_-]+)\s*\r?\n([\s\S]*?)-->/g;
  let matchedLangBlock = '';
  let match;
  while ((match = blockRe.exec(raw)) !== null) {
    if ((match[1] || '').toLowerCase() === targetLang) {
      matchedLangBlock = (match[2] || '').trim();
      break;
    }
  }
  if (matchedLangBlock) {
    return { text: matchedLangBlock, localizedFound: true };
  }

  const strippedEnglish = raw
    .replace(/<!--\s*vxray-i18n:[a-zA-Z0-9_-]+[\s\S]*?-->/g, '')
    .trim();
  return {
    text: strippedEnglish,
    localizedFound: targetLang === 'en'
  };
}

function normalizeReleaseKey(version) {
  const clean = (version || '').trim().replace(/^v+/i, '');
  return clean.endsWith('.0') ? clean.slice(0, -2) : clean;
}

function resolveLocalizedNotes(version, rawRemoteBody, lang) {
  const targetLang = (lang || getCurrentLang() || 'en').toLowerCase();
  const verKey = normalizeReleaseKey(version);
  const builtinKey = verKey ? 'whats_new.' + verKey : '';
  const builtinEntry = builtinKey && typeof I18N_STRINGS !== 'undefined' ? I18N_STRINGS[builtinKey] : null;

  const parsed = extractLocalizedReleaseNotes(rawRemoteBody, targetLang);
  if (parsed.text && parsed.localizedFound) {
    return { text: parsed.text, effectiveLang: targetLang };
  }
  // If remote notes had no block for this language (or release isn't published on GitHub yet),
  // use the built-in localized notes for this version when available.
  if (builtinEntry && builtinEntry[targetLang]) {
    return { text: builtinEntry[targetLang], effectiveLang: targetLang };
  }
  if (parsed.text) {
    return { text: parsed.text, effectiveLang: 'en' };
  }
  if (builtinEntry && builtinEntry.en) {
    return { text: builtinEntry.en, effectiveLang: 'en' };
  }
  return { text: '', effectiveLang: targetLang };
}

// Safe DOM-only light markdown renderer (headings, bullet lists, **bold**, `code`) so remote
// GitHub release bodies can never inject HTML/script while still reading cleanly without raw backticks.
function appendInlineFormattedText(parent, line) {
  const tokenRe = /(\*\*[^*]+\*\*|`[^`]+`)/g;
  let last = 0;
  let m;
  while ((m = tokenRe.exec(line)) !== null) {
    if (m.index > last) {
      parent.appendChild(document.createTextNode(line.slice(last, m.index)));
    }
    const tok = m[0];
    if (tok.startsWith('**') && tok.endsWith('**')) {
      const strong = document.createElement('strong');
      strong.textContent = tok.slice(2, -2);
      parent.appendChild(strong);
    } else if (tok.startsWith('`') && tok.endsWith('`')) {
      const code = document.createElement('code');
      code.textContent = tok.slice(1, -1);
      parent.appendChild(code);
    }
    last = m.index + tok.length;
  }
  if (last < line.length) {
    parent.appendChild(document.createTextNode(line.slice(last)));
  }
}

function renderFormattedNotes(container, markdownText, lang) {
  if (!container) return;
  container.innerHTML = '';
  const effectiveLang = (lang || getCurrentLang() || 'en').toLowerCase();
  const rtl = effectiveLang === 'fa';
  container.classList.toggle('notes-rtl', rtl);
  container.dir = rtl ? 'rtl' : 'ltr';

  const text = (markdownText || '').trim();
  if (!text) {
    const p = document.createElement('p');
    p.className = 'support-notes-para';
    p.textContent = t('support.no_patch_notes');
    container.appendChild(p);
    return;
  }

  const lines = text.split(/\r?\n/);
  let currentList = null;
  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line) {
      currentList = null;
      continue;
    }
    const headingMatch = line.match(/^#{1,4}\s+(.+)$/);
    if (headingMatch) {
      currentList = null;
      const h = document.createElement('h4');
      h.className = 'support-notes-heading';
      appendInlineFormattedText(h, headingMatch[1]);
      container.appendChild(h);
      continue;
    }
    const bulletMatch = line.match(/^[-*•]\s+(.+)$/);
    if (bulletMatch) {
      if (!currentList) {
        currentList = document.createElement('ul');
        currentList.className = 'support-notes-list';
        container.appendChild(currentList);
      }
      const li = document.createElement('li');
      appendInlineFormattedText(li, bulletMatch[1]);
      currentList.appendChild(li);
      continue;
    }
    currentList = null;
    const p = document.createElement('p');
    p.className = 'support-notes-para';
    appendInlineFormattedText(p, line);
    container.appendChild(p);
  }
}

// Only a check the user triggered gets to put an error on screen. The startup probe is
// best-effort and must stay invisible when the network will not cooperate.

// A click that lands while a check is already running used to be dropped outright, leaving the
// card pulsing and no amount of clicking able to change it. The intent is latched and replayed
// when the in-flight check lands.
let updatePendingManual = false;

async function checkForUpdates(manual) {
  if (updateChecking) {
    if (manual) updatePendingManual = true;
    return;
  }
  updateChecking = true;
  updateCheckError = null;

  const btn = document.getElementById('btn-check-updates');
  const label = document.getElementById('support-check-label');
  if (manual) {
    if (btn) { btn.disabled = true; btn.classList.add('spinning'); }
    if (label) { label.textContent = t('support.checking'); label.dir = 'auto'; }
  }
  if (manual) renderUpdateCard();

  try {
    lastUpdateInfo = await invoke('check_for_updates');
  } catch (e) {
    if (manual) {
      updateCheckError = (e && e.message) ? e.message : String(e);
      lastUpdateInfo = null;
    } else {
      console.error('silent update check failed:', e);
    }
  } finally {
    updateChecking = false;
    if (btn) { btn.disabled = false; btn.classList.remove('spinning'); }
    if (label) { label.textContent = t('support.check_button'); label.dir = 'auto'; }

    const available = !!(lastUpdateInfo && lastUpdateInfo.update_available);
    setUpdateBadges(available);
    if (available && lastUpdateInfo.download_url) {
      await syncUpdateDownloadState();
    }
    renderUpdateCard();
    renderDownloadCenter();

    if (updatePendingManual) {
      updatePendingManual = false;
      checkForUpdates(true);
    }
  }
}

async function syncUpdateDownloadState() {
  if (!lastUpdateInfo || !lastUpdateInfo.download_url || updateDownloading) return;
  try {
    const st = await invoke('get_update_download_state', {
      url: lastUpdateInfo.download_url,
      expectedSize: lastUpdateInfo.download_size || null
    });
    if (st && st.state) {
      updateDownloadState = Object.assign({}, updateDownloadState, st);
      if (st.state === 'completed' && st.file_path) {
        downloadedInstallerPath = st.file_path;
      } else if (st.state !== 'completed') {
        downloadedInstallerPath = null;
      }
      renderDownloadCenter();
    }
  } catch (e) {
    console.error('could not read update download state:', e);
  }
}

// Lights the dot on the Settings nav item and the pill on the tab itself. Both stay live
// across the app, not just on the support tab, so a pending release is never hidden.
function setUpdateBadges(visible) {
  const nav = document.getElementById('nav-update-badge');
  const tab = document.getElementById('support-tab-update-badge');
  if (nav) nav.style.display = visible ? '' : 'none';
  if (tab) tab.style.display = visible ? '' : 'none';
}

async function renderSupportVersion() {
  if (!appVersion) {
    try { appVersion = await invoke('get_app_version'); } catch (e) { return; }
  }
  const el = document.getElementById('support-current-version');
  if (el) {
    el.textContent = t('support.hero.version_badge', null, { version: appVersion });
    el.dir = 'auto';
  }
}

async function loadPatchNotesIntoBox(box, myVersion) {
  const verKey = normalizeReleaseKey(myVersion);
  const lang = getCurrentLang();

  // Instant render from built-in localized notes or cache while optionally refreshing from GitHub
  if (Object.prototype.hasOwnProperty.call(cachedPatchNotesByVersion, verKey)) {
    const resolved = resolveLocalizedNotes(verKey, cachedPatchNotesByVersion[verKey], lang);
    renderFormattedNotes(box, resolved.text, resolved.effectiveLang);
    return;
  }

  const instant = resolveLocalizedNotes(verKey, '', lang);
  if (instant.text) {
    renderFormattedNotes(box, instant.text, instant.effectiveLang);
  }

  try {
    const remote = (await invoke('get_release_notes', { version: myVersion }) || '').trim();
    cachedPatchNotesByVersion[verKey] = remote;
    if (!box.isConnected) return;
    const resolved = resolveLocalizedNotes(verKey, remote, getCurrentLang());
    renderFormattedNotes(box, resolved.text, resolved.effectiveLang);
  } catch (_) {
    if (!box.isConnected) return;
    if (!instant.text) {
      renderFormattedNotes(box, '', getCurrentLang());
    }
  }
}

// Rebuilds the state card from whatever the last check returned.
function renderUpdateCard() {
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

  if (updateChecking) {
    reset('checking');
    const head = document.createElement('div');
    head.className = 'support-card-head';
    head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
    head.appendChild(leaf(t('support.checking'), ['support-card-title']));
    card.appendChild(head);
    return;
  }

  if (updateCheckError) {
    reset('failed');
    const head = document.createElement('div');
    head.className = 'support-card-head';
    head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
    head.appendChild(leaf(t('support.check_failed'), ['support-card-title']));
    card.appendChild(head);
    card.appendChild(leaf(updateCheckError, ['support-card-desc']));
    return;
  }

  if (!lastUpdateInfo) {
    // Even before a GitHub check completes (or offline), offer What's New for the installed version
    const localVer = (appVersion || '').trim();
    if (!localVer) { reset('empty'); return; }
    reset('up-to-date');
    const actions = document.createElement('div');
    actions.className = 'support-card-actions';
    const btn = document.createElement('button');
    btn.className = 'support-gh-btn';
    btn.type = 'button';
    btn.textContent = t('support.patch_notes');
    btn.dir = 'auto';
    btn.addEventListener('click', () => {
      patchNotesOpen = !patchNotesOpen;
      renderUpdateCard();
    });
    actions.appendChild(btn);
    card.appendChild(actions);
    if (patchNotesOpen) {
      const box = document.createElement('div');
      box.className = 'support-notes';
      card.appendChild(box);
      loadPatchNotesIntoBox(box, localVer);
    }
    return;
  }

  if (!lastUpdateInfo.update_available) {
    reset('up-to-date');
    const head = document.createElement('div');
    head.className = 'support-card-head';
    head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
    head.appendChild(leaf(t('support.up_to_date'), ['support-card-title']));
    card.appendChild(head);
    card.appendChild(leaf(t('support.up_to_date_desc'), ['support-card-desc']));

    const myVersion = (lastUpdateInfo.current_version || appVersion || '').trim();
    if (myVersion) {
      const actions = document.createElement('div');
      actions.className = 'support-card-actions';
      const btn = document.createElement('button');
      btn.className = 'support-gh-btn';
      btn.type = 'button';
      btn.textContent = t('support.patch_notes');
      btn.dir = 'auto';
      btn.addEventListener('click', () => {
        patchNotesOpen = !patchNotesOpen;
        renderUpdateCard();
      });
      actions.appendChild(btn);
      card.appendChild(actions);

      if (patchNotesOpen) {
        const box = document.createElement('div');
        box.className = 'support-notes';
        card.appendChild(box);
        loadPatchNotesIntoBox(box, myVersion);
      }
    }
    return;
  }

  reset('available');
  const tag = lastUpdateInfo.latest_version.replace(/^v+/i, '');

  const head = document.createElement('div');
  head.className = 'support-card-head';
  head.appendChild(Object.assign(document.createElement('span'), { className: 'support-status-dot' }));
  head.appendChild(leaf(t('support.update_available_title', null, { version: tag }), ['support-card-title']));
  card.appendChild(head);
  card.appendChild(leaf(t('support.update_available_desc'), ['support-card-desc']));

  const resolvedNotes = resolveLocalizedNotes(tag, lastUpdateInfo.release_notes || '', getCurrentLang());
  if (resolvedNotes.text) {
    card.appendChild(leaf(t('support.release_notes'), ['support-notes-title']));
    const box = document.createElement('div');
    box.className = 'support-notes';
    renderFormattedNotes(box, resolvedNotes.text, resolvedNotes.effectiveLang);
    card.appendChild(box);
  }

  const actions = document.createElement('div');
  actions.className = 'support-card-actions';

  if (lastUpdateInfo.download_url) {
    const dlState = updateDownloadState.state;
    const hidePrimaryBtn = dlState === 'downloading' || dlState === 'paused' || dlState === 'verifying' || dlState === 'completed';
    if (!hidePrimaryBtn) {
      const dl = document.createElement('button');
      dl.className = 'support-download-btn';
      dl.textContent = dlState === 'error' ? t('support.dl.retry') : t('support.download_install');
      dl.dir = 'auto';
      dl.addEventListener('click', () => startUpdateDownload());
      actions.appendChild(dl);
    }
  } else {
    card.appendChild(leaf(t('support.no_installer'), ['support-card-desc']));
  }

  const gh = document.createElement('button');
  gh.className = 'support-gh-btn';
  gh.textContent = t('support.view_release');
  gh.dir = 'auto';
  gh.addEventListener('click', () => openSupportUrl(lastUpdateInfo.release_url));
  actions.appendChild(gh);
  card.appendChild(actions);
}

function drawDownloadSparkline() {
  const wrap = document.getElementById('support-dl-spark-wrap');
  const canvas = document.getElementById('support-dl-spark');
  if (!wrap || !canvas) return;
  const st = updateDownloadState.state;
  const active = st === 'downloading' && dlSpeedHistory.length >= 2;
  wrap.classList.toggle('visible', active);
  if (!active) return;

  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const cssW = canvas.clientWidth || 440;
  const cssH = canvas.clientHeight || 28;
  const targetW = Math.round(cssW * dpr);
  const targetH = Math.round(cssH * dpr);
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW;
    canvas.height = targetH;
  }
  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.save();
  ctx.scale(dpr, dpr);
  ctx.clearRect(0, 0, cssW, cssH);

  const pal = getThemePaletteColors();
  const isLight = pal.isLight;
  const strokeRgb = pal.solidRgb;
  const samples = dlSpeedHistory;
  const peak = Math.max(64 * 1024, ...samples) * 1.15;
  const padX = 5;
  const padY = 4;
  const usableW = Math.max(1, cssW - padX * 2);
  const usableH = cssH - padY * 2;
  const slots = 28;
  const stepX = usableW / (slots - 1);
  const startIdx = Math.max(0, slots - samples.length);

  const pts = samples.map((val, i) => ({
    x: padX + (startIdx + i) * stepX,
    y: padY + usableH * (1 - Math.min(1, Math.max(0, val / peak)))
  }));

  // Soft white-glow area fill
  ctx.beginPath();
  ctx.moveTo(pts[0].x, pts[0].y);
  for (let i = 1; i < pts.length; i++) {
    const prev = pts[i - 1], cur = pts[i];
    ctx.quadraticCurveTo(prev.x, prev.y, (prev.x + cur.x) * 0.5, (prev.y + cur.y) * 0.5);
  }
  const last = pts[pts.length - 1];
  ctx.lineTo(last.x, last.y);
  ctx.lineTo(last.x, cssH);
  ctx.lineTo(pts[0].x, cssH);
  ctx.closePath();

  const grad = ctx.createLinearGradient(0, 0, 0, cssH);
  grad.addColorStop(0, `rgba(${strokeRgb}, ${isLight ? 0.16 : 0.22})`);
  grad.addColorStop(1, `rgba(${strokeRgb}, 0.0)`);
  ctx.fillStyle = grad;
  ctx.fill();

  // Crisp luminous speed stroke
  ctx.beginPath();
  ctx.moveTo(pts[0].x, pts[0].y);
  for (let i = 1; i < pts.length; i++) {
    const prev = pts[i - 1], cur = pts[i];
    ctx.quadraticCurveTo(prev.x, prev.y, (prev.x + cur.x) * 0.5, (prev.y + cur.y) * 0.5);
  }
  ctx.lineTo(last.x, last.y);
  ctx.strokeStyle = `rgba(${strokeRgb}, ${isLight ? 0.65 : 0.78})`;
  ctx.lineWidth = 1.5;
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';
  ctx.stroke();

  // Live glowing leading dot
  ctx.beginPath();
  ctx.arc(last.x, last.y, 4, 0, Math.PI * 2);
  ctx.fillStyle = `rgba(${strokeRgb}, 0.24)`;
  ctx.fill();
  ctx.beginPath();
  ctx.arc(last.x, last.y, 2, 0, Math.PI * 2);
  ctx.fillStyle = `rgba(${strokeRgb}, 0.95)`;
  ctx.fill();

  ctx.restore();
}

function renderDownloadCenter() {
  const wrap = document.getElementById('support-progress-wrap');
  const fill = document.getElementById('support-progress-fill');
  const pct = document.getElementById('support-progress-percent');
  const sizeEl = document.getElementById('support-progress-size');
  const speedEl = document.getElementById('support-dl-speed');
  const etaEl = document.getElementById('support-dl-eta');
  const label = document.getElementById('support-progress-label');
  const fileEl = document.getElementById('support-dl-filename');
  const routeBadge = document.getElementById('support-dl-route');
  const pauseBtn = document.getElementById('btn-dl-pause');
  const resumeBtn = document.getElementById('btn-dl-resume');
  const resumeLabel = document.getElementById('btn-dl-resume-label');
  const cancelBtn = document.getElementById('btn-dl-cancel');
  const installRow = document.getElementById('support-install-row');
  const installName = document.getElementById('support-install-filename');

  if (!wrap || !installRow) return;

  const st = updateDownloadState.state || 'idle';
  const pc = Math.max(0, Math.min(100, Math.round(updateDownloadState.percent || 0)));

  wrap.classList.remove('visible', 'state-downloading', 'state-verifying', 'state-paused', 'state-error');
  installRow.classList.remove('visible');

  if (st === 'idle' || st === 'cancelled') {
    drawDownloadSparkline();
    return;
  }

  if (st === 'completed' && downloadedInstallerPath) {
    installRow.classList.add('visible');
    if (installName) installName.textContent = updateDownloadState.filename || '';
    const ready = document.getElementById('support-ready-text');
    if (ready && !ready.classList.contains('error')) {
      ready.textContent = t('support.ready_to_install');
      ready.dir = 'auto';
    }
    return;
  }

  wrap.classList.add('visible');
  if (st === 'downloading') wrap.classList.add('state-downloading');
  else if (st === 'verifying') wrap.classList.add('state-downloading', 'state-verifying');
  else if (st === 'paused') wrap.classList.add('state-paused');
  else if (st === 'error') wrap.classList.add('state-error');

  if (fill) fill.style.width = pc + '%';
  if (pct) pct.textContent = pc + '%';

  if (label) {
    label.classList.toggle('error', st === 'error');
    if (st === 'downloading') label.textContent = t('support.downloading');
    else if (st === 'verifying') label.textContent = t('support.dl.verifying');
    else if (st === 'paused') label.textContent = t('support.dl.paused');
    else if (st === 'error') label.textContent = updateDownloadState.error || t('support.check_failed');
    label.dir = 'auto';
  }

  if (fileEl) {
    const fname = updateDownloadState.filename || '';
    fileEl.textContent = fname;
    fileEl.style.display = fname ? '' : 'none';
  }

  if (routeBadge) {
    if (updateDownloadState.route === 'proxy' || updateDownloadState.route === 'direct') {
      routeBadge.style.display = '';
      routeBadge.classList.toggle('is-direct', updateDownloadState.route === 'direct');
      routeBadge.textContent = updateDownloadState.route === 'proxy'
        ? t('support.dl.route_proxy')
        : t('support.dl.route_direct');
    } else {
      routeBadge.style.display = 'none';
    }
  }

  if (sizeEl) {
    const dlBytes = updateDownloadState.downloaded || 0;
    const totalBytes = updateDownloadState.total || (lastUpdateInfo && lastUpdateInfo.download_size) || 0;
    const sizeText = totalBytes > 0
      ? formatBytes(dlBytes) + ' / ' + formatBytes(totalBytes)
      : (dlBytes > 0 ? formatBytes(dlBytes) : '');
    sizeEl.textContent = sizeText;
    sizeEl.style.display = sizeText ? '' : 'none';
  }

  if (speedEl) {
    const spText = st === 'downloading' ? formatDownloadSpeed(updateDownloadState.speed_bps) : '';
    speedEl.textContent = spText ? '↓ ' + spText : '';
    speedEl.style.display = spText ? '' : 'none';
  }

  if (etaEl) {
    const etaStr = st === 'downloading' ? formatEtaDuration(updateDownloadState.eta_secs) : '';
    etaEl.textContent = etaStr ? t('support.dl.eta', null, { eta: etaStr }) : '';
    etaEl.style.display = etaStr ? '' : 'none';
    etaEl.dir = 'auto';
  }

  if (pauseBtn) {
    pauseBtn.style.display = st === 'downloading' ? '' : 'none';
    pauseBtn.disabled = false;
  }
  if (resumeBtn) {
    const showResume = st === 'paused' || st === 'error';
    resumeBtn.style.display = showResume ? '' : 'none';
    resumeBtn.disabled = false;
    if (resumeLabel) {
      resumeLabel.textContent = st === 'error' ? t('support.dl.retry') : t('support.dl.resume');
    }
  }
  if (cancelBtn) {
    cancelBtn.style.display = st === 'verifying' ? 'none' : '';
    cancelBtn.disabled = false;
  }

  drawDownloadSparkline();
}

async function startUpdateDownload() {
  if (!lastUpdateInfo || !lastUpdateInfo.download_url) return;
  // Allow resuming cleanly even if the previous paused invocation is still finishing its finally tick
  if (updateDownloading && updateDownloadState.state === 'downloading') return;

  const mySeq = ++updateDownloadSeq;
  updateDownloading = true;
  dlSpeedHistory = [];
  const urlFilename = (lastUpdateInfo.download_url.split('/').pop() || '').split(/[?#]/)[0];
  updateDownloadState = Object.assign({}, updateDownloadState, {
    state: 'downloading',
    error: null,
    filename: updateDownloadState.filename || urlFilename,
    total: updateDownloadState.total || lastUpdateInfo.download_size || 0
  });
  renderUpdateCard();
  renderDownloadCenter();

  try {
    if (updateProgressUnlisten) { updateProgressUnlisten(); updateProgressUnlisten = null; }
    const unlisten = await window.__TAURI__.event.listen('update-download-progress', (e) => {
      if (mySeq !== updateDownloadSeq) return;
      const p = (e && e.payload) || {};
      updateDownloadState = Object.assign({}, updateDownloadState, p);
      if (p.state === 'downloading' && typeof p.speed_bps === 'number' && p.speed_bps > 0) {
        dlSpeedHistory.push(p.speed_bps);
        if (dlSpeedHistory.length > 28) dlSpeedHistory.shift();
      }
      if (p.state === 'completed' && p.file_path) {
        downloadedInstallerPath = p.file_path;
      }
      renderDownloadCenter();
    });
    if (mySeq !== updateDownloadSeq) {
      unlisten();
      return;
    }
    updateProgressUnlisten = unlisten;
  } catch (e) {
    console.error('could not subscribe to download progress:', e);
  }

  try {
    const finalPath = await invoke('download_update', {
      url: lastUpdateInfo.download_url,
      expectedSize: lastUpdateInfo.download_size || null
    });
    if (mySeq !== updateDownloadSeq) return;
    downloadedInstallerPath = finalPath;
    updateDownloadState = Object.assign({}, updateDownloadState, {
      state: 'completed',
      percent: 100,
      speed_bps: 0,
      eta_secs: 0,
      file_path: finalPath,
      error: null
    });
    const ready = document.getElementById('support-ready-text');
    if (ready) {
      ready.classList.remove('error');
      ready.textContent = t('support.ready_to_install');
      ready.dir = 'auto';
    }
  } catch (e) {
    if (mySeq !== updateDownloadSeq) return;
    const msg = (e && e.message) ? e.message : String(e);
    if (msg === 'PAUSED') {
      updateDownloadState = Object.assign({}, updateDownloadState, {
        state: 'paused',
        speed_bps: 0,
        eta_secs: null,
        error: null
      });
    } else if (msg === 'CANCELLED') {
      downloadedInstallerPath = null;
      dlSpeedHistory = [];
      updateDownloadState = {
        state: 'idle',
        downloaded: 0,
        total: lastUpdateInfo.download_size || 0,
        percent: 0,
        speed_bps: 0,
        eta_secs: null,
        route: '',
        filename: '',
        error: null
      };
    } else {
      console.error('update download failed:', e);
      updateDownloadState = Object.assign({}, updateDownloadState, {
        state: 'error',
        speed_bps: 0,
        eta_secs: null,
        error: msg
      });
    }
  } finally {
    if (mySeq === updateDownloadSeq) {
      if (updateProgressUnlisten) { updateProgressUnlisten(); updateProgressUnlisten = null; }
      updateDownloading = false;
      renderUpdateCard();
      renderDownloadCenter();
    }
  }
}

async function pauseUpdateDownload() {
  const pauseBtn = document.getElementById('btn-dl-pause');
  if (pauseBtn) pauseBtn.disabled = true;
  try {
    await invoke('pause_update_download');
  } catch (e) {
    console.error('pause update download failed:', e);
    if (pauseBtn) pauseBtn.disabled = false;
  }
}

function resumeUpdateDownload() {
  startUpdateDownload();
}

async function cancelUpdateDownload() {
  const mySeq = ++updateDownloadSeq;
  if (updateProgressUnlisten) { updateProgressUnlisten(); updateProgressUnlisten = null; }
  downloadedInstallerPath = null;
  dlSpeedHistory = [];
  updateDownloading = false;
  updateDownloadState = {
    state: 'idle',
    downloaded: 0,
    total: (lastUpdateInfo && lastUpdateInfo.download_size) || 0,
    percent: 0,
    speed_bps: 0,
    eta_secs: null,
    route: '',
    filename: '',
    error: null
  };
  renderUpdateCard();
  renderDownloadCenter();

  try {
    await invoke('cancel_update_download', {
      url: (lastUpdateInfo && lastUpdateInfo.download_url) || null
    });
  } catch (e) {
    console.error('cancel update download failed:', e);
  }
  if (mySeq !== updateDownloadSeq) return;
}

// Hands the finished installer to the OS cleanly and lets the backend exit gracefully
// after returning Ok(()) so the WebView never crashes on IPC disconnect.
async function installDownloadedUpdate() {
  if (!downloadedInstallerPath) return;
  const btn = document.getElementById('btn-restart-install');
  const discardBtn = document.getElementById('btn-discard-update');
  const ready = document.getElementById('support-ready-text');
  if (btn) btn.disabled = true;
  if (discardBtn) discardBtn.disabled = true;
  if (ready) {
    ready.classList.remove('error');
    ready.textContent = t('support.dl.installing');
    ready.dir = 'auto';
  }
  try {
    await invoke('install_update', { path: downloadedInstallerPath });
  } catch (e) {
    console.error('install handover failed:', e);
    if (btn) btn.disabled = false;
    if (discardBtn) discardBtn.disabled = false;
    if (ready) {
      ready.textContent = (e && e.message) ? e.message : String(e);
      ready.classList.add('error');
      ready.dir = 'auto';
    }
  }
}

function openSupportUrl(url) {
  invoke('open_external_url', { url }).catch(e => console.error('could not open url:', e));
}

// ===== App & Support: system & engine =====

function onSupportTabOpen() {
  renderSupportVersion();
  renderUpdateCard();
  syncUpdateDownloadState();
  renderDownloadCenter();
  if (!systemInfoLoaded) loadSystemInfo();
}

async function loadSystemInfo() {
  ['sysinfo-app', 'sysinfo-os', 'sysinfo-core'].forEach(id => {
    const el = document.getElementById(id);
    if (el) el.textContent = '…';
  });
  try {
    lastSystemInfo = await invoke('get_system_info');
    systemInfoLoaded = true;
    renderSystemInfo();
  } catch (e) {
    console.error('could not read system info:', e);
    ['sysinfo-app', 'sysinfo-os', 'sysinfo-core'].forEach(id => {
      const el = document.getElementById(id);
      if (el) el.textContent = t('support.sysinfo.unknown');
    });
  }
}

function renderSystemInfo() {
  if (!lastSystemInfo) return;
  const set = (id, text) => {
    const el = document.getElementById(id);
    if (el) { el.textContent = text; el.dir = 'auto'; }
  };
  set('sysinfo-app', lastSystemInfo.app_version || t('support.sysinfo.unknown'));
  set('sysinfo-os', lastSystemInfo.os_name + ' (' + lastSystemInfo.os_arch + ')');
  const sb = lastSystemInfo.singbox_version || t('support.sysinfo.unknown');
  const xr = lastSystemInfo.xray_version || t('support.sysinfo.unknown');
  set('sysinfo-core', 'Sing-Box ' + sb + ' • Xray ' + xr);
}

function copySystemInfo() {
  if (!lastSystemInfo) return;
  const unknown = t('support.sysinfo.unknown');
  const text = [
    'Vxray — system info',
    'App version: ' + (lastSystemInfo.app_version || unknown),
    'OS: ' + lastSystemInfo.os_name + ' (' + lastSystemInfo.os_arch + ')',
    'Selected core: ' + (lastSystemInfo.core_type || 'auto'),
    'Sing-Box: ' + (lastSystemInfo.singbox_version || unknown),
    'Xray: ' + (lastSystemInfo.xray_version || unknown)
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

// ===== Routing Preset Listeners =====

// Swaps which custom-rules list is on screen. Presentational only: it never invokes the
// core, never restarts the connection, and both panes keep their rules regardless of
// which is showing. The Proxy-Only toggle remains the single thing that changes routing.
// Buttons are matched on data-rtab rather than their label, because the label is
// translated and would break matching in any non-English language.
let currentRoutingTab = 'bypass';

function switchRoutingTab(tabId) {
  currentRoutingTab = tabId;
  document.querySelectorAll('.routing-tab-btn').forEach(btn => btn.classList.remove('active'));
  document.querySelectorAll('.routing-pane').forEach(pane => pane.classList.remove('active'));
  document.querySelectorAll('.routing-tab-btn').forEach(btn => {
    if (btn.getAttribute('data-rtab') === tabId) btn.classList.add('active');
  });
  const pane = document.getElementById('routing-pane-' + tabId);
  if (pane) pane.classList.add('active');

  if (tabId === 'monitor') {
    startLiveMonitorPolling();
  } else {
    stopLiveMonitorPolling();
    // A sub-pane only displays while it holds `active`, and switching sub-tabs takes that class
    // off the half being left. Without restoring the mode's remembered half here, the pane would
    // come up empty -- the app list a user had just filled in would look like it had vanished,
    // and would only come back after clicking the sub-tab they were already on.
    switchRoutingSubTab(tabId, routingSubTab[tabId] || 'domains');
  }
  // Each mode describes itself; the paragraph above the tabs follows the selection.
  const desc = document.getElementById('routing-mode-desc');
  if (desc) {
    const key = tabId === 'monitor'
      ? 'routing.monitor.desc'
      : (tabId === 'proxy' ? 'routing.mode.proxy_only.desc' : 'routing.mode.bypass.desc');
    desc.dataset.i18n = key;
    desc.textContent = t(key);
    desc.dir = 'auto';
  }
}

// Sub-tabs live inside one mode and only ever select which half of that mode is showing.
// `routingSubTab` is remembered per mode, so leaving and coming back returns to the half
// you were on instead of always resetting to Domains.
const routingSubTab = { bypass: 'domains', proxy: 'domains' };

function switchRoutingSubTab(mode, subTab) {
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

// Not every install has a recommended app, and the scan walks the registry, so it runs
// the first time either Applications half is opened rather than at startup.
const recommendedLoaded = { bypass: false, proxy: false };
let recommendedCache = null;
let recommendedScan = null;
let recommendedFreshChecked = false;

// The scan is slow and its result does not depend on the mode, so one in-flight promise
// serves both halves. Rendering from a cache that is still null is what made the chips
// vanish: any rules refresh landing during the scan repainted them from an empty list and
// nothing ever put them back, so the Applications half looked broken until a restart.
//
// At startup only the tiny cached JSON file is loaded (zero disk/registry crawl). When the
// user opens the Applications pane, a stale/missing cache triggers a single background scan.
function scanRecommendedApps(force = false) {
  if (recommendedScan && !force) return recommendedScan;
  const loadCache = recommendedCache && !force
    ? Promise.resolve()
    : invoke('cached_installed_apps')
        .catch(e => {
          console.error('Failed to read the cached app list:', e);
          return null;
        })
        .then(cached => {
          if (cached && cached.length) {
            recommendedCache = cached;
            repaintRecommended();
          }
        });

  recommendedScan = loadCache
    .then(() => invoke('detect_installed_apps', { force }).catch(e => {
      console.error('Failed to detect installed apps:', e);
      return recommendedCache || [];
    }))
    .then(apps => {
      recommendedFreshChecked = true;
      recommendedCache = apps;
      repaintRecommended();
      return apps;
    });
  return recommendedScan;
}

// Paints whatever the scan has so far into the halves the user has already opened. A half
// that was never visited stays empty rather than flashing content into a hidden pane.
function repaintRecommended() {
  ['bypass', 'proxy'].forEach(mode => {
    if (!recommendedLoaded[mode]) return;
    const host = document.getElementById(mode + '-recommended');
    if (!host) return;
    if (recommendedCache) renderRecommendedInto(host, mode, recommendedCache);
    else renderRecommendedPlaceholder(host);
  });
}

function renderRecommendedPlaceholder(host) {
  host.innerHTML = '';
  const ph = document.createElement('span');
  ph.className = 'routing-recommended-label routing-scanning';
  ph.textContent = t('routing.apps.scanning');
  ph.dir = 'auto';
  host.appendChild(ph);
}

async function loadRecommendedApps(mode) {
  const host = document.getElementById(mode + '-recommended');
  if (!host) return;
  if (!recommendedLoaded[mode]) {
    recommendedLoaded[mode] = true;
    if (recommendedCache) repaintRecommended();
    else renderRecommendedPlaceholder(host);
  }
  if (!recommendedFreshChecked) {
    scanRecommendedApps(false);
    return;
  }
  // Coming back to a half that finished scanning while it was hidden.
  repaintRecommended();
}

// Load cached recommendations once at startup with zero disk/registry scan so first open
// of either Applications half paints immediately without causing a startup CPU/disk spike.
function primeRecommendedApps() {
  invoke('cached_installed_apps')
    .catch(e => {
      console.error('Failed to read the cached app list:', e);
      return null;
    })
    .then(cached => {
      if (cached && cached.length) {
        recommendedCache = cached;
        ['bypass', 'proxy'].forEach(mode => {
          recommendedLoaded[mode] = true;
        });
        repaintRecommended();
      }
    });
}

function renderRecommendedInto(host, mode, apps) {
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

// Match process rules by executable basename when both end in `.exe` (matching the backend's
// `reconcile_process_rules`), so Microsoft Store and versioned apps (Muse, WhatsApp, Discord)
// stay recognized as "Added" even after their version folder updates.
function sameExePath(a, b) {
  const normA = (a || '').toLowerCase().replace(/\//g, '\\').trim();
  const normB = (b || '').toLowerCase().replace(/\//g, '\\').trim();
  if (normA === normB) return true;
  if (normA.endsWith('.exe') && normB.endsWith('.exe')) {
    const baseA = normA.split('\\').pop();
    const baseB = normB.split('\\').pop();
    return !!baseA && baseA === baseB;
  }
  return false;
}

function escapeHtml(s) {
  return String(s).replace(/[&<>"']/g, c => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c]));
}

// The picker is the primary path; the text box next to it is the escape hatch for a path
// the catalog missed.
async function browseExecutable(mode) {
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

function handleAddProcessRule(mode) {
  const inputId = 'txt-' + mode + '-exe';
  const el = document.getElementById(inputId);
  const raw = (el && el.value || '').trim();
  if (!raw) return;
  addProcessRule(mode, raw);
}

// Adding is an async round trip that restarts the adapter, so a second click before the first
// one settles used to fire a second sidecar alongside the first. The two then fought over the
// "Vxray" interface and the loser exited, which is the "the app crashes when I add an app"
// report -- the guard stops the second click rather than racing it.
let processRuleAddInFlight = false;

// Paints one app row before the backend round trip, so the list reacts the moment the user
// clicks instead of after the adapter restart settles. The markup mirrors
// renderProcessRulesInto; refreshRoutingRules replaces it with the persisted row once the save
// lands, and a failed save removes it again, so the optimistic row can never outlive the truth.
function paintPendingAppRow(mode, exePath) {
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

function addProcessRule(mode, exePath, chip) {
  if (processRuleAddInFlight) return;
  // An .exe path is never a domain, so it must not go through cleanRoutingPattern --
  // that helper strips ports, paths and drive letters and would destroy the value.
  if (!/\.exe$/i.test(exePath)) {
    console.error('Refusing to add a non-executable process rule:', exePath);
    return;
  }
  processRuleAddInFlight = true;
  if (chip) chip.disabled = true;

  // The row appears now, and the status capsule shows the adapter restart the backend is about
  // to perform -- without either, "add" looks like it did nothing for the second or two the
  // reload takes, which is the "the app freezes and I cannot add another" report.
  const pendingRow = paintPendingAppRow(mode, exePath);
  const wasRunning = isRunning;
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
    processRuleAddInFlight = false;
  });
}

function initRoutingPresets() {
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
        if (isRunning && connectedServerLink) {
          const link = connectedServerLink;
          connectedServerLink = null;
          isRunning = false;
          isConnecting = false;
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

// Selecting a rule action goes through the dropdown markup, so setting it from code has
// to rebuild that same markup rather than just writing the hidden input.
function setRuleActionDropdown(value) {
  const actionSelect = document.getElementById('select-rule-action');
  const opt = document.querySelector('#action-dropdown .custom-dropdown-option[data-value="' + value + '"]');
  if (!actionSelect || !opt) return;
  const selected = document.getElementById('action-dropdown-selected');
  if (selected) selected.innerHTML = '<span class="dropdown-value">' + opt.innerHTML + '</span>';
  document.querySelectorAll('#action-dropdown .custom-dropdown-option').forEach(o => o.classList.toggle('active', o === opt));
  actionSelect.value = value;
}

// Proxy-only mode inverts the default route; it does not rewrite the rules. Both lists
// stay populated in the DOM either way -- the tabs only pick which is on screen, and the
// one whose default is not in force is dimmed, including its tab button -- so a user can
// fill the proxy list in before turning it on and never loses the bypass list by
// switching. Nothing here touches the connection; the caller restarts it if a restart is
// warranted.
function applyProxyOnlyMode(on) {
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

function setPill(pill, active) {
  if (!pill) return;
  const key = active ? 'routing.proxy_only.active' : 'routing.proxy_only.inactive';
  pill.classList.toggle('inactive', !active);
  pill.setAttribute('data-i18n', key);
  pill.textContent = t(key);
}

// ===== Settings Toggle Listeners =====
function initSettingsListeners() {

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
      if (typeof syncTrayPopupState === 'function') syncTrayPopupState();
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

  // Render the 15-theme visual picker inside Settings -> Appearance
  renderThemePicker();
  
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
  const matchIconTheme = document.getElementById('toggle-match-icon-theme');
  if (matchIconTheme) matchIconTheme.addEventListener('change', () => {
    invoke('set_match_icon_with_theme', { enabled: matchIconTheme.checked }).catch(e => console.error(e));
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
    if (!isRunning || !connectedServerLink) return;

    const link = connectedServerLink;
    if (isConnectToLinkActive) {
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
    connectedServerLink = null; // Clean state for a fresh connectToLink
    isRunning = false;
    isConnecting = false;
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

// ===== Load Settings Values from Backend =====
async function loadSettingsValues() {
  try {
    const settings = await invoke('get_startup_settings');
    if (!settings) return;
    
    const setChecked = (id, val) => { const el = document.getElementById(id); if (el) el.checked = !!val; };
    setChecked('toggle-auto-start', settings.auto_start);
    setChecked('toggle-start-minimized', settings.start_minimized);
    setChecked('toggle-auto-update-subs', settings.auto_update_subs);
    setChecked('toggle-auto-reconnect', settings.auto_reconnect);
    setChecked('toggle-live-ping', settings.live_ping_enabled);
    setChecked('toggle-match-icon-theme', settings.match_icon_with_theme !== false);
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
}

// ===== Statistics Modal =====
let statsModalInterval = null;
let currentStatsKey = null;
let currentStatsIsGroup = false;
let currentStatsGroupData = null;

function formatBytes(bytes) {
  if (!bytes || bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + ' ' + sizes[i];
}

function openStatsModal(key, isGroup, title, groupData) {
  currentStatsKey = key;
  currentStatsIsGroup = isGroup;
  currentStatsGroupData = groupData;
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
  statsModalInterval = setInterval(refreshStatsData, 1000);
}

function closeStatsModal() {
  const modal = document.getElementById('stats-modal');
  modal.style.display = 'none';
  if (statsModalInterval) { clearInterval(statsModalInterval); statsModalInterval = null; }
  resetUsageGraphInteraction(document.getElementById('stats-canvas'));
  currentStatsKey = null;
}

// ===== Edit Server Modal =====
let currentEditServerGroup = null;
let currentEditServerLink = null;
let currentEditServerParsed = null;

function parseVpnLink(link) {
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

function stringifyVpnLink(parsed) {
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

function openEditServerModal(groupKey, link) {
  try {
    currentEditServerGroup = groupKey;
    currentEditServerLink = link;
    
    const parsed = parseVpnLink(link);
    if (!parsed) {
      alert(t('dialog.edit_link_unsupported'));
      return;
    }
    currentEditServerParsed = parsed;
    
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

function closeEditServerModal() {
  const modal = document.getElementById('edit-server-modal');
  if (modal) modal.style.display = 'none';
}

async function saveServerEdits() {
  if (!currentEditServerParsed) return;
  
  const oldRemark = currentEditServerParsed.remark;
  let newRemark = document.getElementById('edit-svr-remark').value.trim();
  
  const oldFlag = extractFlagEmoji(oldRemark || '');
  const newFlag = extractFlagEmoji(newRemark);
  if (oldFlag && !newFlag) {
    newRemark = oldFlag + ' ' + newRemark;
  }
  
  currentEditServerParsed.remark = newRemark;
  currentEditServerParsed.address = document.getElementById('edit-svr-address').value.trim();
  currentEditServerParsed.port = document.getElementById('edit-svr-port').value.trim();
  currentEditServerParsed.id = document.getElementById('edit-svr-id').value.trim();
  currentEditServerParsed.sni = document.getElementById('edit-svr-sni').value.trim();
  currentEditServerParsed.host = document.getElementById('edit-svr-host').value.trim();
  
  const newLink = stringifyVpnLink(currentEditServerParsed);
  
  if (newLink === currentEditServerLink) {
    closeEditServerModal();
    return;
  }
  
  try {
    await invoke('edit_server', {
      group: currentEditServerGroup,
      oldLink: currentEditServerLink,
      newLink: newLink
    });
    
    // Update connected link if we were connected to it!
    if (connectedServerLink === currentEditServerLink) {
       connectedServerLink = newLink;
    }
    if (selectedServerLink === currentEditServerLink) {
       selectedServerLink = newLink;
    }
    
    log(t('log.server_updated'));
    closeEditServerModal();
    await refreshServerList(); // Refresh UI
  } catch (e) {
    log(t('log.edit_server_failed', null, {err: e}));
  }
}

// ===== Edit Subscription Modal =====
let currentEditSubKey = null;

function openEditSubModal(groupKey, groupData) {
  currentEditSubKey = groupKey;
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

function closeEditSubModal() {
  const modal = document.getElementById('edit-sub-modal');
  if (modal) modal.style.display = 'none';
  resetUsageGraphInteraction(document.getElementById('edit-sub-chart'));
  currentEditSubKey = null;
}

async function saveSubscriptionEdits() {
  if (!currentEditSubKey) return;
  const name = document.getElementById('edit-sub-name').value.trim();
  const new_url = document.getElementById('edit-sub-url').value.trim();
  const auto_update = document.getElementById('edit-sub-auto-update').checked;
  const update_interval = parseInt(document.getElementById('edit-sub-interval').value) || 24;
  
  const urlChanged = new_url && new_url !== currentEditSubKey;

  try {
    await invoke('edit_subscription', {
      url: currentEditSubKey,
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


async function refreshStatsData() {
  if (!currentStatsKey) return;
  try {
    let aggregatedStats = { total_used: 0, total_upload: 0, daily_usage: {}, hourly_usage: {}, ping_history: [] };

    if (currentStatsIsGroup) {
      const labelEl = document.querySelector('#stats-total-used').previousElementSibling;
      if (labelEl) labelEl.textContent = t('stats.total_in_client');

      const groupStats = await invoke('get_item_stats', { isGroup: true, key: currentStatsKey });
      const hasNativeGroupStats = groupStats && (groupStats.total_used > 0 || groupStats.total_upload > 0 || Object.keys(groupStats.daily_usage || {}).length > 0);

      if (hasNativeGroupStats) {
        aggregatedStats.total_used = groupStats.total_used || 0;
        aggregatedStats.total_upload = groupStats.total_upload || 0;
        aggregatedStats.daily_usage = { ...(groupStats.daily_usage || {}) };
        aggregatedStats.hourly_usage = { ...(groupStats.hourly_usage || {}) };
      }

      if (currentStatsGroupData && currentStatsGroupData.servers) {
        let allPings = [];

        // Fetch stats concurrently to avoid blocking the UI thread for 100+ servers
        const statPromises = currentStatsGroupData.servers.map(server => {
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

      const stats = await invoke('get_item_stats', { isGroup: false, key: currentStatsKey });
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

function buildUsageSeries(dailyUsage, hourlyUsage, mode) {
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

function ensureUsageGraphChrome(canvas) {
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

function paintUsageGraph(canvas) {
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
    const pal = getThemePaletteColors();
    state.colors = {
      grid: rootStyle.getPropertyValue('--ov-006').trim() || 'rgba(255,255,255,0.06)',
      axis: rootStyle.getPropertyValue('--text-faint').trim() || '#888888',
      dotFill: rootStyle.getPropertyValue('--solid-inv').trim() || '#000000',
      crosshair: rootStyle.getPropertyValue('--ov-035').trim() || 'rgba(255,255,255,0.35)',
      line: pal.good,
      lineRgb: pal.goodRgb,
      ringStroke: pal.isLight ? '#ffffff' : (rootStyle.getPropertyValue('--solid').trim() || '#ffffff'),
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

  const { grid, axis, dotFill, crosshair, line, lineRgb, ringStroke } = state.colors;
  const lineColor = line || 'rgba(74, 222, 128, 1)';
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
  gradient.addColorStop(0, `rgba(${lineRgb || '74, 222, 128'}, 0.28)`);
  gradient.addColorStop(1, `rgba(${lineRgb || '74, 222, 128'}, 0.0)`);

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
      ctx.fillStyle = `rgba(${lineRgb || '74, 222, 128'}, 0.22)`;
      ctx.fill();

      ctx.beginPath();
      ctx.arc(p.x, p.y, 4, 0, 2 * Math.PI);
      ctx.fillStyle = lineColor;
      ctx.fill();
      ctx.lineWidth = 1.8;
      ctx.strokeStyle = ringStroke || '#ffffff';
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
      ctx.fillStyle = isActive ? lineColor : axis;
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

function resetUsageGraphInteraction(canvas) {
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

function renderDailyUsageGraph(canvas, dailyUsage, hourlyUsage = {}) {
  if (!canvas) return;
  const chrome = ensureUsageGraphChrome(canvas);
  if (!chrome || !canvas._ugState) return;
  canvas._ugState.dailyUsage = dailyUsage || {};
  canvas._ugState.hourlyUsage = hourlyUsage || {};
  canvas._ugState.dataDirty = true;
  paintUsageGraph(canvas);
}

function drawStatsGraph(dailyUsage, hourlyUsage) {
  renderDailyUsageGraph(document.getElementById('stats-canvas'), dailyUsage, hourlyUsage);
}

// The backend reports an empty string when every enabled .exe rule will be honoured, or a
// stable code when one cannot be. The code indexes the strings in i18n-strings.js, so the
// copy stays translated and the backend never holds prose.
const PROCESS_RULE_REASONS = { link_forces_xray: 'routing.apps.rule_inert_xhttp' };

function refreshProcessRuleWarning() {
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
  if (!connectedServerLink) return;
  const link = connectedServerLink;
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

// ===== Routing Rules Display =====
async function refreshRoutingRules() {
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

function renderRulesInto(rules, listId, KNOWN_ACTIONS, action) {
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
    const meta = KNOWN_ACTIONS[rule.action] || null;
    const actionHtml = meta
      ? `${meta.icon} ${meta.label}`
      : `${KNOWN_ACTIONS.block.icon} ${rule.action}`;
    const isEnabled = rule.enabled !== false; // Default to true if missing
    const patternStyle = isEnabled ? '' : 'opacity: 0.4; text-decoration: line-through;';

    item.innerHTML = `
      <div style="display: flex; align-items: center; gap: 8px; flex: 1; overflow: hidden;">
        <span class="routing-rule-pattern" style="${patternStyle}">${escapeHtml(rule.pattern)}</span>
        <span class="routing-rule-action ${escapeHtml(rule.action)}" style="${!isEnabled ? 'opacity: 0.4;' : ''}">${actionHtml}</span>
      </div>
      <div style="display: flex; align-items: center; gap: 8px; flex-shrink: 0;">
        <label class="toggle-switch" style="transform: scale(0.65); margin: 0;" title="${escapeHtml(t('routing.rule.toggle'))}">
          <input type="checkbox" class="routing-rule-toggle-input" ${isEnabled ? 'checked' : ''}>
          <span class="toggle-slider"></span>
        </label>
        <button type="button" class="routing-rule-delete" title="${escapeHtml(t('routing.rule.delete'))}">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>
        </button>
      </div>
    `;
    const toggleInput = item.querySelector('.routing-rule-toggle-input');
    if (toggleInput) toggleInput.addEventListener('change', () => handleToggleRoutingRule(rule.id, toggleInput.checked));
    const delBtn = item.querySelector('.routing-rule-delete');
    if (delBtn) delBtn.addEventListener('click', () => handleDeleteRoutingRule(rule.id));
    listEl.appendChild(item);
  });
}

function renderProcessRulesInto(rules, listId, mode) {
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
    const isEnabled = rule.enabled !== false;
    const patternStyle = isEnabled ? '' : 'opacity: 0.4; text-decoration: line-through;';

    // A full path is too long for the row, so show the file name and keep the path in
    // the title for anyone who needs to see where it came from.
    const fileName = rule.pattern.split('\\').pop().split('/').pop() || rule.pattern;
    const initial = (fileName.trim()[0] || '?').toUpperCase();

    item.innerHTML = `
      <div style="display: flex; align-items: center; gap: 10px; flex: 1; overflow: hidden;">
        <span class="routing-app-icon" style="${!isEnabled ? 'opacity: 0.4;' : ''}" aria-hidden="true">${escapeHtml(initial)}</span>
        <span style="display: flex; flex-direction: column; min-width: 0; flex: 1;">
          <span class="routing-rule-pattern routing-app-name" style="${patternStyle}" title="${escapeHtml(rule.pattern)}">${escapeHtml(fileName)}</span>
          <span class="routing-app-path">${escapeHtml(rule.pattern)}</span>
        </span>
      </div>
      <div style="display: flex; align-items: center; gap: 8px; flex-shrink: 0;">
        <label class="toggle-switch" style="transform: scale(0.65); margin: 0;" title="${escapeHtml(t('routing.rule.toggle'))}">
          <input type="checkbox" class="routing-rule-toggle-input" ${isEnabled ? 'checked' : ''}>
          <span class="toggle-slider"></span>
        </label>
        <button type="button" class="routing-rule-delete" title="${escapeHtml(t('routing.rule.delete'))}">
          <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>
        </button>
      </div>
    `;
    const toggleInput = item.querySelector('.routing-rule-toggle-input');
    if (toggleInput) toggleInput.addEventListener('change', () => handleToggleRoutingRule(rule.id, toggleInput.checked));
    const delBtn = item.querySelector('.routing-rule-delete');
    if (delBtn) delBtn.addEventListener('click', () => handleDeleteRoutingRule(rule.id));
    listEl.appendChild(item);
  });
}

// A process rule toggle and a process rule delete restart the adapter through the same path
// adding one does, so they owe the user the same signal. Without it the switch looks dead for
// the second or two the reload takes, which reads as "the toggle does nothing".
async function handleToggleRoutingRule(id, enabled) {
  try {
    const reloaded = await invoke('toggle_routing_rule', { id: id, enabled: enabled });
    refreshRoutingRules();
    if (!reloaded && window.restartConnectionIfActive) await window.restartConnectionIfActive();
  } catch (e) {
    console.error('Failed to toggle routing rule:', e);
  }
}

async function handleDeleteRoutingRule(id) {
  try {
    const reloaded = await invoke('delete_routing_rule', { id: id });
    refreshRoutingRules();
    if (!reloaded && window.restartConnectionIfActive) await window.restartConnectionIfActive();
  } catch (e) {
    console.error(e);
  }
}


// ===== Subscription Collapse Memory =====
async function saveCollapsedGroupsToSettings() {
  try {
    localStorage.setItem('vxray_collapsed_groups', JSON.stringify(collapsedGroups));
  } catch (e) {}
}

function loadCollapsedGroupsFromSettings() {
  try {
    const saved = localStorage.getItem('vxray_collapsed_groups');
    if (saved) {
      const parsed = JSON.parse(saved);
      Object.assign(collapsedGroups, parsed);
    }
  } catch (e) {}
}

// ===== Auto-Update Timer =====
// Per-group due times, so the interval each subscription card advertises is the interval that
// actually refreshes it. A single hard-coded 4h tick used to service every group regardless of
// the 1h/4h/12h/24h/48h value the modal saved, which made the control and its badge promise
// behaviour the app never delivered.
const subDueTimes = new Map();
let autoUpdateTimer = null;

function scheduleNextSubscriptionSweep() {
  if (autoUpdateTimer) clearInterval(autoUpdateTimer);
  // A 10-minute sweep is the resolution floor: anything finer would hammer a provider for a
  // 1h subscription that is already due, and the stored intervals are all an hour or more.
  autoUpdateTimer = setInterval(refreshDueSubscriptions, 10 * 60 * 1000);
  // The first check runs immediately rather than after the whole interval, so a launch that
  // missed a scheduled refresh while closed does not wait an arbitrary extra 10 minutes.
  refreshDueSubscriptions();
}

async function refreshDueSubscriptions() {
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

// ===== Enhanced Init =====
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

// ===== Batch Import & Modal Logic =====
function openImportModal() {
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

function closeImportModal() {
  const modal = document.getElementById('import-modal');
  if (modal) modal.style.display = 'none';
  const banner = document.getElementById('import-status-banner');
  if (banner) banner.style.display = 'none';
}

function clearImportText() {
  const textarea = document.getElementById('txt-import-content');
  if (textarea) {
    textarea.value = '';
    textarea.focus();
  }
  updateImportPreview();
}

async function pasteFromClipboard() {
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

// A JSON array of complete Xray configs is a valid subscription body but contains no
// protocol:// token, so it would otherwise parse as zero servers. The conversion runs in Rust --
// it is the same code path a fetched subscription takes, so a paste and a download of the same
// content cannot diverge.
async function parseImportContent(rawText) {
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

async function updateImportPreview() {
  const textarea = document.getElementById('txt-import-content');
  const badge = document.getElementById('import-preview-badge');
  const btn = document.getElementById('btn-do-import');
  if (!textarea || !badge || !btn) return;

  const { servers, subscriptions } = await parseImportContent(textarea.value);
  const total = servers.length + subscriptions.length;

  if (total === 0) {
    badge.className = 'import-preview-badge';
    badge.innerHTML = `<span>${t('import.waiting')}</span>`;
    btn.disabled = true;
    btn.innerHTML = `<span>${t('import.import')}</span>`;
  } else {
    badge.className = 'import-preview-badge has-items';
    const parts = [];
    if (servers.length > 0) parts.push(t('common.servers_n', null, {count: servers.length, n: servers.length}));
    if (subscriptions.length > 0) parts.push(t('common.subscriptions_n', null, {count: subscriptions.length, n: subscriptions.length}));
    badge.innerHTML = `<span>${t('import.recognized', null, {parts: parts.join(', ')})}</span>`;
    btn.disabled = false;
    btn.innerHTML = `<span>${t('import.import_count', null, {count: total, n: total})}</span>`;
  }
}

async function executeBatchImport() {
  const textarea = document.getElementById('txt-import-content');
  const btn = document.getElementById('btn-do-import');
  const banner = document.getElementById('import-status-banner');
  if (!textarea || !btn) return;

  const { servers, subscriptions } = await parseImportContent(textarea.value);
  const total = servers.length + subscriptions.length;
  if (total === 0) return;

  btn.disabled = true;
  btn.innerHTML = `<span>${t('import.importing')}</span>`;

  if (banner) {
    banner.style.display = 'flex';
    banner.style.background = 'var(--ov-008)';
    banner.style.color = 'var(--text-strong)';
    banner.style.border = '1px solid var(--ov-015)';
    banner.innerHTML = `<span>${t('import.processing', null, {n: total})}</span>`;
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
      banner.innerHTML = `<span>${t('import.success', null, {parts: msgParts.join(t('import.and'))})}</span>`;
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
      banner.innerHTML = `<span>${t('import.failed', null, {err})}</span>`;
    }
    btn.disabled = false;
    btn.innerHTML = `<span>${t('import.try_again')}</span>`;
  }
}

// ===== Window Exposures =====
window.switchSettingsTab = switchSettingsTab;
window.switchRoutingTab = switchRoutingTab;
window.switchRoutingSubTab = switchRoutingSubTab;
window.browseExecutable = browseExecutable;
window.handleAddProcessRule = handleAddProcessRule;
window.checkForUpdates = checkForUpdates;
window.startUpdateDownload = startUpdateDownload;
window.pauseUpdateDownload = pauseUpdateDownload;
window.resumeUpdateDownload = resumeUpdateDownload;
window.cancelUpdateDownload = cancelUpdateDownload;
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


// Rebuild everything that renders its own text, so a language switch takes effect
// immediately instead of waiting for the next data refresh.
window.addEventListener('vxray-language-changed', () => {
  updateSmartDash(_lastDashState, _lastDashPing);
  updateConnectBtnText();
  refreshServerList().catch(() => {});
  refreshSubscriptions().catch(() => {});
  refreshRoutingRules().catch(() => {});
  // No data-i18n hooks here -- the labels are assigned imperatively, so they need the
  // same re-render the other dynamic views already get.
  refreshStatsData().catch(() => {});
  // The version badge, the update card, Download Center, Speed Test route/phase and system row are all JS-rendered.
  renderSupportVersion();
  renderUpdateCard();
  renderDownloadCenter();
  refreshSpeedTestRouteUi();
  if (systemInfoLoaded) renderSystemInfo();
  renderLiveMonitorList();
  renderHotspotState();
  setBackupFeedback('', false);
  setHotspotFeedback('', false);
});

// ===== Help System =====
let _helpCurrentTopic = '';
let _helpCurrentLang = 'en';

const helpContent = HELP_CONTENT;

function showHelp(topic) {
  _helpCurrentTopic = topic;
  const content = helpContent[topic];
  if (!content) return;

  _helpCurrentLang = getCurrentLang();

  const modal = document.getElementById('help-modal');
  modal.style.display = 'flex';

  renderHelpContent(content, _helpCurrentLang);
  
  // Update lang buttons
  document.querySelectorAll('.help-lang-btn').forEach(btn => {
    btn.classList.toggle('active', btn.dataset.lang === _helpCurrentLang);
  });
}

function switchHelpLang(lang) {
  _helpCurrentLang = lang;
  const content = helpContent[_helpCurrentTopic];
  if (!content) return;
  
  renderHelpContent(content, lang);
  
  document.querySelectorAll('.help-lang-btn').forEach(btn => {
    btn.classList.toggle('active', btn.dataset.lang === lang);
  });
}

function renderHelpContent(content, lang) {
  const body = document.getElementById('help-modal-body');
  const data = content[lang] || content['en'];
  const isRTL = lang === 'fa' || lang === 'ar';
  
  body.innerHTML = `
    <div class="${isRTL ? 'help-rtl' : ''}">
      <div class="help-title">${data.title}</div>
      ${data.body}
    </div>
  `;
}

function closeHelp() {
  document.getElementById('help-modal').style.display = 'none';
}

// Close help modal on backdrop click
document.addEventListener('click', (e) => {
  const modal = document.getElementById('help-modal');
  if (e.target === modal) {
    closeHelp();
  }
});

// Close help modal on Escape
document.addEventListener('keydown', (e) => {
  if (e.key === 'Escape') {
    const modal = document.getElementById('help-modal');
    if (modal && modal.style.display !== 'none') {
      closeHelp();
    }
  }
});

window.showHelp = showHelp;
window.switchHelpLang = switchHelpLang;
window.closeHelp = closeHelp;

// -----------------------------------------
// TITLEBAR DISCORD-STYLE CONNECTION TELEMETRY GRAPH
// Tracks rolling live ping samples + connection drops/recoveries, computes real
// jitter and average latency, and renders a crisp HiDPI graph inside the hover card.
// -----------------------------------------
const CONN_GRAPH_MAX = 32;
let connTelemetryHistory = []; // Array<{ ok: boolean, ms: number | null, ts: number }>
let _ipCopyResetTimer = null;

function getActiveServerDisplayName() {
  if (!connectedServerLink) return '';
  const item = document.querySelector(`.server-item[data-link="${CSS.escape(connectedServerLink)}"]`);
  if (item) {
    const nameEl = item.querySelector('.server-name');
    if (nameEl && nameEl.textContent) return nameEl.textContent.trim();
  }
  const hashIdx = connectedServerLink.indexOf('#');
  if (hashIdx !== -1) {
    try { return decodeURIComponent(connectedServerLink.slice(hashIdx + 1)).trim(); } catch (_) {}
  }
  return '';
}

function resetTelemetryHistory() {
  if (!connTelemetryHistory.length) return;
  connTelemetryHistory = [];
  refreshTitlebarTelemetryView();
}

function recordTelemetrySample(ok, ms) {
  if (!isRunning || !connectedServerLink) return;
  const validMs = ok && Number.isFinite(ms) && ms > 0 ? Math.round(ms) : null;
  connTelemetryHistory.push({
    ok: validMs !== null,
    ms: validMs,
    ts: Date.now()
  });
  if (connTelemetryHistory.length > CONN_GRAPH_MAX) {
    connTelemetryHistory.shift();
  }
  refreshTitlebarTelemetryView();
  syncTrayPopupState();
}

function syncTrayPopupState() {
  if (typeof invoke !== 'function') return;
  const isConnectedOrActive = _lastDashState === 'connected' || _lastDashState === 'timeout';
  const { latest, avg, jitter } = computeTelemetryMetrics();
  const titleEl = document.getElementById('dash-title');
  const subEl = document.getElementById('dash-subtitle');
  const ipEl = document.getElementById('ip-address');
  const flagEl = document.getElementById('flag-img');
  const tunSwitch = document.getElementById('tun-toggle');
  const blurToggle = document.getElementById('toggle-blur-ip');

  const snapshot = {
    state: _lastDashState,
    statusText: titleEl ? titleEl.textContent : '',
    subtitle: subEl ? subEl.textContent : '',
    history: isConnectedOrActive ? connTelemetryHistory : [],
    latestPing: isConnectedOrActive && latest ? latest : null,
    avg: isConnectedOrActive ? avg : null,
    jitter: isConnectedOrActive ? jitter : null,
    ip: ipEl ? ipEl.textContent : '---.---.---.---',
    flagSrc: (flagEl && flagEl.style.display !== 'none' && flagEl.src) ? flagEl.src : '',
    ipBlurred: !!(blurToggle && blurToggle.checked),
    tunEnabled: !!(tunSwitch && tunSwitch.checked),
    theme: document.documentElement.getAttribute('data-theme') || 'dark',
    lang: typeof getCurrentLang === 'function' ? getCurrentLang() : 'en'
  };

  invoke('update_tray_state', { snapshot }).catch(() => {});
}

function computeTelemetryMetrics() {
  const valid = [];
  const deltas = [];
  let prevValid = null;
  for (const pt of connTelemetryHistory) {
    if (pt.ok && pt.ms !== null) {
      valid.push(pt.ms);
      if (prevValid !== null) deltas.push(Math.abs(pt.ms - prevValid));
      prevValid = pt.ms;
    } else {
      prevValid = null;
    }
  }
  const latest = connTelemetryHistory.length ? connTelemetryHistory[connTelemetryHistory.length - 1] : null;
  const avg = valid.length ? Math.round(valid.reduce((a, b) => a + b, 0) / valid.length) : null;
  const jitter = deltas.length
    ? Math.round(deltas.reduce((a, b) => a + b, 0) / deltas.length)
    : (valid.length === 1 ? 0 : null);
  const peak = valid.length ? Math.max(...valid) : null;
  return { latest, avg, jitter, peak, validCount: valid.length };
}

function drawTitlebarPingGraph() {
  const canvas = document.getElementById('tb-ping-graph');
  const emptyEl = document.getElementById('tb-graph-empty');
  const peakEl = document.getElementById('tb-graph-peak');
  if (!canvas) return;

  const hasSamples = connTelemetryHistory.length > 0;
  if (emptyEl) emptyEl.style.display = hasSamples ? 'none' : 'flex';

  const dpr = Math.min(window.devicePixelRatio || 1, 2);
  const cssW = canvas.clientWidth || 244;
  const cssH = canvas.clientHeight || 44;
  if (canvas.width !== Math.round(cssW * dpr) || canvas.height !== Math.round(cssH * dpr)) {
    canvas.width = Math.round(cssW * dpr);
    canvas.height = Math.round(cssH * dpr);
  }

  const ctx = canvas.getContext('2d');
  if (!ctx) return;
  ctx.save();
  ctx.scale(dpr, dpr);
  ctx.clearRect(0, 0, cssW, cssH);

  const pal = getThemePaletteColors();
  const isLight = pal.isLight;
  const gridColor = pal.grid;
  const goodColor = pal.good;
  const warnColor = pal.warn;
  const badColor = pal.bad;

  // Subtle Discord-style horizontal reference gridlines
  ctx.strokeStyle = gridColor;
  ctx.lineWidth = 1;
  ctx.setLineDash([3, 3]);
  [0.25, 0.5, 0.75].forEach((f) => {
    const gy = Math.round(cssH * f) + 0.5;
    ctx.beginPath();
    ctx.moveTo(0, gy);
    ctx.lineTo(cssW, gy);
    ctx.stroke();
  });
  ctx.setLineDash([]);

  if (!hasSamples) {
    if (peakEl) peakEl.textContent = '—';
    ctx.restore();
    return;
  }

  const validMsList = connTelemetryHistory.filter(p => p.ok && p.ms !== null).map(p => p.ms);
  const rawMax = validMsList.length ? Math.max(...validMsList) : 120;
  const maxScale = Math.max(120, Math.ceil((rawMax * 1.25) / 50) * 50);
  if (peakEl) peakEl.textContent = `0–${maxScale} ms`;

  const padTop = 5;
  const padBot = 5;
  const usableH = cssH - padTop - padBot;
  const n = connTelemetryHistory.length;
  const slots = Math.max(12, CONN_GRAPH_MAX);
  const stepX = cssW / (slots - 1);
  const startSlot = slots - n;

  const getPt = (idx) => {
    const sample = connTelemetryHistory[idx];
    const x = (startSlot + idx) * stepX;
    if (!sample.ok || sample.ms === null) {
      return { x, y: cssH - padBot, ok: false, ms: null };
    }
    const clamped = Math.min(maxScale, Math.max(0, sample.ms));
    const y = padTop + usableH * (1 - clamped / maxScale);
    return { x, y, ok: true, ms: sample.ms };
  };

  const pts = connTelemetryHistory.map((_, i) => getPt(i));

  // Draw error drop columns wherever connection dropped / timed out
  for (let i = 0; i < pts.length; i++) {
    if (!pts[i].ok) {
      ctx.fillStyle = `rgba(${pal.badRgb}, 0.16)`;
      ctx.fillRect(pts[i].x - Math.max(2, stepX * 0.35), padTop, Math.max(4, stepX * 0.7), usableH);

      ctx.beginPath();
      ctx.arc(pts[i].x, cssH - padBot, 2.6, 0, Math.PI * 2);
      ctx.fillStyle = badColor;
      ctx.fill();
    }
  }

  // Group contiguous valid segments so drops visibly break and recover like Discord
  let seg = [];
  const flushSegment = () => {
    if (!seg.length) return;
    const segAvg = seg.reduce((s, p) => s + p.ms, 0) / seg.length;
    const lineColor = segAvg < 250 ? goodColor : (segAvg < 500 ? warnColor : badColor);
    const fillRgb = segAvg < 250 ? pal.goodRgb : (segAvg < 500 ? pal.warnRgb : pal.badRgb);

    if (seg.length === 1) {
      ctx.beginPath();
      ctx.arc(seg[0].x, seg[0].y, 3, 0, Math.PI * 2);
      ctx.fillStyle = lineColor;
      ctx.fill();
      seg = [];
      return;
    }

    // Soft area fill underneath the connected line
    ctx.beginPath();
    ctx.moveTo(seg[0].x, seg[0].y);
    for (let j = 1; j < seg.length; j++) {
      const prev = seg[j - 1];
      const cur = seg[j];
      const midX = (prev.x + cur.x) * 0.5;
      ctx.quadraticCurveTo(prev.x, prev.y, midX, (prev.y + cur.y) * 0.5);
    }
    const last = seg[seg.length - 1];
    ctx.lineTo(last.x, last.y);
    ctx.lineTo(last.x, cssH - padBot);
    ctx.lineTo(seg[0].x, cssH - padBot);
    ctx.closePath();

    const grad = ctx.createLinearGradient(0, padTop, 0, cssH - padBot);
    grad.addColorStop(0, `rgba(${fillRgb}, 0.28)`);
    grad.addColorStop(1, `rgba(${fillRgb}, 0.01)`);
    ctx.fillStyle = grad;
    ctx.fill();

    // Smooth luminous line
    ctx.beginPath();
    ctx.moveTo(seg[0].x, seg[0].y);
    for (let j = 1; j < seg.length; j++) {
      const prev = seg[j - 1];
      const cur = seg[j];
      const midX = (prev.x + cur.x) * 0.5;
      ctx.quadraticCurveTo(prev.x, prev.y, midX, (prev.y + cur.y) * 0.5);
    }
    ctx.lineTo(last.x, last.y);
    ctx.strokeStyle = lineColor;
    ctx.lineWidth = 2;
    ctx.lineJoin = 'round';
    ctx.lineCap = 'round';
    ctx.stroke();

    seg = [];
  };

  for (const p of pts) {
    if (p.ok) seg.push(p);
    else flushSegment();
  }
  flushSegment();

  // Live glowing dot at the rightmost current point
  const tail = pts[pts.length - 1];
  if (tail && tail.ok) {
    const tailColor = tail.ms < 250 ? goodColor : (tail.ms < 500 ? warnColor : badColor);
    const tailRgb = tail.ms < 250 ? pal.goodRgb : (tail.ms < 500 ? pal.warnRgb : pal.badRgb);
    ctx.beginPath();
    ctx.arc(tail.x, tail.y, 5.5, 0, Math.PI * 2);
    ctx.fillStyle = `rgba(${tailRgb}, 0.28)`;
    ctx.fill();

    ctx.beginPath();
    ctx.arc(tail.x, tail.y, 2.8, 0, Math.PI * 2);
    ctx.fillStyle = tailColor;
    ctx.fill();
  }

  ctx.restore();
}

function refreshTitlebarTelemetryView() {
  const elPing = document.getElementById('tb-stat-ping');
  const elJitter = document.getElementById('tb-stat-jitter');
  const elAvg = document.getElementById('tb-stat-avg');
  const pal = getThemePaletteColors();
  const showMetrics = (_lastDashState === 'connected' || _lastDashState === 'timeout') && connTelemetryHistory.length > 0;
  const { latest, avg, jitter } = showMetrics ? computeTelemetryMetrics() : { latest: null, avg: null, jitter: null };

  if (elPing) {
    if (!latest) {
      elPing.textContent = '—';
      elPing.style.color = '';
    } else if (!latest.ok) {
      elPing.textContent = t('dock.dropped');
      elPing.style.color = pal.bad;
    } else {
      elPing.textContent = `${latest.ms} ms`;
      elPing.style.color = latest.ms < 250 ? pal.good : (latest.ms < 500 ? pal.warn : pal.bad);
    }
  }
  if (elJitter) {
    elJitter.textContent = jitter !== null ? `±${jitter} ms` : '—';
  }
  if (elAvg) {
    elAvg.textContent = avg !== null ? `${avg} ms` : '—';
  }

  drawTitlebarPingGraph();
}

function copyCurrentIp(event) {
  if (event) event.stopPropagation();
  const ipEl = document.getElementById('ip-address');
  const hintEl = document.getElementById('tb-ip-copy-hint');
  if (!ipEl) return;
  const val = (ipEl.textContent || '').trim();
  if (!val || val.startsWith('---') || val === t('dock.ip_failed')) return;

  if (navigator.clipboard && navigator.clipboard.writeText) {
    navigator.clipboard.writeText(val).catch(() => {});
  }
  if (hintEl) {
    hintEl.textContent = t('dock.copied_ip');
    hintEl.classList.add('copied');
    if (_ipCopyResetTimer) clearTimeout(_ipCopyResetTimer);
    _ipCopyResetTimer = setTimeout(() => {
      hintEl.textContent = t('dock.copy_ip');
      hintEl.classList.remove('copied');
    }, 1500);
  }
}

window.copyCurrentIp = copyCurrentIp;

// -----------------------------------------
// SPEED TEST MODULE (Minimalist Luminous White)
// -----------------------------------------

let stActive = false;
let stAbortController = null;
let stUiGeneration = 0;
let stPhase = 'idle'; // 'idle' | 'ping' | 'download' | 'upload' | 'done'
let stSparkSamples = [];

const ST_ARC_LEN = 691.15; // Full 360° single circle of radius 110
const ST_SCALE_STOPS = [0, 10, 25, 50, 100, 250, 500];

function mbpsToDialRatio(mbps) {
  const v = Math.max(0, Number(mbps) || 0);
  const maxIdx = ST_SCALE_STOPS.length - 1;
  if (v >= ST_SCALE_STOPS[maxIdx]) return 1;
  for (let i = 0; i < maxIdx; i++) {
    const lo = ST_SCALE_STOPS[i];
    const hi = ST_SCALE_STOPS[i + 1];
    if (v <= hi) {
      const seg = (v - lo) / (hi - lo);
      return (i + seg) / maxIdx;
    }
  }
  return 0;
}

function initSpeedTestDial() {
  // Minimalist dial has no outer tick lines; nothing extra to inject.
}

function refreshSpeedTestRouteUi() {
  const pill = document.getElementById('st-route-pill');
  const routeText = document.getElementById('st-route-text');
  if (pill && routeText) {
    const vpnActive = !!(isRunning && connectedServerLink);
    pill.classList.toggle('is-vpn', vpnActive);
    routeText.textContent = vpnActive ? t('speedtest.route.vpn') : t('speedtest.route.direct');
    routeText.dir = 'auto';
  }
  setSpeedTestPhase(stPhase);
}

function setSpeedTestPhase(phase) {
  stPhase = phase;
  const container = document.getElementById('speedtest-container');
  const phasePill = document.getElementById('st-phase-pill');
  const startLabel = document.getElementById('st-start-label');
  if (container) container.setAttribute('data-phase', phase);

  if (phasePill) {
    phasePill.className = 'st-phase-pill' + (phase !== 'idle' ? ' phase-' + phase : '');
    const keyMap = {
      idle: 'speedtest.phase.ready',
      selecting: 'speedtest.phase.selecting',
      ping: 'speedtest.phase.ping',
      download: 'speedtest.phase.download',
      upload: 'speedtest.phase.upload',
      done: 'speedtest.phase.done'
    };
    phasePill.textContent = t(keyMap[phase] || 'speedtest.phase.ready');
    phasePill.dir = 'auto';
  }

  if (startLabel) {
    startLabel.textContent = phase === 'done' ? t('speedtest.run_again') : t('speedtest.go');
    startLabel.dir = 'auto';
  }

  const pingCard = document.getElementById('st-card-ping');
  const jitterCard = document.getElementById('st-card-jitter');
  const dlCard = document.getElementById('st-card-download');
  const ulCard = document.getElementById('st-card-upload');
  if (pingCard) pingCard.classList.toggle('is-active', phase === 'ping');
  if (jitterCard) jitterCard.classList.toggle('is-active', phase === 'ping');
  if (dlCard) dlCard.classList.toggle('is-active', phase === 'download');
  if (ulCard) ulCard.classList.toggle('is-active', phase === 'upload');
}

function drawSpeedSparkline() {
  const canvas = document.getElementById('st-sparkline');
  if (!canvas) return;
  const ctx = canvas.getContext('2d');
  if (!ctx) return;

  const w = canvas.width;
  const h = canvas.height;
  ctx.clearRect(0, 0, w, h);

  if (stSparkSamples.length < 2) return;

  const maxVal = Math.max(10, ...stSparkSamples) * 1.15;
  const pal = getThemePaletteColors();
  const isLight = pal.isLight;
  const strokeColor = `rgba(${pal.solidRgb}, ${isLight ? 0.85 : 0.92})`;
  const fillTop = `rgba(${pal.solidRgb}, ${isLight ? 0.16 : 0.24})`;
  const fillBot = `rgba(${pal.solidRgb}, 0.0)`;

  const stepX = w / Math.max(1, stSparkSamples.length - 1);
  ctx.save();
  ctx.beginPath();
  stSparkSamples.forEach((val, idx) => {
    const x = idx * stepX;
    const y = h - 3 - ((val / maxVal) * (h - 7));
    if (idx === 0) ctx.moveTo(x, y);
    else ctx.lineTo(x, y);
  });

  if (!isLight) {
    ctx.shadowColor = 'rgba(255, 255, 255, 0.65)';
    ctx.shadowBlur = 7;
  }
  ctx.strokeStyle = strokeColor;
  ctx.lineWidth = 1.7;
  ctx.lineJoin = 'round';
  ctx.lineCap = 'round';
  ctx.stroke();

  ctx.shadowBlur = 0;
  ctx.lineTo(w, h);
  ctx.lineTo(0, h);
  ctx.closePath();
  const grad = ctx.createLinearGradient(0, 0, 0, h);
  grad.addColorStop(0, fillTop);
  grad.addColorStop(1, fillBot);
  ctx.fillStyle = grad;
  ctx.fill();
  ctx.restore();
}

function setGauge(mbps, pushSample = false) {
  const val = Math.max(0, Number(mbps) || 0);
  const ratio = mbpsToDialRatio(val);
  const offset = ST_ARC_LEN * (1 - ratio);

  const elFill = document.getElementById('st-gauge-fill');
  if (elFill) elFill.style.strokeDashoffset = offset.toFixed(2);

  const tip = document.getElementById('st-dial-tip');
  if (tip) {
    const deg = -90 + 360 * ratio;
    const rad = (deg * Math.PI) / 180;
    tip.setAttribute('cx', (130 + 110 * Math.cos(rad)).toFixed(2));
    tip.setAttribute('cy', (130 + 110 * Math.sin(rad)).toFixed(2));
    tip.setAttribute('opacity', val > 0.05 ? '1' : '0');
  }

  const elVal = document.getElementById('st-speed-value');
  if (elVal) elVal.textContent = val >= 100 ? val.toFixed(1) : val.toFixed(2);

  if (pushSample) {
    stSparkSamples.push(val);
    if (stSparkSamples.length > 42) stSparkSamples.shift();
    drawSpeedSparkline();
  }
}

async function startSpeedTest() {
  initSpeedTestDial();
  refreshSpeedTestRouteUi();

  if (stActive) {
    stUiGeneration++;
    stActive = false;
    try { await invoke('cancel_speed_test'); } catch (_) {}
    setGauge(0, false);
    setSpeedTestPhase('idle');
    return;
  }

  stActive = true;
  stUiGeneration++;
  const myGeneration = stUiGeneration;
  let unlisten = null;
  let activeRunId = null;
  let lastSparkPhase = '';

  stSparkSamples = [];
  drawSpeedSparkline();
  setGauge(0, false);

  const elPing = document.getElementById('st-val-ping');
  const elJitter = document.getElementById('st-val-jitter');
  const elDl = document.getElementById('st-val-download');
  const elUl = document.getElementById('st-val-upload');
  const elServerPill = document.getElementById('st-server-pill');
  const elServerName = document.getElementById('st-server-name');
  if (elPing) elPing.textContent = '—';
  if (elJitter) elJitter.textContent = '—';
  if (elDl) elDl.textContent = '—';
  if (elUl) elUl.textContent = '—';
  if (elServerPill) elServerPill.style.display = 'none';
  if (elServerName) elServerName.textContent = '';

  const formatMbps = (v) => (v >= 100 ? v.toFixed(1) : v.toFixed(2));
  const useVpn = !!(isRunning && connectedServerLink);

  setSpeedTestPhase('selecting');

  let finishedCleanly = false;
  try {
    if (window.__TAURI__ && window.__TAURI__.event && window.__TAURI__.event.listen) {
      unlisten = await window.__TAURI__.event.listen('speedtest-event', (ev) => {
        if (myGeneration !== stUiGeneration) return;
        const p = (ev && ev.payload) || {};
        if (activeRunId === null && typeof p.run_id === 'number') {
          activeRunId = p.run_id;
        } else if (activeRunId !== null && typeof p.run_id === 'number' && p.run_id !== activeRunId) {
          return;
        }

        if (p.server_name && elServerPill && elServerName) {
          elServerName.textContent = p.server_name;
          elServerPill.style.display = 'inline-flex';
        }

        if (p.phase && p.phase !== lastSparkPhase) {
          if (p.phase === 'download' || p.phase === 'upload') {
            stSparkSamples = [];
            drawSpeedSparkline();
            setGauge(0, false);
          }
          lastSparkPhase = p.phase;
          if (['selecting', 'ping', 'download', 'upload', 'done'].includes(p.phase)) {
            setSpeedTestPhase(p.phase);
          }
        }

        if (typeof p.ping_ms === 'number' && elPing) {
          elPing.textContent = String(p.ping_ms);
        }
        if (typeof p.jitter_ms === 'number' && elJitter) {
          elJitter.textContent = String(p.jitter_ms);
        }
        if (typeof p.download_mbps === 'number' && elDl) {
          elDl.textContent = formatMbps(p.download_mbps);
        }
        if (typeof p.upload_mbps === 'number' && elUl) {
          elUl.textContent = formatMbps(p.upload_mbps);
        }
        if ((p.phase === 'download' || p.phase === 'upload') && typeof p.current_mbps === 'number') {
          setGauge(p.current_mbps, p.current_mbps > 0.01);
        }
      });
    }

    const res = await invoke('run_speed_test', { useVpn });
    if (myGeneration !== stUiGeneration) return;

    if (res) {
      if (res.server_name && elServerPill && elServerName) {
        elServerName.textContent = res.server_name;
        elServerPill.style.display = 'inline-flex';
      }
      if (typeof res.ping_ms === 'number' && elPing) elPing.textContent = String(res.ping_ms);
      if (typeof res.jitter_ms === 'number' && elJitter) elJitter.textContent = String(res.jitter_ms);
      if (typeof res.download_mbps === 'number' && elDl) elDl.textContent = formatMbps(res.download_mbps);
      if (typeof res.upload_mbps === 'number' && elUl) elUl.textContent = formatMbps(res.upload_mbps);
    }
    finishedCleanly = true;
  } catch (e) {
    const msg = (e && e.message) ? e.message : String(e);
    if (msg === 'CANCELLED' || myGeneration !== stUiGeneration) {
      log(t('log.stopped_by_user'));
    } else {
      log(t('log.speedtest_failed', null, { err: msg }));
    }
  } finally {
    if (unlisten) {
      try { unlisten(); } catch (_) {}
      unlisten = null;
    }
    if (myGeneration === stUiGeneration) {
      stActive = false;
      setGauge(0, false);
      setSpeedTestPhase(finishedCleanly ? 'done' : 'idle');
    }
  }
}

// ============================================================================
// Live Connection Monitor (Option 7 — Per-App & Per-Domain Inspector)
// ============================================================================
let liveMonitorInterval = null;
let liveMonitorInFlight = false;
let liveMonitorPaused = false;
let liveMonitorFilter = 'all'; // 'all' | 'proxy' | 'direct' | 'block'
let liveMonitorSnapshot = null;

function formatMonitorBytes(bytes) {
  const n = Number(bytes) || 0;
  if (n <= 0) return '0 B';
  if (n < 1024) return n + ' B';
  if (n < 1024 * 1024) return (n / 1024).toFixed(n < 10 * 1024 ? 1 : 0) + ' KB';
  if (n < 1024 * 1024 * 1024) return (n / (1024 * 1024)).toFixed(1) + ' MB';
  return (n / (1024 * 1024 * 1024)).toFixed(2) + ' GB';
}

function escapeMonitorHtml(str) {
  return String(str == null ? '' : str)
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

function startLiveMonitorPolling() {
  if (liveMonitorInterval) clearInterval(liveMonitorInterval);
  pollLiveConnections();
  liveMonitorInterval = setInterval(() => {
    const routingOpen = document.getElementById('page-routing')?.classList.contains('active');
    if (!routingOpen || currentRoutingTab !== 'monitor') {
      stopLiveMonitorPolling();
      return;
    }
    if (!liveMonitorPaused) pollLiveConnections();
  }, 1500);
}

function stopLiveMonitorPolling() {
  if (liveMonitorInterval) {
    clearInterval(liveMonitorInterval);
    liveMonitorInterval = null;
  }
}

async function pollLiveConnections() {
  if (liveMonitorInFlight) return;
  liveMonitorInFlight = true;
  try {
    const snap = await invoke('get_live_connections');
    liveMonitorSnapshot = snap || null;
    renderLiveMonitorList();
  } catch (e) {
    console.error('Live monitor poll error:', e);
  } finally {
    liveMonitorInFlight = false;
  }
}

function setMonitorFilter(filter) {
  liveMonitorFilter = filter;
  document.querySelectorAll('.monitor-filter-pill').forEach(btn => {
    btn.classList.toggle('active', btn.getAttribute('data-mfilter') === filter);
  });
  renderLiveMonitorList();
}

function toggleMonitorPause() {
  liveMonitorPaused = !liveMonitorPaused;
  const btn = document.getElementById('btn-monitor-pause');
  const icon = document.getElementById('monitor-pause-icon');
  if (btn) {
    btn.classList.toggle('is-paused', liveMonitorPaused);
    btn.title = t(liveMonitorPaused ? 'routing.monitor.resume' : 'routing.monitor.pause');
  }
  if (icon) {
    icon.innerHTML = liveMonitorPaused
      ? '<polygon points="6 4 20 12 6 20 6 4"></polygon>'
      : '<rect x="6" y="4" width="4" height="16" rx="1"></rect><rect x="14" y="4" width="4" height="16" rx="1"></rect>';
  }
  renderLiveMonitorList();
  if (!liveMonitorPaused) pollLiveConnections();
}

function renderLiveMonitorList() {
  const listEl = document.getElementById('monitor-connections-list');
  const chip = document.getElementById('monitor-mode-chip');
  const dot = document.getElementById('monitor-tab-dot');
  const dlEl = document.getElementById('monitor-total-dl');
  const ulEl = document.getElementById('monitor-total-ul');
  const snap = liveMonitorSnapshot;

  const setCount = (id, n) => {
    const el = document.getElementById(id);
    if (el) el.textContent = String(n || 0);
  };

  if (!snap || !snap.connected) {
    setCount('monitor-count-all', 0);
    setCount('monitor-count-proxy', 0);
    setCount('monitor-count-direct', 0);
    setCount('monitor-count-block', 0);
    if (dlEl) dlEl.textContent = '0 B';
    if (ulEl) ulEl.textContent = '0 B';
    if (dot) dot.classList.remove('is-live');
    if (chip) {
      chip.textContent = t('routing.monitor.mode_offline');
      chip.className = 'monitor-mode-chip';
    }
    if (listEl) {
      listEl.innerHTML = `
        <div class="monitor-empty">
          <div class="monitor-empty-title">${escapeMonitorHtml(t('routing.monitor.offline_title'))}</div>
          <div class="monitor-empty-desc">${escapeMonitorHtml(t('routing.monitor.offline_desc'))}</div>
        </div>`;
    }
    return;
  }

  setCount('monitor-count-all', snap.active_count);
  setCount('monitor-count-proxy', snap.proxy_count);
  setCount('monitor-count-direct', snap.direct_count);
  setCount('monitor-count-block', snap.block_count);
  if (dlEl) dlEl.textContent = formatMonitorBytes(snap.download_total);
  if (ulEl) ulEl.textContent = formatMonitorBytes(snap.upload_total);
  if (dot) dot.classList.toggle('is-live', !liveMonitorPaused);

  if (chip) {
    if (liveMonitorPaused) {
      chip.textContent = t('routing.monitor.mode_paused');
      chip.className = 'monitor-mode-chip is-paused';
    } else if (snap.mode === 'tun') {
      chip.textContent = t('routing.monitor.mode_tun');
      chip.className = 'monitor-mode-chip is-live';
    } else {
      chip.textContent = t('routing.monitor.mode_proxy');
      chip.className = 'monitor-mode-chip is-live';
    }
  }

  if (!listEl) return;
  const query = (document.getElementById('txt-monitor-search')?.value || '').trim().toLowerCase();
  const rows = (snap.connections || []).filter(item => {
    if (liveMonitorFilter !== 'all' && item.route !== liveMonitorFilter) return false;
    if (!query) return true;
    return (
      (item.host || '').toLowerCase().includes(query) ||
      (item.dst_ip || '').toLowerCase().includes(query) ||
      (item.process || '').toLowerCase().includes(query) ||
      (item.rule || '').toLowerCase().includes(query)
    );
  });

  if (rows.length === 0) {
    const msgKey = (snap.connections && snap.connections.length > 0)
      ? 'routing.monitor.empty_filtered'
      : 'routing.monitor.empty_active';
    listEl.innerHTML = `<div class="monitor-empty"><div class="monitor-empty-desc">${escapeMonitorHtml(t(msgKey))}</div></div>`;
    return;
  }

  const labelProxy = t('routing.monitor.filter_vpn');
  const labelDirect = t('routing.monitor.filter_direct');
  const labelBlock = t('routing.monitor.filter_blocked');
  const quickBypass = t('routing.monitor.quick_bypass');
  const quickProxy = t('routing.monitor.quick_proxy');
  const closeTitle = t('routing.monitor.close_one');

  listEl.innerHTML = rows.map(item => {
    const routeLabel = item.route === 'direct' ? labelDirect : (item.route === 'block' ? labelBlock : labelProxy);
    const portSuffix = item.dst_port ? `<span class="monitor-port">:${escapeMonitorHtml(item.dst_port)}</span>` : '';
    const procHtml = item.process
      ? `<span class="monitor-proc" title="${escapeMonitorHtml(item.process_path || item.process)}">${escapeMonitorHtml(item.process)}</span>`
      : '';
    const ruleHtml = item.rule
      ? `<span class="monitor-rule" title="${escapeMonitorHtml(item.rule)}">${escapeMonitorHtml(item.rule)}</span>`
      : '';
    const quickAction = item.route === 'proxy'
      ? `<button type="button" class="monitor-quick-btn" data-maction="direct" data-mhost="${escapeMonitorHtml(item.host)}">${escapeMonitorHtml(quickBypass)}</button>`
      : (item.route === 'direct'
        ? `<button type="button" class="monitor-quick-btn" data-maction="proxy" data-mhost="${escapeMonitorHtml(item.host)}">${escapeMonitorHtml(quickProxy)}</button>`
        : '');

    return `
      <div class="monitor-row">
        <span class="monitor-route-pill ${escapeMonitorHtml(item.route)}">${escapeMonitorHtml(routeLabel)}</span>
        <div class="monitor-col-main">
          <div class="monitor-host-line">
            <span class="monitor-host" title="${escapeMonitorHtml(item.host)}">${escapeMonitorHtml(item.host)}${portSuffix}</span>
            <span class="monitor-proto">${escapeMonitorHtml(item.network || 'TCP')}</span>
          </div>
          <div class="monitor-meta-line">${procHtml}${ruleHtml}</div>
        </div>
        <div class="monitor-traffic">
          <span>↓ ${formatMonitorBytes(item.download)}</span>
          <span class="monitor-traffic-up">↑ ${formatMonitorBytes(item.upload)}</span>
        </div>
        <div class="monitor-row-actions">
          ${quickAction}
          <button type="button" class="monitor-kill-btn" data-mkill="${escapeMonitorHtml(item.id)}" title="${escapeMonitorHtml(closeTitle)}">
            <svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round"><line x1="18" y1="6" x2="6" y2="18"></line><line x1="6" y1="6" x2="18" y2="18"></line></svg>
          </button>
        </div>
      </div>`;
  }).join('');
}

async function closeAllLiveConnections() {
  try {
    await invoke('close_all_live_connections');
    setTimeout(pollLiveConnections, 250);
  } catch (e) {
    console.error('Failed to close all connections:', e);
  }
}

document.addEventListener('DOMContentLoaded', () => {
  const searchEl = document.getElementById('txt-monitor-search');
  if (searchEl) {
    searchEl.addEventListener('input', () => renderLiveMonitorList());
  }
  const listEl = document.getElementById('monitor-connections-list');
  if (listEl) {
    listEl.addEventListener('click', async (e) => {
      const killBtn = e.target.closest('.monitor-kill-btn');
      if (killBtn) {
        const id = killBtn.getAttribute('data-mkill');
        if (id) {
          try {
            await invoke('close_live_connection', { id });
            setTimeout(pollLiveConnections, 200);
          } catch (_) {}
        }
        return;
      }
      const quickBtn = e.target.closest('.monitor-quick-btn');
      if (quickBtn) {
        const action = quickBtn.getAttribute('data-maction');
        const host = cleanRoutingPattern(quickBtn.getAttribute('data-mhost') || '');
        if (!host) return;
        const rule = {
          id: 'rule_' + Date.now() + '_' + Math.random().toString(36).substr(2, 5),
          pattern: host,
          action: action === 'proxy' ? 'proxy' : 'direct',
          kind: 'domain',
          enabled: true,
        };
        try {
          const reloaded = await invoke('add_routing_rule', { rule });
          log(t('routing.monitor.rule_added', null, { target: host }));
          refreshRoutingRules();
          if (!reloaded && window.restartConnectionIfActive) window.restartConnectionIfActive();
        } catch (err) {
          console.error('Quick routing rule failed:', err);
        }
      }
    });
  }
});

// ============================================================================
// True VPN Wi-Fi Personal Hotspot (Option 5)
// ============================================================================
let hotspotStatus = null;
let hotspotBusy = false;
let hotspotPollInterval = null;
let hotspotInputsDirty = false;

function stopHotspotPolling() {
  if (hotspotPollInterval) {
    clearInterval(hotspotPollInterval);
    hotspotPollInterval = null;
  }
}

function scheduleHotspotPollingIfActive() {
  stopHotspotPolling();
  const onSettingsGeneral =
    document.getElementById('page-settings')?.classList.contains('active') &&
    document.getElementById('settings-general')?.classList.contains('active');
  if (onSettingsGeneral && hotspotStatus && hotspotStatus.active) {
    hotspotPollInterval = setInterval(() => {
      const stillOpen =
        document.getElementById('page-settings')?.classList.contains('active') &&
        document.getElementById('settings-general')?.classList.contains('active');
      if (!stillOpen || !hotspotStatus || !hotspotStatus.active) {
        stopHotspotPolling();
        return;
      }
      refreshHotspotStatus(false);
    }, 5000);
  }
}

async function refreshHotspotStatus(forceFillInputs = false) {
  try {
    const st = await invoke('get_hotspot_status');
    hotspotStatus = st || null;
    if (st && (forceFillInputs || !hotspotInputsDirty)) {
      const ssidEl = document.getElementById('input-hotspot-ssid');
      const passEl = document.getElementById('input-hotspot-pass');
      if (ssidEl && st.ssid) ssidEl.value = st.ssid;
      if (passEl && st.password) passEl.value = st.password;
      hotspotInputsDirty = false;
    }
    renderHotspotState();
    scheduleHotspotPollingIfActive();
  } catch (e) {
    console.error('Failed to query hotspot status:', e);
  }
}

function renderHotspotState() {
  const st = hotspotStatus;
  const card = document.getElementById('hotspot-card');
  const badge = document.getElementById('hotspot-status-badge');
  const btn = document.getElementById('btn-hotspot-toggle');
  const btnLabel = document.getElementById('hotspot-toggle-label');
  const banner = document.getElementById('hotspot-req-banner');
  const reqText = document.getElementById('hotspot-req-text');
  const reqAction = document.getElementById('btn-hotspot-req-action');
  const meta = document.getElementById('hotspot-meta');
  const qrBox = document.getElementById('hotspot-qr-box');

  if (!card || !st) return;

  const isActive = !!st.active;
  card.classList.toggle('is-live', isActive);

  if (qrBox && st.qr_svg) {
    qrBox.innerHTML = st.qr_svg;
  }

  if (badge) {
    if (isActive) {
      badge.textContent = st.client_count > 0
        ? t('hotspot.status.clients', null, { count: st.client_count, n: st.client_count })
        : t('hotspot.status.active');
    } else {
      badge.textContent = t('hotspot.status.off');
    }
  }

  if (meta) {
    meta.textContent = isActive ? t('hotspot.meta_live') : t('hotspot.meta_hint');
  }

  if (btn && btnLabel) {
    btn.classList.toggle('is-stop', isActive);
    if (hotspotBusy) {
      btn.disabled = true;
      btnLabel.textContent = t(isActive ? 'hotspot.stopping' : 'hotspot.starting');
    } else {
      btnLabel.textContent = t(isActive ? 'hotspot.stop' : 'hotspot.start');
      btn.disabled = !isActive && (!st.supported || !st.is_admin || !st.vpn_connected || !st.tun_active);
    }
  }

  if (banner && reqText && reqAction) {
    banner.classList.remove('is-error');
    reqAction.style.display = 'none';
    reqAction.onclick = null;

    if (!st.supported && st.error) {
      banner.style.display = 'flex';
      banner.classList.add('is-error');
      reqText.textContent = st.error;
    } else if (!isActive && !st.is_admin) {
      banner.style.display = 'flex';
      reqText.textContent = t('hotspot.req_admin');
      reqAction.style.display = '';
      reqAction.textContent = t('hotspot.action_admin');
      reqAction.onclick = () => {
        invoke('restart_as_admin').catch(e => setHotspotFeedback(String(e), true));
      };
    } else if (!isActive && !st.vpn_connected) {
      banner.style.display = 'flex';
      reqText.textContent = t('hotspot.req_connect');
    } else if (!isActive && !st.tun_active) {
      banner.style.display = 'flex';
      reqText.textContent = t('hotspot.req_tun');
      reqAction.style.display = '';
      reqAction.textContent = t('hotspot.action_tun');
      reqAction.onclick = () => {
        const tunEl = document.getElementById('tun-toggle');
        if (tunEl && !tunEl.checked) {
          if (typeof toggleTunUI === 'function') {
            toggleTunUI();
          } else {
            tunEl.checked = true;
            tunEl.dispatchEvent(new Event('change'));
          }
          setTimeout(() => refreshHotspotStatus(false), 1800);
        }
      };
    } else {
      banner.style.display = 'none';
    }
  }
}

function setHotspotFeedback(msg, isError = false) {
  const el = document.getElementById('hotspot-feedback');
  if (!el) return;
  el.textContent = msg || '';
  el.classList.toggle('is-error', !!isError);
  if (msg && !isError) {
    setTimeout(() => {
      if (el.textContent === msg) el.textContent = '';
    }, 3200);
  }
}

async function saveHotspotCredentialsSilent() {
  const ssid = (document.getElementById('input-hotspot-ssid')?.value || '').trim();
  const password = document.getElementById('input-hotspot-pass')?.value || '';
  if (!ssid || password.length < 8) return;
  try {
    const res = await invoke('save_hotspot_config', { ssid, password });
    hotspotInputsDirty = false;
    if (res && res.qr_svg) {
      const qrBox = document.getElementById('hotspot-qr-box');
      if (qrBox) qrBox.innerHTML = res.qr_svg;
      if (hotspotStatus) {
        hotspotStatus.ssid = res.ssid;
        hotspotStatus.password = res.password;
        hotspotStatus.qr_svg = res.qr_svg;
      }
    }
    setHotspotFeedback(t('hotspot.saved'), false);
  } catch (e) {
    setHotspotFeedback(String(e), true);
  }
}

async function toggleVpnHotspot() {
  if (hotspotBusy) return;
  const currentlyActive = !!(hotspotStatus && hotspotStatus.active);
  hotspotBusy = true;
  setHotspotFeedback('', false);
  renderHotspotState();

  try {
    if (currentlyActive) {
      hotspotStatus = await invoke('stop_vpn_hotspot');
      setHotspotFeedback(t('hotspot.stopped_msg'), false);
    } else {
      const ssid = (document.getElementById('input-hotspot-ssid')?.value || '').trim();
      const password = document.getElementById('input-hotspot-pass')?.value || '';
      hotspotStatus = await invoke('start_vpn_hotspot', { ssid, password });
      hotspotInputsDirty = false;
      setHotspotFeedback(t('hotspot.started_msg'), false);
    }
  } catch (e) {
    setHotspotFeedback(String(e), true);
    await refreshHotspotStatus(false);
  } finally {
    hotspotBusy = false;
    renderHotspotState();
    scheduleHotspotPollingIfActive();
  }
}

function toggleHotspotPassVisibility() {
  const passEl = document.getElementById('input-hotspot-pass');
  if (!passEl) return;
  passEl.type = passEl.type === 'password' ? 'text' : 'password';
}

document.addEventListener('DOMContentLoaded', () => {
  ['input-hotspot-ssid', 'input-hotspot-pass'].forEach(id => {
    const el = document.getElementById(id);
    if (!el) return;
    el.addEventListener('input', () => { hotspotInputsDirty = true; });
    el.addEventListener('change', () => { saveHotspotCredentialsSilent(); });
  });
});

// ============================================================================
// One-Click Backup & Restore Config (Option 6)
// ============================================================================
function setBackupFeedback(msg, isError = false) {
  const el = document.getElementById('backup-feedback');
  if (!el) return;
  if (!msg) {
    el.style.display = 'none';
    el.textContent = '';
    return;
  }
  el.textContent = msg;
  el.classList.toggle('is-error', !!isError);
  el.style.display = 'block';
}

async function handleExportBackup() {
  const btn = document.getElementById('btn-export-backup');
  const label = btn ? btn.querySelector('span') : null;
  if (btn) btn.disabled = true;
  if (label) label.textContent = t('backup.exporting');
  setBackupFeedback('', false);
  try {
    const res = await invoke('export_config_backup');
    if (res && !res.cancelled) {
      setBackupFeedback(
        t('backup.exported_ok', null, {
          servers: res.servers_count,
          subs: res.subscriptions_count,
          rules: res.rules_count,
        }),
        false
      );
    }
  } catch (e) {
    setBackupFeedback(String(e), true);
  } finally {
    if (btn) btn.disabled = false;
    if (label) label.textContent = t('backup.export');
  }
}

async function handleImportBackup() {
  const btn = document.getElementById('btn-import-backup');
  const label = btn ? btn.querySelector('span') : null;
  if (btn) btn.disabled = true;
  if (label) label.textContent = t('backup.importing');
  setBackupFeedback('', false);
  try {
    const res = await invoke('import_config_backup');
    if (res && !res.cancelled) {
      // Apply restored theme, server layout, and language immediately
      if (res.theme) applyTheme(res.theme);
      if (res.server_layout) applyServerLayout(res.server_layout);
      if (res.language) {
        applyLanguage(res.language);
        const langSelectEl = document.getElementById('select-language');
        const sel = document.getElementById('language-dropdown-selected');
        const dd = document.getElementById('language-dropdown');
        if (langSelectEl) langSelectEl.value = res.language;
        if (dd && sel) {
          dd.querySelectorAll('.custom-dropdown-option').forEach(o => {
            const on = o.getAttribute('data-value') === res.language;
            o.classList.toggle('active', on);
            if (on) sel.textContent = o.textContent.trim();
          });
        }
      }

      // Reload all persisted state across every view
      await Promise.allSettled([
        loadSettingsValues(),
        refreshServerList(),
        refreshSubscriptions(),
        refreshRoutingRules(),
        refreshHotspotStatus(true),
      ]);

      setBackupFeedback(
        t('backup.restored_ok', null, {
          servers: res.servers_count,
          subs: res.subscriptions_count,
          rules: res.rules_count,
        }),
        false
      );

      if (window.restartConnectionIfActive) {
        window.restartConnectionIfActive();
      }
    }
  } catch (e) {
    setBackupFeedback(String(e), true);
  } finally {
    if (btn) btn.disabled = false;
    if (label) label.textContent = t('backup.import');
  }
}

window.setMonitorFilter = setMonitorFilter;
window.toggleMonitorPause = toggleMonitorPause;
window.closeAllLiveConnections = closeAllLiveConnections;
window.toggleVpnHotspot = toggleVpnHotspot;
window.toggleHotspotPassVisibility = toggleHotspotPassVisibility;
window.handleExportBackup = handleExportBackup;
window.handleImportBackup = handleImportBackup;
window.refreshHotspotStatus = refreshHotspotStatus;


















