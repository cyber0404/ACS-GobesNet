import { icon } from '../core/icons.js?v=0.3.12';
import { t } from '../core/i18n.js?v=0.3.12';

export function renderImport(view) {
  view.innerHTML = `
    <div class="page import-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Pindah data dari GenieACS lama')}</h1>
          <p>${t('Salin data modem dan pengaturannya dari server GenieACS lama ke panel ini.')}</p>
        </div>
      </header>
      <p class="page-help">${t('Cara pakai: isi alamat server lama, klik Lihat dulu (pratinjau) untuk memeriksa, baru klik Mulai impor. Modem yang sama akan diperbarui datanya, bukan didobel.')}</p>

      <div class="import-layout">
        <section class="panel">
          <div class="panel-head">
            <div>
              <h2>${t('Alamat server lama')}</h2>
              <p>${t('Isi alamat jalur data (NBI) server GenieACS lama. Panel ini harus bisa menjangkau alamat itu.')}</p>
            </div>
          </div>
          <div class="panel-body">
            <div class="field">
              <label for="imp_url">${t('Alamat jalur data (NBI) GenieACS lama')}</label>
              <input id="imp_url" class="mono" type="url" inputmode="url" autocomplete="off" spellcheck="false" value="" placeholder="${t('Contoh')}: http://192.168.1.10:7557" data-input="sync-import-buttons" aria-describedby="imp_url_hint imp_url_error">
              <p class="field-hint" id="imp_url_hint">${t('Contoh di atas hanya contoh, bukan alamat server Anda. Ganti dengan alamat server GenieACS lama Anda.')}</p>
              <p class="field-hint text-danger" id="imp_url_error" role="alert" hidden></p>
            </div>
            <p class="field-hint">${t('Prosesnya bisa beberapa menit, tergantung jumlah modem di server lama. Jangan tutup halaman ini selama berjalan.')}</p>
            <div class="import-actions">
              <button type="button" class="btn btn-ghost" data-action="preview-import" data-import-btn disabled>${t('Lihat dulu (pratinjau)')}</button>
              <button type="button" class="btn" data-action="do-import" data-import-btn disabled>
                ${icon('upload', 'icon-sm')} ${t('Mulai impor')}
              </button>
            </div>
          </div>
            <div id="importPreview" class="result-text"></div>
        </section>

        <aside class="panel">
          <div class="panel-head">
            <div>
              <h2>${t('Data yang akan dipindah')}</h2>
              <p>${t('Semua ini disalin ke panel ini saat impor berjalan.')}</p>
            </div>
          </div>
          <div class="panel-body">
            <ul class="check-list">
              <li>${t('Data modem beserta data teknisnya (parameter TR-069).')}</li>
              <li>${t('Sinyal optik, suhu modul optik, akun internet (PPPoE), dan info internet (WAN).')}</li>
              <li>${t('Aturan siap pakai (preset), perintah otomatis (provision), dan data buatan (parameter virtual).')}</li>
              <li>${t('File pembaruan (firmware) dan riwayat perintah yang ada di server lama.')}</li>
            </ul>
          </div>
        </aside>
      </div>
    </div>`;
}
