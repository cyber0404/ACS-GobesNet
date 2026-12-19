import { esc, formatUptime } from '../../../core/utils.js?v=0.2.6';
import { icon } from '../../../core/icons.js?v=0.2.6';
import { state } from '../../../core/state.js?v=0.2.6';
import { formatDateTime, t } from '../../../core/i18n.js?v=0.2.6';
import {
  bandBreakdownHtml,
  formatDbm,
  isPortMappingEnabled,
  rxQuality,
  shortBand,
  ssidClientListHtml,
} from '../derive.js?v=0.2.6';

function formatMetric(value, unit, digits = 2) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return '-';
  return `${Number(value).toFixed(digits)} ${unit}`;
}

function infoRow(label, valueHtml, valueClass = '') {
  return `
    <div class="detail-info-row">
      <span class="detail-info-label">${esc(label)}</span>
      <span class="detail-info-value ${valueClass}">${valueHtml || '-'}</span>
    </div>`;
}

function renderSection(section, title, iconName, body) {
  const expanded = state.detailSections[section] !== false;
  return `
    <section class="detail-section">
      <button
        type="button"
        class="detail-section-toggle"
        data-action="toggle-detail-section"
        data-section="${section}"
        aria-expanded="${expanded}">
        <span class="detail-section-label">
          <span class="detail-section-icon">${icon(iconName, 'icon-sm')}</span>
          <span>${esc(title)}</span>
        </span>
        <span class="detail-section-chevron ${expanded ? 'open' : ''}">
          ${icon('chevron', 'icon-sm')}
        </span>
      </button>
      <div
        class="detail-section-body"
        id="detail-section-${section}"
        ${expanded ? '' : 'hidden'}>
        ${body}
      </div>
    </section>`;
}

export function renderSummaryTab({
  device,
  pmap,
  editCell,
  webIp,
  optical,
  primaryVlan,
  portMappings,
  wifi,
  thresholds,
  rxHistory = [],
  note = '',
  olt = null,
  odp = {},
  statusHistory = [],
}) {
  const informPath = device.data_model === 'TR-181'
    ? 'Device.ManagementServer.PeriodicInformInterval'
    : 'InternetGatewayDevice.ManagementServer.PeriodicInformInterval';

  const quality = rxQuality(optical.rx, thresholds);
  const qualityTone = quality.className === 'tag-on'
    ? 'good'
    : quality.className === 'tag-warn'
      ? 'warn'
      : 'bad';
  const rxValue = optical.rx != null
    ? `<span class="detail-rx-value">${esc(formatDbm(optical.rx))}</span>
       <span class="tag ${quality.className}">${esc(quality.label)}</span>`
    : `<span class="tag tag-warn">${t('N/A')}</span>`;

  const ponStatus = optical.ponStatus || '';
  const ponIsUp = ponStatus.toLowerCase() === 'up' || ponStatus.toLowerCase() === 'connected';
  const activeMappings = portMappings.filter(isPortMappingEnabled);
  const mappingNames = activeMappings
    .map((mapping) => mapping.leaves['X_ZTE-COM_Name'] || mapping.leaves.PortMappingDescription)
    .filter(Boolean);
  const mappingSummary = activeMappings.length > 0
    ? `${t('{count} aktif', { count: activeMappings.length })}${mappingNames.length ? ` · ${mappingNames.join(', ')}` : ''}`
    : '-';

  const allWlans = wifi.wlans;
  const allSsidTags = allWlans.map((wlan) => `
        <span class="detail-tag">
          WLAN ${wlan.idx} · ${esc(wlan.ssid || '(kosong)')} · ${esc(shortBand(wlan.band))} · ${wlan.synthetic ? t('Belum terbaca') : wlan.enabled ? t('Aktif') : t('Nonaktif')}
        </span>`).join('');

  const bandSummary = bandBreakdownHtml(wifi.clientsByBand);
  const vlanValue = primaryVlan.value
    ? `${editCell(primaryVlan.path, primaryVlan.value)} <span class="detail-inline-note">${t('WAN utama')}</span>`
    : '-';

  const deviceInfoBody = `
    ${infoRow(t('Device ID'), `<span class="mono detail-break">${esc(device.id)}</span>`)}
    ${infoRow(t('Serial Number'), `<span class="mono">${esc(device.serial_number || '-')}</span>`)}
    ${infoRow(t('Product Class'), esc(device.product_class || '-'))}
    ${infoRow(t('Model Name'), `<strong>${esc(device.model_name || '-')}</strong>`)}
    ${infoRow(t('OUI'), `<span class="mono">${esc(device.oui || '-')}</span>`)}
    ${infoRow(t('Manufacturer'), esc(device.manufacturer || '-'))}
    ${infoRow(t('Hardware Version'), `<span class="mono">${esc(device.hardware_version || '-')}</span>`)}
    ${infoRow(t('Software Version'), `<span class="mono">${esc(device.software_version || '-')}</span>`)}
    ${infoRow(t('WAN MAC'), `<span class="mono">${esc(device.wan_mac || '-')}</span>`)}
    ${infoRow(t('TR-069 IP'), `<span class="mono">${esc(device.ip_address || '-')}</span>`)}
    ${infoRow(t('Uptime'), esc(formatUptime(device.uptime_seconds)))}
    ${infoRow(t('Last Inform'), `<span class="mono">${esc(formatDateTime(device.last_inform))}</span>`)}`;

  const connectionBody = `
    ${infoRow(t('PPPoE Username'), esc(device.pppoe_username || '-'))}
    ${infoRow(t('PPPoE IP'), `<span class="mono">${esc(device.pppoe_ip || '-')}</span>`)}
    ${infoRow(t('TR-069 IP'), `<span class="mono">${esc(device.ip_address || '-')}</span>`)}
    ${infoRow(t('PON Mode'), `<strong>${esc(formatPonMode(device.pon_mode, device.data_model))}</strong>`)}
    ${infoRow(t('VLAN Aktif'), vlanValue)}
    ${infoRow(t('Periodic Inform Interval'), `${editCell(informPath, pmap[informPath] || '60')} <span class="detail-inline-note">${t('detik')}</span>`)}
    ${infoRow(t('Port Forwarding Aktif'), esc(mappingSummary))}
    ${infoRow(t('Web GUI ONT'), webIp
      ? `<a class="detail-link" href="http://${esc(webIp)}" target="_blank" rel="noopener">${icon('ext', 'icon-sm')} ${esc(webIp)}</a>`
      : '-')}
    ${infoRow(t('Connection Request URL'), `<span class="mono detail-break">${esc(maskConnectionRequestUrl(device.connection_request_url))}</span>`)}`;

  const opticalBody = `
    ${infoRow(t('PON Status'), ponStatus
      ? `<span class="tag ${ponIsUp ? 'tag-on' : 'tag-warn'}">${esc(ponStatus)}</span>`
      : '-')}
    ${infoRow(t('RX Power'), rxValue, qualityTone)}
    ${infoRow(t('TX Power'), `<span class="mono">${esc(formatDbm(optical.tx, true))}</span>`)}
    ${infoRow(t('Temperature'), `<span class="mono">${esc(formatMetric(optical.temperature, '°C', 1))}</span>`)}
    ${infoRow(t('Bias Current'), `<span class="mono">${esc(formatMetric(optical.biasCurrent, 'mA', 2))}</span>`)}
    ${infoRow(t('Supply Voltage'), `<span class="mono">${esc(formatMetric(optical.supplyVoltage, 'V', 3))}</span>`)}
    ${infoRow(t('Histori RX'), rxHistoryHtml(rxHistory))}
    ${infoRow(t('FEC / HEC / Drop'), `<span class="mono">${esc(optical.fecError ?? '-')} / ${esc(optical.hecError ?? '-')} / ${esc(optical.dropPackets ?? '-')}</span>`)}`;

  const wifiBody = `
    ${infoRow(t('Semua SSID'), `<div class="detail-tag-row">${allSsidTags}</div>`)}
    ${infoRow(t('Client WiFi Terhubung'), `<strong>${t('{count} client', { count: esc(wifi.activeClientCount) })}</strong>`)}
    ${infoRow(t('Client per SSID'), ssidClientListHtml(wifi, esc))}
    ${infoRow(t('Distribusi Band'), bandSummary)}
    ${infoRow(t('Total SSID'), t('{count} SSID ({active} aktif)', { count: esc(allWlans.length), active: esc(wifi.activeWlans.length) }))}`;

  const tags = device.tags || [];
  const tagItems = tags.length > 0
    ? tags.map((tag) => `
        <span class="detail-tag">
          ${esc(tag)}
          <a
            href="#"
            class="tag-remove"
            aria-label="${t('Hapus tag {tag}', { tag: esc(tag) })}"
            data-action="remove-tag"
            data-id="${esc(device.id)}"
            data-tag="${esc(tag)}">×</a>
        </span>`).join('')
    : `<span class="detail-empty-inline">${t('Belum ada tag')}</span>`;

  return `
    <div class="detail-sections">
      ${renderSection('deviceInfo', t('Device Information'), 'router', deviceInfoBody)}
      ${renderSection('connection', t('Connection Info'), 'globe', connectionBody)}
      ${renderSection('optical', t('Optical Info'), 'signal', opticalBody)}
      ${renderSection('wifi', t('WiFi Info'), 'wifi', wifiBody)}
    </div>

    <section class="detail-section"><div class="detail-section-body">
      <span class="section-label">SmartOLT & ODP</span>
      ${olt ? `
        ${infoRow('OLT', esc(olt.olt_name || '-'))}
        ${infoRow('Status OLT', esc(olt.status || '-'))}
        ${infoRow('PON OLT', esc(olt.pon_port ? 'PON ' + olt.pon_port : '-'))}
        ${infoRow('RX / TX OLT', `<span class="mono">${olt.rx_power == null ? 'N/A' : Number(olt.rx_power).toFixed(2) + ' dBm'} / ${olt.tx_power == null ? 'N/A' : Number(olt.tx_power).toFixed(2) + ' dBm'}</span>`)}
        ${infoRow('Jarak dari OLT', `<span class="mono">${olt.distance_m == null ? '-' : esc(olt.distance_m) + ' m'}</span>`)}
        ${infoRow('Nama / MAC OLT', esc((olt.name || '-') + ' · ' + (olt.mac || '-')))}
      ` : '<p class="muted">Belum cocok dengan cache SmartOLT. Polling OLT dulu atau periksa MAC/serial modem.</p>'}
      ${infoRow('Jarak dari ODP', `<span class="mono">${odp.odp_distance_m == null ? 'belum diisi' : esc(odp.odp_distance_m) + ' m'}</span>`)}
      <div class="form-grid">
        <div class="field"><label for="odpName">Nama ODP</label><input id="odpName" maxlength="120" value="${esc(odp.odp_name || '')}" placeholder="ODP-…"></div>
        <div class="field"><label for="odpDistance">Jarak modem ke ODP (meter)</label><input id="odpDistance" type="number" min="0" max="100000" value="${odp.odp_distance_m == null ? '' : esc(odp.odp_distance_m)}"></div>
      </div>
      <div class="row-wrap"><button type="button" class="btn btn-sm" data-action="save-device-odp" data-id="${esc(device.id)}">Simpan ODP</button></div>
      <span class="section-label">Riwayat offline / uptime</span>
      ${statusHistory.length ? statusHistory.slice(0, 10).map((h) => infoRow(
        h.status === 'online' ? 'Online' : 'Offline',
        `<span class="mono">${esc(formatDateTime(h.started_at))} s/d ${h.ended_at ? esc(formatDateTime(h.ended_at)) : 'sekarang'} · uptime ${esc(formatUptime(h.uptime_seconds))}</span>`)).join('')
        : '<p class="muted">Riwayat mulai tercatat sesudah versi ini berjalan.</p>'}
    </div></section>
    <section class="detail-section"><div class="detail-section-body">
      <label class="section-label" for="deviceNote">${t('Catatan teknisi')}</label>
      <textarea id="deviceNote" rows="3" maxlength="2000" placeholder="${t('Catatan lapangan, ODP, port, keluhan…')}">${esc(note)}</textarea>
      <div class="row-wrap"><button type="button" class="btn btn-sm" data-action="save-device-note" data-id="${esc(device.id)}">${t('Simpan catatan')}</button></div>
    </div></section>
    <div class="detail-summary-tags">
      <div class="detail-summary-tags-head">
        <span class="detail-summary-tags-label">${icon('tag', 'icon-sm')} ${t('Tags')}</span>
        <span class="detail-summary-tags-hint">${t('{count} tag', { count: tags.length })}</span>
      </div>
      <div class="detail-tag-row">
        ${tagItems}
        <input
          id="newTagInp"
          class="detail-tag-input"
          placeholder="${t('Tambah tag...')}"
          data-keydown="add-tag"
          data-id="${esc(device.id)}">
        <button
          type="button"
          class="detail-tag-add"
          title="${t('Tambah tag')}"
          aria-label="${t('Tambah tag')}"
          data-action="add-tag"
          data-id="${esc(device.id)}">
          ${icon('plus', 'icon-sm')}
        </button>
      </div>
    </div>`;
}


function formatPonMode(raw, fallback) {
  const value = String(raw || '').trim();
  const map = { '0': 'Tidak diketahui', '1': 'EPON', '2': 'GPON', '3': 'XG-PON', '4': 'XPON' };
  if (map[value]) return map[value];
  return value || fallback || '-';
}

function maskConnectionRequestUrl(raw) {
  const value = String(raw || '').trim();
  if (!value) return '-';
  try {
    const url = new URL(value);
    const path = url.pathname && url.pathname !== '/' ? '/…' : '';
    return `${url.protocol}//${url.host}${path}`;
  } catch (_) {
    return value.split('?')[0].replace(/\/(?:[A-Za-z0-9_-]{16,})(?=\/|$)/g, '/…');
  }
}


function rxHistoryHtml(items) {
  const values = (items || []).map((x) => Number(x.rx_power)).filter(Number.isFinite);
  if (values.length === 0) return '<span class="muted">Belum ada data histori RX</span>';
  if (values.length === 1) return `<span class="rx-history"><svg viewBox="0 0 100 32" aria-label="Grafik histori RX" style="width:220px;height:40px;vertical-align:middle"><circle cx="50" cy="16" r="3" fill="currentColor"/></svg> <span class="mono">1 titik · ${values[0].toFixed(1)} dBm</span></span>`;
  const min = Math.min(...values), max = Math.max(...values), span = Math.max(1, max - min);
  const points = values.map((v, i) => `${(i / (values.length - 1) * 100).toFixed(1)},${(28 - ((v - min) / span * 24)).toFixed(1)}`).join(' ');
  return `<span class="rx-history"><svg viewBox="0 0 100 32" preserveAspectRatio="none" aria-label="Grafik histori RX" style="width:220px;height:40px;vertical-align:middle"><polyline points="${points}" fill="none" stroke="currentColor" stroke-width="2"/></svg> <span class="mono">${values.length} titik · ${min.toFixed(1)} s/d ${max.toFixed(1)} dBm</span></span>`;
}
