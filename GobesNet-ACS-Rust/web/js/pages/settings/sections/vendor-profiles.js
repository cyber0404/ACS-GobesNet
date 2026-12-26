import { icon } from '../../../core/icons.js?v=0.3.33';
import { esc } from '../../../core/utils.js?v=0.3.33';
import { t } from '../../../core/i18n.js?v=0.3.33';
import {
  renderVendorDialog,
  setVendorProfilesCache,
} from '../../../core/vendor-ui.js?v=0.3.33';

function renderVendorProfileItem(profile) {
  const rxPaths = Array.isArray(profile.rx_power_paths) ? profile.rx_power_paths : [];
  const matchCount = (profile.match_manufacturers?.length || 0)
    + (profile.match_models?.length || 0)
    + (profile.match_ouis?.length || 0);

  return `
    <div class="profile-item vendor-profile-item">
      <div class="vendor-profile-head">
        <div class="vendor-profile-title">
          <strong class="wrap-anywhere">${esc(profile.name)}</strong>
          <span class="tag tag-info">${esc(profile.id)}</span>
        </div>
        <div class="row row-actions">
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            title="${t('Ubah merek modem')}"
            aria-label="${t('Ubah merek modem {name}', { name: esc(profile.name) })}"
            data-action="open-vendor-dialog"
            data-id="${esc(profile.id)}">
            ${icon('edit', 'icon-sm')}
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm btn-danger-ghost"
            title="${t('Hapus merek modem')}"
            aria-label="${t('Hapus merek modem {name}', { name: esc(profile.name) })}"
            data-action="delete-vendor-profile"
            data-id="${esc(profile.id)}"
            data-name="${esc(profile.name)}">
            ${icon('trash', 'icon-sm')}
          </button>
        </div>
      </div>
      ${rxPaths.length ? `<details class="advanced-box"><summary>${t('Rincian teknis alamat sinyal')}</summary>${rxPaths.slice(0, 2).map((path) => `<code class="wrap-anywhere">${esc(path)}</code>`).join('')}</details>` : ''}
      <div class="vendor-profile-meta">
        <span>${t('{count} pola cocok', { count: matchCount })}</span>
        <span>${t('{count} alamat sinyal', { count: rxPaths.length })}</span>
        <span>${t('{count} alamat VLAN', { count: profile.vlan_paths?.length || 0 })}</span>
      </div>
    </div>`;
}

export function renderVendorProfilesSection(profiles) {
  setVendorProfilesCache(profiles);

  return `
    <section class="panel settings-span-12">
      <div class="panel-head">
        <div>
          <h2>${t('Profil merek modem terpasang')}</h2>
          <p>${t('{count} profil siap dipakai untuk membaca data tiap merek modem. Perubahan tersimpan di ACS.', { count: profiles.length })}</p>
        </div>
        <div class="row-wrap">
          <span class="tag tag-info">${t('{count} profil', { count: profiles.length })}</span>
          <button type="button" class="btn btn-sm" data-action="open-vendor-dialog">
            ${icon('plus', 'icon-sm')} ${t('Tambah merek modem')}
          </button>
        </div>
      </div>
      <div class="panel-body">
        ${profiles.length === 0
          ? `<p class="empty-state">${t('Belum ada profil merek modem terpasang.')}</p>`
          : `<div class="profile-grid">
              ${profiles.map(renderVendorProfileItem).join('')}
            </div>`}
      </div>
    </section>
    ${renderVendorDialog()}`;
}
