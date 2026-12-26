import { $, api, confirmDialog, toast } from '../core/api.js?v=0.3.34';
import { refresh } from '../core/actions.js?v=0.3.34';
import { formatDateTime, formatNumber, t } from '../core/i18n.js?v=0.3.34';
import { esc, normalizeSearchKey, rxBasisText, rxCompareHtml, searchMatches } from '../core/utils.js?v=0.3.34';
import { state } from '../core/state.js?v=0.3.34';

// Cegah klik Refresh/Tes berulang: satu polling berjalan pada satu waktu,
// semua tombol polling dinonaktifkan sampai selesai (bisa 30-90 detik).
let oltPolling = false;
function setPollingUi(on, label) {
  oltPolling = on;
  document.querySelectorAll('[data-olt-poll-btn]').forEach((b) => {
    b.disabled = on;
    if (on) { b.dataset.origText = b.textContent; b.textContent = label || t('Polling…'); }
    else if (b.dataset.origText) { b.textContent = b.dataset.origText; delete b.dataset.origText; }
  });
}

// Clamp jeda cek sama dengan server (60-86400, bawaan 300).
function clampPollSecs(raw) {
  const n = Number(raw);
  return Number.isFinite(n) && n > 0 ? Math.min(86400, Math.max(60, Math.round(n))) : 300;
}

function setResult(text, isError = false) {
  const box = $('#oltRes');
  if (box) {
    box.textContent = text;
    box.className = 'result-text' + (isError ? ' text-danger' : '');
  }
}

async function pollOne(id, name, kind) {
  if (oltPolling) { toast(t('Polling sedang berjalan, tunggu sampai selesai'), 'error'); return; }
  setPollingUi(true);
  setResult(t('Polling {name}… bisa 30-90 detik, jangan klik lagi.', { name }));
  try {
  const r = await api(`/api/olts/${encodeURIComponent(id)}/${kind}`, { method: 'POST' });
  if (r.ok) {
    toast(t('SmartOLT {name}: {count} ONU terbaca', { name: r.olt_name || name, count: r.count }));
    await refresh();
  } else {
    const msg = r.error || t('Polling OLT gagal');
    setResult(`${name}: ${msg}`, true);
    toast(msg, 'error');
    await refresh();
    setResult(`${name}: ${msg}`, true);
  }
  } finally { setPollingUi(false); }
}

async function pollAll() {
  if (oltPolling) { toast(t('Polling sedang berjalan, tunggu sampai selesai'), 'error'); return; }
  setPollingUi(true);
  setResult(t('Polling semua OLT… bisa 30-90 detik per OLT, jangan klik lagi.'));
  try {
  const r = await api('/api/olts/poll-all', { method: 'POST' });
  const results = r.results || [];
  const failed = results.filter((x) => !x.ok);
  await refresh();
  if (r.ok) {
    toast(t('Semua OLT: {count} ONU terbaca', { count: r.count }));
    setResult(t('Semua OLT: {count} ONU terbaca', { count: r.count }));
  } else {
    const detail = failed.length
      ? failed.map((x) => `${x.olt_name}: ${x.error}`).join(' · ')
      : (r.error || t('Polling OLT gagal'));
    const okPart = results.some((x) => x.ok)
      ? `${t('{count} ONU terbaca dari OLT yang berhasil', { count: r.count || 0 })}. `
      : '';
    setResult(okPart + detail, true);
    toast(r.error || t('Sebagian OLT gagal polling'), 'error');
  }
  } finally { setPollingUi(false); }
}

function openForm(values) {
  const panel = $('#oltFormPanel');
  if (!panel) return;
  const set = (sel, v) => { const n = $(sel); if (n) n.value = v; };
  set('#oltFormId', values.id || '');
  set('#oltFormName', values.name || '');
  set('#oltFormHost', values.host || '');
  set('#oltFormPort', values.port || '161');
  set('#oltFormCommunity', '');
  const community = $('#oltFormCommunity');
  if (community) {
    community.placeholder = values.communitySet
      ? t('•••••••• tersimpan, kosong = pertahankan')
      : t('Belum diisi');
  }
  set('#oltFormProfile', values.profile || 'HSGQ_E04ID_50224');
  set('#oltFormPolling', values.polling || 'false');
  set('#oltFormPollSecs', String(clampPollSecs(values.pollSecs || '300')));
  set('#oltFormThreshold', values.threshold || document.querySelector('[data-threshold]')?.dataset.threshold || '-24');
  const title = $('#oltFormTitle');
  if (title) title.textContent = values.id ? t('Edit OLT {name}', { name: values.name }) : t('Tambah OLT');
  const res = $('#oltFormRes');
  if (res) res.textContent = '';
  panel.hidden = false;
  panel.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  $('#oltFormName')?.focus();
}

// Anti klik dobel Simpan OLT: satu simpan berjalan pada satu waktu,
// agar tidak lahir OLT ganda / log audit olt_update ganda.
let oltSaving = false;
async function saveOlt(el) {
  if (oltSaving) return;
  oltSaving = true;
  if (el) el.disabled = true;
  try {
  const val = (sel) => ($(sel)?.value || '').trim();
  const id = val('#oltFormId');
  const body = {
    name: val('#oltFormName'),
    host: val('#oltFormHost'),
    port: Number(val('#oltFormPort') || '161'),
    community: $('#oltFormCommunity')?.value || '',
    profile: val('#oltFormProfile') || 'HSGQ_E04ID_50224',
    polling_enabled: val('#oltFormPolling') === 'true',
    poll_secs: clampPollSecs(val('#oltFormPollSecs') || '300'),
    rx_weak_threshold: Number(val('#oltFormThreshold') || '-24'),
  };
  const r = id
    ? await api(`/api/olts/${encodeURIComponent(id)}`, { method: 'PUT', body: JSON.stringify(body) })
    : await api('/api/olts', { method: 'POST', body: JSON.stringify(body) });
  if (r.ok) {
    toast(id ? t('OLT {name} tersimpan', { name: body.name }) : t('OLT {name} ditambahkan', { name: body.name }));
    await refresh();
  } else {
    const res = $('#oltFormRes');
    if (res) { res.textContent = r.error || t('Gagal menyimpan OLT'); res.className = 'result-text text-danger'; }
    toast(r.error || t('Gagal menyimpan OLT'), 'error');
  }
  } finally { oltSaving = false; if (el) el.disabled = false; }
}

async function deleteOlt(el) {
  const { id, name } = el.dataset;
  if (!await confirmDialog({ title: t('Hapus OLT ini?'), message: t('OLT "{name}" akan dihapus. Cache ONU dan histori OLT ini ikut terhapus. OLT lain tidak disentuh.', { name }), confirmLabel: t('Yakin hapus') })) return;
  const r = await api(`/api/olts/${encodeURIComponent(id)}`, { method: 'DELETE' });
  toast(r.ok ? t('OLT {name} dihapus', { name }) : (r.error || t('Gagal menghapus OLT')), r.ok ? 'info' : 'error');
  if (r.ok) await refresh();
}

function sparkline(history, key, label) {
  const pts = [...history].reverse().filter((h) => h[key] != null);
  if (pts.length < 2) return `<span class="muted">${label}: ${t('histori belum cukup')}</span>`;
  const values = pts.map((h) => Number(h[key]));
  // Domain grafik minimal 2 dB di tengah rentang nyata (dan memuat
  // ambang lemah -26 untuk RX): rentang sempit tidak lagi tampil
  // datar di dasar dengan skala "-26,2 s/d -26,2".
  let lo = Math.min(...values); let hi = Math.max(...values);
  if (key === 'rx_power') { lo = Math.min(lo, -26); hi = Math.max(hi, -26); }
  if (hi - lo < 2) { const mid = (hi + lo) / 2; lo = mid - 1; hi = mid + 1; }
  const span = hi - lo;
  const y = (v) => (30 - ((v - lo) / span) * 26).toFixed(1);
  const points = values.map((v, i) => `${(i / (values.length - 1)) * 100},${y(v)}`).join(' ');
  const thresholdLine = key === 'rx_power'
    ? `<line x1="0" x2="100" y1="${y(-26)}" y2="${y(-26)}" stroke="currentColor" stroke-width="0.7" stroke-dasharray="3 2" opacity="0.55"/>` : '';
  const scaleText = t('{count} titik · skala {min} s/d {max} dBm · terakhir {last} dBm', {
    count: values.length, min: formatNumber(lo, 2), max: formatNumber(hi, 2),
    last: formatNumber(values[values.length - 1], 2),
  }) + (key === 'rx_power' ? ` · ${t('garis putus-putus = ambang lemah -26 dBm')}` : '');
  return `<span class="rx-history"><svg viewBox="0 0 100 32" preserveAspectRatio="none" role="img" aria-label="${esc(label)}: ${esc(scaleText)}" style="width:220px;height:40px;vertical-align:middle">${thresholdLine}<polyline points="${points}" fill="none" stroke="currentColor" stroke-width="2"/></svg> <span class="mono">${esc(label)} ${esc(scaleText)}</span></span>`;
}

async function detail(idx, oltId) {
  const panel = $('#oltDetail'); const body = $('#oltDetailBody');
  if (!panel || !body) return;
  panel.hidden = false;
  body.innerHTML = `<p class="muted">${t('Memuat detail ONU…')}</p>`;
  panel.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  const r = await api(`/api/olt/${encodeURIComponent(idx)}?olt_id=${encodeURIComponent(oltId)}`);
  if (!r.ok) { body.innerHTML = `<p class="text-danger">${esc(r.error || t('Detail ONU gagal dimuat'))}</p>`; return; }
  const o = r.onu; const dev = r.device; const olt = r.olt || {};
  body.innerHTML = `
    <div class="row-wrap"><h2>${esc(o.name || 'ONU')}</h2>
      <span class="tag ${o.status === 'online' ? 'tag-on' : 'tag-warn'}">${esc(o.status)}</span>
      ${r.weak && !(r.rx_compare || o.rx_compare) ? `<span class="tag tag-off">${t('RX lemah')} (≤ ${esc(formatNumber(r.weak_threshold))} dBm)</span>` : ''}
      <button type="button" class="btn btn-ghost btn-sm" data-action="olt-detail-close">${t('Tutup')}</button></div>
    <div class="health-grid mb-12">
      <span>OLT <strong>${esc(olt.name || o.olt_name || '-')}</strong>${olt.host ? ` <span class="mono">${esc(olt.host)}:${esc(olt.port)}</span>` : ''}</span>
      <span>SN / MAC <strong class="mono">${esc(o.mac || '-')}</strong></span>
      <span>PON <strong>${o.pon_port || '-'}</strong></span>
      <span>RX <strong>${o.rx_power == null ? t('belum terbaca') : formatNumber(o.rx_power, 2) + ' dBm'}</strong></span>
      <span>TX <strong>${o.tx_power == null ? t('belum terbaca') : formatNumber(o.tx_power, 2) + ' dBm'}</strong></span>
      <span>${t('Jarak OLT')} <strong>${o.distance_m == null ? '-' : esc(o.distance_m) + ' m'}</strong></span>
      <span>${t('Terakhir terlihat')} <strong>${o.last_seen ? esc(formatDateTime(o.last_seen)) : '-'}</strong></span>
    </div>
    <div class="olt-rx-compare mb-12"><span class="section-label">${t('Perbandingan RX (Modem | OLT)')}</span>${rxCompareHtml(r.rx_compare || o.rx_compare, { fallbackOltRx: o.rx_power, unmatched: 'modem', full: true })}</div>
    ${dev ? `<div class="health-grid mb-12">
      <span>${t('Modem ACS')} <strong><a href="/devices/${encodeURIComponent(dev.id)}">${esc(dev.pppoe_username || dev.id)}</a></strong></span>
      <span>Model <strong>${esc(dev.model_name || '-')}</strong></span>
      <span>Serial <strong class="mono">${esc(dev.serial_number || '-')}</strong></span>
      <span>ACS <strong>${dev.online ? 'Online' : 'Offline'}</strong></span>
      <span>ODP <strong>${dev.odp_name ? esc(dev.odp_name) : `<a href="/devices/${encodeURIComponent(dev.id)}">${t('belum diisi — isi di detail modem')}</a>`}</strong></span>
      <span>${t('Jarak ODP')} <strong>${dev.odp_distance_m == null ? t('belum diisi') : esc(dev.odp_distance_m) + ' m'}</strong></span>
    </div>${dev.name_mismatch || dev.name_warning ? `<p class="text-danger"><strong>${esc(t('Nama OLT/PPPoE beda'))}:</strong> ${esc(dev.name_warning || t('Nama OLT {onu} dan PPPoE {pppoe} memang bisa beda karena databasenya terpisah; pasangan dinilai dari serial/MAC/PPPoE/manual.', { onu: o.name || '-', pppoe: dev.pppoe_username || '-' }))}</p>` : ''}` : `<p class="muted">${(r.rx_compare || o.rx_compare)?.ambiguous ? t('Pasangan ambigu — perlu mapping manual, tidak ditebak. Pilih modem yang benar di mapping manual di bawah.') : t('Belum cocok dengan modem ACS (MAC/serial tidak ditemukan).')}</p>`}
    ${(r.candidates || []).length ? `<div class="mb-12"><span class="section-label">${t('Calon pasangan dan alasannya')}</span><ul>${r.candidates.map((c) => `<li><strong>${esc(c.status)}</strong> · ${esc(c.basis)} · ${esc(c.device_id)} — ${esc(c.reason)}</li>`).join('')}</ul></div>` : `<p class="muted mb-12">${esc(r.candidate_reason || t('Tidak ada calon dari serial, MAC, PPPoE, atau nama inti; perlu mapping manual.'))}</p>`}
    <div class="row-wrap mb-12" style="align-items:flex-end;gap:10px">
      <label>${t('Mapping manual ke modem ACS')}${dev?.manual ? ` <span class="tag tag-info">${t('manual')}</span>` : dev?.match_basis ? ` <span class="tag tag-info">${esc(rxBasisText(dev.match_basis))}</span>` : ''}
        <input id="onuMapSearch" class="input-search" type="search" list="onuMapOptions" placeholder="${t('Ketik PPPoE / serial…')}" title="${t('Ketik PPPoE / serial / model modem…')}" value="${dev?.manual ? esc(dev.pppoe_username || dev.id) : ''}">
        <datalist id="onuMapOptions">${(r.device_options || []).map((d) => `<option value="${esc(d.pppoe_username || d.id)}" data-id="${esc(d.id)}">${esc(d.model_name || '')} ${esc(d.serial_number || '')}</option>`).join('')}</datalist>
      </label>
      <button type="button" class="btn btn-sm" data-action="olt-map-save" data-idx="${esc(o.idx)}" data-olt-id="${esc(o.olt_id)}">${t('Simpan mapping')}</button>
      ${dev ? `<button type="button" class="btn btn-ghost btn-sm btn-danger-ghost" data-action="olt-map-clear" data-idx="${esc(o.idx)}" data-olt-id="${esc(o.olt_id)}">${t('Lepas mapping')}</button>` : ''}
      <a class="btn btn-ghost btn-sm" href="/api/olt/${encodeURIComponent(o.idx)}/label-qr.svg?olt_id=${encodeURIComponent(o.olt_id)}" target="_blank" rel="noopener">${t('Label QR ONU')}</a>
    </div>
    <div class="row-wrap">${sparkline(r.history || [], 'rx_power', 'RX OLT')}${sparkline(r.history || [], 'tx_power', 'TX OLT')}</div>
    ${(r.history || []).length ? `<div class="table-wrap mt-12"><table class="fit-table"><thead><tr><th>${t('Waktu')}</th><th>Status</th><th>RX</th><th>TX</th><th>${t('Jarak OLT')}</th></tr></thead>
      <tbody>${r.history.slice(0, 20).map((h) => `<tr><td class="mono">${esc(formatDateTime(h.created_at))}</td><td>${esc(h.status || '-')}</td>
        <td class="mono">${h.rx_power == null ? t('belum terbaca') : formatNumber(h.rx_power, 2) + ' dBm'}</td>
        <td class="mono">${h.tx_power == null ? t('belum terbaca') : formatNumber(h.tx_power, 2) + ' dBm'}</td>
        <td class="mono">${h.distance_m == null ? '-' : esc(h.distance_m) + ' m'}</td></tr>`).join('')}</tbody></table></div>` : `<p class="muted mt-12">${t('Belum ada riwayat RX/TX/jarak untuk ONU ini. Riwayat tercatat sesudah polling berikutnya.')}</p>`}`;
}

export const oltActions = {
  'olt-poll-all': () => pollAll(),
  'olt-poll': () => pollAll(),
  'olt-test': () => pollAll(),
  'olt-poll-one': (el) => pollOne(el.dataset.id, el.dataset.name, 'poll'),
  'olt-test-one': (el) => pollOne(el.dataset.id, el.dataset.name, 'test'),
  'olt-add': () => openForm({}),
  'olt-edit': (el) => openForm({
    id: el.dataset.id, name: el.dataset.name, host: el.dataset.host, port: el.dataset.port,
    profile: el.dataset.profile, polling: el.dataset.polling, pollSecs: el.dataset.pollSecs,
    threshold: el.dataset.threshold, communitySet: el.dataset.communitySet === 'true',
  }),
  'olt-form-cancel': () => { const p = $('#oltFormPanel'); if (p) p.hidden = true; },
  'olt-save': (el) => saveOlt(el),
  'olt-delete': (el) => deleteOlt(el),
  'olt-detail': (el) => detail(el.dataset.idx, el.dataset.oltId),
  'olt-map-save': async (el) => {
    const input = $('#onuMapSearch'); const val = (input?.value || '').trim();
    const opt = [...document.querySelectorAll('#onuMapOptions option')]
      .find((x) => x.value === val || normalizeSearchKey(x.value) === normalizeSearchKey(val)
        || searchMatches(val, [x.value, x.textContent]));
    if (!opt) { toast(t('Pilih modem dari daftar dulu'), 'error'); return; }
    const r = await api(`/api/olt/${encodeURIComponent(el.dataset.idx)}/map`, { method: 'PUT', body: { olt_id: Number(el.dataset.oltId), device_id: opt.dataset.id } });
    if (r.ok) { toast(t('Mapping ONU tersimpan')); await refresh(); detail(el.dataset.idx, el.dataset.oltId); }
    else toast(r.error || t('Mapping gagal'), 'error');
  },
  'olt-map-clear': async (el) => {
    const r = await api(`/api/olt/${encodeURIComponent(el.dataset.idx)}/map`, { method: 'PUT', body: { olt_id: Number(el.dataset.oltId), device_id: null } });
    if (r.ok) { toast(t('Mapping dilepas dan pasangan otomatis ini dibatalkan')); await refresh(); detail(el.dataset.idx, el.dataset.oltId); }
    else toast(r.error || t('Lepas mapping gagal'), 'error');
  },
  'olt-detail-close': () => { const p = $('#oltDetail'); if (p) p.hidden = true; },
  'olt-filter-toggle': (el) => {
    const bar = $('#oltFilterBar');
    const open = bar?.classList.toggle('open');
    el.setAttribute('aria-expanded', open ? 'true' : 'false');
  },
  'olt-filter-reset': () => {
    Object.assign(state, { oltSearch: '', oltFilterOlt: '', oltPort: '', oltStatus: '', oltSort: 'rx_asc' });
    const set = (sel, v) => { const n = $(sel); if (n) n.value = v; };
    set('#oltSearch', ''); set('#oltFilterOlt', ''); set('#oltPort', '');
    set('#oltStatus', ''); set('#oltSort', 'rx_asc');
    $('#oltSort')?.dispatchEvent(new Event('change', { bubbles: true }));
  },
  'olt-page': (el) => applyOltFilter(oltPage + (Number(el.dataset.dir) || 0)),
  'olt-filter': () => applyOltFilter(1),
};

// Tabel ONU bisa ratusan baris: tampil 50 per halaman (saringan dan
// urutan tetap atas seluruh data, ekspor CSV tetap semua hasil saring).
const OLT_PAGE_SIZE = 50;
let oltPage = 1;

function applyOltFilter(page) {
    oltPage = Math.max(1, page || 1);
    const q = ($('#oltSearch')?.value || '').trim();
    const oltId = $('#oltFilterOlt')?.value || '';
    const port = $('#oltPort')?.value || '';
    const status = $('#oltStatus')?.value || '';
    const sort = $('#oltSort')?.value || 'rx_asc';
    Object.assign(state, { oltSearch: q, oltFilterOlt: oltId, oltPort: port, oltStatus: status, oltSort: sort });
    const tbody = $('#oltRows');
    const rows = [...document.querySelectorAll('[data-olt-row]')];
    const num = (row, key) => (row.dataset[key] === '' ? null : Number(row.dataset[key]));
    const optAsc = (a, b) => (a == null && b == null ? 0 : a == null ? 1 : b == null ? -1 : a - b);
    rows.sort((a, b) => {
      if (sort === 'tx_asc') return optAsc(num(a, 'tx'), num(b, 'tx'));
      if (sort === 'distance_desc') { const da = num(a, 'distance'); const db = num(b, 'distance'); return da == null && db == null ? 0 : da == null ? 1 : db == null ? -1 : db - da; }
      if (sort === 'name') return a.dataset.name.localeCompare(b.dataset.name);
      if (sort === 'pon') return Number(a.dataset.port) - Number(b.dataset.port) || optAsc(num(a, 'rx'), num(b, 'rx'));
      return optAsc(num(a, 'rx'), num(b, 'rx'));
    });
    const matched = rows.filter((row) => (!q || searchMatches(q, [row.dataset.search]))
      && (!oltId || row.dataset.oltId === oltId)
      && (!port || row.dataset.port === port)
      && (!status || (status === 'weak' ? row.dataset.weak === '1' : row.dataset.status === status)));
    const shown = matched.length;
    const totalPages = Math.max(1, Math.ceil(shown / OLT_PAGE_SIZE));
    if (oltPage > totalPages) oltPage = totalPages;
    const start = (oltPage - 1) * OLT_PAGE_SIZE;
    const pageRows = new Set(matched.slice(start, start + OLT_PAGE_SIZE));
    rows.forEach((row) => {
      row.hidden = !pageRows.has(row);
      tbody?.appendChild(row);
    });
    const count = $('#oltCount');
    if (count) count.textContent = `${shown} ONU`;
    const emptyRow = $('#oltEmptyRow');
    if (emptyRow) emptyRow.hidden = shown !== 0;
    const pager = $('#oltPager');
    if (pager) {
      pager.hidden = shown <= OLT_PAGE_SIZE;
      const info = $('#oltPagerInfo');
      if (info) info.textContent = shown
        ? t('Menampilkan {from}–{to} dari {total} ONU', {
          from: start + 1, to: start + pageRows.size, total: shown,
        }) : '';
      const pageInfo = $('#oltPageInfo');
      if (pageInfo) pageInfo.textContent = t('Halaman {page} dari {totalPages}', { page: oltPage, totalPages });
      const prev = $('#oltPagePrev');
      if (prev) prev.disabled = oltPage <= 1;
      const next = $('#oltPageNext');
      if (next) next.disabled = oltPage >= totalPages;
    }
    const exp = $('#oltExport');
    if (exp) {
      const exportQ = q.includes('@') ? q.split('@')[0] : q;
      const params = new URLSearchParams({ q: exportQ, port, status, sort, olt_id: oltId });
      exp.href = `/api/olt/export.csv?${params}`;
    }
}
