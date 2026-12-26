import { $, beginRender, checkServerVersion, currentRenderSeq as currentSeq, setPageLoading, toast } from './core/api.js?v=0.3.34';
import { getAction, registerActions, setRenderer } from './core/actions.js?v=0.3.34';
import { checkAuth, login } from './core/auth.js?v=0.3.34';
import { applyLogo, syncBranding } from './core/branding.js?v=0.3.34';
import { applyStateFromLocation, syncUrlFromState } from './core/router.js?v=0.3.34';
import { pageTitles, state } from './core/state.js?v=0.3.34';
import { startAutoPoll, updateAutoPollUi } from './core/status.js?v=0.3.34';
import { esc, snapshotAgeText, snapshotFreshness, snapshotStampText } from './core/utils.js?v=0.3.34';
import { initI18n, localeCode, t } from './core/i18n.js?v=0.3.34';
import { handleUiEscape, initUiPrefs, openPalette, syncUiPrefsAfterAuth, uiActions } from './core/ui-prefs.js?v=0.3.34';

import { renderDashboard } from './pages/dashboard.js?v=0.3.34';
import { renderPusat, renderTv } from './pages/pusat.js?v=0.3.34';
import { renderDevices } from './pages/devices.js?v=0.3.34';
import { renderDeviceDetail } from './pages/device/index.js?v=0.3.34';
import { renderAcs } from './pages/acs.js?v=0.3.34';
import { renderFaults } from './pages/faults.js?v=0.3.34';
import { renderOlt } from './pages/olt.js?v=0.3.34';
import { renderMikrotik } from './pages/mikrotik.js?v=0.3.34';
import { renderBriefing } from './pages/briefing.js?v=0.3.34';
import { renderSettings } from './pages/settings/index.js?v=0.3.34';
import { renderImport } from './pages/import.js?v=0.3.34';
import { renderProfiles } from './pages/profiles.js?v=0.3.34';

import { acsActions } from './actions/acs.js?v=0.3.34';
import { appActions } from './actions/app.js?v=0.3.34';
import { deviceActions } from './actions/devices.js?v=0.3.34';
import { deviceDetailActions } from './actions/device-detail.js?v=0.3.34';
import { faultsActions, importActions } from './actions/misc.js?v=0.3.34';
import { settingsActions } from './actions/settings.js?v=0.3.34';
import { oltActions } from './actions/olt.js?v=0.3.34';
import { mikrotikActions } from './actions/mikrotik.js?v=0.3.34';
import { briefingActions } from './actions/briefing.js?v=0.3.34';
import { initCindy } from './cindy.js?v=0.3.34';

const PAGES = {
  dashboard: renderDashboard,
  pusat: renderPusat,
  tv: renderTv,
  devices: renderDevices,
  detail: renderDeviceDetail,
  acs: renderAcs,
  faults: renderFaults,
  olt: renderOlt,
  mikrotik: renderMikrotik,
  briefing: renderBriefing,
  settings: renderSettings,
  import: renderImport,
  profiles: renderProfiles,
};

let focusSnapshot = null;

function captureFocusState() {
  const element = document.activeElement;
  if (!element || !element.id) {
    focusSnapshot = null;
    return;
  }

  focusSnapshot = {
    id: element.id,
    start: typeof element.selectionStart === 'number' ? element.selectionStart : null,
    end: typeof element.selectionEnd === 'number' ? element.selectionEnd : null,
  };
}

function restoreFocusState() {
  if (!focusSnapshot) return;

  const element = document.getElementById(focusSnapshot.id);
  if (!element) return;

  element.focus({ preventScroll: true });
  if (
    focusSnapshot.start !== null
    && typeof element.setSelectionRange === 'function'
    && (element.tagName === 'INPUT' || element.tagName === 'TEXTAREA')
  ) {
    try {
      element.setSelectionRange(focusSnapshot.start, focusSnapshot.end);
    } catch (_) {}
  }
}

function updateChrome() {
  const activePage = state.page === 'detail' ? 'devices' : state.page === 'tv' ? 'pusat' : state.page;
  document.body.classList.toggle('tv-mode', state.page === 'tv');
  document.querySelectorAll('#nav button[data-page], .bottom-nav button[data-page]').forEach((button) => {
    const active = button.dataset.page === activePage;
    button.classList.toggle('active', active);
    if (active) button.setAttribute('aria-current', 'page');
    else button.removeAttribute('aria-current');
  });

  const title = $('#pageTitle');
  if (title) title.textContent = pageTitles[state.page] || 'Gobes Net ACS';
  document.title = `${pageTitles[state.page] || 'Gobes Net ACS'} · Gobes Net ACS`;

  document.body.classList.remove('sidebar-open');
  const sidebarToggle = $('#sidebarToggle');
  if (sidebarToggle) sidebarToggle.setAttribute('aria-expanded', 'false');
}

async function renderPage(options = {}) {
  const generation = beginRender();
  syncUrlFromState();
  captureFocusState();
  updateChrome();

  const view = $('#view');
  const renderer = PAGES[state.page] || renderDashboard;
  // Skeleton menggantikan isi lama sinkron, lalu beri browser dua frame
  // untuk benar-benar melukisnya sebelum fetch dimulai. Tanpa ini klik
  // menu/filter/detail bisa terlihat masih menampilkan konten lama.
  setPageLoading(true, { skeleton: Boolean(options.skeleton), title: pageTitles[state.page] || '' });
  try {
    if (options.skeleton) {
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      if (generation !== currentSeq()) return;
    }
    await renderer(view, options);
    if (generation !== currentSeq()) return;
  } catch (error) {
    if (generation !== currentSeq()) return;
    console.error(error);
    view.innerHTML = `
      <section class="card">
        <p class="empty-state">${t('Gagal memuat halaman: {error}', { error: esc(error?.message || t('kesalahan tidak diketahui')) })}</p>
        <p class="empty-state">${t('Data belum diketahui, bukan kosong. Coba muat ulang; bila server lambat, tunggu sebentar lalu coba lagi.')}</p>
        <div class="row-wrap"><button type="button" class="btn btn-sm" data-action="reload-page">${t('Coba muat ulang')}</button></div>
      </section>`;
    toast(t('Gagal memuat halaman'), 'error');
  } finally {
    // Loading selalu hilang untuk render terakhir (data tampil maupun error);
    // render lama tidak menghapus loading milik render yang lebih baru.
    if (generation === currentSeq()) setPageLoading(false);
  }
  if (generation !== currentSeq()) return;
  syncUrlFromState();
  restoreFocusState();
  updateAutoPollUi();
}

function reportError(error) {
  console.error(error);
  toast(error?.message || t('Terjadi kesalahan'), 'error');
}

function bindEvents() {
  $('#globalSearch')?.setAttribute('aria-keyshortcuts', 'Control+K Meta+K');
  window.addEventListener('popstate', async () => {
    if (document.body.classList.contains('auth-locked')) return;
    applyStateFromLocation();
    await renderPage({ skeleton: true });
  });

  document.addEventListener('click', async (event) => {
    if (!event.target.closest('.global-search-wrap')) {
      if (window.__hideGlobalSuggest) window.__hideGlobalSuggest();
      else { const suggest = document.querySelector('#globalSearchSuggest'); if (suggest) { suggest.hidden = true; suggest.innerHTML = ''; } }
    }
    // Sidebar overlay (layar sempit) wajib tertutup seketika saat menu
    // diklik, sebelum fetch halaman baru dimulai.
    if (event.target.closest('#nav [data-action="go"], .brand[data-action="go"]')) {
      document.body.classList.remove('sidebar-open');
      const toggle = $('#sidebarToggle');
      if (toggle) toggle.setAttribute('aria-expanded', 'false');
    }
    const element = event.target.closest('[data-action]');
    if (!element || element.disabled) return;

    const handler = getAction(element.dataset.action);
    if (!handler) return;

    if (element.tagName === 'A') event.preventDefault();

    try {
      await handler(element, event);
    } catch (error) {
      reportError(error);
    }
  });

  document.addEventListener('change', async (event) => {
    const element = event.target.closest('[data-change]');
    if (!element) return;

    const handler = getAction(element.dataset.change);
    if (!handler) return;

    try {
      await handler(element, event);
    } catch (error) {
      reportError(error);
    }
  });

  document.addEventListener('input', async (event) => {
    const element = event.target.closest('[data-input]');
    if (!element) return;

    const handler = getAction(element.dataset.input);
    if (!handler) return;

    try {
      await handler(element, event);
    } catch (error) {
      reportError(error);
    }
  });

  document.addEventListener('keydown', async (event) => {
    // Ctrl+K (Windows/Linux) / Cmd+K (macOS): lompat ke pencarian
    // global dari mana pun, isi lama terpilih agar bisa langsung
    // ditimpa ketikan baru. Saat layar login terkunci tidak jalan.
    if ((event.ctrlKey || event.metaKey) && !event.altKey
        && String(event.key || '').toLowerCase() === 'k'
        && !document.body.classList.contains('auth-locked')
        && !document.body.classList.contains('auth-pending')) {
      event.preventDefault();
      openPalette();
      return;
    }
    if (event.key === 'Escape' && handleUiEscape()) return;
    if (event.key === 'Escape') {
      const suggest = document.querySelector('#globalSearchSuggest');
      if (suggest && !suggest.hidden) { if (window.__hideGlobalSuggest) window.__hideGlobalSuggest(); else { suggest.hidden = true; suggest.innerHTML = ''; } return; }
    }
    if (event.key === 'Escape' && document.body.classList.contains('sidebar-open')) {
      document.body.classList.remove('sidebar-open');
      const toggle = $('#sidebarToggle');
      if (toggle) toggle.setAttribute('aria-expanded', 'false');
      return;
    }

    if (!['Enter', 'ArrowDown', 'ArrowUp'].includes(event.key)) return;

    const element = event.target.closest('[data-keydown]');
    if (!element) return;
    // Panah hanya untuk navigasi saran pencarian global; handler
    // data-keydown lain (mis. simpan tag) tetap khusus Enter.
    if (event.key !== 'Enter' && element.id !== 'globalSearch') return;

    const handler = getAction(element.dataset.keydown);
    if (!handler) return;

    event.preventDefault();
    try {
      await handler(element, event);
    } catch (error) {
      reportError(error);
    }
  });

  // Hover menyelaraskan tanda saran dengan yang akan dibuka Enter.
  document.addEventListener('mouseover', (event) => {
    const item = event.target.closest('#globalSearchSuggest .global-suggest-item');
    if (!item || item.classList.contains('active')) return;
    item.parentElement.querySelectorAll('.global-suggest-item').forEach((other) => {
      other.classList.toggle('active', other === item);
      other.setAttribute('aria-selected', String(other === item));
    });
  });

  // Klik/fokus lagi ke kotak cari yang sudah berisi: saran tampil lagi.
  document.addEventListener('focusin', (event) => {
    if (event.target.id !== 'globalSearch' || !event.target.value.trim()) return;
    const suggest = $('#globalSearchSuggest');
    if (suggest && !suggest.hidden) return;
    getAction('global-search-suggest')?.(event.target, event);
  });

  const loginForm = $('#loginForm');
  if (loginForm) {
    loginForm.addEventListener('submit', async (event) => {
      event.preventDefault();
      const errorEl = $('#lg_err');
      if (errorEl) errorEl.textContent = '';

      try {
        const result = await login($('#lg_user').value, $('#lg_pass').value);
        if (result.ok) {
          syncUiPrefsAfterAuth();
          syncUrlFromState({ replace: true });
          await syncBranding();
          await renderPage({ skeleton: true });
        } else if (errorEl) {
          errorEl.textContent = result.error || t('Login gagal');
        }
      } catch (error) {
        reportError(error);
      }
    });
  }
}

// Tab lama sesudah update server: periksa versi berkala (5 menit,
// hemat data 15 menit) dan saat tab kembali terlihat. Hasil beda
// versi hanya memunculkan banner Muat ulang (core/api.js), tidak
// memuat ulang paksa dan tidak mengganggu pekerjaan yang berjalan.
let versionCheckTimer = null;
async function checkVersionNow() {
  if (document.hidden || document.body.classList.contains('auth-locked')) return;
  try {
    const response = await fetch('/api/health', { cache: 'no-store' });
    checkServerVersion(response.headers.get('x-app-version'));
    const data = await response.json().catch(() => null);
    if (data?.version) checkServerVersion(data.version);
  } catch (_) { /* server restart/sibuk: pemeriksaan berikutnya mencoba lagi */ }
}
let versionCheckBound = false;
function startVersionCheck() {
  if (versionCheckTimer) clearInterval(versionCheckTimer);
  versionCheckTimer = setInterval(checkVersionNow, state.dataSaver ? 15 * 60 * 1000 : 5 * 60 * 1000);
  if (versionCheckBound) return;
  versionCheckBound = true;
  document.addEventListener('visibilitychange', () => {
    if (!document.hidden) checkVersionNow();
  });
  window.addEventListener('ui-prefs-changed', startVersionCheck);
}

function startClock() {
  const update = () => {
    const clock = $('#clock');
    if (clock) clock.textContent = new Date().toLocaleString(localeCode(), { timeZone: 'Asia/Jakarta', hour12: false }) + ' WIB';
    // Umur cap snapshot di halaman mana pun berjalan terus: label
    // Segar berubah Basi sendiri sesudah 90 detik walau mode Manual
    // atau muat ulang gagal, tidak membeku di umur saat dilukis.
    document.querySelectorAll('[data-snapshot-stamp][data-snapshot-at]').forEach((el) => {
      const ms = Number(el.dataset.snapshotAt);
      if (!Number.isFinite(ms)) return;
      const info = snapshotFreshness(ms);
      el.classList.remove('is-fresh', 'is-stale', 'is-unknown');
      el.classList.add(`is-${info.status}`);
    });
    // SEMUA label umur/segar/basi berjalan tiap detik dari jam
    // snapshot yang sama (badge, Cindy, Dasbor, Pusat, TV, detail,
    // RX modem/OLT): tidak ada label yang membeku di umur lama.
    document.querySelectorAll('[data-live-at]').forEach((el) => {
      const ms = Number(el.dataset.liveAt);
      if (!Number.isFinite(ms)) return;
      const info = snapshotFreshness(ms);
      const kind = el.dataset.liveKind || 'age';
      const age = info.ageSecs === null ? '' : snapshotAgeText(info.ageSecs).replace(/ lalu$/, '');
      const text = kind === 'stamp' ? snapshotStampText(ms)
        : kind === 'stamp-dot' ? `● ${snapshotStampText(ms)}`
        : kind === 'age-basi' ? `basi • umur ${age}`
        : kind === 'age-umur' ? `umur ${age}`
        : snapshotAgeText(info.ageSecs);
      if (el.textContent !== text) el.textContent = text;
      const host = el.closest('[data-freshness], .snapshot-stamp, .pusat-freshness');
      if (host) {
        host.classList.remove('is-fresh', 'is-stale', 'is-unknown');
        host.classList.add(`is-${info.status}`);
      }
    });
  };
  update();
  setInterval(update, 1000);
}

async function initApp() {
  initI18n();
  applyStateFromLocation();
  // Header/judul tab benar sejak awal (sebelum cek login selesai),
  // bukan "Dasbor" untuk semua rute.
  updateChrome();
  setRenderer(renderPage);
  registerActions({
    ...appActions,
    ...deviceActions,
    ...deviceDetailActions,
    ...acsActions,
    ...settingsActions,
    ...faultsActions,
    ...importActions,
    ...oltActions,
    ...mikrotikActions,
    ...briefingActions,
    ...uiActions,
  });

  bindEvents();
  initUiPrefs();
  initCindy(); // Cindy: status nyata + navigasi/refresh, aksi berisiko wajib konfirmasi server
  startClock();
  startVersionCheck();
  startAutoPoll();
  applyLogo();

  let auth;
  try {
    auth = await checkAuth();
  } finally {
    document.body.classList.remove('auth-pending');
  }

  if (auth?.auth_enabled && !auth.authenticated) {
    updateAutoPollUi();
    return;
  }
  syncUiPrefsAfterAuth();

  if ((window.location.pathname.replace(/\/+$/, '') || '/') === '/login') {
    state.page = 'dashboard';
    state.deviceId = null;
  }
  syncUrlFromState({ replace: true });

  await syncBranding();
  await renderPage({ skeleton: true });
}

initApp().catch(reportError);
