import { esc } from '../../../core/utils.js?v=0.3.34';
import { icon } from '../../../core/icons.js?v=0.3.34';
import { t } from '../../../core/i18n.js?v=0.3.34';

export function renderDiagTab({ device, pmap, editCell }) {
  const pingPath = device.data_model === 'TR-181'
    ? 'Device.IP.Diagnostics.IPPing'
    : 'InternetGatewayDevice.IPPingDiagnostics';
  const timePath = device.data_model === 'TR-181' ? 'Device.Time' : 'InternetGatewayDevice.Time';
  const ntpStatus = pmap[timePath + '.Status'] || '';
  const ntpSynced = ntpStatus.toLowerCase() === 'synchronized';
  const ntpLabel = !ntpStatus ? '' : ntpSynced ? t('Sudah sama')
    : /unsynchron|error|fail/i.test(ntpStatus) ? t('Belum sama') : t('Belum diketahui');
  const diagRaw = String(pmap[pingPath + '.DiagnosticsState'] || '');
  const diagLabel = !diagRaw || diagRaw === 'None' ? t('Belum dites')
    : /^complete$/i.test(diagRaw) ? t('Selesai')
    : /requested|inprogress|in_progress/i.test(diagRaw) ? t('Sedang berjalan')
    : /error|fail/i.test(diagRaw) ? t('Gagal') : t('Belum diketahui');

  return `
    <div class="subpanel">
      <h4 class="mb-10">${t('Tes ping dari modem')}</h4>
      <div class="row-wrap">
        <input
          id="pg_host"
          class="mono input-host"
          value="${esc(pmap[pingPath + '.Host'] || '8.8.8.8')}"
          placeholder="${t('8.8.8.8 atau IP gateway')}">
        <input
          id="pg_cnt"
          class="input-narrow"
          type="number"
          value="4"
          min="1"
          max="10"
          aria-label="${t('Jumlah ping')}">
        <button type="button" class="btn btn-sm" data-action="run-ping" data-id="${esc(device.id)}">
          ${icon('play', 'icon-sm')} ${t('Jalankan ping')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="full-scan-device" data-id="${esc(device.id)}">
          ${icon('scan', 'icon-sm')} ${t('Pindai semua data modem')}
        </button>
      </div>
    </div>

    <div class="table-wrap gap-bottom">
      <table class="fit-table">
        <tbody>
          <tr>
            <th class="w-210">${t('Keadaan tes')}</th>
            <td><strong>${esc(diagLabel)}</strong></td>
            <th class="w-210">${t('Tujuan ping')}</th>
            <td class="mono">${esc(pmap[pingPath + '.Host'] || '-')}</td>
          </tr>
          <tr>
            <th>${t('Berhasil / gagal')}</th>
            <td class="mono">
              <span class="text-accent">${t('{count} berhasil', { count: esc(pmap[pingPath + '.SuccessCount'] || '0') })}</span>
              /
              <span class="text-danger">${t('{count} gagal', { count: esc(pmap[pingPath + '.FailureCount'] || '0') })}</span>
            </td>
            <th>${t('Waktu jawab rata-rata / tercepat / terlambat')}</th>
            <td class="mono">
              <strong>${esc(pmap[pingPath + '.AverageResponseTime'] || '-')} ms</strong>
              (${esc(pmap[pingPath + '.MinimumResponseTime'] || '-')} / ${esc(pmap[pingPath + '.MaximumResponseTime'] || '-')} ms)
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Jam modem & server waktu')}</h4>
    <div class="table-wrap">
      <table class="fit-table">
        <tbody>
          <tr>
            <th class="w-210">${t('Jam modem sekarang')}</th>
            <td class="mono">${esc(pmap[timePath + '.CurrentLocalTime'] || '-')}</td>
            <th class="w-210">${t('Server waktu 1')}</th>
            <td>${editCell(timePath + '.NTPServer1', pmap[timePath + '.NTPServer1'])}</td>
          </tr>
          <tr>
            <th>${t('Server waktu 2')}</th>
            <td>${editCell(timePath + '.NTPServer2', pmap[timePath + '.NTPServer2'])}</td>
            <th>${t('Zona waktu')}</th>
            <td>${editCell(timePath + '.LocalTimeZoneName', pmap[timePath + '.LocalTimeZoneName'])}</td>
          </tr>
          <tr>
            <th>${t('NTP Status')}</th>
            <td>
              ${ntpStatus
                ? `<span class="tag ${ntpSynced ? 'tag-on' : 'tag-warn'}">${esc(ntpLabel)}</span>`
                : '-'}
            </td>
            <th>${t('Samakan jam otomatis')}</th>
            <td>${editCell(timePath + '.Enable', pmap[timePath + '.Enable'])}</td>
          </tr>
        </tbody>
      </table>
    </div>`;
}
