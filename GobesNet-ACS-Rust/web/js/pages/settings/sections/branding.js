import { esc } from '../../../core/utils.js?v=0.3.25';
import { icon } from '../../../core/icons.js?v=0.3.25';
import { t } from '../../../core/i18n.js?v=0.3.25';

export function renderBrandingSection(settings) {
  const authOn = settings.auth_enabled === 'true';

  return `
    <section class="panel settings-span-6">
      <div class="panel-head">
        <div>
          <h2>${t('Identitas aplikasi')}</h2>
          <p>${t('Nama dan subjudul yang tampil di panel.')}</p>
        </div>
      </div>
      <div class="panel-body">
        <div class="form-grid">
          <div class="field">
            <label for="s_brand_name">${t('Nama brand')}</label>
            <input id="s_brand_name" value="${esc(String(settings.brand_name || 'Gobes Net ACS').replace(/\s+/g, ' ').trim())}">
          </div>
          <div class="field">
            <label for="s_brand_subtitle">${t('Subjudul brand')}</label>
            <input id="s_brand_subtitle" value="${esc(String(settings.brand_subtitle || t('Panel pengelola modem pelanggan')).replace(/\s+/g, ' ').trim())}">
          </div>
        </div>
        <p class="field-hint">${t('Nama dan subjudul ini tampil di sidebar dan halaman masuk. Bila subjudul hanya mengulang nama brand, dipakai subjudul bawaan.')}</p>
        <div class="settings-actions">
          <button type="button" class="btn btn-sm" data-action="save-settings">
            ${icon('save', 'icon-sm')} ${t('Simpan branding')}
          </button>
        </div>
      </div>
    </section>

    <section class="panel settings-span-6">
      <div class="panel-head">
        <div>
          <h2>${t('Logo & akses admin')}</h2>
          <p>${t('Ganti logo panel (PNG/JPG/WebP) dan atur kredensial login.')}</p>
        </div>
      </div>
      <div class="panel-body">
        <div class="settings-pair">
          <div class="settings-block">
            <span class="section-label">${t('Logo panel')}</span>
            <div class="field mb-8">
              <span class="file-picker">
                <input type="file" id="logoFile" class="file-picker-input" accept="image/png,image/jpeg,image/webp" aria-label="${t('Pilih berkas logo')}" data-change="logo-file-picked">
                <label class="btn btn-ghost btn-sm file-picker-btn" for="logoFile">${t('Pilih berkas logo')}</label>
                <span class="file-picker-name" id="logoFileName">${t('Belum ada berkas dipilih')}</span>
              </span>
            </div>
            <div class="row">
              <button type="button" class="btn btn-sm" data-action="upload-logo">${t('Upload')}</button>
              <button type="button" class="btn btn-ghost btn-sm" data-action="reset-logo">${t('Kembalikan bawaan')}</button>
            </div>
            <p class="field-hint">${t('Hanya PNG, JPG, atau WebP maksimal 2MB. Logo otomatis diperkecil & dikompres (maks 256×256 px). SVG tidak diizinkan.')}</p>
          </div>

          <div class="settings-block">
            <span class="section-label">${t('Login admin')}</span>
            <div class="field mb-8">
              <label for="s_auth_enabled">${t('Wajib login admin')}</label>
              <select id="s_auth_enabled">
                <option value="true" ${authOn ? 'selected' : ''}>${t('Aktif')}</option>
                <option value="false" ${!authOn ? 'selected' : ''}>${t('Nonaktif')}</option>
              </select>
            </div>
            <div class="field mb-8">
              <label for="s_admin_user">${t('Nama pengguna admin')}</label>
              <input id="s_admin_user" value="${esc(settings.admin_user || 'admin')}">
            </div>
            <div class="field mb-10">
              <label for="s_admin_pass">${t('Kata sandi admin')}</label>
              <input id="s_admin_pass" type="password" autocomplete="new-password" value="" placeholder="${t('Kosongkan bila tidak diganti')}">
              <p class="field-hint">${t('Mengganti username/password admin akan mengakhiri semua sesi login lama.')}</p>
            </div>
            <button type="button" class="btn btn-sm" data-action="save-settings">
              ${icon('save', 'icon-sm')} ${t('Simpan pengaturan')}
            </button>
          </div>
        </div>
      </div>
    </section>`;
}
