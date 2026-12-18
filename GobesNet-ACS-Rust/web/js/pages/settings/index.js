import { api } from '../../core/api.js?v=0.1.17';
import { icon } from '../../core/icons.js?v=0.1.17';
import { formatDateTime, t } from '../../core/i18n.js?v=0.1.17';
import { renderAutoRefreshSection } from './sections/auto-refresh.js?v=0.1.17';
import { renderOpticalThresholdsSection } from './sections/optical-thresholds.js?v=0.1.17';
import { renderBrandingSection } from './sections/branding.js?v=0.1.17';
import { renderSecurityAuthSection } from './sections/security-auth.js?v=0.1.17';
import { renderBulkAcsSection } from './sections/bulk-acs.js?v=0.1.17';
import { renderBulkAccountSection } from './sections/bulk-account.js?v=0.1.17';
import { renderHealthAlarmSection } from './sections/health-alarm.js?v=0.1.17';
import { renderVendorProfilesSection } from './sections/vendor-profiles.js?v=0.1.17';
import { esc } from '../../core/utils.js?v=0.1.17';

const SETTINGS_TABS = [
  ['umum', 'refresh', t('Operasional'), t('Refresh, interval & redaman')],
  ['identitas', 'edit', t('Identitas'), t('Brand, logo & login admin')],
  ['keamanan', 'key', t('Keamanan'), t('Autentikasi NBI & CWMP')],
  ['massal', 'zap', t('Massal'), t('URL ACS & akun ONT')],
  ['vendor', 'list', t('Vendor'), t('Profil perangkat')],
  ['data', 'download', t('Data & Audit'), t('Backup DB, Export CSV & audit log')],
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
  const [settings, profiles, audit, health] = await Promise.all([
    api('/api/settings'),
    api('/api/profiles'),
    api('/api/audit-log?page=1&limit=20').catch(() => ({ items: [] })),
    api('/api/system-health').catch(() => null),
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
              ${(audit.items || []).length ? `<div class="table-wrap settings-audit-table"><table><thead><tr><th>Waktu</th><th>Aksi</th><th>Target</th><th>Detail</th></tr></thead><tbody>${audit.items.map((a) => `<tr><td class="mono">${esc(formatDateTime(a.created_at))}</td><td>${esc(a.action)}</td><td class="mono">${esc(a.target || '-')}</td><td>${esc(a.detail || '-')}</td></tr>`).join('')}</tbody></table></div>` : '<p class="muted">Belum ada audit log.</p>'}
            </section>
          `)}
        </div>
      </div>
    </div>`;
}
