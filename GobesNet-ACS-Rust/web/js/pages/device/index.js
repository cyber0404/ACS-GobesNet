import { api } from '../../core/api.js?v=0.1.19';
import { icon } from '../../core/icons.js?v=0.1.19';
import { state } from '../../core/state.js?v=0.1.19';
import { esc, formatUptime, isOnline } from '../../core/utils.js?v=0.1.19';
import { t } from '../../core/i18n.js?v=0.1.19';
import { createDeviceContext } from './context.js?v=0.1.19';
import { bandBreakdownHtml, formatDbm } from './derive.js?v=0.1.19';
import { renderSummaryTab } from './tabs/summary.js?v=0.1.19';
import { renderWanTab } from './tabs/wan.js?v=0.1.19';
import { renderWlanTab } from './tabs/wlan.js?v=0.1.19';
import { renderLanTab } from './tabs/lan.js?v=0.1.19';
import { renderUserTab } from './tabs/user.js?v=0.1.19';
import { renderDiagTab } from './tabs/diag.js?v=0.1.19';
import { renderParamsTab } from './tabs/params.js?v=0.1.19';
import { renderTasksTab } from './tabs/tasks.js?v=0.1.19';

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

function tabButton(tab, label, iconName, activeTab, count) {
  return `
    <button
      type="button"
      class="detail-tab ${activeTab === tab ? 'active' : ''}"
      role="tab"
      aria-selected="${activeTab === tab}"
      data-action="set-detail-tab"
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

export async function renderDeviceDetail(view) {
  if (!state.deviceId) {
    view.innerHTML = `
      <div class="detail-shell">
        <div class="detail-empty-card">
          <p class="empty-state">${t('Perangkat tidak ditemukan.')}</p>
        </div>
      </div>`;
    return;
  }

  const [response, rxHistoryResponse] = await Promise.all([
    api('/api/devices/' + encodeURIComponent(state.deviceId)),
    api('/api/devices/' + encodeURIComponent(state.deviceId) + '/rx-history?limit=288').catch(() => ({ items: [] })),
  ]);
  const device = response.device;
  const params = response.parameters || [];
  const tasks = response.tasks || [];

  if (!device) {
    view.innerHTML = `
      <div class="detail-shell">
        <div class="detail-empty-card">
          <p class="empty-state">${t('Perangkat tidak ditemukan.')}</p>
          <button type="button" class="detail-action-btn" data-action="go" data-page="devices">
            ${icon('back', 'icon-sm')} ${t('Kembali')}
          </button>
        </div>
      </div>`;
    return;
  }

  const context = createDeviceContext(device, params, tasks, response.thresholds, response.profile, rxHistoryResponse.items || [], response.note || '', response);
  const { optical, wifi } = context;
  const online = isOnline(device.last_inform);
  const txPowerLabel = optical.tx != null
    ? t('TX {value}', { value: formatDbm(optical.tx, true) })
    : t('TX -');
  const rxTone = optical.rx == null
    ? ''
    : optical.rx <= context.thresholds.alarm
      ? 'text-danger'
      : optical.rx <= context.thresholds.good
        ? 'text-warn'
        : 'text-accent';
  const ponLabel = ({'1':'EPON','2':'GPON','3':'XG-PON','4':'XPON'}[String(device.pon_mode||'').trim()] || device.pon_mode || device.data_model || '-');

  view.innerHTML = `
    <div class="detail-shell">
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
              <h1 class="detail-hero-title">${t('Device Detail')}</h1>
              <p class="detail-hero-sub">
                <span class="mono">${esc(device.serial_number || device.id)}</span>
                <span class="detail-dot">·</span>
                ${esc(device.model_name || device.product_class || '-')}
              </p>
            </div>
          </div>
          <div class="detail-hero-right">
            <span class="detail-status ${online ? 'online' : 'offline'}">
              <span class="detail-status-dot" aria-hidden="true"></span>
              ${online ? t('Online') : t('Offline')}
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
        ${actionButton('summon-device', t('Summon'), 'zap', device.id, 'primary', t('Kirim Connection Request ke perangkat'))}
        ${actionButton('refresh-device', t('Refresh Parameters'), 'refresh', device.id, '', t('Antrekan Refresh Parameters saat Inform'))}
        ${actionButton('full-scan-device', t('Full scan'), 'scan', device.id, '', t('Tarik seluruh pohon parameter'))}
        ${actionButton('push-firmware', t('Firmware'), 'upload', device.id, '', t('Kirim URL firmware ke perangkat'))}
        ${actionButton('reboot-device', t('Reboot'), 'power', device.id, '', t('Reboot ONT'))}
        ${actionButton('print-device-label', t('Label modem'), 'tag', device.id, '', t('Cetak label serial/PPPoE/SSID'))}
        ${actionButton('factory-reset-device', t('Factory reset'), 'alert', device.id, '', t('Factory reset ONT'))}
      </div>

      <section class="detail-metrics" aria-label="${t('Ringkasan metrik perangkat')}">
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Optical power')}</span>
            ${icon('signal', 'icon-sm')}
          </div>
          <div class="detail-metric-value ${rxTone}">
            ${optical.rx != null ? esc(formatDbm(optical.rx)) : '-'}
          </div>
          <div class="detail-metric-note">${esc(txPowerLabel)}</div>
        </article>
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Suhu transceiver')}</span>
            ${icon('therm', 'icon-sm')}
          </div>
          <div class="detail-metric-value">
            ${optical.temperature != null ? `${esc(Number(optical.temperature).toFixed(1))} °C` : '-'}
          </div>
          <div class="detail-metric-note">
            ${optical.biasCurrent != null
              ? t('Bias {value} mA', { value: esc(Number(optical.biasCurrent).toFixed(2)) })
              : t('Bias -')}
          </div>
        </article>
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Client WiFi aktif')}</span>
            ${icon('users', 'icon-sm')}
          </div>
          <div class="detail-metric-value text-info">${esc(wifi.activeClientCount)}</div>
          <div class="detail-metric-note">${bandBreakdownHtml(wifi.clientsByBand)}</div>
        </article>
        <article class="detail-metric">
          <div class="detail-metric-label">
            <span>${t('Uptime / PON mode')}</span>
            ${icon('clock', 'icon-sm')}
          </div>
          <div class="detail-metric-value">${formatUptime(device.uptime_seconds)}</div>
          <div class="detail-metric-note">${esc(ponLabel)}</div>
        </article>
      </section>

      <section class="detail-tabs-card">
        <div class="detail-tabs" role="tablist" aria-label="${t('Bagian detail perangkat')}">
          ${tabButton('summary', t('Summary'), 'grid', state.tab)}
          ${tabButton('wan', t('WAN'), 'globe', state.tab)}
          ${tabButton('wlan', t('WLAN'), 'wifi', state.tab)}
          ${tabButton('lan', t('LAN'), 'lan', state.tab)}
          ${tabButton('user', t('User'), 'key', state.tab)}
          ${tabButton('diag', t('Diagnostik'), 'radio', state.tab)}
          ${tabButton('params', t('Semua parameter'), 'list', state.tab, params.length)}
          ${tabButton('tasks', t('Tasks'), 'check', state.tab, tasks.length)}
        </div>
        <div id="tabBody" class="detail-tab-content"></div>
      </section>
    </div>`;

  const tabBody = document.querySelector('#tabBody');
  const renderer = TAB_RENDERERS[state.tab] || renderSummaryTab;
  if (tabBody) tabBody.innerHTML = renderer(context);
}
