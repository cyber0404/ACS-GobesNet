import { icon } from '../../../core/icons.js?v=0.3.17';
import { esc } from '../../../core/utils.js?v=0.3.17';
import { t } from '../../../core/i18n.js?v=0.3.17';
import {
  renderVendorDialog,
  setVendorProfilesCache,
} from '../../../core/vendor-ui.js?v=0.3.17';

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
            title="${t('Edit vendor')}"
            aria-label="${t('Edit vendor {name}', { name: esc(profile.name) })}"
            data-action="open-vendor-dialog"
            data-id="${esc(profile.id)}">
            ${icon('edit', 'icon-sm')}
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm btn-danger-ghost"
            title="${t('Hapus vendor')}"
            aria-label="${t('Hapus vendor {name}', { name: esc(profile.name) })}"
            data-action="delete-vendor-profile"
            data-id="${esc(profile.id)}"
            data-name="${esc(profile.name)}">
            ${icon('trash', 'icon-sm')}
          </button>
        </div>
      </div>
      ${rxPaths.slice(0, 2).map((path) => `<code>${esc(path)}</code>`).join('')}
      <div class="vendor-profile-meta">
        <span>${t('{count} pola cocok', { count: matchCount })}</span>
        <span>${t('{count} path RX', { count: rxPaths.length })}</span>
        <span>${t('{count} path VLAN', { count: profile.vlan_paths?.length || 0 })}</span>
      </div>
    </div>`;
}

export function renderVendorProfilesSection(profiles) {
  setVendorProfilesCache(profiles);

  return `
    <section class="panel settings-span-12">
      <div class="panel-head">
        <div>
          <h2>${t('Profil vendor terpasang')}</h2>
          <p>${t('{count} profil siap dipakai untuk parsing parameter dan path TR-069 perangkat. Perubahan disimpan di database.', { count: profiles.length })}</p>
        </div>
        <div class="row-wrap">
          <span class="tag tag-info">${t('{count} profil', { count: profiles.length })}</span>
          <button type="button" class="btn btn-sm" data-action="open-vendor-dialog">
            ${icon('plus', 'icon-sm')} ${t('Tambah vendor')}
          </button>
        </div>
      </div>
      <div class="panel-body">
        ${profiles.length === 0
          ? `<p class="empty-state">${t('Belum ada profil vendor terpasang.')}</p>`
          : `<div class="profile-grid">
              ${profiles.map(renderVendorProfileItem).join('')}
            </div>`}
      </div>
    </section>
    ${renderVendorDialog()}`;
}
