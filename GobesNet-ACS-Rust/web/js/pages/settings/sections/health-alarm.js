import { esc, liveAgeHtml, queueLabelText } from '../../../core/utils.js?v=0.3.37';
import { icon } from '../../../core/icons.js?v=0.3.37';
import { formatDateTime, formatNumber, t } from '../../../core/i18n.js?v=0.3.37';

export function renderHealthAlarmSection(settings, healthResp) {
  const h = healthResp?.health || {};
  // Backup Telegram hanya benar-benar aktif bila token bot DAN chat ID
  // sudah tersimpan; label "Aktif" saat keduanya kosong menyesatkan.
  const tgEnabled = settings.telegram_backup_enabled !== 'false';
  const tgTokenSet = settings.telegram_backup_token_set === 'true';
  const tgChatSet = settings.telegram_backup_chat_id_set === 'true';
  const tgReady = tgTokenSet && tgChatSet;
  const tgWaiting = tgEnabled && !tgReady;
  const fmtBytes = (n) => n >= 1048576 ? formatNumber(n / 1048576, 1) + ' MB' : formatNumber(Math.round((n || 0) / 1024)) + ' KB';
  const uptime = healthResp?.uptime_secs || 0;
  const uptimeText = uptime >= 86400 ? `${Math.floor(uptime / 86400)} hari ${Math.floor(uptime % 86400 / 3600)} jam`
    : uptime >= 3600 ? `${Math.floor(uptime / 3600)} jam ${Math.floor(uptime % 3600 / 60)} menit` : `${Math.floor(uptime / 60)} menit`;
  return `
    <section class="panel settings-span-12">
      <div class="panel-head"><div><h2>${t('Kesehatan ACS, alarm & backup')}</h2>
      <p>${t('Versi {version} · aktif {uptime} · data panel {db} · catatan sementara {wal} · inform terakhir {last}', { version: healthResp?.version || '-', uptime: uptimeText, db: fmtBytes(h.db_bytes), wal: fmtBytes(h.wal_bytes), last: h.last_inform ? formatDateTime(h.last_inform) : '-' })}${h.last_inform ? ` (${liveAgeHtml(h.last_inform, 'age')})` : ''}</p></div>
      <span class="tag ${settings.alarm_webhook_enabled === 'true' ? 'tag-on' : 'tag-warn'}">${settings.alarm_webhook_enabled === 'true' ? t('Alarm aktif') : t('Alarm nonaktif')}</span></div>
      <div class="panel-body">
        <div class="health-grid mb-12">
          <span>${t('Online / belum melapor / offline')} <strong>${h.online_devices || 0} / ${h.belum_melapor_devices ?? h.belum_melapor_sejak_restart ?? '-'} / ${h.offline_devices || 0}</strong></span>
          <span>${t('Antrean tugas')} <strong>${esc(queueLabelText(h))}</strong></span>
          <span>${t('Gangguan')} <strong>${h.total_faults || 0}</strong></span>
          <span>${t('Serial duplikat')} <strong>${h.duplicate_serial_groups || 0}</strong></span>
          <span>${t('RX memburuk 24 jam')} <strong>${h.rx_worsening_24h || 0}</strong></span>
          <span>${t('Versi firmware semua modem (tanpa kelompok model)')} <strong>${esc((h.firmware_inventory || []).slice(0, 3).map((f) => `${f.name || '-'} (${f.count || 0})`).join(' · ') || '-')}</strong></span>
        </div>
        <div class="form-grid">
          <div class="field"><label for="s_alarm_enabled">${t('Alarm ke alamat luar bila modem offline / RX kritis')}</label>
            <select id="s_alarm_enabled"><option value="false" ${settings.alarm_webhook_enabled !== 'true' ? 'selected' : ''}>${t('Nonaktif')}</option><option value="true" ${settings.alarm_webhook_enabled === 'true' ? 'selected' : ''}>${t('Aktif')}</option></select></div>
          <div class="field"><label for="s_alarm_url">${t('Alamat penerima alarm (URL)')}</label><input id="s_alarm_url" class="mono" placeholder="https://…" value="${esc(settings.alarm_webhook_url || '')}"></div>
          <div class="field"><label for="s_alarm_secret">${t('Kata sandi alarm (dikirim sebagai tanda pengenal)')}</label><input id="s_alarm_secret" class="mono" type="password" autocomplete="new-password" placeholder="••••••••" value=""></div>
          <div class="field"><label for="s_alarm_cooldown">${t('Jeda anti-spam alarm per modem (detik)')}</label><input id="s_alarm_cooldown" class="mono" type="number" min="300" max="86400" value="${esc(settings.alarm_webhook_cooldown_secs || '3600')}"></div>
          <div class="field"><label for="s_tg_backup_enabled">${t('Backup database ke Telegram (harian)')}</label>
            <select id="s_tg_backup_enabled" data-change="telegram-backup-fields"><option value="true" ${tgEnabled ? 'selected' : ''}>${tgWaiting ? t('Menunggu token bot + chat ID') : t('Aktif')}</option><option value="false" ${!tgEnabled ? 'selected' : ''}>${t('Nonaktif')}</option></select></div>
          <div class="field"><label for="s_tg_backup_time">${t('Jam backup Telegram (WIB)')}</label><input id="s_tg_backup_time" class="mono" type="time" value="${esc(settings.telegram_backup_time || '00:00')}"></div>
          <div class="field"><label for="s_tg_backup_token">${t('Token bot Telegram')}</label><input id="s_tg_backup_token" class="mono" type="password" autocomplete="new-password" data-input="telegram-backup-fields" data-stored="${tgTokenSet}" placeholder="${tgTokenSet ? t('Sudah tersimpan — kosongkan bila tidak diganti') : t('Isi token dari BotFather')}" value=""></div>
          <div class="field"><label for="s_tg_backup_chat">${t('Chat ID Telegram admin')}</label><input id="s_tg_backup_chat" class="mono" type="password" autocomplete="new-password" data-input="telegram-backup-fields" data-stored="${tgChatSet}" placeholder="${tgChatSet ? t('Sudah tersimpan — kosongkan bila tidak diganti') : t('Contoh: -1001234567890')}" value=""></div>
          <div class="field"><label for="s_report_auto">${t('Ekspor laporan CSV terjadwal harian')}</label>
            <select id="s_report_auto"><option value="false" ${settings.report_auto_enabled !== 'true' ? 'selected' : ''}>${t('Nonaktif')}</option><option value="true" ${settings.report_auto_enabled === 'true' ? 'selected' : ''}>${t('Aktif')}</option></select></div>
          <div class="field"><label for="s_report_retention">${t('Retensi laporan (hari)')}</label><input id="s_report_retention" class="mono" type="number" min="1" max="365" value="${esc(settings.report_retention_days || '30')}"></div>
        </div>
        <p class="field-hint">${t('Backup dikompres lalu dikirim ke Telegram tiap hari jam {time} WIB; berkas besar dipecah otomatis. Sesudah Telegram terverifikasi, backup lokal lama dirotasi ketat agar disk tidak penuh. Token/chat kosong berarti yang lama dipertahankan dan tidak pernah ditampilkan.', { time: settings.telegram_backup_time || '00:00' })}</p>
        <p class="field-hint"><strong>${t('Status backup Telegram:')}</strong> <span id="tgBackupStatus">${esc(tgWaiting ? t('Menunggu token bot + chat ID') : (settings.telegram_backup_status_label || '-'))}</span> · ${esc(settings.telegram_backup_disk_free_label || '')}${settings.telegram_backup_last_file ? ` · ${t('berkas terakhir')} ${esc(settings.telegram_backup_last_file)}` : ''}</p>
        <div class="settings-actions"><div class="row-wrap">
          <button type="button" class="btn btn-sm" data-action="save-settings">${icon('save', 'icon-sm')} ${t('Simpan alarm & backup')}</button>
          <button type="button" class="btn btn-ghost btn-sm" data-action="test-alarm-webhook">${t('Tes kirim alarm')}</button>
          <button type="button" class="btn btn-ghost btn-sm" id="tgBackupTestBtn" data-action="test-telegram-backup" ${tgEnabled && tgReady ? '' : 'disabled'} title="${tgEnabled && tgReady ? '' : t('Isi token bot + chat ID dulu, lalu simpan')}">${t('Tes kirim backup Telegram')}</button>
          <a class="btn btn-ghost btn-sm" href="/api/report.csv" download>${t('Laporan harian CSV')}</a>
        </div></div>
        <div id="alarmTestRes" class="result-text"></div><div id="telegramBackupRes" class="result-text"></div>
      </div>
    </section>`;
}
