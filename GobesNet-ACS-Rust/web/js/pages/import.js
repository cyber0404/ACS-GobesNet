import { icon } from '../core/icons.js?v=0.1.16';
import { t } from '../core/i18n.js?v=0.1.16';

export function renderImport(view) {
  view.innerHTML = `
    <div class="page import-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Impor data GenieACS')}</h1>
          <p>${t('Salin perangkat ONT, parameter TR-069, dan konfigurasi terkait dari endpoint NBI.')}</p>
        </div>
      </header>

      <div class="import-layout">
        <section class="panel">
          <div class="panel-head">
            <div>
              <h2>${t('Endpoint sumber')}</h2>
              <p>${t('Masukkan alamat NBI server GenieACS yang dapat dijangkau dari panel ini.')}</p>
            </div>
          </div>
          <div class="panel-body">
            <div class="field">
              <label for="imp_url">${t('GenieACS NBI endpoint')}</label>
              <input id="imp_url" class="mono" value="http://192.168.8.89:7557" placeholder="http://host:7557">
            </div>
            <p class="field-hint">${t('Proses impor dapat berlangsung beberapa saat bergantung jumlah perangkat di server sumber.')}</p>
            <div class="import-actions">
              <button type="button" class="btn btn-ghost" data-action="preview-import">${t('Pratinjau dulu')}</button>
              <button type="button" class="btn" data-action="do-import">
                ${icon('upload', 'icon-sm')} ${t('Mulai impor')}
              </button>
            </div>
          </div>
            <div id="importPreview" class="result-text"></div>
        </section>

        <aside class="panel">
          <div class="panel-head">
            <div>
              <h2>${t('Cakupan sinkronisasi')}</h2>
              <p>${t('Data yang ditarik ke panel saat proses impor berjalan.')}</p>
            </div>
          </div>
          <div class="panel-body">
            <ul class="check-list">
              <li>${t('Perangkat ONT beserta parameter TR-069 dan nilai telemetri.')}</li>
              <li>${t('Redaman optik, suhu transceiver, PPPoE, dan informasi WAN.')}</li>
              <li>${t('Preset, provision, serta virtual parameter dari server sumber.')}</li>
              <li>${t('File firmware dan riwayat task yang tersedia di NBI.')}</li>
            </ul>
          </div>
        </aside>
      </div>
    </div>`;
}
