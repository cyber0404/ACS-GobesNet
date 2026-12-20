import { esc } from '../../../core/utils.js?v=0.3.18';
import { icon } from '../../../core/icons.js?v=0.3.18';
import { t } from '../../../core/i18n.js?v=0.3.18';

export function renderOpticalThresholdsSection(settings) {
  const optimal = settings.rx_optimal_threshold || '-20.0';
  const good = settings.rx_good_threshold || '-24.0';
  const alarm = settings.rx_alarm_threshold || '-27.0';

  return `
    <section class="panel settings-span-5">
      <div class="panel-head">
        <div>
          <h2>${t('Ambang redaman optik')}</h2>
          <p>${t('Atur batas kategori sinyal RX untuk panel Sebaran redaman optik di dashboard, filter redaman kritis, dan klasifikasi RX di detail perangkat.')}</p>
        </div>
        <span class="tag tag-info">${t('dBm')}</span>
      </div>

      <div class="panel-body">
        <div class="form-grid">
          <div class="field">
            <label for="s_rx_optimal">${t('Batas Optimal (lebih baik dari)')}</label>
            <input id="s_rx_optimal" class="mono" type="number" step="0.1" value="${esc(optimal)}">
            <p class="field-hint">${t('Contoh: -20. Nilai RX > batas ini dihitung Optimal.')}</p>
          </div>
          <div class="field">
            <label for="s_rx_good">${t('Batas Lemah/Waspada (≤)')}</label>
            <input id="s_rx_good" class="mono" type="number" step="0.1" value="${esc(good)}">
            <p class="field-hint">${t('Contoh: -26. Pita Baik: ≤ batas Optimal dan > batas ini. Pita Lemah/Waspada: ≤ batas ini dan > ambang Kritis.')}</p>
          </div>
          <div class="field">
            <label for="s_rx_alarm">${t('Ambang Kritis (≤)')}</label>
            <input id="s_rx_alarm" class="mono" type="number" step="0.1" value="${esc(alarm)}">
            <p class="field-hint">${t('Contoh: -27. Nilai RX ≤ ambang ini dihitung Kritis.')}</p>
          </div>
        </div>
        <p class="field-hint">
          ${t('Urutan harus: Optimal > Lemah/Waspada > Kritis, misalnya -20 > -26 > -27.')}
        </p>
        <div class="settings-actions">
          <button type="button" class="btn btn-sm" data-action="save-settings">
            ${icon('save', 'icon-sm')} ${t('Simpan ambang redaman')}
          </button>
        </div>
      </div>
    </section>`;
}
