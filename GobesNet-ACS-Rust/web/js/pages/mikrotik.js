import { api } from '../core/api.js?v=0.3.36';
import { formatDateTime, formatNumber, t } from '../core/i18n.js?v=0.3.36';
import { syncUrlFromState } from '../core/router.js?v=0.3.36';
import { state } from '../core/state.js?v=0.3.36';
import { esc, liveAgeHtml, temperatureText } from '../core/utils.js?v=0.3.36';

// Halaman MikroTik MANUAL SAJA (keputusan Imam 2026-12-25, CPU
// MikroTik naik): TIDAK ada polling/refresh otomatis berkala dari
// frontend. Data hanya dibaca saat halaman dibuka dan saat Imam
// menekan Muat ulang / Cek sekarang; hasil cache berlabel jam.
// Konfigurasi MikroTik tidak dihapus/diubah dari sini.
// Grafik trafik Download (RX, oranye) /
// Upload (TX, biru), PPPoE & voucher terpisah, top pengguna, per
// interface, banding antar router, puncak sibuk, prediksi kapasitas,
// riwayat offline, backup config (admin), ping, export, peta lokasi.
// Angka yang belum terbaca tampil "belum diketahui", tidak dikarang.

let lastData = null;
// Nomor urut fetch: hanya fetch terakhir yang boleh mengganti tampilan.
// Klik rentang/router beruntun atau timer live yang balapan tidak boleh
// menimpa hasil pilihan terbaru dengan respons lama yang datang belakangan.
let mtFetchSeq = 0;
function setMtLiveBusy(live, seq) {
  if (!live) return;
  live.dataset.mtBusySeq = String(seq);
  live.setAttribute('aria-busy', 'true');
  // Pointer guard: selama data pilihan baru dimuat, isi lama tidak bisa
  // diklik lagi (tombol/dropdown basi) sampai tampilan berganti.
  live.style.pointerEvents = 'none';
}
function clearMtLiveBusy(live, seq) {
  // Hanya fetch terakhir yang melepas guard, siapa pun yang memasangnya
  // (mis. timer live mengambil alih refresh klik pengguna). Fetch lama
  // yang kalah balapan tidak boleh melepas guard fetch yang lebih baru.
  if (!live || seq !== mtFetchSeq) return;
  delete live.dataset.mtBusySeq;
  live.removeAttribute('aria-busy');
  live.style.pointerEvents = '';
}
export function getMtData() { return lastData; }

// Konfirmasi hapus MikroTik disimpan di state modul (bukan hanya di
// DOM/toast): muat ulang manual mengganti #mtLive, tetapi panel
// konfirmasi + tombol Batal + sisa durasinya harus tetap tampil dan
// tidak diulang dari awal oleh refresh.
let mtPendingDelete = null;
export function getMtPendingDelete() {
  if (mtPendingDelete && mtPendingDelete.until <= Date.now()) mtPendingDelete = null;
  return mtPendingDelete;
}
export function setMtPendingDelete(value) { mtPendingDelete = value; }
export function clearMtPendingDelete(id) {
  if (!id || String(mtPendingDelete?.id) === String(id)) mtPendingDelete = null;
}
export function mtDeleteConfirmHtml(router) {
  return `<div class="mt-delete-confirm" data-mt-delete-confirm="${esc(router.id)}" role="alert">
    <strong>${esc(t('Hapus MikroTik {name}?', { name: router.name || '' }))}</strong>
    <p>${esc(t('Data trafik, riwayat, dan backup config router ini ikut terhapus dari ACS. Routernya sendiri tidak diubah.'))}</p>
    <p>${esc(t('Pilih Yakin hapus atau Batal dalam 30 detik. Sesudah itu konfirmasi tertutup sendiri dan tidak ada yang terhapus.'))}</p>
    <div class="mt-delete-confirm-actions">
      <button type="button" class="btn btn-danger btn-sm" data-action="mt-delete" data-confirm="1" data-id="${esc(router.id)}" data-name="${esc(router.name || '')}">${esc(t('Yakin hapus'))}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-delete-cancel" data-id="${esc(router.id)}">${esc(t('Batal'))}</button>
    </div>
  </div>`;
}


// Error MikroTik di permukaan UI selalu bahasa sederhana Indonesia.
// Server sudah menerjemahkan, tetapi error lama tersimpan di DB dan
// error jaringan browser (Failed to fetch dll) tetap dibersihkan di
// sini agar kode mentah tidak pernah tampil ke pengguna.
export function friendlyMtError(raw) {
  const text = String(raw ?? '').trim();
  if (!text) return t('penyebabnya belum diketahui');
  const low = text.toLowerCase();
  const has = (...needles) => needles.some((n) => low.includes(n));
  if (has('invalid user name or password', 'cannot log in', 'login failure', 'authentication failed')) {
    return t('Login MikroTik ditolak: username/kata sandi salah, atau user tidak punya izin API. Cek user di MikroTik (System > Users) dan kata sandi yang tersimpan di ACS.');
  }
  if (has('timed out', 'timeout', 'os error 110')) {
    return t('MikroTik tidak menjawab (waktu tunggu habis). Cek router hidup, alamat IP benar, port API aktif, dan jalur dari ACS ke router tidak terputus.');
  }
  if (has('connection refused', 'os error 111')) {
    return t('MikroTik menolak koneksi: port API kemungkinan mati atau alamat/port salah. Aktifkan IP > Services > api di MikroTik dan cek port yang tersimpan di ACS.');
  }
  if (has('resource temporarily unavailable', 'would block', 'wouldblock', 'os error 11')) {
    return t('Jalur ke MikroTik sedang sibuk/tidak siap sesaat. Tunggu sebentar lalu coba Cek sekarang lagi; bila berulang, cek beban router dan jalur jaringan ACS.');
  }
  if (has('no route to host', 'network is unreachable', 'host is unreachable', 'os error 113', 'os error 101')) {
    return t('Alamat MikroTik tidak terjangkau dari ACS. Cek IP router, kabel/jalur jaringan, dan aturan firewall yang mungkin memblokir ACS.');
  }
  if (has('connection reset', 'broken pipe', 'connection aborted', 'failed to fill whole buffer', 'os error 104')) {
    return t('Koneksi ke MikroTik terputus di tengah jalan. Coba Cek sekarang lagi; bila berulang, cek kestabilan jalur dan beban router.');
  }
  if (has('failed to fetch', 'networkerror', 'load failed')) {
    return t('Server ACS tidak terjangkau dari browser. Cek koneksi perangkat ini, lalu coba lagi.');
  }
  if (has('no such item', 'no such object')) {
    return t('Data yang diminta tidak ditemukan di MikroTik (mungkin sudah dihapus/berubah di router). Muat ulang halaman lalu coba lagi.');
  }
  const english = has('os error', 'connection', 'failed', 'unable', 'invalid',
    'denied', 'unavailable', 'refused', 'broken', 'cannot', 'permission',
    'unreachable', 'database is locked', 'no such table', 'unique constraint');
  if (!english) return text;
  const head = text.split('(')[0].trim().replace(/[:\s]+$/, '');
  if (head.length >= 12 && !/connection|failed|invalid|denied|unavailable|refused|cannot|permission|unreachable/i.test(head)) {
    return `${head}. ${t('Coba lagi; bila berulang, cek koneksi dan setelan API MikroTik.')}`;
  }
  return t('MikroTik belum bisa dibaca saat ini. Coba Cek sekarang lagi; bila berulang, cek alamat/port API, user/kata sandi, dan jalur jaringan dari ACS ke router.');
}

// Prediksi kapasitas yang aman ditampilkan: data hari penuh < 7 hari
// = belum cukup data (tanpa angka prediksi); tren sebesar/melebihi
// puncak terakhir (besok nol/negatif atau berlipat sehari) = tren
// belum stabil, angka disembunyikan. Kapasitas belum diisi selalu
// dinyatakan belum diketahui, persen/ETA tidak dikarang.
export function predictionView(pred) {
  const p = pred || {};
  const days = Number(p.days_of_data);
  const peak = Number(p.peak_mbps_now);
  const growth = Number(p.growth_mbps_per_day);
  const capacity = Number(p.capacity_mbps) || 0;
  const capacityKnown = capacity > 0;
  if (!p.known) {
    return { known: false, days: Number.isFinite(days) ? days : 0, capacity, capacityKnown,
      note: p.note || t('Prediksi belum bisa dihitung.') };
  }
  if (!Number.isFinite(days) || days < 7) {
    return { known: false, days: Number.isFinite(days) ? Math.max(0, Math.floor(days)) : 0,
      capacity, capacityKnown,
      note: t('Prediksi belum bisa dihitung: riwayat puncak hari penuh baru {days} hari, belum cukup data (perlu minimal 7 hari). Ini bukan berarti kapasitas aman.',
        { days: Number.isFinite(days) ? Math.max(0, Math.floor(days)) : 0 }) };
  }
  if (!Number.isFinite(peak) || !Number.isFinite(growth) || peak <= 0 || Math.abs(growth) >= peak) {
    return { known: false, days, capacity, capacityKnown,
      note: t('Prediksi belum bisa dihitung: tren puncak harian belum stabil (naik/turunnya terlalu tajam dibanding puncak terakhir), jadi angka tren tidak ditampilkan agar tidak menyesatkan.') };
  }
  return { known: true, days, peak, growth, capacity, capacityKnown,
    capacityUsedPct: capacityKnown && Number.isFinite(Number(p.capacity_used_pct)) ? Number(p.capacity_used_pct) : null,
    eta80: capacityKnown && p.eta_80pct_days != null && Number.isFinite(Number(p.eta_80pct_days)) ? Number(p.eta_80pct_days) : null,
    eta100: capacityKnown && p.eta_100pct_days != null && Number.isFinite(Number(p.eta_100pct_days)) ? Number(p.eta_100pct_days) : null,
    note: p.note || '' };
}


function mtText(value) {
  const text = String(value ?? '').trim();
  return !text || /^(null|undefined|-)$/i.test(text) ? t('belum terbaca') : String(value);
}

export function fmtMbps(bps) {
  if (bps == null || !Number.isFinite(Number(bps))) return t('belum diketahui');
  const mbps = Number(bps) / 1e6;
  if (mbps >= 1000) return `${formatNumber(mbps / 1000, 2)} Gbps`;
  if (mbps >= 100) return `${formatNumber(mbps, 0)} Mbps`;
  if (mbps >= 10) return `${formatNumber(mbps, 1)} Mbps`;
  if (mbps >= 1) return `${formatNumber(mbps, 2)} Mbps`;
  return `${formatNumber(Number(bps) / 1e3, 0)} Kbps`;
}
export function fmtBytes(bytes) {
  if (bytes == null || !Number.isFinite(Number(bytes))) return t('belum diketahui');
  const n = Number(bytes);
  if (n >= 1e12) return `${formatNumber(n / 1e12, 2)} TB`;
  if (n >= 1e9) return `${formatNumber(n / 1e9, 2)} GB`;
  if (n >= 1e6) return `${formatNumber(n / 1e6, 1)} MB`;
  if (n >= 1e3) return `${formatNumber(n / 1e3, 0)} KB`;
  return `${formatNumber(n)} B`;
}
// last_ping_at dari server = unix DETIK (0 = belum pernah dicek).
// formatDateTime menerima milidetik; tanpa x1000 tanggalnya jatuh ke
// epoch 1970, dan 0 tidak boleh tampil sebagai tanggal epoch.
export function fmtPingChecked(lastPingAt) {
  const ts = Number(lastPingAt);
  if (!Number.isFinite(ts) || ts <= 0) return t('belum pernah dicek');
  return `${t('dicek')} ${formatDateTime(ts * 1000)}`;
}
// Total hanya sah bila totalnya sendiri terbaca, atau Download DAN
// Upload dua-duanya terbaca. Satu sisi null = Total belum diketahui,
// bukan dihitung 0 (dulu null+null tampil "0 B" seolah pasti kosong).
export function fmtTotalBytes(rxBytes, txBytes, totalBytes) {
  if (totalBytes != null && Number.isFinite(Number(totalBytes)) && Number(totalBytes) >= 0) {
    return fmtBytes(totalBytes);
  }
  if (rxBytes == null || txBytes == null
    || !Number.isFinite(Number(rxBytes)) || !Number.isFinite(Number(txBytes))
    || Number(rxBytes) < 0 || Number(txBytes) < 0) return t('belum diketahui');
  return fmtBytes(Number(rxBytes) + Number(txBytes));
}
function usageBreakdown(u) {
  return `${t('Download')} ${esc(fmtBytes(u?.rx_bytes))} · ${t('Upload')} ${esc(fmtBytes(u?.tx_bytes))} · Total ${esc(fmtTotalBytes(u?.rx_bytes, u?.tx_bytes))}`;
}
function fmtNumOrUnknown(v, suffix = '') {
  return v == null ? t('belum diketahui') : `${esc(formatNumber(v))}${suffix}`;
}
function timeLabel(ts, range) {
  const d = new Date(ts * 1000);
  if (range <= 86400) {
    return d.toLocaleTimeString('id-ID', { timeZone: 'Asia/Jakarta', hour: '2-digit', minute: '2-digit', hour12: false });
  }
  return d.toLocaleDateString('id-ID', { timeZone: 'Asia/Jakarta', day: '2-digit', month: 'short' })
    + ' ' + d.toLocaleTimeString('id-ID', { timeZone: 'Asia/Jakarta', hour: '2-digit', minute: '2-digit', hour12: false });
}

// Grafik dua garis RX/TX seperti gambar acuan: sumbu Mbps, grid,
// area tipis, titik terakhir, keterangan update.
function validTrafficPoint(p) {
  // rx/tx null bukan 0: titik yang salah satu sisinya belum terbaca
  // tidak digambar sebagai garis menyentuh nol.
  return p && p.ts != null && p.rx_bps != null && p.tx_bps != null
    && Number.isFinite(Number(p.ts))
    && Number.isFinite(Number(p.rx_bps)) && Number.isFinite(Number(p.tx_bps))
    && Number(p.rx_bps) >= 0 && Number(p.tx_bps) >= 0
    && Number(p.rx_bps) <= 25e9 && Number(p.tx_bps) <= 25e9;
}
function chartBucketSecs(range) {
  return range <= 3600 ? 60 : range <= 86400 ? 300 : range <= 604800 ? 3600 : 21600;
}
function chartGapSecs(range) {
  // Jeda lebih dari ~2,5 bucket = data putus: garis diputus, tidak
  // disambung lurus seolah trafik mengalir selama jeda itu.
  return Math.max(180, chartBucketSecs(range) * 2.5);
}
// Domain sumbu X selalu persis rentang terpilih yang berakhir sekarang
// (bukan dari titik pertama ke titik terakhir): data 5 menit pada
// rentang 1 jam tampil di kanan, tidak direntangkan memenuhi grafik.
function chartDomain(rows, range) {
  const rangeSecs = Number.isFinite(Number(range)) && Number(range) > 0 ? Number(range) : 3600;
  const lastTs = rows.length ? Math.max(...rows.map((p) => Number(p.ts))) : Date.now() / 1000;
  const end = Math.max(Date.now() / 1000, lastTs);
  return { start: end - rangeSecs, end, rangeSecs };
}
function inDomain(rows, domain) {
  // Titik bucket pertama bisa mulai sesaat sebelum domain; sisanya di
  // luar rentang tidak digambar.
  const slack = chartBucketSecs(domain.rangeSecs);
  return rows.filter((p) => Number(p.ts) >= domain.start - slack && Number(p.ts) <= domain.end);
}
// Skala sumbu Y yang sama untuk grafik utama & banding: batas atas
// dibulatkan ke 1/2/2,5/5/10 x pangkat 10 Mbps, label sumbu format
// Indonesia dan beralih ke Gbps mulai 1.000 Mbps. Tanpa ini label
// banding bisa dobel/terpotong (mis. 0, 0, 1) dan tetap Mbps di Gbps.
function niceScaleMbps(maxMbpsRaw) {
  const raw = Math.max(1, Number(maxMbpsRaw) || 1);
  const pow = Math.pow(10, Math.floor(Math.log10(raw)));
  return [1, 2, 2.5, 5, 10].map((m) => m * pow).find((v) => v >= raw) || raw;
}
function axisUnit(maxMbps) { return maxMbps >= 1000 ? 'Gbps' : 'Mbps'; }
function axisLabel(mbps, maxMbps) {
  return formatNumber(maxMbps >= 1000 ? mbps / 1000 : mbps);
}
// Pecah deret jadi segmen; segmen 1 titik tetap dikembalikan agar
// digambar sebagai titik, bukan hilang.
function pointSegments(rows, range, valueOf) {
  const gap = chartGapSecs(range);
  const out = [];
  let cur = [];
  rows.forEach((p, i) => {
    if (i && Number(p.ts) - Number(rows[i - 1].ts) > gap && cur.length) { out.push(cur); cur = []; }
    cur.push({ ts: Number(p.ts), value: valueOf(p) });
  });
  if (cur.length) out.push(cur);
  return out;
}

export function trafficChartHtml(points, range, title) {
  const sorted = (points || []).filter(validTrafficPoint)
    .sort((a, b) => Number(a.ts) - Number(b.ts));
  const domain = chartDomain(sorted, range);
  const rows = inDomain(sorted, domain);
  if (!rows.length) {
    return `<p class="empty-state">${t('Grafik trafik belum ada datanya pada rentang ini. Data muncul sesudah MikroTik terbaca dan interface uplink dipilih; sampel pertama jadi patokan, grafik bergerak mulai sampel berikutnya.')}</p>`;
  }
  const W = 720; const H = 280; const padL = 58; const padR = 16; const padT = 18; const padB = 36;
  const maxBps = Math.max(1e6, ...rows.flatMap((p) => [Number(p.rx_bps) || 0, Number(p.tx_bps) || 0]));
  // Sumbu atas dibulatkan ke angka enak (1/2/5 x pangkat 10 Mbps).
  const maxMbps = niceScaleMbps(maxBps / 1e6 * 1.15);
  const { start: t0, end: t1 } = domain;
  const x = (ts) => padL + Math.min(1, Math.max(0, (ts - t0) / (t1 - t0))) * (W - padL - padR);
  const y = (bps) => padT + (1 - (Number(bps) || 0) / 1e6 / maxMbps) * (H - padT - padB);
  const seriesSvg = (key, lineCls, dotCls) => pointSegments(rows, domain.rangeSecs, (p) => Number(p[key]))
    .map((seg) => seg.length > 1
      ? `<polyline class="${lineCls}" fill="none" points="${seg.map((pt) => `${x(pt.ts).toFixed(1)},${y(pt.value).toFixed(1)}`).join(' ')}"></polyline>`
      : `<circle class="${dotCls}" cx="${x(seg[0].ts).toFixed(1)}" cy="${y(seg[0].value).toFixed(1)}" r="3.5"></circle>`)
    .join('');
  const grid = [0, 0.25, 0.5, 0.75, 1].map((f) => {
    const gy = padT + (1 - f) * (H - padT - padB);
    return `<line class="mt-chart-grid" x1="${padL}" y1="${gy.toFixed(1)}" x2="${W - padR}" y2="${gy.toFixed(1)}"></line><text class="mt-chart-label" x="${padL - 7}" y="${(gy + 4).toFixed(1)}" text-anchor="end">${esc(axisLabel(maxMbps * f, maxMbps))}</text>`;
  }).join('');
  const last = rows[rows.length - 1];
  const midTs = (t0 + t1) / 2;
  return `<div class="mt-chart-wrap" role="img" aria-label="${esc(title || t('Grafik trafik MikroTik'))}">
    <svg class="mt-chart" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
      ${grid}
      <line class="mt-chart-axis" x1="${padL}" y1="${padT}" x2="${padL}" y2="${H - padB}"></line>
      <line class="mt-chart-axis" x1="${padL}" y1="${H - padB}" x2="${W - padR}" y2="${H - padB}"></line>
      <text class="mt-chart-label" x="${padL - 7}" y="${padT - 5}" text-anchor="end">${axisUnit(maxMbps)}</text>
      ${seriesSvg('rx_bps', 'mt-line-rx', 'mt-dot-rx')}
      ${seriesSvg('tx_bps', 'mt-line-tx', 'mt-dot-tx')}
      <circle class="mt-dot-rx" cx="${x(last.ts).toFixed(1)}" cy="${y(last.rx_bps).toFixed(1)}" r="4"></circle>
      <circle class="mt-dot-tx" cx="${x(last.ts).toFixed(1)}" cy="${y(last.tx_bps).toFixed(1)}" r="4"></circle>
      <text class="mt-chart-label" x="${padL}" y="${H - 12}">${esc(timeLabel(t0, domain.rangeSecs))}</text>
      <text class="mt-chart-label" x="${(W / 2).toFixed(0)}" y="${H - 12}" text-anchor="middle">${esc(timeLabel(midTs, domain.rangeSecs))}</text>
      <text class="mt-chart-label" x="${W - padR}" y="${H - 12}" text-anchor="end">${esc(timeLabel(t1, domain.rangeSecs))}</text>
    </svg></div>
    <div class="mt-legend">
      <span><span class="mt-key mt-key-rx"></span>${t('Download (RX)')} <strong class="mt-rx">${esc(fmtMbps(last.rx_bps))}</strong></span>
      <span><span class="mt-key mt-key-tx"></span>${t('Upload (TX)')} <strong class="mt-tx">${esc(fmtMbps(last.tx_bps))}</strong></span>
      <span class="muted">${esc(t('Skala 0–{max} {unit}', { max: axisLabel(maxMbps, maxMbps), unit: axisUnit(maxMbps) }))}</span>
      <span class="muted"><span class="mt-live-dot"></span>${Date.now() / 1000 - last.ts > 30 ? t('Data cache terakhir, belum ada sampel baru (manual saja)') : t('Data cache manual, tekan Muat ulang untuk sampel baru')} · ${esc(timeLabel(last.ts, domain.rangeSecs))} WIB</span>
    </div>`;
}

function compareChartHtml(compare, range) {
  const colors = ['#f59e0b', '#38bdf8', '#22c55e', '#e879f9', '#f87171', '#a3e635'];
  const rawSeries = (compare || []).map((c, i) => ({
    name: c.name, color: colors[i % colors.length],
    points: (c.series?.points || []).filter(validTrafficPoint)
      .map((p) => ({ ts: Number(p.ts), total: Number(p.rx_bps) + Number(p.tx_bps) }))
      .sort((a, b) => a.ts - b.ts),
  })).filter((s) => s.points.length);
  const domain = chartDomain(rawSeries.flatMap((s) => s.points), range);
  const series = rawSeries
    .map((s) => ({ ...s, points: inDomain(s.points, domain) }))
    .filter((s) => s.points.length);
  if (!series.length) return `<p class="empty-state">${t('Banding antar MikroTik belum ada datanya pada rentang ini.')}</p>`;
  const W = 720; const H = 240; const padL = 58; const padR = 16; const padT = 16; const padB = 34;
  const all = series.flatMap((s) => s.points);
  const maxMbps = niceScaleMbps(Math.max(1, ...all.map((p) => p.total / 1e6)) * 1.15);
  const { start: t0, end: t1 } = domain;
  const x = (ts) => padL + Math.min(1, Math.max(0, (ts - t0) / (t1 - t0))) * (W - padL - padR);
  const y = (bps) => padT + (1 - bps / 1e6 / maxMbps) * (H - padT - padB);
  // Sama seperti grafik utama: jeda data memutus garis, segmen 1 titik
  // tampil sebagai titik.
  const seriesSvg = (s) => pointSegments(s.points, domain.rangeSecs, (p) => p.total)
    .map((seg) => seg.length > 1
      ? `<polyline fill="none" stroke="${s.color}" stroke-width="2.4" stroke-linejoin="round" points="${seg.map((pt) => `${x(pt.ts).toFixed(1)},${y(pt.value).toFixed(1)}`).join(' ')}"></polyline>`
      : `<circle fill="${s.color}" cx="${x(seg[0].ts).toFixed(1)}" cy="${y(seg[0].value).toFixed(1)}" r="3.5"></circle>`)
    .join('');
  return `<div class="mt-chart-wrap" role="img" aria-label="${esc(t('Grafik banding antar MikroTik'))}"><svg class="mt-chart" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
    ${[0, 0.25, 0.5, 0.75, 1].map((f) => `<line class="mt-chart-grid" x1="${padL}" y1="${(padT + (1 - f) * (H - padT - padB)).toFixed(1)}" x2="${W - padR}" y2="${(padT + (1 - f) * (H - padT - padB)).toFixed(1)}"></line>
      <text class="mt-chart-label" x="${padL - 7}" y="${(padT + (1 - f) * (H - padT - padB) + 4).toFixed(1)}" text-anchor="end">${esc(axisLabel(maxMbps * f, maxMbps))}</text>`).join('')}
    <text class="mt-chart-label" x="${padL - 7}" y="${padT - 4}" text-anchor="end">${axisUnit(maxMbps)}</text>
    ${series.map(seriesSvg).join('')}
    <text class="mt-chart-label" x="${padL}" y="${H - 10}">${esc(timeLabel(t0, domain.rangeSecs))}</text>
    <text class="mt-chart-label" x="${(W / 2).toFixed(0)}" y="${H - 10}" text-anchor="middle">${esc(timeLabel((t0 + t1) / 2, domain.rangeSecs))}</text>
    <text class="mt-chart-label" x="${W - padR}" y="${H - 10}" text-anchor="end">${esc(timeLabel(t1, domain.rangeSecs))}</text>
  </svg></div>
  <div class="mt-legend">${series.map((s) => `<span><span class="mt-key" style="background:${s.color}"></span>${esc(s.name)} (${t('Total Download+Upload')}) <strong>${esc(fmtMbps(s.points[s.points.length - 1].total))}</strong></span>`).join('')}<span class="muted">${esc(t('Skala 0–{max} {unit}', { max: axisLabel(maxMbps, maxMbps), unit: axisUnit(maxMbps) }))}</span></div>`;
}

function statusTag(r) {
  if (!r.enabled) return `<span class="tag tag-warn">${t('Nonaktif')}</span>`;
  // Poll gagal sesaat (<2 menit): bukan offline, data terakhir
  // ditahan berlabel basi + umur.
  if (r.data_stale) return `<span class="tag tag-warn">${esc(t('Online · data basi {n} detik', { n: r.data_age_secs ?? 0 }))}</span>`;
  if (r.last_status === 'online') return `<span class="tag tag-on">Online</span>`;
  if (r.last_status === 'offline') return `<span class="tag tag-off">Offline</span>`;
  return `<span class="tag tag-warn">${t('Belum dicek')}</span>`;
}

function routerForm(isAdmin) {
  if (!isAdmin) return '';
  return `<section id="mtFormPanel" class="panel mb-12 mt-no-print" hidden><div class="panel-body">
    <h2 id="mtFormTitle">${t('Tambah MikroTik')}</h2>
    <input id="mtFormId" type="hidden" value="">
    <div class="form-grid">
      <div class="field"><label for="mtFormName">${t('Nama MikroTik (bebas)')}</label>
        <input id="mtFormName" maxlength="80" placeholder="${t('mis. PPPoE Utama / Voucher / Cabang')}">
        <p class="field-hint">${t('Nama harus unik: tidak boleh sama dengan MikroTik lain.')}</p></div>
      <div class="field"><label for="mtFormHost">${t('Alamat IP / host')}</label>
        <input id="mtFormHost" class="mono" placeholder="192.168.4.1">
        <p class="field-hint">${t('Alamat + port harus unik: router yang sama tidak bisa ditambah dua kali.')}</p></div>
      <div class="field"><label for="mtFormPort">${t('Port API (biasanya 8728)')}</label>
        <input id="mtFormPort" class="mono" type="number" min="1" max="65535" value="8728">
        <p class="field-hint">${t('Aktifkan IP > Services > api di MikroTik, batasi Available From ke IP ACS. RouterOS 6 dan 7 sama-sama bisa.')}</p></div>
      <div class="field"><label for="mtFormUsername">${t('Username MikroTik')}</label>
        <input id="mtFormUsername" class="mono" autocomplete="off" placeholder="acs"></div>
      <div class="field"><label for="mtFormPassword">${t('Kata sandi MikroTik (tersamar)')}</label>
        <input id="mtFormPassword" type="password" autocomplete="new-password" value="" placeholder="${t('Belum diisi')}">
        <p class="field-hint" id="mtPasswordHint">${t('Tidak pernah ditampilkan lagi. Kosong saat edit berarti kata sandi lama dipertahankan.')}</p></div>
      <div class="field"><label for="mtFormEnabled">${t('Status pemantauan')}</label>
        <select id="mtFormEnabled"><option value="true">${t('Aktif')}</option><option value="false">${t('Nonaktif')}</option></select></div>
      <div class="field"><label for="mtFormCapacity">${t('Kapasitas uplink (Mbps, untuk prediksi)')}</label>
        <input id="mtFormCapacity" class="mono" type="number" min="0" step="any" value="" placeholder="${t('mis. 1000')}" title="${t('mis. 1000, kosong = belum diketahui')}"></div>
      <div class="field"><label for="mtFormPing">${t('Target ping (kosong = gateway)')}</label>
        <input id="mtFormPing" class="mono" placeholder="${t('mis. 1.1.1.1 atau IP gateway')}"></div>
      <div class="field"><label for="mtFormLocation">${t('Lokasi (untuk peta)')}</label>
        <input id="mtFormLocation" maxlength="160" placeholder="${t('mis. Kantor pusat / tower cabang')}"></div>
      <div class="field"><label for="mtFormLat">${t('Latitude (opsional)')}</label>
        <input id="mtFormLat" class="mono" type="number" step="any" placeholder="-7.123456"></div>
      <div class="field"><label for="mtFormLng">${t('Longitude (opsional)')}</label>
        <input id="mtFormLng" class="mono" type="number" step="any" placeholder="109.123456"></div>
      <div class="field"><label for="mtFormBackup">${t('Backup config terjadwal (.rsc)')}</label>
        <select id="mtFormBackup"><option value="false">${t('Nonaktif')}</option><option value="true">${t('Aktif, tiap hari')}</option></select>
        <p class="field-hint">${t('Butuh service FTP aktif di MikroTik. Berkas tersimpan di server ACS, hanya admin yang bisa mengunduh.')}</p></div>
      <div class="field"><label for="mtFormBackupTime">${t('Jam backup (WIB)')}</label>
        <input id="mtFormBackupTime" type="time" value="03:00"></div>
    </div>
    <h3>${t('Interface WAN / uplink yang dihitung')}</h3>
    <p class="muted">${t('Klik Tes koneksi dulu, lalu centang interface uplink (boleh lebih dari satu). Grafik dan total hari/minggu/bulan hanya menghitung interface yang dicentang.')}</p>
    <div id="mtFormInterfaces" class="mt-iface-list"><p class="muted">${t('Belum ada daftar interface. Isi alamat + username + kata sandi, lalu klik Tes koneksi.')}</p></div>
    <div class="row-wrap mt-12">
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-test">${t('Tes koneksi')}</button>
      <button type="button" class="btn btn-sm" data-action="mt-save">${t('Simpan MikroTik')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-form-cancel">${t('Batal')}</button>
    </div>
    <div id="mtFormRes" class="result-text"></div>
  </div></section>`;
}

export function mtInterfaceCheckboxes(interfaces, selected) {
  const sel = new Set(selected || []);
  if (!interfaces?.length) return `<p class="muted">${t('Interface belum terbaca dari router.')}</p>`;
  return interfaces.map((i) => `<label class="mt-iface-item">
    <input type="checkbox" data-mt-iface value="${esc(i.name)}" ${sel.has(i.name) ? 'checked' : ''}>
    <span><strong>${esc(i.name)}</strong> <small class="muted">${esc(i.type || '')}${i.disabled ? ` · ${t('nonaktif di router')}` : i.running ? ` · ${t('berjalan')}` : ''}</small>
    <small class="muted" style="display:block">${t('kumulatif sejak counter interface reset')}: RX ${esc(fmtBytes(i.rx_bytes))} · TX ${esc(fmtBytes(i.tx_bytes))} · Total ${esc(fmtTotalBytes(i.rx_bytes, i.tx_bytes))}${i.comment ? ` · ${esc(i.comment)}` : ''}</small></span>
  </label>`).join('');
}

function liveHtml(d) {
  const routers = d.routers || [];
  const totals = d.totals || {};
  const isAdmin = state.role === 'admin';
  const range = d.range_secs || state.mtRange || 3600;
  const selected = routers.find((r) => String(r.id) === String(state.mtRouter)) || routers[0] || null;
  if (selected) state.mtRouter = selected.id;
  const ranges = [[3600, t('1 jam')], [86400, t('24 jam')], [604800, t('7 hari')], [2592000, t('30 hari')]];
  const alerts = d.alerts || [];
  const selIfaces = selected?.interfaces || [];
  const usage = selected?.usage || {};
  const peak = selected?.peak_prediction || {};
  const pred = predictionView(peak.prediction || {});
  const topSession = (selected?.top_users || []).slice(0, 10);
  const topToday = selected?.top_users_today || [];

  const stat = (label, value, sub = '', cls = '') =>
    `<div class="mt-stat"><small>${esc(label)}</small><strong class="${cls}">${value}</strong>${sub ? `<span class="mt-sub">${sub}</span>` : ''}</div>`;

  return `
  ${alerts.length ? `<section class="panel mb-12"><div class="panel-body">
    <h2>${t('Peringatan MikroTik')}</h2>
    ${alerts.map((a) => `<div class="mt-alert ${esc(a.level || '')}"><strong>${esc(a.title)}</strong><div class="muted">${esc(a.detail ? friendlyMtError(a.detail) : '')}</div></div>`).join('')}
  </div></section>` : ''}

  <div class="mt-stat-grid">
    ${stat(t('MikroTik online'), routers.length ? `${totals.online || 0} / ${totals.routers || 0}` : t('belum ada MikroTik'), routers.length ? (totals.offline ? `${totals.offline} offline` : totals.data_stale ? esc(t('data terakhir basi, umur tertua {n} detik (poll gagal sesaat)', { n: totals.max_data_age_secs ?? 0 })) : t('semua yang aktif terhubung')) : t('tambah MikroTik dulu'))}
    ${stat(totals.traffic_stale ? t('Total Download data terakhir') : t('Total Download sekarang'), routers.length ? esc(fmtMbps(totals.rx_bps)) : t('belum diketahui'), totals.traffic_stale ? esc(t('gabungan semua MikroTik · basi, umur tertua {n} detik', { n: totals.max_data_age_secs ?? 0 })) : t('gabungan semua MikroTik'), 'mt-rx')}
    ${stat(totals.traffic_stale ? t('Total Upload data terakhir') : t('Total Upload sekarang'), routers.length ? esc(fmtMbps(totals.tx_bps)) : t('belum diketahui'), totals.traffic_stale ? esc(t('gabungan semua MikroTik · basi, umur tertua {n} detik', { n: totals.max_data_age_secs ?? 0 })) : t('gabungan semua MikroTik'), 'mt-tx')}
    ${stat(t('PPPoE aktif'), fmtNumOrUnknown(totals.ppp_active),
      totals.ppp_total == null ? t('total pelanggan belum diketahui') : `${t('dari')} ${esc(totals.ppp_total)} · offline ${fmtNumOrUnknown(totals.ppp_offline)} · isolir ${totals.ppp_isolir == null ? t('belum diketahui') : esc(totals.ppp_isolir)}`)}
    ${stat(t('Voucher aktif'), fmtNumOrUnknown(totals.hotspot_active),
      totals.hotspot_total == null ? t('total voucher belum diketahui') : `${t('dari')} ${esc(totals.hotspot_total)} · offline ${fmtNumOrUnknown(totals.hotspot_offline)} · isolir ${totals.hotspot_isolir == null ? t('belum diketahui') : esc(totals.hotspot_isolir)}`)}
  </div>
  <p class="muted mb-12">${t('PPPoE dan voucher dihitung terpisah dari MikroTik (ppp active / hotspot active). Isolir terdeteksi dari profil/address-list MikroTik, belum terverifikasi Billing; sebagian bisa masih aktif. Bila sumber tidak terbaca tampil belum diketahui, bukan nol karangan.')}${d.generated_at ? ` ${t('Angka ringkasan dan tabel di bawah satu sumber data cache jam {time}', { time: esc(formatDateTime(d.generated_at)) })} (${liveAgeHtml(d.generated_at, 'age')}); ${t('halaman lain yang dimuat manual pada jam berbeda bisa beda sedikit karena voucher terus berubah.')}` : ` ${t('Jam data cache belum dikirim server.')}`}</p>

  <section class="panel mb-12"><div class="panel-head"><div>
    <h2>${t('Grafik trafik')}</h2>
    <p>${selected ? `${esc(selected.name)}${state.mtInterface ? ` · interface ${esc(state.mtInterface)}` : ` · ${t('interface uplink terpilih')}: ${esc((selected.selected_interfaces || []).join(', ') || t('belum dipilih'))}`}` : t('Belum ada MikroTik')}</p>
  </div>
  <div class="row-wrap mt-no-print">
    <select id="mtRouterSelect" class="input-compact" data-change="mt-router" aria-label="${t('Pilih MikroTik')}">
      ${routers.map((r) => `<option value="${r.id}" ${selected && String(r.id) === String(selected.id) ? 'selected' : ''}>${esc(r.name)}</option>`).join('')}
    </select>
    <select id="mtInterfaceSelect" class="input-compact" data-change="mt-interface" aria-label="${t('Pilih interface')}">
      <option value="" ${!state.mtInterface ? 'selected' : ''}>${t('Uplink terpilih (gabungan)')}</option>
      ${selIfaces.map((i) => `<option value="${esc(i.name)}" ${state.mtInterface === i.name ? 'selected' : ''}>${esc(i.name)}</option>`).join('')}
    </select>
    <span class="mt-range-btns" role="group" aria-label="${t('Rentang grafik trafik')}">${ranges.map(([v, label]) =>
      `<button type="button" class="btn btn-ghost btn-sm" data-action="mt-range" data-range="${v}" aria-pressed="${range === v}">${label}</button>`).join('')}</span>
  </div></div>
  <div class="panel-body">
    ${selected && !(selected.selected_interfaces || []).length && !state.mtInterface
      ? `<p class="text-danger">${t('Interface uplink belum dipilih untuk MikroTik ini. Klik Edit, Tes koneksi, centang interface WAN/uplink, lalu Simpan. Tanpa itu grafik dan total belum bisa dihitung.')}</p>` : ''}
    ${trafficChartHtml(d.series?.points, range, selected ? `${t('Grafik trafik')} ${selected.name}` : '')}
    ${selected ? `<div class="mt-stat-grid mt-12">
      ${stat(t('Pemakaian hari ini'), usageBreakdown(usage.today),
        // data_since = hari pertama total benar-benar tercatat. Bila
        // itu sebelum hari ini, total hari ini tetap "sejak hari ini",
        // bukan sejak tanggal lama itu.
        !usage.today?.since ? t('belum ada data tercatat')
          : (selected.data_since && String(selected.data_since).slice(0, 10) >= usage.today.since
            ? `${t('data tercatat sejak')} ${esc(String(selected.data_since).slice(0, 10))}`
            : `${t('sejak')} ${esc(usage.today.since)}`))}
      ${stat(t('Pemakaian minggu ini'), usageBreakdown(usage.week), usage.week?.since ? `${t('sejak')} ${esc(usage.week.since)}` : t('belum ada data tercatat'))}
      ${stat(t('Pemakaian bulan ini'), usageBreakdown(usage.month), usage.month?.since ? `${t('sejak')} ${esc(usage.month.since)}` : t('belum ada data tercatat'))}
      ${stat('CPU / RAM', `${selected.cpu_load == null ? t('belum diketahui') : esc(formatNumber(selected.cpu_load)) + '%'} / ${selected.ram_pct == null ? t('belum diketahui') : esc(formatNumber(selected.ram_pct)) + '%'}`,
        `${t('suhu')} ${esc(temperatureText(selected.temperature, 0))} · uptime ${esc(mtText(selected.uptime))}`)}
      ${stat(t('Ping gateway/target'), selected.ping_ms == null ? t('belum diketahui') : `${esc(formatNumber(selected.ping_ms, 1))} ms`,
        `${t('hilang')} ${selected.ping_loss == null ? t('belum diketahui') : esc(formatNumber(selected.ping_loss)) + '%'} · ${esc(selected.ping_target_used || selected.gateway || t('target belum terbaca'))}`)}
    </div>
    <p class="muted">${t('Pemakaian dihitung dari counter byte interface terpilih yang disimpan berkala di server ACS (selisih antar sampel, tahan counter reset/reboot). Download = RX masuk router, Upload = TX keluar router, Total = Download+Upload; bila salah satu belum terbaca, Total tampil belum diketahui, bukan nol. Bila data baru mulai hari ini, hari/minggu/bulan bisa sama. Jangan pilih interface fisik+VLAN+PPPoE yang membawa trafik sama sekaligus, nanti terhitung ganda.')}</p>` : ''}
  </div></section>

  <section class="panel mb-12"><div class="panel-head"><div><h2>${t('Semua MikroTik')}</h2>
    <p>${t('Ringkasan tiap router: status, trafik sekarang, CPU, RAM, uptime, suhu, PPPoE, voucher, ping.')}</p></div></div>
  <div class="panel-body">
  ${routers.length ? `<div class="table-wrap mt-table-wrap"><table class="mt-table"><thead><tr>
    <th>${t('Nama')}</th><th>Status</th><th>${t('Download')}</th><th>${t('Upload')}</th><th>CPU</th><th>RAM</th>
    <th>Uptime</th><th>${t('Suhu')}</th><th>PPPoE</th><th>Voucher</th><th>Ping</th><th>${t('Pemakaian hari ini')}</th><th class="mt-action-head mt-no-print">${t('Aksi')}</th>
  </tr></thead><tbody>
  ${routers.map((r) => `<tr>
    <td data-label="${t('Nama')}"><strong>${esc(r.name)}</strong><small class="muted" style="display:block">${esc(r.host)}:${esc(r.port)} · ${esc(mtText(r.board))} · ${esc(mtText(r.version))}</small>
      ${r.last_error && r.last_status === 'offline' ? `<small class="text-danger" style="display:block">${esc(friendlyMtError(r.last_error))}</small>` : ''}
      ${r.data_stale ? `<small class="muted" style="display:block">${esc(t('Poll manual terakhir gagal sesaat, belum dinyatakan offline. Data cache terakhir berumur {n} detik saat dimuat.', { n: r.data_age_secs ?? 0 }))}</small>` : ''}</td>
    <td data-label="Status">${statusTag(r)}<small class="muted" style="display:block">${r.last_seen_at ? esc(formatDateTime(r.last_seen_at)) : t('belum pernah terbaca')}</small></td>
    <td data-label="${t('Download')}" class="mt-rx"><strong>${esc(fmtMbps(r.rx_bps))}</strong></td>
    <td data-label="${t('Upload')}" class="mt-tx"><strong>${esc(fmtMbps(r.tx_bps))}</strong></td>
    <td data-label="CPU">${r.cpu_load == null ? t('belum diketahui') : esc(formatNumber(r.cpu_load)) + '%'}</td>
    <td data-label="RAM">${r.ram_pct == null ? t('belum diketahui') : esc(formatNumber(r.ram_pct)) + '%'}</td>
    <td data-label="Uptime">${esc(mtText(r.uptime))}</td>
    <td data-label="${t('Suhu')}">${esc(temperatureText(r.temperature, 0))}</td>
    <td data-label="PPPoE">${fmtNumOrUnknown(r.ppp_active)}${r.ppp_total == null ? '' : ` / ${esc(formatNumber(r.ppp_total))}`}<small class="muted" style="display:block">offline ${fmtNumOrUnknown(r.ppp_offline)} · isolir ${r.ppp_isolir == null ? t('belum diketahui') : esc(formatNumber(r.ppp_isolir))}</small></td>
    <td data-label="Voucher">${fmtNumOrUnknown(r.hotspot_active)}${r.hotspot_total == null ? '' : ` / ${esc(formatNumber(r.hotspot_total))}`}<small class="muted" style="display:block">offline ${fmtNumOrUnknown(r.hotspot_offline)} · isolir ${r.hotspot_isolir == null ? t('belum diketahui') : esc(formatNumber(r.hotspot_isolir))}</small></td>
    <td data-label="Ping">${r.ping_ms == null ? t('belum diketahui') : esc(formatNumber(r.ping_ms, 1)) + ' ms'}<small class="muted" style="display:block">${t('hilang')} ${r.ping_loss == null ? t('belum diketahui') : esc(formatNumber(r.ping_loss)) + '%'}</small></td>
    <td data-label="${t('Pemakaian hari ini')}">${t('Download')} ${esc(fmtBytes(r.usage?.today?.rx_bytes))}<small class="muted" style="display:block">${t('Upload')} ${esc(fmtBytes(r.usage?.today?.tx_bytes))}</small><small class="muted" style="display:block">Total ${esc(fmtTotalBytes(r.usage?.today?.rx_bytes, r.usage?.today?.tx_bytes))}</small></td>
    <td data-label="" class="mt-no-print mt-action-cell"><div class="mt-actions">
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-select" data-id="${r.id}">${t('Grafik')}</button>
      ${isAdmin ? `<button type="button" class="btn btn-ghost btn-sm" data-action="mt-edit" data-id="${r.id}">${t('Edit')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-toggle" data-id="${r.id}">${r.enabled ? t('Nonaktifkan') : t('Aktifkan')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-poll" data-id="${r.id}">${t('Cek sekarang')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-backup" data-id="${r.id}">${t('Backup config')}</button>
      ${getMtPendingDelete() && String(getMtPendingDelete().id) === String(r.id) ? '' : `<button type="button" class="btn btn-ghost btn-sm btn-danger-ghost mt-delete-btn" aria-label="${esc(t('Hapus MikroTik {label}', { label: r.name || '' }))}" data-action="mt-delete" data-id="${r.id}" data-name="${esc(r.name)}">${t('Hapus')}</button>`}` : ''}
    </div>${isAdmin && getMtPendingDelete() && String(getMtPendingDelete().id) === String(r.id) ? mtDeleteConfirmHtml(r) : ''}</td>
  </tr>`).join('')}
  </tbody></table></div>` : `<p class="empty-state">${isAdmin
    ? t('Belum ada MikroTik. Klik Tambah MikroTik, isi IP + username + kata sandi, Tes koneksi, centang interface uplink, lalu Simpan.')
    : t('Belum ada MikroTik. Minta admin menambahkan MikroTik di menu ini.')}</p>`}
  </div></section>

  ${(() => {
    const sum = (key) => routers.every((r) => r[key] !== null && r[key] !== undefined)
      ? routers.reduce((acc, r) => acc + Number(r[key] || 0), 0) : null;
    const rows = [
      [t('Voucher aktif'), totals.hotspot_active, sum('hotspot_active')],
      [t('PPPoE aktif'), totals.ppp_active, sum('ppp_active')],
    ].filter(([, total, table]) => total !== null && total !== undefined && table !== null);
    if (!rows.length) return '';
    return `<p class="muted mb-12">${rows.map(([label, total, table]) => Number(total) === table
      ? esc(t('Rekonsiliasi {label}: ringkasan {total} = jumlah tabel per router {table} (satu sumber, jam data sama).', { label, total, table }))
      : esc(t('Rekonsiliasi {label}: ringkasan {total}, jumlah tabel per router {table} — selisih {diff} karena ada router basi/belum terbaca; angka ringkasan dari server yang dipakai, jam data sama.', { label, total, table, diff: Math.abs(Number(total) - table) }))).join(' ')}</p>`;
  })()}
  <section class="panel mb-12"><div class="panel-head"><div>
    <h2>${t('Banding antar MikroTik')}</h2><p>${t('Total trafik (Download+Upload) tiap router pada rentang yang dipilih. Jeda data memutus garis, tidak disambung.')}</p></div></div>
    <div class="panel-body">${routers.length > 1
      ? compareChartHtml(d.compare, range)
      : `<p class="empty-state">${routers.length === 1
        ? t('Banding antar MikroTik butuh minimal 2 MikroTik; sekarang baru 1 yang tercatat. Tambah MikroTik kedua agar grafik banding tampil di sini.')
        : t('Banding antar MikroTik belum bisa ditampilkan: belum ada MikroTik tercatat. Bagian ini tampil otomatis sesudah minimal 2 MikroTik ditambahkan.')}</p>`}</div></section>

  <div class="mt-stat-grid" style="grid-template-columns:repeat(auto-fit,minmax(300px,1fr))">
    <section class="panel"><div class="panel-body">
      <h2>${t('Pengguna trafik terbesar')}${selected ? ` · ${esc(selected.name)}` : ''}</h2>
      <p class="muted">${t('Sesi aktif sekarang, diurutkan dari Total terbesar. Angka Download/Upload/Total kumulatif sejak pengguna login (lihat Uptime), bukan kecepatan dan bukan pemakaian hari ini. Queue duplikat sesi dan queue induk @@ tidak ditampilkan. Download = ke pengguna, Upload = dari pengguna; bila salah satu belum terbaca, Total belum diketahui.')}</p>
      ${!selected ? `<p class="empty-state">${t('Belum ada MikroTik tercatat, jadi pengguna trafik terbesar belum diketahui.')}</p>`
        : selected.top_users_usable === false ? `<p class="empty-state">${t('Router offline atau data basi: sesi pengguna terakhir tidak ditampilkan sebagai sesi sekarang. Catatan terbesar hari ini di bawah tetap data historis tercatat ACS.')}</p>`
        : selected.top_users_stale ? `<p class="muted">${esc(t('Data sesi cache terakhir basi, berumur {n} detik saat dimuat (poll manual gagal sesaat, belum dinyatakan offline).', { n: selected.data_age_secs ?? 0 }))}</p>` + (topSession.length ? `<div class="table-wrap"><table class="mt-table"><thead><tr><th>${t('Pengguna')}</th><th>${t('Jenis')}</th><th>${t('Download sejak login')}</th><th>${t('Upload sejak login')}</th><th>${t('Total sejak login')}</th><th>Uptime</th></tr></thead><tbody>
        ${topSession.map((u) => `<tr><td data-label="${t('Pengguna')}"><strong>${esc(mtText(u.username))}</strong><small class="muted" style="display:block">${esc([u.address,u.mac].filter(Boolean).join(' · '))}</small></td>
          <td data-label="${t('Jenis')}">${esc(u.kind)}</td>
          <td data-label="${t('Download sejak login')}">${esc(fmtBytes(u.rx_bytes))}</td>
          <td data-label="${t('Upload sejak login')}">${esc(fmtBytes(u.tx_bytes))}</td><td data-label="${t('Total sejak login')}"><strong>${esc(fmtTotalBytes(u.rx_bytes, u.tx_bytes))}</strong></td>
          <td data-label="Uptime">${esc(mtText(u.uptime))}</td></tr>`).join('')}
      </tbody></table></div>` : `<p class="empty-state">${t('Pengguna aktif belum terbaca dari router ini.')}</p>`)
        : topSession.length ? `<div class="table-wrap"><table class="mt-table"><thead><tr><th>${t('Pengguna')}</th><th>${t('Jenis')}</th><th>${t('Download sejak login')}</th><th>${t('Upload sejak login')}</th><th>${t('Total sejak login')}</th><th>Uptime</th></tr></thead><tbody>
        ${topSession.map((u) => `<tr><td data-label="${t('Pengguna')}"><strong>${esc(mtText(u.username))}</strong><small class="muted" style="display:block">${esc([u.address,u.mac].filter(Boolean).join(' · '))}</small></td>
          <td data-label="${t('Jenis')}">${esc(u.kind)}</td>
          <td data-label="${t('Download sejak login')}">${esc(fmtBytes(u.rx_bytes))}</td>
          <td data-label="${t('Upload sejak login')}">${esc(fmtBytes(u.tx_bytes))}</td><td data-label="${t('Total sejak login')}"><strong>${esc(fmtTotalBytes(u.rx_bytes, u.tx_bytes))}</strong></td>
          <td data-label="Uptime">${esc(mtText(u.uptime))}</td></tr>`).join('')}
      </tbody></table></div>` : `<p class="empty-state">${t('Pengguna aktif belum terbaca dari router ini.')}</p>`}
      <h3>${t('Pemakaian terbesar hari ini (tercatat ACS, bukan sejak login)')}</h3>
      ${topToday.length ? `<ol>${topToday.map((u) => `<li><strong>${esc(u.username)}</strong> (${esc(u.kind)}) · ${t('Download')} ${esc(fmtBytes(u.rx_bytes))} · ${t('Upload')} ${esc(fmtBytes(u.tx_bytes))} · Total ${esc(fmtTotalBytes(u.rx_bytes, u.tx_bytes, u.total_bytes))}</li>`).join('')}</ol>`
        : `<p class="muted">${selected ? t('Belum ada catatan pemakaian per pengguna hari ini.') : t('Belum diketahui: belum ada MikroTik tercatat.')}</p>`}
    </div></section>

    <section class="panel"><div class="panel-body">
      <h2>${t('Puncak jam sibuk & prediksi kapasitas')}${selected ? ` · ${esc(selected.name)}` : ''}</h2>
      ${!selected ? `<p class="empty-state">${t('Belum ada MikroTik tercatat, jadi puncak jam sibuk dan prediksi kapasitas belum diketahui.')}</p>`
        : `${peak.peak_hour && Number.isFinite(Number(peak.peak_hour.hour_wib)) ? `<p>${t('Jam tersibuk (rata-rata jam yang sama selama 7 hari terakhir):')} <strong>${esc(String(Number(peak.peak_hour.hour_wib)).padStart(2, '0'))}.00–${esc(String((Number(peak.peak_hour.hour_wib) + 1) % 24).padStart(2, '0'))}.00 WIB</strong> · ${t('Download')} ${esc(fmtMbps(peak.peak_hour.rx_bps))} · ${t('Upload')} ${esc(fmtMbps(peak.peak_hour.tx_bps))}</p>`
        : `<p class="muted">${t('Puncak jam sibuk belum diketahui: riwayat trafik belum cukup.')}</p>`}
      ${pred.known ? `<p>${t('Puncak hari penuh terakhir sekitar')} <strong>${esc(formatNumber(pred.peak))} Mbps</strong>,
        ${t('tren')} ${esc(formatNumber(pred.growth))} Mbps/${t('hari')} (${esc(formatNumber(pred.days))} ${t('hari data')}).</p>
        ${pred.capacityKnown ? `<p>${t('Kapasitas uplink')} ${esc(formatNumber(pred.capacity))} Mbps${pred.capacityUsedPct != null ? ` · ${t('terpakai')} ${esc(formatNumber(pred.capacityUsedPct))}%` : ''}
          ${pred.eta80 != null ? (pred.eta80 <= 0 ? `· ${t('sudah mencapai 80% kapasitas')}` : `· ${t('perkiraan 80% dalam')} ${esc(formatNumber(pred.eta80))} ${t('hari')}`) : ''}
          ${pred.eta100 != null ? (pred.eta100 <= 0 ? `· ${t('sudah mencapai kapasitas penuh')}` : `· ${t('perkiraan penuh dalam')} ${esc(formatNumber(pred.eta100))} ${t('hari')}`) : ''}</p>`
        : `<p class="muted">${t('Kapasitas uplink belum diketahui (belum diisi di form MikroTik), jadi persen kapasitas dan perkiraan penuh belum bisa dihitung.')}</p>`}`
        : `<p class="muted">${esc(pred.note)}</p>
        ${pred.capacityKnown ? '' : `<p class="muted">${t('Kapasitas uplink belum diketahui (belum diisi di form MikroTik).')}</p>`}`}
      ${pred.known && pred.capacityKnown && pred.note ? `<p class="muted">${esc(pred.note)}</p>` : ''}`}
      <h3>${t('Riwayat offline')}${selected ? ` · ${esc(selected.name)}` : ''}</h3>
      ${!selected ? `<p class="muted">${t('Belum diketahui: belum ada MikroTik tercatat.')}</p>`
        : (selected.events || []).length ? `<ol>${selected.events.slice(0, 10).map((e) => `<li>
        <strong>${esc(formatDateTime(e.started_at))}</strong> s/d ${e.ended_at ? esc(formatDateTime(e.ended_at)) : t('sekarang (masih offline)')}
        <small class="muted" style="display:block">${esc(e.detail ? friendlyMtError(e.detail) : '')}</small></li>`).join('')}</ol>`
        : `<p class="muted">${t('Belum ada riwayat offline tercatat untuk router ini.')}</p>`}
    </div></section>

    <section class="panel"><div class="panel-body">
      <h2>${t('Trafik per interface')}${selected ? ` · ${esc(selected.name)}` : ''}</h2>
      <p class="muted">${t('Semua interface yang terbaca dari router. RX/TX/Total kumulatif sejak counter interface terakhir reset (router/interface restart), bukan pemakaian hari ini. Klik Grafik untuk melihat grafik interface itu; pilihan tersimpan di alamat halaman, jadi tidak hilang sesudah reload.')}</p>
      ${!selected ? `<p class="empty-state">${t('Belum ada MikroTik tercatat, jadi daftar interface belum diketahui.')}</p>`
        : selIfaces.length ? `<div class="table-wrap"><table class="mt-table"><thead><tr><th>Interface</th><th>${t('Jenis')}</th><th>Status</th><th>${t('RX masuk router (kumulatif)')}</th><th>${t('TX keluar router (kumulatif)')}</th><th>${t('Total (kumulatif)')}</th><th></th></tr></thead><tbody>
        ${selIfaces.map((i) => `<tr>
          <td data-label="Interface"><strong>${esc(i.name)}</strong>${(selected.selected_interfaces || []).includes(i.name) ? ` <span class="tag tag-on">${t('uplink terpilih')}</span>` : ''}${state.mtInterface === i.name ? ` <span class="tag tag-warn">${t('grafik aktif')}</span>` : ''}${i.comment ? `<small class="muted" style="display:block">${esc(i.comment)}</small>` : ''}</td>
          <td data-label="${t('Jenis')}">${esc(mtText(i.type))}</td>
          <td data-label="Status">${i.disabled ? t('nonaktif di router') : i.running ? t('berjalan') : t('tidak berjalan')}</td>
          <td data-label="${t('RX masuk router (kumulatif)')}">${esc(fmtBytes(i.rx_bytes))}</td>
          <td data-label="${t('TX keluar router (kumulatif)')}">${esc(fmtBytes(i.tx_bytes))}</td>
          <td data-label="${t('Total (kumulatif)')}">${esc(fmtTotalBytes(i.rx_bytes, i.tx_bytes))}</td>
          <td data-label="" class="mt-no-print"><button type="button" class="btn btn-ghost btn-sm" data-action="mt-interface-pick" data-interface="${esc(i.name)}">${t('Grafik')}</button></td>
        </tr>`).join('')}
      </tbody></table></div>`
        : `<p class="empty-state">${t('Interface belum terbaca dari router ini. Klik Cek sekarang atau Edit lalu Tes koneksi.')}</p>`}
    </div></section>

    <section class="panel"><div class="panel-body">
      <h2>${t('Ping gateway/target')}${selected ? ` · ${esc(selected.name)}` : ''}</h2>
      ${!selected ? `<p class="empty-state">${t('Belum ada MikroTik tercatat, jadi ping gateway/target belum diketahui.')}</p>`
        : `<div class="mt-stat-grid">
        ${stat(t('Ping sekarang'), selected.ping_ms == null ? t('belum diketahui') : `${esc(formatNumber(selected.ping_ms, 1))} ms`,
          `${t('target')} ${esc(selected.ping_target_used || selected.gateway || t('belum terbaca'))}`)}
        ${stat(t('Paket hilang'), selected.ping_loss == null ? t('belum diketahui') : `${esc(selected.ping_loss)}%`,
          esc(fmtPingChecked(selected.last_ping_at)))}
        ${stat('PPPoE', `${fmtNumOrUnknown(selected.ppp_active)}${selected.ppp_total == null ? '' : ` / ${esc(formatNumber(selected.ppp_total))}`}`,
          `offline ${fmtNumOrUnknown(selected.ppp_offline)} · isolir ${selected.ppp_isolir == null ? t('belum diketahui') : esc(formatNumber(selected.ppp_isolir))}`)}
        ${stat('Voucher', `${fmtNumOrUnknown(selected.hotspot_active)}${selected.hotspot_total == null ? '' : ` / ${esc(formatNumber(selected.hotspot_total))}`}`,
          `offline ${fmtNumOrUnknown(selected.hotspot_offline)} · isolir ${selected.hotspot_isolir == null ? t('belum diketahui') : esc(formatNumber(selected.hotspot_isolir))}`)}
      </div>
      <p class="muted">${t('PPPoE dan voucher router ini dihitung terpisah (ppp active / hotspot active); isolir hanya bila profil atau address-list isolir terbaca di router.')}</p>`}
    </div></section>
  </div>

  ${isAdmin ? `<section class="panel mb-12 mt-no-print"><div class="panel-body">
    <h2>${t('Backup config MikroTik (.rsc)')}${selected ? ` · ${esc(selected.name)}` : ''}</h2>
    ${!selected ? `<p class="empty-state">${t('Belum ada MikroTik tercatat. Backup config tampil di sini sesudah MikroTik ditambahkan; berkas tersimpan di server ACS dan hanya admin yang bisa mengunduh.')}</p>`
      : `<p class="muted">${t('Jadwal:')} ${selected.backup_enabled ? `${t('aktif tiap hari jam')} ${esc(selected.backup_time)} WIB` : t('Nonaktif (setelan Anda, tidak diubah aplikasi; atur di Edit bila ingin terjadwal)')}.
    ${t('Berkas tersimpan di server ACS dan hanya admin yang bisa mengunduh.')}</p>
    <button type="button" class="btn btn-sm" data-action="mt-backup" data-id="${selected.id}">${t('Backup config sekarang')}</button>
    ${(selected.backups || []).length ? `<div class="table-wrap mt-12"><table class="mt-table"><thead><tr><th>${t('Berkas')}</th><th>${t('Jenis')}</th><th>${t('Ukuran')}</th><th>${t('Dibuat')}</th><th></th></tr></thead><tbody>
      ${selected.backups.map((b) => `<tr><td data-label="${t('Berkas')}" class="mono">${esc(b.filename)}</td>
        <td data-label="${t('Jenis')}">${b.kind === 'jadwal' ? t('Terjadwal') : t('Manual')}</td>
        <td data-label="${t('Ukuran')}">${esc(fmtBytes(b.size_bytes))}</td>
        <td data-label="${t('Dibuat')}">${esc(formatDateTime(b.created_at))}</td>
        <td data-label=""><a class="btn btn-ghost btn-sm" href="/api/mikrotiks/${selected.id}/backups/${b.id}/download" download>${t('Unduh')}</a></td></tr>`).join('')}
    </tbody></table></div>` : `<p class="muted mt-12">${t('Belum ada backup config tersimpan untuk router ini.')}</p>`}`}
  </div></section>` : ''}

  ${mapHtml(d, isAdmin)}`;
}

function mapHtml(d, isAdmin) {
  const nodes = d.map_nodes || [];
  const withCoords = nodes.filter((n) => n.latitude != null && n.longitude != null);
  const W = 720; const H = 320;
  let positions;
  if (withCoords.length) {
    const lats = withCoords.map((n) => Number(n.latitude));
    const lngs = withCoords.map((n) => Number(n.longitude));
    const minLat = Math.min(...lats); const maxLat = Math.max(...lats);
    const minLng = Math.min(...lngs); const maxLng = Math.max(...lngs);
    positions = nodes.map((n, i) => {
      if (n.latitude == null || n.longitude == null) {
        return { n, x: 90 + (i % 6) * 110, y: H - 44 };
      }
      const fx = maxLng === minLng ? 0.5 : (Number(n.longitude) - minLng) / (maxLng - minLng);
      const fy = maxLat === minLat ? 0.5 : (Number(n.latitude) - minLat) / (maxLat - minLat);
      return { n, x: 80 + fx * (W - 160), y: 50 + (1 - fy) * (H - 130) };
    });
  } else {
    positions = nodes.map((n, i) => ({
      n, x: 100 + (i % 5) * 135, y: 70 + Math.floor(i / 5) * 90,
    }));
  }
  const kindLabel = { mikrotik: 'MikroTik', olt: 'OLT', odp: 'ODP' };
  const odpNodes = nodes.filter((n) => n.kind === 'odp');
  return `<section class="panel mb-12"><div class="panel-head"><div>
    <h2>${t('Peta MikroTik - OLT - ODP')}</h2>
    <p>${withCoords.length
      ? t('Titik mengikuti koordinat yang diisi manual. Titik tanpa koordinat ditaruh di baris bawah.')
      : t('Koordinat belum diisi, peta ini skema urutan saja (bukan posisi sebenarnya). Isi lokasi/koordinat di Edit MikroTik dan form lokasi ODP di bawah.')}</p>
  </div></div><div class="panel-body">
  ${nodes.length ? `<svg class="mt-map" viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" role="img" aria-label="${t('Peta MikroTik OLT ODP')}">
    ${positions.map(({ n, x, y }) => `<g>
      <rect class="mt-map-node ${esc(n.status || '')}" x="${(x - 52).toFixed(0)}" y="${(y - 24).toFixed(0)}" width="104" height="48" rx="10"></rect>
      <text class="mt-map-label" x="${x.toFixed(0)}" y="${(y - 2).toFixed(0)}" text-anchor="middle">${esc(String(n.name).length > 16 ? `${String(n.name).slice(0, 15)}…` : String(n.name))}</text>
      <text class="mt-map-sub" x="${x.toFixed(0)}" y="${(y + 14).toFixed(0)}" text-anchor="middle">${esc(kindLabel[n.kind] || n.kind)}${n.devices ? ` · ${esc(formatNumber(n.devices))} modem` : ''}${n.location ? ` · ${esc(String(n.location).length > 18 ? `${String(n.location).slice(0, 17)}…` : String(n.location))}` : ''}</text>
    </g>`).join('')}
  </svg>
  <div class="mt-legend">${nodes.map((n) => `<span><strong>${esc(n.name)}</strong> (${esc(kindLabel[n.kind] || n.kind)})${n.location ? ` · ${esc(n.location)}` : ''}${n.latitude != null ? ` · ${esc(n.latitude)}, ${esc(n.longitude)}` : ` · ${t('koordinat belum diisi')}`}</span>`).join('')}</div>`
  : `<p class="empty-state">${t('Peta kosong: belum ada MikroTik, OLT, atau ODP tercatat.')}</p>`}
  ${isAdmin && odpNodes.length ? `<div class="mt-no-print">
    <h3>${t('Isi lokasi ODP manual')}</h3>
    <div class="form-grid">
      <div class="field"><label for="mtOdpName">ODP</label>
        <select id="mtOdpName">${odpNodes.map((n) => `<option value="${esc(n.name)}">${esc(n.name)}</option>`).join('')}</select></div>
      <div class="field"><label for="mtOdpLocation">${t('Lokasi')}</label>
        <input id="mtOdpLocation" maxlength="160" placeholder="${t('mis. tiang depan balai dusun')}"></div>
      <div class="field"><label for="mtOdpLat">Latitude</label>
        <input id="mtOdpLat" class="mono" type="number" step="any" placeholder="-7.123456"></div>
      <div class="field"><label for="mtOdpLng">Longitude</label>
        <input id="mtOdpLng" class="mono" type="number" step="any" placeholder="109.123456"></div>
    </div>
    <button type="button" class="btn btn-sm" data-action="mt-odp-location">${t('Simpan lokasi ODP')}</button>
    <span id="mtOdpRes" class="result-text"></span>
  </div>` : ''}
  </div></section>`;
}

async function fetchOnce() {
  const params = new URLSearchParams();
  params.set('range', String(state.mtRange || 3600));
  if (state.mtRouter) params.set('router', String(state.mtRouter));
  if (state.mtInterface) params.set('interface', state.mtInterface);
  const d = await api(`/api/mikrotiks?${params.toString()}`);
  // Error HTTP dari api() berbentuk {ok:false,error}; dulu itu dirender
  // seolah "belum ada MikroTik" dan semua bagian analitik hilang diam-
  // diam. Sekarang gagal muat harus jujur tampil sebagai error.
  if (!d || d.ok !== true || !Array.isArray(d.routers)) {
    throw new Error(d?.error ? friendlyMtError(d.error) : t('Data MikroTik gagal dimuat dari server.'));
  }
  return d;
}

async function fetchData(seq = ++mtFetchSeq) {
  try {
  let d = await fetchOnce();
  if (seq !== mtFetchSeq) return null; // sudah ada fetch lebih baru
  // Pilihan dari URL/state bisa basi sesudah reload (router terhapus,
  // interface berganti nama): grafik akan kosong padahal router lain
  // tampil. Koreksi pilihan lalu muat ulang sekali agar analitik
  // langsung benar tanpa menunggu klik/tab.
  const routers = d.routers || [];
  const selected = routers.find((r) => String(r.id) === String(state.mtRouter)) || routers[0] || null;
  let stale = false;
  if (selected && String(state.mtRouter) !== String(selected.id)) {
    state.mtRouter = selected.id;
    stale = true;
  }
  if (!selected && state.mtRouter) { state.mtRouter = null; stale = true; }
  if (state.mtInterface
    && !(selected?.interfaces || []).some((i) => i.name === state.mtInterface)) {
    state.mtInterface = '';
    stale = true;
  }
  if (stale) {
    d = await fetchOnce();
    if (seq !== mtFetchSeq) return null;
  }
  return d;
  } catch (error) {
    // Fetch lama yang gagal sesudah fetch baru mulai bukan error untuk
    // ditampilkan; fetch baru yang menentukan hasil akhir.
    if (seq !== mtFetchSeq) return null;
    throw error;
  }
}

function setLiveError(message) {
  if (typeof document === 'undefined') return;
  const box = document.querySelector('#mtLiveError');
  if (!box) return;
  box.textContent = message || '';
  box.className = 'result-text' + (message ? ' text-danger' : '');
}

function pageShell(isAdmin, liveInner) {
  return `<div class="page">
    <header class="page-header"><div class="page-header-copy">
      <h1>MikroTik</h1>
      <p>${t('Trafik, PPPoE & voucher, pengguna terbesar, backup config, dan peta jaringan. RouterOS 6 dan 7 lewat API port 8728.')}</p>
      <p><span class="tag tag-warn">${t('Manual saja, tidak membebani MikroTik')}</span></p>
    </div>
    <div class="row-wrap mt-no-print">
      ${isAdmin ? `<button type="button" class="btn btn-sm" data-action="mt-add">${t('Tambah MikroTik')}</button>` : ''}
      <a class="btn btn-ghost btn-sm" href="/api/mikrotiks/export.csv" download>${t('Export CSV')}</a>
      <a class="btn btn-ghost btn-sm" href="/api/mikrotiks/export.xls" download>${t('Export Excel')}</a>
      <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${t('Muat ulang')}</button>
      <button type="button" class="btn btn-ghost btn-sm" data-action="mt-print">${t('Cetak / PDF')}</button>
    </div></header>
    <p class="page-help">${t('Manual saja, tidak membebani MikroTik: halaman ini tidak polling otomatis. Data hanya dibaca saat halaman dibuka dan saat Anda menekan Muat ulang atau Cek sekarang; hasil cache selalu berlabel jam datanya. Cara pakai: tambah MikroTik berapa pun, Tes koneksi, centang interface WAN/uplink, Simpan. Teknisi dan hanya-lihat bisa melihat, hanya admin yang mengubah.')}</p>
    <div id="mtRes" class="result-text"></div>
    <div id="mtLiveError" class="result-text" role="alert"></div>
    ${routerForm(isAdmin)}
    <div id="mtLive">${liveInner}</div>
  </div>`;
}

// Ganti isi #mtLive tanpa menggeser halaman/tabel dan tanpa
// menghilangkan konfirmasi hapus yang menunggu klik kedua. Dulu
// innerHTML langsung mereset scroll horizontal tabel (kolom aksi di
// kanan hilang dari pandangan) dan membuang tombol konfirmasi.
function replaceLive(live, html) {
  const scroller = document.scrollingElement;
  const pageX = scroller ? scroller.scrollLeft : window.scrollX;
  const pageY = scroller ? scroller.scrollTop : window.scrollY;
  const wrapScroll = [...live.querySelectorAll('.table-wrap')]
    .map((el) => [el.scrollLeft, el.scrollTop]);
  const activeEl = document.activeElement;
  const focusConfirm = activeEl && live.contains(activeEl)
    && ['mt-delete', 'mt-delete-cancel'].includes(activeEl.dataset?.action)
    ? { action: activeEl.dataset.action, id: activeEl.dataset.id }
    : null;
  live.innerHTML = html;
  [...live.querySelectorAll('.table-wrap')].forEach((el, i) => {
    if (wrapScroll[i]) { el.scrollLeft = wrapScroll[i][0]; el.scrollTop = wrapScroll[i][1]; }
  });
  if (scroller) { scroller.scrollLeft = pageX; scroller.scrollTop = pageY; }
  else window.scrollTo(pageX, pageY);
  if (focusConfirm) {
    const btn = live.querySelector(`[data-action="${focusConfirm.action}"][data-id="${CSS.escape(String(focusConfirm.id))}"]`);
    if (btn) btn.focus({ preventScroll: true });
  }
}

export async function renderMikrotik(view) {
  const isAdmin = state.role === 'admin';
  // Render ulang halaman yang sama (sesudah simpan/hapus/toggle)
  // tidak boleh melompat ke atas; render pertama tetap dari atas.
  const prevLive = view.querySelector?.('#mtLive');
  const scroller = typeof document !== 'undefined' ? document.scrollingElement : null;
  const keepScroll = prevLive && scroller ? [scroller.scrollLeft, scroller.scrollTop] : null;
  let d;
  const seq = ++mtFetchSeq;
  try {
    d = await fetchData(seq);
    if (!d) return; // fetch lebih baru sudah mengambil alih tampilan
  } catch (error) {
    if (state.page !== 'mikrotik' || !view.isConnected) return;
    // Gagal muat: tampilkan error jujur + tombol coba lagi manual,
    // bukan halaman kosong seolah belum ada MikroTik. Tidak ada
    // coba-lagi otomatis (manual saja, tidak membebani MikroTik).
    view.innerHTML = pageShell(isAdmin, `<section class="panel mb-12"><div class="panel-body">
      <h2>${t('Data MikroTik gagal dimuat')}</h2>
      <p class="text-danger">${esc(error?.message ? friendlyMtError(error.message) : t('kesalahan tidak diketahui'))}</p>
      <p class="muted">${t('Bagian analitik (pengguna terbesar, puncak, prediksi, banding, per interface, PPPoE/voucher, ping, riwayat offline, peta) belum bisa ditampilkan karena data dari server belum terbaca, bukan karena datanya kosong. Manual saja, tidak membebani MikroTik: tekan Coba lagi sekarang bila ingin membaca lagi.')}</p>
      <button type="button" class="btn btn-sm" data-action="reload-page">${t('Coba lagi sekarang')}</button>
    </div></section>`);
    if (keepScroll && scroller) { scroller.scrollLeft = keepScroll[0]; scroller.scrollTop = keepScroll[1]; }
    return;
  }
  if (state.page !== 'mikrotik' || !view.isConnected) return;
  lastData = d;
  view.innerHTML = pageShell(isAdmin, liveHtml(d));
  if (keepScroll && scroller) { scroller.scrollLeft = keepScroll[0]; scroller.scrollTop = keepScroll[1]; }
  syncUrlFromState({ replace: true });
  startLiveTimer(view);
}

export async function refreshMtLive() {
  const live = document.querySelector('#mtLive');
  if (!live) return;
  const seq = ++mtFetchSeq;
  // Seketika, sebelum fetch: aria-busy + pointer guard pada isi lama.
  setMtLiveBusy(live, seq);
  try {
    const fresh = await fetchData(seq);
    if (!fresh) return; // fetch lebih baru yang akan melepas guard-nya
    lastData = fresh;
    replaceLive(live, liveHtml(fresh));
    clearMtLiveBusy(live, seq);
    setLiveError('');
    // Pilihan router/interface/rentang ikut alamat halaman, jadi
    // reload menampilkan analitik yang sama, tidak reset ke awal.
    syncUrlFromState({ replace: true });
  } catch (error) {
    clearMtLiveBusy(live, seq);
    setLiveError(t('Pembaruan data MikroTik gagal: {error}. Menampilkan data terakhir yang terbaca (cache berlabel jam di atas); tekan Muat ulang untuk mencoba lagi. Manual saja, tidak membebani MikroTik.', {
      error: error?.message ? friendlyMtError(error.message) : t('kesalahan tidak diketahui'),
    }));
    throw error;
  }
}
