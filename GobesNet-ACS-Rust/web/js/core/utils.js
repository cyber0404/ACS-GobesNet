import { formatDateTime, formatNumber, localeCode, parseServerDate, t } from './i18n.js?v=0.3.35';

export function esc(value) {
  return String(value ?? '')
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    .replace(/'/g, '&#39;');
}

// Teks bebas dari server (detail audit, hasil task) tidak boleh memuat
// true/false mentah: token berdiri sendiri diterjemahkan. Nama sah
// seperti SSID "false" tidak lewat sini, jadi tidak ikut berubah.
export function cleanDisplayText(value) {
  return String(value ?? '')
    .replace(/\btrue\b/gi, t('Aktif'))
    .replace(/\bfalse\b/gi, t('Nonaktif'));
}

export function isOnline(timestamp) {
  const date = parseServerDate(timestamp);
  if (!date) return false;
  const diff = Date.now() - date.getTime();
  // Sama seperti jendela online backend: 10 menit ke belakang, 1 menit toleransi jam maju.
  return diff < 10 * 60 * 1000 && diff > -60 * 1000;
}

export function formatUptime(seconds) {
  // Durasi persis, jangan dibulatkan ke menit terdekat: 7 menit 47 detik
  // harus tampil begitu, bukan "8 menit 0 detik" (detik 0 palsu).
  const total = Math.floor(Number(seconds) || 0);
  if (total <= 0) return '-';
  const days = Math.floor(total / 86400);
  const hours = Math.floor((total % 86400) / 3600);
  const minutes = Math.floor((total % 3600) / 60);
  const secs = total % 60;
  if (days > 0) return t('{days} hari {hours} jam {minutes} menit', { days, hours, minutes });
  if (hours > 0) return t('{hours} jam {minutes} menit', { hours, minutes });
  if (minutes > 0) return t('{minutes} menit {seconds} detik', { minutes, seconds: secs });
  return t('{seconds} detik', { seconds: secs });
}

// Histeresis label sinyal: RX yang berosilasi di sekitar ambang
// (mis. -24,1 lalu -23,9 dBm tiap polling) tidak boleh membuat label
// berkedip Baik/Waspada. Memburuk tetap seketika begitu ambang
// dilewati (sinyal lemah tidak disembunyikan); membaik baru diakui
// sesudah RX melewati ambang + 0,5 dB. Keadaan disimpan per modem
// (kunci = id perangkat) hanya selama sesi halaman ini; tanpa kunci
// hasilnya murni dari nilai sekarang. Ambang yang berubah di
// Pengaturan membatalkan keadaan lama.
const RX_HYSTERESIS_DB = 0.5;
const rxLevelMemory = new Map(); // kunci -> { level, optimal, good, alarm }
const RX_LEVELS = ['critical', 'warning', 'good', 'optimal']; // buruk -> baik

export function rxLevel(rx, thresholds = null, key = '') {
  if (rx == null || !Number.isFinite(Number(rx))) return null;
  const value = Number(rx);
  const optimal = thresholds?.optimal ?? -20;
  const good = thresholds?.good ?? -24;
  const alarm = thresholds?.alarm ?? -27;
  const raw = value <= alarm ? 'critical'
    : value <= good ? 'warning'
    : value <= optimal ? 'good' : 'optimal';
  if (!key) return raw;
  const prev = rxLevelMemory.get(String(key));
  let level = raw;
  if (prev && prev.optimal === optimal && prev.good === good && prev.alarm === alarm
      && RX_LEVELS.indexOf(raw) > RX_LEVELS.indexOf(prev.level)) {
    // Naik kelas: wajib melewati ambang kelas lama + pita histeresis.
    const boundary = prev.level === 'critical' ? alarm
      : prev.level === 'warning' ? good : optimal;
    if (value <= boundary + RX_HYSTERESIS_DB) level = prev.level;
  }
  if (rxLevelMemory.size > 2000) rxLevelMemory.clear();
  rxLevelMemory.set(String(key), { level, optimal, good, alarm });
  return level;
}

export function rxMeter(rx, thresholds = null, key = '') {
  if (rx == null || !Number.isFinite(Number(rx))) {
    return `<span class="tag tag-warn">${t('RX belum terbaca')}</span>`;
  }

  const percent = Math.max(6, Math.min(100, Math.round(((rx + 33) / 21) * 100)));
  const rawLevel = rxLevel(rx, thresholds, key);
  const level = rawLevel === 'optimal' ? 'good' : rawLevel;

  return `
    <div class="rx-meter ${level}">
      <div class="rx-top">${formatNumber(rx, 2)} dBm</div>
      <div class="rx-track">
        <div class="rx-fill" style="width:${percent}%"></div>
      </div>
    </div>`;
}

// Status tugas dari server (pending/running/done/failed/cancelled)
// selalu tampil bahasa Indonesia, bukan istilah mentah server.
export function taskStatusLabel(status) {
  return {
    pending: t('Menunggu'),
    running: t('Berjalan'),
    done: t('Selesai'),
    failed: t('Gagal'),
    cancelled: t('Dibatalkan'),
    canceled: t('Dibatalkan'),
    skipped: t('Dilewati'),
    skip: t('Dilewati'),
  }[String(status || '').toLowerCase()] || String(status || '-');
}

export function taskStatusTagClass(status) {
  return {
    pending: 'tag-warn',
    running: 'tag-info',
    done: 'tag-on',
    failed: 'tag-off',
    cancelled: 'tag-warn',
    canceled: 'tag-warn',
    skipped: 'tag-warn',
    skip: 'tag-warn',
  }[String(status || '').toLowerCase()] || 'tag-info';
}

export function onlineTag(timestamp) {
  return isOnline(timestamp)
    ? `<span class="tag tag-on">${t('Online')}</span>`
    : `<span class="tag tag-off">${t('Offline')}</span>`;
}

export function debounce(fn, delay = 250) {
  let timer;
  return (...args) => {
    clearTimeout(timer);
    timer = setTimeout(() => fn(...args), delay);
  };
}

// ---------- Pencarian ternormalisasi ----------
// Nama tampil/PPPoE/serial/SSID sering beda tanda hubung, spasi,
// garis bawah, atau domain: "TMP5-ROFIQ" harus ketemu walau tersimpan
// "TMP5 ROFIQ", "TMP5_ROFIQ", "TMP5ROFIQ", atau "TMP5-ROFIQ@domain".
// Kunci banding = huruf/angka saja, huruf kecil; bagian sesudah @
// pada kata pencarian dibuang (domain bukan identitas modem).
export function normalizeSearchKey(value) {
  return String(value ?? '').toLowerCase().replace(/[^a-z0-9]+/g, '');
}

function searchQueryKey(query) {
  const raw = String(query ?? '').trim().toLowerCase();
  const local = raw.includes('@') ? raw.split('@')[0] : raw;
  return normalizeSearchKey(local);
}

export function searchMatches(query, fields) {
  const q = searchQueryKey(query);
  if (!q) return true;
  const list = (Array.isArray(fields) ? fields : [fields])
    .flatMap((f) => (Array.isArray(f) ? f : [f]))
    .filter((f) => f !== null && f !== undefined && String(f) !== '');
  // Cocok utuh pada satu bidang (termasuk bagian sebelum @ bidang itu).
  for (const field of list) {
    const raw = String(field).toLowerCase();
    if (normalizeSearchKey(raw).includes(q)) return true;
    if (raw.includes('@') && normalizeSearchKey(raw.split('@')[0]).includes(q)) return true;
  }
  // Kata terbalik/terpisah bidang: semua potongan kata pencarian
  // harus ada di gabungan bidang (mis. "ROFIQ TMP5").
  const tokens = String(query ?? '').trim().toLowerCase().split('@')[0]
    .split(/[^a-z0-9]+/).filter(Boolean);
  if (tokens.length > 1) {
    const combined = list.map((f) => normalizeSearchKey(f)).join(' ');
    return tokens.every((token) => combined.includes(token));
  }
  return false;
}

// Kata yang dikirim ke pencarian backend (LIKE persis): pencarian
// bertanda hubung/spasi/garis bawah/@ diperlebar jadi potongan
// katanya supaya varian tersimpan tetap ikut terambil, lalu hasil
// disaring lagi dengan searchMatches di frontend. Pencarian satu
// kata dikirim apa adanya (tanpa domain).
export function backendSearchTerms(query) {
  const raw = String(query ?? '').trim();
  if (!raw) return [];
  const local = raw.includes('@') ? raw.split('@')[0] : raw;
  const tokens = local.split(/[^A-Za-z0-9]+/).filter(Boolean);
  if (tokens.length <= 1) return [local];
  const usable = tokens.filter((token) => token.length >= 3);
  // MAC/serial berpotongan pendek (aa:bb:cc): kirim apa adanya,
  // potongan 2 huruf terlalu lebar untuk backend.
  if (!usable.length) return [local];
  return [...new Set(usable)].slice(0, 3);
}

export function deviceSearchFields(device) {
  if (!device || typeof device !== 'object') return [];
  return [
    device.pppoe_username, device.serial_number, device.wlan_ssid,
    device.wlan_ssids, device.model_name, device.product_class,
    device.manufacturer, device.id, device.wan_mac, device.mac,
    device.name, device.display_name, device.customer_name,
    device.onu_name, device.olt_name, device.odp_name, device.odp,
    device.pppoe_ip, device.ip_address, device.vendor_profile,
    device.tags, device.ssid, device.ssids,
  ];
}

// Profil modem dari backend berupa kode (ciot_xpon, generic, ...).
// Permukaan biasa menampilkan bahasa sederhana, bukan kode mentah.
export function vendorProfileLabel(raw) {
  const value = String(raw ?? '').trim();
  if (!value || /^(null|undefined|-)$/i.test(value)) return t('Profil modem belum terbaca');
  const known = {
    generic: t('Profil modem umum'),
    ciot_xpon: t('Profil modem CIOT XPON'),
    ciot_gpon: t('Profil modem CIOT GPON'),
    ciot_epon: t('Profil modem CIOT EPON'),
  };
  const key = value.toLowerCase();
  if (known[key]) return known[key];
  const words = value.replace(/[_-]+/g, ' ').split(/\s+/)
    .map((word) => (/^(xpon|gpon|epon|xgpon|ciot|zte|huawei|nokia|fiberhome|zicg)$/i.test(word)
      ? word.toUpperCase()
      : word.charAt(0).toUpperCase() + word.slice(1)))
    .join(' ');
  return t('Profil modem {name}', { name: words });
}

// Suhu modul optik di luar rentang wajar (mis. 255 °C dari register
// kosong) adalah bacaan rusak: tampil belum terbaca, bukan angka
// yang membuat teknisi panik/percaya begitu saja.
export function temperatureText(value, digits = 1) {
  if (value === null || value === undefined || value === '') return t('belum terbaca');
  const n = Number(value);
  // Modul optik/router yang hidup di ruangan tidak mungkin 1,6 °C:
  // bacaan di bawah 10 °C adalah register/sensor belum valid,
  // tampil belum terbaca, bukan angka yang menyesatkan teknisi.
  if (!Number.isFinite(n) || n < 10 || n > 95) return t('belum terbaca');
  return `${formatNumber(n, digits)} °C`;
}

// Keadaan online satu definisi. Field baru backend
// (online_state / belum_melapor_sejak_restart) dipakai bila ada:
// modem yang belum melapor sejak ACS restart BUKAN offline biasa
// dan bukan online; tanpa field itu, jendela inform 10 menit lama.
export function deviceOnlineInfo(device) {
  const raw = String(device?.online_state ?? device?.onlineState ?? '').trim().toLowerCase();
  const notYet = device?.belum_melapor_sejak_restart === true
    || device?.not_reported_since_restart === true
    || /belum_melapor|not_reported|sejak_restart|since_restart/.test(raw);
  if (notYet) {
    return {
      state: 'belum_melapor',
      label: t('Belum melapor sejak ACS restart'),
      note: t('Belum tentu offline; modem belum melapor lagi sejak ACS restart.'),
      tagClass: 'tag-warn',
    };
  }
  if (raw === 'online' || raw === 'aktif') {
    return { state: 'online', label: t('Online'), note: '', tagClass: 'tag-on' };
  }
  if (raw === 'offline' || raw === 'tidak_aktif') {
    return { state: 'offline', label: t('Offline'), note: '', tagClass: 'tag-off' };
  }
  if (raw && raw !== 'unknown') {
    return {
      state: 'unknown',
      label: t('Keadaan belum diketahui'),
      note: t('Server belum mengirim keadaan online yang bisa dibaca.'),
      tagClass: 'tag-warn',
    };
  }
  const online = isOnline(device?.last_inform);
  return online
    ? { state: 'online', label: t('Online'), note: '', tagClass: 'tag-on' }
    : { state: 'offline', label: t('Offline'), note: '', tagClass: 'tag-off' };
}

export function onlineTagForDevice(device) {
  const info = deviceOnlineInfo(device);
  const title = info.note ? ` title="${esc(info.note)}"` : '';
  return `<span class="tag ${info.tagClass}"${title}>${esc(info.label)}</span>`;
}

// Tugas antre/berjalan yang umurnya jauh melewati wajar diberi label
// macet supaya tidak terlihat seperti antrean sehat. Field stuck dari
// backend menang; tanpa itu umur dari created_at yang menentukan
// (menunggu > 30 menit, berjalan > 15 menit).
export function taskStuckInfo(task, now = Date.now()) {
  const status = String(task?.status || '').toLowerCase();
  if (!['pending', 'running'].includes(status)) return null;
  const created = parseServerDate(task?.created_at ?? task?.queued_at ?? task?.started_at);
  const ageSecs = created ? Math.max(0, Math.floor((now - created.getTime()) / 1000)) : null;
  const backendStuck = task?.stuck === true || task?.is_stuck === true
    || String(task?.stuck_reason || '').trim() !== '';
  const limitSecs = status === 'running' ? 15 * 60 : 30 * 60;
  if (!backendStuck && (ageSecs === null || ageSecs <= limitSecs)) return null;
  const ageText = ageSecs === null ? '' : snapshotAgeText(ageSecs).replace(/ lalu$/, '');
  return {
    ageSecs,
    label: ageText
      ? t('Macet — {status} {age}', {
        status: status === 'running' ? t('berjalan') : t('menunggu'), age: ageText,
      })
      : t('Macet'),
    reason: String(task?.stuck_reason || '').trim(),
  };
}

// ---------- SSID ringkas kartu/tabel perangkat ----------
// Backend mengirim wlan_ssids berformat "WLAN2: Nama (Aktif)" untuk
// semua slot termasuk kosong/nonaktif. SSID utama = SSID aktif
// pertama yang tidak kosong; bila tidak ada yang aktif, SSID tidak
// kosong pertama. Slot kosong tidak pernah jadi utama dan tidak
// dihitung sebagai "+N SSID lain".
export function parseWlanSsids(device) {
  // Bentuk yang diterima (semua permukaan harus menghitung sama,
  // kartu maupun tabel): daftar "WLAN2: Nama (Aktif)", daftar nama
  // biasa, satu string gabungan "Nama1 | Nama2" (cadangan endpoint
  // lama), atau daftar objek {name/ssid, active/enable}. Slot kosong
  // tidak dihitung; nama yang sama di slot berbeda tetap dihitung
  // per slot supaya "+N SSID lain" tidak menyusut jadi +1.
  let rawList = [];
  if (Array.isArray(device?.wlan_ssids) && device.wlan_ssids.length) {
    rawList = device.wlan_ssids;
  } else if (device?.wlan_ssid) {
    rawList = [device.wlan_ssid];
  }
  const expanded = [];
  for (const raw of rawList) {
    if (raw && typeof raw === 'object') { expanded.push(raw); continue; }
    const text = String(raw ?? '').trim();
    if (!text) continue;
    // String gabungan beberapa slot: pecah per pemisah, tetapi nama
    // SSID tunggal yang mengandung "|" tanpa pola WLAN tetap utuh
    // bila tidak ada pola slot di dalamnya.
    if (text.includes('|') && /WLAN\s*\d+\s*:/i.test(text)) {
      expanded.push(...text.split('|').map((part) => part.trim()).filter(Boolean));
    } else {
      expanded.push(text);
    }
  }
  const parsed = [];
  for (const raw of expanded) {
    if (raw && typeof raw === 'object') {
      const name = String(raw.name ?? raw.ssid ?? raw.SSID ?? '').trim();
      if (!name || /^\(kosong\)$/i.test(name)) continue;
      const flag = raw.active ?? raw.enabled ?? raw.enable ?? raw.Enable;
      const active = flag === undefined || flag === null ? null
        : flag === true || flag === 1 || /^(true|1|aktif|yes)$/i.test(String(flag).trim());
      parsed.push({ name, active });
      continue;
    }
    const text = String(raw ?? '').trim();
    if (!text) continue;
    const match = text.match(/^WLAN\s*\d+\s*:\s*(.*?)\s*\((Aktif|Nonaktif|Belum terbaca)\)\s*$/i);
    const name = (match ? match[1] : text).trim();
    if (!name || /^\(kosong\)$/i.test(name)) continue;
    parsed.push({ name, active: match ? /^aktif$/i.test(match[2]) : null });
  }
  return parsed;
}

export function primarySsidInfo(device) {
  const ssids = parseWlanSsids(device);
  if (!ssids.length) return { primary: '', others: 0, all: [] };
  // Nama sama persis di beberapa slot (2,4 + 5 GHz satu nama) adalah
  // satu nama WiFi bagi pengguna: jangan tampil "+1 SSID lain" untuk
  // nama yang sama. Slot aktif menang sebagai wakil nama itu.
  const byName = new Map();
  for (const ssid of ssids) {
    const prev = byName.get(ssid.name);
    if (!prev || (prev.active !== true && ssid.active === true)) byName.set(ssid.name, ssid);
  }
  const unique = [...byName.values()];
  const primary = unique.find((s) => s.active === true) || unique[0];
  return {
    primary: primary.name,
    others: unique.length - 1,
    all: unique.map((s) => s.name),
  };
}

// ---------- Perbandingan RX dua sumber (modem vs OLT) ----------
// Kontrak backend: field rx_compare per perangkat/ONU berisi bacaan
// modem + bacaan OLT, jam data, umur/basi, selisih, dan status
// terkonfirmasi atau belum. Helper ini satu-satunya perender bloknya
// supaya daftar Perangkat, detail modem, SmartOLT, Pusat, dan Dasbor
// tidak beda kata/angka. Field belum ada (backend lama) = tampilkan
// sumber yang memang ada + jujur sumber satunya belum ada data,
// jangan mengarang status terkonfirmasi/belum cocok.

function rxNum(value) {
  if (value === null || value === undefined || value === '' || typeof value === 'boolean') return null;
  const n = Number(value);
  return Number.isFinite(n) ? n : null;
}

function rxClockWib(at) {
  const date = parseServerDate(at);
  if (!date) return '';
  const parts = new Intl.DateTimeFormat(localeCode(), {
    timeZone: 'Asia/Jakarta', hour: '2-digit', minute: '2-digit', hour12: false,
  }).formatToParts(date);
  const get = (type) => parts.find((p) => p.type === type)?.value || '';
  const hour = get('hour') === '24' ? '00' : get('hour');
  return hour && get('minute') ? `${hour}.${get('minute')}` : '';
}

function rxAgeText(ageSecs) {
  const secs = rxNum(ageSecs);
  if (secs === null || secs < 0) return '';
  const total = Math.floor(secs);
  if (total < 60) return t('{n} detik', { n: total });
  if (total < 3600) {
    const m = Math.floor(total / 60); const rest = total % 60;
    return rest ? t('{m} menit {s} detik', { m, s: rest }) : t('{m} menit', { m });
  }
  if (total < 86400) {
    const h = Math.floor(total / 3600); const m = Math.floor((total % 3600) / 60);
    return m ? t('{h} jam {m} menit', { h, m }) : t('{h} jam', { h });
  }
  const d = Math.floor(total / 86400); const h = Math.floor((total % 86400) / 3600);
  return h ? t('{d} hari {h} jam', { d, h }) : t('{d} hari', { d });
}

const RX_COMPARE_STATUSES = [
  'normal', 'weak_unconfirmed', 'weak_confirmed',
  'critical_unconfirmed', 'critical_confirmed', 'unknown',
];

export function rxCompareStatus(compare) {
  if (!compare || typeof compare !== 'object') return 'unknown';
  if (RX_COMPARE_STATUSES.includes(compare.status)) return compare.status;
  const confirmed = compare.confirmed === true;
  if (compare.modem_critical || compare.olt_critical) {
    return confirmed ? 'critical_confirmed' : 'critical_unconfirmed';
  }
  if (compare.modem_weak || compare.olt_weak) {
    return confirmed ? 'weak_confirmed' : 'weak_unconfirmed';
  }
  return rxNum(compare.modem_rx) === null && rxNum(compare.olt_rx) === null
    ? 'unknown' : 'normal';
}

function rxCompareLabel(compare, status) {
  const fromServer = typeof compare?.label === 'string' ? compare.label.trim() : '';
  // Label server dipakai apa adanya, kecuali bocoran placeholder/mentah;
  // kode cara cocok mentah (mac_serial dll) selalu jadi bahasa sederhana.
  if (fromServer && !/undefined|null|NaN|\{[a-zA-Z_]/.test(fromServer)) {
    return fromServer
      .replace(/\bmac_serial\b/gi, t('cocok dari MAC/serial'))
      .replace(/\bneeds_check\b/gi, t('perlu cek mapping/konektor'))
      .replace(/\bambiguous\b/gi, t('pasangan ambigu, perlu mapping manual'));
  }
  return {
    normal: t('Sinyal normal'),
    weak_unconfirmed: t('Lemah — belum terkonfirmasi'),
    weak_confirmed: t('Lemah terkonfirmasi'),
    critical_unconfirmed: t('Kritis — belum terkonfirmasi'),
    critical_confirmed: t('Kritis terkonfirmasi'),
    unknown: t('Sinyal belum diketahui'),
  }[status] || t('Sinyal belum diketahui');
}

export function rxComparePillHtml(compare) {
  if (!compare || typeof compare !== 'object') return '';
  const status = rxCompareStatus(compare);
  const check = compare.needs_check === true ? ' is-needs-check' : '';
  return `<span class="rx-pill is-${status.replace(/_/g, '-')}${check}">${esc(rxCompareLabel(compare, status))}</span>`;
}

function rxSourceLine(name, rx, at, stale, ageSecs, weak, critical) {
  const value = rxNum(rx);
  const clock = rxClockWib(at);
  const age = rxAgeText(ageSecs);
  const bits = [];
  if (clock) bits.push(clock);
  // Umur berjalan tiap detik (data-live-at diurus app.js): label
  // basi tidak membeku di umur saat halaman dilukis.
  const atMs = snapshotMsOf(at);
  const ageBit = stale === true
    ? (age && atMs !== null
      ? `<span data-live-at="${atMs}" data-live-kind="age-basi">${esc(t('basi • umur {age}', { age }))}</span>`
      : esc(age ? t('basi • umur {age}', { age }) : t('jam sampel belum tercatat')))
    : (age && atMs !== null
      ? `<span data-live-at="${atMs}" data-live-kind="age-umur">${esc(t('umur {age}', { age }))}</span>`
      : '');
  if (ageBit) bits.push(ageBit);
  const when = bits.length ? ` <span class="rx-when">• ${bits.map((b) => (b.startsWith('<span') ? b : esc(b))).join(' • ')}</span>` : '';
  const tone = critical ? ' is-critical' : weak ? ' is-weak' : '';
  const staleClass = stale === true ? ' is-stale' : '';
  if (value === null) {
    return `<span class="rx-line is-missing${staleClass}"><span class="rx-src">${esc(name)}:</span> ${esc(t('belum terbaca'))}${when}</span>`;
  }
  return `<span class="rx-line${tone}${staleClass}"><span class="rx-src">${esc(name)}</span> <span class="rx-val">${esc(formatNumber(value, 2))} dBm</span>${when}</span>`;
}

function rxMissingLine(name, text) {
  return `<span class="rx-line is-missing"><span class="rx-src">${esc(name)}:</span> ${esc(text)}</span>`;
}

export function rxBasisText(basis) {
  const raw = String(basis || '').trim();
  if (!raw) return '';
  // Server kadang mengirim label jadi ("cocok dari MAC"): tampil sekali
  // apa adanya, jangan dibungkus lagi jadi "cocok dari cocok dari MAC".
  if (/^cocok dari\b/i.test(raw)) return raw;
  const known = {
    manual: t('cocok dari mapping manual'),
    mac_serial: t('cocok dari MAC/serial'),
    mac: t('cocok dari MAC'),
    serial: t('cocok dari nomor seri'),
    serial_number: t('cocok dari nomor seri'),
    name: t('cocok dari nama'),
    pppoe: t('cocok dari akun internet (PPPoE)'),
    pppoe_username: t('cocok dari akun internet (PPPoE)'),
    core_name: t('cocok dari nama inti'),
    core_prefix: t('cocok dari nama OLT terpotong yang unik'),
    mac_adjacent: t('cocok dari MAC beda satu angka'),
  };
  // Kode tak dikenal tidak tampil mentah (snake_case jadi kata biasa).
  return known[raw.toLowerCase()]
    || t('cocok dari {basis}', { basis: raw.replace(/[_-]+/g, ' ') });
}

// opts: fallbackModemRx/fallbackOltRx = bacaan lama satu sumber bila
// rx_compare belum dikirim; unmatched = 'olt' (konteks modem: OLT yang
// belum cocok) atau 'modem' (konteks SmartOLT: modem ACS belum cocok);
// full = rincian ambang/berturut-turut/cara cocok untuk halaman detail.
export function rxCompareHtml(compare, opts = {}) {
  const {
    fallbackModemRx = null, fallbackOltRx = null,
    unmatched = 'olt', full = false, showPill = true,
  } = opts;

  if (!compare || typeof compare !== 'object') {
    const modem = rxNum(fallbackModemRx);
    const olt = rxNum(fallbackOltRx);
    if (modem === null && olt === null) {
      return `<span class="rx-compare is-unknown">${rxMissingLine(t('RX'), t('belum terbaca'))}</span>`;
    }
    const lines = [
      modem !== null
        ? rxSourceLine(t('Modem'), modem, null, false, null, false, false)
        : rxMissingLine(t('Modem'), t('belum ada data perbandingan')),
      olt !== null
        ? rxSourceLine('OLT', olt, null, false, null, false, false)
        : rxMissingLine('OLT', t('belum ada data perbandingan')),
    ];
    return `<span class="rx-compare" title="${esc(t('Jam data dalam WIB'))}">${lines.join('')}</span>`;
  }

  const matched = compare.matched;
  const ambiguous = compare.ambiguous === true;
  const unmatchedText = ambiguous
    ? t('pasangan ambigu — perlu mapping manual, tidak ditebak')
    : t('belum cocok');
  const modemLine = matched === false && unmatched === 'modem'
    ? rxMissingLine(t('Modem'), unmatchedText)
    : rxSourceLine(t('Modem'), compare.modem_rx, compare.modem_at,
        compare.modem_stale, compare.modem_age_secs,
        compare.modem_weak, compare.modem_critical);
  const oltLine = matched === false && unmatched !== 'modem'
    ? rxMissingLine('OLT', t('belum ada pembanding OLT'))
    : matched === undefined && rxNum(compare.olt_rx) === null && unmatched !== 'modem'
      ? rxMissingLine('OLT', t('belum ada data perbandingan'))
      : rxSourceLine('OLT', compare.olt_rx, compare.olt_at,
          compare.olt_stale, compare.olt_age_secs,
          compare.olt_weak, compare.olt_critical);

  const diffRaw = rxNum(compare.diff_db);
  const diff = diffRaw === null ? null : Math.abs(diffRaw);
  const needsCheck = compare.needs_check === true || (diff !== null && diff > 1);
  let diffLine = '';
  if (matched !== false && diff !== null) {
    diffLine = `<span class="rx-line rx-diff${needsCheck ? ' is-check' : ''}"><span class="rx-src">${esc(t('Selisih'))}</span> <span class="rx-val">${esc(formatNumber(diff, 2))} dB</span>${needsCheck ? ` <span class="rx-check-note">• ${esc(t('perlu cek mapping/konektor'))}</span>` : ''}</span>`;
  } else if (needsCheck) {
    diffLine = `<span class="rx-line rx-diff is-check"><span class="rx-check-note">${esc(t('Perlu cek mapping/konektor'))}</span></span>`;
  }

  const notes = [];
  const modemRun = rxNum(compare.modem_consecutive_weak);
  const oltRun = rxNum(compare.olt_consecutive_weak);
  if (modemRun !== null && modemRun > 1) {
    notes.push(t('modem lemah {n} kali berturut-turut', { n: formatNumber(modemRun) }));
  }
  if (oltRun !== null && oltRun > 1) {
    notes.push(t('OLT lemah {n} kali berturut-turut', { n: formatNumber(oltRun) }));
  }
  const weakThr = rxNum(compare.weak_threshold);
  const critThr = rxNum(compare.critical_threshold);
  if (weakThr !== null && critThr !== null) {
    notes.push(t('ambang lemah ≤ {weak} dBm, kritis ≤ {critical} dBm',
      { weak: formatNumber(weakThr, 2), critical: formatNumber(critThr, 2) }));
  }
  const basisRaw = matched === true ? rxBasisText(compare.match_basis) : '';
  // Label server bisa sudah memuat cara cocok; jangan tampil dua kali.
  const basis = basisRaw && rxCompareLabel(compare, rxCompareStatus(compare)).includes(basisRaw)
    ? '' : basisRaw;
  if (basis) notes.push(basis);
  // Catatan yang wajib terlihat di semua permukaan (Perangkat, Pusat,
  // SmartOLT, detail), bukan hanya di tooltip/detail.
  const visibleNotes = [];
  if (ambiguous) {
    visibleNotes.push(t('Pasangan ambigu — perlu mapping manual, tidak ditebak'));
  }
  const statusNow = rxCompareStatus(compare);
  const confirmedNow = statusNow === 'weak_confirmed' || statusNow === 'critical_confirmed';
  if (confirmedNow && modemRun !== null && modemRun >= 2 && compare.modem_stale !== true
      && (matched === false || compare.olt_weak !== true)) {
    visibleNotes.push(matched === false
      ? t('Terkonfirmasi dari bacaan modem berturut-turut; OLT belum cocok')
      : t('Terkonfirmasi dari bacaan modem berturut-turut; bacaan OLT belum lemah'));
  } else if (confirmedNow && oltRun !== null && oltRun >= 2 && compare.olt_stale !== true
      && (matched === false || compare.modem_weak !== true)) {
    visibleNotes.push(matched === false
      ? t('Terkonfirmasi dari bacaan OLT berturut-turut; modem belum cocok')
      : t('Terkonfirmasi dari bacaan OLT berturut-turut; bacaan modem belum lemah'));
  }
  if (basis) visibleNotes.push(basis);
  if (full && compare.olt_name) {
    notes.push(compare.pon_port
      ? `${compare.olt_name} · PON ${compare.pon_port}`
      : String(compare.olt_name));
  }

  const title = [...new Set([t('Jam data dalam WIB'), ...notes, ...visibleNotes])].join(' • ');
  const noteParts = full ? [...notes, ...visibleNotes.filter((n) => !notes.includes(n))]
    : visibleNotes;
  const noteLine = noteParts.length
    ? `<span class="rx-line rx-note">${esc([...new Set(noteParts)].join(' • '))}</span>` : '';
  return `<span class="rx-compare${full ? ' is-full' : ''}" title="${esc(title)}">${oltLine}${modemLine}${diffLine}${noteLine}${showPill ? rxComparePillHtml(compare) : ''}</span>`;
}

// ---------- Kesegaran snapshot satu definisi ----------
// Dasbor, Pusat Kendali, Mode TV, dan Cindy wajib memakai ambang dan
// kata yang sama: Segar bila umur data server <= 90 detik, Basi bila
// lewat, belum diketahui bila jam data tidak terbaca/jauh di depan.
// Jam yang ditampilkan selalu jam snapshot server (generated_at /
// snapshot_at), bukan jam browser membuka halaman.
export const SNAPSHOT_FRESH_MAX_SECS = 90;
// Basi berat: lewat 10 menit data terakhir tidak boleh lagi dipakai
// menyimpulkan keadaan sekarang (mis. "tidak ada prioritas").
// Angkanya tetap tampil berlabel umur; kesimpulannya belum diketahui.
export const SNAPSHOT_HEAVY_STALE_SECS = 600;

export function snapshotMsOf(value) {
  if (typeof value === 'number' && Number.isFinite(value) && value > 0) {
    return value < 1e11 ? value * 1000 : value;
  }
  const date = parseServerDate(value);
  return date ? date.getTime() : null;
}

export function snapshotFreshness(value, now = Date.now()) {
  const ms = snapshotMsOf(value);
  if (ms === null) return { status: 'unknown', ageSecs: null, ms: null, heavyStale: false };
  const diffMs = now - ms;
  if (diffMs < -SNAPSHOT_FRESH_MAX_SECS * 1000) {
    return { status: 'unknown', ageSecs: null, ms, heavyStale: false };
  }
  const ageSecs = Math.max(0, Math.floor(diffMs / 1000));
  return {
    status: ageSecs <= SNAPSHOT_FRESH_MAX_SECS ? 'fresh' : 'stale',
    ageSecs,
    ms,
    heavyStale: ageSecs > SNAPSHOT_HEAVY_STALE_SECS,
  };
}

export function snapshotAgeText(ageSecs) {
  if (ageSecs === null || ageSecs === undefined) return '';
  const secs = Math.max(0, Math.floor(Number(ageSecs) || 0));
  if (secs < 5) return t('baru saja');
  if (secs < 60) return t('{n} detik lalu', { n: formatNumber(secs) });
  if (secs < 3600) {
    const m = Math.floor(secs / 60); const rest = secs % 60;
    return rest
      ? t('{m} menit {s} detik lalu', { m: formatNumber(m), s: formatNumber(rest) })
      : t('{m} menit lalu', { m: formatNumber(m) });
  }
  if (secs < 86400) {
    const h = Math.floor(secs / 3600); const m = Math.floor((secs % 3600) / 60);
    return m
      ? t('{h} jam {m} menit lalu', { h: formatNumber(h), m: formatNumber(m) })
      : t('{h} jam lalu', { h: formatNumber(h) });
  }
  const d = Math.floor(secs / 86400); const h = Math.floor((secs % 86400) / 3600);
  return h
    ? t('{d} hari {h} jam lalu', { d: formatNumber(d), h: formatNumber(h) })
    : t('{d} hari lalu', { d: formatNumber(d) });
}

// Teks cap snapshot seragam, mis. "Segar · data 12 detik lalu ·
// 24 Des 2026 07.30.00 WIB". Tanpa jam terbaca: jujur belum diketahui.
export function snapshotStampText(value, now = Date.now()) {
  const info = snapshotFreshness(value, now);
  if (info.ms === null) {
    return t('Kesegaran belum diketahui · server belum mengirim jam data yang bisa dibaca');
  }
  const when = formatDateTime(new Date(info.ms).toISOString());
  if (info.status === 'unknown') {
    return t('Kesegaran belum diketahui · data {time} (jam perangkat/server mungkin beda)', { time: when });
  }
  const label = info.status === 'fresh' ? t('Segar') : t('Basi');
  return t('{label} · data {age} · {time}', {
    label, age: snapshotAgeText(info.ageSecs), time: when,
  });
}

export function snapshotStampHtml(value, { manual = false, tv = false } = {}) {
  const info = snapshotFreshness(value);
  const mode = tv
    ? t('Mode TV selalu muat ulang otomatis tiap 30 detik (tidak ikut Mode Manual)')
    : manual
      ? t('Mode manual: halaman ini tidak muat ulang otomatis, label di atas menunjukkan umur datanya. Mode TV tetap muat ulang otomatis tiap 30 detik.')
      : t('Muat ulang otomatis aktif di halaman ini.');
  // data-snapshot-at: umur label diperbarui tiap detik oleh app.js
  // supaya label Segar berubah Basi sendiri walau halaman diam
  // (mode Manual / muat ulang gagal), bukan membeku di umur lama.
  const atAttr = info.ms === null ? '' : ` data-snapshot-at="${info.ms}"`;
  const liveAttr = info.ms === null ? '' : ` data-live-at="${info.ms}" data-live-kind="stamp-dot"`;
  return `<span class="snapshot-stamp is-${info.status}" data-snapshot-stamp${atAttr}>`
    + `<strong${liveAttr}>● ${esc(snapshotStampText(value))}</strong>`
    + ` <span class="snapshot-stamp-mode">${esc(mode)}</span></span>`;
}

// Label antrean SATU definisi di semua halaman (Dasbor, Pusat, TV,
// ACS, detail modem, Pengaturan, Briefing): field API yang sama
// pending_tasks/running_tasks/failed_tasks, kata yang sama.
// Nilai belum dikirim server = belum diketahui, bukan 0 karangan.
export function queueCountsOf(source) {
  const pick = (...keys) => {
    for (const key of keys) {
      const v = source?.[key];
      if (v !== null && v !== undefined && v !== '' && Number.isFinite(Number(v))) {
        return Math.max(0, Math.round(Number(v)));
      }
    }
    return null;
  };
  const pending = pick('pending_tasks', 'task_pending', 'pending');
  const running = pick('running_tasks', 'task_running', 'running');
  const failed = pick('failed_tasks', 'task_failed', 'failed');
  const queue = pick('queue_tasks', 'task_queue', 'queue')
    ?? (pending !== null || running !== null ? (pending || 0) + (running || 0) : null);
  return { pending, running, failed, queue };
}

export function queueLabelText(source) {
  const q = source && 'pending' in source && 'running' in source && 'failed' in source
    && !('pending_tasks' in source) ? source : queueCountsOf(source);
  if (q.pending === null && q.running === null && q.failed === null) {
    return t('antrean belum terbaca');
  }
  return t('{pending} menunggu · {running} berjalan · {failed} gagal', {
    pending: formatNumber(q.pending || 0),
    running: formatNumber(q.running || 0),
    failed: formatNumber(q.failed || 0),
  });
}

// Umur hidup: elemen ber-data-live-at diperbarui tiap detik oleh
// app.js (kind: stamp, stamp-dot, age, age-basi, age-umur).
export function liveAgeHtml(value, kind = 'age') {
  const ms = snapshotMsOf(value);
  if (ms === null) return '';
  const info = snapshotFreshness(ms);
  const text = kind === 'stamp' ? snapshotStampText(ms)
    : kind === 'stamp-dot' ? `● ${snapshotStampText(ms)}`
    : kind === 'age-basi' ? t('basi • umur {age}', { age: rxAgeText(info.ageSecs) })
    : kind === 'age-umur' ? t('umur {age}', { age: rxAgeText(info.ageSecs) })
    : snapshotAgeText(info.ageSecs);
  return `<span data-live-at="${ms}" data-live-kind="${kind}">${esc(text)}</span>`;
}

// Nilai daya manusiawi: dua desimal koma lokal + dBm; belum terbaca
// ditulis apa adanya, bukan N/A / angka mentah panjang.
export function dbmText(value) {
  const n = rxNum(value);
  return n === null ? t('belum terbaca') : `${formatNumber(n, 2)} dBm`;
}

// Ringkasan hitungan sinyal lemah dua sumber untuk kartu Dasbor/Pusat.
// Field belum dikirim backend = teks kosong (jangan tampil 0 palsu).
export function rxWeakSummaryText(source) {
  if (!source || typeof source !== 'object') return '';
  const parts = [];
  const confirmed = rxNum(source.rx_weak_confirmed);
  const unconfirmed = rxNum(source.rx_weak_unconfirmed);
  const needsCheck = rxNum(source.rx_needs_check);
  if (confirmed !== null) parts.push(t('lemah terkonfirmasi {n}', { n: formatNumber(confirmed) }));
  if (unconfirmed !== null) parts.push(t('belum terkonfirmasi {n}', { n: formatNumber(unconfirmed) }));
  if (needsCheck !== null) parts.push(t('perlu cek mapping/konektor {n}', { n: formatNumber(needsCheck) }));
  return parts.join(' • ');
}

// Laporan verifikasi update terakhir untuk Pengaturan. Membaca
// field terstruktur bila backend menyediakannya (verification /
// last_update), selain itu menurunkan status hati-hati dari log
// bahasa biasa /api/update/status. Tidak mengarang hasil: log
// kosong = belum ada laporan. Cap waktu mentah di log (ISO/epoch)
// selalu diubah jadi jam manusiawi WIB; rollback lama di riwayat
// dibedakan dari hasil update terakhir.
export function humanizeUpdateLine(line) {
  return String(line ?? '')
    .replace(/\b\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?(?:Z|[+-]\d{2}:?\d{2})?\b/g,
      (raw) => formatDateTime(raw))
    .replace(/\b(1[6-9]\d{8}|2\d{9})(?:\.\d+)?\b/g,
      (raw) => formatDateTime(new Date(Number(raw) * 1000).toISOString()))
    .replace(/\b(1[6-9]\d{11}|2\d{12})\b/g,
      (raw) => formatDateTime(new Date(Number(raw)).toISOString()))
    .replace(/(?:\/(?:opt|root|usr|var|etc|home|tmp|srv|data)(?:\/[\w.\-~]+)+\/?)/g,
      t('folder aplikasi di server'))
    .replace(/\bDB\b/g, t('data panel'))
    .replace(/\bWAL\b/g, t('catatan sementara data'))
    .replace(/\btrue\b/gi, t('Aktif'))
    .replace(/\bfalse\b/gi, t('Nonaktif'))
    .replace(/\bnull\b/gi, t('belum ada'))
    .replace(/[ \t]{2,}/g, ' ')
    .trim();
}

function updateCheckRows(structured) {
  const rows = [];
  const flag = (value, okText, badText) => {
    if (value === true) rows.push(okText);
    else if (value === false && badText) rows.push(badText);
  };
  if (!structured || typeof structured !== 'object') return rows;
  flag(structured.sha256_ok ?? structured.checksum_ok,
    t('Sidik berkas unduhan (SHA256) cocok'), t('Sidik berkas unduhan (SHA256) tidak cocok'));
  flag(structured.backup_ok ?? structured.backup_done,
    t('Cadangan sebelum update selesai'), t('Cadangan sebelum update belum selesai'));
  flag(structured.health_ok ?? structured.healthy,
    t('Pemeriksaan sehat sesudah update lulus'), t('Pemeriksaan sehat sesudah update belum lulus'));
  flag(structured.data_ok ?? structured.database_ok,
    t('Data panel utuh sesudah update'), t('Data panel belum terverifikasi utuh'));
  flag(structured.rollback ?? structured.rolled_back,
    t('Sudah kembali ke versi lama'), '');
  // Bentuk checks: [{label/name, ok/status, detail}] atau peta nama->bool.
  const checks = structured.checks ?? structured.verifications ?? null;
  const pushCheck = (label, ok, detail) => {
    const name = humanizeUpdateLine(label || '');
    if (!name) return;
    const verdict = ok === true ? t('lulus') : ok === false ? t('belum lulus') : '';
    rows.push([name, verdict, detail ? humanizeUpdateLine(detail) : '']
      .filter(Boolean).join(' — '));
  };
  if (Array.isArray(checks)) {
    for (const check of checks) {
      if (check && typeof check === 'object') {
        const ok = typeof check.ok === 'boolean' ? check.ok
          : /^(ok|pass|lulus|sehat|berhasil)$/i.test(String(check.status || ''))
            ? true
            : /^(fail|gagal|error)$/i.test(String(check.status || '')) ? false : null;
        pushCheck(check.label || check.name || check.title, ok, check.detail || check.message);
      } else if (check) pushCheck(String(check), null, '');
    }
  } else if (checks && typeof checks === 'object') {
    for (const [name, value] of Object.entries(checks)) {
      pushCheck(name.replace(/[_-]+/g, ' '),
        typeof value === 'boolean' ? value : null,
        typeof value === 'string' ? value : '');
    }
  }
  return [...new Set(rows.filter(Boolean))];
}

export function updateVerificationOf(status) {
  if (!status || typeof status !== 'object') return null;
  const structured = status.verification || status.last_update || null;
  const log = Array.isArray(status.log) ? status.log.map(String).filter(Boolean) : [];
  const joined = log.join('\n').toLowerCase();
  let state = 'unknown';
  if (status.updating === true) {
    state = 'updating';
  } else if (structured?.status || structured?.result || structured?.state) {
    const raw = String(structured.status || structured.result || structured.state).toLowerCase();
    state = /rollback|kembali/.test(raw) ? 'rollback'
      : /fail|gagal|error/.test(raw) ? 'failed'
      : /ok|sehat|health|sukses|berhasil/.test(raw) ? 'healthy' : 'unknown';
  } else {
    // Kejadian TERAKHIR di log yang menentukan hasil, bukan rollback
    // lama yang sudah disusul update sehat (audit: riwayat rollback
    // lama terbaca seolah hasil update terakhir).
    for (const line of log) {
      const text = line.toLowerCase();
      if (/rollback|kembali ke versi lama/.test(text)) state = 'rollback';
      else if (/sehat|health.*(ok|berhasil)|update.*(berhasil|selesai)|terpasang/.test(text)) state = 'healthy';
      else if (/gagal|failed|health.*(gagal|fail)/.test(text) && state !== 'rollback') state = 'failed';
    }
  }
  const checks = updateCheckRows(structured);
  if (!structured) {
    if (/sha256.*(cocok|ok|sesuai)/.test(joined)) checks.push(t('Sidik berkas unduhan (SHA256) cocok'));
    if (/backup.*(selesai|ok|berhasil)|cadangan.*(selesai|tersimpan)/.test(joined)) {
      checks.push(t('Cadangan sebelum update selesai'));
    }
    if (/sehat|health.*(ok|berhasil)/.test(joined)) checks.push(t('Pemeriksaan sehat sesudah update lulus'));
  }
  // Versi sebelum -> sesudah dari field terstruktur (termasuk bentuk
  // before/after), atau dari log "v0.3.23 -> v0.3.24" bila ada.
  const versionOf = (value) => {
    if (value && typeof value === 'object') {
      return value.version || value.app_version || null;
    }
    return value || null;
  };
  let versionFrom = versionOf(structured?.version_from ?? structured?.from_version
    ?? structured?.previous_version ?? structured?.before_version ?? structured?.before);
  let versionTo = versionOf(structured?.version_to ?? structured?.to_version
    ?? structured?.new_version ?? structured?.after_version ?? structured?.after)
    || status.current_version || status.version || null;
  if (!versionFrom || !versionTo) {
    const match = joined.match(/v?(\d+\.\d+\.\d+)\s*(?:->|→|ke|menjadi)\s*v?(\d+\.\d+\.\d+)/);
    if (match) {
      versionFrom = versionFrom || match[1];
      versionTo = versionTo || match[2];
    }
  }
  const cleanVersion = (value) => (value ? String(value).trim().replace(/^v/i, '') : null);
  // Riwayat rollback lama: terpisah tegas dari hasil terakhir.
  const historyRaw = structured?.rollback_history ?? structured?.history
    ?? status.rollback_history ?? status.update_history ?? [];
  const history = (Array.isArray(historyRaw) ? historyRaw : [])
    .map((entry) => {
      if (!entry || typeof entry !== 'object') return humanizeUpdateLine(entry);
      const when = entry.at ?? entry.finished_at ?? entry.checked_at ?? entry.time;
      const from = cleanVersion(versionOf(entry.version_from ?? entry.from_version));
      const to = cleanVersion(versionOf(entry.version_to ?? entry.to_version));
      const label = humanizeUpdateLine(entry.message || entry.status || entry.result || t('Kembali ke versi lama (rollback)'));
      return [
        when ? formatDateTime(when) : '',
        from && to ? `v${from} → v${to}` : '',
        label,
      ].filter(Boolean).join(' · ');
    })
    .filter(Boolean)
    .slice(-5);
  return {
    state,
    structured: Boolean(structured),
    versionFrom: cleanVersion(versionFrom),
    versionTo: cleanVersion(versionTo),
    startedAt: structured?.started_at || structured?.begin_at || null,
    checkedAt: structured?.checked_at || structured?.finished_at || structured?.at
      || structured?.completed_at || null,
    message: structured?.message ? humanizeUpdateLine(structured.message) : '',
    checks: [...new Set(checks.filter(Boolean))],
    backupLabel: structured?.backup_label || structured?.backup
      || status.last_backup_label || status.last_backup || null,
    history,
    // Sebelum -> sesudah berdampingan dari field backend
    // verification.before/after (hitungan data inti), status kini,
    // dan riwayat health gagal lama yang BUKAN hasil terakhir.
    before: (structured?.before && typeof structured.before === 'object') ? structured.before : null,
    after: (structured?.after && typeof structured.after === 'object') ? structured.after : null,
    dataIntact: structured?.data_intact ?? null,
    decreased: Array.isArray(structured?.decreased) ? structured.decreased : [],
    detail: structured?.detail ? humanizeUpdateLine(structured.detail) : '',
    source: structured?.source ? humanizeUpdateLine(structured.source) : '',
    statusKini: humanizeUpdateLine(structured?.status_kini || status.status_kini || ''),
    healthFailHistory: structured?.riwayat_health_gagal === true
      || status.riwayat_health_gagal === true,
    healthFailLast: humanizeUpdateLine(
      structured?.health_gagal_terakhir || status.health_gagal_terakhir || ''),
    updating: status.updating === true,
    // Urutan tahap/jam benar: urutkan stabil menurut cap waktu di
    // baris log bila ada; tanpa cap, urutan server dipertahankan.
    log: log.slice(-12)
      .map((line, idx) => {
        const m = line.match(/\d{4}-\d{2}-\d{2}[T ]\d{2}:\d{2}(?::\d{2})?/);
        const ms = m ? Date.parse(m[0].replace(' ', 'T')) : NaN;
        return { line: humanizeUpdateLine(line), idx, ms: Number.isFinite(ms) ? ms : null };
      })
      .sort((a, b) => (a.ms !== null && b.ms !== null ? (a.ms - b.ms) || (a.idx - b.idx) : a.idx - b.idx))
      .map((entry) => entry.line),
  };
}

export function updateVerificationHtml(status) {
  const report = updateVerificationOf(status);
  if (!report || (!report.log.length && !report.structured && !report.backupLabel && !report.history?.length)) {
    return `<div class="update-verify"><h4>${t('Laporan verifikasi update terakhir')}</h4>`
      + `<p class="muted">${t('Belum ada laporan update yang terbaca dari server. Sesudah memasang pembaruan, hasil pemeriksaan sehat/cadangan akan tampil di sini.')}</p></div>`;
  }
  const stateLabel = {
    updating: t('Update sedang berjalan…'),
    healthy: t('Sehat sesudah update'),
    rollback: t('Kembali ke versi lama (rollback)'),
    failed: t('Update terakhir GAGAL — versi lama tetap berjalan'),
    unknown: t('Hasil akhir belum terbaca jelas dari log'),
  }[report.state];
  const rows = [
    report.state === 'failed' && report.versionFrom && report.versionTo
      ? t('Update v{from} → v{to} gagal; versi yang tetap berjalan v{from}',
        { from: report.versionFrom, to: report.versionTo })
      : report.versionFrom && report.versionTo
      ? t('Versi sebelum update v{from} → sesudah update v{to}',
        { from: report.versionFrom, to: report.versionTo })
      : report.versionTo
        ? t('Versi terpasang sekarang v{version}; versi sebelum update belum terbaca dari server',
          { version: report.versionTo })
        : t('Versi sebelum/sesudah update belum terbaca dari server'),
    report.startedAt ? t('Update dimulai {time}', { time: formatDateTime(report.startedAt) }) : '',
    report.checkedAt
      ? t('Selesai diperiksa {time}', { time: formatDateTime(report.checkedAt) })
      : t('Jam selesai update belum terbaca dari server'),
    report.backupLabel
      ? humanizeUpdateLine(report.backupLabel)
      : t('Cadangan update terakhir belum terbaca'),
    ...report.checks,
    report.message || '',
  ].filter(Boolean);
  const countLabels = {
    devices: t('Modem'), olt_onus: t('ONU di OLT'), olts: 'OLT',
    settings: t('Pengaturan'), panel_users: t('Pengguna panel'),
    onu_device_map: t('Mapping manual ONU-modem'), matched_pairs: t('Cocok OLT-ACS'), ambiguous_onu: t('ONU ambigu'), unmatched_onu: t('ONU belum cocok'), mikrotiks: 'MikroTik',
  };
  const countKeys = [...new Set([
    ...Object.keys(report.before || {}), ...Object.keys(report.after || {}),
  ])];
  const beforeAfter = countKeys.length
    ? `<div class="table-wrap"><table class="fit-table update-compare"><thead><tr>`
      + `<th>${t('Data')}</th><th>${t('Sebelum update')}</th><th>${t('Sesudah update')}</th><th>${t('Selisih')}</th></tr></thead><tbody>`
      + countKeys.map((key) => {
        const b = report.before?.[key]; const a = report.after?.[key];
        const bn = b === null || b === undefined ? null : Number(b);
        const an = a === null || a === undefined ? null : Number(a);
        const diff = bn !== null && an !== null && Number.isFinite(bn) && Number.isFinite(an)
          ? an - bn : null;
        return `<tr><td>${esc(countLabels[key] || key.replace(/[_-]+/g, ' '))}</td>`
          + `<td class="mono">${bn === null ? esc(t('belum terbaca')) : esc(formatNumber(bn))}</td>`
          + `<td class="mono">${an === null ? esc(t('belum terbaca')) : esc(formatNumber(an))}</td>`
          + `<td class="mono">${diff === null ? '-' : esc((diff > 0 ? '+' : '') + formatNumber(diff))}</td></tr>`;
      }).join('')
      + `</tbody></table></div>`
      + (report.source ? `<p class="muted">${esc(t('Sumber angka sebelum: {source}.', { source: report.source }))}</p>` : '')
      + (report.dataIntact === true
        ? `<p><strong>${esc(t('Data utuh sesudah update (tidak ada yang berkurang).'))}</strong></p>`
        : report.dataIntact === false
          ? `<p class="text-danger"><strong>${esc(t('Ada data berkurang sesudah update — periksa selisih di atas.'))}</strong></p>`
          : '')
    : '';
  // Baris health gagal yang disusul baris sehat sesudahnya adalah
  // RIWAYAT lama, bukan hasil update terakhir: labeli tegas.
  const lastHealthyIdx = report.log.reduce(
    (acc, line, idx) => (/sehat|berhasil|terpasang/i.test(line) ? idx : acc), -1);
  const logRows = report.log.map((line, idx) => {
    const isOldFail = /health gagal|gagal/i.test(line) && idx < lastHealthyIdx;
    return `<li>${isOldFail ? `<span class="tag tag-warn">${esc(t('Riwayat lama'))}</span> ` : ''}${esc(line)}</li>`;
  }).join('');
  return `<div class="update-verify"><h4>${t('Laporan verifikasi update terakhir')}</h4>`
    + `<p><strong>${esc(stateLabel)}</strong></p>`
    + (report.updating
      ? `<p class="muted" role="status">${esc(t('Update sedang berjalan di server; tahap terakhir ada di catatan di bawah dan halaman ini memeriksa statusnya berkala. Jangan tutup halaman.'))}</p>` : '')
    + (report.statusKini ? `<p>${esc(report.statusKini)}</p>` : '')
    + (rows.length ? `<ul>${rows.map((row) => `<li>${esc(row)}</li>`).join('')}</ul>` : '')
    + beforeAfter
    + (report.healthFailHistory
      ? `<p class="muted">${esc(t('Riwayat health gagal lama (bukan hasil update terakhir)'))}${report.healthFailLast ? `: ${esc(report.healthFailLast)}` : ''}</p>` : '')
    + (report.log.length
      ? `<p class="muted">${t('Catatan update terakhir (urutan tahap/jam)')}:</p><ol>${logRows}</ol>`
      : '')
    + (report.history?.length
      ? `<p class="muted">${t('Riwayat rollback lama (bukan hasil update terakhir)')}:</p>`
        + `<ul>${report.history.map((line) => `<li>${esc(line)}</li>`).join('')}</ul>`
      : '')
    + `</div>`;
}
