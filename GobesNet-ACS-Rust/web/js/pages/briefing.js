import { api, toast } from '../core/api.js?v=0.3.14';
import { icon } from '../core/icons.js?v=0.3.14';
import { formatDateTime, formatNumber, t } from '../core/i18n.js?v=0.3.14';
import { state } from '../core/state.js?v=0.3.14';
import { esc } from '../core/utils.js?v=0.3.14';

// Keputusan Imam: jadwal fleksibel, jam kirim boleh berapa pun (2x, 7x, ...).
// Bawaan 07:00 + 17:00 hanya bila server belum punya jadwal tersimpan.
export const BRIEFING_DEFAULT_TIMES = ['07:00', '17:00'];

const WA_STATUS = {
  belum_terhubung: {
    label: () => t('Belum terhubung'),
    tag: 'tag-off',
    text: () => t('WhatsApp belum terhubung. Klik Hubungkan WhatsApp, lalu scan QR yang muncul memakai HP nomor khusus briefing.'),
  },
  menunggu_scan: {
    label: () => t('Menunggu scan QR'),
    tag: 'tag-warn',
    text: () => t('Buka WhatsApp di HP, masuk ke Perangkat tertaut, pilih Tautkan perangkat, lalu arahkan kamera ke QR ini.'),
  },
  terhubung: {
    label: () => t('Terhubung'),
    tag: 'tag-on',
    text: () => t('WhatsApp terhubung dan siap mengirim briefing ke penerima.'),
  },
  terputus: {
    label: () => t('Terputus'),
    tag: 'tag-off',
    text: () => t('Koneksi WhatsApp terputus. Klik Hubungkan WhatsApp dan scan QR lagi.'),
  },
};

export function briefingTimes(data) {
  if (!Array.isArray(data?.times) && !data?.time) return [...BRIEFING_DEFAULT_TIMES];
  const raw = Array.isArray(data.times) ? data.times : [data.time];
  return raw
    .map((value) => String(value || '').trim().slice(0, 5))
    .filter((value) => /^\d{2}:\d{2}$/.test(value));
}

export function briefingTimeRowHtml(time) {
  return `
    <tr>
      <td><input type="time" class="briefing-time mono" value="${esc(time)}" aria-label="${t('Jam kirim')}"></td>
      <td class="briefing-row-action">
        <button type="button" class="btn btn-ghost btn-sm btn-danger-ghost" data-action="briefing-remove-time">
          ${icon('trash', 'icon-sm')} ${t('Hapus')}
        </button>
      </td>
    </tr>`;
}

export function briefingTimesEmptyRowHtml() {
  return `<tr id="briefingTimesEmpty"><td colspan="2"><p class="empty-state">${t('Belum ada jam kirim. Tambahkan jam di bawah ini.')}</p></td></tr>`;
}

function timeRows(times) {
  return `
    <div class="table-wrap">
      <table class="fit-table">
        <thead><tr><th>${t('Jam kirim')} (WIB)</th><th></th></tr></thead>
        <tbody id="briefingTimesBody">${times.length ? times.map(briefingTimeRowHtml).join('') : briefingTimesEmptyRowHtml()}</tbody>
      </table>
    </div>`;
}

export function briefingWaBoxHtml(data) {
  const status = String(data?.wa_status || 'belum_terhubung');
  const info = WA_STATUS[status];
  const label = info ? info.label() : status;
  const tag = info ? info.tag : 'tag-warn';
  const text = info ? info.text() : t('Status WhatsApp belum diketahui. Muat ulang halaman ini.');
  const qr = status === 'menunggu_scan' && typeof data?.qr_svg === 'string' && data.qr_svg.includes('<svg')
    ? `<div class="briefing-qr" role="img" aria-label="${t('Kode QR untuk menghubungkan WhatsApp')}">${data.qr_svg}</div>`
    : (status === 'menunggu_scan'
      ? `<p class="field-hint">${t('QR belum muncul, halaman ini memeriksa lagi otomatis. Tunggu sebentar.')}</p>`
      : '');
  const buttons = status === 'terhubung'
    ? `<button type="button" class="btn btn-ghost" data-action="briefing-wa-disconnect">${t('Putuskan WhatsApp')}</button>`
    : status === 'menunggu_scan'
      ? `<button type="button" class="btn btn-ghost" data-action="briefing-wa-disconnect">${t('Batalkan')}</button>`
      : `<button type="button" class="btn" data-action="briefing-wa-connect">${t('Hubungkan WhatsApp')}</button>`;

  return `
    <div class="briefing-wa-status">
      <span class="tag ${tag}">${esc(label)}</span>
      <p>${esc(text)}</p>
    </div>
    ${qr}
    <div class="row-wrap briefing-actions">${buttons}</div>`;
}

// Polling ringan hanya selama halaman ini terbuka dan QR menunggu discan.
// Hanya kotak status WA yang diperbarui, isian form teknisi/jam tidak hilang.
let pollTimer = null;
let lastWaHtml = '';
let lastWaStatus = '';

export function stopBriefingPolling() {
  if (pollTimer) clearTimeout(pollTimer);
  pollTimer = null;
}

export function startBriefingPolling(data) {
  stopBriefingPolling();
  lastWaStatus = String(data?.wa_status || '');
  lastWaHtml = briefingWaBoxHtml(data || {});
  if (lastWaStatus !== 'menunggu_scan') return;

  const tick = async () => {
    pollTimer = null;
    if (state.page !== 'briefing' || !document.getElementById('briefingWaBox')) return;
    if (!document.hidden) {
      try {
        const fresh = await api('/api/briefing');
        if (state.page !== 'briefing') return;
        const box = document.getElementById('briefingWaBox');
        if (!box) return;
        if (fresh?.ok !== false) {
          const html = briefingWaBoxHtml(fresh);
          if (html !== lastWaHtml) {
            box.innerHTML = html;
            lastWaHtml = html;
          }
          const status = String(fresh.wa_status || '');
          const testBtn = document.getElementById('briefingTestBtn');
          if (testBtn) testBtn.disabled = status !== 'terhubung' || !document.getElementById('briefingTestPhone')?.value;
          const testHint = document.getElementById('briefingTestHint');
          if (testHint) testHint.hidden = status === 'terhubung';
          if (status === 'terhubung' && lastWaStatus !== 'terhubung') {
            toast(t('WhatsApp terhubung.'));
          }
          lastWaStatus = status;
          if (status !== 'menunggu_scan') return;
        }
      } catch (_) {
        // Gagal sesaat: coba lagi pada putaran berikutnya.
      }
    }
    if (state.page === 'briefing' && document.getElementById('briefingWaBox')) {
      pollTimer = setTimeout(tick, 3000);
    }
  };

  pollTimer = setTimeout(tick, 3000);
}

function technicianRows(technicians) {
  if (!technicians.length) {
    return `<p class="empty-state">${t('Belum ada penerima. Tambahkan nama, jabatan, dan nomor WhatsApp di bawah ini. Boleh sebanyak apa pun.')}</p>`;
  }
  const rows = technicians.map((tech) => `
    <tr>
      <td>${esc(tech.name || '-')}${tech.role ? ` · ${esc(tech.role)}` : ''} · <span class="mono">${esc(tech.phone || '-')}</span> ${tech.enabled === false ? `<span class="tag tag-off">${t('Nonaktif')}</span>` : ''}</td>
      <td class="briefing-row-action">
        <button type="button" class="btn btn-ghost btn-sm btn-danger-ghost" data-action="briefing-delete-technician" data-id="${esc(tech.id)}" data-name="${esc(tech.name || '')}" data-role="${esc(tech.role || '')}" data-phone="${esc(tech.phone || '')}">
          ${icon('trash', 'icon-sm')} ${t('Hapus')}
        </button>
      </td>
    </tr>`).join('');
  return `
    <div class="table-wrap">
      <table class="fit-table">
        <thead><tr><th>${t('Nama')} · ${t('Jabatan')} · ${t('Nomor WhatsApp')}</th><th></th></tr></thead>
        <tbody>${rows}</tbody>
      </table>
    </div>`;
}

function historyKind(kind) {
  const value = String(kind || '').toLowerCase();
  if (value === 'test' || value === 'tes') return t('Tes');
  if (['scheduled', 'jadwal', 'terjadwal', 'daily', 'harian', 'auto', 'otomatis'].includes(value)) return t('Terjadwal');
  return kind ? String(kind) : '-';
}

function historyStatus(status) {
  const value = String(status || '').toLowerCase();
  if (['sent', 'ok', 'berhasil', 'terkirim', 'success'].includes(value)) {
    return `<span class="tag tag-on">${t('Berhasil')}</span>`;
  }
  if (['failed', 'gagal', 'error'].includes(value)) {
    return `<span class="tag tag-off">${t('Gagal')}</span>`;
  }
  return `<span class="tag tag-warn">${esc(status || '-')}</span>`;
}

function historyRows(history) {
  if (!history.length) {
    return `<p class="empty-state">${t('Belum ada riwayat kirim. Riwayat muncul di sini sesudah briefing atau tes terkirim.')}</p>`;
  }
  const rows = history.map((item) => `
    <tr>
      <td class="mono">${esc(formatDateTime(item.sent_at))}</td>
      <td>${esc(item.name || '-')}</td>
      <td class="mono">${esc(item.phone || '-')}</td>
      <td>${esc(historyKind(item.kind))}</td>
      <td>${historyStatus(item.status)}</td>
      <td class="wrap">${esc(item.detail || '-')}</td>
    </tr>`).join('');
  return `
    <div class="table-wrap">
      <table class="fit-table">
        <thead><tr>
          <th>${t('Waktu')}</th><th>${t('Nama')}</th><th>${t('Nomor WhatsApp')}</th>
          <th>${t('Jenis')}</th><th>${t('Status')}</th><th>${t('Keterangan')}</th>
        </tr></thead>
        <tbody>${rows}</tbody>
      </table>
    </div>`;
}

// Tambahan MikroTik untuk pratinjau briefing, hanya bila datanya
// benar-benar tersedia (dari /api/briefing atau /api/insights) dan
// belum termasuk di teks pratinjau server. Angka total hanya dari
// totals backend: null = belum diketahui/basi, tidak dijumlah sendiri
// dari router yang masih segar. Isolir selalu dilabeli belum
// terverifikasi Billing.
function briefingNum(value) {
  if (value === null || value === undefined || value === '') return null;
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}
function briefingPair(active, total) {
  const a = briefingNum(active); const tot = briefingNum(total);
  if (a === null) return t('belum diketahui');
  return tot === null ? formatNumber(a) : `${formatNumber(a)} / ${formatNumber(tot)}`;
}
export function briefingMikrotikHtml(data, insights) {
  const preview = String(data?.preview || '');
  if (/mikrotik/i.test(preview)) return '';
  const mt = data?.mikrotik || insights?.mikrotik || insights?.data?.mikrotik || null;
  if (!mt || typeof mt !== 'object') return '';
  const routers = Array.isArray(mt.routers) ? mt.routers : [];
  const totals = mt.totals && typeof mt.totals === 'object' ? mt.totals : {};
  if (!routers.length && !Object.keys(totals).length) return '';
  const enabled = routers.filter((r) => r && r.enabled !== false);
  const online = briefingNum(totals.online)
    ?? (routers.length ? routers.filter((r) => r?.online).length : null);
  const routerTotal = briefingNum(totals.routers) ?? (routers.length || null);
  const isolir = briefingNum(totals.isolir_detected);
  const isolirActive = briefingNum(totals.isolir_active);
  const isolirOffline = briefingNum(totals.isolir_offline)
    ?? (isolir !== null && isolirActive !== null ? isolir - isolirActive : null);
  const pppIsolir = briefingNum(totals.ppp_isolir);
  const hotspotIsolir = briefingNum(totals.hotspot_isolir);
  const isolirText = isolir !== null
    ? t('Isolir terdeteksi {n} (belum terverifikasi Billing){detail}', {
      n: formatNumber(isolir),
      detail: isolirActive !== null && isolirOffline !== null
        ? t(': {a} aktif, {o} offline', { a: formatNumber(isolirActive), o: formatNumber(isolirOffline) })
        : t('; aktif/offline belum diketahui'),
    })
    : (pppIsolir !== null || hotspotIsolir !== null)
      ? t('Isolir terdeteksi sebagian (belum terverifikasi Billing): PPPoE {ppp}, voucher {voucher}; total gabungan belum diketahui', {
        ppp: pppIsolir === null ? t('belum diketahui') : formatNumber(pppIsolir),
        voucher: hotspotIsolir === null ? t('belum diketahui') : formatNumber(hotspotIsolir),
      })
      : t('Isolir terdeteksi belum diketahui (belum terverifikasi Billing)');
  const staleNames = enabled
    .filter((r) => r.ppp_fresh === false || r.hotspot_fresh === false
      || r.ppp_isolir_fresh === false || r.hotspot_isolir_fresh === false)
    .map((r) => String(r.name || 'MikroTik'));
  const staleText = staleNames.length
    ? t('Data MikroTik basi/belum segar: {names}. Total gabungan bisa belum diketahui.', {
      names: staleNames.map((name) => (name.length > 42 ? `${name.slice(0, 41)}…` : name)).join(', '),
    })
    : enabled.length
      ? t('Data MikroTik segar.')
      : t('Kesegaran data MikroTik belum diketahui.');
  const lines = [
    online !== null && routerTotal !== null
      ? t('MikroTik {online} dari {total} online', { online: formatNumber(online), total: formatNumber(routerTotal) })
      : t('MikroTik belum diketahui statusnya'),
    `PPPoE ${t('aktif')} ${briefingPair(totals.ppp_active, totals.ppp_total)}`,
    `${t('Voucher aktif')} ${briefingPair(totals.hotspot_active, totals.hotspot_total)}`,
    isolirText,
    staleText,
  ];
  return `<div class="briefing-mikrotik">
    <h3>${t('MikroTik & isolir saat ini')}</h3>
    <ul>${lines.map((line) => `<li>${esc(line)}</li>`).join('')}</ul>
    <p class="field-hint">${t('Bagian ini ditampilkan di panel dari data MikroTik terkini; isi pesan WhatsApp mengikuti pratinjau di atas.')}</p>
  </div>`;
}

export async function renderBriefing(view) {
  stopBriefingPolling();
  const [data, insights] = await Promise.all([
    api('/api/briefing'),
    api('/api/insights').catch(() => null),
  ]);

  if (!data || data.ok === false) {
    view.innerHTML = `
      <div class="page briefing-page">
        <header class="page-header">
          <div class="page-header-copy">
            <h1>${t('Briefing Harian')}</h1>
            <p>${t('Ringkasan kondisi jaringan dikirim otomatis ke WhatsApp penerima pada jam yang diatur.')}</p>
          </div>
        </header>
        <section class="panel"><div class="panel-body">
          <p class="empty-state">${esc(data?.error || t('Gagal memuat data briefing.'))}</p>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn" data-action="reload-page">${t('Coba lagi')}</button>
          </div>
        </div></section>
      </div>`;
    return;
  }

  const technicians = Array.isArray(data.technicians) ? data.technicians : [];
  const activeTechnicians = technicians.filter((tech) => tech.enabled !== false && tech.phone);
  const history = Array.isArray(data.history) ? data.history : [];
  const times = briefingTimes(data);
  const enabled = data.enabled === true;
  const waConnected = data.wa_status === 'terhubung';

  view.innerHTML = `
    <div class="page briefing-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Briefing Harian')}</h1>
          <p>${t('Ringkasan kondisi jaringan dikirim otomatis ke WhatsApp penerima pada jam yang diatur.')}</p>
        </div>
        <span class="tag ${enabled ? 'tag-on' : 'tag-off'}">${enabled ? t('Aktif') : t('Nonaktif')}</span>
      </header>

      <div class="page-help">
        <strong>${t('Cara pakai, cukup 3 langkah:')}</strong>
        <ol class="briefing-steps">
          <li>${t('Hubungkan WhatsApp dengan scan QR di bawah.')}</li>
          <li>${t('Isi nama, jabatan, dan nomor WhatsApp penerima. Boleh sebanyak apa pun.')}</li>
          <li>${t('Atur jam kirimnya, boleh berapa kali sehari, lalu aktifkan. Sesudah itu briefing terkirim sendiri tiap hari.')}</li>
        </ol>
      </div>

      <section class="panel">
        <div class="panel-head"><div>
          <h2>${t('Langkah 1 — Hubungkan WhatsApp')}</h2>
          <p>${t('Nomor pengirim briefing. Scan QR sekali, sesudah itu biasanya tetap terhubung.')}</p>
        </div></div>
        <div class="panel-body">
          <div id="briefingWaBox">${briefingWaBoxHtml(data)}</div>
          <p class="briefing-warn">${t('Catatan jujur: ini memakai WhatsApp Web tidak resmi. Pakai nomor khusus untuk briefing, jangan nomor pribadi utama. Koneksi bisa terputus sewaktu-waktu dan perlu scan QR ulang.')}</p>
        </div>
      </section>

      <section class="panel">
        <div class="panel-head"><div>
          <h2>${t('Langkah 2 — Penerima briefing')}</h2>
          <p>${t('Semua nomor aktif di daftar ini menerima briefing pada setiap jam kirim.')}</p>
        </div>
        <span class="page-count">${t('{count} penerima', { count: technicians.length })}</span></div>
        ${technicianRows(technicians)}
        <div class="panel-body">
          <div class="form-grid">
            <div class="field">
              <label for="briefingTechName">${t('Nama')}</label>
              <input id="briefingTechName" autocomplete="off" placeholder="${t('Nama penerima')}" data-keydown="briefing-add-technician">
            </div>
            <div class="field">
              <label for="briefingTechRole">${t('Jabatan')}</label>
              <input id="briefingTechRole" autocomplete="off" placeholder="${t('Teknisi / Koordinator / jabatan lain')}" data-keydown="briefing-add-technician">
            </div>
            <div class="field">
              <label for="briefingTechPhone">${t('Nomor WhatsApp')}</label>
              <input id="briefingTechPhone" class="mono" inputmode="tel" autocomplete="off" placeholder="08xxxxxxxxxx" data-keydown="briefing-add-technician">
            </div>
          </div>
          <p class="field-hint">${t('Tulis nomor seperti biasa, contoh diawali 08. Panel yang menyesuaikan formatnya.')}</p>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn" data-action="briefing-add-technician">${icon('plus', 'icon-sm')} ${t('Tambah penerima')}</button>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel-head"><div>
          <h2>${t('Langkah 3 — Jam kirim')}</h2>
          <p>${t('Briefing dikirim pada setiap jam di daftar ini (WIB). Boleh 2 kali, 7 kali, atau berapa pun sehari.')}</p>
        </div></div>
        ${timeRows(times)}
        <div class="panel-body">
          <div class="form-grid">
            <div class="field">
              <label for="briefingNewTime">${t('Tambah jam kirim')}</label>
              <input id="briefingNewTime" type="time" data-keydown="briefing-add-time">
            </div>
          </div>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn btn-ghost" data-action="briefing-add-time">${icon('plus', 'icon-sm')} ${t('Tambah jam')}</button>
          </div>
          <p class="field-hint">${t('Jam di daftar bisa diubah langsung, dihapus per jam, atau ditambah. Perubahan baru berlaku sesudah klik Simpan jam kirim.')}</p>
          <label class="checkbox-row briefing-enabled" for="briefingEnabled">
            <input type="checkbox" id="briefingEnabled" ${enabled ? 'checked' : ''}>
            <span>${t('Briefing harian aktif')}</span>
          </label>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn" data-action="briefing-save-settings">${icon('save', 'icon-sm')} ${t('Simpan jam kirim')}</button>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel-head"><div>
          <h2>${t('Pratinjau isi briefing')}</h2>
          <p>${t('Contoh isi pesan yang diterima penerima, berdasarkan data jaringan saat ini.')}</p>
        </div></div>
        <div class="panel-body">
          ${data.preview
            ? `<pre class="briefing-preview">${esc(data.preview)}</pre>`
            : `<p class="empty-state">${t('Pratinjau belum tersedia.')}</p>`}
          ${briefingMikrotikHtml(data, insights)}
        </div>
      </section>

      <section class="panel">
        <div class="panel-head"><div>
          <h2>${t('Tes kirim')}</h2>
          <p>${t('Kirim satu pesan tes ke satu penerima untuk memastikan semuanya jalan.')}</p>
        </div></div>
        <div class="panel-body">
          <div class="form-grid">
            <div class="field">
              <label for="briefingTestPhone">${t('Kirim tes ke')}</label>
              <select id="briefingTestPhone" ${activeTechnicians.length ? '' : 'disabled'}>
                ${activeTechnicians.length
                  ? activeTechnicians.map((tech) => `<option value="${esc(tech.phone)}">${esc(tech.name || '-')}${tech.role ? ` · ${esc(tech.role)}` : ''} — ${esc(tech.phone)}</option>`).join('')
                  : `<option value="">${t('Belum ada penerima')}</option>`}
              </select>
            </div>
          </div>
          <p class="field-hint" id="briefingTestHint" ${waConnected ? 'hidden' : ''}>${t('Hubungkan WhatsApp dulu di Langkah 1 sebelum tes kirim.')}</p>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn" id="briefingTestBtn" data-action="briefing-test" ${waConnected && activeTechnicians.length ? '' : 'disabled'}>${t('Tes kirim sekarang')}</button>
          </div>
        </div>
      </section>

      <section class="panel">
        <div class="panel-head"><div>
          <h2>${t('Riwayat kirim')}</h2>
          <p>${t('Catatan briefing dan tes yang sudah dikirim.')}</p>
        </div></div>
        ${historyRows(history)}
      </section>
    </div>`;

  startBriefingPolling(data);
}
