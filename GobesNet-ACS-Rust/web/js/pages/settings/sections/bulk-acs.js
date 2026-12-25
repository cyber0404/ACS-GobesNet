import { esc } from '../../../core/utils.js?v=0.3.27';
import { icon } from '../../../core/icons.js?v=0.3.27';
import { t } from '../../../core/i18n.js?v=0.3.27';

function targetOptions(profiles, selected) {
  const target = selected || 'online';
  return `
    <option value="online" ${target === 'online' ? 'selected' : ''}>${t('Hanya ONT online (< 10 menit)')}</option>
    <option value="all" ${target === 'all' ? 'selected' : ''}>${t('Semua ONT terdaftar')}</option>
    ${profiles.map((profile) => `
      <option value="${esc(profile.id)}" ${target === profile.id ? 'selected' : ''}>${t('Khusus merek: {name}', { name: esc(profile.name) })}</option>`).join('')}`;
}

export function renderBulkAcsSection(settings, profiles) {
  const enabled = settings.bulk_acs_url_enabled === 'true';

  return `
    <section class="panel settings-span-6">
      <div class="panel-head">
        <div>
          <h2>${t('Ubah URL ACS massal')}</h2>
          <p>${t('Ganti alamat ACS yang dituju modem (contoh <code>http://192.168.8.8:7547/</code>) ke banyak modem sekaligus.')}</p>
        </div>
        <span class="tag ${enabled ? 'tag-on' : 'tag-warn'}" id="acsUrlStatusTag">
          ${enabled ? t('Aktif') : t('Nonaktif')}
        </span>
      </div>

      <div class="panel-body">
        <div class="form-grid mb-12">
          <div class="field">
            <label for="s_acs_enabled">${t('Status fitur ubah URL')}</label>
            <select id="s_acs_enabled" data-change="toggle-bulk-acs-state">
              <option value="false" ${!enabled ? 'selected' : ''}>${t('Nonaktif (terkunci aman)')}</option>
              <option value="true" ${enabled ? 'selected' : ''}>${t('Aktif - siap dijalankan')}</option>
            </select>
          </div>
          <div class="field">
            <label for="s_acs_url">${t('URL ACS baru')}</label>
            <input id="s_acs_url" class="mono" placeholder="http://192.168.8.8:7547/" value="${esc(settings.bulk_acs_url || '')}">
          </div>
          <div class="field">
            <label for="s_acs_target">${t('Target perangkat ONU')}</label>
            <select id="s_acs_target">${targetOptions(profiles, settings.bulk_acs_url_target)}</select>
          </div>
          <div class="field">
            <label for="s_acs_user">${t('ACS username / password (opsional)')}</label>
            <div class="row">
              <input id="s_acs_user" class="mono" placeholder="${t('Nama pengguna')}" value="${esc(settings.bulk_acs_user || '')}">
              <input id="s_acs_pass" type="password" class="mono" value="" placeholder="${t('Kosongkan bila tidak diganti')}">
            </div>
          </div>
        </div>

        <div class="settings-actions-row">
          <div class="settings-options">
            <label class="checkbox-row">
              <input type="checkbox" id="s_acs_auto" ${settings.bulk_acs_url_auto === 'true' ? 'checked' : ''}>
              <span>${t('<strong>Auto-terapkan saat ONT Inform</strong> (jika URL masih berbeda)')}</span>
            </label>
            <label class="checkbox-row">
              <input type="checkbox" id="s_acs_summon" checked>
              <span>${t('Langsung <strong>panggil modem melapor</strong> di latar belakang')}</span>
            </label>
          </div>
          <div class="row-wrap">
            <button type="button" class="btn btn-ghost btn-sm" data-action="save-settings">
              ${icon('save', 'icon-sm')} ${t('Simpan pengaturan')}
            </button>
            <button
              type="button"
              class="btn btn-sm"
              id="btnRunBulkAcs"
              data-action="run-bulk-acs"
              ${enabled ? '' : 'disabled'}>
              ${icon('zap', 'icon-sm')} ${t('Jalankan perubahan massal')}
            </button>
          </div>
        </div>
        <div id="bulkAcsResult" class="result-text"></div>
      </div>
    </section>`;
}
