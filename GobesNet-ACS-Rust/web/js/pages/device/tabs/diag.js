import { esc } from '../../../core/utils.js?v=0.3.10';
import { icon } from '../../../core/icons.js?v=0.3.10';
import { t } from '../../../core/i18n.js?v=0.3.10';

export function renderDiagTab({ device, pmap, editCell }) {
  const pingPath = device.data_model === 'TR-181'
    ? 'Device.IP.Diagnostics.IPPing'
    : 'InternetGatewayDevice.IPPingDiagnostics';
  const timePath = device.data_model === 'TR-181' ? 'Device.Time' : 'InternetGatewayDevice.Time';
  const rootPrefix = device.data_model === 'TR-181' ? 'Device.' : 'InternetGatewayDevice.';
  const ntpStatus = pmap[timePath + '.Status'] || '';
  const ntpSynced = ntpStatus.toLowerCase() === 'synchronized';

  return `
    <div class="subpanel">
      <h4 class="mb-10">${t('Ping test dari modem ONT')}</h4>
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
          ${icon('scan', 'icon-sm')} ${t('Full scan root ({prefix})', { prefix: esc(rootPrefix) })}
        </button>
      </div>
    </div>

    <div class="table-wrap gap-bottom">
      <table class="fit-table">
        <tbody>
          <tr>
            <th class="w-210">${t('Diagnostics State')}</th>
            <td class="mono"><strong>${esc(pmap[pingPath + '.DiagnosticsState'] || '-')}</strong></td>
            <th class="w-210">${t('Target Host')}</th>
            <td class="mono">${esc(pmap[pingPath + '.Host'] || '-')}</td>
          </tr>
          <tr>
            <th>${t('Success / Failure')}</th>
            <td class="mono">
              <span class="text-accent">${t('{count} OK', { count: esc(pmap[pingPath + '.SuccessCount'] || '0') })}</span>
              /
              <span class="text-danger">${t('{count} gagal', { count: esc(pmap[pingPath + '.FailureCount'] || '0') })}</span>
            </td>
            <th>${t('Avg / Min / Max Latency')}</th>
            <td class="mono">
              <strong>${esc(pmap[pingPath + '.AverageResponseTime'] || '-')} ms</strong>
              (${esc(pmap[pingPath + '.MinimumResponseTime'] || '-')} / ${esc(pmap[pingPath + '.MaximumResponseTime'] || '-')} ms)
            </td>
          </tr>
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Waktu & NTP server ONT')}</h4>
    <div class="table-wrap">
      <table class="fit-table">
        <tbody>
          <tr>
            <th class="w-210">${t('Current Local Time')}</th>
            <td class="mono">${esc(pmap[timePath + '.CurrentLocalTime'] || '-')}</td>
            <th class="w-210">${t('NTP Server 1')}</th>
            <td>${editCell(timePath + '.NTPServer1', pmap[timePath + '.NTPServer1'])}</td>
          </tr>
          <tr>
            <th>${t('NTP Server 2')}</th>
            <td>${editCell(timePath + '.NTPServer2', pmap[timePath + '.NTPServer2'])}</td>
            <th>${t('Local Time Zone')}</th>
            <td>${editCell(timePath + '.LocalTimeZoneName', pmap[timePath + '.LocalTimeZoneName'])}</td>
          </tr>
          <tr>
            <th>${t('NTP Status')}</th>
            <td>
              ${ntpStatus
                ? `<span class="tag ${ntpSynced ? 'tag-on' : 'tag-warn'}">${esc(ntpStatus)}</span>`
                : '-'}
            </td>
            <th>${t('NTP Enable')}</th>
            <td>${editCell(timePath + '.Enable', pmap[timePath + '.Enable'])}</td>
          </tr>
        </tbody>
      </table>
    </div>`;
}
