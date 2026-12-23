import { api, currentRenderSeq, renderStale } from '../core/api.js?v=0.3.21';
import { icon } from '../core/icons.js?v=0.3.21';
import { formatDateTime, formatNumber, t } from '../core/i18n.js?v=0.3.21';
import { state } from '../core/state.js?v=0.3.21';
import { esc, rxCompareHtml, rxMeter, rxWeakSummaryText } from '../core/utils.js?v=0.3.21';
import { dashMoveHtml, dashOrderStyle } from '../core/ui-prefs.js?v=0.3.21';

export async function renderDashboard(view) {
  const seq = currentRenderSeq();
  const [stats, healthResp] = await Promise.all([api('/api/stats', { timeoutMs: 15000 }), api('/api/system-health').catch(() => null)]);
  if (renderStale(seq)) return;
  const health = healthResp?.health || {};
  const fmtBytes = (n) => n >= 1048576 ? formatNumber(n/1048576, 1)+' MB' : formatNumber(Math.round((n||0)/1024))+' KB';
  const fmtUptime = (sec) => { sec = sec||0; const d=Math.floor(sec/86400),h=Math.floor(sec%86400/3600),m=Math.floor(sec%3600/60); return d?`${d} hari ${h} jam`:h?`${h} jam ${m} menit`:`${m} menit`; };

  const total = Math.max(1, stats.total_devices || 0);
  const percent = (count) => ((count / total) * 100).toFixed(2); // lebar CSS saja: titik desimal wajib, bukan teks
  const vendors = stats.vendors || [];
  const criticalDevices = stats.critical_devices || [];
  const vendorCount = vendors.length;
  const vendorPercents = (() => {
    if (!vendors.length || !stats.total_devices) return vendors.map(() => 0);
    const exact = vendors.map((v) => (v.count / stats.total_devices) * 100);
    const base = exact.map(Math.floor);
    let rest = 100 - base.reduce((a,b)=>a+b,0);
    exact.map((v,i)=>[v-base[i],i]).sort((a,b)=>b[0]-a[0]).forEach(([,i])=>{ if(rest>0){base[i]++;rest--;} });
    return base;
  })();
  // Ambang hanya dari pengaturan server; sebelum termuat jangan tampil
  // angka bawaan (-20/-24/-27) yang bisa beda dari pengaturan Imam.
  const rawThresholds = stats.rx_thresholds || {};
  const thresholds = {
    optimal: Number.isFinite(Number(rawThresholds.optimal)) && rawThresholds.optimal != null ? Number(rawThresholds.optimal) : null,
    good: Number.isFinite(Number(rawThresholds.good)) && rawThresholds.good != null ? Number(rawThresholds.good) : null,
    alarm: Number.isFinite(Number(rawThresholds.alarm)) && rawThresholds.alarm != null ? Number(rawThresholds.alarm) : null,
  };
  const thresholdsKnown = thresholds.good !== null && thresholds.alarm !== null;
  // Antrean satu sumber dari /api/stats (definisi server yang sama
  // dengan Pusat/TV/ACS/Pengaturan/Briefing); health hanya cadangan
  // bila stats lama belum memuat rinciannya.
  const queue = {
    pending: stats.pending_tasks ?? health.pending_tasks ?? 0,
    running: stats.running_tasks ?? health.running_tasks ?? 0,
    failed: stats.failed_tasks ?? health.failed_tasks ?? 0,
  };
  const thr = (value) => (value === null ? t('belum terbaca') : formatNumber(value, 1));
  // Hitungan dua sumber (terkonfirmasi/belum/perlu cek) hanya tampil
  // bila backend mengirimnya; belum ada = tidak ditampilkan.
  const weakSummary = rxWeakSummaryText(stats);

  view.innerHTML = `
    <div class="page dashboard-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Ringkasan jaringan')}</h1>
          <p>${t('Lihat cepat: berapa modem online, sinyal mana yang lemah, dan perintah yang masih antre.')}</p>
        </div>
        <div class="page-header-actions">
          <button
            type="button"
            class="icon-button"
            data-action="reload-page"
            title="${t('Muat ulang sekarang')}"
            aria-label="${t('Muat ulang sekarang')}">
            ${icon('refresh', 'icon-sm')}
          </button>
          ${state.role === 'admin' ? `<button type="button" class="btn btn-ghost btn-sm" data-action="go" data-page="import">
            ${icon('upload', 'icon-sm')} ${t('Impor data')}
          </button>` : ''}
          <button type="button" class="btn btn-sm" data-action="go" data-page="devices">
            ${icon('router', 'icon-sm')} ${t('Lihat daftar modem')}
          </button>
        </div>
      </header>
      <p class="page-help">${t('Cara pakai: lihat angka modem online dan sinyal lemah di atas. Modem yang bermasalah ada di daftar Perangkat perlu perhatian di bawah — klik Detail untuk membuka modemnya.')}</p>

      <section class="overview-strip" aria-label="${t('Statistik utama')}">
        <div class="overview-cell">
          <span class="overview-label">${t('Total perangkat')}</span>
          <strong class="overview-value">${esc(stats.total_devices || 0)}</strong>
          <span class="overview-note">${t('{count} merek modem terdeteksi', { count: vendorCount })}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Sedang online')}</span>
          <strong class="overview-value text-accent">${esc(stats.online_devices || 0)}</strong>
          <span class="overview-note">${t('{count} offline lebih dari 10 menit', { count: esc(stats.offline_devices || 0) })}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Sinyal lemah (laporan modem)')}</span>
          <strong class="overview-value ${(stats.rx_warning || 0) + (stats.rx_critical || 0) ? 'text-danger' : ''}">${esc((stats.rx_warning || 0) + (stats.rx_critical || 0))}</strong>
          <span class="overview-note">${thresholdsKnown ? t('RX &le; {good} dBm; kritis &le; {alarm} dBm: {n} modem', { good: esc(thr(thresholds.good)), alarm: esc(thr(thresholds.alarm)), n: esc(stats.rx_critical || 0) }) : t('ambang sinyal belum terbaca dari pengaturan')}${weakSummary ? ` • ${esc(weakSummary)}` : ''}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Antrean tugas')}</span>
          <strong class="overview-value">${esc(queue.pending + queue.running)}</strong>
          <span class="overview-note">${t('{pending} menunggu · {running} berjalan · {failed} gagal', { pending: esc(queue.pending), running: esc(queue.running), failed: esc(queue.failed) })}${stats.generated_at ? ` · ${t('data {time}', { time: esc(formatDateTime(stats.generated_at)) })}` : ''}${state.role === 'admin' ? ` · <button type="button" class="overview-link" data-action="go" data-page="acs" data-tab="tasks">${t('Lihat daftar tugas')}</button>` : ''}</span>
        </div>
      </section>

      <div class="dashboard-layout">
        <section class="panel dashboard-span-7" data-card-id="sinyal" style="${dashOrderStyle('sinyal')}">
          <div class="panel-head">
            <div>
              <h2>${t('Kekuatan sinyal modem (RX)')}</h2>
              <p>${t('RX adalah sinyal yang masuk ke modem, berdasarkan laporan modem. Makin dekat ke 0 makin bagus; makin negatif makin lemah.')}</p>
            </div>
            <span class="panel-unit">dBm</span>
            ${dashMoveHtml('sinyal')}
          </div>
          <div class="panel-body">
            <div class="spectrum-bar" role="img" aria-label="${t('Kekuatan sinyal modem (RX)')}">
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
                <div><strong>${t('Baik')}</strong><small>${t('&le; {from} dan &gt; {to} dBm', { from: esc(thr(thresholds.optimal)), to: esc(thr(thresholds.good)) })}</small></div>
                <b>${esc(stats.rx_good || 0)}</b>
              </div>
              <div class="quality-item">
                <span class="legend-dot warning"></span>
                <div><strong>${t('Waspada')}</strong><small>${t('&le; {from} dan &gt; {to} dBm', { from: esc(thr(thresholds.good)), to: esc(thr(thresholds.alarm)) })}</small></div>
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

        <section class="panel dashboard-span-5" data-card-id="merek" style="${dashOrderStyle('merek')}">
          <div class="panel-head">
            <div>
              <h2>${t('Merek modem')}</h2>
              <p>${t('Jumlah modem tiap merek, sama seperti saringan merek di halaman Perangkat')}</p>
            </div>
            ${dashMoveHtml('merek')}
          </div>
          <div class="panel-body">
            ${vendors.length === 0
              ? `<p class="empty-inline">${t('Belum ada perangkat terdaftar.')}</p>`
              : `<div class="vendor-list">
                  ${vendors.map((vendor, vendorIndex) => `
                    <div class="vendor-row">
                      <div class="vendor-row-head">
                        <strong>${esc(vendor.name || '-')}</strong>
                        <span class="mono">${t('{count} unit · {percent}%', { count: esc(vendor.count || 0), percent: vendorPercents[vendorIndex] })}</span>
                      </div>
                      <div class="bar-track">
                        <div class="bar-fill" style="width:${percent(vendor.count)}%"></div>
                      </div>
                    </div>`).join('')}
                </div>`}
          </div>
        </section>


        <section class="panel dashboard-span-12" data-card-id="kesehatan" style="${dashOrderStyle('kesehatan')}">
          <div class="panel-head"><div><h2>${t('Kesehatan ACS')}</h2><p>${t('Versi {version} · aktif {uptime} · inform terakhir {last}', { version: healthResp?.version || '-', uptime: fmtUptime(healthResp?.uptime_secs), last: health.last_inform ? formatDateTime(health.last_inform) : '-' })}</p></div>${state.role === 'admin' ? `<a class="btn btn-ghost btn-sm" href="/api/report.csv" download>${t('Laporan CSV')}</a>` : ''}${dashMoveHtml('kesehatan')}</div>
          <div class="panel-body"><div class="health-grid">
            <span>DB <strong>${fmtBytes(health.db_bytes)}</strong></span><span>WAL <strong>${fmtBytes(health.wal_bytes)}</strong></span>
            <span>${t('Tugas menunggu/berjalan/gagal')} <strong>${queue.pending}/${queue.running}/${queue.failed}</strong></span>
            <span>${t('Fault CWMP (total riwayat, bukan tugas gagal)')} <strong>${health.total_faults||0}</strong></span>
            <span>${t('Modem baru 24 jam')} <strong>${health.new_devices_24h||0}</strong></span>
            <span>${t('Nomor seri dobel')} <strong>${health.duplicate_serial_groups||0}</strong></span>
            <span>${t('Sinyal (RX) memburuk 24 jam')} <strong>${health.rx_worsening_24h||0}</strong></span>
            <span>${t('Versi pembaruan (firmware) terbanyak — semua modem, tanpa kelompok model')} <strong>${esc((health.firmware_inventory||[]).slice(0,3).map(f=>`${f.name || '-'} (${f.count || 0})`).join(' · ') || '-')}</strong></span>
          </div></div>
        </section>
        <section class="panel dashboard-span-12" data-card-id="perhatian" style="${dashOrderStyle('perhatian')}">
          <div class="panel-head">
            <div>
              <h2>${t('Perangkat perlu perhatian')}</h2>
              <p>${t('Sinyal lemah: RX &le; {good} dBm (kritis &le; {alarm} dBm), perlu dicek kabel/ODP-nya', { good: esc(thr(thresholds.good)), alarm: esc(thr(thresholds.alarm)) })}</p>
            </div>
            <span class="tag tag-off">${t('{count} perangkat', { count: esc((stats.rx_warning || 0) + (stats.rx_critical || 0)) })}</span>
            ${dashMoveHtml('perhatian')}
          </div>
          ${criticalDevices.length === 0
            ? `<div class="panel-body"><p class="empty-state good">${t('Bagus, tidak ada modem yang sinyalnya lemah (RX &le; {good} dBm).', { good: esc(thr(thresholds.good)) })}</p></div>`
            : `<div class="table-wrap">
                <table class="fit-table attention-table">
                  <thead>
                    <tr>
                      <th>${t('Aksi')}</th>
                      <th>${t('Model')}</th>
                      <th>${t('Nomor seri')}</th>
                      <th>${t('Akun internet (PPPoE)')}</th>
                      <th>${t('Sinyal masuk RX (Modem | OLT)')}</th>
                      <th>${t('Suhu')}</th>
                      <th>${t('Nama WiFi (SSID)')}</th>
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
                        <td><strong>${esc(device.model_name || '-')}</strong></td>
                        <td class="mono">${esc(device.serial_number || '-')}</td>
                        <td>${esc(device.pppoe_username || '-')}</td>
                        <td>${device.rx_compare
                          ? rxCompareHtml(device.rx_compare, { fallbackModemRx: device.rx_power })
                          : `${rxMeter(device.rx_power, thresholdsKnown ? thresholds : null, device.id)}<span class="rx-source-note">${t('Sumber: laporan modem')}</span>`}</td>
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
