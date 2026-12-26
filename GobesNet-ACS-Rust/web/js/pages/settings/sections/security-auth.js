import { esc } from '../../../core/utils.js?v=0.3.32';
import { icon } from '../../../core/icons.js?v=0.3.32';
import { t } from '../../../core/i18n.js?v=0.3.32';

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
          <h2>${t('Kata sandi jalur modem melapor & jalur aplikasi lain')}</h2>
          <p>${t('Jalur modem (port 7547) adalah jalan modem melapor ke ACS. Jalur aplikasi lain (port 7557) adalah jalan aplikasi lain membaca/mengubah data ACS. Di sini diatur apakah jalur itu wajib memakai nama pengguna + kata sandi. Setelan tidak diubah otomatis oleh aplikasi; yang berlaku adalah pilihan Imam.')}</p>
        </div>
      </div>

      <div class="panel-body">
        <div class="settings-pair">
          <div class="settings-block">
            <div class="row-between mb-8">
              <span class="section-label mb-0">${t('Jalur aplikasi lain (port 7557)')}</span>
              <span class="tag ${nbiOn ? 'tag-on' : 'tag-warn'}">${nbiOn ? t('Wajib kata sandi') : t('Tanpa kata sandi (keputusan Imam)')}</span>
            </div>
            <div class="field mb-8">
              <label for="s_nbi_auth_enabled">${t('Kata sandi jalur aplikasi lain')}</label>
              <select id="s_nbi_auth_enabled">
                <option value="false" ${!nbiOn ? 'selected' : ''}>${t('Tanpa kata sandi')}</option>
                <option value="true" ${nbiOn ? 'selected' : ''}>${t('Wajib username + kata sandi')}</option>
              </select>
            </div>
            <div class="form-grid">
              <div class="field">
                <label for="s_nbi_auth_user">${t('Nama pengguna jalur aplikasi lain')}</label>
                <input id="s_nbi_auth_user" class="mono" autocomplete="off" value="${esc(nbiUser)}">
              </div>
              <div class="field">
                <label for="s_nbi_auth_pass">${t('Kata sandi jalur aplikasi lain')}</label>
                <input id="s_nbi_auth_pass" class="mono" type="password" autocomplete="new-password" value="${esc(nbiPass)}">
              </div>
            </div>
            ${nbiOn
              ? `<p class="field-hint">${t('Aktif: aplikasi lain wajib mengirim username + kata sandi ini untuk membaca/mengubah data ACS lewat jalur aplikasi lain. Samakan di aplikasi yang memakai jalur ini.')}</p>`
              : `<p class="text-danger"><strong>${t('Peringatan: jalur aplikasi lain tanpa kata sandi — ini keputusan Imam dan tidak diubah otomatis.')}</strong>
                ${t('Risikonya: siapa pun yang bisa menjangkau port 7557 bisa membaca dan mengubah data ACS lewat jalur aplikasi, tanpa login. Jangan buka port ini ke internet publik; batasi hanya jaringan/server yang memang perlu, misalnya lewat firewall MikroTik. Nyalakan kata sandi di atas hanya bila Imam memutuskan, lalu samakan di aplikasi pemakai jalur ini.')}</p>`}
          </div>

          <div class="settings-block">
            <div class="row-between mb-8">
              <span class="section-label mb-0">${t('Jalur modem melapor (port 7547)')}</span>
              <span class="tag ${cwmpOn ? 'tag-on' : 'tag-warn'}">${cwmpOn ? t('Wajib kata sandi') : t('Tanpa kata sandi (keputusan Imam)')}</span>
            </div>
            <div class="field mb-8">
              <label for="s_cwmp_auth_enabled">${t('Kata sandi jalur modem melapor')}</label>
              <select id="s_cwmp_auth_enabled">
                <option value="false" ${!cwmpOn ? 'selected' : ''}>${t('Tanpa kata sandi')}</option>
                <option value="true" ${cwmpOn ? 'selected' : ''}>${t('Wajib username + kata sandi')}</option>
              </select>
            </div>
            <div class="form-grid">
              <div class="field">
                <label for="s_cwmp_auth_user">${t('Nama pengguna jalur modem')}</label>
                <input id="s_cwmp_auth_user" class="mono" autocomplete="off" value="${esc(cwmpUser)}">
              </div>
              <div class="field">
                <label for="s_cwmp_auth_pass">${t('Kata sandi jalur modem melapor')}</label>
                <input id="s_cwmp_auth_pass" class="mono" type="password" autocomplete="new-password" value="${esc(cwmpPass)}">
              </div>
            </div>
            ${cwmpOn
              ? `<p class="field-hint">${t('Aktif: modem wajib mengirim nama pengguna + kata sandi ini saat melapor ke ACS. Nama pengguna/kata sandi ACS di semua modem harus sama dengan isian ini, kalau tidak modem gagal melapor.')}</p>`
              : `<p class="text-danger"><strong>${t('Peringatan: jalur modem melapor tanpa kata sandi — ini keputusan Imam dan tidak diubah otomatis.')}</strong>
                ${t('Risikonya: siapa pun yang bisa menjangkau port 7547 bisa berpura-pura menjadi modem dan mengirim laporan palsu ke ACS. Karena itu port ini jangan dibuka ke internet publik; batasi hanya dari jaringan modem/pelanggan dan jalur tepercaya, misalnya lewat firewall MikroTik. Menyalakan kata sandi mengharuskan username/kata sandi ACS diubah juga di semua modem, jadi hanya lakukan bila Imam memutuskan dan siap mengubah modemnya.')}</p>`}
          </div>
        </div>

        <div class="settings-actions">
          <button type="button" class="btn btn-sm" data-action="save-settings">
            ${icon('save', 'icon-sm')} ${t('Simpan pengaturan kata sandi jalur')}
          </button>
        </div>
      </div>
    </section>`;
}
