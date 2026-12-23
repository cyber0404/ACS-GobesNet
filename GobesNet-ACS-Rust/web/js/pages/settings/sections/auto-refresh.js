import { esc } from '../../../core/utils.js?v=0.3.23';
import { icon } from '../../../core/icons.js?v=0.3.23';
import { t } from '../../../core/i18n.js?v=0.3.23';

const REFRESH_MODULES = [
  ['wan', t('<strong>WAN & optik</strong> (RX/TX, suhu, PPPoE, IP)')],
  ['wlan', t('<strong>WiFi / WLAN</strong> (SSID, security, client WiFi)')],
  ['lan', t('<strong>LAN & port Ethernet</strong> (DHCP, LAN 1-4)')],
  ['hosts', t('<strong>Host / client LAN</strong> (daftar perangkat)')],
  ['device_info', t('<strong>Device info</strong> (uptime, firmware, CPU/mem)')],
  ['user', t('<strong>Akun web GUI</strong> (auto-skip jika tidak ada)')],
];

const INTERVAL_PRESETS = [
  [60, t('1 menit')],
  [180, t('3 menit')],
  [300, t('5 menit')],
  [600, t('10 menit')],
];

export function renderAutoRefreshSection(settings) {
  const activeModules = new Set(
    (settings.auto_refresh_modules || 'wan,wlan,lan,hosts')
      .split(',')
      .map((item) => item.trim())
      .filter(Boolean)
  );
  const autoRefreshOn = settings.auto_refresh_enabled !== 'false';
  const rawInterval = settings.periodic_inform_interval;
  const parsedInterval = Number(rawInterval);
  const intervalKnown = rawInterval !== undefined && rawInterval !== null
    && String(rawInterval).trim() !== '' && Number.isInteger(parsedInterval)
    && parsedInterval >= 30 && parsedInterval <= 86400;
  const intervalValue = intervalKnown ? parsedInterval : 60;

  return `
    <section class="panel settings-span-7">
      <div class="panel-head">
        <div>
          <h2>${t('Cek ulang otomatis & laporan berkala modem')}</h2>
          <p>${t('Atur data yang ditarik setiap modem melapor berkala ke ACS.')}</p>
        </div>
        <span class="tag ${autoRefreshOn ? 'tag-on' : 'tag-warn'}">
          ${autoRefreshOn ? t('Cek ulang otomatis aktif') : t('Cek ulang otomatis nonaktif')}
        </span>
      </div>

      <div class="panel-body">
        <div class="form-grid mb-12">
          <div class="field">
            <label for="s_ar_enabled">${t('Status cek ulang otomatis saat modem melapor')}</label>
            <select id="s_ar_enabled">
              <option value="true" ${autoRefreshOn ? 'selected' : ''}>${t('Aktif (tarik data otomatis)')}</option>
              <option value="false" ${!autoRefreshOn ? 'selected' : ''}>${t('Nonaktif (hanya muat ulang manual)')}</option>
            </select>
          </div>
          <div class="field">
            <label for="s_inform_int">${t('Jeda laporan berkala modem (detik)')}</label>
            <div class="row-wrap">
              <input
                id="s_inform_int"
                class="mono input-compact"
                type="number"
                min="30"
                max="86400"
                value="${intervalValue}">
              ${INTERVAL_PRESETS.map(([seconds, label]) => `
                <button
                  type="button"
                  class="btn btn-ghost btn-sm"
                  data-action="set-inform-interval"
                  data-seconds="${seconds}">${label}</button>`).join('')}
            </div>
          </div>
        </div>

        <p class="field-hint">${intervalKnown
          ? t('Modem melapor tiap {n} detik. Template laporan berkala di menu ACS mengikuti angka ini.', { n: intervalValue })
          : t('Nilai tersimpan kosong/tidak valid, jadi ditampilkan bawaan 60 detik. Klik Simpan untuk menetapkannya; template ACS memakai 60 detik sampai tersimpan.')}</p>
        <div class="form-grid mb-12"><div class="field">
          <label for="s_refresh_jitter">${t('Geser acak jadwal cek ulang (detik)')}</label>
          <input id="s_refresh_jitter" class="mono" type="number" min="0" max="900" value="${esc(settings.refresh_jitter_secs || '120')}">
          <p class="field-hint">${t('Cek rutin tiap modem digeser acak tetap 0 sampai nilai ini, biar tidak menumpuk bersamaan.')}</p>
        </div></div>
        <div class="mb-12">
          <span class="section-label">${t('Data yang dicek ulang otomatis')}</span>
          <div class="check-grid">
            ${REFRESH_MODULES.map(([value, label]) => `
              <label class="check-option">
                <input type="checkbox" class="ar-mod" value="${value}" ${activeModules.has(value) ? 'checked' : ''}>
                <span>${label}</span>
              </label>`).join('')}
          </div>
        </div>

        <div class="check-grid mb-12">
          <label class="check-option">
            <input type="checkbox" id="s_cr_sync" ${settings.auto_cr_sync_enabled !== 'false' ? 'checked' : ''}>
            <span>${t('<strong>Auto-sync ConnectionRequest</strong> (timpa modem ke kredensial di bawah saat Inform)')}</span>
          </label>
          <label class="check-option">
            <input type="checkbox" id="s_ntp_enabled" ${settings.auto_ntp_enabled === 'true' ? 'checked' : ''}>
            <span>${t('<strong>Auto-set NTP</strong>')}</span>
            <input
              id="s_ntp_srv"
              class="mono input-inline"
              value="${esc(settings.auto_ntp_server || 'id.pool.ntp.org')}">
          </label>
        </div>

        <div class="subpanel settings-subpanel">
          <div class="panel-subtitle">${t('Nama pengguna & kata sandi panggilan modem (semua modem)')}</div>
          <div class="form-grid">
            <div class="field">
              <label for="s_cr_user">${t('Nama pengguna panggilan modem')}</label>
              <input id="s_cr_user" class="mono" placeholder="acs" value="${esc(settings.cr_username || 'acs')}">
            </div>
            <div class="field">
              <label for="s_cr_pass">${t('Kata sandi panggilan modem')}</label>
              <input id="s_cr_pass" class="mono" type="password" autocomplete="new-password" placeholder="••••••••" value="">
            </div>
          </div>
          <p class="field-hint">
            ${t('Jika modem sudah punya nama pengguna/kata sandi panggilan sendiri, isi di sini lalu hapus centang samakan otomatis agar pengaturan modem tidak ditimpa.')}
          </p>
        </div>

        <div class="settings-actions">
          <div class="row-wrap">
            <button type="button" class="btn btn-sm" data-action="save-settings">
              ${icon('save', 'icon-sm')} ${t('Simpan pengaturan cek ulang otomatis')}
            </button>
            <button type="button" class="btn btn-ghost btn-sm" data-action="apply-inform-interval-all" data-target="online">
              ${t('Terapkan jeda laporan ke modem online')}
            </button>
            <button type="button" class="btn btn-ghost btn-sm" data-action="apply-inform-interval-all" data-target="all">
              ${t('Terapkan ke semua modem')}
            </button>
          </div>
        </div>
        <div id="informBulkRes" class="result-text"></div>
      </div>
    </section>`;
}
