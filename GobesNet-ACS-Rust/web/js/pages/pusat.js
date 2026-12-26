import { api, APP_VERSION, auditActionLabel, plainServerText, readLastGood, retryDelayMs, storeLastGood, weakConfirmedSummaryText } from '../core/api.js?v=0.3.37';
import { formatDateTime, localeCode, t } from '../core/i18n.js?v=0.3.37';
import { state } from '../core/state.js?v=0.3.37';
import { esc, liveAgeHtml, queueCountsOf, queueLabelText, rxCompareHtml, searchMatches, snapshotFreshness, snapshotStampText } from '../core/utils.js?v=0.3.37';
import { noteInsightsSnapshot } from '../core/ui-prefs.js?v=0.3.37';

// Pusat Kendali + Mode TV NOC (frontend 0.3.3).
// Semua data dari GET /api/insights. Backend dikembangkan paralel, jadi
// parser ini sengaja toleran: banyak alias nama field diterima, field
// kosong/tidak ada tampil sebagai "belum ada data", bukan error dan
// bukan angka karangan. Tidak ada tiket di sini (tiket ada di Billing).

const isObj = (v) => v && typeof v === 'object' && !Array.isArray(v);

function pick(obj, keys) {
  if (!isObj(obj)) return undefined;
  for (const k of keys) {
    if (obj[k] !== undefined && obj[k] !== null && obj[k] !== '') return obj[k];
  }
  return undefined;
}

// Teks tampilan hanya dari string/angka. Objek/array dari server tidak
// boleh bocor ke UI sebagai "[object Object]".
// Literal template/placeholder yang bocor dari server atau terjemahan
// (mis. "${peak.peak_days}" atau "{total}") tidak boleh tampil mentah
// ke pengguna: buang polanya, rapikan spasi ganda yang tertinggal.
function cleanDisplayText(value) {
  const raw = String(value);
  if (!raw.includes('${') && !/\{[a-zA-Z_][\w.]*\}/.test(raw)) return raw;
  return raw
    .replace(/\$\{[^}]*\}/g, '')
    .replace(/\{[a-zA-Z_][\w.]*\}/g, '')
    .replace(/[ \t]{2,}/g, ' ')
    .replace(/\s+([,.;:!?%)])/g, '$1')
    .replace(/([(])\s+/g, '$1')
    .trim();
}

function text(value) {
  // Boolean mentah tidak pernah tampil ke UI sebagai true/false.
  if (typeof value === 'boolean') return value ? t('Aktif') : t('Nonaktif');
  if (typeof value === 'string' && /^(true|false)$/i.test(value.trim())) {
    return value.trim().toLowerCase() === 'true' ? t('Aktif') : t('Nonaktif');
  }
  return typeof value === 'string' || typeof value === 'number'
    ? cleanDisplayText(value) : '';
}

const escClean = (value) => esc(cleanDisplayText(value ?? ''));

function pickText(obj, keys) {
  if (!isObj(obj)) return '';
  for (const k of keys) {
    const value = text(obj[k]).trim();
    if (value) return value;
  }
  return '';
}

function asArray(value) {
  if (Array.isArray(value)) return value;
  if (isObj(value)) {
    for (const k of ['items', 'list', 'rows', 'data', 'results', 'entries']) {
      if (Array.isArray(value[k])) return value[k];
    }
  }
  return [];
}

function firstArray(root, keys) {
  for (const k of keys) {
    const arr = asArray(root?.[k]);
    if (arr.length) return arr;
  }
  return [];
}

// Daftar juga diterima sebagai objek peta, mis. odp: {"ODP A": {...}} atau
// firmware: {"V1.2": 12}. Nama kunci dipakai bila baris belum punya nama.
function asRows(value) {
  const arr = asArray(value);
  if (arr.length || Array.isArray(value)) return arr;
  if (!isObj(value)) return [];
  return Object.entries(value)
    .filter(([, row]) => isObj(row) || typeof row === 'number')
    .map(([key, row]) => (isObj(row) ? { name: key, ...row } : { name: key, count: row }));
}

function firstRows(root, keys) {
  for (const k of keys) {
    const arr = asRows(root?.[k]);
    if (arr.length) return arr;
  }
  return [];
}

function firstObj(root, keys) {
  for (const k of keys) {
    if (isObj(root?.[k])) return root[k];
  }
  return {};
}

function num(value) {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  if (typeof value !== 'string') return null;
  const raw = value.trim();
  // Tanpa angka, atau gabungan seperti "64/128", bukan satu angka:
  // tampil "-" lebih jujur daripada angka karangan (dulu "abc" jadi 0).
  if (!/[0-9]/.test(raw) || raw.includes('/')) return null;
  // Format Indonesia "1.024" / "1.024,5": titik adalah pemisah ribuan.
  const normalized = /^-?\d{1,3}(\.\d{3})+(,\d+)?\s*%?$/.test(raw)
    ? raw.replace(/\./g, '').replace(',', '.')
    : raw.replace(',', '.');
  const stripped = normalized.replace(/[^0-9.\-]/g, '');
  if (!stripped || stripped === '-' || stripped === '.' || stripped === '-.') return null;
  const n = Number(stripped);
  return Number.isFinite(n) ? n : null;
}

// Jumlah dari field angka, atau panjang array bila server mengirim daftarnya.
function countOf(obj, keys) {
  if (!isObj(obj)) return null;
  for (const k of keys) {
    if (Array.isArray(obj[k])) return obj[k].length;
    const n = num(obj[k]);
    if (n !== null) return n;
  }
  return null;
}

function fmtNum(value, digits = 0) {
  const n = num(value);
  if (n === null) return '-';
  return n.toLocaleString(localeCode(), { minimumFractionDigits: digits, maximumFractionDigits: digits });
}

function fmtRx(value) {
  const n = num(value);
  return n === null ? '-' : `${fmtNum(n, 2)} dBm`;
}

function fmtBytes(value) {
  // Ukuran yang sudah berunit dari server ("12 MB") tampil apa adanya,
  // jangan dibaca sebagai 12 byte.
  if (typeof value === 'string' && /[a-zA-Z]/.test(value) && num(value) !== null) return value.trim();
  const n = num(value);
  if (n === null || n < 0) return '-';
  if (n >= 1073741824) return `${fmtNum(n / 1073741824, 2)} GB`;
  if (n >= 1048576) return `${fmtNum(n / 1048576, 1)} MB`;
  if (n >= 1024) return `${fmtNum(Math.round(n / 1024))} KB`;
  return `${Math.round(n)} B`;
}

function fmtWhen(value) {
  if (!value || (typeof value !== 'string' && typeof value !== 'number')) return '-';
  // Epoch detik (10 digit) jangan dibaca sebagai milidetik tahun 1970.
  const normalized = typeof value === 'number' && value > 0 && value < 1e11 ? value * 1000 : value;
  return cleanDisplayText(formatDateTime(normalized) || text(value) || '-');
}

function shortDate(value) {
  if (!value || (typeof value !== 'string' && typeof value !== 'number')) return '';
  const raw = String(value);
  const m = raw.match(/(\d{4})-(\d{2})-(\d{2})/);
  if (m) return `${m[3]}/${m[2]}`;
  if (typeof value === 'number') {
    const d = new Date(value < 1e11 ? value * 1000 : value);
    if (!Number.isNaN(d.getTime())) {
      return d.toLocaleDateString(localeCode(), { timeZone: 'Asia/Jakarta', day: '2-digit', month: '2-digit' });
    }
  }
  return cleanDisplayText(raw.slice(0, 10));
}

function truthy(value) {
  return value === true || value === 1
    || ['true', '1', 'ya', 'yes', 'aktif', 'online', 'ok', 'aman'].includes(String(value).toLowerCase());
}

// ---------- Normalisasi /api/insights ----------

function normalize(raw, available = true) {
  const root = isObj(raw?.insights) ? raw.insights : isObj(raw?.data) ? raw.data : (isObj(raw) ? raw : {});
  // Field ringkasan kosong tidak boleh menimpa angka bagus di root.
  const summaryPart = Object.fromEntries(
    Object.entries(firstObj(root, ['summary', 'ringkasan', 'totals', 'overview', 'statistik']))
      .filter(([, v]) => v !== null && v !== undefined && v !== ''),
  );
  const summary = { ...root, ...summaryPart };

  const odp = firstRows(root, ['odp', 'odps', 'odp_map', 'odpMap', 'peta_odp', 'odp_summary', 'map_odp']);
  const mapping = firstRows(root, [
    'mapping_suggestions', 'mappingSuggestions', 'saran_mapping', 'saranMapping',
    'mapping', 'unmatched_suggestions', 'suggestions',
  ]);
  const priorities = firstRows(root, [
    'priorities', 'priority_items', 'priority', 'prioritas', 'perlu_tindakan',
    'actions_needed', 'tindakan', 'alerts',
  ]);
  const pon = firstRows(root, ['pon_capacity', 'ponCapacity', 'kapasitas_pon', 'pon', 'pons', 'pon_summary']);
  const firmware = firstRows(root, [
    'old_firmware', 'outdated_firmware', 'firmware_lama', 'firmware_old', 'firmware',
  ]);
  const isolated = firstRows(root, [
    'isolated', 'isolation', 'isolir', 'isolated_devices', 'pelanggan_isolir', 'isolated_customers',
  ]);
  const audit = firstRows(root, ['audit', 'audit_log', 'audit_logs', 'riwayat_audit', 'recent_audit', 'audits']);
  let history = firstRows(root, [
    'device_history', 'modem_history', 'riwayat_modem', 'riwayat', 'history',
    'events', 'activity', 'aktivitas', 'device_events',
  ]);
  // Riwayat modem bisa diturunkan dari audit bila field khusus belum ada.
  if (!history.length && audit.length) {
    history = audit.filter((row) => historyKind(row) !== 'lainnya');
  }

  const securityRaw = pick(root, ['security', 'keamanan', 'security_checks', 'cek_keamanan']);
  const backupRaw = pick(root, ['backup', 'backups', 'backup_restore', 'cadangan', 'backup_status']);
  const signalRaw = pick(root, [
    'signal_trend', 'signalTrend', 'signal_history', 'grafik_sinyal',
    'rx_trend', 'trend', 'signal', 'sinyal',
  ]);

  const generatedAt = pick(root, ['generated_at', 'snapshot_at', 'updated_at', 'last_updated', 'waktu', 'at']);
  return {
    root,
    available,
    // Basi berat (>10 menit): angka terakhir tetap tampil berlabel
    // umur, tetapi daftar kosong tidak boleh jadi kesimpulan
    // keadaan sekarang.
    heavyStale: available && snapshotFreshness(generatedAt).heavyStale,
    summary,
    generatedAt,
    odp,
    mapping,
    priorities,
    pon,
    firmware,
    firmwareCoverage: firstObj(root, ['firmware_coverage', 'firmwareCoverage']),
    isolated,
    audit,
    history,
    isolatedStatus: firstObj(root, ['isolated_status', 'isolatedStatus', 'status_isolir']),
    thresholds: (() => {
      const th = firstObj(summary, ['rx_thresholds']);
      return { good: num(th.good), alarm: num(th.alarm) };
    })(),
    mikrotik: isObj(root.mikrotik) ? root.mikrotik : { routers: [], totals: {}, alerts: [] },
    security: normalizeSecurity(securityRaw),
    backup: normalizeBackup(backupRaw),
    signal: normalizeSignal(signalRaw),
  };
}

function normalizeSignal(raw) {
  const out = { 7: [], 30: [] };
  if (!raw) return out;
  const take = (value) => asArray(value).filter(isObj);
  if (Array.isArray(raw)) {
    out[7] = take(raw).slice(-7);
    out[30] = take(raw).slice(-30);
    return out;
  }
  if (isObj(raw)) {
    out[7] = take(pick(raw, ['days7', 'day7', 'last_7_days', '7', 'd7', 'week', 'minggu']));
    out[30] = take(pick(raw, ['days30', 'day30', 'last_30_days', '30', 'd30', 'month', 'bulan']));
    let daily = take(pick(raw, ['daily', 'points', 'items', 'data', 'harian']));
    if (!daily.length) {
      // Bentuk peta tanggal: {"2026-12-01": {avg_rx: ...}, ...}
      daily = Object.entries(raw)
        .filter(([k, v]) => /^\d{4}-\d{2}-\d{2}/.test(k) && isObj(v))
        .sort(([a], [b]) => a.localeCompare(b))
        .map(([date, v]) => ({ date, ...v }));
    }
    if (!out[7].length && daily.length) out[7] = daily.slice(-7);
    if (!out[30].length && daily.length) out[30] = daily.slice(-30);
    // Rentang yang belum dikirim server memakai data yang ada; jumlah hari
    // sebenarnya ditulis di catatan grafik, bukan diklaim 7/30 penuh.
    if (out[7].length && !out[30].length) out[30] = out[7];
    if (out[30].length && !out[7].length) out[7] = out[30].slice(-7);
  }
  return out;
}

const SECURITY_LABELS = {
  admin_password_changed: 'Kata sandi admin',
  default_password: 'Kata sandi bawaan',
  default_password_changed: 'Kata sandi bawaan',
  cwmp_auth: 'Login jalur modem melapor',
  nbi_auth: 'Login jalur aplikasi lain',
  https: 'Panel HTTPS',
  backup_recent: 'Cadangan data',
  weak_wifi_password: 'Kata sandi WiFi lemah',
  weak_password: 'Kata sandi lemah',
  open_ports: 'Port terbuka',
  failed_login: 'Percobaan login gagal',
  failed_logins: 'Percobaan login gagal',
};

// Kunci yang nilai true-nya justru berbahaya, bukan aman.
const SECURITY_INVERTED = new Set([
  'default_password', 'weak_wifi_password', 'weak_password',
  'open_ports', 'failed_login', 'failed_logins',
]);

function securityLabel(key) {
  const known = SECURITY_LABELS[key];
  return known ? t(known) : key.replace(/_/g, ' ');
}

function normalizeSecurity(raw) {
  if (!raw) return [];
  const rows = asArray(raw);
  if (rows.length) {
    return rows.map((row) => {
      if (!isObj(row)) return { label: text(row) || t('Pemeriksaan keamanan'), status: 'info', detail: '' };
      const okRaw = pick(row, ['ok', 'aman', 'passed', 'good']);
      const statusRaw = pickText(row, ['status', 'level', 'state']).toLowerCase();
      let status = 'info';
      if (['danger', 'kritis', 'gagal', 'buruk', 'critical'].includes(statusRaw)) status = 'danger';
      else if (okRaw !== undefined) status = truthy(okRaw) ? 'ok' : 'warn';
      else if (['ok', 'aman', 'baik', 'aktif', 'pass', 'lulus', 'true'].includes(statusRaw)) status = 'ok';
      else if (['info', ''].includes(statusRaw)) status = 'info';
      else status = 'warn';
      const key = pickText(row, ['key', 'id', 'check', 'item']);
      return {
        label: pickText(row, ['label', 'title', 'name', 'nama'])
          || (key ? securityLabel(key) : t('Pemeriksaan keamanan')),
        status,
        detail: pickText(row, ['detail', 'description', 'keterangan', 'message', 'note', 'value']),
      };
    });
  }
  if (isObj(raw)) {
    const nested = asArray(pick(raw, ['checks', 'items', 'list']));
    if (nested.length) return normalizeSecurity(nested);
    return Object.entries(raw)
      .filter(([k]) => !['generated_at', 'updated_at'].includes(k))
      .map(([key, value]) => {
        if (isObj(value)) {
          return normalizeSecurity([{ label: securityLabel(key), ...value }])[0];
        }
        const isBool = typeof value === 'boolean';
        const inverted = SECURITY_INVERTED.has(key);
        const good = isBool && (inverted ? !value : value);
        return {
          label: securityLabel(key),
          status: isBool ? (good ? 'ok' : inverted ? 'danger' : 'warn') : 'info',
          detail: isBool
            ? (good ? t('Aktif / aman') : t('Perlu dicek'))
            : text(value),
        };
      });
  }
  return [];
}

function normalizeBackup(raw) {
  if (!raw) return null;
  if (Array.isArray(raw)) {
    const items = raw.filter(isObj);
    if (!items.length) return null;
    return { ...items[0], _list: items.slice(0, 5) };
  }
  if (isObj(raw)) {
    const list = asArray(pick(raw, ['items', 'list', 'history', 'riwayat']));
    return { ...raw, _list: list.slice(0, 5) };
  }
  return null;
}

function historyKind(row) {
  // Jenis eksplisit dari server menang atas tebakan dari teks detail.
  const explicit = pickText(row, ['kind', 'type', 'event']).toLowerCase().replace(/[\s-]+/g, '_');
  if (['offline', 'online', 'reboot', 'wifi', 'isolir', 'lainnya'].includes(explicit)) return explicit;
  if (explicit === 'wi_fi' || explicit === 'ganti_wifi' || explicit === 'wifi_change') return 'wifi';
  if (explicit === 'isolated' || explicit === 'isolation') return 'isolir';
  const haystack = [
    pickText(row, ['action', 'aksi', 'title', 'judul']),
    pickText(row, ['detail', 'description', 'keterangan', 'message']),
  ].filter(Boolean).join(' ').toLowerCase();
  // Kata sandi saja bukan ganti WiFi (bisa kata sandi admin panel).
  if (/wifi|wi-fi|ssid|wlan/.test(haystack)) return 'wifi';
  if (/reboot|restart|nyala ulang|hidup ulang/.test(haystack)) return 'reboot';
  if (/offline|terputus|putus|tidak online/.test(haystack)) return 'offline';
  if (/online|terhubung kembali|kembali online/.test(haystack)) return 'online';
  if (/isolir|isolasi|suspend/.test(haystack)) return 'isolir';
  return 'lainnya';
}

const HISTORY_LABELS = {
  offline: 'Offline',
  online: 'Online lagi',
  reboot: 'Reboot',
  wifi: 'Ganti WiFi',
  isolir: 'Isolir',
  lainnya: 'Lainnya',
};

function historyLabel(kind) {
  return t(HISTORY_LABELS[kind] || HISTORY_LABELS.lainnya);
}

// ---------- Potongan tampilan ----------

function emptyNote(text) {
  return `<p class="pusat-empty">${escClean(text)}</p>`;
}

// Daftar kosong hanya boleh jadi kesimpulan ("belum ada prioritas",
// "tidak ada isolir", "belum ada MikroTik") bila snapshot memang
// ada dan tidak basi berat. Snapshot belum ada = belum diketahui;
// basi berat = keadaan pada data terakhir saja, sekarang belum
// diketahui. Ini akar audit Pusat/TV menampilkan kesimpulan kosong
// padahal data belum tersedia.
function emptyConclusion(d, freshText) {
  if (!d.available) {
    return emptyNote(t('Belum diketahui — data belum tersedia dari server, jadi bagian ini belum bisa disimpulkan (bukan kosong).'));
  }
  if (d.heavyStale) {
    return emptyNote(t('Pada data terakhir: {text} Keadaan sekarang belum diketahui karena data sudah basi berat; muat ulang untuk memastikan.', { text: freshText }));
  }
  return emptyNote(freshText);
}

function panel(title, hint, body, extraClass = '', headExtra = '') {
  return `<section class="panel pusat-panel ${extraClass}">
    <div class="panel-head"><div><h2>${escClean(title)}</h2>${hint ? `<p>${escClean(hint)}</p>` : ''}</div>${headExtra}</div>
    <div class="panel-body">${body}</div>
  </section>`;
}

function levelChip(raw) {
  const level = text(raw).toLowerCase();
  if (['kritis', 'critical', 'tinggi', 'high', 'urgent', 'darurat', 'danger'].includes(level)) {
    return `<span class="tag tag-off">${esc(t('Segera'))}</span>`;
  }
  if (['sedang', 'medium', 'warn', 'warning', 'waspada'].includes(level)) {
    return `<span class="tag tag-warn">${esc(t('Perlu cek'))}</span>`;
  }
  if (['rendah', 'low', 'info', 'baik', 'ok'].includes(level)) {
    return `<span class="tag tag-info">${esc(t('Pantau'))}</span>`;
  }
  return text(raw) ? `<span class="tag tag-info">${esc(text(raw))}</span>` : '';
}

function deviceButton(row) {
  const id = pickText(row, ['device_id', 'deviceId', 'modem_id', 'id']);
  if (!id) return '';
  return `<button type="button" class="btn btn-ghost btn-sm" data-action="open-device" data-id="${esc(id)}">${esc(t('Lihat modem'))}</button>`;
}

function truncatedNote(shown, total) {
  return total > shown
    ? `<p class="pusat-note">${esc(t('Menampilkan {shown} pertama dari {total}…', { shown, total }))}</p>`
    : '';
}

// Nama panjang (terutama daftar isolir) dipotong dengan elipsis agar
// baris tidak mendorong status keluar layar; nama penuh tetap ada di
// title untuk dicek, data aslinya tidak diubah.
function ellipsisNameHtml(name, max = 42) {
  const full = String(name ?? '');
  if (full.length <= max) return `<strong>${esc(full)}</strong>`;
  return `<strong title="${esc(full)}">${esc(full.slice(0, max - 1))}…</strong>`;
}

// Daftar panjang: tampil sebagian dulu, tombol "Lihat semua" membuka
// sisanya. Pilihan dipertahankan saat auto-poll memuat ulang.
const expandedLists = { priorities: false, mapping: false };

function expandButton(key, total, shown) {
  if (total <= shown) return '';
  const open = expandedLists[key];
  return `<div class="pusat-actions"><button type="button" class="btn btn-ghost btn-sm"
    data-expand-list="${key}" aria-expanded="${open}">${esc(open
      ? t('Tampilkan lebih sedikit')
      : t('Lihat semua {total}', { total: fmtNum(total) }))}</button></div>
    ${open ? '' : truncatedNote(shown, total)}`;
}

function relativeAgeText(ageSecs) {
  const age = num(ageSecs);
  if (age === null || age < 0) return '';
  const secs = Math.floor(age);
  if (secs < 60) return t('{n} detik lalu', { n: fmtNum(secs) });
  if (secs < 3600) {
    const m = Math.floor(secs / 60); const rest = secs % 60;
    return rest ? t('{m} menit {s} detik lalu', { m: fmtNum(m), s: fmtNum(rest) }) : t('{m} menit lalu', { m: fmtNum(m) });
  }
  if (secs < 86400) {
    const h = Math.floor(secs / 3600); const m = Math.floor((secs % 3600) / 60);
    return m ? t('{h} jam {m} menit lalu', { h: fmtNum(h), m: fmtNum(m) }) : t('{h} jam lalu', { h: fmtNum(h) });
  }
  const days = Math.floor(secs / 86400); const h = Math.floor((secs % 86400) / 3600);
  return h ? t('{d} hari {h} jam lalu', { d: fmtNum(days), h: fmtNum(h) }) : t('{d} hari lalu', { d: fmtNum(days) });
}

// Kesegaran data Pusat/TV dari generatedAt server (RFC3339).
// Ambang Segar = umur <= 90 detik: Mode TV memuat ulang tiap 30 detik,
// jadi 90 detik = 3 siklus muat ulang. Itu toleransi wajar untuk
// jaringan/server yang lambat sesaat; lewat dari itu data dianggap Basi
// (mis. muat ulang gagal berulang atau server berhenti menjawab),
// bukan ditampilkan seolah masih live. Tanpa generatedAt yang terbaca
// statusnya "belum diketahui", tidak pernah diklaim Segar.
const DATA_FRESH_MAX_SECS = 90;

function generatedAtMs(value) {
  if (typeof value === 'number' && Number.isFinite(value) && value > 0) {
    return value < 1e11 ? value * 1000 : value;
  }
  if (typeof value !== 'string' || !value.trim()) return null;
  const raw = value.trim();
  if (/^\d+(\.\d+)?$/.test(raw)) {
    const n = Number(raw);
    return n > 0 ? (n < 1e11 ? n * 1000 : n) : null;
  }
  const ms = Date.parse(raw);
  return Number.isFinite(ms) ? ms : null;
}

function dataFreshness(generatedAt, now = Date.now()) {
  const ms = generatedAtMs(generatedAt);
  if (ms === null) return { status: 'unknown', ageSecs: null, ms: null, future: false };
  const diffMs = now - ms;
  // Waktu data jauh di depan jam perangkat: jam salah satu pihak tidak
  // cocok, umur tidak bisa dipastikan. Selisih kecil (<= ambang) tetap
  // dihitung umur 0 supaya beda jam beberapa detik tidak jadi alarm palsu.
  if (diffMs < -DATA_FRESH_MAX_SECS * 1000) {
    return { status: 'unknown', ageSecs: null, ms, future: true };
  }
  const ageSecs = Math.max(0, Math.floor(diffMs / 1000));
  return {
    status: ageSecs <= DATA_FRESH_MAX_SECS ? 'fresh' : 'stale',
    ageSecs,
    ms,
    future: false,
  };
}

function freshnessInnerHtml(generatedAt) {
  // Kata + ambang sama persis Dasbor/TV/Cindy (core/utils.js).
  return `<strong>\u25cf ${esc(snapshotStampText(generatedAt))}</strong>`;
}

function freshnessHtml(generatedAt, { tv = false } = {}) {
  const info = dataFreshness(generatedAt);
  const live = info.ms === null ? '' : ` data-live-at="${info.ms}" data-live-kind="stamp-dot"`;
  return `<span class="pusat-freshness${tv ? ' tv-freshness' : ''} is-${info.status}" data-freshness${tv ? ' data-freshness-tv="true"' : ''} title="${esc(t('Umur dihitung dari waktu data dibuat server. Lewat {n} detik label berubah jadi Basi.', { n: fmtNum(DATA_FRESH_MAX_SECS) }))}"><strong${live}>\u25cf ${esc(snapshotStampText(generatedAt))}</strong></span>`;
}

// Umur diperbarui di tempat (timer Pusat/TV) supaya label Segar bisa
// berubah jadi Basi walau muat ulang data sedang gagal/menggantung.
function refreshFreshnessEl(el, generatedAt) {
  if (!el) return;
  const info = dataFreshness(generatedAt);
  el.className = `pusat-freshness${el.dataset.freshnessTv ? ' tv-freshness' : ''} is-${info.status}`;
  el.innerHTML = freshnessInnerHtml(generatedAt);
}

function ageSecsOf(row) {
  const at = pick(row, ['last_success_at', 'olt_last_success_at', 'last_success']);
  if (at) {
    const ms = new Date(at).getTime();
    if (Number.isFinite(ms)) return Math.max(0, (Date.now() - ms) / 1000);
  }
  return num(pick(row, ['cache_age_secs', 'age_secs', 'umur_detik']));
}

function queueCounts(d) {
  // Satu definisi antrean semua halaman (core/utils.js).
  return queueCountsOf(d.summary);
}

// Label ambang persis dari pengaturan server; belum termuat = belum
// terbaca, bukan angka bawaan. Desimal dipertahankan (mis. -24,5),
// tidak dibulatkan jadi -25.
function thresholdNote(d, withCritical = null) {
  const { good, alarm } = d.thresholds;
  if (good === null || alarm === null) return t('ambang sinyal belum terbaca dari pengaturan');
  const fmtThr = (v) => fmtNum(v, Number.isInteger(v) ? 0 : 1);
  const base = t('RX \u2264 {good} dBm; kritis \u2264 {alarm} dBm', { good: fmtThr(good), alarm: fmtThr(alarm) });
  return withCritical === null ? base : `${base}: ${withCritical}`;
}

function queueNote(q) {
  return queueLabelText(q);
}

// Satu jam snapshot untuk semua angka di halaman: antrean diberi
// label jam snapshot yang sama dengan chip kesegaran di atasnya,
// bukan jam perangkat ini (audit: populasi/badge beda jam).
function queueNoteForSnapshot(d, q) {
  const base = queueNote(q);
  const ms = generatedAtMs(d.generatedAt);
  if (ms === null) return `${base} · ${t('jam snapshot antrean belum diketahui')}`;
  return `${base} · ${t('data {time}', { time: formatDateTime(new Date(ms).toISOString()) })}`;
}

// Nama isolir terdeteksi MikroTik per router. Backend saat ini
// mengirim daftar nama + jumlah aktif/offline per jenis, belum status
// per nama; parser juga menerima bentuk per-nama (objek berstatus atau
// daftar aktif/offline terpisah) bila backend menambahkannya. Status
// per nama hanya ditandai bila benar-benar diketahui: dari data
// per-nama, atau bila semua/nol yang terdeteksi sedang aktif. Selain
// itu null = belum diketahui, tidak ditebak dari urutan daftar.
function isolirNameOf(entry) {
  if (typeof entry === 'string' || typeof entry === 'number') return text(entry).trim();
  if (!isObj(entry)) return '';
  return pickText(entry, ['name', 'nama', 'username', 'user', 'pppoe_username', 'pppoe']);
}

function isolirStatusOf(entry) {
  if (!isObj(entry)) return null;
  const raw = pick(entry, ['active', 'online', 'is_active', 'is_online', 'aktif']);
  if (raw !== undefined) return truthy(raw) ? 'aktif' : 'offline';
  const status = pickText(entry, ['status', 'state', 'kondisi']).toLowerCase();
  if (['aktif', 'active', 'online'].includes(status)) return 'aktif';
  if (['offline', 'tidak aktif', 'inactive'].includes(status)) return 'offline';
  return null;
}

function isolirEntries(d) {
  const out = [];
  const seen = new Map();
  for (const r of d.mikrotik?.routers || []) {
    if (!isObj(r) || r.enabled === false) continue;
    const kinds = [
      { kind: 'PPPoE', users: r.ppp_isolir_users, total: num(r.ppp_isolir),
        active: num(r.ppp_isolir_active), fresh: r.ppp_fresh,
        activeUsers: r.ppp_isolir_active_users ?? r.ppp_isolir_online_users,
        offlineUsers: r.ppp_isolir_offline_users },
      { kind: 'Voucher', users: r.hotspot_isolir_users, total: num(r.hotspot_isolir),
        active: num(r.hotspot_isolir_active), fresh: r.hotspot_fresh,
        activeUsers: r.hotspot_isolir_active_users ?? r.hotspot_isolir_online_users,
        offlineUsers: r.hotspot_isolir_offline_users },
    ];
    for (const k of kinds) {
      const names = (Array.isArray(k.users) ? k.users : [])
        .map((entry) => ({ name: isolirNameOf(entry), status: isolirStatusOf(entry) }))
        .filter((entry) => entry.name);
      const nameSet = (list) => new Set((Array.isArray(list) ? list : [])
        .map((entry) => isolirNameOf(entry).toLowerCase()).filter(Boolean));
      const activeNames = nameSet(k.activeUsers);
      const offlineNames = nameSet(k.offlineUsers);
      // Daftar aktif kosong hanya berarti "tidak ada yang aktif" bila
      // jumlah aktifnya memang 0; tanpa itu bisa berarti belum dikirim.
      const activeListKnown = activeNames.size > 0 || k.active === 0;
      const offlineListKnown = offlineNames.size > 0
        || (k.total !== null && k.active !== null && k.total - k.active === 0);
      for (const entry of names) {
        let status = entry.status;
        const key = entry.name.toLowerCase();
        if (!status && activeNames.has(key)) status = 'aktif';
        if (!status && offlineNames.has(key)) status = 'offline';
        if (!status && activeListKnown && Array.isArray(k.activeUsers)) status = 'offline';
        if (!status && offlineListKnown && Array.isArray(k.offlineUsers)) status = 'aktif';
        if (!status && k.total !== null && k.active !== null && k.total > 0) {
          if (k.active === 0) status = 'offline';
          else if (k.active >= k.total) status = 'aktif';
        }
        const dedupeKey = `${text(r.name)}|${k.kind}|${key}`;
        const row = { name: entry.name, kind: k.kind, router: text(r.name) || 'MikroTik',
          status, fresh: k.fresh !== false };
        if (seen.has(dedupeKey)) {
          const prev = out[seen.get(dedupeKey)];
          if (!prev.status && status) prev.status = status;
        } else {
          seen.set(dedupeKey, out.length);
          out.push(row);
        }
      }
    }
  }
  return out;
}

// Total isolir gabungan HANYA dari totals backend: backend mengosongkan
// (null) total jenis yang datanya belum segar/tidak lengkap, jadi
// menjumlah router sendiri di frontend akan menampilkan angka sebagian
// atau basi seolah pasti. Jumlah aktif diturunkan hanya bila total
// jenis itu diketahui backend DAN tiap MikroTik aktif mengirim jumlah
// aktifnya; selain itu aktif/offline gabungan belum diketahui.
function mikrotikIsolirTotals(d) {
  const totals = isObj(d.mikrotik?.totals) ? d.mikrotik.totals : {};
  const routers = (d.mikrotik?.routers || []).filter((r) => isObj(r) && r.enabled !== false);
  const perKind = [
    { total: num(totals.ppp_isolir), activeKey: 'ppp_isolir_active' },
    { total: num(totals.hotspot_isolir), activeKey: 'hotspot_isolir_active' },
  ].map(({ total, activeKey }) => {
    let active = null;
    if (total !== null && routers.length
        && routers.every((r) => num(r[activeKey]) !== null)) {
      const sum = routers.reduce((acc, r) => acc + num(r[activeKey]), 0);
      if (sum >= 0 && sum <= total) active = sum;
    }
    return { total, active };
  });
  const [ppp, hotspot] = perKind;
  const total = ppp.total !== null && hotspot.total !== null
    ? ppp.total + hotspot.total : null;
  const active = total !== null && ppp.active !== null && hotspot.active !== null
    ? ppp.active + hotspot.active : null;
  return {
    total,
    active,
    offline: active !== null ? total - active : null,
    partial: total === null && (ppp.total !== null || hotspot.total !== null)
      ? { ppp: ppp.total, hotspot: hotspot.total } : null,
  };
}

function summaryCounts(d) {
  const s = d.summary;
  let online = countOf(s, ['online', 'online_devices', 'modem_online', 'total_online']);
  let offline = countOf(s, ['offline', 'offline_devices', 'modem_offline', 'total_offline']);
  let total = countOf(s, ['total_devices', 'total_modem', 'devices', 'total']);
  const notYetEarly = countOf(s, ['belum_melapor_sejak_restart', 'not_reported_since_restart', 'belum_melapor', 'belum_melapor_devices']);
  // Rekonsiliasi: online + belum melapor + offline = total. Yang
  // belum melapor TIDAK boleh hilang/terserap ke offline.
  if (total === null && online !== null && offline !== null) {
    total = online + (notYetEarly || 0) + offline;
  }
  if (offline === null && total !== null && online !== null) {
    offline = Math.max(0, total - online - (notYetEarly || 0));
  }
  if (online === null && total !== null && offline !== null) {
    online = Math.max(0, total - offline - (notYetEarly || 0));
  }
  const weakWarn = countOf(s, ['rx_warning']);
  const weakCrit = countOf(s, ['rx_critical']);
  const weak = countOf(s, ['weak', 'weak_signal', 'sinyal_lemah', 'high_rx_devices'])
    ?? (weakWarn !== null || weakCrit !== null ? (weakWarn || 0) + (weakCrit || 0) : null);
  // Backend menyatakan isolir belum diketahui (data ada di Billing):
  // tampil "-", bukan 0 yang berarti tidak ada yang terisolir.
  const isolatedKnown = d.isolatedStatus?.known !== false;
  const mtIsolirTotals = mikrotikIsolirTotals(d);
  const mtIsolir = mtIsolirTotals.total;
  const mtIsolirActive = mtIsolirTotals.active;
  const mtIsolirOffline = mtIsolirTotals.offline;
  const mtIsolirPartial = mtIsolirTotals.partial;
  const isolated = !isolatedKnown ? null
    : countOf(s, ['isolated_count', 'total_isolir', 'isolated', 'isolir'])
      ?? (d.available ? d.isolated.length : null);
  // Angka ringkasan server (summary.priorities/mapping_suggestions)
  // yang dipakai; panjang daftar hanya cadangan bila server belum
  // mengirim angkanya. Frontend tidak menghitung ulang sendiri.
  const priorities = countOf(s, ['priorities_total'])
    ?? (typeof s.priorities === 'number' ? s.priorities : null)
    ?? (d.available ? d.priorities.length : countOf(s, ['priorities']));
  const mapping = countOf(s, ['mapping_suggestions_total'])
    ?? (typeof s.mapping_suggestions === 'number' ? s.mapping_suggestions : null)
    ?? (d.available ? d.mapping.length : countOf(s, ['mapping_suggestions']));
  const queue = queueCounts(d);
  const notYetReported = notYetEarly;
  return { online, offline, total, weak, isolated, mtIsolir, mtIsolirActive, mtIsolirOffline, mtIsolirPartial, priorities, mapping, queue, notYetReported };
}

function summaryCards(d) {
  const { online, offline, total, weak, isolated, mtIsolir, mtIsolirActive, mtIsolirOffline, mtIsolirPartial, priorities, mapping, queue, notYetReported } = summaryCounts(d);
  const critical = countOf(d.summary, ['rx_critical']);
  const unmatched = countOf(d.summary, ['onu_unmatched']);
  const cards = [
    [t('Modem online'), online, total !== null && online !== null && offline !== null && notYetReported !== null
      ? t('{online} online + {belum} belum melapor + {offline} offline = {total} total', { online: fmtNum(online), belum: fmtNum(notYetReported), offline: fmtNum(offline), total: fmtNum(total) })
      : total !== null ? t('dari {total} modem', { total: fmtNum(total) }) : t('sedang terhubung')],
    [t('Modem offline'), offline, notYetReported !== null
      ? t('tidak melapor ke ACS · {n} belum melapor sejak ACS restart (belum tentu offline)', { n: fmtNum(notYetReported) })
      : t('tidak melapor ke ACS')],
    [t('Sinyal lemah (laporan modem)'), weak,
    // Total terkonfirmasi sudah termasuk kritis: "4 terkonfirmasi
    // (3 lemah + 1 kritis)". Angka kritis terpisah di catatan ambang
    // hanya tampil bila ringkasan terkonfirmasi belum dikirim backend,
    // supaya tidak terbaca kritis + terkonfirmasi = total baru.
    (() => {
      const weakText = weakConfirmedSummaryText(d.summary, critical);
      return [weakText ? thresholdNote(d) : thresholdNote(d, critical === null ? '-' : fmtNum(critical)), weakText]
        .filter(Boolean).join(' • ');
    })()],
    // Nol yang benar-benar kosong tampil 0; belum diketahui tampil kata-katanya.
    [t('Perlu tindakan'), priorities, t('lihat daftar prioritas')],
    [t('Terisolir'), isolated !== null ? isolated
      : mtIsolir !== null ? t('{n} terdeteksi', { n: fmtNum(mtIsolir) })
      : mtIsolirPartial ? t('Sebagian terdeteksi') : t('Belum diketahui'),
      isolated !== null ? t('lihat sumber isolir di bawah')
        : mtIsolir !== null
          ? (mtIsolirActive !== null
            ? t('terdeteksi profil/address-list MikroTik (belum terverifikasi Billing): {a} aktif, {o} offline',
              { a: fmtNum(mtIsolirActive), o: fmtNum(mtIsolirOffline) })
            : t('terdeteksi profil/address-list MikroTik (belum terverifikasi Billing); aktif/offline belum diketahui'))
          : mtIsolirPartial
            ? t('PPPoE {ppp}, voucher {voucher} terdeteksi MikroTik (belum terverifikasi Billing); total gabungan belum diketahui karena ada data MikroTik yang belum segar/tidak lengkap',
              { ppp: mtIsolirPartial.ppp === null ? t('belum diketahui') : fmtNum(mtIsolirPartial.ppp),
                voucher: mtIsolirPartial.hotspot === null ? t('belum diketahui') : fmtNum(mtIsolirPartial.hotspot) })
            : t('status isolir Billing belum terhubung; deteksi MikroTik belum diketahui')],
    [t('Antrean tugas'), queue.queue, queueNoteForSnapshot(d, queue)],
    [t('Saran cocokkan'), mapping,
      unmatched !== null
        ? t('dari {n} ONU yang belum cocok ke modem', { n: fmtNum(unmatched) })
        : t('ONU belum cocok ke modem')],
  ];
  return `<section class="pusat-summary" aria-label="${esc(t('Ringkasan'))}">
    ${cards.map(([label, value, note]) => `<div class="pusat-stat">
      <span>${escClean(label)}</span><strong class="${value === null || typeof value === 'string' ? 'pusat-stat-text' : ''}">${value === null ? esc(t('Belum diketahui')) : escClean(typeof value === 'string' ? value : fmtNum(value))}</strong><small>${escClean(note)}</small>
    </div>`).join('')}
  </section>`;
}

function prioritiesHtml(d, limit = 10, { actions = true, expandable = false, hideNote = false } = {}) {
  if (!d.priorities.length) return emptyConclusion(d, t('Belum ada prioritas. Kalau ada modem bermasalah, daftarnya muncul di sini.'));
  const shown = Math.min(limit, d.priorities.length);
  const rows = expandable ? d.priorities : d.priorities.slice(0, limit);
  return `<ol class="pusat-list" ${expandable ? 'data-expandable="priorities"' : ''}>${rows.map((row, idx) => {
    const hiddenAttr = expandable && idx >= limit && !expandedLists.priorities ? ' hidden' : '';
    if (!isObj(row)) return `<li${hiddenAttr}><div class="pusat-row-main"><strong>${esc(text(row))}</strong></div></li>`;
    const title = pickText(row, ['title', 'judul', 'name', 'nama', 'label', 'pppoe_username', 'device_name']) || t('Perlu dicek');
    const detail = pickText(row, ['detail', 'description', 'keterangan', 'message', 'reason', 'alasan', 'note']);
    const pon = pickText(row, ['pon', 'pon_port']);
    const rx = pick(row, ['rx_power', 'rx']);
    const rxCompare = isObj(row.rx_compare) ? row.rx_compare : null;
    const meta = [
      pickText(row, ['pppoe_username', 'pppoe', 'username']),
      row.belum_melapor_sejak_restart === true
        || /belum_melapor|not_reported/.test(String(row.online_state || ''))
        ? t('belum melapor sejak ACS restart (belum tentu offline)') : null,
      pickText(row, ['odp_name', 'odp']),
      pon ? `PON ${pon}` : null,
      !rxCompare && rx !== undefined && num(rx) !== null ? `RX ${fmtRx(rx)}` : null,
    ].filter((part) => part && part !== title).join(' · ');
    return `<li${hiddenAttr}>
      <div class="pusat-row-main"><strong>${esc(title)}</strong>
        ${detail && detail !== title ? `<small>${esc(detail)}</small>` : ''}
        ${meta ? `<small class="pusat-meta">${esc(meta)}</small>` : ''}
        ${rxCompare ? rxCompareHtml(rxCompare, { fallbackModemRx: num(rx) }) : ''}
      </div>
      <div class="pusat-row-side">${levelChip(pick(row, ['level', 'priority', 'prioritas', 'severity', 'status']))}${actions ? deviceButton(row) : ''}</div>
    </li>`;
  }).join('')}</ol>${expandable
    ? expandButton('priorities', d.priorities.length, shown)
    : hideNote ? '' : truncatedNote(shown, d.priorities.length)}`;
}

function odpStats(row) {
  let total = countOf(row, ['total', 'count', 'jumlah', 'total_modem', 'devices', 'onu']);
  let online = countOf(row, ['online', 'online_count', 'total_online']);
  let offline = countOf(row, ['offline', 'offline_count']);
  const weak = countOf(row, ['weak', 'weak_count', 'sinyal_lemah']) ?? 0;
  if (total === null && online !== null && offline !== null) total = online + offline;
  if (online === null && total !== null && offline !== null) online = Math.max(0, total - offline);
  if (offline === null && total !== null && online !== null) offline = Math.max(0, total - online);
  total = total ?? 0;
  online = Math.min(online ?? 0, total || (online ?? 0));
  offline = offline ?? 0;
  // Tanpa angka sama sekali statusnya belum diketahui, bukan "aman".
  const known = total > 0 || online > 0 || offline > 0;
  return { total, online, offline, weak, known };
}

function odpStatus(st) {
  if (!st.known) return 'unknown';
  return st.offline > 0 ? 'danger' : st.weak > 0 ? 'warn' : 'ok';
}

function odpMapHtml(d) {
  if (!d.odp.length) {
    return emptyConclusion(d, t('Data ODP belum ada. Isi nama ODP di detail modem, nanti petanya muncul di sini.'));
  }
  const rows = d.odp.slice(0, 60);
  const W = 640; const H = 360; const pad = 46;
  const coords = rows.map((row) => {
    const lat = num(pick(row, ['lat', 'latitude', 'lintang']));
    const lng = num(pick(row, ['lng', 'lon', 'long', 'longitude', 'bujur']));
    const valid = lat !== null && lng !== null && Math.abs(lat) <= 90 && Math.abs(lng) <= 180
      && !(lat === 0 && lng === 0);
    return valid ? { lat, lng } : { lat: null, lng: null };
  });
  const withCoords = coords.filter((c) => c.lat !== null && c.lng !== null);
  const useCoords = withCoords.length >= 2
    && new Set(withCoords.map((c) => `${c.lat},${c.lng}`)).size >= 2;
  let points;
  if (useCoords) {
    const lats = withCoords.map((c) => c.lat); const lngs = withCoords.map((c) => c.lng);
    const minLat = Math.min(...lats); const maxLat = Math.max(...lats);
    const minLng = Math.min(...lngs); const maxLng = Math.max(...lngs);
    points = rows.map((row, i) => {
      const c = coords[i];
      if (c.lat === null || c.lng === null) {
        return { x: pad + (i % 6) * ((W - pad * 2) / 5), y: H - 54 };
      }
      return {
        x: pad + ((c.lng - minLng) / Math.max(0.000001, maxLng - minLng)) * (W - pad * 2),
        y: H - pad - ((c.lat - minLat) / Math.max(0.000001, maxLat - minLat)) * (H - pad * 2),
      };
    });
  } else {
    const cols = Math.max(1, Math.ceil(Math.sqrt(rows.length * (W / H))));
    const cellW = (W - pad * 2) / cols;
    const rowsCount = Math.ceil(rows.length / cols);
    const cellH = (H - pad * 2) / Math.max(1, rowsCount);
    points = rows.map((_, i) => ({
      x: pad + cellW * ((i % cols) + 0.5),
      y: pad + cellH * (Math.floor(i / cols) + 0.5),
    }));
  }
  // Titik jangan tertutup kotak OLT di tengah.
  points = points.map((p) => (Math.abs(p.x - W / 2) < 48 && Math.abs(p.y - H / 2) < 36
    ? { x: Math.min(W - pad, Math.max(pad, p.x + (p.x < W / 2 ? -56 : 56))), y: p.y }
    : p));
  const nodes = rows.map((row, i) => {
    const st = odpStats(row);
    const name = pickText(row, ['name', 'nama', 'odp_name', 'odp', 'label']) || text(row) || `ODP ${i + 1}`;
    const status = odpStatus(st);
    const countText = st.known ? `${st.online}/${st.total}` : '?';
    const r = Math.max(13, Math.min(24, 10 + Math.sqrt(st.total) * 2.4));
    const countSize = countText.length <= 3 ? 11 : countText.length <= 5 ? 10 : 8.5;
    const label = name.length > 16 ? `${name.slice(0, 15)}…` : name;
    const labelX = Math.min(W - 54, Math.max(54, points[i].x));
    const labelY = Math.min(H - 6, points[i].y + r + 14);
    return `<g class="pusat-odp-node ${status}">
      <title>${esc(name)} · ${st.known ? `${st.online}/${st.total} online` : esc(t('belum ada angka modem di ODP ini'))}${st.weak ? ` · ${st.weak} ${esc(t('sinyal lemah'))}` : ''}</title>
      <circle cx="${points[i].x.toFixed(1)}" cy="${points[i].y.toFixed(1)}" r="${r.toFixed(1)}"></circle>
      <text class="pusat-odp-count" font-size="${countSize}" x="${points[i].x.toFixed(1)}" y="${(points[i].y + 4).toFixed(1)}" text-anchor="middle">${countText}</text>
      <text class="pusat-odp-label" x="${labelX.toFixed(1)}" y="${labelY.toFixed(1)}" text-anchor="middle">${esc(label)}</text>
    </g>`;
  }).join('');
  const lines = points.map((p) => `<line x1="${W / 2}" y1="${H / 2}" x2="${p.x.toFixed(1)}" y2="${p.y.toFixed(1)}"></line>`).join('');
  const chips = d.odp.slice(0, 100).map((row, i) => {
    const st = odpStats(row);
    const name = pickText(row, ['name', 'nama', 'odp_name', 'odp', 'label']) || text(row) || `ODP ${i + 1}`;
    const avg = pick(row, ['avg_rx', 'rx_avg', 'rata_rata_rx']);
    return `<span class="pusat-chip ${st.offline ? 'is-danger' : st.weak ? 'is-warn' : ''}">
      <strong>${esc(name)}</strong> ${st.known ? `${st.online}/${st.total} online` : esc(t('ODP kosong — belum ada modem terdaftar'))}${st.weak ? ` · ${st.weak} ${esc(t('lemah'))}` : ''}${avg !== undefined && num(avg) !== null ? ` · RX ${esc(fmtRx(avg))}` : ''}
    </span>`;
  }).join('');
  return `<div class="pusat-map" role="img" aria-label="${esc(t('Peta sederhana ODP'))}">
      <svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
        <g class="pusat-map-lines">${lines}</g>
        <g class="pusat-map-center"><rect x="${W / 2 - 34}" y="${H / 2 - 15}" width="68" height="30" rx="8"></rect>
        <text x="${W / 2}" y="${H / 2 + 4}" text-anchor="middle">OLT</text></g>
        ${nodes}
      </svg>
    </div>
    <p class="pusat-note">${useCoords
      ? esc(t('Titik mengikuti koordinat ODP. Angka di titik: online / total modem.'))
      : esc(t('Peta skema (koordinat ODP belum ada). Angka di titik: online / total modem. Merah ada yang offline, kuning ada sinyal lemah.'))}</p>
    <div class="pusat-chips">${chips}</div>
    ${d.odp.length > rows.length ? `<p class="pusat-note">${esc(t('Peta menampilkan {shown} ODP pertama dari {total}; daftar di bawahnya sampai 100.', { shown: rows.length, total: d.odp.length }))}</p>` : ''}`;
}

function signalValue(row) {
  // Tanpa field generik value/nilai: itu bisa jumlah sinyal lemah,
  // bukan RX, dan akan tampil sebagai dBm palsu.
  return num(pick(row, ['avg_rx', 'rx_avg', 'rx', 'rx_power', 'rata_rata_rx', 'average_rx']));
}

function signalChartHtml(points, days, d = null) {
  if (d && !d.available) return emptyConclusion(d, '');
  const rows = (points || []).filter(isObj);
  const dateOf = (row) => {
    const m = String(pick(row, ['date', 'tanggal', 'day', 'at']) || '').match(/\d{4}-\d{2}-\d{2}/);
    return m ? m[0] : '';
  };
  const byDate = new Map();
  rows.forEach((row) => { const d = dateOf(row); if (d) byDate.set(d, row); });
  if (!byDate.size) {
    return emptyNote(t('Grafik sinyal belum ada datanya. Data harian akan muncul setelah server mencatat riwayat sinyal.'));
  }
  // Sumbu X = tanggal kalender nyata (WIB) sebanyak rentang yang dipilih,
  // berakhir hari ini. Hari tanpa catatan kosong/jeda, garis tidak
  // direntangkan seolah datanya ada.
  const todayWib = new Intl.DateTimeFormat('en-CA', {
    timeZone: 'Asia/Jakarta', year: 'numeric', month: '2-digit', day: '2-digit',
  }).format(new Date());
  const lastData = [...byDate.keys()].sort().pop();
  const endKey = lastData > todayWib ? lastData : todayWib;
  const end = new Date(`${endKey}T00:00:00Z`);
  const slots = [];
  for (let i = days - 1; i >= 0; i -= 1) {
    const d = new Date(end.getTime() - i * 86400000);
    const key = d.toISOString().slice(0, 10);
    slots.push({ key, row: byDate.get(key) || null });
  }
  const dataDays = slots.filter((slot) => slot.row).length;
  if (!dataDays) {
    return emptyNote(t('Belum ada data sinyal pada {days} hari terakhir. Data terakhir tanggal {date}.',
      { days, date: shortDate(lastData) }));
  }
  const values = slots.map((slot) => (slot.row ? signalValue(slot.row) : null));
  const weakValues = slots.map((slot) => (slot.row
    ? num(pick(slot.row, ['weak', 'weak_count', 'sinyal_lemah', 'critical'])) : null));
  const hasRx = values.some((v) => v !== null);
  const hasWeak = weakValues.some((v) => v !== null);
  const series = hasRx ? values : weakValues;
  if (series.every((v) => v === null)) {
    return emptyNote(t('Grafik sinyal belum ada datanya. Data harian akan muncul setelah server mencatat riwayat sinyal.'));
  }
  const W = 640; const H = 230; const padL = 52; const padT = 30; const padB = 34;
  // Ruang kanan hanya bila batang lemah digambar: sumbu kanan
  // 0..weakMax benar-benar tampil, bukan cuma disebut di legenda.
  const padR = hasRx && hasWeak ? 48 : 14;
  const nums = series.filter((v) => v !== null);
  let min = Math.min(...nums); let max = Math.max(...nums);
  // Rentang sempit (mis. -22,1..-22,0) tidak boleh membuat sumbu
  // bertabrakan dan titik terakhir keluar plot: lebarkan domain
  // minimal 2 dB (RX) dan beri ruang atas/bawah yang cukup.
  const minSpan = hasRx ? 2 : 2;
  if (max - min < minSpan) { const midV = (min + max) / 2; min = midV - minSpan / 2; max = midV + minSpan / 2; }
  const span = max - min;
  min -= span * 0.18; max += span * 0.18;
  // Seri jumlah modem berskala dari 0, tidak negatif/melayang.
  if (!hasRx) min = 0;
  const x = (i) => padL + (slots.length === 1 ? (W - padL - padR) / 2 : (i / (slots.length - 1)) * (W - padL - padR));
  const y = (v) => Math.max(padT + 4, Math.min(H - padB - 4, padT + (1 - (v - min) / (max - min)) * (H - padT - padB)));
  // Garis putus di hari kosong, tidak menyambung seolah data ada.
  const segments = [];
  let segment = [];
  series.forEach((v, i) => {
    if (v === null) {
      if (segment.length > 1) segments.push(segment);
      segment = [];
    } else {
      segment.push(`${x(i).toFixed(1)},${y(v).toFixed(1)}`);
    }
  });
  if (segment.length > 1) segments.push(segment);
  const weakMax = Math.max(1, ...weakValues.filter((v) => v !== null));
  const barW = Math.max(3, Math.min(18, (W - padL - padR) / Math.max(1, slots.length) * 0.55));
  const barLabels = []; const bars = hasRx && hasWeak ? weakValues.map((v, i) => {
    if (v === null) return '';
    const h = Math.max(v > 0 ? 3 : 0, (v / weakMax) * (H - padT - padB) * 0.45);
    const barX = Math.max(padL, Math.min(W - padR - barW, x(i) - barW / 2));
    const labelX = Math.max(padL + 8, Math.min(W - padR - 8, x(i)));
    let labelY = Math.max(14, Math.min(H - padB - 4, H - padB - h - 5)); const lineY = values[i] === null ? null : y(values[i]); if (lineY !== null && Math.abs(labelY - lineY) < 16) labelY = Math.max(14, Math.min(lineY - 16, H - padB - 4));
    barLabels.push(`<text class="pusat-chart-bar-label" x="${labelX.toFixed(1)}" y="${labelY.toFixed(1)}" text-anchor="middle">${esc(fmtNum(v))}</text>`); return `<rect class="pusat-chart-bar" x="${barX.toFixed(1)}" y="${(H - padB - h).toFixed(1)}" width="${barW.toFixed(1)}" height="${h.toFixed(1)}" rx="2"><title>${esc(shortDate(slots[i].key))} \u00b7 ${esc(fmtNum(v))} ${esc(t('sinyal lemah'))}</title></rect>`;
  }).join('') : '';
  const dots = series.map((v, i) => (v === null ? '' : `<circle class="pusat-chart-dot" cx="${x(i).toFixed(1)}" cy="${y(v).toFixed(1)}" r="3.2"><title>${esc(shortDate(slots[i].key))} \u00b7 ${hasRx ? esc(fmtRx(v)) : `${esc(fmtNum(v))} ${esc(t('sinyal lemah'))}`}</title></circle>`)).join('');
  const fmtAxis = (v) => (hasRx ? fmtNum(v, 2) : fmtNum(Math.round(v)));
  const latest = [...series].reverse().find((v) => v !== null);
  const latestText = hasRx
    ? t('Terakhir: rata-rata RX {value}.', { value: fmtRx(latest) })
    : t('Terakhir: {n} modem sinyal lemah.', { n: fmtNum(latest) });
  const daysText = dataDays < days
    ? ` ${t('Baru ada data {n} hari dari {days} hari; hari kosong berarti belum ada catatan.', { n: dataDays, days })}`
    : '';
  const mid = slots[Math.floor((slots.length - 1) / 2)];
  const showBars = hasRx && hasWeak;
  const barTopY = H - padB - (H - padT - padB) * 0.45;
  const legend = showBars
    ? t('Legenda: garis = rata-rata RX (dBm, sumbu kiri); batang kuning = jumlah modem yang sampel terakhir hari itu sinyalnya lemah (sumbu kanan 0–{n} modem).', { n: fmtNum(weakMax) })
    : hasRx
      ? t('Legenda: garis = rata-rata RX (dBm, sumbu kiri).')
      : t('Legenda: garis = jumlah modem sinyal lemah per hari (sumbu kiri).');
  return `<p class="pusat-note">${esc(legend)}</p><div class="pusat-chart" role="img" aria-label="${esc(t('Grafik sinyal {days} hari', { days }))}">
    <svg viewBox="0 0 ${W} ${H}" preserveAspectRatio="xMidYMid meet" aria-hidden="true">
      <line class="pusat-chart-axis" x1="${padL}" y1="${padT}" x2="${padL}" y2="${H - padB}"></line>
      <line class="pusat-chart-axis" x1="${padL}" y1="${H - padB}" x2="${W - padR}" y2="${H - padB}"></line>
      <line class="pusat-chart-axis" x1="${padL}" y1="${((padT + H - padB) / 2).toFixed(1)}" x2="${W - padR}" y2="${((padT + H - padB) / 2).toFixed(1)}" stroke-dasharray="3 4" opacity="0.45"></line>
      <text class="pusat-chart-label" x="${padL - 6}" y="${padT + 4}" text-anchor="end">${esc(fmtAxis(max))}</text>
      <text class="pusat-chart-label" x="${padL - 6}" y="${((padT + H - padB) / 2 + 4).toFixed(1)}" text-anchor="end">${esc(fmtAxis((min + max) / 2))}</text>
      <text class="pusat-chart-label" x="${padL - 6}" y="${H - padB}" text-anchor="end">${esc(fmtAxis(min))}</text>
      <text class="pusat-chart-label" x="${padL - 6}" y="${padT - 10}" text-anchor="end">${hasRx ? 'dBm' : esc(t('modem'))}</text>
      ${showBars ? `<line class="pusat-chart-axis" x1="${W - padR}" y1="${barTopY.toFixed(1)}" x2="${W - padR}" y2="${H - padB}"></line>
      <text class="pusat-chart-label" x="${W - padR + 6}" y="${(barTopY + 4).toFixed(1)}">${esc(fmtNum(weakMax))}</text>
      <text class="pusat-chart-label" x="${W - padR + 6}" y="${H - padB}">0</text>
      <text class="pusat-chart-label" x="${W - padR + 6}" y="${padT - 10}">${esc(t('modem'))}</text>` : ''}
      ${bars}
      ${segments.map((pts) => `<polyline class="pusat-chart-line" points="${pts.join(' ')}"></polyline>`).join('')}
      ${dots}${barLabels.join('')}
      <text class="pusat-chart-label" x="${padL}" y="${H - 10}">${esc(shortDate(slots[0].key))}</text>
      <text class="pusat-chart-label" x="${(W / 2).toFixed(0)}" y="${H - 10}" text-anchor="middle">${esc(shortDate(mid.key))}</text>
      <text class="pusat-chart-label" x="${W - padR}" y="${H - 10}" text-anchor="end">${esc(shortDate(slots[slots.length - 1].key))}</text>
    </svg></div>
    <p class="pusat-note">${esc(latestText)}${esc(daysText)} ${showBars
      ? esc(t('Garis: rata-rata sinyal masuk (RX) dalam dBm, makin dekat ke 0 makin bagus. Batang kuning: jumlah modem yang sampel terakhir hari itu lemah menurut ambang sekarang; hari ini masih berjalan dan bisa berubah, jadi bisa beda sesaat dari angka live.'))
      : hasRx
        ? esc(t('Garis: rata-rata sinyal masuk (RX) dalam dBm, makin dekat ke 0 makin bagus.'))
        : esc(t('Garis: jumlah modem sinyal lemah per hari.'))}</p>`;
}

function ponHtml(d, limit = Infinity) {
  if (!d.pon.length) return emptyConclusion(d, t('Kapasitas PON belum ada datanya. Cek OLT dulu di menu SmartOLT.'));
  const rows = d.pon.slice(0, limit);
  return `<div class="pusat-bars">${rows.map((row) => {
    const port = pickText(row, ['port', 'pon_port', 'pon', 'name', 'nama']);
    const olt = pickText(row, ['olt_name', 'olt', 'oltName']);
    const used = countOf(row, ['used', 'total', 'count', 'terpakai', 'onu', 'online', 'jumlah']);
    const capacity = countOf(row, ['capacity', 'kapasitas', 'max', 'maksimal', 'limit', 'total_capacity']);
    // Persen hitungan sendiri lebih pasti; field persen server bisa
    // berbentuk pecahan 0-1 (utilization) atau 0-100.
    let percent = used !== null && capacity ? (used / capacity) * 100 : null;
    if (percent === null) {
      percent = num(pick(row, ['percent', 'percentage', 'persen', 'usage_percent']));
      if (percent === null) {
        const fraction = num(pick(row, ['utilization', 'ratio', 'usage_ratio']));
        if (fraction !== null) percent = fraction <= 1 ? fraction * 100 : fraction;
      }
    }
    // Persen tampil apa adanya (70/64 = 109%); hanya lebar batang
    // dan aria yang dibatasi 100.
    const pct = percent === null ? null : Math.max(0, percent);
    const barPct = pct === null ? null : Math.min(100, pct);
    const freeRaw = num(pick(row, ['free', 'sisa', 'remaining']))
      ?? (used !== null && capacity !== null ? capacity - used : null);
    const free = freeRaw === null ? null : Math.max(0, freeRaw);
    const ponLabel = !port ? 'PON -' : /^pon\b/i.test(port) ? port : `PON ${port}`;
    const label = `${olt ? `${olt} · ` : ''}${ponLabel}`;
    const statusText = pct === null ? '' : pct >= 100 ? t('Penuh') : pct >= 90 ? t('Hampir penuh') : '';
    const ageSecs = ageSecsOf(row);
    const pollSecsRaw = num(pick(row, ['poll_secs', 'polling_secs', 'interval_secs']));
    // Clamp jeda cek sama dengan server/SmartOLT (60-86400).
    const pollSecs = pollSecsRaw === null ? null : Math.min(86400, Math.max(60, Math.round(pollSecsRaw)));
    const staleRaw = pick(row, ['cache_stale', 'stale', 'basi']);
    const stale = ageSecs === null ? true : pollSecs !== null && ageSecs >= pollSecs;
    const freshness = ageSecs === null
      ? t('data OLT belum pernah terbaca')
      : `${t('data OLT')} ${relativeAgeText(ageSecs)}${pollSecs !== null ? ` · ${t('cek tiap {n} detik', { n: fmtNum(pollSecs) })}` : ''} · ${stale ? t('BASI, cek lagi') : t('segar')}`;
    return `<div class="pusat-bar-row">
      <div class="pusat-bar-head"><strong>${esc(label)}${statusText ? ` <span class="tag ${pct >= 100 ? 'tag-off' : 'tag-warn'}">${esc(statusText)}</span>` : ''}</strong>
        <span>${used === null ? '-' : esc(fmtNum(used))}${capacity !== null ? ` / ${esc(fmtNum(capacity))}` : ''} ONU${free !== null ? ` · ${esc(t('sisa {n}', { n: fmtNum(free) }))}` : ''}${pct !== null ? ` · ${esc(fmtNum(pct))}%` : ''}</span></div>
      <small class="pusat-note">${esc(freshness)}</small>
      <div class="pusat-bar-track" role="progressbar" aria-label="${esc(label)}" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${barPct === null ? 0 : Math.round(barPct)}">
        <div class="pusat-bar-fill ${pct !== null && pct >= 100 ? 'is-danger' : pct !== null && pct >= 90 ? 'is-warn' : ''}" style="width:${barPct === null ? 0 : barPct.toFixed(1)}%"></div>
      </div>
    </div>`;
  }).join('')}</div>
  ${truncatedNote(rows.length, d.pon.length)}
  ${(() => { const note = pickText(rows.find((row) => pickText(row, ['capacity_note', 'catatan_kapasitas'])) || {}, ['capacity_note', 'catatan_kapasitas']); return note ? `<p class="pusat-note">${esc(note)}</p>` : ''; })()}
  <p class="pusat-note">${esc(t('Angka ini jumlah ONU di OLT, bukan jumlah modem di ACS. Penuh = 100%, hampir penuh = 90% atau lebih. PON penuh/hampir penuh sebaiknya tidak ditambah pelanggan baru sebelum disiapkan jalur lain.'))}</p>`;
}

function mappingHtml(d) {
  if (!d.mapping.length) return emptyConclusion(d, t('Belum ada saran. ONU yang belum cocok dengan modem ACS akan disarankan di sini.'));
  return `<ol class="pusat-list" data-expandable="mapping">${d.mapping.map((row, idx) => {
    const hiddenAttr = idx >= 12 && !expandedLists.mapping ? ' hidden' : '';
    if (!isObj(row)) return `<li${hiddenAttr}><div class="pusat-row-main"><strong>${esc(text(row))}</strong></div></li>`;
    const onu = pickText(row, ['onu_name', 'onu', 'name', 'nama', 'mac', 'serial_number', 'sn']) || t('ONU belum cocok');
    const target = pickText(row, ['suggested_pppoe', 'pppoe_username', 'pppoe', 'device_name', 'suggested_name', 'modem', 'target']);
    const confidenceRaw = num(pick(row, ['confidence', 'score', 'keyakinan', 'similarity', 'match_percent']));
    // Samakan dulu ke persen 0-100: 0,85 dan 85 sama-sama 85%.
    const confidence = confidenceRaw === null ? null
      : Math.max(0, Math.min(100, confidenceRaw < 1 ? confidenceRaw * 100 : confidenceRaw));
    const confText = confidence === null ? '' : `${fmtNum(confidence, 1)}%`;
    const reason = pickText(row, ['reason', 'alasan', 'detail', 'keterangan', 'note']);
    const nameWarning = pickText(row, ['name_warning', 'peringatan_nama']);
    const nameMismatch = truthy(row.name_mismatch) || Boolean(nameWarning);
    const pon = pickText(row, ['pon', 'pon_port']);
    const meta = [
      pickText(row, ['mac', 'serial_number', 'sn']),
      pon ? `PON ${pon}` : null,
      pickText(row, ['odp_name', 'odp']),
    ].filter((part) => part && part !== onu && part !== target).join(' · ');
    return `<li${hiddenAttr}>
      <div class="pusat-row-main">
        <strong>${t('ONU (nama OLT)')}: ${esc(onu)}${target ? ` → ${t('modem (PPPoE)')}: ${esc(target)}` : ''}</strong>${nameMismatch ? ` <span class="tag tag-warn">${t('nama beda')}</span>` : ''}
        ${nameMismatch ? `<small class="text-danger"><strong>${esc(t('Peringatan nama beda'))}:</strong> ${esc(nameWarning || t('Nama OLT tidak sama dengan PPPoE; ini hanya saran kemiripan nama, bukan bukti pelanggan yang sama. Periksa MAC/serial sebelum cocokkan manual.'))}</small>` : ''}
        ${reason && reason !== nameWarning ? `<small>${esc(reason)}</small>` : ''}
        ${meta ? `<small class="pusat-meta">${esc(meta)}</small>` : ''}
      </div>
      <div class="pusat-row-side">
        ${confText ? `<span class="tag ${!nameMismatch && confidence !== null && confidence >= 80 ? 'tag-on' : 'tag-warn'}">${esc(nameMismatch ? t('kemiripan nama {n} — nama beda', { n: confText }) : t('yakin {n}', { n: confText }))}</span>` : ''}
        ${deviceButton(row)}
      </div>
    </li>`;
  }).join('')}</ol>
  ${expandButton('mapping', d.mapping.length, Math.min(12, d.mapping.length))}
  <p class="pusat-note">${esc(t('Ini hanya saran dari kemiripan nama. Periksa dulu nama/MAC-nya, lalu cocokkan manual di menu SmartOLT.'))}</p>
  <button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="olt">${esc(t('Buka SmartOLT'))}</button>`;
}

function firmwareHtml(d) {
  const cov = d.firmwareCoverage || {};
  const readable = countOf(cov, ['readable', 'terbaca']);
  const covTotal = countOf(cov, ['total', 'total_modem']);
  const unknown = countOf(cov, ['unknown', 'belum_terbaca']);
  const coverageNote = readable !== null && covTotal !== null
    ? `<p class="pusat-note">${esc(t('Cakupan data firmware: versi terbaca {readable} dari {total} modem{unknown}.', { readable: fmtNum(readable), total: fmtNum(covTotal), unknown: unknown ? t('; {n} modem versinya belum terbaca dan tidak dihitung lama/baru', { n: fmtNum(unknown) }) : '' }))}</p>` : '';
  if (!d.firmware.length) return emptyConclusion(d, t('Belum ada modem yang versinya lebih lama dari versi terbaru model yang sama.')) + coverageNote;
  return `<ol class="pusat-list">${d.firmware.slice(0, 12).map((row) => {
    if (!isObj(row)) return `<li><div class="pusat-row-main"><strong>${esc(text(row))}</strong></div></li>`;
    const name = pickText(row, ['name', 'nama', 'model', 'model_name', 'pppoe_username', 'device_name', 'firmware', 'version', 'versi']) || t('Modem');
    const version = pickText(row, ['firmware', 'version', 'versi', 'software_version', 'current_version']);
    const latest = pickText(row, ['latest', 'latest_version', 'versi_terbaru', 'newest']);
    const count = countOf(row, ['count', 'jumlah', 'total']);
    const versionLine = [
      version && version !== name ? `${t('versi')} ${version}` : null,
      latest && latest !== version ? `${t('terbaru')} ${latest}` : null,
      pickText(row, ['pppoe_username', 'pppoe']),
    ].filter((part) => part && part !== name).join(' · ');
    const detail = pickText(row, ['detail', 'keterangan', 'note']);
    return `<li>
      <div class="pusat-row-main"><strong>${esc(name)}</strong>${versionLine ? `<small>${esc(versionLine)}</small>` : ''}${detail && detail !== name ? `<small>${esc(detail)}</small>` : ''}</div>
      <div class="pusat-row-side">
        ${count !== null ? `<span class="tag tag-warn">${esc(t('{n} modem', { n: fmtNum(count) }))}</span>` : ''}
        ${deviceButton(row)}
      </div>
    </li>`;
  }).join('')}</ol>${truncatedNote(Math.min(12, d.firmware.length), d.firmware.length)}${coverageNote}`;
}

function securityHtml(d) {
  if (!d.security.length) return emptyConclusion(d, t('Hasil cek keamanan belum ada datanya.'));
  const icon = { ok: '✓', warn: '!', danger: '×', info: 'i' };
  return `<ol class="pusat-list pusat-checks">${d.security.map((row) => `<li>
    <span class="pusat-check-icon is-${esc(row.status)}" aria-hidden="true">${icon[row.status] || 'i'}</span>
    <div class="pusat-row-main"><strong>${escClean(row.label)}</strong>
      ${row.detail ? `<small>${escClean(row.detail)}</small>` : ''}</div>
    <span class="tag ${row.status === 'ok' ? 'tag-on' : row.status === 'danger' ? 'tag-off' : row.status === 'warn' ? 'tag-warn' : 'tag-info'}">${
      row.status === 'ok' ? esc(t('Aman')) : row.status === 'info' ? esc(t('Info')) : esc(t('Perlu cek'))}</span>
  </li>`).join('')}</ol>`;
}

function isolatedHtml(d) {
  if (!d.available) return emptyConclusion(d, '');
  const entries = isolirEntries(d);
  const { mtIsolir, mtIsolirActive, mtIsolirOffline, mtIsolirPartial } = summaryCounts(d);
  const statusTag = (status) => status === 'aktif'
    ? `<span class="tag tag-info">${esc(t('Aktif'))}</span>`
    : status === 'offline'
      ? `<span class="tag tag-off">${esc(t('Offline'))}</span>`
      : `<span class="tag tag-warn">${esc(t('Aktif/offline belum diketahui'))}</span>`;
  let mtHtml = '';
  if (entries.length || mtIsolir !== null || mtIsolirPartial) {
    const head = mtIsolir !== null
      ? (mtIsolirActive !== null
        ? t('{n} terdeteksi di MikroTik (profil/address-list, belum terverifikasi Billing): {a} aktif, {o} offline.',
          { n: fmtNum(mtIsolir), a: fmtNum(mtIsolirActive), o: fmtNum(mtIsolirOffline) })
        : t('{n} terdeteksi di MikroTik (profil/address-list, belum terverifikasi Billing); jumlah aktif/offline belum diketahui.',
          { n: fmtNum(mtIsolir) }))
      : t('Nama terdeteksi di MikroTik (profil/address-list, belum terverifikasi Billing), tetapi total gabungan belum diketahui karena ada data MikroTik yang belum segar/tidak lengkap.');
    const shown = entries.slice(0, 30);
    mtHtml = `<p class="pusat-note">${esc(head)}</p>`
      + (shown.length
        ? `<ol class="pusat-list">${shown.map((x) => `<li>
            <div class="pusat-row-main">${ellipsisNameHtml(x.name)}
            <small>${esc(x.kind)} · ${esc(x.router)} · ${esc(t('terdeteksi MikroTik, belum terverifikasi Billing'))}${x.fresh ? '' : ` · ${esc(t('data MikroTik belum segar'))}`}</small></div>
            ${statusTag(x.status)}</li>`).join('')}</ol>`
          + truncatedNote(shown.length, entries.length)
          + (entries.some((x) => !x.status)
            ? `<p class="pusat-note">${esc(t('Nama bertanda belum diketahui berarti server belum mengirim status aktif/offline per nama; bukan berarti offline.'))}</p>` : '')
        : emptyNote(t('Jumlahnya terdeteksi, tetapi nama-namanya belum dikirim server.')));
  }
  if (!d.isolated.length) {
    if (mtHtml) return mtHtml + emptyNote(t('Status isolir resmi Billing belum terhubung ke ACS, jadi daftar deteksi ini bisa belum lengkap.'));
    if (d.isolatedStatus?.known === false) {
      return emptyNote(t('Belum diketahui — status isolir Billing belum terhubung dan deteksi MikroTik belum diketahui. Daftar kosong bukan berarti tidak ada pelanggan terisolir.'));
    }
    return emptyConclusion(d, t('Tidak ada pelanggan terisolir pada data terakhir.'));
  }
  return mtHtml + `<p class="pusat-note">${esc(t('Ditandai manual lewat tag modem di ACS (bukan data Billing):'))}</p>`
    + `<ol class="pusat-list">${d.isolated.slice(0, 15).map((row) => {
    if (!isObj(row)) return `<li><div class="pusat-row-main"><strong>${esc(text(row))}</strong></div></li>`;
    const name = pickText(row, ['name', 'nama', 'pppoe_username', 'pppoe', 'username', 'device_name']) || t('Pelanggan');
    const source = pickText(row, ['source', 'sumber', 'origin', 'dari', 'via']) || t('sumber belum diketahui');
    const since = pick(row, ['since', 'isolated_at', 'at', 'created_at', 'sejak', 'time']);
    const reason = pickText(row, ['reason', 'alasan', 'detail', 'keterangan', 'note']);
    return `<li>
      <div class="pusat-row-main">${ellipsisNameHtml(name)}
        <small>${esc(t('Sumber'))}: ${esc(source)}${since ? ` · ${esc(t('sejak'))} ${esc(fmtWhen(since))}` : ''}</small>
        ${reason ? `<small>${esc(reason)}</small>` : ''}
      </div>
      <div class="pusat-row-side"><span class="tag tag-off">${esc(t('Tag ACS'))}</span>${deviceButton(row)}</div>
    </li>`;
  }).join('')}</ol>
  ${truncatedNote(Math.min(15, d.isolated.length), d.isolated.length)}`;
}

function backupHtml(d) {
  if (!d.available) return emptyConclusion(d, '');
  const b = d.backup;
  if (!b) {
    return `${emptyNote(t('Status cadangan data belum ada. Restore terakhir: belum pernah / belum ada catatan. Unduh cadangan berkala dari Pengaturan agar data aman.'))}
      ${state.role === 'admin' ? `<div class="pusat-actions"><a class="btn btn-ghost btn-sm" href="/api/backup.db" download>${esc(t('Unduh cadangan data'))}</a>
      <button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="settings">${esc(t('Buka Pengaturan'))}</button></div>` : ''}`;
  }
  const statusOnly = pickText(b, ['status', 'state', 'kondisi']);
  if (!pick(b, ['last_backup_at', 'last_at', 'last', 'terakhir', 'created_at', 'at', 'backup_at', 'filename', 'file'])
      && !(b._list || []).length && statusOnly
      && !pickText(b, ['restore_status', 'status_restore', 'restore'])
      && !pick(b, ['last_restore_at', 'restore_at', 'restored_at', 'restore_terakhir'])) {
    return `${emptyNote(statusOnly)}<dl class="pusat-facts"><div><dt>${esc(t('Restore terakhir'))}</dt><dd>${esc(t('Belum pernah / belum ada catatan'))}</dd></div></dl>`;
  }
  const last = pick(b, ['last_backup_at', 'last_at', 'last', 'terakhir', 'created_at', 'at', 'backup_at']);
  const size = pick(b, ['size_bytes', 'size', 'ukuran', 'bytes', 'file_size']);
  const restoreAt = pick(b, ['last_restore_at', 'restore_at', 'restored_at', 'restore_terakhir']);
  const restoreStatus = pickText(b, ['restore_status', 'status_restore', 'restore']);
  const status = pickText(b, ['status', 'state', 'kondisi']);
  const next = pick(b, ['next_backup_at', 'next_at', 'jadwal_berikutnya', 'schedule']);
  const fileRaw = pickText(b, ['filename', 'file', 'name', 'nama_file']);
  const file = fileRaw ? fileRaw.split('/').pop() : null;
  const downloadUrl = pickText(b, ['download_url', 'url']);
  // Hanya path lokal: "//host-lain" adalah URL eksternal, bukan lokal.
  const safeUrl = downloadUrl.startsWith('/') && !downloadUrl.startsWith('//')
    && !downloadUrl.includes('\\') ? downloadUrl : '/api/backup.db';
  const rows = [
    [t('Cadangan terakhir'), last ? fmtWhen(last) : '-'],
    [t('Ukuran'), size !== undefined ? fmtBytes(size) : '-'],
    [t('Nama berkas'), file || '-'],
    [t('Status'), status || '-'],
    [t('Restore terakhir'), restoreAt ? fmtWhen(restoreAt) : (restoreStatus || t('Belum pernah / belum ada catatan'))],
    [t('Cadangan berikutnya'), next ? (Number.isNaN(Date.parse(next)) ? t(String(next)) : fmtWhen(next)) : '-'],
    ...(b.last_download_at ? [[t('Unduhan manual terakhir'), fmtWhen(b.last_download_at)]] : []),
    ...(b.auto_enabled !== undefined
      ? [[t('Cadangan otomatis'), truthy(b.auto_enabled) ? t('Aktif') : t('Nonaktif')]] : []),
    ...(num(b.retention_days) !== null
      ? [[t('Simpan cadangan'), t('{n} hari', { n: fmtNum(b.retention_days) })]] : []),
  ];
  const allBackups = (b._list || []).filter((row) => isObj(row));
  // Baris pertama biasanya cadangan terakhir yang sama dengan fakta di
  // atas; jangan tampil dobel.
  const firstIsLast = allBackups.length > 0 && (
    (file && pickText(allBackups[0], ['filename', 'file', 'name']).split('/').pop() === file)
    || (last && pick(allBackups[0], ['created_at', 'at', 'last_backup_at']) === last)
  );
  const list = (firstIsLast ? allBackups.slice(1) : allBackups).slice(0, 5);
  return `<dl class="pusat-facts">${rows.map(([k, v]) => `<div><dt>${esc(k)}</dt><dd>${esc(v)}</dd></div>`).join('')}</dl>
    ${list.length ? `<ol class="pusat-list pusat-list-compact">${list.map((row) => `<li>
      <div class="pusat-row-main"><strong>${esc((pickText(row, ['filename', 'file', 'name']) || t('Cadangan')).split('/').pop())}</strong>
      <small>${esc(fmtWhen(pick(row, ['created_at', 'at', 'last_backup_at'])))} · ${esc(fmtBytes(pick(row, ['size_bytes', 'size', 'bytes'])))}</small></div>
    </li>`).join('')}</ol>` : ''}
    ${b.auto_enabled !== undefined && !truthy(b.auto_enabled)
      ? `<p class="pusat-banner" role="alert">${esc(t('Cadangan otomatis Nonaktif (setelan Anda, tidak diubah aplikasi): cadangan berikutnya tidak dibuat sendiri. Aktifkan di Pengaturan bila ingin harian, atau unduh manual berkala.'))}</p>` : ''}
    <p class="pusat-note">${esc(t('Simpan salinan cadangan di luar STB. Restore hanya oleh admin dan jangan saat jam sibuk, karena data akan kembali ke waktu cadangan dibuat.'))}</p>
    ${state.role === 'admin' ? `<div class="pusat-actions"><a class="btn btn-ghost btn-sm" href="${esc(safeUrl)}" download>${esc(t('Unduh cadangan data'))}</a>
    <button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="settings">${esc(t('Buka Pengaturan'))}</button></div>` : ''}`;
}

// Gabung riwayat massal (tampilan saja, data server tidak diubah):
// kejadian berurutan yang sama jenis+judulnya dan berdekatan waktu
// (selisih antar kejadian <= 10 menit, mis. aksi massal ke ratusan
// modem atau modem offline serentak) ditampilkan satu baris ×N
// dengan contoh nama, bukan memenuhi panel. Run 1-2 kejadian tetap
// tampil sendiri-sendiri; tanpa waktu yang terbaca tidak digabung.
const BULK_GROUP_GAP_MS = 10 * 60 * 1000;
const BULK_GROUP_MIN = 3;

function eventTimeMs(row) {
  if (!isObj(row)) return null;
  const value = pick(row, ['at', 'created_at', 'time', 'timestamp', 'waktu', 'occurred_at']);
  if (typeof value === 'number' && value > 0) return value < 1e11 ? value * 1000 : value;
  if (typeof value === 'string' && value.trim()) {
    const ms = Date.parse(value);
    return Number.isNaN(ms) ? null : ms;
  }
  return null;
}

function groupBulkRows(rows, keyOf) {
  const groups = [];
  let run = [];
  let runKey = null;
  const flush = () => {
    if (!run.length) return;
    const min = runKey && runKey.startsWith('gabung|') ? 2 : BULK_GROUP_MIN;
    if (run.length >= min) groups.push({ row: run[0], rows: run });
    else run.forEach((row) => groups.push({ row, rows: [row] }));
    run = [];
    runKey = null;
  };
  for (const row of rows) {
    const key = isObj(row) ? keyOf(row) : null;
    const ms = eventTimeMs(row);
    const prevMs = run.length ? eventTimeMs(run[run.length - 1]) : null;
    const gap = key && key.startsWith('gabung|') ? 60 * 60 * 1000 : BULK_GROUP_GAP_MS;
    const joins = key !== null && key === runKey && ms !== null && prevMs !== null
      && Math.abs(ms - prevMs) <= gap;
    if (!joins) flush();
    run.push(row);
    runKey = key;
  }
  flush();
  return groups;
}

function historyGroupKey(row) {
  const title = pickText(row, ['title', 'judul', 'action', 'aksi', 'event', 'label'])
    || historyLabel(historyKind(row));
  return `${historyKind(row)}|${title.toLowerCase()}`;
}

function auditGroupKey(row) {
  const actor = pickText(row, ['actor', 'oleh', 'name', 'nama']);
  const action = pickText(row, ['action', 'aksi', 'title', 'judul', 'event', 'label']);
  if (!action) return null;
  // Restart ACS & login gagal berurutan digabung walau aktornya
  // beda/kosong: satu baris ×N + penjelasan, bukan memenuhi panel.
  if (/restart|reboot|login_failed|login gagal|gagal login/i.test(action)) {
    return `gabung|${action.toLowerCase()}`;
  }
  return `${actor.toLowerCase()}|${action.toLowerCase()}`;
}

// Penjelasan bahasa biasa untuk kejadian yang sering membingungkan.
function eventExplanation(row, title) {
  const hay = `${pickText(row, ['action', 'aksi', 'event', 'kind', 'type'])} ${title}`.toLowerCase();
  if (/login_failed|login gagal|gagal login/.test(hay)) {
    return t('Artinya: ada percobaan masuk panel yang ditolak (kata sandi salah/belum cocok). Ini soal login panel, bukan modem pelanggan; bila berulang dari aktor/IP yang tidak dikenal, ganti kata sandi admin.');
  }
  if (/acs.*(restart|reboot)|(restart|reboot).*acs|server.*(restart|mulai ulang)/.test(hay)) {
    return t('Artinya: program ACS mulai ulang. Modem yang belum melapor sesudahnya belum tentu offline; tunggu modem melapor lagi sebelum menyimpulkan gangguan.');
  }
  if (/reboot|restart|nyala ulang/.test(hay)) {
    return t('Artinya: modem/server nyala ulang; internet bisa putus sebentar lalu kembali sendiri.');
  }
  return '';
}

function eventRowHtml(row, { showKind = false, actions = true, group = null } = {}) {
  if (!isObj(row)) return `<li><div class="pusat-row-main"><strong>${esc(text(row))}</strong></div></li>`;
  const kind = historyKind(row);
  const rawTitle = pickText(row, ['title', 'judul', 'action', 'aksi', 'event', 'label']);
  const title = (rawTitle
    ? (/^[a-z][a-z0-9]*(_[a-z0-9]+)+$/i.test(rawTitle.trim())
      ? auditActionLabel(rawTitle.trim()) : plainServerText(rawTitle))
    : '') || (showKind ? historyLabel(kind) : t('Aktivitas'));
  const who = pickText(row, ['name', 'nama', 'device_name', 'pppoe_username', 'pppoe', 'username', 'user', 'actor', 'oleh']);
  const actor = pickText(row, ['actor', 'oleh']);
  const role = pickText(row, ['role_label', 'role', 'peran']);
  const targetRaw = pickText(row, ['target', 'sasaran', 'object']);
  const target = targetRaw ? plainServerText(targetRaw) : '';
  const odp = pickText(row, ['odp_name', 'odp']);
  const detailRaw = pickText(row, ['detail', 'description', 'keterangan', 'message', 'note']);
  const detail = detailRaw ? plainServerText(detailRaw) : '';
  const when = pick(row, ['at', 'created_at', 'time', 'timestamp', 'waktu', 'occurred_at']);
  // Audit wajib jelas siapa mengubah apa, tanpa mengulang aktor/peran
  // yang sudah terkandung di nama gabungan dari server.
  const grouped = Array.isArray(group) && group.length >= 2;
  const metaParts = [];
  const addMeta = (part) => {
    if (part && part !== title && !metaParts.some((m) => m.includes(part))) metaParts.push(part);
  };
  let shownDetail = detail;
  if (grouped) {
    // Detail hanya ditampilkan bila semua kejadian sama persis;
    // detail pertama tidak boleh mewakili kejadian lain yang beda.
    const details = [...new Set(group.map((r) => {
      const raw = pickText(r, ['detail', 'description', 'keterangan', 'message', 'note']);
      return raw ? plainServerText(raw) : '';
    }))];
    shownDetail = details.length === 1 ? details[0] : '';
    const names = [...new Set(group.map((r) => pickText(r, ['name', 'nama', 'device_name', 'pppoe_username', 'pppoe', 'username', 'target', 'sasaran'])).filter(Boolean))];
    if (names.length) {
      addMeta(names.slice(0, 3).join(', ')
        + (names.length > 3 ? t(', dan {n} lainnya', { n: names.length - 3 }) : ''));
    }
    if (actor) addMeta(role ? `${actor} (${role})` : actor);
    const times = group.map(eventTimeMs).filter((ms) => ms !== null);
    if (times.length) {
      const first = fmtWhen(Math.min(...times));
      const last = fmtWhen(Math.max(...times));
      metaParts.push(first === last ? last : `${first} – ${last}`);
    }
    metaParts.push(t('digabung dari {n} kejadian serupa berurutan', { n: group.length }));
  } else {
    addMeta(who);
    if (actor && !who.includes(actor)) addMeta(role ? `${actor} (${role})` : actor);
    else if (role && !who.includes(role)) addMeta(role);
    addMeta(target);
    addMeta(odp);
    if (when) metaParts.push(fmtWhen(when));
  }
  const meta = metaParts.join(' · ');
  return `<li data-history-kind="${esc(kind)}">
    <div class="pusat-row-main"><strong>${esc(title)}${grouped ? ` <span class="tag tag-info">×${group.length}</span>` : ''}</strong>
      ${shownDetail && shownDetail !== title ? `<small>${esc(shownDetail)}</small>` : ''}
      ${eventExplanation(row, title) ? `<small class="pusat-meta">${esc(eventExplanation(row, title))}</small>` : ''}
      ${meta ? `<small class="pusat-meta">${esc(meta)}</small>` : ''}
    </div>
    <div class="pusat-row-side">
      ${showKind ? `<span class="tag ${kind === 'offline' ? 'tag-off' : kind === 'online' ? 'tag-on' : kind === 'wifi' ? 'tag-info' : 'tag-warn'}">${esc(historyLabel(kind))}</span>` : ''}
      ${actions && !grouped ? deviceButton(row) : ''}
    </div>
  </li>`;
}

// Saringan riwayat dipertahankan saat auto-poll memuat ulang halaman,
// supaya pilihan pengguna tidak reset tiap 15 detik.
let historyFilter = 'semua';

function historyRowVisible(kind, filter) {
  return filter === 'semua' || kind === filter
    || (filter === 'offline' && kind === 'online');
}

function historyEmptyText(filter) {
  if (filter === 'reboot') return t('Belum ada catatan reboot. Reboot modem dari panel akan tercatat di sini.');
  if (filter === 'wifi') return t('Belum ada catatan ganti WiFi. Ganti nama/kata sandi WiFi dari panel akan tercatat di sini.');
  if (filter === 'offline') return t('Belum ada catatan offline/online.');
  return t('Tidak ada riwayat untuk saringan ini.');
}

function historyHtml(d) {
  if (!d.history.length) {
    return emptyConclusion(d, t('Riwayat modem belum ada. Kejadian offline, reboot, dan ganti WiFi akan tampil di sini.'));
  }
  const countKind = (key) => d.history.filter((row) => historyRowVisible(isObj(row) ? historyKind(row) : 'lainnya', key)).length;
  const filters = [
    ['semua', t('Semua')],
    ['offline', t('Offline / online')],
    ['reboot', t('Reboot')],
    ['wifi', t('Ganti WiFi')],
  ].map(([key, label]) => [key, `${label} (${countKind(key)})`]);
  const groups = groupBulkRows(d.history, historyGroupKey);
  const shownGroups = groups.slice(0, 30);
  const anyVisible = shownGroups.some(({ row }) => historyRowVisible(isObj(row) ? historyKind(row) : 'lainnya', historyFilter));
  return `<div class="pusat-filter" role="group" aria-label="${esc(t('Saring riwayat modem'))}">
      ${filters.map(([key, label]) => `<button type="button" class="btn btn-ghost btn-sm ${key === historyFilter ? 'is-active' : ''}" data-history-filter="${esc(key)}" aria-pressed="${key === historyFilter}">${esc(label)}</button>`).join('')}
    </div>
    <ol class="pusat-list" data-history-list>${shownGroups.map(({ row, rows }) => {
      const html = eventRowHtml(row, { showKind: true, group: rows });
      const kind = isObj(row) ? historyKind(row) : 'lainnya';
      return historyRowVisible(kind, historyFilter) ? html : html.replace('<li', '<li hidden');
    }).join('')}</ol>
    <p class="pusat-empty" data-history-empty ${anyVisible ? 'hidden' : ''}>${esc(historyEmptyText(historyFilter))}</p>
    ${groups.length > shownGroups.length
      ? `<p class="pusat-note">${esc(t('Menampilkan {shown} kelompok pertama dari {total} kelompok ({events} kejadian; kejadian massal serupa digabung ×N).', { shown: shownGroups.length, total: groups.length, events: d.history.length }))}</p>`
      : d.history.length > groups.length
        ? `<p class="pusat-note">${esc(t('{events} kejadian ditampilkan sebagai {total} baris (kejadian massal serupa digabung ×N).', { events: d.history.length, total: groups.length }))}</p>`
        : ''}`;
}

let auditSearch = '';

function auditHtml(d) {
  if (!d.audit.length) return emptyConclusion(d, t('Catatan audit belum ada. Perubahan penting di panel akan tercatat di sini.'));
  const q = auditSearch.trim();
  const auditHaystack = (row) => (isObj(row)
    ? [row.title, row.action, row.name, row.actor, row.role, row.role_label, row.target, row.detail]
      .filter(Boolean).join(' ').toLowerCase()
    : text(row).toLowerCase());
  // Aksi massal satu aktor yang sama berurutan digabung ×N; haystack
  // pencarian memuat semua target/detail kelompok, jadi mencari nama
  // modem di dalam kelompok tetap ketemu.
  const groups = groupBulkRows(d.audit, auditGroupKey);
  let visibleEvents = 0;
  const rows = groups.map(({ row, rows: groupRows }, idx) => {
    const haystack = groupRows.map(auditHaystack).join(' ');
    const html = eventRowHtml(row, { group: groupRows })
      .replace('<li', `<li data-audit-count="${groupRows.length}" data-audit-search-text="${escClean(haystack)}"`);
    const visible = q ? searchMatches(q, [haystack]) : idx < 15;
    if (visible) visibleEvents += groupRows.length;
    return visible ? html : html.replace('<li', '<li hidden');
  }).join('');
  const anyVisible = visibleEvents > 0;
  // Jujur soal yang benar-benar tampil: baris di layar (kejadian serupa
  // digabung ×N), bukan total catatan seolah semua tampil.
  const shownRows = q ? groups.filter(({ rows: gr }) => searchMatches(q, [gr.map(auditHaystack).join(' ')])).length
    : Math.min(15, groups.length);
  const footer = q
    ? t('Menampilkan {shown} baris hasil cocok dari {rows} baris ({total} catatan audit; kejadian serupa digabung).', { shown: shownRows, rows: groups.length, total: d.audit.length })
    : (shownRows < groups.length
      ? t('Menampilkan {shown} baris pertama dari {rows} baris ({total} catatan audit; kejadian serupa digabung).', { shown: shownRows, rows: groups.length, total: d.audit.length })
      : t('Menampilkan semua {rows} baris ({total} catatan audit).', { rows: groups.length, total: d.audit.length }));
  return `<div class="pusat-filter">
      <input type="search" class="input-search" data-audit-search value="${esc(auditSearch)}"
        placeholder="${esc(t('Cari audit…'))}" title="${esc(t('Cari audit: nama, aksi, modem…'))}" aria-label="${esc(t('Cari audit'))}">
    </div>
    <ol class="pusat-list" data-audit-list>${rows}</ol>
    <p class="pusat-empty" data-audit-empty ${anyVisible ? 'hidden' : ''}>${esc(t('Tidak ada catatan audit yang cocok dengan pencarian.'))}</p>
    <p class="pusat-note" data-audit-note data-audit-total="${d.audit.length}" data-audit-rows="${groups.length}">${esc(footer)}</p>`;
}

function fmtMbpsPusat(bps) {
  if (bps == null || !Number.isFinite(Number(bps)) || Number(bps) < 0) return t('belum diketahui');
  const mbps = Number(bps) / 1e6;
  if (mbps >= 1000) return `${fmtNum(mbps / 1000, 2)} Gbps`;
  return mbps >= 10 ? `${fmtNum(mbps, 1)} Mbps` : mbps >= 1 ? `${fmtNum(mbps, 2)} Mbps` : `${fmtNum(Number(bps) / 1e3, 0)} Kbps`;
}
// Rekonsiliasi populasi: ONU (OLT), modem (ACS), dan sesi PPPoE
// (MikroTik) menghitung hal yang berbeda, jadi angkanya wajar beda.
// Semua angka dari summary/totals backend apa adanya; yang belum
// diketahui (null) ditulis belum diketahui, bukan 0 dan bukan
// jumlah sebagian dari router yang masih segar.
function reconciliationHtml(d) {
  const { online: acsOnline, offline: acsOffline, total: acsTotal, notYetReported: acsBelum } = summaryCounts(d);
  const onuTotal = countOf(d.summary, ['onu_total']);
  const onuOnline = countOf(d.summary, ['onu_online']);
  const onuOffline = countOf(d.summary, ['onu_offline'])
    ?? (onuTotal !== null && onuOnline !== null ? Math.max(0, onuTotal - onuOnline) : null);
  const unmatched = countOf(d.summary, ['onu_unmatched']);
  const ambiguous = countOf(d.summary, ['onu_ambiguous']);
  const totals = isObj(d.mikrotik?.totals) ? d.mikrotik.totals : {};
  const pppActive = num(totals.ppp_active);
  const pppTotal = num(totals.ppp_total);
  const pppOffline = num(totals.ppp_offline)
    ?? (pppTotal !== null && pppActive !== null ? Math.max(0, pppTotal - pppActive) : null);
  const hasOnu = onuTotal !== null && onuTotal > 0;
  if (!hasOnu && acsTotal === null && pppActive === null && pppTotal === null) {
    return emptyConclusion(d, t('Data OLT, ACS, dan PPPoE belum ada, jadi belum bisa dibandingkan.'));
  }
  const matched = hasOnu && unmatched !== null
    ? Math.max(0, onuTotal - unmatched) : null;
  const rows = [
    [t('ONU di OLT'), hasOnu
      ? t('{online} online, {offline} offline, dari {total} ONU',
        { online: fmtNum(onuOnline ?? 0), offline: fmtNum(onuOffline ?? 0), total: fmtNum(onuTotal) })
      : t('belum ada data ONU dari OLT')],
    [t('Modem di ACS'), acsTotal !== null
      ? (acsBelum !== null
        ? t('{online} online + {belum} belum melapor sejak ACS restart + {offline} offline = {total} total modem',
          { online: fmtNum(acsOnline ?? 0), belum: fmtNum(acsBelum), offline: fmtNum(acsOffline ?? 0), total: fmtNum(acsTotal) })
        : t('{online} online, {offline} offline, dari {total} modem',
          { online: fmtNum(acsOnline ?? 0), offline: fmtNum(acsOffline ?? 0), total: fmtNum(acsTotal) }))
      : t('belum diketahui')],
    [t('PPPoE di MikroTik'), pppActive !== null
      ? (pppTotal !== null
        ? t('{active} sesi aktif, {offline} tidak aktif, dari {total} akun PPPoE',
          { active: fmtNum(pppActive), offline: fmtNum(pppOffline ?? 0), total: fmtNum(pppTotal) })
        : t('{active} sesi PPPoE aktif; total akun belum diketahui', { active: fmtNum(pppActive) }))
      : t('belum diketahui (data MikroTik belum segar/tidak lengkap)')],
    [t('Kecocokan ONU ke modem'), matched !== null
      ? t('{matched} dari {total} ONU sudah cocok ke modem ACS; {unmatched} belum cocok',
        { matched: fmtNum(matched), total: fmtNum(onuTotal), unmatched: fmtNum(unmatched) })
        + (ambiguous ? t(' (termasuk {n} pasangan ambigu — perlu mapping manual, tidak ditebak)', { n: fmtNum(ambiguous) }) : '')
      : t('belum diketahui')],
  ];
  const diffs = [];
  if (hasOnu && acsTotal !== null && onuTotal !== acsTotal) {
    diffs.push(t('Selisih ONU dan modem ACS {n}: wajar bila ada ONU yang belum cocok/belum melapor ke ACS, atau modem ACS yang tidak terhubung ke OLT ini.',
      { n: fmtNum(Math.abs(onuTotal - acsTotal)) }));
  }
  if (pppActive !== null && acsOnline !== null && pppActive !== acsOnline) {
    diffs.push(t('Selisih sesi PPPoE aktif dan modem ACS online {n}: modem bisa online di ACS tanpa sesi PPPoE, atau sesi PPPoE jalan tetapi modem belum melapor ke ACS.',
      { n: fmtNum(Math.abs(pppActive - acsOnline)) }));
  }
  return `<dl class="pusat-facts">${rows.map(([k, v]) => `<div><dt>${esc(k)}</dt><dd>${esc(v)}</dd></div>`).join('')}</dl>
    <p class="pusat-note">${esc(t('Angka ini memang bisa beda karena menghitung hal berbeda: ONU adalah perangkat di jalur OLT, modem ACS adalah modem yang melapor ke ACS, dan PPPoE aktif adalah sesi login internet di MikroTik. Selisihnya bukan otomatis error; yang perlu ditindaklanjuti adalah ONU yang belum cocok dan modem yang offline.'))}</p>
    ${diffs.map((line) => `<p class="pusat-note">${esc(line)}</p>`).join('')}`;
}

function mikrotikHtml(d, { tv = false } = {}) {
  const routers = d.mikrotik?.routers || [];
  const totals = isObj(d.mikrotik?.totals) ? d.mikrotik.totals : {};
  if (!routers.length) {
    if (d.mikrotik?.known === false || d.mikrotik?.available === false) {
      return emptyNote(t('Belum diketahui — data MikroTik belum tersedia dari server, jadi belum bisa disimpulkan tidak ada MikroTik.'));
    }
    return emptyConclusion(d, t('Belum ada MikroTik. Tambahkan di menu MikroTik untuk melihat trafik live, PPPoE, dan voucher di sini.'));
  }
  const { mtIsolir, mtIsolirActive, mtIsolirOffline, mtIsolirPartial } = summaryCounts(d);
  const pair = (active, total) => active == null
    ? esc(t('belum diketahui'))
    : `${esc(fmtNum(active))}${total == null ? '' : ` / ${esc(fmtNum(total))}`}`;
  const isolirLine = mtIsolir !== null
    ? ` · ${esc(t('isolir terdeteksi {n} (belum terverifikasi Billing)', { n: fmtNum(mtIsolir) }))}`
      + (mtIsolirActive !== null
        ? esc(t(': {a} aktif, {o} offline', { a: fmtNum(mtIsolirActive), o: fmtNum(mtIsolirOffline) })) : '')
    : mtIsolirPartial
      ? ` · ${esc(t('isolir terdeteksi sebagian (belum terverifikasi Billing); total gabungan belum diketahui'))}`
      : ` · ${esc(t('isolir terdeteksi belum diketahui'))}`;
  return `<p class="pusat-note">${esc(totals.traffic_stale ? t('Total data terakhir (basi, umur tertua {n} detik; poll gagal sesaat, belum dinyatakan offline)', { n: totals.max_data_age_secs ?? 0 }) : t('Total sekarang'))}: <strong style="color:#f59e0b">↓ ${esc(fmtMbpsPusat(totals.rx_bps))}</strong>
    · <strong style="color:#38bdf8">↑ ${esc(fmtMbpsPusat(totals.tx_bps))}</strong>
    · PPPoE ${pair(totals.ppp_active, totals.ppp_total)}
    · ${esc(t('voucher'))} ${pair(totals.hotspot_active, totals.hotspot_total)}${isolirLine}</p>
  <ol class="pusat-list">${routers.map((r) => {
    const stale = r.enabled && r.data_stale;
    const staleUnknown = r.enabled && !r.data_stale
      && (r.ppp_usable === false || r.hotspot_usable === false);
    const isolirParts = [
      r.ppp_isolir == null ? null : t('isolir PPPoE terdeteksi {n}', { n: fmtNum(r.ppp_isolir) }),
      r.hotspot_isolir == null ? null : t('isolir voucher terdeteksi {n}', { n: fmtNum(r.hotspot_isolir) }),
    ].filter(Boolean).join(' · ');
    return `<li>
    <div class="pusat-row-main"><strong>${esc(text(r.name) || 'MikroTik')}</strong>
      <small>↓ ${esc(fmtMbpsPusat(r.rx_bps))} · ↑ ${esc(fmtMbpsPusat(r.tx_bps))}
      · CPU ${r.cpu_load == null ? esc(t('belum diketahui')) : `${esc(fmtNum(r.cpu_load))}%`}
      · RAM ${r.ram_pct == null ? esc(t('belum diketahui')) : `${esc(fmtNum(r.ram_pct))}%`}
      · PPPoE ${r.ppp_active == null ? esc(t('belum diketahui')) : esc(fmtNum(r.ppp_active))}
      · ${esc(t('voucher'))} ${r.hotspot_active == null ? esc(t('belum diketahui')) : esc(fmtNum(r.hotspot_active))}
      ${r.ping_ms != null && Number.isFinite(Number(r.ping_ms)) ? `· ping ${esc(fmtNum(r.ping_ms, 1))} ms` : ''}
      ${isolirParts ? `· ${esc(isolirParts)} (${esc(t('belum terverifikasi Billing'))})` : ''}
      ${stale ? `· ${esc(t('data terakhir basi, berumur {n} detik (poll gagal sesaat, belum dinyatakan offline)', { n: r.data_age_secs ?? 0 }))}` : ''}
      ${staleUnknown ? `· ${esc(t('data MikroTik belum segar, total gabungan bisa belum diketahui'))}` : ''}</small></div>
    <span class="tag ${!r.enabled || r.data_stale ? 'tag-warn' : r.online ? 'tag-on' : 'tag-off'}">${!r.enabled ? esc(t('Nonaktif')) : r.data_stale ? esc(t('Online · data basi')) : r.online ? 'Online' : 'Offline'}</span>
  </li>`;
  }).join('')}</ol>
  ${tv ? '' : `<button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="mikrotik">${esc(t('Buka MikroTik'))}</button>`}`;
}

// Suara Mode TV saat MikroTik offline: bunyi + ucap nama router.
// Browser hanya mengizinkan suara sesudah pengguna menekan tombol,
// jadi ada tombol Aktifkan suara di Mode TV.
//
// Anti-spam (sekali per kejadian + cooldown):
// - Router yang sudah diumumkan TIDAK diumumkan lagi selama masih
//   offline, walau halaman TV muat ulang tiap 30 detik atau daftar
//   offline berubah-ubah (A -> A+B -> A). Ia baru boleh diumumkan lagi
//   sesudah terbukti pulih (online) lalu offline lagi = kejadian baru.
// - Jeda global antar pengumuman suara: kejadian baru yang muncul di
//   dalam cooldown digabung dan diumumkan sekali sesudah cooldown lewat
//   (bila masih offline), bukan dibuang dan bukan diucapkan beruntun.
// - Ucapan lama dibatalkan sebelum ucapan baru (tidak antre menumpuk),
//   AudioContext dipakai ulang (tidak membuat konteks baru tiap bunyi),
//   dan keadaan diumumkan disimpan di sessionStorage supaya reload tab
//   TV yang sama tidak mengulang pengumuman kejadian yang sama.
// - Menyalakan ulang tombol suara tidak mengulang pengumuman lama;
//   mematikan tombol langsung menghentikan ucapan yang sedang jalan.
const TV_SOUND_COOLDOWN_MS = 2 * 60 * 1000;
const TV_SOUND_STATE_KEY = 'rust_acs_tv_sound_state';
let tvSoundOn = false;
try { tvSoundOn = localStorage.getItem('rust_acs_tv_sound') === 'true'; } catch (_) {}
let tvAnnouncedOffline = new Set();
let tvLastVoiceAt = 0;
try {
  const saved = JSON.parse(sessionStorage.getItem(TV_SOUND_STATE_KEY) || 'null');
  if (saved && Array.isArray(saved.announced)) {
    tvAnnouncedOffline = new Set(saved.announced.filter((v) => typeof v === 'string'));
    tvLastVoiceAt = Number(saved.lastVoiceAt) || 0;
  }
} catch (_) {}
let tvAudioCtx = null;

function tvSaveSoundState() {
  try {
    sessionStorage.setItem(TV_SOUND_STATE_KEY, JSON.stringify({
      announced: [...tvAnnouncedOffline],
      lastVoiceAt: tvLastVoiceAt,
    }));
  } catch (_) {}
}

function tvRouterKey(r) {
  return String(r.id ?? r.name ?? 'MikroTik');
}

function tvBeep() {
  try {
    const Ctx = window.AudioContext || window.webkitAudioContext;
    if (!Ctx) return false;
    if (!tvAudioCtx) tvAudioCtx = new Ctx();
    if (tvAudioCtx.state === 'suspended') tvAudioCtx.resume();
    [0, 0.35, 0.7].forEach((delay) => {
      const osc = tvAudioCtx.createOscillator();
      const gain = tvAudioCtx.createGain();
      osc.frequency.value = 880;
      gain.gain.value = 0.12;
      osc.connect(gain).connect(tvAudioCtx.destination);
      osc.start(tvAudioCtx.currentTime + delay);
      osc.stop(tvAudioCtx.currentTime + delay + 0.22);
    });
    return true;
  } catch (_) { return false; }
}

// Satu jalur ucapan untuk peringatan asli dan Tes Suara: suara id-ID
// bila ada, antrean lama dibatalkan supaya ucapan tidak menumpuk/spam.
function tvSpeak(message) {
  try {
    if (!window.speechSynthesis) return false;
    const utter = new SpeechSynthesisUtterance(message);
    utter.lang = 'id-ID';
    const voice = (window.speechSynthesis.getVoices() || [])
      .find((v) => /^id([-_]|$)/i.test(v.lang || ''));
    if (voice) utter.voice = voice;
    window.speechSynthesis.cancel();
    window.speechSynthesis.speak(utter);
    return true;
  } catch (_) { return false; }
}

// Riwayat peringatan anti-dobel (localStorage, per browser/perangkat
// ini saja; bukan data server). Hanya peringatan MikroTik offline yang
// benar-benar lolos anti-spam dan dibunyikan yang dicatat: yang masih
// cooldown, sudah pernah diumumkan, suara mati, tab tersembunyi, dan
// Tes Suara TIDAK dicatat, jadi panel ini tidak ikut spam tiap muat
// ulang 30 detik. Kunci gabung = router + jenis; pengulangan kunci
// yang sama dalam <10 menit menaikkan hitungan (×N) pada baris yang
// sama, bukan baris baru. Di luar jendela itu kejadian baru = baris baru.
const TV_ALERT_HISTORY_KEY = 'rust_acs_tv_alert_history_v1';
const TV_ALERT_MERGE_MS = 10 * 60 * 1000;
const TV_ALERT_HISTORY_MAX = 30;
const TV_ALERT_HISTORY_MAX_AGE_MS = 30 * 24 * 60 * 60 * 1000;
const TV_ALERT_KIND_OFFLINE = 'mikrotik-offline';

function readTvAlertHistory(now = Date.now()) {
  let parsed = null;
  try { parsed = JSON.parse(localStorage.getItem(TV_ALERT_HISTORY_KEY) || 'null'); } catch (_) {}
  if (!Array.isArray(parsed)) return [];
  return parsed
    .filter(isObj)
    .map((row) => {
      const firstAt = num(row.firstAt);
      const lastAt = num(row.lastAt);
      const count = num(row.count);
      if (!text(row.key).trim() || firstAt === null || lastAt === null
        || firstAt <= 0 || lastAt <= 0) return null;
      return {
        key: text(row.key).trim().slice(0, 160),
        router: (text(row.router).trim() || 'MikroTik').slice(0, 80),
        kind: (text(row.kind).trim() || TV_ALERT_KIND_OFFLINE).slice(0, 40),
        firstAt: Math.min(firstAt, lastAt),
        lastAt: Math.max(firstAt, lastAt),
        count: Math.min(9999, Math.max(1, Math.floor(count || 1))),
      };
    })
    .filter((row) => row && now - row.lastAt <= TV_ALERT_HISTORY_MAX_AGE_MS)
    .sort((a, b) => b.lastAt - a.lastAt)
    .slice(0, TV_ALERT_HISTORY_MAX);
}

function recordTvAlertHistory(routers, now = Date.now()) {
  if (!routers.length) return;
  const entries = readTvAlertHistory(now);
  for (const r of routers) {
    const key = `${tvRouterKey(r)}|${TV_ALERT_KIND_OFFLINE}`;
    const existing = entries.find((row) => row.key === key
      && now - row.lastAt >= 0 && now - row.lastAt < TV_ALERT_MERGE_MS);
    if (existing) {
      existing.count = Math.min(9999, existing.count + 1);
      existing.lastAt = now;
      existing.router = (text(r.name).trim() || existing.router).slice(0, 80);
    } else {
      entries.unshift({
        key,
        router: (text(r.name).trim() || 'MikroTik').slice(0, 80),
        kind: TV_ALERT_KIND_OFFLINE,
        firstAt: now,
        lastAt: now,
        count: 1,
      });
    }
  }
  entries.sort((a, b) => b.lastAt - a.lastAt);
  try {
    localStorage.setItem(TV_ALERT_HISTORY_KEY,
      JSON.stringify(entries.slice(0, TV_ALERT_HISTORY_MAX)));
  } catch (_) { /* penyimpanan penuh/diblokir: peringatan tetap dibunyikan */ }
}

function alertHistoryHtml(limit = 8) {
  const entries = readTvAlertHistory().slice(0, limit);
  if (!entries.length) {
    return emptyNote(t('Belum ada peringatan MikroTik offline yang dibunyikan di Mode TV pada browser/perangkat ini.'));
  }
  const now = Date.now();
  return `<ol class="pusat-list">${entries.map((row) => {
    const age = relativeAgeText(Math.max(0, (now - row.lastAt) / 1000));
    const range = row.count > 1 && row.firstAt !== row.lastAt
      ? ` \u00b7 ${t('pertama {when}', { when: fmtWhen(row.firstAt) })}` : '';
    return `<li>
      <div class="pusat-row-main"><strong>${esc(row.router)}</strong>
        <small>${esc(t('MikroTik offline'))} \u00b7 ${esc(fmtWhen(row.lastAt))}${age ? ` (${esc(age)})` : ''}${esc(range)}</small></div>
      ${row.count > 1 ? `<span class="tag tag-warn" title="${esc(t('Pengulangan router dan jenis yang sama dalam 10 menit digabung jadi hitungan ini.'))}">\u00d7${esc(fmtNum(row.count))}</span>` : '<span class="tag tag-off">Offline</span>'}
    </li>`;
  }).join('')}</ol>`;
}

// Tes Suara: mengaktifkan suara peringatan (tersimpan seperti tombol
// Aktifkan suara) lalu bunyi + ucap tes sekali. Tes tidak dicatat ke
// riwayat, tidak menandai router sebagai sudah diumumkan, dan tidak
// mengonsumsi cooldown, jadi peringatan asli berikutnya tidak tertunda
// atau terlewat gara-gara tes. Kejadian offline yang sudah ada akan
// diumumkan pada muat ulang TV berikutnya (maks. 30 detik) bila belum
// pernah diumumkan, tanpa bunyi dobel menimpa ucapan tes.
function tvTestSound(view) {
  tvSoundOn = true;
  try { localStorage.setItem('rust_acs_tv_sound', 'true'); } catch (_) {}
  const toggle = view.querySelector('[data-tv-sound]');
  if (toggle) {
    toggle.textContent = t('Suara peringatan aktif');
    toggle.setAttribute('aria-pressed', 'true');
  }
  const beeped = tvBeep();
  const spoken = tvSpeak('Tes suara. Suara peringatan Gobes Net aktif.');
  const status = view.querySelector('[data-tv-sound-status]');
  if (status) {
    status.textContent = beeped && spoken
      ? t('Bunyi dan ucapan tes dimainkan. Suara peringatan aktif.')
      : beeped
        ? t('Bunyi tes dimainkan; ucapan tidak tersedia di browser ini. Suara peringatan aktif.')
        : spoken
          ? t('Ucapan tes dimainkan; bunyi tidak tersedia di browser ini. Suara peringatan aktif.')
          : t('Bunyi dan ucapan tidak tersedia di browser ini; suara peringatan tetap diaktifkan.');
  }
}

function tvAlertMikrotikOffline(d) {
  const routers = d.mikrotik?.routers || [];
  const offline = routers.filter((r) => r.enabled && !r.online && r.last_status === 'offline');
  const offlineKeys = new Set(offline.map(tvRouterKey));
  // Router yang sudah pulih keluar dari daftar diumumkan: offline
  // berikutnya adalah kejadian baru yang boleh diumumkan lagi.
  let recovered = false;
  // Data kosong (server belum menjawab) bukan bukti router pulih:
  // jangan hapus tanda diumumkan, nanti pengumuman terulang percuma.
  for (const key of routers.length ? [...tvAnnouncedOffline] : []) {
    if (!offlineKeys.has(key)) { tvAnnouncedOffline.delete(key); recovered = true; }
  }
  if (recovered) tvSaveSoundState();
  if (!tvSoundOn || document.hidden) return;
  const fresh = offline.filter((r) => !tvAnnouncedOffline.has(tvRouterKey(r)));
  if (!fresh.length) return;
  const now = Date.now();
  // Masih cooldown: jangan tandai sudah diumumkan. Paint TV berikutnya
  // (30 detik) akan mengumumkan semua kejadian baru sekaligus, sekali.
  if (now - tvLastVoiceAt < TV_SOUND_COOLDOWN_MS) return;
  fresh.forEach((r) => tvAnnouncedOffline.add(tvRouterKey(r)));
  tvLastVoiceAt = now;
  tvSaveSoundState();
  // Titik ini satu-satunya yang dicatat ke riwayat: kejadian baru,
  // suara aktif, tab terlihat, dan cooldown sudah lewat.
  recordTvAlertHistory(fresh, now);
  tvBeep();
  const names = fresh.map((r) => r.name || 'MikroTik');
  const spoken = names.length > 3
    ? `${names.slice(0, 3).join(', ')}, dan ${names.length - 3} MikroTik lainnya`
    : names.join(', ');
  tvSpeak(`Peringatan. MikroTik ${spoken} offline.`);
}

// ---------- Halaman Pusat Kendali ----------

let lastSignal = { 7: [], 30: [] };
let pusatGeneration = 0;
let pusatFreshTimer = null;
let pusatRetryTimer = null;
let pusatPaintedSnapshotMs = null;
let pusatPaintedGeneratedAt = null;

// Cache insights bersama Pusat + TV (per pengguna+peran, tanpa rahasia,
// lihat storeLastGood): server lambat/timeout menampilkan data
// terakhir berlabel basi + jam dan mencoba lagi otomatis, bukan
// "Data tidak tersedia" kosong sampai muat ulang manual (audit 0.3.21).
function insightsScope() {
  return `${state.user || ''}|${state.role || ''}`;
}

const TV_LEGACY_CACHE_KEY = 'rust_acs_tv_last_insights';
function readInsightsCache() {
  const shared = readLastGood('insights', insightsScope());
  if (shared) return shared;
  // Migrasi cache sesi TV lama (0.3.21) ke cache bersama.
  try {
    const raw = sessionStorage.getItem(TV_LEGACY_CACHE_KEY);
    const data = raw ? JSON.parse(raw) : null;
    if (data && data.ok !== false) {
      storeLastGood('insights', insightsScope(), data);
      const at = Date.parse(data.generated_at || '') || Date.now();
      return { at, data };
    }
  } catch (_) { /* cache lama rusak: abaikan */ }
  return null;
}

// SATU jam data per snapshot: banner dan chip Segar/Basi wajib
// memakai waktu data server yang sama. Dulu banner memakai jam
// simpan browser (cached.at) dan chip memakai waktu data server,
// jadi banner 13.01.23 bisa tampil bersama chip 13.00.21, bahkan
// banner "basi" bersama chip "Segar" (audit live 0.3.22). Jam
// simpan browser hanya cadangan bila server tidak mengirim waktu
// data yang terbaca.
function snapshotMsOf(generatedAt, fallbackAt) {
  return generatedAtMs(generatedAt) ?? (Number.isFinite(fallbackAt) ? fallbackAt : null);
}
function staleBannerText(snapshotMs, retrying) {
  const next = retrying
    ? (state.page === 'tv'
      ? t('Server belum menjawab; Mode TV mencoba lagi otomatis tiap 30 detik (tidak ikut Mode Manual).')
      : state.autoPollOn === false
        ? t('Server belum menjawab. Mode manual: halaman ini tidak mencoba lagi otomatis; tekan Muat ulang untuk mencoba lagi.')
        : t('Server belum menjawab; mencoba lagi otomatis.'))
    : t('Memuat data segar…');
  if (snapshotMs === null || snapshotMs === undefined) {
    return t('Menampilkan data terakhir; waktu datanya belum diketahui. {next}', { next });
  }
  const info = dataFreshness(snapshotMs);
  const time = formatDateTime(new Date(snapshotMs).toISOString());
  if (info.status === 'fresh') {
    return t('Menampilkan data terakhir {time} (masih segar). {next}', { time, next });
  }
  if (info.status === 'unknown') {
    return t('Menampilkan data terakhir {time}; kesegarannya belum diketahui. {next}', { time, next });
  }
  return t('Menampilkan data terakhir {time} (basi). {next}', { time, next });
}

function schedulePusatRetry(view, generation, attempt) {
  if (state.autoPollOn === false) return; // Manual = tidak otomatis
  if (pusatRetryTimer) clearTimeout(pusatRetryTimer);
  pusatRetryTimer = setTimeout(() => {
    pusatRetryTimer = null;
    if (generation !== pusatGeneration || state.page !== 'pusat' || !view.isConnected) return;
    renderPusat(view, { attempt: attempt + 1 }).catch(() => {});
  }, retryDelayMs(attempt));
}

export async function renderPusat(view, { attempt = 0, force = false } = {}) {
  const generation = ++pusatGeneration;
  if (pusatFreshTimer) { clearInterval(pusatFreshTimer); pusatFreshTimer = null; }
  if (pusatRetryTimer) { clearTimeout(pusatRetryTimer); pusatRetryTimer = null; }
  const cached = readInsightsCache();
  // Sudah ada tampilan Pusat (muat ulang otomatis): pertahankan isi
  // yang sedang dibaca, jangan lukis ulang cache lalu data segar.
  const alreadyPainted = Boolean(view.querySelector('.pusat-page[data-pusat-ready]'));
  if (cached && !alreadyPainted) {
    noteInsightsSnapshot(cached.data);
    paintPusat(view, cached.data, { staleAt: cached.at, generation });
  }
  const raw = await api(force ? '/api/insights?force=1' : '/api/insights',
    { timeoutMs: force ? 20000 : 12000, ...(force ? { cache: 'no-store' } : {}) }).catch(() => null);
  // Pengguna bisa pindah menu selagi data dimuat; hasil lama tidak boleh
  // menimpa halaman yang sedang dibuka.
  if (generation !== pusatGeneration || state.page !== 'pusat') return;
  if (!raw || raw.ok === false) {
    if (cached) {
      if (alreadyPainted) {
        const banner = view.querySelector('[data-pusat-banner]');
        if (banner) {
          banner.hidden = false;
          // Jam yang sama dengan chip di layar (snapshot tampil),
          // bukan jam simpan cache yang bisa lebih baru/beda.
          banner.innerHTML = `${esc(staleBannerText(pusatPaintedSnapshotMs, true))} <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${esc(t('Coba muat ulang lagi'))}</button>`;
        }
        // Timer kesegaran sempat dimatikan di awal renderPusat;
        // hidupkan lagi supaya chip tetap berjalan Segar->Basi
        // selama coba-lagi, bukan membeku di label lama.
        armPusatFreshTimer(view, generation, pusatPaintedGeneratedAt, { autoReload: false });
      } else {
        paintPusat(view, cached.data, { staleAt: cached.at, retrying: true, generation });
      }
    } else if (!alreadyPainted) {
      paintPusat(view, {}, { unavailable: true, generation });
    }
    schedulePusatRetry(view, generation, attempt);
    return;
  }
  storeLastGood('insights', insightsScope(), raw);
  noteInsightsSnapshot(raw);
  const forceFailed = force
    && dataFreshness(normalize(raw, true).generatedAt).status !== 'fresh';
  paintPusat(view, raw, { generation, forceFailed });
}

function paintPusat(view, raw, meta = {}) {
  const generation = meta.generation ?? pusatGeneration;
  const unavailable = Boolean(meta.unavailable);
  const d = normalize(unavailable ? {} : raw, !unavailable);
  pusatPaintedGeneratedAt = d.generatedAt ?? null;
  pusatPaintedSnapshotMs = snapshotMsOf(d.generatedAt, meta.staleAt);
  lastSignal = d.signal;
  const range = state.pusatRange === 30 ? 30 : 7;

  view.innerHTML = `<div class="page pusat-page"${unavailable ? '' : ' data-pusat-ready="true"'}>
    <header class="page-header">
      <div class="page-header-copy">
        <h1>${esc(t('Pusat Kendali'))}</h1>
        <p>${esc(t('Semua yang perlu dicek dalam satu halaman: ODP, sinyal, PON, isolir, keamanan, dan riwayat modem.'))}</p>
      </div>
      <div class="page-header-actions">
        <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${esc(t('Muat ulang'))}</button>
        <button type="button" class="btn btn-sm" data-action="go" data-page="tv">${esc(t('Mode TV NOC'))}</button>
      </div>
    </header>
    <p class="page-help">${esc(t('Cara pakai: mulai dari Prioritas hari ini, lalu cek peta ODP dan grafik sinyal. Tiket pelanggan tetap di Billing, bukan di sini.'))}</p>
    ${unavailable
      ? `<p class="pusat-banner" role="alert" data-pusat-banner>${esc(state.autoPollOn === false
        ? t('Data Pusat Kendali belum tersedia dari server, jadi angka belum diketahui (bukan kosong). Mode manual: halaman ini tidak mencoba lagi otomatis; tekan Coba muat ulang. Menu lain tetap bisa dipakai.')
        : t('Data Pusat Kendali belum tersedia dari server, jadi angka belum diketahui (bukan kosong). Halaman ini mencoba lagi otomatis; menu lain tetap bisa dipakai.'))} <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${esc(t('Coba muat ulang'))}</button></p>`
      : `<p class="pusat-banner" role="status" data-pusat-banner${meta.staleAt || meta.forceFailed ? '' : ' hidden'}>${meta.forceFailed
        ? `${esc(t('Muat ulang belum menghasilkan data segar dari server; angka di bawah masih snapshot terakhir.'))} <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${esc(t('Coba muat ulang lagi'))}</button>`
        : meta.staleAt ? `${esc(staleBannerText(pusatPaintedSnapshotMs, meta.retrying))}${meta.retrying ? ` <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${esc(t('Coba muat ulang lagi'))}</button>` : ''}` : ''}</p>`}
    <p class="pusat-updated">${freshnessHtml(d.generatedAt)} <span class="pusat-reload-mode">${esc(state.autoPollOn === false
      ? t('Mode manual: halaman ini tidak muat ulang otomatis, label di atas menunjukkan umur datanya. Mode TV tetap muat ulang otomatis tiap 30 detik.')
      : t('Muat ulang otomatis aktif di halaman ini.'))}</span></p>
    ${summaryCards(d)}
    <div class="pusat-grid">
      ${panel(t('Prioritas hari ini'), t('Yang paling perlu ditangani dulu.'), prioritiesHtml(d, 10, { expandable: true }), 'pusat-span-2')}
      ${panel(t('MikroTik'), t('Trafik, PPPoE, dan voucher tiap router dari cache snapshot jam di atas; halaman MikroTik manual saja, tidak membebani MikroTik.'), mikrotikHtml(d), 'pusat-span-2')}
      ${panel(t('Riwayat peringatan'), t('Peringatan MikroTik offline yang benar-benar dibunyikan di Mode TV pada browser/perangkat ini. Pengulangan router dan jenis yang sama dalam 10 menit digabung jadi hitungan, bukan baris baru.'), `<div data-alert-history>${alertHistoryHtml(8)}</div>`, 'pusat-span-2')}
      ${panel(t('Rekonsiliasi OLT, ACS & PPPoE'), t('Kenapa jumlah ONU, modem, dan sesi PPPoE bisa beda.'), reconciliationHtml(d), 'pusat-span-2')}
      ${panel(t('Peta ODP'), t('ODP adalah kotak pembagi kabel ke pelanggan.'), odpMapHtml(d), 'pusat-span-2')}
      ${panel(t('Grafik sinyal'), t('Rata-rata sinyal modem dan jumlah sinyal lemah per hari.'),
        `<div class="pusat-filter" role="group" aria-label="${esc(t('Rentang grafik sinyal'))}">
           ${[7, 30].map((days) => `<button type="button" class="btn btn-ghost btn-sm ${range === days ? 'is-active' : ''}" data-signal-range="${days}" aria-pressed="${range === days}">${days} ${esc(t('hari'))}</button>`).join('')}
         </div><div data-signal-chart>${signalChartHtml(d.signal[range], range, d)}</div>`, 'pusat-span-2')}
      ${panel(t('Kapasitas PON'), t('PON adalah jalur/port di OLT; angkanya jumlah ONU. Bar penuh berarti jalur habis.'), ponHtml(d))}
      ${panel(t('Saran cocokkan ONU'), t('ONU dari OLT yang belum cocok dengan modem di ACS.'), mappingHtml(d))}
      ${panel(t('Firmware lama'), t('Modem yang versinya lebih lama dari versi terbaru model yang sama; daftar ini per modem, bukan kelompok model.'), firmwareHtml(d))}
      ${panel(t('Keamanan'), t('Hasil cek keamanan panel dan modem.'), securityHtml(d))}
      ${panel(t('Pelanggan terisolir'), t('Beserta sumber isolirnya, supaya jelas siapa yang mengisolir.'), isolatedHtml(d))}
      ${panel(t('Cadangan & restore'), t('Cadangan data ACS dan restore terakhir.'), backupHtml(d))}
      ${panel(t('Riwayat modem'), t('Offline, reboot, dan ganti WiFi terakhir.'), historyHtml(d), 'pusat-span-2')}
      ${panel(t('Audit terakhir'), t('Siapa mengubah apa di panel.'), auditHtml(d), 'pusat-span-2')}
    </div>
  </div>`;

  view.querySelectorAll('[data-signal-range]').forEach((button) => {
    button.addEventListener('click', () => {
      const days = Number(button.dataset.signalRange) === 30 ? 30 : 7;
      state.pusatRange = days;
      // Rentang ikut URL supaya refresh/link tetap membuka grafik yang sama.
      try {
        window.history.replaceState({}, '', days === 30 ? '/pusat?range=30' : '/pusat');
      } catch (_) {}
      view.querySelectorAll('[data-signal-range]').forEach((other) => {
        const active = other === button;
        other.classList.toggle('is-active', active);
        other.setAttribute('aria-pressed', String(active));
      });
      const chart = view.querySelector('[data-signal-chart]');
      if (chart) chart.innerHTML = signalChartHtml(lastSignal[days], days);
    });
  });

  view.querySelectorAll('[data-history-filter]').forEach((button) => {
    button.addEventListener('click', () => {
      const key = button.dataset.historyFilter;
      historyFilter = key;
      view.querySelectorAll('[data-history-filter]').forEach((other) => {
        const active = other === button;
        other.classList.toggle('is-active', active);
        other.setAttribute('aria-pressed', String(active));
      });
      let visible = 0;
      view.querySelectorAll('[data-history-list] > li').forEach((row) => {
        const show = historyRowVisible(row.dataset.historyKind, key);
        row.hidden = !show;
        if (show) visible += 1;
      });
      const empty = view.querySelector('[data-history-empty]');
      if (empty) { empty.hidden = visible > 0; empty.textContent = historyEmptyText(key); }
    });
  });

  view.querySelectorAll('[data-expand-list]').forEach((button) => {
    button.addEventListener('click', () => {
      const key = button.dataset.expandList;
      expandedLists[key] = !expandedLists[key];
      const limit = key === 'mapping' ? 12 : 10;
      view.querySelectorAll(`[data-expandable="${key}"] > li`).forEach((row, idx) => {
        row.hidden = !expandedLists[key] && idx >= limit;
      });
      button.textContent = expandedLists[key]
        ? t('Tampilkan lebih sedikit')
        : t('Lihat semua {total}', { total: fmtNum(view.querySelectorAll(`[data-expandable="${key}"] > li`).length) });
      button.setAttribute('aria-expanded', String(expandedLists[key]));
      const note = button.closest('.pusat-actions')?.nextElementSibling;
      if (note?.classList.contains('pusat-note')) note.hidden = expandedLists[key];
    });
  });

  const auditInput = view.querySelector('[data-audit-search]');
  if (auditInput) {
    auditInput.addEventListener('input', () => {
      auditSearch = auditInput.value;
      const q = auditSearch.trim();
      let visible = 0;
      let visibleRows = 0;
      view.querySelectorAll('[data-audit-list] > li').forEach((row, idx) => {
        const show = q ? searchMatches(q, [row.dataset.auditSearchText || row.textContent]) : idx < 15;
        row.hidden = !show;
        if (show) { visible += Number(row.dataset.auditCount || 1); visibleRows += 1; }
      });
      const empty = view.querySelector('[data-audit-empty]');
      if (empty) empty.hidden = visible > 0;
      // Footer mengikuti pencarian: hasil cocok saat mencari, 15 pertama
      // saat kosong. Jangan biarkan tulisan lama yang salah tertinggal.
      const note = view.querySelector('[data-audit-note]');
      if (note) {
        const total = Number(note.dataset.auditTotal || 0);
        const totalRows = Number(note.dataset.auditRows || 0);
        note.textContent = q
          ? t('Menampilkan {shown} baris hasil cocok dari {rows} baris ({total} catatan audit; kejadian serupa digabung).', { shown: visibleRows, rows: totalRows, total })
          : (visibleRows < totalRows
            ? t('Menampilkan {shown} baris pertama dari {rows} baris ({total} catatan audit; kejadian serupa digabung).', { shown: visibleRows, rows: totalRows, total })
            : t('Menampilkan semua {rows} baris ({total} catatan audit).', { rows: totalRows, total }));
      }
    });
  }

  armPusatFreshTimer(view, generation, d.generatedAt, { autoReload: true });
}

// Umur data berjalan terus walau halaman Pusat dibiarkan terbuka:
// label Segar berubah jadi Basi sendiri sesudah ambang 90 detik.
// Muat ulang 60 detik hanya bila mode otomatis aktif: Mode Manual
// di topbar wajib berarti halaman ini benar-benar tidak muat ulang
// sendiri (Mode TV pengecualian wallboard, berlabel 30 detik).
function armPusatFreshTimer(view, generation, generatedAt, { autoReload }) {
  let pusatTicks = 0;
  if (pusatFreshTimer) clearInterval(pusatFreshTimer);
  pusatFreshTimer = setInterval(() => {
    if (generation !== pusatGeneration || state.page !== 'pusat' || !view.isConnected) {
      clearInterval(pusatFreshTimer);
      pusatFreshTimer = null;
      return;
    }
    refreshFreshnessEl(view.querySelector('[data-freshness]'), generatedAt);
    pusatTicks += 1;
    const active = document.activeElement;
    const typing = active && view.contains(active) && /^(INPUT|TEXTAREA|SELECT)$/.test(active.tagName);
    if (autoReload && state.autoPollOn !== false
        && pusatTicks >= 60 && !document.hidden && !typing) {
      clearInterval(pusatFreshTimer);
      pusatFreshTimer = null;
      renderPusat(view);
    }
  }, 1000);
}

// ---------- Mode TV NOC ----------

let tvTimer = null;
let tvGeneration = 0;
let tvLastGeneratedAt = null;
// Jeda muat ulang TV berikutnya (detik): data segar 30, data basi dari
// cache 15, belum ada data sama sekali 5→10→15 (audit 0.3.21: TV
// kosong >75 detik karena coba-lagi hanya tiap 30 detik).
let tvRetryDelaySecs = 30;
let tvFailAttempt = 0;

function tvClockText() {
  return new Date().toLocaleString(localeCode(), {
    timeZone: 'Asia/Jakarta', weekday: 'long', day: 'numeric', month: 'long',
    hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false,
  }) + ' WIB';
}

function tvSkeletonHtml() {
  const stat = (label) => `<div class="tv-stat is-info"><span>${esc(label)}</span><strong class="tv-stat-text">${esc(t('Memuat…'))}</strong></div>`;
  const panelBox = (title, span = '') => `<section class="panel tv-panel ${span}"><div class="panel-head"><div><h2>${esc(title)}</h2></div></div><div class="panel-body"><p class="pusat-note">${esc(t('Memuat data…'))}</p></div></section>`;
  return `<div class="tv-page" data-tv-loading="true" aria-busy="true">
    <header class="tv-head"><div><h1>Gobes Net · NOC</h1>
      <p><span data-tv-clock>${esc(tvClockText())}</span> · v${esc(APP_VERSION)}</p></div>
      <div class="tv-actions"><span class="tv-updated">${esc(t('Memuat data… mencoba lagi otomatis'))}</span>
      <button type="button" class="btn btn-ghost btn-sm" data-tv-sound-test>${esc(t('Tes suara'))}</button>
      <span class="tv-sound-status" data-tv-sound-status aria-live="polite"></span>
      <button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="pusat">${esc(t('Keluar TV'))}</button></div>
    </header>
    <section class="tv-stats" aria-label="${esc(t('Ringkasan jaringan'))}">
      ${[t('Online'), t('Offline'), t('Sinyal lemah (laporan modem)'), t('Prioritas'), t('Antrean tugas'), t('Terisolir')].map(stat).join('')}
    </section>
    <div class="tv-grid">
      ${panelBox(t('Prioritas'))}${panelBox(t('Trafik MikroTik'), 'tv-span-2')}
      ${panelBox(t('Kapasitas PON'))}${panelBox(t('ODP bermasalah'))}
      ${panelBox(t('Sinyal 7 hari'))}${panelBox(t('Riwayat modem terakhir'), 'tv-span-2')}
    </div>
  </div>`;
}

function paintTv(view, d, unavailable, meta = {}) {
  const { online, offline, weak, isolated: isolatedCount, mtIsolir, mtIsolirActive, mtIsolirOffline, mtIsolirPartial, priorities: prioritiesCount, queue, notYetReported, total: tvTotal } = summaryCounts(d);
  const critical = countOf(d.summary, ['rx_critical']);
  const problemOdpAll = d.odp
    .map((row, i) => ({ row, i, st: odpStats(row) }))
    .filter(({ st }) => st.offline > 0 || st.weak > 0)
    .sort((a, b) => (b.st.offline - a.st.offline) || (b.st.weak - a.st.weak));
  const problemOdp = problemOdpAll.slice(0, 6);
  tvLastGeneratedAt = d.generatedAt ?? null;
  // Suara peringatan hanya dari data segar: lukisan cache basi tidak
  // boleh mengumumkan kejadian lama seolah baru terjadi.
  if (!unavailable && !meta.staleAt) tvAlertMikrotikOffline(d);

  view.innerHTML = `<div class="tv-page" data-tv-ready="true">
    <header class="tv-head">
      <div>
        <h1>Gobes Net · NOC</h1>
        <p><span data-tv-clock>${esc(tvClockText())}</span> · v${esc(APP_VERSION)}</p>
      </div>
      <div class="tv-actions">
        ${freshnessHtml(d.generatedAt, { tv: true })}
        <span class="tv-updated">${esc(t('Mode TV selalu muat ulang otomatis tiap 30 detik (tidak ikut Mode Manual)'))}</span>
        <button type="button" class="btn btn-ghost btn-sm" data-tv-sound aria-pressed="${tvSoundOn}">${tvSoundOn ? esc(t('Suara peringatan aktif')) : esc(t('Aktifkan suara peringatan'))}</button>
        <button type="button" class="btn btn-ghost btn-sm" data-tv-sound-test>${esc(t('Tes suara'))}</button>
        <span class="tv-sound-status" data-tv-sound-status aria-live="polite"></span>
        <button type="button" class="btn btn-ghost btn-sm" data-tv-fullscreen>${esc(t('Layar penuh'))}</button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="pusat">${esc(t('Keluar TV'))}</button>
      </div>
    </header>
    ${unavailable
      ? `<p class="pusat-banner" role="alert" data-tv-banner>${esc(t('Data belum tersedia dari server, jadi angka belum diketahui (bukan nol). Halaman ini mencoba lagi otomatis.'))}</p>`
      : `<p class="pusat-banner" role="status" data-tv-banner${meta.staleAt || meta.forceFailed ? '' : ' hidden'}>${meta.forceFailed
        ? esc(t('Muat ulang belum menghasilkan data segar dari server; angka di bawah masih snapshot terakhir. Mode TV mencoba lagi otomatis.'))
        : meta.staleAt ? esc(staleBannerText(snapshotMsOf(d.generatedAt, meta.staleAt), meta.retrying)) : ''}</p>`}
    <section class="tv-stats" aria-label="${esc(t('Ringkasan jaringan'))}">
      ${[
        [t('Online'), online, online === null ? 'info' : 'ok',
          notYetReported !== null && tvTotal !== null && offline !== null && online !== null
            ? t('{online} + {belum} belum melapor + {offline} offline = {total} total', { online: fmtNum(online), belum: fmtNum(notYetReported), offline: fmtNum(offline), total: fmtNum(tvTotal) })
            : notYetReported !== null ? t('{n} belum melapor sejak ACS restart', { n: fmtNum(notYetReported) }) : ''],
        [t('Offline'), offline, offline === null ? 'info' : offline ? 'danger' : 'ok', ''],
        [t('Sinyal lemah (laporan modem)'), weak, weak === null ? 'info' : weak ? 'warn' : 'ok',
[thresholdNote(d), weakConfirmedSummaryText(d.summary, critical)].filter(Boolean).join(' • ')],
        [t('Prioritas'), prioritiesCount, prioritiesCount === null ? 'info' : prioritiesCount ? 'warn' : 'ok', ''],
        [t('Antrean tugas'), queue.queue, queue.queue === null ? 'info' : queue.queue || queue.failed ? 'warn' : 'ok', queueNoteForSnapshot(d, queue)],
        [t('Terisolir'),
          isolatedCount !== null ? isolatedCount
            : mtIsolir !== null ? t('{n} terdeteksi', { n: fmtNum(mtIsolir) })
            : mtIsolirPartial ? t('Sebagian terdeteksi') : null,
          mtIsolir ? 'warn' : 'info',
          isolatedCount !== null ? ''
            : mtIsolir !== null
              ? (mtIsolirActive !== null
                ? t('terdeteksi MikroTik, belum terverifikasi Billing: {a} aktif, {o} offline',
                  { a: fmtNum(mtIsolirActive), o: fmtNum(mtIsolirOffline) })
                : t('terdeteksi MikroTik, belum terverifikasi Billing; aktif/offline belum diketahui'))
              : mtIsolirPartial
                ? t('terdeteksi sebagian di MikroTik, belum terverifikasi Billing; total gabungan belum diketahui')
                : t('status isolir Billing belum terhubung; deteksi MikroTik belum diketahui')],
      ].map(([label, value, kind, note]) => `<div class="tv-stat is-${kind}">
        <span>${escClean(label)}</span><strong class="${value === null || typeof value === 'string' ? 'tv-stat-text' : ''}">${value === null ? esc(t('Belum diketahui')) : escClean(typeof value === 'string' ? value : fmtNum(value))}</strong>${note ? `<small>${escClean(note)}</small>` : ''}
      </div>`).join('')}
    </section>
    <div class="tv-grid">
      <section class="panel tv-panel">
        <div class="panel-head"><div><h2>${esc(t('Prioritas'))}</h2>${d.priorities.length > 6
          ? `<p class="tv-truncated">${esc(t('Menampilkan 6 pertama dari {total} — {rest} lagi di Pusat Kendali.', { total: d.priorities.length, rest: d.priorities.length - 6 }))}</p>` : ''}</div></div>
        <div class="panel-body">${prioritiesHtml(d, 6, { actions: false, hideNote: true })}</div>
      </section>
      <section class="panel tv-panel tv-span-2">
        <div class="panel-head"><div><h2>${esc(t('Trafik MikroTik'))}</h2></div></div>
        <div class="panel-body">${mikrotikHtml(d, { tv: true })}</div>
      </section>
      <section class="panel tv-panel tv-span-2">
        <div class="panel-head"><div><h2>${esc(t('Riwayat peringatan'))}</h2>
        <p>${esc(t('MikroTik offline yang benar-benar dibunyikan; pengulangan dalam 10 menit digabung jadi hitungan.'))}</p></div></div>
        <div class="panel-body"><div data-alert-history>${alertHistoryHtml(5)}</div></div>
      </section>
      <section class="panel tv-panel tv-span-2">
        <div class="panel-head"><div><h2>${esc(t('Rekonsiliasi OLT, ACS & PPPoE'))}</h2></div></div>
        <div class="panel-body">${reconciliationHtml(d)}</div>
      </section>
      <section class="panel tv-panel">
        <div class="panel-head"><div><h2>${esc(t('Kapasitas PON'))}</h2></div></div>
        <div class="panel-body">${ponHtml(d, 8)}</div>
      </section>
      <section class="panel tv-panel">
        <div class="panel-head"><div><h2>${esc(t('ODP bermasalah'))}</h2>${problemOdpAll.length > 6
          ? `<p class="tv-truncated">${esc(t('Menampilkan 6 pertama dari {total} — {rest} lagi di Pusat Kendali.', { total: problemOdpAll.length, rest: problemOdpAll.length - 6 }))}</p>` : ''}</div></div>
        <div class="panel-body">${problemOdp.length
          ? `<ol class="pusat-list">${problemOdp.map(({ row, i, st }) => `<li>
              <div class="pusat-row-main"><strong>${esc(pickText(row, ['name', 'nama', 'odp_name', 'odp']) || `ODP ${i + 1}`)}</strong>
              <small>${st.online}/${st.total} online${st.offline ? ` · ${st.offline} offline` : ''}${st.weak ? ` · ${st.weak} ${esc(t('sinyal lemah'))}` : ''}</small></div>
              <span class="tag ${st.offline ? 'tag-off' : 'tag-warn'}">${st.offline ? esc(t('Offline')) : esc(t('Lemah'))}</span>
            </li>`).join('')}</ol>`
          : emptyConclusion(d, d.odp.length
              ? t('Semua ODP aman pada data terakhir.')
              : t('Data ODP belum ada. Isi nama ODP di detail modem, nanti ODP bermasalah tampil di sini.'))}</div>
      </section>
      <section class="panel tv-panel">
        <div class="panel-head"><div><h2>${esc(t('Sinyal 7 hari'))}</h2></div></div>
        <div class="panel-body">${signalChartHtml(d.signal[7], 7, d)}</div>
      </section>
      <section class="panel tv-panel tv-span-2">
        <div class="panel-head"><div><h2>${esc(t('Riwayat modem terakhir'))}</h2>
        <p>${esc(t('Offline, reboot, dan ganti WiFi.'))}</p></div></div>
        <div class="panel-body">${d.history.length
          ? (() => { const tvGroups = groupBulkRows(d.history, historyGroupKey); return `<ol class="pusat-list">${tvGroups.slice(0, 6).map(({ row, rows }) => eventRowHtml(row, { showKind: true, actions: false, group: rows })).join('')}</ol>${tvGroups.length > 6 ? `<p class="pusat-note tv-truncated">${esc(t('Menampilkan 6 pertama dari {total}.', { total: tvGroups.length }))}</p>` : ''}`; })()
          : emptyConclusion(d, t('Belum ada riwayat modem.'))}</div>
      </section>
    </div>
  </div>`;

  view.querySelector('[data-tv-sound-test]')?.addEventListener('click', () => tvTestSound(view));
  view.querySelector('[data-tv-sound]')?.addEventListener('click', (event) => {
    tvSoundOn = !tvSoundOn;
    try { localStorage.setItem('rust_acs_tv_sound', String(tvSoundOn)); } catch (_) {}
    event.currentTarget.textContent = tvSoundOn ? t('Suara peringatan aktif') : t('Aktifkan suara peringatan');
    event.currentTarget.setAttribute('aria-pressed', String(tvSoundOn));
    // Menyalakan suara hanya mengumumkan kejadian yang belum pernah
    // diumumkan (anti-spam di tvAlertMikrotikOffline); mematikan suara
    // langsung menghentikan ucapan yang sedang berjalan.
    if (tvSoundOn) {
      tvAlertMikrotikOffline(d);
      const historyBox = view.querySelector('[data-alert-history]');
      if (historyBox) historyBox.innerHTML = alertHistoryHtml(5);
    } else { try { window.speechSynthesis?.cancel(); } catch (_) {} }
  });
  view.querySelector('[data-tv-fullscreen]')?.addEventListener('click', async () => {
    try {
      if (document.fullscreenElement) await document.exitFullscreen();
      else await document.documentElement.requestFullscreen();
    } catch (_) { /* TV/browser lama tanpa fullscreen: tampilan besar tetap jalan */ }
  });

}

// Membuka Mode TV langsung menampilkan angka terakhir dari cache
// bersama Pusat/TV berlabel basi + jamnya, bukan layar kosong selama
// server sibuk. Data segar menggantikannya begitu tiba; gagal dicoba
// lagi lebih cepat daripada siklus segar 30 detik.
export async function renderTv(view, { force = false } = {}) {
  const generation = ++tvGeneration;
  if (tvTimer) { clearInterval(tvTimer); tvTimer = null; }
  const cached = readInsightsCache();
  const alreadyReady = Boolean(view.querySelector('[data-tv-ready]'));
  if (!alreadyReady) {
    if (cached) {
      noteInsightsSnapshot(cached.data);
      paintTv(view, normalize(cached.data, true), false, { staleAt: cached.at });
    } else {
      view.innerHTML = tvSkeletonHtml();
      view.querySelector('[data-tv-sound-test]')
        ?.addEventListener('click', () => tvTestSound(view));
    }
  }
  // Timer dipasang SEBELUM data diminta: permintaan gagal/menggantung
  // tetap dicoba lagi. Jeda mengikuti keadaan terakhir (segar 30 dtk,
  // basi 15 dtk, belum ada data 5→10→15 dtk); fetch ber-timeout yang
  // masih berjalan didedupe di api(), jadi coba-lagi cepat tidak
  // menumpuk permintaan ke server.
  let seconds = 0;
  tvTimer = setInterval(() => {
    if (generation !== tvGeneration || state.page !== 'tv' || !view.isConnected) {
      clearInterval(tvTimer);
      tvTimer = null;
      return;
    }
    const clock = view.querySelector('[data-tv-clock]');
    if (clock) clock.textContent = tvClockText();
    // Umur data tetap berjalan walau muat ulang gagal dan data lama
    // dipertahankan: label berubah Segar -> Basi tepat sesudah ambang.
    refreshFreshnessEl(view.querySelector('[data-freshness]'), tvLastGeneratedAt);
    seconds += 1;
    if (seconds >= tvRetryDelaySecs) {
      seconds = 0;
      renderTv(view).catch(() => {});
    }
  }, 1000);
  const raw = await api(force ? '/api/insights?force=1' : '/api/insights',
    { timeoutMs: force ? 20000 : 12000, ...(force ? { cache: 'no-store' } : {}) }).catch(() => null);
  if (generation !== tvGeneration || state.page !== 'tv') return;
  if (!raw || raw.ok === false) {
    // Lukisan "belum tersedia" juga berpenanda ready; yang menentukan
    // jeda pendek adalah benar-benar belum ada data terakhir.
    const hasData = Boolean(cached);
    if (hasData) {
      tvRetryDelaySecs = 15;
      tvFailAttempt = 0;
    } else {
      tvRetryDelaySecs = Math.round(retryDelayMs(tvFailAttempt, 5000, 15000) / 1000);
      tvFailAttempt += 1;
    }
    if (cached && !alreadyReady) {
      paintTv(view, normalize(cached.data, true), false,
        { staleAt: cached.at, retrying: true });
    } else if (alreadyReady) {
      // Data lama tetap tampil; banner menyatakan basi + coba lagi.
      const banner = view.querySelector('[data-tv-banner]');
      if (banner && cached) {
        banner.hidden = false;
        banner.textContent = staleBannerText(
          snapshotMsOf(tvLastGeneratedAt, cached.at), true);
      }
    } else {
      paintTv(view, normalize({}, false), true);
    }
    return;
  }
  tvFailAttempt = 0;
  tvRetryDelaySecs = 30;
  storeLastGood('insights', insightsScope(), raw);
  noteInsightsSnapshot(raw);
  const tvData = normalize(raw, true);
  paintTv(view, tvData, false,
    { forceFailed: force && dataFreshness(tvData.generatedAt).status !== 'fresh' });
}
