import { api } from '../core/api.js?v=0.1.14';
import { icon } from '../core/icons.js?v=0.1.14';
import { t } from '../core/i18n.js?v=0.1.14';
import { AUTO_POLL_OPTIONS, state } from '../core/state.js?v=0.1.14';
import { esc, rxMeter } from '../core/utils.js?v=0.1.14';

export async function renderDashboard(view) {
  const stats = await api('/api/stats');

  const total = Math.max(1, stats.total_devices || 0);
  const percent = (count) => ((count / total) * 100).toFixed(2);
  const vendors = stats.vendors || [];
  const criticalDevices = stats.critical_devices || [];
  const vendorCount = vendors.length;
  const thresholds = stats.rx_thresholds || { optimal: -20, good: -24, alarm: -27 };
  const thr = (value) => Number(value).toFixed(1);

  view.innerHTML = `
    <div class="page dashboard-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Ringkasan jaringan')}</h1>
          <p>${t('Pantau kualitas optik, status koneksi, dan antrean pekerjaan seluruh perangkat.')}</p>
        </div>
        <div class="page-header-actions">
          <div class="refresh-control">
            <select
              id="dashRefreshSelect"
              class="input-compact"
              data-change="set-auto-poll-interval"
              aria-label="${t('Interval muat ulang otomatis')}"
              title="${t('Interval muat ulang otomatis dashboard')}">
              ${AUTO_POLL_OPTIONS.map((option) => {
                const selected = state.autoPollOn ? option.ms === state.autoPollMs : option.ms === 0;
                const label = option.ms === 0 ? t('Manual') : t('Auto {label}', { label: option.label });
                return `<option value="${option.ms}" ${selected ? 'selected' : ''}>${label}</option>`;
              }).join('')}
            </select>
            <button
              type="button"
              class="icon-button"
              data-action="reload-page"
              title="${t('Muat ulang sekarang')}"
              aria-label="${t('Muat ulang sekarang')}">
              ${icon('refresh', 'icon-sm')}
            </button>
          </div>
          <button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="import">
            ${icon('upload', 'icon-sm')} ${t('Impor data')}
          </button>
          <button type="button" class="btn btn-sm" data-action="go" data-page="devices">
            ${icon('router', 'icon-sm')} ${t('Lihat perangkat')}
          </button>
        </div>
      </header>

      <section class="overview-strip" aria-label="${t('Statistik utama')}">
        <div class="overview-cell">
          <span class="overview-label">${t('Total perangkat')}</span>
          <strong class="overview-value">${esc(stats.total_devices)}</strong>
          <span class="overview-note">${t('{count} vendor terdeteksi', { count: vendorCount })}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Sedang online')}</span>
          <strong class="overview-value text-accent">${esc(stats.online_devices)}</strong>
          <span class="overview-note">${t('{count} offline lebih dari 10 menit', { count: esc(stats.offline_devices) })}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Redaman kritis')}</span>
          <strong class="overview-value text-danger">${esc(stats.high_rx_devices)}</strong>
          <span class="overview-note">${t('Ambang &le; {value} dBm', { value: esc(thr(thresholds.alarm)) })}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Antrean tugas')}</span>
          <strong class="overview-value">${esc(stats.pending_tasks)}</strong>
          <span class="overview-note">${t('{count} fault tercatat', { count: esc(stats.total_faults) })}</span>
        </div>
      </section>

      <div class="dashboard-layout">
        <section class="panel dashboard-span-7">
          <div class="panel-head">
            <div>
              <h2>${t('Sebaran redaman optik')}</h2>
              <p>${t('Kualitas sinyal RX seluruh perangkat terdaftar')}</p>
            </div>
            <span class="panel-unit">dBm</span>
          </div>
          <div class="panel-body">
            <div class="spectrum-bar" role="img" aria-label="${t('Sebaran redaman optik')}">
              <div class="spectrum-seg excellent" style="width:${percent(stats.rx_excellent || 0)}%"></div>
              <div class="spectrum-seg good" style="width:${percent(stats.rx_good || 0)}%"></div>
              <div class="spectrum-seg warning" style="width:${percent(stats.rx_warning || 0)}%"></div>
              <div class="spectrum-seg critical" style="width:${percent(stats.rx_critical || 0)}%"></div>
              <div class="spectrum-seg unknown" style="width:${percent(stats.rx_unknown || 0)}%"></div>
            </div>
            <div class="quality-legend">
              <div class="quality-item">
                <span class="legend-dot excellent"></span>
                <div><strong>${t('Optimal')}</strong><small>&gt; ${esc(thr(thresholds.optimal))} dBm</small></div>
                <b>${esc(stats.rx_excellent || 0)}</b>
              </div>
              <div class="quality-item">
                <span class="legend-dot good"></span>
                <div><strong>${t('Baik')}</strong><small>${t('{from} sampai {to} dBm', { from: esc(thr(thresholds.optimal)), to: esc(thr(thresholds.good)) })}</small></div>
                <b>${esc(stats.rx_good || 0)}</b>
              </div>
              <div class="quality-item">
                <span class="legend-dot warning"></span>
                <div><strong>${t('Waspada')}</strong><small>${t('{from} sampai {to} dBm', { from: esc(thr(thresholds.good)), to: esc(thr(thresholds.alarm)) })}</small></div>
                <b>${esc(stats.rx_warning || 0)}</b>
              </div>
              <div class="quality-item">
                <span class="legend-dot critical"></span>
                <div><strong>${t('Kritis')}</strong><small>&le; ${esc(thr(thresholds.alarm))} dBm</small></div>
                <b>${esc(stats.rx_critical || 0)}</b>
              </div>
              <div class="quality-item">
                <span class="legend-dot unknown"></span>
                <div><strong>${t('Tanpa data')}</strong><small>${t('Belum ada pembacaan')}</small></div>
                <b>${esc(stats.rx_unknown || 0)}</b>
              </div>
            </div>
          </div>
        </section>

        <section class="panel dashboard-span-5">
          <div class="panel-head">
            <div>
              <h2>${t('Distribusi vendor')}</h2>
              <p>${t('Enam vendor dengan perangkat terbanyak')}</p>
            </div>
          </div>
          <div class="panel-body">
            ${vendors.length === 0
              ? `<p class="empty-inline">${t('Belum ada perangkat terdaftar.')}</p>`
              : `<div class="vendor-list">
                  ${vendors.map((vendor) => `
                    <div class="vendor-row">
                      <div class="vendor-row-head">
                        <strong>${esc(vendor.name)}</strong>
                        <span class="mono">${t('{count} unit · {percent}%', { count: esc(vendor.count), percent: Math.round((vendor.count / total) * 100) })}</span>
                      </div>
                      <div class="bar-track">
                        <div class="bar-fill" style="width:${percent(vendor.count)}%"></div>
                      </div>
                    </div>`).join('')}
                </div>`}
          </div>
        </section>

        <section class="panel dashboard-span-12">
          <div class="panel-head">
            <div>
              <h2>${t('Perangkat perlu perhatian')}</h2>
              <p>${t('Redaman optik berada pada ambang kritis (&le; {value} dBm)', { value: esc(thr(thresholds.alarm)) })}</p>
            </div>
            <span class="tag tag-off">${t('{count} perangkat', { count: esc(stats.high_rx_devices || 0) })}</span>
          </div>
          ${criticalDevices.length === 0
            ? `<div class="panel-body"><p class="empty-state good">${t('Semua perangkat dengan data optik berada dalam ambang normal.')}</p></div>`
            : `<div class="table-wrap">
                <table>
                  <thead>
                    <tr>
                      <th>${t('Aksi')}</th>
                      <th>${t('Model')}</th>
                      <th>${t('Serial Number')}</th>
                      <th>${t('PPPoE')}</th>
                      <th>${t('RX Power')}</th>
                      <th>${t('Suhu')}</th>
                      <th>${t('SSID')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    ${criticalDevices.slice(0, 8).map((device) => `
                      <tr>
                        <td>
                          <button type="button" class="btn btn-ghost btn-sm" data-action="open-device" data-id="${esc(device.id)}">
                            ${icon('eye', 'icon-sm')} ${t('Detail')}
                          </button>
                        </td>
                        <td><strong>${esc(device.model_name)}</strong></td>
                        <td class="mono">${esc(device.serial_number)}</td>
                        <td>${esc(device.pppoe_username || '-')}</td>
                        <td>${rxMeter(device.rx_power, thresholds)}</td>
                        <td class="mono">${device.temperature != null ? esc(device.temperature) + '°C' : '-'}</td>
                        <td>${esc((device.wlan_ssids && device.wlan_ssids.length ? device.wlan_ssids.join(' • ') : device.wlan_ssid) || '-')}</td>
                      </tr>`).join('')}
                  </tbody>
                </table>
              </div>`}
        </section>
      </div>
    </div>`;
}
