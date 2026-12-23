import { $, setPageLoading, toast } from './core/api.js?v=0.3.20';
import { getAction, registerActions, setRenderer } from './core/actions.js?v=0.3.20';
import { checkAuth, login } from './core/auth.js?v=0.3.20';
import { applyLogo, syncBranding } from './core/branding.js?v=0.3.20';
import { applyStateFromLocation, syncUrlFromState } from './core/router.js?v=0.3.20';
import { pageTitles, state } from './core/state.js?v=0.3.20';
import { startAutoPoll, updateAutoPollUi } from './core/status.js?v=0.3.20';
import { esc } from './core/utils.js?v=0.3.20';
import { initI18n, localeCode, t } from './core/i18n.js?v=0.3.20';
import { handleUiEscape, initUiPrefs, openPalette, syncUiPrefsAfterAuth, uiActions } from './core/ui-prefs.js?v=0.3.20';

import { renderDashboard } from './pages/dashboard.js?v=0.3.20';
import { renderPusat, renderTv } from './pages/pusat.js?v=0.3.20';
import { renderDevices } from './pages/devices.js?v=0.3.20';
import { renderDeviceDetail } from './pages/device/index.js?v=0.3.20';
import { renderAcs } from './pages/acs.js?v=0.3.20';
import { renderFaults } from './pages/faults.js?v=0.3.20';
import { renderOlt } from './pages/olt.js?v=0.3.20';
import { renderMikrotik } from './pages/mikrotik.js?v=0.3.20';
import { renderBriefing } from './pages/briefing.js?v=0.3.20';
import { renderSettings } from './pages/settings/index.js?v=0.3.20';
import { renderImport } from './pages/import.js?v=0.3.20';
import { renderProfiles } from './pages/profiles.js?v=0.3.20';

import { acsActions } from './actions/acs.js?v=0.3.20';
import { appActions } from './actions/app.js?v=0.3.20';
import { deviceActions } from './actions/devices.js?v=0.3.20';
import { deviceDetailActions } from './actions/device-detail.js?v=0.3.20';
import { faultsActions, importActions } from './actions/misc.js?v=0.3.20';
import { settingsActions } from './actions/settings.js?v=0.3.20';
import { oltActions } from './actions/olt.js?v=0.3.20';
import { mikrotikActions } from './actions/mikrotik.js?v=0.3.20';
import { briefingActions } from './actions/briefing.js?v=0.3.20';
import { initCindy } from './cindy.js?v=0.3.20';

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
let renderGeneration = 0;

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
  if (title) title.textContent = pageTitles[state.page] || 'Rust-ACS';

  document.body.classList.remove('sidebar-open');
  const sidebarToggle = $('#sidebarToggle');
  if (sidebarToggle) sidebarToggle.setAttribute('aria-expanded', 'false');
}

async function renderPage(options = {}) {
  const generation = ++renderGeneration;
  syncUrlFromState();
  captureFocusState();
  updateChrome();

  const view = $('#view');
  const renderer = PAGES[state.page] || renderDashboard;
  // Skeleton menggantikan isi lama sinkron, lalu beri browser dua frame
  // untuk benar-benar melukisnya sebelum fetch dimulai. Tanpa ini klik
  // menu/filter/detail bisa terlihat masih menampilkan konten lama.
  setPageLoading(true, { skeleton: Boolean(options.skeleton) });
  try {
    if (options.skeleton) {
      await new Promise((resolve) => requestAnimationFrame(() => requestAnimationFrame(resolve)));
      if (generation !== renderGeneration) return;
    }
    await renderer(view);
    if (generation !== renderGeneration) return;
  } catch (error) {
    if (generation !== renderGeneration) return;
    console.error(error);
    view.innerHTML = `
      <section class="card">
        <p class="empty-state">${t('Gagal memuat halaman: {error}', { error: esc(error?.message || t('kesalahan tidak diketahui')) })}</p>
      </section>`;
    toast(t('Gagal memuat halaman'), 'error');
  } finally {
    // Loading selalu hilang untuk render terakhir (data tampil maupun error);
    // render lama tidak menghapus loading milik render yang lebih baru.
    if (generation === renderGeneration) setPageLoading(false);
  }
  if (generation !== renderGeneration) return;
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

function startClock() {
  const update = () => {
    if (state.dataSaver && new Date().getSeconds() % 30 !== 0 && $('#clock')?.textContent) return;
    const clock = $('#clock');
    if (clock) clock.textContent = new Date().toLocaleString(localeCode(), { timeZone: 'Asia/Jakarta', hour12: false }) + ' WIB';
  };
  update();
  setInterval(update, 1000);
}

async function initApp() {
  initI18n();
  applyStateFromLocation();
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
