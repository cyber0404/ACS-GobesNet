import { esc } from '../../../core/utils.js?v=0.3.35';
import { icon } from '../../../core/icons.js?v=0.3.35';
import { t } from '../../../core/i18n.js?v=0.3.35';
import {
  bandBreakdownHtml,
  formatClientRate,
  getWifiSummary,
  shortBand,
  ssidClientListHtml,
} from '../derive.js?v=0.3.35';
import { registerSecret } from '../context.js?v=0.3.35';

const PASS_LEAVES = [
  'PreSharedKey.1.KeyPassphrase',
  'KeyPassphrase',
  'PreSharedKey.1.PreSharedKey',
  'X_HW_WPAKey',
  'WPAPassphrase',
  'WPAKey',
];

function pickPassLeaf(leaves) {
  // Leaf password beda vendor: ambil yang ada isinya dulu, bukan leaf
  // pertama yang kosong (itu yang membuat password tampil '-').
  return PASS_LEAVES.find((leaf) => leaves[leaf])
    || PASS_LEAVES.find((leaf) => leaves[leaf] !== undefined)
    || PASS_LEAVES[0];
}

function normalizeSec(raw) {
  const v = String(raw || '').trim();
  if (['None', 'Basic', 'WPAand11i', '11i'].includes(v)) return v;
  if (/wpa/i.test(v) && /11i|wpa2/i.test(v)) return 'WPAand11i';
  if (/11i|wpa2/i.test(v)) return '11i';
  if (/wpa/i.test(v)) return 'WPAand11i';
  return '';
}

function securityLabel(sec) {
  return {
    WPAand11i: t('WPA/WPA2'),
    '11i': t('WPA2'),
    None: t('Terbuka tanpa kata sandi'),
    Basic: t('Terbuka mode lama'),
  }[sec] || t('belum terbaca');
}

function isSecuredSec(sec) {
  return Boolean(sec && sec !== 'None' && sec !== 'Basic');
}

export function renderWlanTab({ device, params, editCell, secretRevealHtml, wifi: contextWifi, profile }) {
  const wifi = contextWifi || getWifiSummary(params, profile, device);
  const wlans = wifi.wlans;
  const associated = wifi.connectedClients || wifi.associated.filter((item) => item.isConnected);
  const unauthenticatedCount = (wifi.associated || []).filter((item) => !item.isConnected).length;
  const bandSummary = bandBreakdownHtml(wifi.clientsByBand);

  const wlanRows = wlans.map((wlan) => {
    const passLeaf = pickPassLeaf(wlan.leaves);
    const passValue = wlan.leaves[passLeaf] || '';
    const sec = normalizeSec(wlan.leaves.BeaconType);
    const secured = isSecuredSec(sec);
    // SSID berpassword tapi leaf password belum terbaca: tampil ••••••
    // (password ada), bukan '-' yang terbaca seperti tidak berpassword.
    const passDisplay = passValue || (secured ? '••••••' : '');

    return `
      <tr>
        <td>
          <strong>WLAN ${wlan.idx}</strong>
          <small class="muted"> ${esc(shortBand(wlan.band))}</small>
          ${wlan.synthetic ? `<span class="tag tag-warn">${(wifi.clientsByWlan?.[wlan.idx] || []).length || (wifi.unauthenticatedClients || []).some((c) => c.wlan === wlan.idx) ? t('Nama SSID belum terbaca, kliennya terbaca') : t('Belum terbaca')}</span>` : `<span class="tag ${wlan.enabled ? 'tag-on' : 'tag-warn'}">${wlan.enabled ? t('Aktif') : t('Nonaktif')}</span>`}
          ${wlan.synthetic ? '' : `<div><button type="button" class="btn btn-ghost btn-sm" data-action="edit-wlan" data-slot="${wlan.idx}" data-ssid="${esc(wlan.ssid || '')}" data-enabled="${wlan.enabled ? '1' : '0'}" data-sec="${esc(sec)}" data-has-pass="${passValue || secured ? '1' : '0'}">${icon('edit', 'icon-sm')} ${t('Edit')}</button></div>`}
        </td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.Enable', wlan.leaves.Enable)}</td>
        <td><span class="ssid-truncate" title="${esc(wlan.ssid || '-')}">${esc(wlan.ssid || '-')}</span></td>
        <td>${wlan.synthetic ? '-' : secretRevealHtml(wlan.base + '.' + passLeaf, passDisplay)}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.BeaconType', wlan.leaves.BeaconType)}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.Channel', wlan.leaves.Channel)}</td>
        <td>${wlan.synthetic ? '-' : editCell(wlan.base + '.TransmitPower', wlan.leaves.TransmitPower)}</td>
        <td class="mono" title="${t('Total asosiasi dilaporkan modem')}: ${esc(wlan.leaves.TotalAssociations || wlan.leaves.AssociatedDeviceNumberOfEntries || '-')}">${esc(wifi.clientCountByWlan?.[wlan.idx] ?? (wifi.clientsByWlan?.[wlan.idx] || []).length)}</td>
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
        <td><strong class="ssid-truncate" title="${esc(displayName)}">${esc(displayName)}</strong></td>
        <td>
          <strong>${item.wlan != null ? `WLAN ${esc(item.wlan)}` : t('Host WiFi')}</strong>
          <small class="muted ssid-truncate" title="${esc(item.ssid || '-')}">${esc(item.ssid || '-')} · ${esc(shortBand(item.radio))}</small>
        </td>
        <td class="mono">${esc(item.mac)}</td>
        <td class="mono">${esc(item.ip || '-')}</td>
        <td class="mono">${esc(rssi)}</td>
        <td class="mono">${esc(snr)}</td>
        <td class="mono">${esc(item.mode || '-')}</td>
        <td class="mono">${esc(formatClientRate(item.rate))}</td>
        <td>${item.isConnected ? `<span class="tag tag-on">${t('Terhubung')}</span>` : `<span class="tag tag-warn">${t('Belum terautentikasi')}</span>`}</td>
      </tr>`;
  }).join('');

  const realWlans = wlans.filter((wlan) => !wlan.synthetic);
  const defaultSlot = (realWlans.find((wlan) => !wlan.enabled) || realWlans[0])?.idx;
  const wlanOptions = realWlans.map((wlan) => `
    <option value="${wlan.idx}" ${wlan.idx === defaultSlot ? 'selected' : ''} data-current-ssid="${esc(wlan.ssid || '')}" data-enabled="${wlan.enabled ? '1' : '0'}">WLAN ${wlan.idx} (${esc(shortBand(wlan.band))}) · ${esc(wlan.ssid || '-')} · ${wlan.enabled ? t('Aktif') : t('Nonaktif')}</option>`).join('');

  // Default quick hotspot mengikuti keamanan + password SSID 1, bukan
  // terbuka (None). Password tidak ditulis ke DOM: disimpan di memori
  // modul context dan dipakai saat submit bila kolom password kosong.
  const ssid1 = realWlans.find((wlan) => wlan.idx === 1) || null;
  const ssid1Pass = ssid1 ? (ssid1.leaves[pickPassLeaf(ssid1.leaves)] || '') : '';
  // •••••• dari backend = tersamar untuk non-admin, bukan password asli:
  // tidak boleh diwariskan/dikirim, user isi manual bila perlu.
  const ssid1PassReal = ssid1Pass && !/^•+$/.test(ssid1Pass) ? ssid1Pass : '';
  const ssid1Sec = normalizeSec(ssid1?.leaves.BeaconType);
  const ssid1Secured = isSecuredSec(ssid1Sec);
  const defaultSec = ssid1Secured ? ssid1Sec : 'WPAand11i';
  const inheritPass = ssid1Secured && Boolean(ssid1PassReal);
  registerSecret('__qw_ssid1_pass', inheritPass ? ssid1PassReal : '');
  // Nama awal hotspot terisi jelas dari SSID 1, bukan kosong:
  // "NamaSSID1-HOTSPOT" (dipotong maks 32 byte), tanpa SSID 1 "HOTSPOT".
  const ssid1Name = String(ssid1?.ssid || '').trim();
  let suggestedHotspot = ssid1Name ? `${ssid1Name}-HOTSPOT` : 'HOTSPOT';
  while (new TextEncoder().encode(suggestedHotspot).length > 32) {
    suggestedHotspot = suggestedHotspot.slice(0, -9) + '-HOTSPOT';
    if (suggestedHotspot.length <= '-HOTSPOT'.length + 1) break;
  }
  const takeReason = !ssid1
    ? t('SSID 1 belum terbaca di modem ini; refresh perangkat dulu')
    : !ssid1Secured
      ? t('SSID 1 terbuka/tanpa password, tidak ada keamanan yang bisa diambil')
      : !ssid1PassReal
        ? t('Kata sandi SSID 1 tidak terbaca dari modem; isi kata sandi manual')
        : '';
  const forwardReason = takeReason
    || (realWlans.length < 2 ? t('Hanya ada satu slot WLAN terbaca, tidak ada slot tujuan untuk meneruskan SSID 1') : '');
  const secOptions = [
    ['WPAand11i', t('WPA/WPA2 (berkata sandi)')],
    ['11i', t('WPA2 (berkata sandi)')],
    ['None', t('Terbuka tanpa kata sandi (hotspot voucher)')],
    ['Basic', t('Terbuka mode lama (modem lama)')],
  ].map(([value, label]) => `<option value="${value}" ${value === defaultSec ? 'selected' : ''}>${label}</option>`).join('');

  return `
    <div class="row-between gap-bottom">
      <div>
        <strong>${t('SSID / WLAN ({count} slot)', { count: wlans.length })}</strong>
        <div class="muted fs-115 wlan-summary">
          <span>${t('{total} SSID ({ssidCount} aktif) · {clientCount} klien', { total: wlans.length, ssidCount: wifi.activeWlans.length, clientCount: wifi.activeClientCount })}</span>
          ${bandSummary}
        </div>
      </div>
      <div class="row-wrap">
        <button type="button" class="btn btn-sm" data-action="toggle-panel" data-target="quickWlanBox">
          ${icon('zap', 'icon-sm')} ${t('Pengaturan cepat hotspot / SSID')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="refresh-device" data-id="${esc(device.id)}">
          ${icon('refresh', 'icon-sm')} ${t('Muat ulang WLAN')}
        </button>
      </div>
    </div>

    <div class="subpanel" id="quickWlanBox" hidden>
      <div class="row-between gap-bottom">
        <h4 id="qw_title">${t('Pengaturan cepat SSID / hotspot')}</h4>
        <button type="button" class="chip" data-action="fill-hotspot-preset" data-suggested-ssid="${esc(suggestedHotspot)}" data-inherit-ssid1="${inheritPass ? '1' : '0'}">${t('Preset hotspot WLAN 2 (ikut SSID 1)')}</button>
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
          <input id="qw_ssid" value="${esc(suggestedHotspot)}" data-suggested-ssid="${esc(suggestedHotspot)}" placeholder="${t('mis. HOTSPOT-ONT')}">
          <small class="muted" id="qw_ssid_hint">${ssid1Name
            ? t('Usulan nama hotspot dari SSID 1 ({ssid}). Boleh diganti.', { ssid: ssid1Name })
            : t('Usulan nama hotspot. Boleh diganti.')}</small>
        </div>
        <div class="field">
          <label for="qw_sec">${t('Keamanan WiFi')}</label>
          <select id="qw_sec" data-default-sec="${defaultSec}">${secOptions}</select>
          <small class="muted" id="qw_sec_hint">${ssid1Secured
            ? t('Default mengikuti keamanan SSID 1 ({sec}).', { sec: securityLabel(ssid1Sec) })
            : t('SSID 1 terbuka/belum terbaca, jadi default WPA/WPA2-PSK agar hotspot tidak terbuka tanpa sengaja.')}</small>
        </div>
        <div class="field">
          <label for="qw_pass">${t('Kata sandi WiFi')}</label>
          <input id="qw_pass" type="password" autocomplete="new-password" class="mono" data-inherit-ssid1="${inheritPass ? '1' : '0'}" data-keep-existing="0" placeholder="${inheritPass ? '••••••' : t('Minimal 8 karakter')}">
          <small class="muted" id="qw_pass_hint">${inheritPass ? t('Kata sandi •••••• sama dengan SSID 1. Kosongkan bila tetap, isi hanya bila ingin kata sandi berbeda.') : ''}</small>
        </div>
      </div>
      <div class="row-wrap gap-bottom">
        <button type="button" class="btn btn-ghost btn-sm" data-action="qw-take-ssid1"
          data-sec="${esc(ssid1Sec)}" ${takeReason ? `disabled title="${esc(takeReason)}"` : `title="${t('Isi keamanan dan kata sandi dari SSID 1')}"`}>
          ${t('Ambil dari SSID 1')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="qw-forward-ssid1"
          data-sec="${esc(ssid1Sec)}" data-ssid="${esc(ssid1?.ssid || '')}" ${forwardReason ? `disabled title="${esc(forwardReason)}"` : `title="${t('Teruskan nama, keamanan, dan kata sandi SSID 1 ke slot terpilih')}"`}>
          ${t('Teruskan SSID 1')}
        </button>
        ${takeReason || forwardReason ? `<span class="muted fs-115">${esc(takeReason || forwardReason)}</span>` : ''}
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
      <table class="fit-table wlan-table">
        <thead>
          <tr>
            <th>${t('Slot')}</th>
            <th>${t('Aktif')}</th>
            <th>${t('Nama SSID')}</th>
            <th>${t('Kata sandi WiFi')}</th>
            <th>${t('Keamanan WiFi')}</th>
            <th>${t('Kanal')}</th>
            <th>${t('Daya TX')}</th>
            <th>${t('Klien')}</th>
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

    <h4 class="mb-10">${t('Klien terhubung per SSID')}</h4>
    <div class="gap-bottom">${ssidClientListHtml(wifi, esc)}</div>
    <h4 class="mb-10">${t('Perangkat WiFi terhubung ({count})', { count: wifi.activeClientCount })}</h4>
    ${wifi.reportedOnlyClientCount ? `<div class="muted fs-115 gap-bottom">${t('Tabel menampilkan {shown} klien yang detailnya terbaca; {hidden} klien lagi hanya dilaporkan sebagai jumlah per SSID oleh modem, detailnya belum terbaca.', { shown: associated.length, hidden: wifi.reportedOnlyClientCount })}</div>` : ''}
    ${unauthenticatedCount ? `<div class="muted fs-115 gap-bottom">${t('{count} entri belum terautentikasi tidak dihitung sebagai klien terhubung (baru mencoba masuk / ditolak modem); daftarnya di bawah tabel klien terhubung.', { count: unauthenticatedCount })}</div>` : ''}
    ${hasHostFallback
      ? `<div class="muted fs-115 gap-bottom">${t('RSSI, SNR, mode, dan rate tidak tersedia dari perangkat ini karena ONT hanya mengirim daftar host WiFi (bukan subtree AssociatedDevice).')}</div>`
      : ''}
    <div class="table-wrap wlan-client-wrap">
      <table class="fit-table assoc-table wlan-client-table">
        <thead>
          <tr>
            <th>${t('Nama klien')}</th>
            <th>${t('SSID / Band')}</th>
            <th>${t('Alamat MAC')}</th>
            <th>${t('Alamat IP')}</th>
            <th>${t('RSSI')}</th>
            <th>${t('SNR')}</th>
            <th>${t('Mode')}</th>
            <th>${t('Kecepatan')}</th>
            <th>${t('Status autentikasi')}</th>
          </tr>
        </thead>
        <tbody>
          ${associated.length === 0
            ? `<tr><td colspan="9" class="empty-state">${wifi.activeClientCount ? t('Detail klien belum terbaca; jumlahnya dilaporkan modem per SSID di atas.') : t('Tidak ada perangkat WiFi terhubung saat ini.')}</td></tr>`
            : assocRows}
        </tbody>
      </table>
    </div>
    ${unauthenticatedCount ? `<h4 class="mb-10">${t('Entri belum terautentikasi ({count}) — tidak dihitung terhubung', { count: unauthenticatedCount })}</h4>
    <div class="table-wrap wlan-client-wrap"><table class="fit-table assoc-table wlan-client-table"><thead><tr><th>${t('Nama klien')}</th><th>${t('SSID / Band')}</th><th>${t('Alamat MAC')}</th><th>${t('Alamat IP')}</th><th>${t('Mode')}</th><th>${t('Status autentikasi')}</th></tr></thead>
    <tbody>${(wifi.unauthenticatedClients || []).map((item) => `<tr><td>${esc(item.name || item.hostName || '-')}</td><td><span class="ssid-truncate" title="${esc(item.ssid || (item.wlan ? 'WLAN ' + item.wlan : '-'))}">${esc(item.ssid || (item.wlan ? 'WLAN ' + item.wlan : '-'))} · ${esc(shortBand(item.radio) || '-')}</span></td><td class="mono">${esc(item.mac || '-')}</td><td class="mono">${esc(item.ip || '-')}</td><td>${esc(item.mode || '-')}</td><td><span class="tag tag-warn">${t('Belum terautentikasi')}</span></td></tr>`).join('')}</tbody></table></div>` : ''}`;
}
