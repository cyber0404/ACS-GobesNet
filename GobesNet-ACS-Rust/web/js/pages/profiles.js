import { api, currentRenderSeq, renderStale} from '../core/api.js?v=0.3.37';
import { icon } from '../core/icons.js?v=0.3.37';
import { t } from '../core/i18n.js?v=0.3.37';
import { esc, snapshotStampHtml } from '../core/utils.js?v=0.3.37';
import { state } from '../core/state.js?v=0.3.37';
import {
  renderVendorDialog,
  setVendorProfilesCache,
} from '../core/vendor-ui.js?v=0.3.37';

export async function renderProfiles(view) {
  const seq = currentRenderSeq();
  const loadedAt = Date.now();
  const profiles = await api('/api/profiles', { timeoutMs: 15000 });
  if (renderStale(seq)) return;
  setVendorProfilesCache(profiles);

  const rows = profiles.map((profile) => `
    <tr>
      <td><strong>${esc(profile.name || '-')}</strong></td>
      <td><span class="tag tag-info">${esc(profile.id || '-')}</span></td>
      <td class="wrap mono fs-11">${esc((profile.rx_power_paths || []).slice(0, 3).join(' · ') || '-')}</td>
      <td class="wrap mono fs-11">${esc((profile.vlan_paths || []).slice(0, 3).join(' · ') || '-')}</td>
      <td class="cell-actions">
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
      </td>
    </tr>`).join('');

  view.innerHTML = `
    <div class="page profiles-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Profil vendor')}</h1>
          <p>${t('Daftar profil parsing parameter optik dan VLAN yang terpasang untuk tiap vendor ONT. Perubahan disimpan di database.')}</p>
        </div>
        <div class="page-header-actions">
          <span class="page-count">${t('{count} profil', { count: profiles.length })}</span>
          <button type="button" class="btn btn-sm" data-action="open-vendor-dialog">
            ${icon('plus', 'icon-sm')} ${t('Tambah vendor')}
          </button>
        </div>
      </header>
      <p class="snapshot-stamp-line">${snapshotStampHtml(loadedAt, { manual: state.autoPollOn === false })} <span class="muted">${t('(jam halaman dimuat; server belum mengirim jam snapshot profil)')}</span></p>

      <section class="panel panel-flush">
        <div class="table-wrap">
          <table class="fit-table">
            <thead>
              <tr>
                <th>${t('Nama profil')}</th>
                <th>${t('ID')}</th>
                <th>${t('Path RX Power')}</th>
                <th>${t('Path VLAN')}</th>
                <th>${t('Aksi')}</th>
              </tr>
            </thead>
            <tbody>
              ${profiles.length === 0
                ? `<tr><td colspan="5" class="empty-state">${t('Belum ada profil vendor terpasang.')}</td></tr>`
                : rows}
            </tbody>
          </table>
        </div>
      </section>
      ${renderVendorDialog()}
    </div>`;
}
