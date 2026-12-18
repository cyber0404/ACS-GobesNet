import { api } from '../../core/api.js';
import { icon } from '../../core/icons.js';
import { t } from '../../core/i18n.js';
import { renderAutoRefreshSection } from './sections/auto-refresh.js';
import { renderOpticalThresholdsSection } from './sections/optical-thresholds.js';
import { renderBrandingSection } from './sections/branding.js';
import { renderSecurityAuthSection } from './sections/security-auth.js';
import { renderBulkAcsSection } from './sections/bulk-acs.js';
import { renderBulkAccountSection } from './sections/bulk-account.js';
import { renderVendorProfilesSection } from './sections/vendor-profiles.js';

const SETTINGS_TABS = [
  ['umum', 'refresh', t('Operasional'), t('Refresh, interval & redaman')],
  ['identitas', 'edit', t('Identitas'), t('Brand, logo & login admin')],
  ['keamanan', 'key', t('Keamanan'), t('Autentikasi NBI & CWMP')],
  ['massal', 'zap', t('Massal'), t('URL ACS & akun ONT')],
  ['vendor', 'list', t('Vendor'), t('Profil perangkat')],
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
  const [settings, profiles] = await Promise.all([
    api('/api/settings'),
    api('/api/profiles'),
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
          `)}
          ${renderTabPanel('identitas', activeTab, renderBrandingSection(settings))}
          ${renderTabPanel('keamanan', activeTab, renderSecurityAuthSection(settings))}
          ${renderTabPanel('massal', activeTab, `
            ${renderBulkAcsSection(settings, profiles)}
            ${renderBulkAccountSection(settings, profiles)}
          `)}
          ${renderTabPanel('vendor', activeTab, renderVendorProfilesSection(profiles))}
        </div>
      </div>
    </div>`;
}
