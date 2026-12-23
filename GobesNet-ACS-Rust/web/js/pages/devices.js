import { api, currentRenderSeq, renderStale} from '../core/api.js?v=0.3.22';
import { icon } from '../core/icons.js?v=0.3.22';
import { formatNumber, t } from '../core/i18n.js?v=0.3.22';
import { renderPagination } from '../core/pagination.js?v=0.3.22';
import { state } from '../core/state.js?v=0.3.22';
import { esc, onlineTag, rxCompareHtml } from '../core/utils.js?v=0.3.22';

const FILTERS = [
  ['all', t('Semua')],
  ['online', t('Online')],
  ['offline', t('Offline')],
  ['crit', t('Sinyal kritis')],
  ['incomplete', t('Belum lengkap')],
  ['zte', 'ZTE'],
  ['ciot', 'CIOT'],
  ['huawei', 'Huawei'],
  ['zicg', 'ZICG'],
  ['nokia', 'Nokia'],
  ['fiberhome', 'FiberHome'],
  ['other', t('Lainnya')],
];

const SORTS = [
  ['pppoe_asc', t('Akun internet A-Z')],
  ['serial_asc', t('Nomor seri A-Z')],
  ['online_first', t('Online dulu')],
  ['rx_worst', t('Sinyal terlemah RX (laporan modem)')],
  ['inform_desc', t('Terakhir melapor (Inform)')],
];

function buildQuery() {
  const params = new URLSearchParams();
  params.set('page', String(state.devPage));
  params.set('limit', String(state.devLimit));
  if (state.devSearch.trim()) params.set('q', state.devSearch.trim());
  if (['online', 'offline', 'crit', 'incomplete'].includes(state.devFilter)) {
    params.set('status', state.devFilter);
  } else if (state.devFilter !== 'all') {
    params.set('vendor', state.devFilter);
  }
  params.set('sort', state.devSort);
  return params.toString();
}

// Kolom WiFi ringkas: SSID pertama (terpotong ellipsis bila panjang)
// + lencana "+N SSID lain"; daftar penuh tetap di title/aria-label
// supaya tidak ada SSID yang hilang diam-diam.
function wifiSsidsHtml(device) {
  const ssids = (device.wlan_ssids && device.wlan_ssids.length
    ? device.wlan_ssids
    : (device.wlan_ssid ? [device.wlan_ssid] : [])).filter(Boolean);
  if (!ssids.length) return '<strong>-</strong>';
  const full = ssids.join(' \u2022 ');
  const more = ssids.length > 1
    ? `<span class="wifi-ssid-more">${t('+{count} SSID lain', { count: ssids.length - 1 })}</span>`
    : '';
  return `<strong class="wifi-ssid-compact" title="${esc(t('Semua SSID: {list}', { list: full }))}"><span class="wifi-ssid-name">${esc(ssids[0])}</span>${more}</strong>`;
}

function tagsHtml(device) {
  const tags = device.tags || [];
  if (!tags.length) return '';
  return `<div class="device-cell-tags">${tags.map((tag) => `<span class="tag tag-info">${esc(tag)}</span>`).join('')}</div>`;
}

function renderCards(devices, thresholds) {
  return `
    <div class="device-grid">
      ${devices.map((device) => `
        <article class="device-card">
          <button type="button" class="device-card-main" data-action="open-device" data-id="${esc(device.id)}">
            <div class="device-card-top">
              <div class="device-card-id">
                <span class="device-card-model">${esc(device.model_name || device.product_class || '-')}</span>
                <span class="device-card-serial">${esc(device.manufacturer || '-')} · ${esc(device.serial_number || '-')}</span>
              </div>
              ${onlineTag(device.last_inform)}
            </div>

            <div class="device-card-signal">
              ${rxCompareHtml(device.rx_compare, { fallbackModemRx: device.rx_power })}
              <div class="device-card-facts">
                <span>${icon('therm', 'icon-sm')} ${device.temperature != null ? esc(formatNumber(device.temperature)) + '°C' : '-'}</span>
                <span>${icon('users', 'icon-sm')} ${t('{count} perangkat terhubung', { count: esc(device.active_devices || 0) })}</span>
              </div>
            </div>

            <div class="device-card-details">
              <div class="device-detail-row">
                <span>${t('Akun internet (PPPoE)')}</span>
                <strong>${esc(device.pppoe_username || '-')}</strong>
              </div>
              <div class="device-detail-row">
                <span>${t('Nama WiFi (SSID)')}</span>
                ${wifiSsidsHtml(device)}
              </div>
              <div class="device-detail-row">
                <span>${t('Alamat IP')}</span>
                <strong class="mono">${esc(device.pppoe_ip || device.ip_address || '-')}</strong>
              </div>
              <div class="device-detail-row">
                <span>${t('Profil')}</span>
                <strong class="profile-badge">${esc(device.vendor_profile || '-')}</strong>
              </div>
              ${(device.tags || []).length ? `
                <div class="device-detail-row">
                  <span>${t('Tag')}</span>
                  <strong class="device-card-tags">${(device.tags || []).map((tag) => `<span class="tag tag-info">${esc(tag)}</span>`).join('')}</strong>
                </div>` : ''}
            </div>
          </button>
          <div class="device-card-actions">
            ${state.role === 'admin' ? `<button
              type="button"
              class="btn btn-ghost btn-sm btn-danger-ghost"
              data-action="delete-device"
              data-id="${esc(device.id)}"
              data-label="${esc(device.pppoe_username || device.serial_number || '')}">
              ${icon('trash', 'icon-sm')} ${t('Hapus')}
            </button>` : ''}
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              data-action="add-device-tag"
              data-id="${esc(device.id)}"
              data-label="${esc(device.pppoe_username || device.serial_number || device.id)}">
              ${icon('tag', 'icon-sm')} ${t('Tambah tag')}
            </button>
          </div>
        </article>`).join('')}
    </div>`;
}

function renderTable(devices, thresholds) {
  const allSelected = devices.length > 0 && devices.every((device) => state.selectedDeviceIds.has(device.id));

  return `
    <div class="table-wrap device-table-wrap">
      <table class="device-table">
        <thead>
          <tr>
            <th class="w-36">
              <input
                type="checkbox"
                id="chkAllDev"
                aria-label="${t('Pilih semua perangkat di halaman ini')}"
                data-change="toggle-all-devices"
                ${allSelected ? 'checked' : ''}>
            </th>
            <th>${t('Perangkat')}</th>
            <th>${t('Status')}</th>
            <th>${t('Akun internet (PPPoE)')}</th>
            <th>${t('Sinyal masuk RX (Modem | OLT)')}</th>
            <th>${t('WiFi')}</th>
            <th>${t('Suhu')}</th>
            <th>${t('Aksi')}</th>
          </tr>
        </thead>
        <tbody>
          ${devices.map((device) => `
            <tr>
              <td data-label="" class="cell-check">
                <input
                  type="checkbox"
                  class="chk-dev"
                  value="${esc(device.id)}"
                  aria-label="${t('Pilih {serial}', { serial: esc(device.serial_number) })}"
                  data-change="toggle-device"
                  data-id="${esc(device.id)}"
                  ${state.selectedDeviceIds.has(device.id) ? 'checked' : ''}>
              </td>
              <td data-label="${t('Perangkat')}">
                <div class="device-cell">
                  <strong>${esc(device.model_name || device.product_class || '-')}</strong>
                  <span class="device-cell-sub mono">${esc(device.manufacturer || '-')} · ${esc(device.serial_number || '-')}</span>
                  <div class="device-cell-badges">
                    <span class="profile-badge">${esc(device.vendor_profile || '-')}</span>
                    ${tagsHtml(device)}
                  </div>
                </div>
              </td>
              <td data-label="${t('Status')}">${onlineTag(device.last_inform)}</td>
              <td data-label="${t('PPPoE')}">
                <div class="device-cell">
                  <strong>${esc(device.pppoe_username || '-')}</strong>
                  <span class="device-cell-sub mono nowrap">${esc(device.pppoe_ip || device.ip_address || '-')}${device.vlan_id ? ` · ${t('VLAN {vlan}', { vlan: esc(device.vlan_id) })}` : ''}</span>
                </div>
              </td>
              <td data-label="${t('Sinyal masuk RX (Modem | OLT)')}">${rxCompareHtml(device.rx_compare, { fallbackModemRx: device.rx_power })}</td>
              <td data-label="${t('WiFi')}">
                <div class="device-cell">
                  ${wifiSsidsHtml(device)}
                  <span class="device-cell-sub">${t('{count} perangkat terhubung', { count: esc(device.active_devices || 0) })}</span>
                </div>
              </td>
              <td data-label="${t('Suhu')}" class="mono nowrap">${device.temperature != null ? esc(formatNumber(device.temperature)) + ' °C' : '-'}</td>
              <td data-label="${t('Aksi')}" class="cell-actions">
                <div class="row row-actions">
                  <button type="button" class="btn btn-ghost btn-sm" title="${t('Detail')}" aria-label="${t('Detail {label}', { label: esc(device.pppoe_username || device.serial_number || device.id) })}" data-action="open-device" data-id="${esc(device.id)}">
                    ${icon('eye', 'icon-sm')}
                  </button>
                  <button type="button" class="btn btn-ghost btn-sm" title="${t('Panggil modem sekarang agar melapor saat ini juga (Summon)')}" aria-label="${t('Panggil modem {label} sekarang agar melapor saat ini juga (Summon)', { label: esc(device.pppoe_username || device.serial_number || device.id) })}" data-action="summon-device" data-id="${esc(device.id)}">
                    ${icon('zap', 'icon-sm')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    title="${t('Tambah tag')}"
                    aria-label="${t('Tambah tag ke {label}', { label: esc(device.pppoe_username || device.serial_number || device.id) })}"
                    data-action="add-device-tag"
                    data-id="${esc(device.id)}"
                    data-label="${esc(device.pppoe_username || device.serial_number || device.id)}">
                    ${icon('tag', 'icon-sm')}
                  </button>
                  ${state.role === 'admin' ? `<button
                    type="button"
                    class="btn btn-ghost btn-sm btn-danger-ghost"
                    title="${t('Hapus')}"
                    aria-label="${t('Hapus {label}', { label: esc(device.pppoe_username || device.serial_number || device.id) })}"
                    data-action="delete-device"
                    data-id="${esc(device.id)}"
                    data-label="${esc(device.pppoe_username || device.serial_number || '')}">
                    ${icon('trash', 'icon-sm')}
                  </button>` : ''}
                </div>
              </td>
            </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}

export async function renderDevices(view) {
  const seq = currentRenderSeq();
  const response = await api('/api/devices?' + buildQuery(), { timeoutMs: 15000 });
  if (renderStale(seq)) return;
  // Error server jangan dirender seolah daftar modem kosong.
  if (!response || response.ok === false) throw new Error(response?.error || t('Daftar modem gagal dimuat dari server.'));
  const devices = response.items || [];
  const total = response.total || 0;
  // Angka chip harus total sebelum pencarian, bukan hasil pencarian
  // (hasil 0 membuat semua chip ikut 0 dan menyesatkan). Saat mencari,
  // ambil counts tanpa q; gagal ambil = pakai counts respons apa adanya.
  let counts = response.counts || {};
  if (state.devSearch.trim()) {
    try {
      const all = await api('/api/devices?page=1&limit=1', { timeoutMs: 15000 });
      if (renderStale(seq)) return;
      if (all.counts) counts = all.counts;
    } catch (_) { /* label di bawah tetap menjelaskan */ }
  }
  const thresholds = response.thresholds || null;
  state.devPage = response.page || 1;

  const previousWindowY = window.scrollY;
  const previousTableWrap = view.querySelector('.table-wrap');
  const previousLeft = previousTableWrap ? previousTableWrap.scrollLeft : 0;
  const previousTop = previousTableWrap ? previousTableWrap.scrollTop : 0;

  const pagination = renderPagination({
    page: state.devPage,
    totalPages: response.total_pages || 0,
    total,
    limit: state.devLimit,
    action: 'set-device-page',
    limitChange: 'set-device-limit',
  });

  view.innerHTML = `
    <div class="page devices-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Daftar modem pelanggan')}</h1>
          <p>${t('Semua modem pelanggan yang terdaftar. Cari atau saring, lalu klik Detail untuk membuka satu modem.')}</p>
        </div>
        <div class="page-header-actions">
          <span class="page-count">${state.devSearch.trim()
            ? t('{count} hasil pencarian', { count: total })
            : t('{count} perangkat', { count: total })}</span>
          ${state.role === 'admin' ? `<a class="btn btn-ghost btn-sm" href="/api/devices/export.csv?${buildQuery()}" download>
            ${icon('download', 'icon-sm')} ${t('Unduh daftar (CSV)')}
          </a>` : ''}
          <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">
            ${icon('refresh', 'icon-sm')} ${t('Muat ulang')}
          </button>
        </div>
      </header>
      <p class="page-help">${t('Cara pakai: ketik akun internet (PPPoE), nama WiFi (SSID), atau nomor seri di kotak cari, lalu klik Detail pada modemnya. RX adalah kekuatan sinyal yang masuk ke modem; makin dekat ke 0 makin bagus, angka sangat negatif berarti sinyal lemah dan perlu dicek. Kolom RX menampilkan dua sumber berdampingan: bacaan modem dan bacaan OLT beserta jam datanya (WIB); selisih lebih dari 1 dB ditandai perlu cek mapping/konektor, dan label lemah dibedakan terkonfirmasi atau belum terkonfirmasi.')}</p>

      <section class="panel devices-controls">
        <div class="devices-toolbar">
          <input
            id="devSearchInput"
            class="input-search"
            type="search"
            placeholder="${t('Cari modem…')}"
            title="${t('Cari akun internet, nama WiFi, nomor seri, model, IP…')}"
            aria-label="${t('Cari perangkat')}"
            value="${esc(state.devSearch)}"
            data-input="search-devices">

          <div class="devices-toolbar-actions">
            <label class="sort-control">
              <span>${t('Urutkan')}</span>
              <select class="input-compact" aria-label="${t('Urutkan perangkat')}" data-change="sort-devices">
                ${SORTS.map(([value, label]) => `
                  <option value="${value}" ${state.devSort === value ? 'selected' : ''}>${label}</option>`).join('')}
              </select>
            </label>

            <div class="segmented" role="group" aria-label="${t('Mode tampilan')}">
              <button
                type="button"
                class="segmented-btn ${state.devViewMode === 'matrix' ? 'active' : ''}"
                data-action="set-device-view"
                data-mode="matrix"
                aria-pressed="${state.devViewMode === 'matrix'}">
                ${icon('list', 'icon-sm')} ${t('Tabel')}
              </button>
              <button
                type="button"
                class="segmented-btn ${state.devViewMode === 'cards' ? 'active' : ''}"
                data-action="set-device-view"
                data-mode="cards"
                aria-pressed="${state.devViewMode === 'cards'}">
                ${icon('grid', 'icon-sm')} ${t('Kartu')}
              </button>
            </div>

            ${state.role === 'admin' ? `<button
              type="button"
              id="bulkDelDevBtn"
              class="btn btn-danger btn-sm"
              data-action="bulk-delete-devices"
              ${state.selectedDeviceIds.size > 0 ? '' : 'hidden'}>
              ${icon('trash', 'icon-sm')}
              ${t('Hapus terpilih')} (<span id="bulkDelDevCnt">${state.selectedDeviceIds.size}</span>)
            </button>` : ''}
          </div>
        </div>

        <div class="filter-tabs" aria-label="${t('Filter perangkat')}">
          ${FILTERS.map(([key, rawLabel]) => {
            const label = key === 'crit' && thresholds?.alarm != null
              ? t('Sinyal kritis (RX \u2264 {alarm} dBm)', { alarm: thresholds.alarm })
              : rawLabel;
            return `
            <button
              type="button"
              class="filter-tab ${state.devFilter === key ? 'active' : ''}"
              data-action="filter-devices"
              data-filter="${key}">
              ${label}
              <span class="filter-count">${counts[key] ?? 0}</span>
            </button>`;
          }).join('')}
        </div>
        ${state.devSearch.trim() ? `<p class="muted fs-115 chip-count-note">${t('Angka pada chip adalah total semua perangkat sebelum pencarian; hasil pencarian "{q}": {count} perangkat.', { q: esc(state.devSearch.trim()), count: total })}</p>` : ''}
      </section>

      ${total === 0
        ? `<section class="panel" id="devicesResults"><p class="empty-state">${t('Tidak ada modem yang cocok. Coba ubah kata pencarian atau saringannya.')}</p></section>`
        : `<section class="panel panel-flush" id="devicesResults">
            ${state.devViewMode === 'cards'
              ? `<div class="panel-body">${renderCards(devices, thresholds)}</div>`
              : renderTable(devices, thresholds)}
            ${pagination}
          </section>`}
    </div>`;

  const newTableWrap = view.querySelector('.table-wrap');
  if (newTableWrap) {
    newTableWrap.scrollLeft = previousLeft;
    newTableWrap.scrollTop = previousTop;
  }
  if (previousWindowY > 0) window.scrollTo(0, previousWindowY);
}
