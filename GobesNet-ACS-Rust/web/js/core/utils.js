import { formatNumber, localeCode, parseServerDate, t } from './i18n.js?v=0.3.21';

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
  if (rx == null) return `<span class="tag tag-warn">${t('N/A')}</span>`;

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
  // Label server dipakai apa adanya, kecuali bocoran placeholder/mentah.
  if (fromServer && !/undefined|null|NaN|\{[a-zA-Z_]/.test(fromServer)) return fromServer;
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
    manual: t('mapping manual'),
    mac: 'MAC',
    serial: t('nomor seri'),
    serial_number: t('nomor seri'),
    name: t('nama'),
    pppoe: 'PPPoE',
    pppoe_username: 'PPPoE',
  };
  return known[raw.toLowerCase()] || raw;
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
  const modemLine = matched === false && unmatched === 'modem'
    ? rxMissingLine(t('Modem'), t('belum cocok'))
    : rxSourceLine(t('Modem'), compare.modem_rx, compare.modem_at,
        compare.modem_stale, compare.modem_age_secs,
        compare.modem_weak, compare.modem_critical);
  const oltLine = matched === false && unmatched !== 'modem'
    ? rxMissingLine('OLT', t('belum cocok'))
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
  if (basis) notes.push(t('cocok lewat {basis}', { basis }));
  if (full && compare.olt_name) {
    notes.push(compare.pon_port
      ? `${compare.olt_name} · PON ${compare.pon_port}`
      : String(compare.olt_name));
  }

  const title = [t('Jam data dalam WIB'), ...notes].join(' • ');
  const noteLine = full && notes.length
    ? `<span class="rx-line rx-note">${esc(notes.join(' • '))}</span>` : '';
  return `<span class="rx-compare${full ? ' is-full' : ''}" title="${esc(title)}">${modemLine}${oltLine}${diffLine}${noteLine}${showPill ? rxComparePillHtml(compare) : ''}</span>`;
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
