import { api } from '../core/api.js?v=0.1.19';
import { formatDateTime, t } from '../core/i18n.js?v=0.1.19';
import { state } from '../core/state.js?v=0.1.19';
import { esc } from '../core/utils.js?v=0.1.19';

function cacheAge(d) {
  if (d.cache_age_secs == null) return t('cache belum pernah terisi');
  const s = Number(d.cache_age_secs);
  const label = s < 60 ? `${s} dtk` : s < 3600 ? `${Math.floor(s / 60)} mnt` : `${(s / 3600).toFixed(1)} jam`;
  return `${t('umur cache')} ${label}${d.cache_stale ? ` · ${t('basi, periksa polling')}` : ''}`;
}

export async function renderOlt(view) {
  const d = await api('/api/olt');
  const items = d.items || [];
  const canPoll = state.role === 'admin' || state.role === 'teknisi';
  const rows = items.map((o) => `
    <tr data-olt-row data-search="${esc(`${o.name} ${o.mac} ${o.pppoe_username || ''} ${o.odp_name || ''} pon${o.pon_port} ${o.status}`.toLowerCase())}"
      data-port="${o.pon_port}" data-status="${esc(o.status)}" data-weak="${o.weak ? '1' : '0'}"
      data-rx="${o.rx_power == null ? '' : o.rx_power}" data-tx="${o.tx_power == null ? '' : o.tx_power}"
      data-distance="${o.distance_m == null ? '' : o.distance_m}" data-name="${esc((o.name || '').toLowerCase())}">
      <td>${esc(o.name || '-')}</td><td class="mono">${esc(o.mac || '-')}</td>
      <td>PON ${o.pon_port || '-'}</td>
      <td><span class="tag ${o.status === 'online' ? 'tag-on' : 'tag-warn'}">${esc(o.status)}</span>${o.weak ? ` <span class="tag tag-off">${t('RX lemah')}</span>` : ''}</td>
      <td class="mono">${o.rx_power == null ? 'N/A' : Number(o.rx_power).toFixed(2) + ' dBm'}</td>
      <td class="mono">${o.tx_power == null ? 'N/A' : Number(o.tx_power).toFixed(2) + ' dBm'}</td>
      <td class="mono">${o.distance_m == null ? '-' : esc(o.distance_m) + ' m'}</td>
      <td>${o.device_id ? `<a href="/devices/${encodeURIComponent(o.device_id)}">${esc(o.pppoe_username || o.device_id)}</a>` : `<span class="muted">${t('belum cocok')}</span>`}</td>
      <td>${esc(o.odp_name || '-')}${o.odp_distance_m != null ? ` · ${esc(o.odp_distance_m)} m` : ''}</td>
      <td><button type="button" class="btn btn-ghost btn-sm" data-action="olt-detail" data-idx="${esc(o.idx)}">${t('Detail')}</button></td>
    </tr>`).join('');
  view.innerHTML = `
  <div class="page">
    <header class="page-header"><div class="page-header-copy">
      <h1>SmartOLT</h1>
      <p>${esc(d.model || 'HSGQ-E04ID')} · profil ${esc(d.profile || 'HSGQ_E04ID_50224')} · host ${esc(d.host || '-')}:${esc(d.port || '161')}
      · ${d.enabled ? t('polling berkala aktif') : t('polling berkala nonaktif')} (${esc(d.poll_secs || '300')} dtk)
      · ${t('polling terakhir')} ${d.last_poll_at ? esc(formatDateTime(d.last_poll_at)) : t('belum pernah')}
      · ${t('sukses terakhir')} ${d.last_success_at ? esc(formatDateTime(d.last_success_at)) : t('belum pernah')}
      · ${esc(cacheAge(d))}</p>
      ${d.last_error ? `<p class="text-danger">${t('Error polling terakhir')}: ${esc(d.last_error)}</p>` : ''}
      ${!d.community_set ? `<p class="muted">${t('Community SNMP belum diisi. Isi di Pengaturan SmartOLT (admin), lalu Tes koneksi. Dari STB ACS mungkin perlu izin sumber ACS di MikroTik UDP 161.')}</p>` : ''}
    </div>
    <div class="row-wrap">
      ${canPoll ? `<button type="button" class="btn btn-sm" data-action="olt-poll">${t('Refresh sekarang')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="olt-test">${t('Tes koneksi')}</button>` : ''}
      ${state.role === 'admin' ? `<a id="oltExport" class="btn btn-ghost btn-sm" href="/api/olt/export.csv" download>${t('Export CSV ONU')}</a>` : ''}
    </div>
    </header>
    <div class="health-grid mb-12">
      <span>${t('Total ONU')} <strong>${d.total || 0}</strong></span>
      <span>Online <strong>${d.online || 0}</strong></span>
      <span>Offline <strong>${d.offline || 0}</strong></span>
      <span>${t('Sinyal lemah')} (≤ ${esc(d.weak_threshold ?? '-')} dBm) <strong>${d.weak || 0}</strong></span>
    </div>
    <div class="health-grid mb-12">
      ${(d.pon || []).map((p) => `<span>PON ${p.port} <strong>${p.online}/${p.total} online · ${p.weak} ${t('lemah')}</strong>
        · ${t('rata-rata RX')} ${p.avg_rx == null ? 'N/A' : Number(p.avg_rx).toFixed(2) + ' dBm'}
        · ${t('terlemah')} ${p.weakest_name ? `${esc(p.weakest_name)} ${Number(p.weakest_rx).toFixed(2)} dBm` : '-'}
        · ${t('terjauh')} ${p.farthest_name ? `${esc(p.farthest_name)} ${esc(p.farthest_distance_m)} m` : '-'}
        · ${t('rata-rata jarak')} ${p.avg_distance_m == null ? '-' : esc(p.avg_distance_m) + ' m'}</span>`).join('')}
    </div>
    <section class="panel"><div class="panel-body">
      <div class="row-wrap mb-12">
        <input id="oltSearch" class="input-search" type="search" placeholder="${t('Cari nama / SN / MAC / PPPoE / ODP…')}" data-input="olt-filter">
        <select id="oltPort" class="input-compact" data-change="olt-filter">
          <option value="">${t('Semua PON')}</option><option value="1">PON 1</option><option value="2">PON 2</option><option value="3">PON 3</option><option value="4">PON 4</option>
        </select>
        <select id="oltStatus" class="input-compact" data-change="olt-filter">
          <option value="">${t('Semua status')}</option><option value="online">Online</option><option value="offline">Offline</option><option value="weak">${t('RX lemah')}</option>
        </select>
        <select id="oltSort" class="input-compact" data-change="olt-filter">
          <option value="rx_asc">${t('Urut RX terlemah')}</option>
          <option value="tx_asc">${t('Urut TX terendah')}</option>
          <option value="distance_desc">${t('Urut jarak terjauh')}</option>
          <option value="name">${t('Urut nama')}</option>
          <option value="pon">${t('Urut PON')}</option>
        </select>
        <span id="oltCount" class="muted">${items.length} ONU</span>
      </div>
      ${items.length ? `<div class="table-wrap olt-table-wrap"><table><thead><tr><th>${t('Nama')}</th><th>SN / MAC</th><th>Port</th><th>Status</th><th>RX</th><th>TX</th><th>${t('Jarak OLT')}</th><th>${t('Modem ACS')}</th><th>ODP</th><th></th></tr></thead><tbody id="oltRows">${rows}</tbody></table></div>`
        : `<p class="empty-state">${t('Belum ada cache ONU. Aktifkan dan isi community di Pengaturan, lalu Refresh sekarang.')}</p>`}
      <div id="oltRes" class="result-text"></div>
    </div></section>
    <section id="oltDetail" class="panel" hidden><div class="panel-body" id="oltDetailBody"></div></section>
  </div>`;
  // Urutan bawaan RX terlemah langsung diterapkan.
  document.querySelector('#oltSort')?.dispatchEvent(new Event('change', { bubbles: true }));
}
