import { esc } from '../../../core/utils.js?v=0.1.11';
import { icon } from '../../../core/icons.js?v=0.1.11';
import { t } from '../../../core/i18n.js?v=0.1.11';
import {
  bandBreakdownHtml,
  formatClientRate,
  getWifiSummary,
  shortBand,
} from '../derive.js?v=0.1.11';

export function renderWlanTab({ device, params, editCell, wifi: contextWifi, profile }) {
  const wifi = contextWifi || getWifiSummary(params, profile);
  const wlanMap = {};
  wifi.wlans.forEach((wlan) => {
    wlanMap[wlan.idx] = wlan;
  });

  for (let i = 1; i <= 4; i++) {
    if (!wlanMap[i]) {
      wlanMap[i] = {
        base: `InternetGatewayDevice.LANDevice.1.WLANConfiguration.${i}`,
        idx: i,
        band: i >= 5 ? '5GHz' : '2.4GHz',
        enabled: false,
        ssid: '',
        leaves: { Enable: 'false', SSID: '', BeaconType: 'None' },
        synthetic: true,
      };
    }
  }

  const wlans = Object.values(wlanMap).sort((a, b) => a.idx - b.idx);
  const associated = wifi.associated;
  const bandSummary = bandBreakdownHtml(wifi.clientsByBand);

  const wlanRows = wlans.map((wlan) => {
    const passLeaf = wlan.leaves['PreSharedKey.1.KeyPassphrase'] !== undefined
      ? 'PreSharedKey.1.KeyPassphrase'
      : 'KeyPassphrase';
    const passValue = wlan.leaves[passLeaf] || '';

    return `
      <tr>
        <td>
          <strong>WLAN ${wlan.idx}</strong>
          <small class="muted"> ${esc(shortBand(wlan.band))}</small>
          ${wlan.synthetic ? `<span class="tag tag-warn">${t('Belum terbaca')}</span>` : `<span class="tag ${wlan.enabled ? 'tag-on' : 'tag-warn'}">${wlan.enabled ? t('Aktif') : t('Nonaktif')}</span>`}
        </td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.Enable', wlan.leaves.Enable)}</td>
        <td>${wlan.synthetic ? esc(wlan.ssid || '-') : editCell(wlan.base + '.SSID', wlan.leaves.SSID)}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.' + passLeaf, passValue ? '••••••' : '')}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.BeaconType', wlan.leaves.BeaconType)}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.Channel', wlan.leaves.Channel)}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.TransmitPower', wlan.leaves.TransmitPower)}</td>
        <td class="mono">${esc(
          wlan.leaves.TotalAssociations
          || wlan.leaves.AssociatedDeviceNumberOfEntries
          || associated.filter((item) => item.wlan === wlan.idx).length
          || '0'
        )}</td>
        <td class="mono">${esc(wlan.leaves.BSSID || '-')}</td>
      </tr>`;
  }).join('');

  const hasHostFallback = associated.some((item) => item.fromHost) && !associated.some((item) => item.rssi || item.rate);
  const assocRows = associated.map((item) => {
    const displayName = item.name || item.hostName || (item.fromHost ? t('Tanpa nama') : '-');
    const rssi = item.rssi !== '' ? `${item.rssi} dBm` : '-';
    const snr = item.snr !== '' ? `${item.snr} dB` : '-';

    return `
      <tr>
        <td><strong>${esc(displayName)}</strong></td>
        <td>
          <strong>${item.wlan != null ? `WLAN ${esc(item.wlan)}` : t('WiFi host')}</strong>
          <small class="muted">${esc(item.ssid || '-')} · ${esc(shortBand(item.radio))}</small>
        </td>
        <td class="mono">${esc(item.mac)}</td>
        <td class="mono">${esc(item.ip || '-')}</td>
        <td class="mono">${esc(rssi)}</td>
        <td class="mono">${esc(snr)}</td>
        <td class="mono">${esc(item.mode || '-')}</td>
        <td class="mono">${esc(formatClientRate(item.rate))}</td>
        <td>${item.isConnected ? `<span class="tag tag-on">${t('Connected')}</span>` : esc(item.auth || '-')}</td>
      </tr>`;
  }).join('');

  const realWlans = wlans.filter((wlan) => !wlan.synthetic);
  const defaultSlot = (realWlans.find((wlan) => !wlan.enabled) || realWlans[0])?.idx;
  const wlanOptions = realWlans.map((wlan) => `
    <option value="${wlan.idx}" ${wlan.idx === defaultSlot ? 'selected' : ''} data-current-ssid="${esc(wlan.ssid || '')}" data-enabled="${wlan.enabled ? '1' : '0'}">WLAN ${wlan.idx} (${esc(shortBand(wlan.band))}) · ${esc(wlan.ssid || '-')} · ${wlan.enabled ? t('Aktif') : t('Nonaktif')}</option>`).join('');

  return `
    <div class="row-between gap-bottom">
      <div>
        <strong>${t('SSID / WLAN ({count} slot)', { count: wlans.length })}</strong>
        <div class="muted fs-115 wlan-summary">
          <span>${t('{total} SSID ({ssidCount} aktif) · {clientCount} client', { total: wlans.length, ssidCount: wifi.activeWlans.length, clientCount: associated.length })}</span>
          ${bandSummary}
        </div>
      </div>
      <div class="row-wrap">
        <button type="button" class="btn btn-sm" data-action="toggle-panel" data-target="quickWlanBox">
          ${icon('zap', 'icon-sm')} ${t('Quick setup hotspot / SSID')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="refresh-device" data-id="${esc(device.id)}">
          ${icon('refresh', 'icon-sm')} ${t('Refresh WLAN')}
        </button>
      </div>
    </div>

    <div class="subpanel" id="quickWlanBox" hidden>
      <div class="row-between gap-bottom">
        <h4>${t('Quick setup SSID / hotspot')}</h4>
        <button type="button" class="chip" data-action="fill-hotspot-preset">${t('Preset hotspot WLAN 2 (terbuka)')}</button>
      </div>
      <div class="form-grid gap-bottom">
        <div class="field">
          <label for="qw_slot">${t('Slot WLAN')}</label>
          <select id="qw_slot">${wlanOptions}</select>
        </div>
        <div class="field">
          <label for="qw_en">${t('Status')}</label>
          <select id="qw_en">
            <option value="true">${t('Aktif')}</option>
            <option value="false">${t('Nonaktif')}</option>
          </select>
        </div>
        <div class="field">
          <label for="qw_ssid">${t('Nama SSID')}</label>
          <input id="qw_ssid" placeholder="${t('mis. HOTSPOT-ONT')}">
        </div>
        <div class="field">
          <label for="qw_sec">${t('Security (BeaconType)')}</label>
          <select id="qw_sec">
            <option value="None">${t('None (Open / hotspot voucher)')}</option>
            <option value="WPAand11i">${t('WPA/WPA2-PSK (WPAand11i)')}</option>
            <option value="11i">${t('WPA2-PSK (11i)')}</option>
            <option value="Basic">${t('Basic (Open ZTE lama)')}</option>
          </select>
        </div>
        <div class="field">
          <label for="qw_pass">${t('Password (kosongkan jika open)')}</label>
          <input id="qw_pass" type="password" autocomplete="new-password" class="mono" placeholder="${t('Minimal 8 karakter')}">
        </div>
      </div>
      <div class="row-wrap">
        <button type="button" class="btn btn-sm" data-action="submit-quick-wlan" data-id="${esc(device.id)}">
          ${t('Terapkan & Summon')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="toggle-panel" data-target="quickWlanBox">
          ${t('Tutup')}
        </button>
      </div>
    </div>

    <div class="table-wrap gap-bottom">
      <table>
        <thead>
          <tr>
            <th>${t('Slot')}</th>
            <th>${t('Enable')}</th>
            <th>${t('SSID Name')}</th>
            <th>${t('Password (KeyPassphrase)')}</th>
            <th>${t('Security (BeaconType)')}</th>
            <th>${t('Channel')}</th>
            <th>${t('TX Power')}</th>
            <th>${t('Clients')}</th>
            <th>${t('BSSID')}</th>
          </tr>
        </thead>
        <tbody>
          ${wlans.length === 0
            ? `<tr><td colspan="9" class="empty-state">${t('Belum ada slot WLAN. Refresh perangkat untuk menarik data.')}</td></tr>`
            : wlanRows}
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Perangkat WiFi terhubung ({count})', { count: associated.length })}</h4>
    ${hasHostFallback
      ? `<div class="muted fs-115 gap-bottom">${t('RSSI, SNR, mode, dan rate tidak tersedia dari perangkat ini karena ONT hanya mengirim daftar host WiFi (bukan subtree AssociatedDevice).')}</div>`
      : ''}
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>${t('Nama Client')}</th>
            <th>${t('SSID / Band')}</th>
            <th>${t('MAC Address')}</th>
            <th>${t('IP Address')}</th>
            <th>${t('RSSI')}</th>
            <th>${t('SNR')}</th>
            <th>${t('Mode')}</th>
            <th>${t('Rate')}</th>
            <th>${t('Auth State')}</th>
          </tr>
        </thead>
        <tbody>
          ${associated.length === 0
            ? `<tr><td colspan="9" class="empty-state">${t('Tidak ada perangkat WiFi terhubung saat ini.')}</td></tr>`
            : assocRows}
        </tbody>
      </table>
    </div>`;
}
