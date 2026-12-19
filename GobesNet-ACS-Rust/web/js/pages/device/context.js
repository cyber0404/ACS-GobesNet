import { icon } from '../../core/icons.js?v=0.1.19';
import { esc } from '../../core/utils.js?v=0.1.19';
import { t } from '../../core/i18n.js?v=0.1.19';
import {
  collectPortMappings,
  collectWanSlots,
  getOpticalInfo,
  getPrimaryVlan,
  getWifiSummary,
} from './derive.js?v=0.1.19';

export function createDeviceContext(device, params, tasks, thresholds = null, profile = null, rxHistory = [], note = '', extra = {}) {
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
      data-value="${esc(value ?? '')}">
      ${icon('edit', 'icon-sm')}
    </button>`;

  const editCell = (path, value) => {
    const raw = value === undefined || value === null ? '' : String(value);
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
