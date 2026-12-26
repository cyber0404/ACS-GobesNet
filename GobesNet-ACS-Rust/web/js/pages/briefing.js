import { api, toast, currentRenderSeq, readLastGood, renderStale, storeLastGood } from '../core/api.js?v=0.3.37';
import { icon } from '../core/icons.js?v=0.3.37';
import { formatDateTime, t } from '../core/i18n.js?v=0.3.37';
import { state } from '../core/state.js?v=0.3.37';
import { esc, liveAgeHtml, snapshotAgeText, snapshotMsOf, snapshotStampHtml } from '../core/utils.js?v=0.3.37';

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

// Pernyataan jujur soal kirim WhatsApp: hanya menyatakan bisa dikirim
// bila benar-benar terhubung dan ada penerima aktif; tidak pernah
// menyatakan terkirim. Unduh .txt selalu bisa, terhubung atau tidak.
export function briefingWaSendStatusText(waStatus, activeCount) {
  const status = String(waStatus || 'belum_terhubung');
  const count = Number(activeCount) || 0;
  if (status === 'terhubung') {
    return count > 0
      ? t('WhatsApp terhubung — laporan bisa dikirim via WhatsApp ke {count} penerima aktif.', { count })
      : t('WhatsApp terhubung, tetapi belum ada penerima aktif. Tambahkan atau aktifkan penerima di Langkah 2 agar laporan bisa dikirim via WhatsApp.');
  }
  const reason = status === 'menunggu_scan'
    ? t('WhatsApp menunggu scan QR, belum terhubung.')
    : status === 'terputus'
      ? t('Koneksi WhatsApp terputus.')
      : status === 'belum_terhubung'
        ? t('WhatsApp belum terhubung.')
        : t('Status WhatsApp belum diketahui.');
  return t('{reason} Laporan belum bisa dikirim via WhatsApp dan tombol kirim nonaktif sampai terhubung; unduh laporan (.txt) tetap bisa.', { reason });
}

export function briefingWaBoxHtml(data) {
  const status = String(data?.wa_status || 'belum_terhubung');
  const info = WA_STATUS[status];
  const label = info ? info.label() : status;
  const tag = info ? info.tag : 'tag-warn';
  const activeCount = (Array.isArray(data?.technicians) ? data.technicians : [])
    .filter((tech) => tech.enabled !== false && tech.phone).length;
  const text = status === 'terhubung'
    ? briefingWaSendStatusText(status, activeCount)
    : info
      ? `${info.text()} ${t('Laporan belum bisa dikirim via WhatsApp; unduh laporan (.txt) tetap bisa.')}`
      : t('Status WhatsApp belum diketahui. Muat ulang halaman ini. Laporan belum bisa dikirim via WhatsApp; unduh laporan (.txt) tetap bisa.');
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
          const activeCount = (Array.isArray(fresh.technicians) ? fresh.technicians : [])
            .filter((tech) => tech.enabled !== false && tech.phone).length;
          const testBtn = document.getElementById('briefingTestBtn');
          if (testBtn) testBtn.disabled = status !== 'terhubung' || !document.getElementById('briefingTestPhone')?.value;
          const sendStatusText = briefingWaSendStatusText(status, activeCount);
          const testHint = document.getElementById('briefingTestHint');
          if (testHint) testHint.textContent = sendStatusText;
          const sendStatus = document.getElementById('briefingWaSendStatus');
          if (sendStatus) sendStatus.textContent = sendStatusText;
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

export function briefingHourlyTimes() {
  return Array.from({ length: 24 }, (_, h) => `${String(h).padStart(2, '0')}:00`);
}

export function briefingScheduleStatusText(data) {
  const times = briefingTimes(data);
  const hourly = data?.hourly === true
    || (times.length === 24 && times.every((time, i) => time === briefingHourlyTimes()[i]));
  if (hourly) return t('Jadwal tersimpan: laporan tiap jam (00.00–23.00 WIB).');
  return t('Jadwal tersimpan: {count} jam kirim sehari. Untuk laporan tiap jam, klik preset Tiap jam lalu Simpan.', { count: times.length });
}

export function briefingSnapshotStatusText(data) {
  const snap = data?.hourly_snapshot;
  if (!snap?.slot) {
    return t('Pembanding perubahan belum tersimpan. Snapshot metrik ditangkap otomatis tiap jam (hanya angka, tanpa nama/nomor), walau WhatsApp nonaktif.');
  }
  return t('Pembanding perubahan terakhir tersimpan untuk jam {slot} WIB ({date}). Snapshot ditangkap otomatis tiap jam, walau WhatsApp nonaktif.', {
    slot: String(snap.slot).replace(':', '.'), date: snap.date || '-',
  });
}

// Umur pratinjau + status pembaruan dari backend (preview_age_secs /
// preview_pending): pratinjau lama tidak diklaim isi terbaru, dan
// pembaruan yang sedang jalan dinyatakan apa adanya. Field belum ada
// = tidak mengarang umur. WhatsApp Nonaktif tidak diubah di sini.
export function briefingPreviewStatusText(data) {
  const ageRaw = data?.preview_age_secs;
  const age = ageRaw === null || ageRaw === undefined || ageRaw === ''
    ? null : Number(ageRaw);
  const pending = data?.preview_pending === true;
  let ageText = '';
  if (age !== null && Number.isFinite(age) && age >= 0) {
    const secs = Math.floor(age);
    ageText = secs < 60
      ? t('{n} detik', { n: secs })
      : secs < 3600
        ? t('{n} menit', { n: Math.floor(secs / 60) })
        : t('{h} jam {m} menit', { h: Math.floor(secs / 3600), m: Math.floor((secs % 3600) / 60) });
  }
  if (pending && ageText) {
    return t('Pratinjau di bawah berumur {age} dan sedang diperbarui di server. Isi terbaru belum tampil; muat ulang halaman sebentar lagi untuk melihatnya.', { age: ageText });
  }
  if (pending) {
    return t('Pratinjau sedang diperbarui di server. Isi terbaru belum tampil; muat ulang halaman sebentar lagi untuk melihatnya.');
  }
  if (ageText) {
    return t('Pratinjau di bawah dibuat {age} lalu berdasarkan data saat itu.', { age: ageText });
  }
  return '';
}

// Pratinjau terakhir disimpan (per pengguna+peran, tanpa nomor WA /
// kata sandi — hanya teks pratinjau + jamnya) supaya timeout server
// tidak menampilkan pratinjau kosong berulang: yang tampil data
// terakhir berlabel umur, dan pengaturan/penerima dinyatakan belum
// diketahui, bukan 0 penerima.
function briefingScope() {
  return `${state.user || ''}|${state.role || ''}`;
}

function previewAtMs(data, fallbackAt) {
  const raw = data?.preview_generated_at ?? data?.preview_at
    ?? data?.generated_at ?? data?.snapshot_at ?? null;
  const ms = snapshotMsOf(raw);
  if (ms !== null) return ms;
  const age = Number(data?.preview_age_secs);
  if (Number.isFinite(age) && age >= 0) return Date.now() - age * 1000;
  return fallbackAt || null;
}

function rememberPreview(data) {
  if (!data?.preview) return null;
  const at = previewAtMs(data, Date.now());
  storeLastGood('briefing-preview', briefingScope(), {
    preview: String(data.preview),
    preview_at_ms: at,
  });
  return { preview: String(data.preview), at };
}

function lastPreview() {
  const cached = readLastGood('briefing-preview', briefingScope());
  if (!cached?.data?.preview) return null;
  return {
    preview: String(cached.data.preview),
    at: Number(cached.data.preview_at_ms) || cached.at,
  };
}

function previewAgeLabel(at) {
  if (!at) return t('Pratinjau terakhir; jam buatnya belum diketahui.');
  const ageSecs = Math.max(0, Math.floor((Date.now() - at) / 1000));
  return t('Pratinjau terakhir dibuat {time} ({age}). Isi bisa sudah berubah sejak itu; muat ulang untuk pratinjau terbaru.',
    { time: formatDateTime(new Date(at).toISOString()), age: snapshotAgeText(ageSecs) });
}

export async function renderBriefing(view, { force = false } = {}) {
  const seq = currentRenderSeq();
  stopBriefingPolling();
  const data = await api('/api/briefing',
    { timeoutMs: 12000, ...(force ? { cache: 'no-store' } : {}) })
    .catch((e) => ({ ok: false, error: e?.message }));
  if (renderStale(seq)) return;

  if (!data || data.ok === false) {
    const cached = lastPreview();
    view.innerHTML = `
      <div class="page briefing-page">
        <header class="page-header">
          <div class="page-header-copy">
            <h1>${t('Briefing Harian')}</h1>
            <p>${t('Laporan rinci modem, OLT/PON, MikroTik, gangguan, dan perubahan tiap jam dikirim otomatis ke WhatsApp penerima pada jam yang diatur.')}</p>
          </div>
        </header>
        <section class="panel"><div class="panel-body">
          <p class="empty-state">${esc(data?.error || t('Gagal memuat data briefing.'))}</p>
          <p class="field-hint">${t('Pengaturan, penerima, dan status WhatsApp belum diketahui dari server (bukan 0 penerima). WhatsApp tidak diubah dari halaman ini saat data gagal dimuat.')}</p>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn" data-action="reload-page">${t('Coba lagi')}</button>
          </div>
          ${cached ? `<p class="field-hint">${esc(previewAgeLabel(cached.at))}</p>
          <pre class="briefing-preview">${esc(cached.preview)}</pre>` : ''}
        </div></section>
      </div>`;
    return;
  }
  const freshPreview = rememberPreview(data);
  const cachedPreview = freshPreview ? null : lastPreview();
  const shownPreview = data.preview || cachedPreview?.preview || '';
  const shownPreviewAt = freshPreview?.at || cachedPreview?.at || null;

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
          <p>${t('Laporan rinci modem, OLT/PON, MikroTik, gangguan, dan perubahan tiap jam dikirim otomatis ke WhatsApp penerima pada jam yang diatur.')}</p>
        </div>
        <span class="tag ${enabled ? 'tag-on' : 'tag-off'}">${enabled ? t('Aktif') : t('Nonaktif')}</span>
      </header>
      <p class="snapshot-stamp-line">${snapshotStampHtml(data.generated_at ?? data.snapshot_at ?? shownPreviewAt, { manual: state.autoPollOn === false })}${data.generated_at == null && data.snapshot_at == null ? ` <span class="muted">${t('(jam snapshot pratinjau; server belum mengirim jam snapshot briefing)')}</span>` : ''}</p>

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
              <input id="briefingTechRole" autocomplete="off" placeholder="${t('mis. Teknisi')}" title="${t('Teknisi / Koordinator / jabatan lain')}" data-keydown="briefing-add-technician">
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
          <p>${t('Laporan rinci dikirim pada setiap jam di daftar ini (WIB). Untuk laporan berkala 1 jam, pakai preset Tiap jam. Jadwal lama tidak diubah otomatis.')}</p>
        </div></div>
        <div class="panel-body">
          <p class="field-hint" id="briefingScheduleStatus">${esc(briefingScheduleStatusText(data))}</p>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn btn-ghost" data-action="briefing-preset-hourly">${t('Preset tiap jam (24x sehari)')}</button>
            <button type="button" class="btn btn-ghost" data-action="briefing-preset-default">${t('Preset pagi & sore (07.00 & 17.00)')}</button>
          </div>
          <p class="field-hint">${t('Preset hanya mengisi daftar jam di layar. Laporan baru terkirim sesudah klik Simpan jam kirim, briefing diaktifkan, WhatsApp terhubung, dan ada penerima aktif.')}</p>
        </div>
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
          <p>${t('Isi persis laporan rinci yang diterima penerima dan yang diunduh, berdasarkan data jaringan saat ini.')}</p>
        </div></div>
        <div class="panel-body">
          ${briefingPreviewStatusText(data) ? `<p class="field-hint" id="briefingPreviewStatus">${esc(briefingPreviewStatusText(data))}</p>` : ''}
          ${!data.preview && cachedPreview ? `<p class="field-hint">${esc(previewAgeLabel(shownPreviewAt))}</p>` : ''}
          <p class="field-hint">${t('Angka sinyal di pratinjau dibedakan sumbernya: laporan modem saja, bacaan OLT saja (SmartOLT), dan pembanding modem vs OLT (terkonfirmasi/belum terkonfirmasi/perlu cek mapping). Ketiganya menghitung hal berbeda, jadi angkanya wajar tidak sama; jangan dijumlahkan.')}</p>
          ${shownPreviewAt ? `<p class="field-hint">${t('Jam snapshot pratinjau')}: ${liveAgeHtml(shownPreviewAt, 'stamp')}</p>` : ''}
          ${shownPreview
            ? `<pre class="briefing-preview">${esc(shownPreview)}</pre>`
            : `<p class="empty-state">${data.preview_pending === true ? t('Pratinjau sedang dibuat di server dan belum ada pratinjau terakhir tersimpan. Tekan Coba muat ulang sebentar lagi.') : t('Pratinjau belum tersedia.')}</p>`}
          ${data.preview_pending === true || !data.preview ? `<div class="row-wrap briefing-actions"><button type="button" class="btn btn-ghost" data-action="reload-page">${t('Coba muat ulang pratinjau')}</button></div>` : ''}
          <p class="field-hint">${esc(briefingSnapshotStatusText(data))}</p>
          <p class="field-hint" id="briefingWaSendStatus">${esc(briefingWaSendStatusText(data.wa_status, activeTechnicians.length))}</p>
          <div class="row-wrap briefing-actions">
            <button type="button" class="btn btn-ghost" data-action="briefing-download-preview" ${shownPreview ? '' : 'disabled'}>${icon('download', 'icon-sm')} ${t('Unduh laporan (.txt)')}</button>
          </div>
          <p class="field-hint">${t('Berkas .txt berisi persis pratinjau di atas, tanpa nomor WhatsApp dan tanpa kata sandi. Unduh bisa dipakai walau WhatsApp belum terhubung, dan unduhan bukan pengiriman ke siapa pun.')}</p>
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
          <p class="field-hint" id="briefingTestHint">${esc(briefingWaSendStatusText(data.wa_status, activeTechnicians.length))}</p>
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
