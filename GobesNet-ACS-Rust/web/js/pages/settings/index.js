import { api } from '../../core/api.js?v=0.1.19';
import { icon } from '../../core/icons.js?v=0.1.19';
import { formatDateTime, t } from '../../core/i18n.js?v=0.1.19';
import { renderAutoRefreshSection } from './sections/auto-refresh.js?v=0.1.19';
import { renderOpticalThresholdsSection } from './sections/optical-thresholds.js?v=0.1.19';
import { renderBrandingSection } from './sections/branding.js?v=0.1.19';
import { renderSecurityAuthSection } from './sections/security-auth.js?v=0.1.19';
import { renderBulkAcsSection } from './sections/bulk-acs.js?v=0.1.19';
import { renderBulkAccountSection } from './sections/bulk-account.js?v=0.1.19';
import { renderHealthAlarmSection } from './sections/health-alarm.js?v=0.1.19';
import { renderVendorProfilesSection } from './sections/vendor-profiles.js?v=0.1.19';
import { esc } from '../../core/utils.js?v=0.1.19';

const SETTINGS_TABS = [
  ['umum', 'refresh', t('Operasional'), t('Refresh, interval & redaman')],
  ['identitas', 'edit', t('Identitas'), t('Brand, logo & login admin')],
  ['keamanan', 'key', t('Keamanan'), t('Autentikasi NBI & CWMP')],
  ['massal', 'zap', t('Massal'), t('URL ACS & akun ONT')],
  ['vendor', 'list', t('Vendor'), t('Profil perangkat')],
  ['data', 'download', t('Data & Audit'), t('Backup DB, Export CSV & audit log')],
  ['user', 'key', t('User & Role'), t('Admin, teknisi, viewer')],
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
  const [settings, profiles, audit, health, users] = await Promise.all([
    api('/api/settings'),
    api('/api/profiles'),
    api('/api/audit-log?page=1&limit=20').catch(() => ({ items: [] })),
    api('/api/system-health').catch(() => null),
    api('/api/users').catch(() => ({ items: [], main_admin: 'admin' })),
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
          <h1>${t('Konfigurasi')}</h1>
          <p>${t('Kelola operasional ACS, identitas panel, keamanan endpoint, dan aksi massal perangkat.')}</p>
        </div>
        <div class="settings-header-tags">
          <span class="tag ${autoRefreshOn ? 'tag-on' : 'tag-warn'}">${autoRefreshOn ? t('Refresh aktif') : t('Refresh off')}</span>
          <span class="tag ${authOn ? 'tag-on' : 'tag-warn'}">${authOn ? t('Login admin wajib') : t('Login admin off')}</span>
          <span class="tag ${nbiOn ? 'tag-on' : 'tag-warn'}">${nbiOn ? t('NBI auth') : t('NBI open')}</span>
          <span class="tag ${cwmpOn ? 'tag-on' : 'tag-warn'}">${cwmpOn ? t('CWMP auth') : t('CWMP open')}</span>
        </div>
      </header>

      <div class="settings-shell">
        <nav class="settings-nav" role="tablist" aria-label="${t('Kategori konfigurasi')}">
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
              <h2>SmartOLT HSGQ-E04ID</h2>
              <p>Profil HSGQ_E04ID_50224 · EPON 4 PON · nonaktif bawaan. Community tersamar; bila sudah tersimpan, kosong berarti dipertahankan.
              Dari STB ACS mungkin perlu izin sumber ACS di MikroTik UDP 161 ke OLT.</p></div>
              <span class="tag ${settings.olt_enabled === 'true' ? 'tag-on' : 'tag-warn'}">${settings.olt_enabled === 'true' ? 'Polling aktif' : 'Polling nonaktif'}</span></div>
              <div class="panel-body"><div class="form-grid">
                <div class="field"><label for="s_olt_enabled">Polling berkala SmartOLT</label>
                  <select id="s_olt_enabled"><option value="false" ${settings.olt_enabled !== 'true' ? 'selected' : ''}>Nonaktif</option><option value="true" ${settings.olt_enabled === 'true' ? 'selected' : ''}>Aktif</option></select></div>
                <div class="field"><label for="s_olt_host">Host OLT</label><input id="s_olt_host" class="mono" value="${esc(settings.olt_host || '10.243.48.8')}"></div>
                <div class="field"><label for="s_olt_port">Port SNMP UDP</label><input id="s_olt_port" class="mono" type="number" min="1" max="65535" value="${esc(settings.olt_port || '161')}"></div>
                <div class="field"><label for="s_olt_community">Community SNMP</label><input id="s_olt_community" class="mono" type="password" autocomplete="new-password" placeholder="${settings.olt_community_set === 'true' ? '•••••••• tersimpan, kosong = pertahankan' : 'Belum diisi'}" value=""></div>
                <div class="field"><label for="s_olt_poll_secs">Interval polling (detik)</label><input id="s_olt_poll_secs" class="mono" type="number" min="60" max="86400" value="${esc(settings.olt_poll_secs || '300')}"></div>
                <div class="field"><label>Polling terakhir</label><input class="mono" disabled value="${esc(settings.olt_last_poll_at ? formatDateTime(settings.olt_last_poll_at) : 'belum pernah')}"></div>
              </div>
              ${settings.olt_last_error ? `<p class="text-danger">${esc(settings.olt_last_error)}</p>` : ''}
              <div class="settings-actions"><button type="button" class="btn btn-sm" data-action="save-settings">Simpan SmartOLT</button></div>
              </div></section>
          `)}
          ${renderTabPanel('identitas', activeTab, renderBrandingSection(settings))}
          ${renderTabPanel('keamanan', activeTab, renderSecurityAuthSection(settings))}
          ${renderTabPanel('massal', activeTab, `
            <section class="panel settings-span-12"><div class="panel-head"><div><h2>Pratinjau target massal</h2><p>Lihat jumlah dan contoh modem sebelum aksi massal dijalankan.</p></div></div>
            <div class="panel-body"><div class="row-wrap"><select id="bulkPreviewTarget" class="input-compact"><option value="online">Online saja</option><option value="all">Semua perangkat</option></select>
            <button type="button" class="btn btn-ghost btn-sm" data-action="bulk-preview">Pratinjau target</button></div><div id="bulkPreviewRes" class="result-text"></div></div></section>

            ${renderBulkAcsSection(settings, profiles)}
            ${renderBulkAccountSection(settings, profiles)}
          `)}
          ${renderTabPanel('vendor', activeTab, renderVendorProfilesSection(profiles))}
          ${renderTabPanel('data', activeTab, `            <section class="panel settings-span-12 settings-data-audit">
              <h2>Data & Audit</h2>
              <p>Backup database SQLite dan riwayat aksi admin terakhir. Backup berisi data perangkat, simpan di tempat aman.</p>
              <div class="settings-data-actions"><a class="btn btn-ghost btn-sm" href="/api/backup.db" download>Download backup DB</a><a class="btn btn-ghost btn-sm" href="/api/devices/export.csv" download>Export semua perangkat CSV</a></div>
              ${(audit.items || []).length ? `<div class="table-wrap settings-audit-table"><table><thead><tr><th>Waktu</th><th>Aktor</th><th>Role</th><th>Aksi</th><th>Target</th><th>Detail</th></tr></thead><tbody>${audit.items.map((a) => `<tr><td class="mono">${esc(formatDateTime(a.created_at))}</td><td>${esc(a.actor || 'admin')}</td><td>${esc(a.role || 'admin')}</td><td>${esc(a.action)}</td><td class="mono">${esc(a.target || '-')}</td><td>${esc(a.detail || '-')}</td></tr>`).join('')}</tbody></table></div>` : '<p class="muted">Belum ada audit log.</p>'}
            </section>
          `)}
          ${renderTabPanel('user', activeTab, `
            <section class="panel settings-span-12"><div class="panel-head"><div>
              <h2>User & Role panel</h2>
              <p>Admin utama <strong>${esc(users.main_admin || 'admin')}</strong> dari Identitas tetap penuh.
              Teknisi: lihat detail, ganti password WiFi, summon/refresh, reboot, catatan/ODP, polling OLT.
              Viewer: hanya lihat. Password user tambahan tersimpan hash aman dan tidak ditampilkan.</p></div></div>
              <div class="panel-body">
                <div class="form-grid mb-12">
                  <div class="field"><label for="u_username">Username</label><input id="u_username" class="mono" autocomplete="off"></div>
                  <div class="field"><label for="u_role">Role</label><select id="u_role"><option value="teknisi">Teknisi</option><option value="viewer">Viewer</option><option value="admin">Admin</option></select></div>
                  <div class="field"><label for="u_password">Password (baru minimal 8, kosong = pertahankan)</label><input id="u_password" type="password" autocomplete="new-password"></div>
                  <div class="field"><label for="u_enabled">Status</label><select id="u_enabled"><option value="true">Aktif</option><option value="false">Nonaktif</option></select></div>
                </div>
                <div class="settings-actions mb-12"><button type="button" class="btn btn-sm" data-action="save-panel-user">Simpan user</button></div>
                ${(users.items || []).length ? `<div class="table-wrap"><table><thead><tr><th>Username</th><th>Role</th><th>Status</th><th>Diperbarui</th><th>Aksi</th></tr></thead><tbody>
                  ${users.items.map((u) => `<tr><td class="mono">${esc(u.username)}</td><td>${esc(u.role)}</td><td>${u.enabled ? 'Aktif' : 'Nonaktif'}</td><td class="mono">${esc(formatDateTime(u.updated_at))}</td>
                  <td><div class="row-wrap"><button type="button" class="btn btn-ghost btn-sm" data-action="edit-panel-user" data-username="${esc(u.username)}" data-role="${esc(u.role)}" data-enabled="${u.enabled}">Edit</button>
                  <button type="button" class="btn btn-ghost btn-sm" data-action="delete-panel-user" data-username="${esc(u.username)}">Hapus</button></div></td></tr>`).join('')}
                </tbody></table></div>` : '<p class="muted">Belum ada user tambahan.</p>'}
              </div></section>
          `)}
        </div>
      </div>
    </div>`;
}
