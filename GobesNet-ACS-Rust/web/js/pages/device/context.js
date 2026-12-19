import { icon } from '../../core/icons.js?v=0.2.8';
import { esc } from '../../core/utils.js?v=0.2.8';
import { t } from '../../core/i18n.js?v=0.2.8';
import { state } from '../../core/state.js?v=0.2.8';
import {
  collectPortMappings,
  collectWanSlots,
  getOpticalInfo,
  getPrimaryVlan,
  getWifiSummary,
} from './derive.js?v=0.2.8';

// Nilai sensitif (password WLAN/PPPoE/akun, preshared key, secret) tidak
// pernah masuk DOM sebagai plaintext: tampilan ••••••, data-value kosong,
// title hanya path, dan pencarian parameter tidak mencocokkan nilainya.
// Nilai asli hanya di memori modul ini untuk tombol Lihat khusus admin.
const secretStore = new Map();

export function isSensitivePath(path) {
  return /pass(word|phrase)?|presharedkey|wpa.?key|secret|community/i.test(String(path || ''));
}

export function registerSecret(key, value) {
  if (value === undefined || value === null || String(value) === '' || /^•+$/.test(String(value))) {
    secretStore.delete(key);
    return;
  }
  secretStore.set(key, String(value));
}

export function getSecret(key) {
  return secretStore.get(key) || '';
}

export function secretRevealHtml(path, value) {
  const raw = value === undefined || value === null ? '' : String(value);
  if (!raw) return `<span class="mono">-</span>`;
  // Backend menyamarkan password untuk non-admin menjadi ••••••: itu
  // berarti password ADA, bukan kosong — tampilkan ••••••, jangan '-'.
  // Tombol Lihat hanya untuk admin dan hanya bila nilai asli memang
  // diterima (tersimpan di secretStore), supaya tidak ada tombol palsu.
  const masked = /^•+$/.test(raw);
  if (!masked) registerSecret(path, raw);
  const reveal = state.role === 'admin' && !masked
    ? ` <button type="button" class="btn btn-ghost btn-sm secret-reveal-btn" data-action="toggle-secret" data-path="${esc(path)}" aria-pressed="false">${t('Lihat')}</button>`
    : '';
  return `<span class="mono secret-value" data-secret-for="${esc(path)}">••••••</span>${reveal}`;
}

export function createDeviceContext(device, params, tasks, thresholds = null, profile = null, rxHistory = [], note = '', extra = {}) {
  secretStore.clear();
  const pmap = {};
  params.forEach((param) => {
    pmap[param.path] = param.value;
  });

  const editButton = (path, value) => `
    <button
      type="button"
      class="edit-button"
      title="${t('Edit {path}', { path: esc(path) })}"
      data-action="edit-param"
      data-id="${esc(device.id)}"
      data-path="${esc(path)}"
      data-value="${isSensitivePath(path) ? '' : esc(value ?? '')}">
      ${icon('edit', 'icon-sm')}
    </button>`;

  const editCell = (path, value) => {
    const raw = value === undefined || value === null ? '' : String(value);
    if (isSensitivePath(path)) {
      return `
    <span class="edit-cell">
      ${editButton(path, value)}
      ${secretRevealHtml(path, raw)}
    </span>`;
    }
    const isEnable = /(^|\.)Enable$/.test(path) || path.endsWith('Enable');
    const display = raw === '' ? '-'
      : isEnable && ['1', 'true', 'yes'].includes(raw.trim().toLowerCase()) ? t('Aktif')
      : isEnable && ['0', 'false', 'no'].includes(raw.trim().toLowerCase()) ? t('Nonaktif')
      : raw;
    return `
    <span class="edit-cell">
      ${editButton(path, value)}
      <span class="mono">${esc(display)}</span>
    </span>`;
  };

  const webIp = device.pppoe_ip || device.ip_address || '';
  const wans = collectWanSlots(params);

  return {
    device,
    params,
    tasks,
    thresholds: thresholds || { optimal: -20, good: -24, alarm: -27 },
    profile,
    pmap,
    editButton,
    editCell,
    secretRevealHtml,
    webIp,
    wans,
    optical: getOpticalInfo(pmap, device),
    primaryVlan: getPrimaryVlan(wans),
    portMappings: collectPortMappings(params),
    wifi: getWifiSummary(params, profile, device),
    rxHistory,
    note,
    olt: extra.olt || null,
    odp: extra.odp || {},
    statusHistory: extra.status_history || [],
  };
}
