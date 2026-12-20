import { parseServerDate, t } from './i18n.js?v=0.3.5';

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
  // Bulatkan ke menit terdekat untuk tampilan jam:menit agar periode
  // 05.59-06.05 terbaca 6 menit (bukan 5) dan 05.49-05.59 terbaca 10.
  const raw = Number(seconds) || 0;
  const total = raw >= 60 ? Math.round(raw / 60) * 60 : Math.floor(raw);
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

export function rxMeter(rx, thresholds = null) {
  if (rx == null) return `<span class="tag tag-warn">${t('N/A')}</span>`;

  const alarm = thresholds?.alarm ?? -27;
  const good = thresholds?.good ?? -24;
  const percent = Math.max(6, Math.min(100, Math.round(((rx + 33) / 21) * 100)));
  const level = rx <= alarm ? 'critical' : rx <= good ? 'warning' : 'good';

  return `
    <div class="rx-meter ${level}">
      <div class="rx-top">${Number(rx).toFixed(2)} dBm</div>
      <div class="rx-track">
        <div class="rx-fill" style="width:${percent}%"></div>
      </div>
    </div>`;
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
