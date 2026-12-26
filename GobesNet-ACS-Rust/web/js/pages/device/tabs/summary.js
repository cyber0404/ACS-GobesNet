import { dbmText, deviceOnlineInfo, esc, formatUptime, liveAgeHtml, primarySsidInfo, rxCompareHtml, temperatureText, vendorProfileLabel } from '../../../core/utils.js?v=0.3.34';
import { icon } from '../../../core/icons.js?v=0.3.34';
import { state } from '../../../core/state.js?v=0.3.34';
import { formatDateTime, formatNumber, t } from '../../../core/i18n.js?v=0.3.34';
import {
  bandBreakdownHtml,
  formatDbm,
  isPortMappingEnabled,
  shortBand,
  ssidClientListHtml,
} from '../derive.js?v=0.3.34';

function formatMetric(value, unit, digits = 2) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return t('belum terbaca');
  return `${formatNumber(value, digits)} ${unit}`;
}

function infoRow(label, valueHtml, valueClass = '') {
  return `
    <div class="detail-info-row">
      <span class="detail-info-label">${esc(label)}</span>
      <span class="detail-info-value ${valueClass}">${valueHtml || '-'}</span>
    </div>`;
}

function renderSection(section, title, iconName, body) {
  const expanded = state.detailSections[section] === true;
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
  rxCompare = null,
  odp = {},
  statusHistory = [],
  customerName = null,
  ponUptimeSeconds = null,
  pppoeUptimeSeconds = null,
}) {
  const informPath = device.data_model === 'TR-181'
    ? 'Device.ManagementServer.PeriodicInformInterval'
    : 'InternetGatewayDevice.ManagementServer.PeriodicInformInterval';

  // RX dua sumber berdampingan: bacaan modem + bacaan OLT, selisih,
  // jam data, dan label terkonfirmasi/belum dari backend.
  const rxValue = rxCompareHtml(rxCompare, {
    fallbackModemRx: optical.rx,
    fallbackOltRx: olt?.rx_power ?? null,
    full: true,
  });

  const ponStatus = optical.ponStatus || '';
  const ponIsUp = ponStatus.toLowerCase() === 'up' || ponStatus.toLowerCase() === 'connected';
  const activeMappings = portMappings.filter(isPortMappingEnabled);
  const mappingNames = activeMappings
    .map((mapping) => mapping.leaves['X_ZTE-COM_Name'] || mapping.leaves.PortMappingDescription)
    .filter(Boolean);
  const mappingSummary = activeMappings.length > 0
    ? `${t('{count} aktif', { count: activeMappings.length })}${mappingNames.length ? ` · ${mappingNames.join(', ')}` : ''}`
    : '-';

  const wlanByIdx = new Map();
  for (const wlan of wifi.wlans) {
    const prev = wlanByIdx.get(wlan.idx);
    if (!prev || (prev.synthetic && !wlan.synthetic) || (!prev.ssid && wlan.ssid)) wlanByIdx.set(wlan.idx, wlan);
  }
  const allWlans = [...wlanByIdx.values()].sort((a, b) => a.idx - b.idx);
  // Dedup tampilan SSID bernama sama persis (2,4+5 GHz satu nama):
  // satu tag per nama, slot/bandnya digabung, bukan "+1 SSID lain".
  const ssidGroups = new Map();
  for (const wlan of allWlans) {
    const key = wlan.ssid ? `name:${wlan.ssid}` : `empty:${wlan.idx}`;
    if (!ssidGroups.has(key)) ssidGroups.set(key, []);
    ssidGroups.get(key).push(wlan);
  }
  const uniqueSsidNames = [...ssidGroups.values()]
    .map((group) => group[0].ssid).filter(Boolean);
  const activeSsidNames = [...new Set(allWlans
    .filter((wlan) => wlan.ssid && wlan.enabled && !wlan.synthetic)
    .map((wlan) => wlan.ssid))];
  const allSsidTags = [...ssidGroups.values()].map((group) => {
    const first = group[0];
    const bits = [
      group.map((wlan) => `WLAN ${wlan.idx}`).join('+'),
      first.ssid ? esc(first.ssid) : t('(SSID kosong)'),
      [...new Set(group.map((wlan) => shortBand(wlan.band)).filter(Boolean))].map(esc).join(' + '),
      group.some((wlan) => wlan.enabled && !wlan.synthetic) ? t('Aktif')
        : group.every((wlan) => wlan.synthetic) ? t('Belum terbaca') : t('Nonaktif'),
    ].filter(Boolean).join(' · ');
    return `<span class="detail-tag">${bits}</span>`;
  }).join('');

  const bandSummary = bandBreakdownHtml(wifi.clientsByBand);
  const vlanValue = primaryVlan.value
    ? `${editCell(primaryVlan.path, primaryVlan.value)} <span class="detail-inline-note">${t('WAN utama')}</span>`
    : '-';

  const deviceInfoBody = `
    ${infoRow(t('ID perangkat'), `<span class="mono detail-break">${esc(device.id)}</span>`)}
    ${infoRow(t('Nomor seri'), `<span class="mono">${esc(device.serial_number || '-')}</span>`)}
    ${infoRow(t('Kelas produk'), esc(device.product_class || '-'))}
    ${infoRow(t('Nama model'), `<strong>${esc(device.model_name || '-')}</strong>`)}
    ${infoRow(t('Kode merek (OUI)'), `<span class="mono">${esc(device.oui || '-')}</span>`)}
    ${infoRow(t('Pabrikan'), esc(device.manufacturer || '-'))}
    ${infoRow(t('Versi perangkat keras'), `<span class="mono">${esc(device.hardware_version || '-')}</span>`)}
    ${infoRow(t('Versi perangkat lunak'), `<span class="mono">${esc(device.software_version || '-')}</span>`)}
    ${infoRow(t('WAN MAC'), `<span class="mono">${esc(device.wan_mac || '-')}</span>`)}
    ${infoRow(t('Alamat IP modem ke ACS'), `<span class="mono">${esc(device.ip_address || '-')}</span>`)}
    ${infoRow(t('Lama menyala modem (uptime)'), esc(formatUptime(device.uptime_seconds)))}
    ${device.uptime_seconds > 0 && device.last_inform ? infoRow(t('Modem menyala sejak'), `<span class="mono">± ${esc(formatDateTime(new Date(new Date(device.last_inform).getTime() - device.uptime_seconds * 1000).toISOString()))}</span>`) : ''}
    ${infoRow(t('Inform terakhir ke ACS'), `<span class="mono">${esc(formatDateTime(device.last_inform))}</span>`)}
    <p class="muted">${t('Lama menyala dihitung modem sejak terakhir reboot. Inform terakhir adalah kapan modem terakhir melapor ke ACS; keduanya bisa berbeda.')}</p>`;

  const connectionBody = `
    ${infoRow(t('Akun internet (PPPoE)'), esc(device.pppoe_username || '-'))}
    ${infoRow(t('IP akun internet (PPPoE)'), `<span class="mono">${esc(device.pppoe_ip || '-')}</span>`)}
    ${infoRow(t('Alamat IP modem ke ACS'), `<span class="mono">${esc(device.ip_address || '-')}</span>`)}
    ${infoRow(t('Mode PON'), `<strong>${esc(formatPonMode(device.pon_mode, device.data_model))}</strong>`)}
    ${infoRow(t('VLAN Aktif'), vlanValue)}
    ${infoRow(t('Jeda laporan berkala modem'), pmap[informPath]
      ? `${editCell(informPath, pmap[informPath])} <span class="detail-inline-note">${t('detik')}</span>`
      : `<span class="muted">${t('belum terbaca dari modem')}</span>`)}
    ${infoRow(t('Penerusan port aktif'), esc(mappingSummary))}
    ${infoRow(t('Web GUI ONT'), webIp
      ? `<a class="detail-link" href="http://${esc(webIp)}" target="_blank" rel="noopener">${icon('ext', 'icon-sm')} ${esc(webIp)}</a>`
      : '-')}
    ${infoRow(t('Alamat panggilan modem'), `<span class="mono detail-break">${esc(maskConnectionRequestUrl(device.connection_request_url))}</span>`)}`;

  const opticalBody = `
    ${infoRow(t('Status PON'), ponStatus
      ? `<span class="tag ${ponIsUp ? 'tag-on' : 'tag-warn'}">${esc(ponStatus)}</span>`
      : '-')}
    ${infoRow(t('Daya RX (Modem | OLT)'), rxValue, 'rx-compare-cell')}
    ${infoRow(t('Daya TX'), `<span class="mono">${esc(formatDbm(optical.tx, true))}</span>`)}
    ${infoRow(t('Suhu'), `<span class="mono">${esc(temperatureText(optical.temperature))}</span>`)}
    ${infoRow(t('Arus bias'), `<span class="mono">${esc(formatMetric(optical.biasCurrent, 'mA', 2))}</span>`)}
    ${infoRow(t('Tegangan suplai'), `<span class="mono">${esc(formatMetric(optical.supplyVoltage, 'V', 3))}</span>`)}
    ${infoRow(t('Histori RX (laporan modem)'), rxHistoryHtml(rxHistory))}
    ${infoRow(t('Galat sinyal (FEC / HEC / hilang)'), `<span class="mono">${esc(optical.fecError ?? '-')} / ${esc(optical.hecError ?? '-')} / ${esc(optical.dropPackets ?? '-')}</span>`)}`;

  const wifiBody = `
    ${infoRow(t('Semua SSID'), allWlans.length ? `<div class="detail-tag-row">${allSsidTags}</div>` : `<span class="muted">${t('Belum terbaca')}</span>`)}
    ${infoRow(t('Klien WiFi terhubung'), `<strong>${t('{count} klien', { count: esc(wifi.activeClientCount) })}</strong>`)}
    ${infoRow(t('Klien per SSID'), ssidClientListHtml(wifi, esc))}
    ${infoRow(t('Distribusi band'), bandSummary)}
    ${infoRow(t('Total SSID'), t('{count} nama SSID ({active} aktif)', { count: esc(uniqueSsidNames.length), active: esc(activeSsidNames.length) }))}`;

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

  // ---- Tab INFO satu layar: semua yang paling sering dicari di
  // atas, form ODP/catatan di tempat yang sama. Rincian lama tetap
  // di bawah, tidak ada tab dobel. Field yang backend belum kirim
  // ditulis belum terbaca, bukan dikarang.
  const onlineInfo = deviceOnlineInfo(device);
  const canEditInfo = state.role === 'admin' || state.role === 'teknisi';
  const ssidInfo = primarySsidInfo(device);
  const readableWlans = allWlans.filter((wlan) => wlan.ssid);
  const primaryWlan = readableWlans.find((wlan) => wlan.enabled) || readableWlans[0] || null;
  const primarySsid = primaryWlan?.ssid || ssidInfo.primary || '';
  const otherSsidCount = Math.max(0, uniqueSsidNames.length - (primarySsid ? 1 : 0));
  const ssid5Names = [...new Set(readableWlans
    .filter((wlan) => wlan.enabled && /5\s*GHz|5G/i.test(String(wlan.band || '')))
    .map((wlan) => wlan.ssid))];
  // Nama sama di 2,4 + 5 GHz (mis. Adelle_Home): tampil SEKALI
  // dengan label band gabungan, bukan SSID utama + SSID 5GHz dobel.
  const primaryBands = [...new Set(readableWlans
    .filter((wlan) => wlan.ssid === primarySsid)
    .map((wlan) => shortBand(wlan.band)).filter((b) => b && b !== '-'))]
    .map((b) => (b === '5G' ? '5 GHz' : '2,4 GHz'));
  const primaryBandLabel = primaryBands.length > 1
    ? t('band gabungan {bands}', { bands: primaryBands.join(' + ') })
    : primaryBands[0] || '';
  const other5Names = ssid5Names.filter((name) => name !== primarySsid);
  const leafUptime = (pattern) => {
    for (const [path, value] of Object.entries(pmap || {})) {
      if (pattern.test(path)) {
        const n = Number(value);
        if (Number.isFinite(n) && n > 0) return n;
      }
    }
    return null;
  };
  const ponUptime = ponUptimeSeconds ?? leafUptime(/(PON|GPON|EPON|Optical)[^.]*(Uptime|UpTime|ConnectionTime)$/i);
  const pppoeUptime = pppoeUptimeSeconds ?? leafUptime(/(PPP|PPPoE)[^.]*(Uptime|UpTime|ConnectionTime)$/i);
  const infoItem = (label, value, note = '') => `
    <div class="info-item"><span>${esc(label)}</span><strong>${value}</strong>${note ? `<small>${esc(note)}</small>` : ''}</div>`;
  const infoPanel = `
    <section class="detail-section info-panel"><div class="detail-section-body">
      <span class="section-label">${t('INFO modem')}</span>
      <div class="info-grid">
        ${infoItem(t('Keadaan'), `<span class="tag ${onlineInfo.tagClass}">${esc(onlineInfo.label)}</span>${device.last_inform ? ` <small>${liveAgeHtml(device.last_inform, 'age')}</small>` : ''}`,
          [onlineInfo.note,
            device.last_inform ? t('Inform terakhir {time}', { time: formatDateTime(device.last_inform) }) : t('Inform terakhir belum terbaca'),
          ].filter(Boolean).join(' · '))}
        ${infoItem(t('Nomor seri / model'), esc(device.serial_number || t('belum terbaca')),
          [device.model_name, device.manufacturer].filter(Boolean).join(' · ') || t('Model belum terbaca'))}
        ${infoItem(t('Profil modem'), esc(vendorProfileLabel(device.vendor_profile)))}
        ${customerName ? infoItem(t('Pelanggan'), esc(customerName)) : ''}
        ${infoItem(t('Akun internet (PPPoE)'), esc(device.pppoe_username || t('belum terbaca')),
          customerName ? '' : t('Nama pelanggan belum disediakan server; identitas yang ada akun PPPoE ini.'))}
        ${infoItem(t('IP WAN / PPPoE'), esc(device.pppoe_ip || t('belum terbaca')),
          device.ip_address && device.ip_address !== device.pppoe_ip
            ? t('IP modem ke ACS {ip}', { ip: device.ip_address }) : '')}
        ${infoItem(t('RX Modem | RX OLT | Selisih | Jam data'), rxValue)}
        ${infoItem(t('Lama menyala modem'), esc(device.uptime_seconds > 0 ? formatUptime(device.uptime_seconds) : t('belum terbaca')))}
        ${infoItem(t('Lama koneksi PON'), esc(ponUptime > 0 ? formatUptime(ponUptime) : t('belum terbaca')))}
        ${infoItem(t('Lama koneksi PPPoE'), esc(pppoeUptime > 0 ? formatUptime(pppoeUptime) : t('belum terbaca')))}
        ${infoItem(t('Suhu modul optik'), esc(temperatureText(optical.temperature)))}
        ${infoItem(t('Voltase modul optik'), esc(formatMetric(optical.supplyVoltage, 'V', 3)))}
        ${infoItem(t('SSID utama'), primarySsid
          ? `${esc(primarySsid)}${primaryBandLabel ? ` <span class="tag">${esc(primaryBandLabel)}</span>` : ''}${otherSsidCount ? ` <span class="tag">+${otherSsidCount} ${t('SSID lain')}</span>` : ''}`
          : esc(t('belum terbaca')),
          uniqueSsidNames.length > 1 ? uniqueSsidNames.join(' · ') : '')}
        ${other5Names.length ? infoItem(t('SSID 5GHz aktif (nama lain)'), esc(other5Names.join(' · '))) : ''}
        ${infoItem(t('Total klien WiFi'), esc(t('{count} klien', { count: wifi.activeClientCount })),
          t('2,4 GHz {a} · 5 GHz {b}', {
            a: wifi.clientsByBand?.['2.4GHz'] ?? 0,
            b: wifi.clientsByBand?.['5GHz'] ?? 0,
          }))}
        ${infoItem(t('ODP'), odp.odp_name ? esc(odp.odp_name) : esc(t('ODP belum diisi')),
          odp.odp_distance_m == null ? t('Jarak ke ODP belum diisi') : t('Jarak {n} meter', { n: odp.odp_distance_m }))}
      </div>
      <div class="info-form-grid">
        <div class="field"><label for="infoOdpName">${t('Nama ODP')}</label>
          <input id="infoOdpName" maxlength="120" value="${esc(odp.odp_name || '')}" placeholder="ODP-…" ${canEditInfo ? '' : 'disabled'}></div>
        <div class="field"><label for="infoOdpDistance">${t('Jarak modem ke ODP (meter)')}</label>
          <input id="infoOdpDistance" type="number" min="0" max="100000" value="${odp.odp_distance_m == null ? '' : esc(odp.odp_distance_m)}" ${canEditInfo ? '' : 'disabled'}></div>
        <div class="field"><label for="infoDeviceNote">${t('Catatan teknisi')}</label>
          <textarea id="infoDeviceNote" rows="2" maxlength="2000" placeholder="${t('Catatan lapangan, ODP, port, keluhan…')}" ${canEditInfo ? '' : 'disabled'}>${esc(note)}</textarea></div>
      </div>
      ${canEditInfo
        ? `<div class="row-wrap"><button type="button" class="btn btn-sm" data-action="save-device-info" data-id="${esc(device.id)}">${t('Simpan ODP & catatan')}</button></div>`
        : `<p class="muted">${t('Peran Anda hanya bisa melihat; ODP dan catatan diubah admin/teknisi.')}</p>`}
    </div></section>`;

  return `
    ${infoPanel}
    <div class="detail-sections">
      ${renderSection('deviceInfo', t('Informasi perangkat'), 'router', deviceInfoBody)}
      ${renderSection('connection', t('Info koneksi'), 'globe', connectionBody)}
      ${renderSection('optical', t('Info optik'), 'signal', opticalBody)}
      ${renderSection('wifi', t('Info WiFi'), 'wifi', wifiBody)}
    </div>

    <section class="detail-section"><div class="detail-section-body">
      <span class="section-label">SmartOLT & ODP</span>
      ${olt ? `
        ${infoRow('OLT', esc(olt.olt_name || '-'))}
        ${infoRow(t('Status OLT'), esc(olt.status || '-'))}
        ${infoRow(t('PON OLT'), esc(olt.pon_port ? 'PON ' + olt.pon_port : '-'))}
        ${infoRow('RX / TX OLT', `<span class="mono">${dbmText(olt.rx_power)} / ${dbmText(olt.tx_power)}</span>`)}
        ${infoRow(t('Jarak dari OLT'), `<span class="mono">${olt.distance_m == null ? '-' : esc(olt.distance_m) + ' m'}</span>`)}
        ${infoRow(t('Nama / MAC OLT'), esc((olt.name || '-') + ' · ' + (olt.mac || '-')))}
        ${olt.name_mismatch || olt.name_warning ? `<p class="text-danger"><strong>${esc(t('Peringatan nama beda'))}:</strong> ${esc(olt.name_warning || t('Nama OLT {onu} tidak sama dengan PPPoE {pppoe}. Cocoknya bukan dari nama yang sama; periksa MAC/serial/mapping manual sebelum menganggap ini pelanggan yang sama.', { onu: olt.name || '-', pppoe: device.pppoe_username || '-' }))}</p>` : ''}
      ` : `<p class="muted">${t('Belum cocok dengan cache SmartOLT. Polling OLT dulu atau periksa MAC/serial modem.')}</p>`}
      <span class="section-label">${t('Riwayat online/offline di ACS')}</span>
      <p class="muted">${t('Online sejak = awal periode modem melapor ke ACS (WIB). Sesudah reboot, awal periode diperkirakan dari inform terakhir dikurangi lama menyala modem, jadi bisa selisih beberapa menit dari jam boot sebenarnya. Lama menyala = uptime modem sejak reboot terakhir.')}</p>
      ${statusHistory.length ? statusHistory.slice(0, 10).map((h) => infoRow(
        h.status === 'online' ? t('Online di ACS sejak') : t('Offline di ACS sejak'),
        `<span class="mono">${esc(formatDateTime(h.started_at))} s/d ${h.ended_at ? esc(formatDateTime(h.ended_at)) : t('sekarang')} · ${t('durasi periode')} ${esc(formatUptime(h.duration_seconds > 0 ? h.duration_seconds : Math.max(0, Math.floor(((h.ended_at ? new Date(h.ended_at) : new Date()) - new Date(h.started_at)) / 1000))))}</span>`)).join('')
        : `<p class="muted">${t('Riwayat mulai tercatat sesudah versi ini berjalan.')}</p>`}
    </div></section>
    <div class="detail-summary-tags">
      <div class="detail-summary-tags-head">
        <span class="detail-summary-tags-label">${icon('tag', 'icon-sm')} ${t('Tag')}</span>
        <span class="detail-summary-tags-hint">${t('{count} tag', { count: tags.length })}</span>
      </div>
      <div class="detail-tag-row">
        ${tagItems}
        <input
          id="newTagInp"
          class="detail-tag-input"
          placeholder="${t('Tambah tag…')}"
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
  if (values.length === 0) return `<span class="muted">${t('Belum ada data histori RX (laporan modem)')}</span>`;
  if (values.length === 1) return `<span class="rx-history"><svg viewBox="0 0 100 32" role="img" aria-label="${esc(t('Grafik histori RX'))}" style="width:220px;height:40px;vertical-align:middle"><circle cx="50" cy="16" r="3" fill="currentColor"/></svg> <span class="mono">${esc(t('1 titik · {value} dBm', { value: formatNumber(values[0], 1) }))}</span></span>`;
  // Domain minimal 2 dB memuat ambang lemah -26: rentang sempit
  // tidak datar di dasar dan skala tidak "-26,2 s/d -26,2".
  let lo = Math.min(...values, -26), hi = Math.max(...values, -26);
  if (hi - lo < 2) { const mid = (hi + lo) / 2; lo = mid - 1; hi = mid + 1; }
  const span = hi - lo;
  const y = (v) => (28 - ((v - lo) / span * 24)).toFixed(1);
  const points = values.map((v, i) => `${(i / (values.length - 1) * 100).toFixed(1)},${y(v)}`).join(' ');
  const scaleText = t('{count} titik · skala {min} s/d {max} dBm · terakhir {last} dBm', {
    count: values.length, min: formatNumber(lo, 2), max: formatNumber(hi, 2),
    last: formatNumber(values[values.length - 1], 2),
  }) + ` · ${t('garis putus-putus = ambang lemah -26 dBm')}`;
  return `<span class="rx-history"><svg viewBox="0 0 100 32" preserveAspectRatio="none" role="img" aria-label="${esc(t('Grafik histori RX'))}: ${esc(scaleText)}" style="width:220px;height:40px;vertical-align:middle"><line x1="0" x2="100" y1="${y(-26)}" y2="${y(-26)}" stroke="currentColor" stroke-width="0.7" stroke-dasharray="3 2" opacity="0.55"/><polyline points="${points}" fill="none" stroke="currentColor" stroke-width="2"/></svg> <span class="mono">${esc(scaleText)}</span></span>`;
}
