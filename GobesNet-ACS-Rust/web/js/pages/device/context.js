import { icon } from '../../core/icons.js';
import { esc } from '../../core/utils.js';
import { t } from '../../core/i18n.js';
import {
  collectPortMappings,
  collectWanSlots,
  getOpticalInfo,
  getPrimaryVlan,
  getWifiSummary,
} from './derive.js';

export function createDeviceContext(device, params, tasks, thresholds = null, profile = null, rxHistory = []) {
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

  const editCell = (path, value) => `
    <span class="edit-cell">
      ${editButton(path, value)}
      <span class="mono">${value !== undefined && value !== '' ? esc(value) : '-'}</span>
    </span>`;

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
    wifi: getWifiSummary(params, profile),
    rxHistory,
  };
}
