import { formatNumber, parseServerDate, t } from './i18n.js?v=0.3.18';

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
