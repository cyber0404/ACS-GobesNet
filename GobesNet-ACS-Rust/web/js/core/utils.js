import { formatDateTime, formatNumber, localeCode, parseServerDate, t } from './i18n.js?v=0.3.24';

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
    device.name, device.display_name, device.odp_name,
    device.pppoe_ip, device.ip_address, device.vendor_profile,
    device.tags,
  ];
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
  const primary = ssids.find((s) => s.active === true) || ssids[0];
  return {
    primary: primary.name,
    others: ssids.length - 1,
    all: ssids.map((s) => s.name),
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
  if (stale === true) bits.push(age ? t('basi • umur {age}', { age }) : t('basi'));
  const when = bits.length ? ` <span class="rx-when">• ${esc(bits.join(' • '))}</span>` : '';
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

function rxBasisText(basis) {
  const raw = String(basis || '').trim();
  if (!raw) return '';
  const known = {
    manual: t('cocok dari mapping manual'),
    mac_serial: t('cocok dari MAC/serial'),
    mac: t('cocok dari MAC'),
    serial: t('cocok dari nomor seri'),
    serial_number: t('cocok dari nomor seri'),
    name: t('cocok dari nama'),
    pppoe: t('cocok dari akun internet (PPPoE)'),
    pppoe_username: t('cocok dari akun internet (PPPoE)'),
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
    ? rxMissingLine('OLT', unmatchedText)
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
  const basis = matched === true ? rxBasisText(compare.match_basis) : '';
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

  const title = [t('Jam data dalam WIB'), ...notes, ...visibleNotes].join(' • ');
  const noteParts = full ? [...notes, ...visibleNotes.filter((n) => !notes.includes(n))]
    : visibleNotes;
  const noteLine = noteParts.length
    ? `<span class="rx-line rx-note">${esc([...new Set(noteParts)].join(' • '))}</span>` : '';
  return `<span class="rx-compare${full ? ' is-full' : ''}" title="${esc(title)}">${modemLine}${oltLine}${diffLine}${noteLine}${showPill ? rxComparePillHtml(compare) : ''}</span>`;
}

// ---------- Kesegaran snapshot satu definisi ----------
// Dasbor, Pusat Kendali, Mode TV, dan Cindy wajib memakai ambang dan
// kata yang sama: Segar bila umur data server <= 90 detik, Basi bila
// lewat, belum diketahui bila jam data tidak terbaca/jauh di depan.
// Jam yang ditampilkan selalu jam snapshot server (generated_at /
// snapshot_at), bukan jam browser membuka halaman.
export const SNAPSHOT_FRESH_MAX_SECS = 90;

export function snapshotMsOf(value) {
  if (typeof value === 'number' && Number.isFinite(value) && value > 0) {
    return value < 1e11 ? value * 1000 : value;
  }
  const date = parseServerDate(value);
  return date ? date.getTime() : null;
}

export function snapshotFreshness(value, now = Date.now()) {
  const ms = snapshotMsOf(value);
  if (ms === null) return { status: 'unknown', ageSecs: null, ms: null };
  const diffMs = now - ms;
  if (diffMs < -SNAPSHOT_FRESH_MAX_SECS * 1000) {
    return { status: 'unknown', ageSecs: null, ms };
  }
  const ageSecs = Math.max(0, Math.floor(diffMs / 1000));
  return {
    status: ageSecs <= SNAPSHOT_FRESH_MAX_SECS ? 'fresh' : 'stale',
    ageSecs,
    ms,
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
  return `<span class="snapshot-stamp is-${info.status}" data-snapshot-stamp>`
    + `<strong>● ${esc(snapshotStampText(value))}</strong>`
    + ` <span class="snapshot-stamp-mode">${esc(mode)}</span></span>`;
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
// kosong = belum ada laporan.
export function updateVerificationOf(status) {
  if (!status || typeof status !== 'object') return null;
  const structured = status.verification || status.last_update || null;
  const log = Array.isArray(status.log) ? status.log.map(String).filter(Boolean) : [];
  const joined = log.join('\n').toLowerCase();
  let state = 'unknown';
  if (structured?.status) {
    const raw = String(structured.status).toLowerCase();
    state = /rollback|kembali/.test(raw) ? 'rollback'
      : /fail|gagal|error/.test(raw) ? 'failed'
      : /ok|sehat|health|sukses|berhasil/.test(raw) ? 'healthy' : 'unknown';
  } else if (/rollback|kembali ke versi lama/.test(joined)) state = 'rollback';
  else if (/gagal|failed|health.*(gagal|fail)/.test(joined)) state = 'failed';
  else if (/sehat|health.*(ok|berhasil)|update.*(berhasil|selesai)|terpasang/.test(joined)) state = 'healthy';
  const checks = [];
  const flag = (value, okText, badText) => {
    if (value === true) checks.push(okText);
    else if (value === false) checks.push(badText);
  };
  if (structured) {
    flag(structured.sha256_ok ?? structured.checksum_ok,
      t('Sidik berkas unduhan (SHA256) cocok'), t('Sidik berkas unduhan (SHA256) tidak cocok'));
    flag(structured.backup_ok, t('Cadangan sebelum update selesai'), t('Cadangan sebelum update belum selesai'));
    flag(structured.health_ok, t('Pemeriksaan sehat sesudah update lulus'), t('Pemeriksaan sehat sesudah update belum lulus'));
    flag(structured.rollback, t('Sudah kembali ke versi lama'), '');
  } else {
    if (/sha256.*(cocok|ok|sesuai)/.test(joined)) checks.push(t('Sidik berkas unduhan (SHA256) cocok'));
    if (/backup.*(selesai|ok|berhasil)|cadangan.*(selesai|tersimpan)/.test(joined)) {
      checks.push(t('Cadangan sebelum update selesai'));
    }
    if (/sehat|health.*(ok|berhasil)/.test(joined)) checks.push(t('Pemeriksaan sehat sesudah update lulus'));
  }
  return {
    state,
    structured: Boolean(structured),
    versionFrom: structured?.version_from || structured?.from_version || null,
    versionTo: structured?.version_to || structured?.to_version || status.current_version || null,
    checkedAt: structured?.checked_at || structured?.finished_at || structured?.at || null,
    message: structured?.message ? String(structured.message) : '',
    checks: checks.filter(Boolean),
    backupLabel: status.last_backup_label || status.last_backup || null,
    log: log.slice(-8),
  };
}

export function updateVerificationHtml(status) {
  const report = updateVerificationOf(status);
  if (!report || (!report.log.length && !report.structured && !report.backupLabel)) {
    return `<div class="update-verify"><h4>${t('Laporan verifikasi update terakhir')}</h4>`
      + `<p class="muted">${t('Belum ada laporan update yang terbaca dari server. Sesudah memasang pembaruan, hasil pemeriksaan sehat/cadangan akan tampil di sini.')}</p></div>`;
  }
  const stateLabel = {
    healthy: t('Sehat sesudah update'),
    rollback: t('Kembali ke versi lama (rollback)'),
    failed: t('Update terakhir bermasalah'),
    unknown: t('Hasil akhir belum terbaca jelas dari log'),
  }[report.state];
  const cleanLine = (line) => String(line)
    .replace(/(?:\/[\w.@-]+)+\/?/g, t('[lokasi di server]'))
    .replace(/\bDB\b/g, t('data panel'))
    .replace(/\bWAL\b/g, t('catatan sementara data'));
  const rows = [
    report.versionTo ? t('Versi terpasang sekarang v{version}', { version: report.versionTo }) : '',
    report.versionFrom ? t('Dari versi v{version}', { version: report.versionFrom }) : '',
    report.checkedAt ? t('Diperiksa {time}', { time: formatDateTime(report.checkedAt) }) : '',
    report.backupLabel ? cleanLine(report.backupLabel) : t('Cadangan update terakhir belum terbaca'),
    ...report.checks,
    report.message ? cleanLine(report.message) : '',
  ].filter(Boolean);
  return `<div class="update-verify"><h4>${t('Laporan verifikasi update terakhir')}</h4>`
    + `<p><strong>${esc(stateLabel)}</strong></p>`
    + (rows.length ? `<ul>${rows.map((row) => `<li>${esc(row)}</li>`).join('')}</ul>` : '')
    + (report.log.length
      ? `<p class="muted">${t('Catatan update terakhir')}:</p><ul>${report.log.map((line) => `<li>${esc(cleanLine(line))}</li>`).join('')}</ul>`
      : '')
    + `</div>`;
}
