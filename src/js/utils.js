// utils domain module (native ES module, split from legacy app.js).
import { SUB_CARD_ICONS } from './state.js';

export function errorTag(e) {
  return isTaggedError(e) ? e.slice(5).split('|', 2)[0] : null;
}

export function extractFlagEmoji(text) {
  const match = text.match(/[\uD83C][\uDDE6-\uDDFF][\uD83C][\uDDE6-\uDDFF]/);
  return match ? match[0] : null;
}

export function emojiToCountryCode(emoji) {
  try {
    const codePoints = [...emoji].map(c => c.codePointAt(0));
    return codePoints.map(cp => String.fromCharCode(cp - 0x1F1E6 + 0x61)).join('');
  } catch (_) {
    return null;
  }
}

export function hashCode(str) {
  let hash = 0;
  for (let i = 0; i < str.length; i++) {
    const char = str.charCodeAt(i);
    hash = ((hash << 5) - hash) + char;
    hash = hash & hash; // Convert to 32-bit integer
  }
  return Math.abs(hash);
}

export function escapeHtml(value) {
  return String(value == null ? '' : value).replace(/[&<>"'`]/g, ch => ({
    '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;', '`': '&#96;'
  }[ch]));
}

export function computeExpireInfo(expireTs) {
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

export function subEl(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined && text !== null) node.textContent = String(text);
  return node;
}

export function subIconSvg(key) {
  const span = document.createElement('span');
  span.style.display = 'inline-flex';
  span.style.alignItems = 'center';
  span.innerHTML = SUB_CARD_ICONS[key];
  const svg = span.firstElementChild;
  span.remove();
  return svg;
}

export function looksLikeAddress(p) {
    if (/^\d{1,3}(\.\d{1,3}){3}$/.test(p)) return true;         // 192.168.1.1
    if (/^\d{1,3}(\.\d{1,3}){3}\/\d{1,2}$/.test(p)) return true; // 10.0.0.0/8
    if (/^[0-9a-fA-F:]+$/.test(p) && p.includes(':')) return true; // IPv6, ::/0
    return false;
}

export function cleanRoutingPattern(raw) {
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

export function formatBytes(bytes) {
  if (!bytes || bytes === 0) return '0 B';
  const k = 1024;
  const sizes = ['B', 'KB', 'MB', 'GB', 'TB'];
  const i = Math.floor(Math.log(bytes) / Math.log(k));
  return parseFloat((bytes / Math.pow(k, i)).toFixed(2)) + ' ' + sizes[i];
}
