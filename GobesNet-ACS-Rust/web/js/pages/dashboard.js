import { api, currentRenderSeq, readLastGood, renderStale, retryDelayMs, storeLastGood, weakConfirmedSummaryText } from '../core/api.js?v=0.3.34';
import { icon } from '../core/icons.js?v=0.3.34';
import { formatDateTime, formatNumber, t } from '../core/i18n.js?v=0.3.34';
import { state } from '../core/state.js?v=0.3.34';
import { esc, liveAgeHtml, primarySsidInfo, queueCountsOf, queueLabelText, rxCompareHtml, rxMeter, snapshotFreshness, snapshotStampHtml, temperatureText } from '../core/utils.js?v=0.3.34';
import { dashMoveHtml, dashOrderStyle } from '../core/ui-prefs.js?v=0.3.34';

// Akar bug audit 0.3.21 (angka 0 + "ambang belum terbaca" >35 detik):
// timeout /api/stats mengembalikan { ok:false } lalu tetap dirender
// seolah data kosong, dan /api/system-health tanpa timeout membuat
// Promise.all menggantung. Sekarang: data terakhir tampil dulu
// berlabel basi + jam, fetch gagal/timeout dicoba lagi otomatis
// dengan jeda, dan 0 hanya tampil bila server benar-benar mengirim 0.
let dashGeneration = 0;
let dashRetryTimer = null;

function dashScope() {
  return `${state.user || ''}|${state.role || ''}`;
}

function statsUsable(stats) {
  return Boolean(stats) && stats.ok !== false
    && Number.isFinite(Number(stats.total_devices))
    && stats.total_devices !== null && stats.total_devices !== undefined;
}

function scheduleDashRetry(view, generation, attempt) {
  // Mode Manual wajib benar-benar manual: tidak ada coba-lagi
  // otomatis diam-diam; banner menyatakan itu + tombol muat ulang.
  if (state.autoPollOn === false) return;
  if (dashRetryTimer) clearTimeout(dashRetryTimer);
  dashRetryTimer = setTimeout(() => {
    dashRetryTimer = null;
    if (generation !== dashGeneration || state.page !== 'dashboard' || !view.isConnected) return;
    renderDashboard(view, { attempt: attempt + 1 }).catch(() => {});
  }, retryDelayMs(attempt));
}

export async function renderDashboard(view, { attempt = 0, force = false } = {}) {
  const seq = currentRenderSeq();
  const generation = ++dashGeneration;
  if (dashRetryTimer) { clearTimeout(dashRetryTimer); dashRetryTimer = null; }
  const scope = dashScope();
  const cachedStats = readLastGood('dashboard-stats', scope);
  const cachedHealth = readLastGood('dashboard-health', scope);
  // Navigasi cepat (mis. dari Briefing) tidak membatalkan dasbor sampai
  // kosong: render yang sah langsung melukis data terakhir, dan hasil
  // fetch lama yang kalah race dibuang karena render penggantinya
  // sudah melukis cache yang sama.
  // Sudah ada tampilan dasbor (muat ulang otomatis): pertahankan isi
  // yang sedang dibaca, jangan lukis cache lalu data segar bergantian.
  const alreadyPainted = Boolean(view.querySelector('.dashboard-page[data-dashboard-ready]'));
  if (cachedStats && statsUsable(cachedStats.data) && !alreadyPainted) {
    paintDashboard(view, cachedStats.data, cachedHealth?.data || null,
      { staleAt: cachedStats.at, loading: true });
  }
  const [stats, healthResp] = await Promise.all([
    // Muat ulang manual memaksa snapshot segar (?force=1); backend
    // lama yang belum mengenalnya tetap menjawab snapshot terakhir
    // dan banner di bawah menyatakannya jujur bila masih basi.
    api(force ? '/api/stats?force=1' : '/api/stats',
      { timeoutMs: force ? 20000 : 12000, ...(force ? { cache: 'no-store' } : {}) }).catch(() => null),
    api('/api/system-health', { timeoutMs: 8000 }).catch(() => null),
  ]);
  if (renderStale(seq) || generation !== dashGeneration || state.page !== 'dashboard') return;
  const healthUsable = Boolean(healthResp) && healthResp.ok !== false;
  if (healthUsable) storeLastGood('dashboard-health', scope, healthResp);
  if (!statsUsable(stats)) {
    if (cachedStats && statsUsable(cachedStats.data) && alreadyPainted) {
      const banner = view.querySelector('[data-dash-banner]');
      if (banner) {
        banner.hidden = false;
        banner.innerHTML = `${esc(dashStaleText(cachedStats.data, cachedStats.at, true))} <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${t('Coba muat ulang lagi')}</button>`;
      }
    } else if (cachedStats && statsUsable(cachedStats.data)) {
      paintDashboard(view, cachedStats.data,
        healthUsable ? healthResp : (cachedHealth?.data || null),
        { staleAt: cachedStats.at, retrying: true });
    } else {
      paintDashboardUnavailable(view);
    }
    scheduleDashRetry(view, generation, attempt);
    return;
  }
  storeLastGood('dashboard-stats', scope, stats);
  // Tiba di Dasbor dengan snapshot basi: segarkan otomatis sekali
  // (force) tanpa menunggu muat ulang berkala; Mode Manual tetap
  // manual, label umur jujur tetap tampil selama menunggu.
  if (!force && attempt === 0 && state.autoPollOn !== false
      && snapshotFreshness(stats.generated_at).status === 'stale') {
    paintDashboard(view, stats, healthUsable ? healthResp : (cachedHealth?.data || null),
      { staleAt: Date.parse(stats.generated_at) || Date.now(), loading: true });
    renderDashboard(view, { attempt: 1, force: true }).catch(() => {});
    return;
  }
  const forceFailed = force && snapshotFreshness(stats.generated_at).status !== 'fresh';
  paintDashboard(view, stats, healthUsable ? healthResp : (cachedHealth?.data || null),
    { ...(healthUsable ? {} : { healthStaleAt: cachedHealth?.at || null }), forceFailed });
}

// Satu jam data per snapshot Dasbor: banner memakai waktu data
// server (generated_at, jam yang sama dengan catatan antrean),
// bukan jam simpan browser; label basi/segar mengikuti umur jam
// itu (ambang sama Pusat/TV: segar <= 90 detik).
function dashStaleText(stats, fallbackAt, retrying) {
  const generatedMs = stats?.generated_at ? Date.parse(stats.generated_at) : NaN;
  const snapshotMs = Number.isFinite(generatedMs) ? generatedMs : fallbackAt;
  const next = retrying
    ? (state.autoPollOn === false
      ? t('Server belum menjawab. Mode manual: halaman ini tidak mencoba lagi otomatis; tekan Muat ulang untuk mencoba lagi.')
      : t('Server belum menjawab; mencoba lagi otomatis.'))
    : t('Memuat data segar…');
  if (!Number.isFinite(snapshotMs)) {
    return t('Menampilkan data terakhir; waktu datanya belum diketahui. {next}', { next });
  }
  const ageSecs = Math.max(0, Math.floor((Date.now() - snapshotMs) / 1000));
  const time = formatDateTime(new Date(snapshotMs).toISOString());
  return ageSecs <= 90
    ? t('Menampilkan data terakhir {time} (masih segar). {next}', { time, next })
    : t('Menampilkan data terakhir {time} (basi). {next}', { time, next });
}

function paintDashboardUnavailable(view) {
  view.innerHTML = `
    <div class="page dashboard-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Ringkasan jaringan')}</h1>
          <p>${t('Lihat cepat: berapa modem online, sinyal mana yang lemah, dan perintah yang masih antre.')}</p>
        </div>
        <div class="page-header-actions">
          <button type="button" class="icon-button" data-action="reload-page"
            title="${t('Muat ulang sekarang')}" aria-label="${t('Muat ulang sekarang')}">
            ${icon('refresh', 'icon-sm')}
          </button>
        </div>
      </header>
      <p class="snapshot-stamp-line">${snapshotStampHtml(null, { manual: state.autoPollOn === false })}</p>
      <p class="stale-data-banner" role="alert">${state.autoPollOn === false
        ? t('Data dasbor belum tersedia dari server, jadi angka belum diketahui (bukan nol). Mode manual: halaman ini tidak mencoba lagi otomatis; tekan Coba muat ulang. Menu lain tetap bisa dipakai.')
        : t('Data dasbor belum tersedia dari server, jadi angka belum diketahui (bukan nol). Halaman ini mencoba lagi otomatis; menu lain tetap bisa dipakai.')}
        <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${t('Coba muat ulang')}</button></p>
    </div>`;
}

function paintDashboard(view, stats, healthResp, meta = {}) {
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
  const queueFromStats = queueCountsOf(stats);
  const queue = queueFromStats.pending === null && queueFromStats.running === null
    && queueFromStats.failed === null ? queueCountsOf(health) : queueFromStats;
  const thr = (value) => (value === null ? t('belum terbaca') : formatNumber(value, 1));
  // Hitungan dua sumber satu definisi dengan Pusat/TV: total
  // terkonfirmasi sudah termasuk kritis, tampil "4 terkonfirmasi
  // (3 lemah + 1 kritis)", bukan kritis ditambah terkonfirmasi.
  const weakSummary = weakConfirmedSummaryText(stats, stats.rx_critical);
  // Total lemah dari angka server bila dikirim (weak/rx_weak_total);
  // jumlah waspada+kritis hanya cadangan, bukan hitungan utama.
  const weakTotal = [stats.weak, stats.rx_weak_total, stats.weak_total]
    .find((v) => v != null && Number.isFinite(Number(v)));
  const weakCount = weakTotal != null ? Number(weakTotal)
    : (stats.rx_warning || 0) + (stats.rx_critical || 0);
  const healthKnown = Boolean(healthResp) && healthResp.ok !== false;
  const staleBannerText = meta.forceFailed
    ? t('Muat ulang belum menghasilkan data segar dari server; angka di bawah masih snapshot terakhir. Coba muat ulang lagi sebentar lagi.')
    : meta.staleAt
    ? dashStaleText(stats, meta.staleAt, meta.retrying)
    : meta.healthStaleAt
      ? t('Angka modem segar; bagian Kesehatan ACS memakai data terakhir {time} (basi) karena server belum menjawab bagian itu.', {
          time: formatDateTime(new Date(meta.healthStaleAt).toISOString()),
        })
      : '';
  const staleBanner = `<p class="stale-data-banner" role="status" data-dash-banner${staleBannerText ? '' : ' hidden'}>${esc(staleBannerText)}${meta.forceFailed || meta.retrying ? ` <button type="button" class="btn btn-ghost btn-sm" data-action="reload-page">${t('Coba muat ulang lagi')}</button>` : ''}</p>`;
  // Cap snapshot yang sama dengan Pusat/TV/Cindy: satu jam data
  // server untuk semua kartu di halaman ini + label mode manual.
  const snapshotStamp = `<p class="snapshot-stamp-line">${snapshotStampHtml(stats.generated_at, { manual: state.autoPollOn === false })}</p>`;
  const heavyStale = snapshotFreshness(stats.generated_at).heavyStale
    || (meta.staleAt ? snapshotFreshness(meta.staleAt).heavyStale : false);

  view.innerHTML = `
    <div class="page dashboard-page" data-dashboard-ready="true">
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
      ${snapshotStamp}
      ${staleBanner}

      <section class="overview-strip" aria-label="${t('Statistik utama')}">
        <div class="overview-cell">
          <span class="overview-label">${t('Total perangkat')}</span>
          <strong class="overview-value">${esc(stats.total_devices || 0)}</strong>
          <span class="overview-note">${t('{count} merek modem terdeteksi', { count: vendorCount })}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Sedang online')}</span>
          <strong class="overview-value text-accent">${esc(stats.online_devices || 0)}</strong>
          <span class="overview-note">${(() => {
            const belum = stats.belum_melapor_sejak_restart ?? stats.not_reported_since_restart ?? stats.belum_melapor_devices;
            return belum != null && Number.isFinite(Number(belum))
              ? t('{online} online + {belum} belum melapor sejak ACS restart + {offline} offline = {total} total', { online: esc(stats.online_devices || 0), belum: esc(belum), offline: esc(stats.offline_devices || 0), total: esc(stats.total_devices || 0) })
              : t('{count} offline lebih dari 10 menit', { count: esc(stats.offline_devices || 0) });
          })()}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Sinyal lemah (laporan modem)')}</span>
          <strong class="overview-value ${weakCount ? 'text-danger' : ''}">${esc(weakCount)}</strong>
          <span class="overview-note">${thresholdsKnown
            ? (weakSummary
              ? t('dari laporan modem saja: RX &le; {good} dBm; kritis &le; {alarm} dBm', { good: esc(thr(thresholds.good)), alarm: esc(thr(thresholds.alarm)) })
              : t('RX &le; {good} dBm; kritis &le; {alarm} dBm: {n} modem', { good: esc(thr(thresholds.good)), alarm: esc(thr(thresholds.alarm)), n: esc(stats.rx_critical || 0) }))
            : t('ambang sinyal belum terbaca dari pengaturan')}${weakSummary ? ` • ${esc(weakSummary)}` : ''}</span>
        </div>
        <div class="overview-cell">
          <span class="overview-label">${t('Antrean tugas')}</span>
          <strong class="overview-value">${queue.queue === null ? esc(t('belum terbaca')) : esc(queue.queue)}</strong>
          <span class="overview-note">${esc(queueLabelText(queue))}${stats.generated_at ? ` · ${t('data {time}', { time: esc(formatDateTime(stats.generated_at)) })}` : ''}${state.role === 'admin' ? ` · <button type="button" class="overview-link" data-action="go" data-page="acs" data-tab="tasks">${t('Lihat daftar tugas')}</button>` : ''}</span>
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
              ? `<p class="empty-inline">${heavyStale ? t('Pada data terakhir belum ada merek terbaca; keadaan sekarang belum diketahui karena data sudah basi berat.') : t('Belum ada perangkat terdaftar.')}</p>`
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
          <div class="panel-head"><div><h2>${t('Kesehatan ACS')}</h2><p>${healthKnown ? t('Versi {version} · aktif {uptime} · inform terakhir {last}', { version: healthResp?.version || '-', uptime: fmtUptime(healthResp?.uptime_secs), last: health.last_inform ? formatDateTime(health.last_inform) : '-' }) : t('Bagian ini belum terbaca dari server; angka di bawah belum diketahui, bukan nol.')}${healthKnown && health.last_inform ? ` (${liveAgeHtml(health.last_inform, 'age')})` : ''}${healthKnown && (healthResp?.generated_at || health.generated_at) ? ` · ${liveAgeHtml(healthResp?.generated_at || health.generated_at, 'stamp')}` : ''}</p></div>${state.role === 'admin' ? `<a class="btn btn-ghost btn-sm" href="/api/report.csv" download>${t('Laporan CSV')}</a>` : ''}${dashMoveHtml('kesehatan')}</div>
          <div class="panel-body"><div class="health-grid">
            <span>${t('Ukuran data panel')} <strong>${healthKnown ? fmtBytes(health.db_bytes) : '-'}</strong></span><span>${t('Catatan sementara data')} <strong>${healthKnown ? fmtBytes(health.wal_bytes) : '-'}</strong></span>
            <span>${t('Antrean tugas')} <strong>${esc(queueLabelText(queue))}</strong></span>
            <span>${t('Gangguan jalur modem (total riwayat, bukan tugas gagal)')} <strong>${healthKnown ? (health.total_faults ?? '-') : '-'}</strong></span>
            <span>${t('Modem baru 24 jam')} <strong>${healthKnown ? (health.new_devices_24h ?? '-') : '-'}</strong></span>
            <span>${t('Nomor seri dobel')} <strong>${healthKnown ? (health.duplicate_serial_groups ?? '-') : '-'}</strong></span>
            <span>${t('Sinyal (RX) memburuk 24 jam')} <strong>${healthKnown ? (health.rx_worsening_24h ?? '-') : '-'}</strong></span>
            <span>${t('Versi pembaruan (firmware) terbanyak — semua modem, tanpa kelompok model')} <strong>${esc((health.firmware_inventory||[]).slice(0,3).map(f=>`${f.name || '-'} (${f.count || 0})`).join(' · ') || '-')}</strong></span>
          </div></div>
        </section>
        <section class="panel dashboard-span-12" data-card-id="perhatian" style="${dashOrderStyle('perhatian')}">
          <div class="panel-head">
            <div>
              <h2>${t('Perangkat perlu perhatian')}</h2>
              <p>${t('Sinyal lemah: RX &le; {good} dBm (kritis &le; {alarm} dBm), perlu dicek kabel/ODP-nya', { good: esc(thr(thresholds.good)), alarm: esc(thr(thresholds.alarm)) })}</p>
            </div>
            <span class="tag tag-off">${t('{count} perangkat', { count: esc(weakCount) })}</span>
            ${dashMoveHtml('perhatian')}
          </div>
          ${criticalDevices.length === 0
            ? `<div class="panel-body"><p class="empty-state${heavyStale ? '' : ' good'}">${heavyStale
              ? t('Pada data terakhir tidak ada modem sinyal lemah, tetapi keadaan sekarang belum diketahui karena data sudah basi berat. Muat ulang untuk memastikan.')
              : t('Bagus, tidak ada modem yang sinyalnya lemah (RX &le; {good} dBm).', { good: esc(thr(thresholds.good)) })}</p></div>`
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
                        <td class="mono">${esc(temperatureText(device.temperature))}</td>
                        <td>${(() => { const info = primarySsidInfo(device); return info.primary ? `${esc(info.primary)}${info.others ? ` <span class="wifi-ssid-more">${t('+{count} SSID lain', { count: info.others })}</span>` : ''}` : '-'; })()}</td>
                      </tr>`).join('')}
                  </tbody>
                </table>
              </div>`}
        </section>
      </div>
    </div>`;
}
