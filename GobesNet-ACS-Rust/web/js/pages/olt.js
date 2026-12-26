import { api, currentRenderSeq, renderStale} from '../core/api.js?v=0.3.34';
import { formatDateTime, formatNumber, t } from '../core/i18n.js?v=0.3.34';
import { state } from '../core/state.js?v=0.3.34';
import { esc, rxBasisText, rxCompareHtml, snapshotStampHtml } from '../core/utils.js?v=0.3.34';

// Kesegaran hidup: umur dihitung dari waktu sukses terakhir terhadap
// jam sekarang (bukan angka diam dari server), dan basi bila umur
// melewati jeda cek berkala OLT itu sendiri.
function oltAgeSecs(olt, now = Date.now()) {
  if (olt.last_success_at) {
    const ms = new Date(olt.last_success_at).getTime();
    if (Number.isFinite(ms)) return Math.max(0, Math.floor((now - ms) / 1000));
  }
  return olt.cache_age_secs == null ? null : Math.max(0, Math.floor(Number(olt.cache_age_secs)));
}

function relativeAge(secs) {
  if (secs < 60) return t('{n} detik lalu', { n: secs });
  if (secs < 3600) {
    const m = Math.floor(secs / 60); const rest = secs % 60;
    return rest ? t('{m} menit {s} detik lalu', { m, s: rest }) : t('{m} menit lalu', { m });
  }
  if (secs < 86400) {
    const h = Math.floor(secs / 3600); const m = Math.floor((secs % 3600) / 60);
    return m ? t('{h} jam {m} menit lalu', { h, m }) : t('{h} jam lalu', { h });
  }
  const d = Math.floor(secs / 86400); const h = Math.floor((secs % 86400) / 3600);
  return h ? t('{d} hari {h} jam lalu', { d, h }) : t('{d} hari lalu', { d });
}

// Satu-satunya clamp jeda cek OLT di UI (60-86400, bawaan 300),
// sama dengan server: kartu, form edit, dan kesegaran tidak beda angka.
function oltPollSecs(olt) {
  const n = Number(olt?.poll_secs);
  return Number.isFinite(n) && n > 0 ? Math.min(86400, Math.max(60, Math.round(n))) : 300;
}

function oltStale(olt, now = Date.now()) {
  // Label BASI satu definisi dengan server/rx_compare: segar sampai
  // max(15 menit, 2x jeda cek). Jadwal polling jatuh tempo lebih
  // dulu bukan berarti data sudah basi.
  const age = oltAgeSecs(olt, now);
  return age === null || age > Math.max(900, 2 * oltPollSecs(olt)) || Boolean(olt.last_error && olt.last_poll_at && olt.last_poll_at > (olt.last_success_at || ''));
}

function cacheAge(olt, now = Date.now()) {
  const age = oltAgeSecs(olt, now);
  if (olt.last_success_at && new Date(olt.last_success_at).getTime() > now + 5000) return `${t('kesegaran data')}: ${t('waktu data di masa depan, cek jam')} · ${t('BASI, cek lagi')}`;
  if (olt.polling_enabled === false) return `${t('kesegaran data')}: ${age===null?t('data OLT belum pernah terbaca'):relativeAge(age)} · ${t('cek berkala mati')}`;
  if (age === null) return `${t('kesegaran data')}: ${t('data OLT belum pernah terbaca')} · ${t('BASI, cek lagi')}`;
  return `${t('kesegaran data')}: ${relativeAge(age)} · ${t('cek tiap {n} detik', { n: oltPollSecs(olt) })} · ${olt.last_error && olt.last_poll_at > (olt.last_success_at || '') ? t('BASI — cek terakhir gagal, periksa ruang disk server') : oltStale(olt, now) ? t('BASI, cek lagi') : t('segar')}`;
}

// Skor kondisi PON, rumus sama persis dengan server (pon_health_score):
// 70% porsi online + 30% porsi online yang sinyalnya tidak lemah;
// hampir penuh (>=90% kapasitas) maks 89, penuh (>=100%) maks 74.
function ponHealthScore(total, online, onlineWeak, capacity) {
  if (!total) return null;
  const base = (online / total) * 70 + ((online - onlineWeak) / total) * 30;
  const cap = capacity > 0 && total >= capacity ? 74
    : capacity > 0 && total * 100 >= capacity * 90 ? 89 : 100;
  return Math.round(Math.min(base, cap));
}

const PON_SCORE_HELP = 'Skor kondisi PON = 70% porsi modem online + 30% porsi modem online yang sinyalnya tidak lemah. Kapasitas patokan EPON 1:64 per PON: hampir penuh (90% atau lebih) skor dibatasi maks 89, penuh (64/64 atau lebih) maks 74, jadi PON penuh tidak pernah 100/Baik walau semua modem online.';

function headerFreshness(olts, now = Date.now()) {
  if (!olts.length) return t('belum ada OLT');
  const stale = olts.filter((o) => o.polling_enabled !== false && oltStale(o, now));
  const manual = olts.filter((o) => o.polling_enabled === false);
  const ages = olts.map((o) => oltAgeSecs(o, now)).filter((a) => a !== null);
  const oldest = ages.length ? Math.max(...ages) : null;
  const base = oldest === null
    ? t('data OLT belum pernah terbaca')
    : t('data OLT tertua {age}', { age: relativeAge(oldest) });
  const parts = [base];
  if (stale.length) parts.push(t('{n} dari {total} OLT basi', { n: stale.length, total: olts.length }));
  if (manual.length) parts.push(t('{n} OLT manual (cek berkala mati), data bisa basi', { n: manual.length }));
  if (!stale.length && !manual.length) parts.push(t('semua OLT aktif segar'));
  return parts.join(' · ');
}

let oltFreshnessTimer = null;
function bindOltFreshness(view, olts) {
  if (oltFreshnessTimer) clearInterval(oltFreshnessTimer);
  const tick = () => {
    if (!view.isConnected || state.page !== 'olt') {
      clearInterval(oltFreshnessTimer); oltFreshnessTimer = null; return;
    }
    const now = Date.now();
    view.querySelectorAll('[data-olt-freshness]').forEach((el) => {
      const olt = olts.find((o) => String(o.id) === el.dataset.oltFreshness);
      if (olt) {
        el.textContent = cacheAge(olt, now);
        el.classList.toggle('is-stale', olt.polling_enabled === false || oltStale(olt, now));
      }
    });
    const head = view.querySelector('[data-olt-header-freshness]');
    if (head) head.textContent = headerFreshness(olts, now);
    // Polling berkala jatuh tempo + kelonggaran walk SNMP lewat:
    // muat ulang halaman sekali agar daftar tidak menampilkan
    // snapshot lama berlabel BASI padahal data baru sudah masuk
    // (detail ONU fetch segar, daftar lama tertinggal).
    const due = olts.some((o) => o.polling_enabled !== false
      && (oltAgeSecs(o, now) ?? 0) >= oltPollSecs(o) + 60);
    if (due && !document.hidden && !view.querySelector('#oltDetail:not([hidden])')) {
      clearInterval(oltFreshnessTimer); oltFreshnessTimer = null;
      renderOlt(view).catch(() => {});
    }
  };
  oltFreshnessTimer = setInterval(tick, 1000);
}


// Jam histori vs jam detail: histori RX/TX hanya dicatat bila status
// berubah, RX/TX berubah >= 0,5 dB, atau sampel terakhir sudah lebih
// dari 5 menit. Jadi baris histori teratas bisa lebih lama daripada
// "Terakhir terlihat"/sukses polling terakhir di detail. Itu harus
// dilabeli jelas, bukan dibiarkan terlihat seperti data basi/beda.
export function oltHistoryLagNote(detailSeenText, historyLatestText) {
  const detail = String(detailSeenText || '').trim();
  const history = String(historyLatestText || '').trim();
  if (!history) {
    return t('Histori sinyal belum ada sampelnya; sampel pertama tercatat sesudah polling berikutnya. Jam detail di atas adalah bacaan polling sukses terakhir.');
  }
  if (!detail || detail === history) return '';
  return t('Catatan jam: histori teratas {history}, sedangkan detail terakhir terlihat {detail}. Histori hanya dicatat bila status berubah, sinyal RX/TX berubah 0,5 dB atau lebih, atau sampel terakhir sudah lebih dari 5 menit; jadi histori bisa tertinggal dari detail. Nilai detail adalah bacaan polling sukses terakhir, bukan data basi.',
    { history, detail });
}

function annotateOltHistoryLag(body) {
  if (!body || body.querySelector('[data-olt-history-note]')) return;
  const table = body.querySelector('table.fit-table');
  const historyLatest = table?.querySelector('tbody tr td')?.textContent || '';
  let detailSeen = '';
  body.querySelectorAll('.health-grid span').forEach((span) => {
    const text = span.textContent || '';
    if (/^(Terakhir terlihat|Last seen)\b/.test(text.trim())) {
      detailSeen = span.querySelector('strong')?.textContent || '';
    }
  });
  // Belum ada tabel histori dan detail belum termuat: tunggu render
  // berikutnya; catatan kosong tidak disisipkan.
  if (!table && !detailSeen) return;
  const note = oltHistoryLagNote(detailSeen, historyLatest);
  if (!note) return;
  const el = document.createElement('p');
  el.className = 'muted mt-12';
  el.dataset.oltHistoryNote = '1';
  el.textContent = note;
  const wrap = table?.closest('.table-wrap');
  if (wrap) wrap.before(el); else body.appendChild(el);
}


function oltText(value) {
  const text = String(value ?? '').trim();
  return !text || /^(null|undefined|-)$/i.test(text) ? t('belum terbaca') : String(value);
}

function ponCard(p) {
  const capacity = Number(p.capacity) > 0 ? Number(p.capacity) : 64;
  const capacityPct = Math.round((p.total / capacity) * 100);
  const capacityLabel = p.total >= capacity ? t('Penuh') : p.total * 100 >= capacity * 90 ? t('Hampir penuh') : '';
  return `<div class="pon-card ${p.offline || capacityLabel ? 'pon-warn' : ''}">
    <div class="pon-card-head"><strong>PON ${p.port}</strong><span>${esc(formatNumber(p.online))}/${esc(formatNumber(p.total))} online${p.weak ? ` · ${esc(formatNumber(p.weak))} ${t('lemah (bacaan OLT)')}` : ''}</span></div>
    <div class="pon-card-row"><span>${t('Kondisi jalur (PON)')}</span><strong title="${esc(t(PON_SCORE_HELP))}">${p.health_score == null ? t('belum terbaca') : esc(formatNumber(p.health_score)) + '/100 · ' + (p.health_score >= 90 ? t('Baik') : p.health_score >= 75 ? t('Sedang') : t('Perlu cek'))}</strong></div>
    <div class="pon-card-row"><span>${t('Kapasitas jalur (PON)')}</span><strong>${esc(formatNumber(p.total))}/${esc(formatNumber(capacity))} ONU · ${esc(formatNumber(capacityPct))}%${capacityLabel ? ` · ${capacityLabel}` : ''}</strong></div>
    <div class="pon-card-row"><span>${t('Rata-rata sinyal RX (bacaan OLT)')}</span><strong>${p.avg_rx == null ? t('belum terbaca') : formatNumber(p.avg_rx, 2) + ' dBm'}</strong></div>
    <div class="pon-card-row"><span>${t('Sinyal terlemah (bacaan OLT)')}</span><strong>${p.weakest_rx == null ? t('belum terbaca') : `${esc(oltText(p.weakest_name))} ${formatNumber(p.weakest_rx, 2)} dBm`}</strong></div>
    <div class="pon-card-row"><span>${t('Jarak terjauh')}</span><strong>${p.farthest_distance_m == null ? t('belum terbaca') : `${esc(oltText(p.farthest_name))} ${esc(formatNumber(p.farthest_distance_m))} m`}</strong></div>
  </div>`;
}

function oltCard(olt, canPoll, isAdmin) {
  const ponCards = (olt.pon || []).map(ponCard).join('');
  return `
  <article class="panel olt-card">
    <div class="panel-head"><div>
      <h2>${esc(olt.name)}</h2>
      <p class="mono">${esc(olt.host)}:${esc(olt.port)} · ${esc(olt.profile)}</p>
    </div>
    <span class="tag ${olt.polling_now ? 'tag-info' : olt.polling_enabled ? 'tag-on' : 'tag-warn is-manual'}">${olt.polling_now ? t('Sedang mengecek OLT…') : olt.polling_enabled ? t('Cek berkala aktif') : t('Manual · cek berkala mati, data bisa basi')}</span></div>
    <div class="panel-body">
      <div class="health-grid mb-12">
        <span>${t('Total modem (ONU)')} <strong>${olt.total || 0}</strong></span>
        <span>Online <strong>${olt.online || 0}</strong></span>
        <span>Offline <strong>${olt.offline || 0}</strong></span>
        <span>${t('Sinyal lemah (bacaan OLT)')} (≤ ${esc(olt.rx_weak_threshold)} dBm) <strong>${olt.weak || 0}</strong></span>
      </div>
      ${ponCards ? `<div class="pon-grid mb-12">${ponCards}</div>` : `<p class="muted mb-12">${t('Ringkasan per jalur (PON) belum terbaca. Klik Cek ulang untuk membaca lagi dari OLT.')}</p>`}
      <div class="health-grid mb-12">
        <span>${t('Kunci baca OLT (community)')} <strong>${olt.community_set ? t('tersimpan (tersamar)') : t('belum diisi')}</strong></span>
        <span>${t('Jeda cek berkala')} <strong>${oltPollSecs(olt)} ${t('detik')}</strong></span>
        <span>${t('Terakhir dicek')} <strong>${olt.last_poll_at ? esc(formatDateTime(olt.last_poll_at)) : t('belum pernah')}</strong></span>
        <span>${t('Sukses terakhir')} <strong>${olt.last_success_at ? esc(formatDateTime(olt.last_success_at)) : t('belum pernah')}</strong></span>
        <span class="olt-freshness${olt.polling_enabled === false || oltStale(olt) ? ' is-stale' : ''}" data-olt-freshness="${olt.id}">${esc(cacheAge(olt))}</span>
      </div>
      ${olt.last_error ? `<p class="text-danger">${t('Kesalahan cek terakhir')}: ${esc(olt.last_error)}</p>` : ''}
      ${!olt.community_set ? `<p class="muted">${t('Kunci baca OLT belum diisi. Klik Edit (admin), isi kuncinya, lalu Tes koneksi.')}</p>` : ''}
      <div class="row-wrap">
        ${canPoll ? `<button type="button" class="btn btn-sm" data-action="olt-poll-one" data-olt-poll-btn data-id="${olt.id}" data-name="${esc(olt.name)}">${t('Cek ulang')}</button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="olt-test-one" data-olt-poll-btn data-id="${olt.id}" data-name="${esc(olt.name)}">${t('Tes koneksi')}</button>` : ''}
        ${isAdmin ? `<button type="button" class="btn btn-ghost btn-sm" data-action="olt-edit"
          data-id="${olt.id}" data-name="${esc(olt.name)}" data-host="${esc(olt.host)}" data-port="${esc(olt.port)}"
          data-profile="${esc(olt.profile)}" data-polling="${olt.polling_enabled ? 'true' : 'false'}"
          data-poll-secs="${oltPollSecs(olt)}" data-threshold="${esc(olt.rx_weak_threshold)}"
          data-community-set="${olt.community_set ? 'true' : 'false'}">${t('Edit')}</button>
        <button type="button" class="btn btn-ghost btn-sm btn-danger-ghost" aria-label="${t('Hapus OLT {label}', { label: esc(olt.name) })}" data-action="olt-delete" data-id="${olt.id}" data-name="${esc(olt.name)}">${t('Hapus')}</button>` : ''}
      </div>
    </div>
  </article>`;
}

function oltForm() {
  return `
  <section id="oltFormPanel" class="panel mb-12" hidden><div class="panel-body">
    <h2 id="oltFormTitle">${t('Tambah OLT')}</h2>
    <input id="oltFormId" type="hidden" value="">
    <div class="form-grid">
      <div class="field"><label for="oltFormName">${t('Nama OLT')}</label>
        <input id="oltFormName" maxlength="80" placeholder="${t('mis. OLT Utama / OLT Cabang')}"></div>
      <div class="field"><label for="oltFormHost">${t('Alamat OLT (host/IP)')}</label>
        <input id="oltFormHost" class="mono" placeholder="10.243.48.8"></div>
      <div class="field"><label for="oltFormPort">${t('Port SNMP (UDP, biasanya 161)')}</label>
        <input id="oltFormPort" class="mono" type="number" min="1" max="65535" value="161"></div>
      <div class="field"><label for="oltFormCommunity">${t('Kunci baca OLT (community SNMP)')}</label>
        <input id="oltFormCommunity" class="mono" type="password" autocomplete="new-password" value="" placeholder="${t('Belum diisi')}"></div>
      <div class="field"><label for="oltFormProfile">${t('Jenis OLT (profil)')}</label>
        <select id="oltFormProfile">
          <option value="HSGQ_E04ID_50224">HSGQ_E04ID_50224 (HSGQ-E04ID EPON 4 PON)</option>
          <option value="generic">${t('Umum (cara baca HSGQ yang sama)')}</option>
        </select></div>
      <div class="field"><label for="oltFormPolling">${t('Cek berkala otomatis')}</label>
        <select id="oltFormPolling">
          <option value="false">${t('Nonaktif')}</option>
          <option value="true">${t('Aktif')}</option>
        </select></div>
      <div class="field"><label for="oltFormPollSecs">${t('Jeda antar cek (detik)')}</label>
        <input id="oltFormPollSecs" class="mono" type="number" min="60" max="86400" value="300"></div>
      <div class="field"><label for="oltFormThreshold">${t('Batas sinyal lemah (RX, dBm)')}</label>
        <input id="oltFormThreshold" class="mono" type="number" min="-45" max="0" step="0.1" value="-24">
        <p class="field-hint">${t('Samakan dengan ambang sinyal lemah di Dasbor supaya angka SmartOLT dan Dasbor tidak beda.')}</p></div>
    </div>
    <p class="muted">${t('Community tersamar dan tidak pernah ditampilkan lagi; kosong saat edit berarti dipertahankan. Dari STB ACS mungkin perlu izin sumber ACS di MikroTik UDP 161 ke OLT.')}</p>
    <div class="row-wrap">
      <button type="button" class="btn btn-sm" data-action="olt-save">${t('Simpan OLT')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="olt-form-cancel">${t('Batal')}</button>
    </div>
    <div id="oltFormRes" class="result-text"></div>
  </div></section>`;
}

// Satu definisi label cara cocok (core/utils.js) untuk semua permukaan.
const matchBasisLabel = (basis) => rxBasisText(basis);

export async function renderOlt(view) {
  const seq = currentRenderSeq();
  const loadedAt = Date.now();
  const d = await api('/api/olt', { timeoutMs: 15000 });
  if (renderStale(seq)) return;
  // Error server jangan dirender seolah belum ada OLT/ONU.
  if (!d || d.ok === false) throw new Error(d?.error || t('Data SmartOLT gagal dimuat dari server.'));
  const olts = d.olts || [];
  const items = d.items || [];
  const canPoll = state.role === 'admin' || state.role === 'teknisi';
  const isAdmin = state.role === 'admin';
  const rows = items.map((o) => `
    <tr data-olt-row data-olt-id="${o.olt_id}" data-search="${esc(`${o.olt_name} ${o.name} ${o.mac} ${o.pppoe_username || ''} ${o.odp_name || ''} pon${o.pon_port} ${o.status}`.toLowerCase())}"
      data-port="${o.pon_port}" data-status="${esc(o.status)}" data-weak="${o.weak ? '1' : '0'}"
      data-rx="${o.rx_power == null ? '' : o.rx_power}" data-tx="${o.tx_power == null ? '' : o.tx_power}"
      data-distance="${o.distance_m == null ? '' : o.distance_m}" data-name="${esc((o.name || '').toLowerCase())}">
      <td data-label="OLT" class="olt-cell-wrap">${esc(oltText(o.olt_name))}</td>
      <td data-label="${t('Nama')}" class="olt-cell-name"><strong>${esc(oltText(o.name))}</strong></td>
      <td data-label="SN / MAC" class="mono olt-cell-mac">${esc(oltText(o.mac))}</td>
      <td data-label="${t('Jalur (PON)')}" class="olt-cell-nowrap">${o.pon_port ? `PON ${o.pon_port}` : t('PON belum terbaca')}</td>
      <td data-label="Status"><span class="olt-status-tags"><span class="tag ${o.status === 'online' ? 'tag-on' : 'tag-warn'}">${esc(o.status)}</span>${o.weak && !o.rx_compare ? `<span class="tag tag-off" title="${t('Sinyal lemah dari bacaan OLT saja')}">${t('Lemah (OLT)')}</span>` : ''}</span></td>
      <td data-label="${t('Sinyal masuk RX (Modem | OLT)')}" class="olt-cell-rx">${rxCompareHtml(o.rx_compare, { fallbackOltRx: o.rx_power, unmatched: 'modem' })}</td>
      <td data-label="${t('Sinyal keluar (TX)')}" class="mono olt-cell-nowrap">${o.tx_power == null ? t('belum terbaca') : formatNumber(o.tx_power, 2) + ' dBm'}</td>
      <td data-label="${t('Jarak OLT')}" class="mono olt-cell-nowrap">${o.distance_m == null ? t('belum terbaca') : esc(formatNumber(o.distance_m)) + ' m'}</td>
      <td data-label="${t('Akun modem di ACS')}" class="olt-cell-wrap">${o.device_id ? `<a href="/devices/${encodeURIComponent(o.device_id)}">${esc(o.pppoe_username || o.device_id)}</a>${matchBasisLabel(o.match_basis) ? ` <span class="muted">(${esc(matchBasisLabel(o.match_basis))})</span>` : ''}${o.name_mismatch ? ` <span class="tag tag-warn" title="${esc(o.name_warning || t('Peringatan: nama OLT {onu} tidak sama dengan PPPoE {pppoe}. Cocoknya bukan dari nama yang sama; periksa MAC/serial/mapping manual sebelum menganggap ini pelanggan yang sama.', { onu: o.name || '-', pppoe: o.pppoe_username || '-' }))}">${t('nama OLT/PPPoE beda')}</span>` : ''}` : o.rx_compare?.ambiguous ? `<span class="tag tag-warn">${t('pasangan ambigu — perlu mapping manual')}</span>` : `<span class="muted">${t('belum cocok')}</span>${o.candidate_reason ? `<br><small class="muted">${esc(o.candidate_reason)}</small>` : ''}`}</td>
      <td data-label="ODP" class="olt-cell-wrap">${o.odp_name ? `${esc(o.odp_name)}${o.odp_distance_m != null ? ` · ${esc(o.odp_distance_m)} m` : ''}` : o.device_id ? `<a href="/devices/${encodeURIComponent(o.device_id)}" title="${t('Isi nama/jarak ODP di detail modem')}">${t('belum diisi')}</a>` : `<span class="muted">${t('belum cocok')}</span>${o.candidate_reason ? `<br><small class="muted">${esc(o.candidate_reason)}</small>` : ''}`}</td>
      <td data-label="" class="olt-cell-action"><button type="button" class="btn btn-ghost btn-sm" data-action="olt-detail" data-idx="${esc(o.idx)}" data-olt-id="${o.olt_id}">${t('Detail')}</button></td>
    </tr>`).join('');
  view.innerHTML = `
  <div class="page">
    <header class="page-header"><div class="page-header-copy">
      <h1>SmartOLT</h1>
      <p>${olts.length} OLT · ${t('gabungan semua OLT')}: ${t('Total modem (ONU)')} ${d.total || 0} · Online ${d.online || 0}
      · Offline ${d.offline || 0} · ${t('Sinyal lemah (bacaan OLT)')} ${d.weak || 0} (${t('bisa beda dari Dasbor yang memakai laporan modem')})
      · ${t('sukses terakhir (OLT tertua)')} ${(d.oldest_success_at || d.last_success_at) ? esc(formatDateTime(d.oldest_success_at || d.last_success_at)) : t('belum pernah')}
      · <span data-olt-header-freshness>${esc(headerFreshness(olts))}</span></p>
    </div>
    <div class="row-wrap">
      ${canPoll && olts.length ? `<button type="button" class="btn btn-sm" data-action="olt-poll-all" data-olt-poll-btn>${t('Cek ulang semua OLT')}</button>` : ''}
      ${isAdmin ? `<button type="button" class="btn btn-ghost btn-sm" data-action="olt-add">${t('Tambah OLT')}</button>
      <a id="oltExport" class="btn btn-ghost btn-sm" href="/api/olt/export.csv" download>${t('Unduh daftar modem (CSV)')}</a>` : ''}
    </div>
    </header>
    <p class="snapshot-stamp-line">${snapshotStampHtml(d.generated_at ?? d.snapshot_at ?? loadedAt, { manual: state.autoPollOn === false })}${d.generated_at == null && d.snapshot_at == null ? ` <span class="muted">${t('(jam halaman dimuat; jam sukses polling OLT ada di keterangan di atas)')}</span>` : ''}</p>
      <p class="page-help">${t('Cara pakai: klik Cek ulang semua OLT untuk data terbaru. ONU adalah modem pelanggan, PON adalah jalur/port di OLT, RX adalah sinyal yang masuk ke modem. Kolom RX menampilkan bacaan modem dan bacaan OLT berdampingan beserta jam datanya (WIB); selisih lebih dari 1 dB ditandai perlu cek mapping/konektor. Klik Detail pada baris modem untuk riwayat sinyal dan jaraknya.')}</p>
      <p class="page-help">${t(PON_SCORE_HELP)}</p>
      <p class="page-help">${t('Jam histori detail ONU bisa tertinggal dari jam terakhir terlihat: histori hanya dicatat bila status berubah, sinyal berubah 0,5 dB atau lebih, atau sampel terakhir sudah lebih dari 5 menit. Detail selalu bacaan polling sukses terakhir.')}</p>
    <div id="oltRes" class="result-text"></div>
    ${(() => { const seen = {}; const dup = []; for (const o of olts) { const k = `${o.host}:${o.port}`; if (seen[k]) dup.push(k); seen[k] = o; } const noComm = olts.filter((o) => dup.includes(`${o.host}:${o.port}`) && !o.community_set); return dup.length ? `<p class="text-danger">${t('Peringatan duplikat OLT')}: ${esc([...new Set(dup)].join(', '))} ${t('terdaftar lebih dari sekali')}${noComm.length ? `, ${esc(noComm.map((o) => o.name).join(', '))} ${t('tanpa kunci baca')}` : ''}. ${t('Hapus duplikat secara manual bila tidak dipakai.')}</p>` : ''; })()}
    ${items.length && olts.length > 1 ? `<p class="muted mb-12">${t('Ringkasan gabungan semua OLT per jalur (PON):')}</p><div class="pon-grid pon-grid-all mb-12">${[1,2,3,4].map((port) => { const it = items.filter((o) => o.pon_port === port); const rxs = it.filter((o) => o.rx_power != null); const avg = rxs.length ? rxs.reduce((a,o)=>a+Number(o.rx_power),0)/rxs.length : null; const weak = rxs.slice().sort((a,b)=>a.rx_power-b.rx_power)[0]; const far = it.filter((o)=>o.distance_m!=null).sort((a,b)=>b.distance_m-a.distance_m)[0]; return ponCard({ port, health_score: ponHealthScore(it.length, it.filter((o)=>o.status==='online').length, it.filter((o)=>o.status==='online' && o.weak).length, 64 * olts.length), capacity: 64 * olts.length, total: it.length, online: it.filter((o)=>o.status==='online').length, offline: it.filter((o)=>o.status!=='online').length, weak: it.filter((o)=>o.weak).length, avg_rx: avg, weakest_name: weak?.name, weakest_rx: weak?.rx_power, farthest_name: far?.name, farthest_distance_m: far?.distance_m }); }).join('')}</div>` : ''}
    ${items.length ? `<p class="olt-diff-note">${t('Rekonsiliasi OLT–ACS')}: ACS <strong>${d.reconciliation?.acs_total ?? d.acs_total ?? '-'}</strong> ${t('modem')} · OLT <strong>${d.reconciliation?.onu_total ?? d.total ?? 0}</strong> ONU · ${d.reconciliation?.matched_pairs ?? d.matched_onu ?? 0} ${t('cocok')} · ${d.reconciliation?.ambiguous_onu ?? 0} ${t('ambigu')} · ${d.reconciliation?.unmatched_onu ?? d.unmatched_onu ?? 0} ONU ${t('belum cocok')} · ${d.reconciliation?.unmatched_devices ?? 0} ${t('modem belum cocok')} · ${t('selisih ONU−ACS')} ${d.reconciliation?.difference_onu_minus_acs ?? 0}. ${esc(d.reconciliation?.explanation || '')} ${t('Urutan cocok: serial, MAC, MAC beda satu angka terakhir, PPPoE persis, lalu nama inti unik; ambigu wajib mapping manual. Nama OLT dan PPPoE memang bisa beda karena databasenya terpisah.')}</p>` : ''}
    ${isAdmin ? oltForm() : ''}
    ${olts.length ? `<div class="olt-cards mb-12">${olts.map((olt) => oltCard(olt, canPoll, isAdmin)).join('')}</div>`
      : `<section class="panel mb-12"><div class="panel-body"><p class="empty-state">${isAdmin
          ? t('Belum ada OLT. Klik Tambah OLT, isi alamat OLT + kunci baca (community), lalu Tes koneksi.')
          : t('Belum ada OLT. Minta admin menambahkan OLT di menu SmartOLT.')}</p></div></section>`}
    <section class="panel"><div class="panel-body">
      <div class="olt-filter-bar mb-12" id="oltFilterBar"><button type="button" class="btn btn-ghost btn-sm olt-filter-toggle" data-action="olt-filter-toggle" aria-expanded="false">${t('Filter')}</button>
        <input id="oltSearch" class="input-search" type="search" aria-label="${t('Cari modem di SmartOLT')}" value="${esc(state.oltSearch)}" placeholder="${t('Cari ONU…')}" title="${t('Cari nama modem / akun internet / MAC / ODP…')}" data-input="olt-filter">
        <select id="oltFilterOlt" class="input-compact" aria-label="${t('Pilih OLT')}" data-change="olt-filter">
          <option value="">${t('Semua OLT')}</option>
          ${olts.map((olt) => `<option value="${olt.id}" ${String(state.oltFilterOlt) === String(olt.id) ? 'selected' : ''}>${esc(olt.name)}</option>`).join('')}
        </select>
        <select id="oltPort" class="input-compact" aria-label="${t('Pilih jalur (PON)')}" data-change="olt-filter">
          ${['', '1', '2', '3', '4'].map((v) => `<option value="${v}" ${state.oltPort === v ? 'selected' : ''}>${v ? 'PON ' + v : t('Semua jalur (PON)')}</option>`).join('')}
        </select>
        <select id="oltStatus" class="input-compact" aria-label="${t('Pilih status ONU')}" data-change="olt-filter">
          ${[['', t('Semua status')], ['online', 'Online'], ['offline', 'Offline'], ['weak', t('Sinyal lemah (bacaan OLT)')]].map(([v, l]) => `<option value="${v}" ${state.oltStatus === v ? 'selected' : ''}>${l}</option>`).join('')}
        </select>
        <select id="oltSort" class="input-compact" aria-label="${t('Urutkan daftar ONU')}" data-change="olt-filter">
          <option value="rx_asc" ${state.oltSort === 'rx_asc' ? 'selected' : ''}>${t('Urut sinyal terlemah (RX)')}</option>
          <option value="tx_asc" ${state.oltSort === 'tx_asc' ? 'selected' : ''}>${t('Urut sinyal keluar terendah (TX)')}</option>
          <option value="distance_desc" ${state.oltSort === 'distance_desc' ? 'selected' : ''}>${t('Urut jarak terjauh')}</option>
          <option value="name" ${state.oltSort === 'name' ? 'selected' : ''}>${t('Urut nama')}</option>
          <option value="pon" ${state.oltSort === 'pon' ? 'selected' : ''}>${t('Urut jalur (PON)')}</option>
        </select>
        <button type="button" class="btn btn-ghost btn-sm" data-action="olt-filter-reset">${t('Hapus saringan')}</button>
        <span id="oltCount" class="muted olt-count">${items.length} ONU</span>
      </div>
      ${items.length ? `<div class="table-wrap olt-table-wrap"><table class="olt-table"><thead><tr><th>OLT</th><th>${t('Nama')}</th><th>SN / MAC</th><th>${t('Jalur (PON)')}</th><th>Status</th><th>${t('Sinyal masuk RX (Modem | OLT)')}</th><th>${t('Sinyal keluar (TX)')}</th><th>${t('Jarak OLT')}</th><th>${t('Akun modem di ACS')}</th><th>ODP</th><th></th></tr></thead><tbody id="oltRows">${rows}<tr id="oltEmptyRow" hidden><td colspan="11" class="empty-state">${t('Tidak ada modem yang cocok dengan saringan ini. Ubah pencarian atau klik Hapus saringan.')}</td></tr></tbody></table></div>
      <div class="olt-pager row-between gap-top" id="oltPager" hidden>
        <span class="muted fs-115" id="oltPagerInfo"></span>
        <span class="row-wrap">
          <button type="button" class="btn btn-ghost btn-sm" data-action="olt-page" data-dir="-1" id="oltPagePrev">${t('Sebelumnya')}</button>
          <span class="muted fs-115" id="oltPageInfo"></span>
          <button type="button" class="btn btn-ghost btn-sm" data-action="olt-page" data-dir="1" id="oltPageNext">${t('Berikutnya')}</button>
        </span>
      </div>`
        : `<p class="empty-state">${t('Data modem dari OLT belum terbaca. Isi kunci baca (community) tiap OLT, aktifkan cek berkala, lalu klik Cek ulang.')}</p>`}
    </div></section>
    <div id="oltDetail" class="olt-detail-overlay" hidden>
      <section class="panel olt-detail-drawer" role="dialog" aria-modal="true" aria-label="${t('Detail ONU')}">
        <button type="button" class="olt-detail-close" data-action="olt-detail-close" aria-label="${t('Tutup')}">&times;</button>
        <div class="panel-body olt-detail-body" id="oltDetailBody"></div>
      </section>
    </div>
  </div>`;
  // Detail ONU tampil sebagai drawer overlay di posisi pengguna (kanan di
  // desktop, lembar bawah di HP), bukan panel di bawah 229 baris tabel.
  // Isi #oltDetailBody tetap dirender actions/olt.js apa adanya
  // (mapping manual, histori RX/TX, label QR); di sini hanya wadahnya.
  const detailOverlay = view.querySelector('#oltDetail');
  if (detailOverlay) {
    // actions/olt.js memanggil scrollIntoView() sesudah membuka detail;
    // untuk overlay fixed itu bisa menyeret halaman dari posisi pengguna,
    // jadi dinetralkan khusus elemen ini. Posisi scroll tabel tidak berubah.
    detailOverlay.scrollIntoView = () => {};
    // Klik area gelap di luar drawer menutup; klik di dalam drawer tidak.
    detailOverlay.addEventListener('click', (event) => {
      if (event.target === detailOverlay) detailOverlay.hidden = true;
    });
    // Fokus pindah ke tombol X saat drawer dibuka (termasuk dibuka ulang
    // sesudah simpan/lepas mapping) dan kembali ke tombol Detail asal
    // saat ditutup, tanpa menggeser halaman.
    let detailOpener = null;
    new MutationObserver(() => {
      if (!detailOverlay.hidden) {
        const active = document.activeElement;
        if (active && active !== document.body && !detailOverlay.contains(active)) detailOpener = active;
        detailOverlay.querySelector('.olt-detail-close')?.focus({ preventScroll: true });
      } else if (detailOpener?.isConnected) {
        detailOpener.focus({ preventScroll: true });
        detailOpener = null;
      }
    }).observe(detailOverlay, { attributes: true, attributeFilter: ['hidden'] });
    // Isi detail dirender actions/olt.js; beri label jam histori di
    // sini (wadah drawer milik halaman ini) setiap isi berganti.
    const detailBody = detailOverlay.querySelector('#oltDetailBody');
    if (detailBody) {
      new MutationObserver(() => annotateOltHistoryLag(detailBody))
        .observe(detailBody, { childList: true });
      annotateOltHistoryLag(detailBody);
    }
  }
  bindOltDetailEscape();
  bindOltFreshness(view, olts);
  // Urutan bawaan RX terlemah langsung diterapkan.
  document.querySelector('#oltSort')?.dispatchEvent(new Event('change', { bubbles: true }));
}

// Escape menutup drawer detail ONU. Listener dokumen dipasang sekali saja
// (bukan tiap render) dan selalu mencari overlay yang sedang tampil.
let oltDetailEscapeBound = false;
function bindOltDetailEscape() {
  if (oltDetailEscapeBound) return;
  oltDetailEscapeBound = true;
  document.addEventListener('keydown', (event) => {
    if (event.key !== 'Escape') return;
    const overlay = document.querySelector('#oltDetail');
    if (overlay && !overlay.hidden) overlay.hidden = true;
  });
}
