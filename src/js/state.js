// Shared application state and constants (generated module).


export const S = {
  _helpCurrentLang: undefined,
  _helpCurrentTopic: undefined,
  _lastDashPing: undefined,
  _lastDashState: undefined,
  announcementOpenGroups: undefined,
  appVersion: undefined,
  autoFailoverEnabled: undefined,
  autoUpdateTimer: undefined,
  baseIp: undefined,
  checkIpToken: undefined,
  collapsedGroups: undefined,
  connectStartTime: undefined,
  connectedServerLink: undefined,
  consecutivePingFailures: undefined,
  consecutiveReconnects: undefined,
  copyToastTimer: undefined,
  crashCheckInterval: undefined,
  currentEditServerGroup: undefined,
  currentEditServerLink: undefined,
  currentEditServerParsed: undefined,
  currentEditSubKey: undefined,
  currentStatsGroupData: undefined,
  currentStatsIsGroup: undefined,
  currentStatsKey: undefined,
  downloadedInstallerPath: undefined,
  draggedGroupKey: undefined,
  draggedServerGroup: undefined,
  draggedServerLink: undefined,
  isConnectToLinkActive: undefined,
  isConnecting: undefined,
  isDraggingGroup: undefined,
  isDraggingServer: undefined,
  isFailoverInFlight: undefined,
  isInvoking: undefined,
  isReconnecting: undefined,
  isRunning: undefined,
  isTunRouted: undefined,
  isTunSwitching: undefined,
  lastFailoverAt: undefined,
  lastSystemInfo: undefined,
  lastUpdateInfo: undefined,
  livePingInterval: undefined,
  logsOpen: undefined,
  networkChangedTimer: undefined,
  processRuleAddInFlight: undefined,
  recommendedCache: undefined,
  recommendedFreshChecked: undefined,
  recommendedScan: undefined,
  selectedServerLink: undefined,
  shouldStopTesting: undefined,
  stAbortController: undefined,
  stActive: undefined,
  stGaugeMax: undefined,
  stUiGeneration: undefined,
  statsModalInterval: undefined,
  systemInfoLoaded: undefined,
  tcpTestingActive: undefined,
  testingActive: undefined,
  trafficFlushTimer: undefined,
  trafficUnlisten: undefined,
  updateCheckError: undefined,
  updateChecking: undefined,
  updateDownloading: undefined,
  updatePendingManual: undefined,
  updateProgressUnlisten: undefined,
};


export const { invoke } = window.__TAURI__.core;


export const serverList = document.getElementById('server-list');


export const logViewer = document.getElementById('log-viewer');


export const btnConnect = document.getElementById('btn-connect');


export const btnTest = document.getElementById('btn-test');


export const btnLogs = document.getElementById('btn-logs');


export const statusLabel = document.getElementById('status-label');


export const livePing = document.getElementById('live-ping');


export const flagImg = document.getElementById('flag-img');


export const locPrefix = document.getElementById('loc-prefix');


export const countryName = document.getElementById('country-name');


export const ipAddress = document.getElementById('ip-address');


export const tunToggle = document.getElementById('tun-toggle');


export const btnUpdateSubs = document.getElementById('btn-update-subs');


export const toggleAutoReconnect = document.getElementById('toggle-auto-reconnect');


export const toggleAutoStart = document.getElementById('toggle-auto-start');


export const toggleStartMinimized = document.getElementById('toggle-start-minimized');


export const rowStartMinimized = document.getElementById('row-start-minimized');


export const PROXY_PREFIXES = ['vless://', 'vmess://', 'ss://', 'trojan://', 'hy2://', 'hysteria2://', 'tuic://'];


export const SUB_CARD_ICONS = {
  refresh: '<svg class="sub-act-svg" width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="23 4 23 10 17 10"></polyline><polyline points="1 20 1 14 7 14"></polyline><path d="M3.51 9a9 9 0 0 1 14.85-3.36L23 10M1 14l4.64 4.36A9 9 0 0 0 20.49 15"></path></svg>',
  stats: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M18 20V10M12 20V4M6 20v-6"></path></svg>',
  edit: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 4H4a2 2 0 0 1-2 2v14a2 2 0 0 1 2 2h14a2 2 0 0 1 2-2v-7"></path><path d="M18.5 2.5a2.121 2.121 0 0 1 3 3L12 15l-4 1 1-4 9.5-9.5z"></path></svg>',
  trash: '<svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><polyline points="3 6 5 6 21 6"></polyline><path d="M19 6v14a2 2 0 0 1-2 2H7a2 2 0 0 1-2-2V6m3 0V4a2 2 0 0 1 2-2h4a2 2 0 0 1 2 2v2"></path></svg>',
  clock: '<svg width="11" height="11" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><circle cx="12" cy="12" r="10"></circle><polyline points="12 6 12 12 16 14"></polyline></svg>',
  link: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round"><path d="M10 13a5 5 0 0 0 7.54.54l3-3a5 5 0 0 0-7.07-7.07l-1.72 1.71"></path><path d="M14 11a5 5 0 0 0-7.54-.54l-3 3a5 5 0 0 0 7.07 7.07l1.71-1.71"></path></svg>',
  speaker: '<svg width="12" height="12" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M11 5L6 9H2v6h4l5 4V5z"></path><path d="M15.54 8.46a5 5 0 0 1 0 7.07"></path><path d="M19.07 4.93a10 10 0 0 1 0 14.14"></path></svg>',
};


export const routingSubTab = { bypass: 'domains', proxy: 'domains' };


export const recommendedLoaded = { bypass: false, proxy: false };


export const PROCESS_RULE_REASONS = { link_forces_xray: 'routing.apps.rule_inert_xhttp', rule_inert_system_proxy: 'routing.apps.rule_inert_system_proxy' };


export const subDueTimes = new Map();


export const helpContent = HELP_CONTENT;


export const NET_SETTING_CONTROLS = [
  { key: 'ipv6_mode', id: 'select-ipv6-mode', kind: 'select', reconnect: true },
  { key: 'tun_stack', id: 'select-tun-stack', kind: 'select', reconnect: true },
  { key: 'tun_mtu', id: 'input-tun-mtu', kind: 'number', reconnect: true },
  { key: 'local_port', id: 'input-local-port', kind: 'number', reconnect: true },
  { key: 'clash_api_port', id: 'input-clash-port', kind: 'number', reconnect: true },
  { key: 'fakeip_enabled', id: 'toggle-fakeip', kind: 'bool', reconnect: true },
  { key: 'block_quic', id: 'toggle-block-quic', kind: 'bool', reconnect: true },
  { key: 'allow_lan', id: 'toggle-allow-lan', kind: 'bool', reconnect: true },
  { key: 'allow_insecure_tls', id: 'toggle-allow-insecure-tls', kind: 'bool', reconnect: true },
  { key: 'auto_failover', id: 'toggle-auto-failover', kind: 'bool', reconnect: false },
];


export const CORE_LOG_MAX_LINES = 500;

S.autoFailoverEnabled = false;

S.isFailoverInFlight = false;

S.lastFailoverAt = 0;

S.networkChangedTimer = null;

S.trafficUnlisten = null;

S.trafficFlushTimer = null;

S.selectedServerLink = null;

S.connectedServerLink = null;

S.isRunning = false;

S.isConnecting = false;

S.isInvoking = false;

S.testingActive = false;

S.logsOpen = false;

S.livePingInterval = null;

S.crashCheckInterval = null;

S.connectStartTime = 0;

S.consecutivePingFailures = 0;

S.baseIp = null;

S.isTunRouted = false;

S.isDraggingGroup = false;

S.isDraggingServer = false;

S.draggedServerLink = null;

S.draggedServerGroup = null;

S._lastDashState = 'offline';

S._lastDashPing = null;

S.collapsedGroups = {};

S.announcementOpenGroups = {};

S.draggedGroupKey = null;

S.isConnectToLinkActive = false;

S.checkIpToken = 0;

S.isReconnecting = false;

S.consecutiveReconnects = 0;

S.shouldStopTesting = false;

S.tcpTestingActive = false;

S.isTunSwitching = false;

S.copyToastTimer = null;

S.lastUpdateInfo = null;

S.updateChecking = false;

S.updateDownloading = false;

S.updateCheckError = null;

S.downloadedInstallerPath = null;

S.updateProgressUnlisten = null;

S.appVersion = '';

S.systemInfoLoaded = false;

S.lastSystemInfo = null;

S.updatePendingManual = false;

S.recommendedCache = null;

S.recommendedScan = null;

S.recommendedFreshChecked = false;

S.processRuleAddInFlight = false;

S.statsModalInterval = null;

S.currentStatsKey = null;

S.currentStatsIsGroup = false;

S.currentStatsGroupData = null;

S.currentEditServerGroup = null;

S.currentEditServerLink = null;

S.currentEditServerParsed = null;

S.currentEditSubKey = null;

S.autoUpdateTimer = null;

S._helpCurrentTopic = '';

S._helpCurrentLang = 'en';

S.stActive = false;

S.stAbortController = null;

S.stUiGeneration = 0;

S.stGaugeMax = 100;
