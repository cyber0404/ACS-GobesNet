import { api, currentRenderSeq, renderStale} from '../../core/api.js?v=0.3.36';
import { icon } from '../../core/icons.js?v=0.3.36';
import { state } from '../../core/state.js?v=0.3.36';
import { deviceOnlineInfo, esc, formatUptime, liveAgeHtml, rxLevel, snapshotStampHtml, temperatureText } from '../../core/utils.js?v=0.3.36';
import { formatNumber, t } from '../../core/i18n.js?v=0.3.36';
import { createDeviceContext } from './context.js?v=0.3.36';
import { bandBreakdownHtml, formatDbm } from './derive.js?v=0.3.36';
import { renderSummaryTab } from './tabs/summary.js?v=0.3.36';
import { renderWanTab } from './tabs/wan.js?v=0.3.36';
import { renderWlanTab } from './tabs/wlan.js?v=0.3.36';
import { renderLanTab } from './tabs/lan.js?v=0.3.36';
import { renderUserTab } from './tabs/user.js?v=0.3.36';
import { renderDiagTab } from './tabs/diag.js?v=0.3.36';
import { renderParamsTab } from './tabs/params.js?v=0.3.36';
import { renderTasksTab } from './tabs/tasks.js?v=0.3.36';

const TAB_RENDERERS = {
  summary: renderSummaryTab,
  wan: renderWanTab,
  wlan: renderWlanTab,
  lan: renderLanTab,
  user: renderUserTab,
  diag: renderDiagTab,
  params: renderParamsTab,
  tasks: renderTasksTab,
};

function tabButton(tab, label, iconName, activeTab, count, countTitle = '') {
  return `
    <button
      type="button"
      class="detail-tab ${activeTab === tab ? 'active' : ''}"
      role="tab"
      aria-selected="${activeTab === tab}"
      data-action="set-detail-tab"
      ${countTitle ? `title="${esc(countTitle)}"` : ''}
      data-tab="${tab}">
      ${iconName ? icon(iconName, 'icon-sm') : ''}
      <span>${label}</span>
      ${count !== undefined ? `<span class="detail-tab-count">${count}</span>` : ''}
    </button>`;
}

function actionButton(action, label, iconName, id, extraClass = '', title = '') {
  return `
    <button
      type="button"
      class="detail-action-btn ${extraClass}"
      ${title ? `title="${esc(title)}"` : ''}
      data-action="${action}"
      data-id="${esc(id)}">
      ${icon(iconName, 'icon-sm')} ${label}
    </button>`;
}

export async function renderDeviceDetail(view, { force = false } = {}) {
  const seq = currentRenderSeq();
  if (!state.deviceId) {
    view.innerHTML = `
      <div class="detail-shell">
        <div class="detail-empty-card">
          <p class="empty-state">${t('Modem tidak ditemukan.')}</p>
          <button type="button" class="detail-action-btn" data-action="go" data-page="devices">
            ${icon('back', 'icon-sm')} ${t('Kembali ke daftar modem')}
          </button>
        </div>
      </div>`;
    return;
  }

  const [response, rxHistoryResponse] = await Promise.all([
    api('/api/devices/' + encodeURIComponent(state.deviceId),
      { timeoutMs: 20000, ...(force ? { cache: 'no-store' } : {}) }),
    api('/api/devices/' + encodeURIComponent(state.deviceId) + '/rx-history?limit=288',
      { timeoutMs: 15000, ...(force ? { cache: 'no-store' } : {}) }).catch(() => ({ items: [] })),
  ]);
  if (renderStale(seq)) return;
  const device = response.device;
  const params = response.parameters || [];
  const tasks = response.tasks || [];

  if (!device) {
    view.innerHTML = `
      <div class="detail-shell">
        <div class="detail-empty-card">
          <p class="empty-state">${t('Modem tidak ditemukan.')}</p>
          <button type="button" class="detail-action-btn" data-action="go" data-page="devices">
            ${icon('back', 'icon-sm')} ${t('Kembali')}
          </button>
        </div>
      </div>`;
    return;
  }

  const tabLabels = {
    summary: t('INFO'), wan: t('Internet (WAN)'), wlan: t('WiFi (WLAN)'), lan: t('Perangkat di rumah (LAN)'),
    user: t('Akun modem'), diag: t('Tes koneksi'), params: t('Data teknis modem'), tasks: t('Riwayat perintah'),
  };
  // Detail dibuka: redaman basi (>5 menit) diminta segar ringan
  // sekali per modem per 5 menit, lalu halaman dimuat ulang sekali.
  // Viewer gagal diam-diam (hanya lihat), tidak ada spam summon.
  try {
    const rxAt = response.info?.rx_modem_at || response.rx_compare?.modem_at || device.rx_updated_at;
    const rxAge = rxAt ? (Date.now() - Date.parse(rxAt)) / 1000 : Infinity;
    const key = 'rx-refresh:' + device.id;
    const last = Number(sessionStorage.getItem(key) || 0);
    if (rxAge > 300 && Date.now() - last > 300000) {
      sessionStorage.setItem(key, String(Date.now()));
      api('/api/devices/' + encodeURIComponent(device.id) + '/refresh-rx', { method: 'POST' })
        .then((r) => {
          if (r?.queued && state.deviceId === device.id) {
            setTimeout(() => { if (state.deviceId === device.id) renderDeviceDetail(view, { force: true }); }, 5000);
          }
        }).catch(() => {});
    }
  } catch (_) {}
  const context = createDeviceContext(device, params, tasks, response.thresholds, response.profile, rxHistoryResponse.items || [], response.note || '', response);
  const { optical, wifi } = context;
  const onlineInfo = deviceOnlineInfo(device);
  const online = onlineInfo.state === 'online';
  const txPowerLabel = optical.tx != null
    ? t('Sinyal keluar (TX) {value}', { value: formatDbm(optical.tx, true) })
    : t('Sinyal keluar (TX) -');
  // Warna mengikuti label RX (histeresis sama), bukan ambang mentah.
  const heroRxLevel = rxLevel(optical.rx, context.thresholds, device.id);
  const rxTone = heroRxLevel === 'critical' ? 'text-danger'
    : heroRxLevel === 'warning' ? 'text-warn'
    : heroRxLevel ? 'text-accent' : '';
  // Jam sampel RX + label basi wajib terlihat di kartu metrik, bukan
  // hanya di tab ringkasan: angka lama tidak boleh terlihat segar.
  const rxCompare = response.rx_compare || {};
  const rxSampleAt = rxCompare.modem_at || response.info?.rx_modem_at || device.rx_updated_at || null;
  const rxStale = rxCompare.modem_stale === true;
  const rxSampleNote = rxSampleAt
    ? `${rxStale ? t('basi') + ' · ' : ''}${t('sampel modem')} ${liveAgeHtml(rxSampleAt, 'stamp')}`
    : t('jam sampel RX belum tercatat');
  const ponLabel = ({'1':'EPON','2':'GPON','3':'XG-PON','4':'XPON'}[String(device.pon_mode||'').trim()] || device.pon_mode || device.data_model || '-');

  view.innerHTML = `
    <div class="detail-shell${state.tab === 'summary' ? ' detail-shell-summary' : ''}">
      <section class="detail-hero">
        <div class="detail-hero-main">
          <div class="detail-hero-left">
            <button
              type="button"
              class="detail-back-btn"
              title="${t('Kembali ke daftar perangkat')}"
              aria-label="${t('Kembali ke daftar perangkat')}"
              data-action="go"
              data-page="devices">
              ${icon('back')}
            </button>
            <div class="detail-hero-text">
              <nav class="detail-breadcrumb" aria-label="${t('Jejak halaman')}">
                <button type="button" class="detail-breadcrumb-link" data-action="go" data-page="devices">${t('Perangkat')}</button>
                <span aria-hidden="true">/</span>
                <span>${t('Detail perangkat')}</span>
                <span aria-hidden="true">/</span>
                <span aria-current="page">${esc(tabLabels[state.tab] || tabLabels.summary)}</span>
              </nav>
              <h1 class="detail-hero-title">${t('Detail modem')}</h1>
              <p class="detail-hero-sub">
                <span class="mono">${esc(device.serial_number || device.id)}</span>
                <span class="detail-dot">·</span>
                ${esc(device.model_name || device.product_class || '-')}
              </p>
            </div>
          </div>
          <div class="detail-hero-right">
            <span class="detail-status ${online ? 'online' : 'offline'}" title="${esc(onlineInfo.note || '')}">
              <span class="detail-status-dot" aria-hidden="true"></span>
              ${esc(onlineInfo.label)}
            </span>
            <button
              type="button"
              class="detail-icon-btn"
              title="${t('Muat ulang detail perangkat')}"
              aria-label="${t('Muat ulang detail perangkat')}"
              data-action="reload-page">
              ${icon('refresh')}
            </button>
          </div>
        </div>
      </section>

      <div class="detail-actions">
        ${actionButton('summon-device', t('Panggil modem sekarang'), 'zap', device.id, 'primary', t('Suruh modem melapor saat ini juga (Summon / Connection Request)'))}
        ${actionButton('refresh-device', t('Ambil data terbaru modem'), 'refresh', device.id, '', t('Minta data terbaru saat modem melapor berikutnya'))}
        ${actionButton('full-scan-device', t('Ambil semua data modem'), 'scan', device.id, '', t('Ambil seluruh data teknis modem, lebih lama dari ambil data terbaru'))}
        ${actionButton('push-firmware', t('Kirim pembaruan (firmware)'), 'upload', device.id, '', t('Kirim file pembaruan ke modem'))}
        ${actionButton('reboot-device', t('Nyalakan ulang (reboot)'), 'power', device.id, 'is-warn', t('Modem mati lalu menyala lagi, internet pelanggan putus sebentar'))}
        ${actionButton('print-device-label', t('Label modem'), 'tag', device.id, '', t('Cetak label serial/PPPoE/SSID'))}
        ${actionButton('factory-reset-device', t('Reset pabrik'), 'alert', device.id, 'is-danger', t('Hati-hati: semua pengaturan modem kembali seperti baru, akun internet & WiFi harus diatur ulang'))}
      </div>
      <p class="snapshot-stamp-line">${context.snapshotAt
        ? snapshotStampHtml(context.snapshotAt, { manual: state.autoPollOn === false })
        : snapshotStampHtml(context.loadedAt, { manual: state.autoPollOn === false })
          + ` <span class="muted">${esc(t('(jam halaman dimuat; server belum mengirim jam snapshot detail)'))}</span>`}</p>
      <p class="page-help">${t('Aksi utama ada di tombol di atas: Panggil modem sekarang menyuruh modem melapor saat ini juga. Ganti nama dan kata sandi WiFi di tab WiFi, akun internet di tab Internet. RX adalah sinyal yang masuk ke modem, TX sinyal yang keluar.')}</p>

      <section class="detail-metrics" aria-label="${t('Ringkasan metrik perangkat')}">
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Sinyal masuk (RX)')}</span>
            ${icon('signal', 'icon-sm')}
          </div>
          <div class="detail-metric-value ${rxTone}">
            ${optical.rx != null ? esc(formatDbm(optical.rx)) : '-'}
          </div>
          <div class="detail-metric-note">${esc(txPowerLabel)}<br><span class="${rxStale ? 'text-warn' : 'muted'}">${rxSampleNote}</span></div>
        </article>
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Suhu modul optik')}</span>
            ${icon('therm', 'icon-sm')}
          </div>
          <div class="detail-metric-value">
            ${esc(temperatureText(optical.temperature))}
          </div>
          <div class="detail-metric-note">
            ${optical.biasCurrent != null
              ? t('Arus laser modul (bias) {value} mA', { value: esc(formatNumber(optical.biasCurrent, 2)) })
              : t('Arus laser modul (bias) -')}
          </div>
        </article>
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Perangkat terhubung WiFi')}</span>
            ${icon('users', 'icon-sm')}
          </div>
          <div class="detail-metric-value text-info">${esc(wifi.activeClientCount)}</div>
          <div class="detail-metric-note">${bandBreakdownHtml(wifi.clientsByBand)}</div>
        </article>
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Lama menyala modem / jenis PON')}</span>
            ${icon('clock', 'icon-sm')}
          </div>
          <div class="detail-metric-value">${formatUptime(device.uptime_seconds)}</div>
          <div class="detail-metric-note">${esc(ponLabel)} · ${t('uptime sejak reboot, bukan lama online di ACS')}</div>
        </article>
      </section>

      <section class="detail-tabs-card">
        <div class="detail-tabs" role="tablist" aria-label="${t('Bagian detail perangkat')}">
          ${tabButton('summary', t('INFO'), 'grid', state.tab)}
          ${tabButton('wan', t('Internet (WAN)'), 'globe', state.tab)}
          ${tabButton('wlan', t('WiFi (WLAN)'), 'wifi', state.tab)}
          ${tabButton('lan', t('Perangkat di rumah (LAN)'), 'lan', state.tab)}
          ${tabButton('user', t('Akun modem'), 'key', state.tab)}
          ${tabButton('diag', t('Tes koneksi'), 'radio', state.tab)}
          ${tabButton('params', t('Data teknis modem'), 'list', state.tab, params.length)}
          ${tabButton('tasks', t('Riwayat perintah'), 'check', state.tab, tasks.length, t('Angka = riwayat tugas terbaca, bukan antrean aktif'))}
        </div>
        <div id="tabBody" class="detail-tab-content"></div>
      </section>
    </div>`;

  const tabBody = document.querySelector('#tabBody');
  const renderer = TAB_RENDERERS[state.tab] || renderSummaryTab;
  if (tabBody) tabBody.innerHTML = renderer(context);
}
