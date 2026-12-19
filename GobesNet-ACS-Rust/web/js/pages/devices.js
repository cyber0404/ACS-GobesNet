import { api } from '../core/api.js?v=0.2.5';
import { icon } from '../core/icons.js?v=0.2.5';
import { t } from '../core/i18n.js?v=0.2.5';
import { renderPagination } from '../core/pagination.js?v=0.2.5';
import { state } from '../core/state.js?v=0.2.5';
import { esc, onlineTag, rxMeter } from '../core/utils.js?v=0.2.5';

const FILTERS = [
  ['all', t('Semua')],
  ['online', t('Online')],
  ['offline', t('Offline')],
  ['crit', t('Redaman kritis')],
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
  ['pppoe_asc', t('PPPoE A-Z')],
  ['serial_asc', t('Serial A-Z')],
  ['online_first', t('Online dulu')],
  ['rx_worst', t('Redaman terburuk')],
  ['inform_desc', t('Inform terbaru')],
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
                <span class="device-card-model">${esc(device.model_name || device.product_class)}</span>
                <span class="device-card-serial">${esc(device.manufacturer)} · ${esc(device.serial_number)}</span>
              </div>
              ${onlineTag(device.last_inform)}
            </div>

            <div class="device-card-signal">
              ${rxMeter(device.rx_power, thresholds)}
              <div class="device-card-facts">
                <span>${icon('therm', 'icon-sm')} ${device.temperature != null ? esc(device.temperature) + '°C' : '-'}</span>
                <span>${icon('users', 'icon-sm')} ${t('{count} client', { count: esc(device.active_devices) })}</span>
              </div>
            </div>

            <div class="device-card-details">
              <div class="device-detail-row">
                <span>${t('PPPoE')}</span>
                <strong>${esc(device.pppoe_username || '-')}</strong>
              </div>
              <div class="device-detail-row">
                <span>${t('SSID')}</span>
                <strong>${esc((device.wlan_ssids && device.wlan_ssids.length ? device.wlan_ssids.join(' • ') : device.wlan_ssid) || '-')}</strong>
              </div>
              <div class="device-detail-row">
                <span>${t('IP Address')}</span>
                <strong class="mono">${esc(device.pppoe_ip || device.ip_address || '-')}</strong>
              </div>
              <div class="device-detail-row">
                <span>${t('Profil')}</span>
                <strong class="profile-badge">${esc(device.vendor_profile || '-')}</strong>
              </div>
              ${(device.tags || []).length ? `
                <div class="device-detail-row">
                  <span>${t('Tags')}</span>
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
            <th>${t('PPPoE')}</th>
            <th>${t('Optical RX')}</th>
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
              <td data-label="${t('Optical RX')}">${rxMeter(device.rx_power, thresholds)}</td>
              <td data-label="${t('WiFi')}">
                <div class="device-cell">
                  <strong>${esc((device.wlan_ssids && device.wlan_ssids.length ? device.wlan_ssids.join(' • ') : device.wlan_ssid) || '-')}</strong>
                  <span class="device-cell-sub">${t('{count} client', { count: esc(device.active_devices) })}</span>
                </div>
              </td>
              <td data-label="${t('Suhu')}" class="mono nowrap">${device.temperature != null ? esc(device.temperature) + ' °C' : '-'}</td>
              <td data-label="${t('Aksi')}" class="cell-actions">
                <div class="row row-actions">
                  <button type="button" class="btn btn-ghost btn-sm" title="${t('Detail')}" data-action="open-device" data-id="${esc(device.id)}">
                    ${icon('eye', 'icon-sm')}
                  </button>
                  <button type="button" class="btn btn-ghost btn-sm" title="${t('Summon')}" data-action="summon-device" data-id="${esc(device.id)}">
                    ${icon('zap', 'icon-sm')}
                  </button>
                  <button
                    type="button"
                    class="btn btn-ghost btn-sm"
                    title="${t('Tambah tag')}"
                    data-action="add-device-tag"
                    data-id="${esc(device.id)}"
                    data-label="${esc(device.pppoe_username || device.serial_number || device.id)}">
                    ${icon('tag', 'icon-sm')}
                  </button>
                  ${state.role === 'admin' ? `<button
                    type="button"
                    class="btn btn-ghost btn-sm btn-danger-ghost"
                    title="${t('Hapus')}"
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
  const response = await api('/api/devices?' + buildQuery());
  const devices = response.items || [];
  const total = response.total || 0;
  const counts = response.counts || {};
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
          <h1>${t('Perangkat ONT')}</h1>
          <p>${t('Kelola perangkat terdaftar, saring berdasarkan status atau vendor, lalu buka detail untuk tindakan lanjutan.')}</p>
        </div>
        <div class="page-header-actions">
          <span class="page-count">${t('{count} perangkat', { count: total })}</span>
          ${state.role === 'admin' ? `<a class="btn btn-ghost btn-sm" href="/api/devices/export.csv?${buildQuery()}" download>
            ${icon('download', 'icon-sm')} ${t('Export CSV')}
          </a>` : ''}
          <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">
            ${icon('refresh', 'icon-sm')} ${t('Muat ulang')}
          </button>
        </div>
      </header>

      <section class="panel devices-controls">
        <div class="devices-toolbar">
          <input
            id="devSearchInput"
            class="input-search"
            type="search"
            placeholder="${t('Cari SN, model, PPPoE, SSID, IP...')}"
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
          ${FILTERS.map(([key, label]) => `
            <button
              type="button"
              class="filter-tab ${state.devFilter === key ? 'active' : ''}"
              data-action="filter-devices"
              data-filter="${key}">
              ${label}
              <span class="filter-count">${counts[key] ?? 0}</span>
            </button>`).join('')}
        </div>
      </section>

      ${total === 0
        ? `<section class="panel" id="devicesResults"><p class="empty-state">${t('Tidak ada perangkat yang cocok dengan filter.')}</p></section>`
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
