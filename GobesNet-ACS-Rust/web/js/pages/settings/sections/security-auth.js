import { esc } from '../../../core/utils.js?v=0.3.14';
import { icon } from '../../../core/icons.js?v=0.3.14';
import { t } from '../../../core/i18n.js?v=0.3.14';

export function renderSecurityAuthSection(settings) {
  const nbiOn = settings.nbi_auth_enabled === 'true';
  const cwmpOn = settings.cwmp_auth_enabled === 'true';
  const nbiUser = settings.nbi_auth_user || 'acs';
  const nbiPass = settings.nbi_auth_pass || '';
  const cwmpUser = settings.cwmp_auth_user || 'acs';
  const cwmpPass = settings.cwmp_auth_pass || '';

  return `
    <section class="panel settings-span-12">
      <div class="panel-head">
        <div>
          <h2>${t('Autentikasi NBI & CWMP')}</h2>
          <p>${t('Atur apakah endpoint GenieACS NBI (<code>:7557</code>) dan CWMP/TR-069 (<code>:7547</code>) wajib memakai Basic Auth atau boleh diakses tanpa autentikasi.')}</p>
        </div>
      </div>

      <div class="panel-body">
        <div class="settings-pair">
          <div class="settings-block">
            <div class="row-between mb-8">
              <span class="section-label mb-0">${t('GenieACS NBI API (:7557)')}</span>
              <span class="tag ${nbiOn ? 'tag-on' : 'tag-warn'}">${nbiOn ? t('Basic Auth') : t('Tanpa auth')}</span>
            </div>
            <div class="field mb-8">
              <label for="s_nbi_auth_enabled">${t('Mode autentikasi NBI')}</label>
              <select id="s_nbi_auth_enabled">
                <option value="false" ${!nbiOn ? 'selected' : ''}>${t('Tanpa autentikasi')}</option>
                <option value="true" ${nbiOn ? 'selected' : ''}>${t('Wajib Basic Auth')}</option>
              </select>
            </div>
            <div class="form-grid">
              <div class="field">
                <label for="s_nbi_auth_user">${t('NBI Username')}</label>
                <input id="s_nbi_auth_user" class="mono" autocomplete="off" value="${esc(nbiUser)}">
              </div>
              <div class="field">
                <label for="s_nbi_auth_pass">${t('NBI Password')}</label>
                <input id="s_nbi_auth_pass" class="mono" type="password" autocomplete="new-password" value="${esc(nbiPass)}">
              </div>
            </div>
            <p class="field-hint">${t('Jika aktif, semua request ke port NBI wajib header <code>Authorization: Basic</code>. Samakan kredensial di aplikasi/klien NBI eksternal.')}</p>
          </div>

          <div class="settings-block">
            <div class="row-between mb-8">
              <span class="section-label mb-0">${t('CWMP / TR-069 (:7547)')}</span>
              <span class="tag ${cwmpOn ? 'tag-on' : 'tag-warn'}">${cwmpOn ? t('Basic Auth') : t('Tanpa auth')}</span>
            </div>
            <div class="field mb-8">
              <label for="s_cwmp_auth_enabled">${t('Mode autentikasi CWMP')}</label>
              <select id="s_cwmp_auth_enabled">
                <option value="false" ${!cwmpOn ? 'selected' : ''}>${t('Tanpa autentikasi')}</option>
                <option value="true" ${cwmpOn ? 'selected' : ''}>${t('Wajib Basic Auth')}</option>
              </select>
            </div>
            <div class="form-grid">
              <div class="field">
                <label for="s_cwmp_auth_user">${t('CWMP Username')}</label>
                <input id="s_cwmp_auth_user" class="mono" autocomplete="off" value="${esc(cwmpUser)}">
              </div>
              <div class="field">
                <label for="s_cwmp_auth_pass">${t('CWMP Password')}</label>
                <input id="s_cwmp_auth_pass" class="mono" type="password" autocomplete="new-password" value="${esc(cwmpPass)}">
              </div>
            </div>
            <p class="field-hint">${t('Jika aktif, ONT wajib mengirim Basic Auth saat mengakses ACS URL. Sesuaikan kredensial ACS di ONT setelah mengubah pengaturan ini.')}</p>
          </div>
        </div>

        <div class="settings-actions">
          <button type="button" class="btn btn-sm" data-action="save-settings">
            ${icon('save', 'icon-sm')} ${t('Simpan pengaturan autentikasi')}
          </button>
        </div>
      </div>
    </section>`;
}
