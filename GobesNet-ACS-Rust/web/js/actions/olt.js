import { $, api, toast } from '../core/api.js?v=0.1.19';
import { refresh } from '../core/actions.js?v=0.1.19';
import { formatDateTime, t } from '../core/i18n.js?v=0.1.19';
import { esc } from '../core/utils.js?v=0.1.19';

async function poll(path) {
  const box = $('#oltRes');
  if (box) box.textContent = t('Polling OLT…');
  const r = await api(path, { method: 'POST' });
  if (r.ok) {
    toast(t('SmartOLT: {count} ONU terbaca', { count: r.count }));
    await refresh();
  } else {
    if (box) { box.textContent = r.error || t('Polling OLT gagal'); box.className = 'result-text text-danger'; }
    toast(r.error || t('Polling OLT gagal'), 'error');
  }
}

function sparkline(history, key, label) {
  const pts = [...history].reverse().filter((h) => h[key] != null);
  if (pts.length < 2) return `<span class="muted">${label}: ${t('histori belum cukup')}</span>`;
  const values = pts.map((h) => Number(h[key]));
  const min = Math.min(...values); const max = Math.max(...values);
  const span = Math.max(max - min, 0.5);
  const points = values.map((v, i) => `${(i / (values.length - 1)) * 100},${30 - ((v - min) / span) * 26}`).join(' ');
  return `<span class="rx-history"><svg viewBox="0 0 100 32" preserveAspectRatio="none" aria-label="${esc(label)}" style="width:220px;height:40px;vertical-align:middle"><polyline points="${points}" fill="none" stroke="currentColor" stroke-width="2"/></svg> <span class="mono">${label} ${values.length} ${t('titik')} · ${min.toFixed(1)} s/d ${max.toFixed(1)} dBm</span></span>`;
}

async function detail(idx) {
  const panel = $('#oltDetail'); const body = $('#oltDetailBody');
  if (!panel || !body) return;
  panel.hidden = false;
  body.innerHTML = `<p class="muted">${t('Memuat detail ONU…')}</p>`;
  panel.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  const r = await api(`/api/olt/${encodeURIComponent(idx)}`);
  if (!r.ok) { body.innerHTML = `<p class="text-danger">${esc(r.error || t('Detail ONU gagal dimuat'))}</p>`; return; }
  const o = r.onu; const dev = r.device;
  body.innerHTML = `
    <div class="row-wrap"><h2>${esc(o.name || 'ONU')}</h2>
      <span class="tag ${o.status === 'online' ? 'tag-on' : 'tag-warn'}">${esc(o.status)}</span>
      ${r.weak ? `<span class="tag tag-off">${t('RX lemah')} (≤ ${esc(r.weak_threshold)} dBm)</span>` : ''}
      <button type="button" class="btn btn-ghost btn-sm" data-action="olt-detail-close">${t('Tutup')}</button></div>
    <div class="health-grid mb-12">
      <span>SN / MAC <strong class="mono">${esc(o.mac || '-')}</strong></span>
      <span>PON <strong>${o.pon_port || '-'}</strong></span>
      <span>RX <strong>${o.rx_power == null ? 'N/A' : Number(o.rx_power).toFixed(2) + ' dBm'}</strong></span>
      <span>TX <strong>${o.tx_power == null ? 'N/A' : Number(o.tx_power).toFixed(2) + ' dBm'}</strong></span>
      <span>${t('Jarak OLT')} <strong>${o.distance_m == null ? '-' : esc(o.distance_m) + ' m'}</strong></span>
      <span>${t('Terakhir terlihat')} <strong>${o.last_seen ? esc(formatDateTime(o.last_seen)) : '-'}</strong></span>
    </div>
    ${dev ? `<div class="health-grid mb-12">
      <span>${t('Modem ACS')} <strong><a href="/devices/${encodeURIComponent(dev.id)}">${esc(dev.pppoe_username || dev.id)}</a></strong></span>
      <span>Model <strong>${esc(dev.model_name || '-')}</strong></span>
      <span>Serial <strong class="mono">${esc(dev.serial_number || '-')}</strong></span>
      <span>ACS <strong>${dev.online ? 'Online' : 'Offline'}</strong></span>
      <span>ODP <strong>${esc(dev.odp_name || '-')}</strong></span>
      <span>${t('Jarak ODP')} <strong>${dev.odp_distance_m == null ? '-' : esc(dev.odp_distance_m) + ' m'}</strong></span>
    </div>` : `<p class="muted">${t('Belum cocok dengan modem ACS (MAC/serial tidak ditemukan).')}</p>`}
    <div class="row-wrap">${sparkline(r.history || [], 'rx_power', 'RX OLT')}${sparkline(r.history || [], 'tx_power', 'TX OLT')}</div>
    ${(r.history || []).length ? `<div class="table-wrap mt-12"><table><thead><tr><th>${t('Waktu')}</th><th>Status</th><th>RX</th><th>TX</th><th>${t('Jarak OLT')}</th></tr></thead>
      <tbody>${r.history.slice(0, 20).map((h) => `<tr><td class="mono">${esc(formatDateTime(h.created_at))}</td><td>${esc(h.status)}</td>
        <td class="mono">${h.rx_power == null ? 'N/A' : Number(h.rx_power).toFixed(2) + ' dBm'}</td>
        <td class="mono">${h.tx_power == null ? 'N/A' : Number(h.tx_power).toFixed(2) + ' dBm'}</td>
        <td class="mono">${h.distance_m == null ? '-' : esc(h.distance_m) + ' m'}</td></tr>`).join('')}</tbody></table></div>` : ''}`;
}

export const oltActions = {
  'olt-poll': () => poll('/api/olt/poll'),
  'olt-test': () => poll('/api/olt/test'),
  'olt-detail': (el) => detail(el.dataset.idx),
  'olt-detail-close': () => { const p = $('#oltDetail'); if (p) p.hidden = true; },
  'olt-filter': () => {
    const q = ($('#oltSearch')?.value || '').trim().toLowerCase();
    const port = $('#oltPort')?.value || '';
    const status = $('#oltStatus')?.value || '';
    const sort = $('#oltSort')?.value || 'rx_asc';
    const tbody = $('#oltRows');
    const rows = [...document.querySelectorAll('[data-olt-row]')];
    const num = (row, key) => (row.dataset[key] === '' ? null : Number(row.dataset[key]));
    const optAsc = (a, b) => (a == null && b == null ? 0 : a == null ? 1 : b == null ? -1 : a - b);
    rows.sort((a, b) => {
      if (sort === 'tx_asc') return optAsc(num(a, 'tx'), num(b, 'tx'));
      if (sort === 'distance_desc') return optAsc(num(b, 'distance'), num(a, 'distance'));
      if (sort === 'name') return a.dataset.name.localeCompare(b.dataset.name);
      if (sort === 'pon') return Number(a.dataset.port) - Number(b.dataset.port) || optAsc(num(a, 'rx'), num(b, 'rx'));
      return optAsc(num(a, 'rx'), num(b, 'rx'));
    });
    let shown = 0;
    rows.forEach((row) => {
      const ok = (!q || row.dataset.search.includes(q))
        && (!port || row.dataset.port === port)
        && (!status || (status === 'weak' ? row.dataset.weak === '1' : row.dataset.status === status));
      row.hidden = !ok;
      if (ok) shown += 1;
      tbody?.appendChild(row);
    });
    const count = $('#oltCount');
    if (count) count.textContent = `${shown} ONU`;
    const exp = $('#oltExport');
    if (exp) {
      const params = new URLSearchParams({ q, port, status, sort });
      exp.href = `/api/olt/export.csv?${params}`;
    }
  },
};
