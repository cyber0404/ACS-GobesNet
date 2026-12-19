import { api } from '../core/api.js?v=0.1.18';
import { formatDateTime, t } from '../core/i18n.js?v=0.1.18';
import { state } from '../core/state.js?v=0.1.18';
import { esc } from '../core/utils.js?v=0.1.18';

export async function renderOlt(view) {
  const d = await api('/api/olt');
  const items = d.items || [];
  const canPoll = state.role === 'admin' || state.role === 'teknisi';
  const rows = items.map((o) => `
    <tr data-olt-row data-search="${esc(`${o.name} ${o.mac} pon${o.pon_port} ${o.status}`.toLowerCase())}" data-port="${o.pon_port}" data-status="${esc(o.status)}">
      <td>${esc(o.name || '-')}</td><td class="mono">${esc(o.mac || '-')}</td>
      <td>PON ${o.pon_port || '-'}</td>
      <td><span class="tag ${o.status === 'online' ? 'tag-on' : 'tag-warn'}">${esc(o.status)}</span></td>
      <td class="mono">${o.rx_power == null ? 'N/A' : Number(o.rx_power).toFixed(2) + ' dBm'}</td>
      <td class="mono">${o.tx_power == null ? 'N/A' : Number(o.tx_power).toFixed(2) + ' dBm'}</td>
      <td class="mono">${o.distance_m == null ? '-' : esc(o.distance_m) + ' m'}</td>
    </tr>`).join('');
  view.innerHTML = `
  <div class="page">
    <header class="page-header"><div class="page-header-copy">
      <h1>SmartOLT</h1>
      <p>${esc(d.model || 'HSGQ-E04ID')} · profil ${esc(d.profile || 'HSGQ_E04ID_50224')} · host ${esc(d.host || '-')}:${esc(d.port || '161')}
      · ${d.enabled ? t('polling berkala aktif') : t('polling berkala nonaktif')}
      · ${t('polling terakhir')} ${d.last_poll_at ? esc(formatDateTime(d.last_poll_at)) : t('belum pernah')}</p>
      ${d.last_error ? `<p class="text-danger">${esc(d.last_error)}</p>` : ''}
      ${!d.community_set ? `<p class="muted">${t('Community SNMP belum diisi. Isi di Pengaturan SmartOLT (admin), lalu Tes koneksi. Dari STB ACS mungkin perlu izin sumber ACS di MikroTik UDP 161.')}</p>` : ''}
    </div>
    ${canPoll ? `<div class="row-wrap">
      <button type="button" class="btn btn-sm" data-action="olt-poll">${t('Refresh sekarang')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="olt-test">${t('Tes koneksi')}</button>
    </div>` : ''}
    </header>
    <div class="health-grid mb-12">
      <span>${t('Total ONU')} <strong>${d.total || 0}</strong></span>
      <span>Online <strong>${d.online || 0}</strong></span>
      <span>Offline <strong>${d.offline || 0}</strong></span>
      <span>${t('Sinyal lemah')} <strong>${d.weak || 0}</strong></span>
      ${(d.pon || []).map((p) => `<span>PON ${p.port} <strong>${p.online}/${p.total} online · ${p.weak} ${t('lemah')}</strong></span>`).join('')}
    </div>
    <section class="panel"><div class="panel-body">
      <div class="row-wrap mb-12">
        <input id="oltSearch" class="input-search" type="search" placeholder="${t('Cari nama / SN / MAC…')}" data-input="olt-filter">
        <select id="oltPort" class="input-compact" data-change="olt-filter">
          <option value="">${t('Semua PON')}</option><option value="1">PON 1</option><option value="2">PON 2</option><option value="3">PON 3</option><option value="4">PON 4</option>
        </select>
        <select id="oltStatus" class="input-compact" data-change="olt-filter">
          <option value="">${t('Semua status')}</option><option value="online">Online</option><option value="offline">Offline</option>
        </select>
        <span id="oltCount" class="muted">${items.length} ONU</span>
      </div>
      ${items.length ? `<div class="table-wrap"><table><thead><tr><th>${t('Nama')}</th><th>SN / MAC</th><th>Port</th><th>Status</th><th>RX</th><th>TX</th><th>${t('Jarak OLT')}</th></tr></thead><tbody>${rows}</tbody></table></div>`
        : `<p class="empty-state">${t('Belum ada cache ONU. Aktifkan dan isi community di Pengaturan, lalu Refresh sekarang.')}</p>`}
      <div id="oltRes" class="result-text"></div>
    </div></section>
  </div>`;
}
