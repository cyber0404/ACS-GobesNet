import { api } from '../../core/api.js?v=0.2.7';
import { icon } from '../../core/icons.js?v=0.2.7';
import { formatDateTime, t } from '../../core/i18n.js?v=0.2.7';
import { renderAutoRefreshSection } from './sections/auto-refresh.js?v=0.2.7';
import { renderOpticalThresholdsSection } from './sections/optical-thresholds.js?v=0.2.7';
import { renderBrandingSection } from './sections/branding.js?v=0.2.7';
import { renderSecurityAuthSection } from './sections/security-auth.js?v=0.2.7';
import { renderBulkAcsSection } from './sections/bulk-acs.js?v=0.2.7';
import { renderBulkAccountSection } from './sections/bulk-account.js?v=0.2.7';
import { renderHealthAlarmSection } from './sections/health-alarm.js?v=0.2.7';
import { renderVendorProfilesSection } from './sections/vendor-profiles.js?v=0.2.7';
import { esc } from '../../core/utils.js?v=0.2.7';

const SETTINGS_TABS = [
  ['umum', 'refresh', t('Umum'), t('Cek ulang otomatis & batas sinyal')],
  ['identitas', 'edit', t('Identitas'), t('Nama, logo & login admin')],
  ['keamanan', 'key', t('Keamanan'), t('Kata sandi jalur modem & aplikasi')],
  ['massal', 'zap', t('Aksi banyak modem'), t('Ubah banyak modem sekaligus')],
  ['vendor', 'list', t('Merek modem'), t('Profil tiap merek modem')],
  ['data', 'download', t('Data & riwayat aksi'), t('Cadangan data, unduh CSV & riwayat aksi')],
  ['user', 'key', t('Pengguna & peran'), t('Admin, teknisi, hanya lihat')],
];

function activeTabFromSession() {
  try {
    const saved = sessionStorage.getItem('rustacs.settings.tab');
    if (SETTINGS_TABS.some(([id]) => id === saved)) return saved;
  } catch (_) {}
  return 'umum';
}

function renderTabPanel(id, activeTab, content) {
  const active = id === activeTab;
  return `
    <div
      class="settings-tab-panel ${active ? 'active' : ''}"
      data-settings-panel="${id}"
      role="tabpanel"
      ${active ? '' : 'hidden'}>
      <div class="settings-layout">${content}</div>
    </div>`;
}

export async function renderSettings(view) {
  const [settings, profiles, audit, health, users, deleted] = await Promise.all([
    api('/api/settings'),
    api('/api/profiles'),
    api('/api/audit-log?page=1&limit=20').catch(() => ({ items: [] })),
    api('/api/system-health').catch(() => null),
    api('/api/users').catch(() => ({ items: [], main_admin: 'admin' })),
    api('/api/devices/deleted').catch(() => ({ items: [] })),
  ]);

  const activeTab = activeTabFromSession();
  const autoRefreshOn = settings.auto_refresh_enabled !== 'false';
  const authOn = settings.auth_enabled === 'true';
  const nbiOn = settings.nbi_auth_enabled === 'true';
  const cwmpOn = settings.cwmp_auth_enabled === 'true';

  view.innerHTML = `
    <div class="page settings-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Pengaturan')}</h1>
          <p>${t('Pengaturan panel ini. Pilih bagian di daftar, ubah, lalu simpan.')}</p>
        </div>
        <div class="settings-header-tags">
          <span class="tag ${autoRefreshOn ? 'tag-on' : 'tag-warn'}">${autoRefreshOn ? t('Cek ulang otomatis aktif') : t('Cek ulang otomatis mati')}</span>
          <span class="tag ${authOn ? 'tag-on' : 'tag-warn'}">${authOn ? t('Login admin wajib') : t('Login admin mati')}</span>
          <span class="tag ${nbiOn ? 'tag-on' : 'tag-warn'}">${nbiOn ? t('NBI terkunci kata sandi') : t('NBI terbuka tanpa kata sandi')}</span>
          <span class="tag ${cwmpOn ? 'tag-on' : 'tag-warn'}">${cwmpOn ? t('CWMP terkunci kata sandi') : t('CWMP terbuka tanpa kata sandi')}</span>
        </div>
      </header>
      <p class="page-help">${t('Cara pakai: pilih bagian di daftar, ubah yang perlu, lalu klik tombol Simpan di bagian itu. Perubahan belum berlaku sebelum disimpan.')}</p>

      <div class="settings-shell">
        <nav class="settings-nav" role="tablist" aria-label="${t('Bagian pengaturan')}">
          ${SETTINGS_TABS.map(([id, iconName, label, desc]) => {
            const active = id === activeTab;
            return `
              <button
                type="button"
                class="settings-nav-item ${active ? 'active' : ''}"
                data-action="set-settings-tab"
                data-settings-tab="${id}"
                role="tab"
                aria-selected="${active}">
                <span class="settings-nav-icon">${icon(iconName, 'icon-sm')}</span>
                <span class="settings-nav-copy">
                  <strong>${label}</strong>
                  <small>${desc}</small>
                </span>
              </button>`;
          }).join('')}
        </nav>

        <div class="settings-content">
          ${renderTabPanel('umum', activeTab, `
            ${renderAutoRefreshSection(settings)}
            ${renderOpticalThresholdsSection(settings)}
            ${renderHealthAlarmSection(settings, health)}
            <section class="panel settings-span-12"><div class="panel-head"><div>
              <h2>${t('SmartOLT (multi-OLT)')}</h2>
              <p>${t('OLT diatur di menu SmartOLT, bukan di sini. Klik tombol di bawah untuk membukanya; pengaturan lama sudah pindah otomatis, tidak ada yang hilang.')}</p></div></div>
              <div class="panel-body">
              <div class="settings-actions"><button type="button" class="btn btn-sm" data-action="go" data-page="olt">${t('Buka menu SmartOLT')}</button></div>
              </div></section>
          `)}
          ${renderTabPanel('identitas', activeTab, renderBrandingSection(settings))}
          ${renderTabPanel('keamanan', activeTab, renderSecurityAuthSection(settings))}
          ${renderTabPanel('massal', activeTab, `
            <section class="panel settings-span-12"><div class="panel-head"><div><h2>${t('Lihat modem yang kena aksi massal')}</h2><p>${t('Lihat jumlah dan contoh modem sebelum aksi massal dijalankan.')}</p></div></div>
            <div class="panel-body"><div class="row-wrap"><select id="bulkPreviewTarget" class="input-compact"><option value="online">${t('Online saja')}</option><option value="all">${t('Semua perangkat')}</option></select>
            <button type="button" class="btn btn-ghost btn-sm" data-action="bulk-preview">${t('Lihat dulu modemnya')}</button></div><div id="bulkPreviewRes" class="result-text"></div></div></section>

            ${renderBulkAcsSection(settings, profiles)}
            ${renderBulkAccountSection(settings, profiles)}
          `)}
          ${renderTabPanel('vendor', activeTab, renderVendorProfilesSection(profiles))}
          ${renderTabPanel('data', activeTab, `            <section class="panel settings-span-12 settings-data-audit">
              <h2>${t('Cadangan data & riwayat aksi')}</h2>
              <p>${t('Unduh cadangan seluruh data dan lihat riwayat aksi admin terakhir. Cadangan berisi data modem, simpan di tempat aman.')}</p>
              <div class="settings-data-actions"><a class="btn btn-ghost btn-sm" href="/api/backup.db" download>${t('Unduh cadangan data (DB)')}</a><a class="btn btn-ghost btn-sm" href="/api/devices/export.csv" download>${t('Unduh daftar semua modem (CSV)')}</a></div>
              ${(deleted.items || []).length ? `<h3>${t('Perangkat terhapus (tidak didaftarkan lagi)')}</h3><div class="table-wrap"><table class="fit-table"><thead><tr><th>ID</th><th>${t('Dihapus')}</th><th></th></tr></thead><tbody>${deleted.items.map((d) => `<tr><td class="mono">${esc(d.id)}</td><td class="mono">${esc(formatDateTime(d.deleted_at))}</td><td><button type="button" class="btn btn-ghost btn-sm" data-action="restore-deleted-device" data-id="${esc(d.id)}">${t('Pulihkan pendaftaran')}</button></td></tr>`).join('')}</tbody></table></div>` : ''}
              ${(audit.items || []).length ? `<div class="table-wrap settings-audit-table"><table class="fit-table"><thead><tr><th>${t('Waktu')}</th><th>${t('Aktor')}</th><th>${t('Peran')}</th><th>${t('Aksi')}</th><th>${t('Target')}</th><th>${t('Detail')}</th></tr></thead><tbody>${audit.items.map((a) => `<tr><td class="mono">${esc(formatDateTime(a.created_at))}</td><td>${esc(a.actor || 'admin')}</td><td>${esc(a.role || 'admin')}</td><td>${esc(a.action)}</td><td class="mono">${esc(a.target || '-')}</td><td>${esc(a.detail || '-')}</td></tr>`).join('')}</tbody></table></div>` : `<p class="muted">${t('Belum ada log audit.')}</p>`}
            </section>
          `)}
          ${renderTabPanel('user', activeTab, `
            <section class="panel settings-span-12"><div class="panel-head"><div>
              <h2>${t('Pengguna & peran panel')}</h2>
              <p>${t('Admin utama')} <strong>${esc(users.main_admin || 'admin')}</strong> ${t('dari Identitas tetap penuh. Teknisi: lihat detail, ganti password WiFi, summon/refresh, reboot, catatan/ODP, polling OLT. Viewer: hanya lihat. Password pengguna tambahan tersimpan hash aman dan tidak ditampilkan.')}</p></div></div>
              <div class="panel-body">
                <div class="form-grid mb-12">
                  <div class="field"><label for="u_username">${t('Nama pengguna')}</label><input id="u_username" class="mono" autocomplete="off"></div>
                  <div class="field"><label for="u_role">${t('Peran')}</label><select id="u_role"><option value="teknisi">${t('Teknisi')}</option><option value="viewer">${t('Hanya lihat (viewer)')}</option><option value="admin">${t('Admin')}</option></select></div>
                  <div class="field"><label for="u_password">${t('Password (baru minimal 8, kosong = pertahankan)')}</label><input id="u_password" type="password" autocomplete="new-password"></div>
                  <div class="field"><label for="u_enabled">${t('Status')}</label><select id="u_enabled"><option value="true">${t('Aktif')}</option><option value="false">${t('Nonaktif')}</option></select></div>
                </div>
                <div class="settings-actions mb-12"><button type="button" class="btn btn-sm" data-action="save-panel-user">${t('Simpan pengguna')}</button></div>
                ${(users.items || []).length ? `<div class="table-wrap"><table class="fit-table"><thead><tr><th>${t('Nama pengguna')}</th><th>${t('Peran')}</th><th>${t('Status')}</th><th>${t('Diperbarui')}</th><th>${t('Aksi')}</th></tr></thead><tbody>
                  ${users.items.map((u) => `<tr><td class="mono">${esc(u.username)}</td><td>${esc(u.role)}</td><td>${u.enabled ? t('Aktif') : t('Nonaktif')}</td><td class="mono">${esc(formatDateTime(u.updated_at))}</td>
                  <td><div class="row-wrap"><button type="button" class="btn btn-ghost btn-sm" data-action="edit-panel-user" data-username="${esc(u.username)}" data-role="${esc(u.role)}" data-enabled="${u.enabled}">${t('Edit')}</button>
                  <button type="button" class="btn btn-ghost btn-sm" data-action="delete-panel-user" data-username="${esc(u.username)}">${t('Hapus')}</button></div></td></tr>`).join('')}
                </tbody></table></div>` : `<p class="muted">${t('Belum ada pengguna tambahan.')}</p>`}
              </div></section>
          `)}
        </div>
      </div>
    </div>`;
}
