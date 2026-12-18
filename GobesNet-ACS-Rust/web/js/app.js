import { $, toast } from './core/api.js?v=0.1.11';
import { getAction, registerActions, setRenderer } from './core/actions.js?v=0.1.11';
import { checkAuth, login } from './core/auth.js?v=0.1.11';
import { applyLogo, syncBranding } from './core/branding.js?v=0.1.11';
import { applyStateFromLocation, syncUrlFromState } from './core/router.js?v=0.1.11';
import { pageTitles, state } from './core/state.js?v=0.1.11';
import { startAutoPoll, updateAutoPollUi } from './core/status.js?v=0.1.11';
import { esc } from './core/utils.js?v=0.1.11';
import { initI18n, localeCode, t } from './core/i18n.js?v=0.1.11';

import { renderDashboard } from './pages/dashboard.js?v=0.1.11';
import { renderDevices } from './pages/devices.js?v=0.1.11';
import { renderDeviceDetail } from './pages/device/index.js?v=0.1.11';
import { renderAcs } from './pages/acs.js?v=0.1.11';
import { renderFaults } from './pages/faults.js?v=0.1.11';
import { renderSettings } from './pages/settings/index.js?v=0.1.11';
import { renderImport } from './pages/import.js?v=0.1.11';
import { renderProfiles } from './pages/profiles.js?v=0.1.11';

import { acsActions } from './actions/acs.js?v=0.1.11';
import { appActions } from './actions/app.js?v=0.1.11';
import { deviceActions } from './actions/devices.js?v=0.1.11';
import { deviceDetailActions } from './actions/device-detail.js?v=0.1.11';
import { faultsActions, importActions } from './actions/misc.js?v=0.1.11';
import { settingsActions } from './actions/settings.js?v=0.1.11';

const PAGES = {
  dashboard: renderDashboard,
  devices: renderDevices,
  detail: renderDeviceDetail,
  acs: renderAcs,
  faults: renderFaults,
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
  const activePage = state.page === 'detail' ? 'devices' : state.page;
  document.querySelectorAll('#nav button[data-page]').forEach((button) => {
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

async function renderPage() {
  syncUrlFromState();
  captureFocusState();
  updateChrome();

  const view = $('#view');
  const renderer = PAGES[state.page] || renderDashboard;
  // Indikator loading: isi lama tidak boleh tertinggal tanpa tanda saat
  // transisi menu lambat. Muncul bila render >150ms, hilang sesudah selesai.
  view.setAttribute('aria-busy', 'true');
  const loadingTimer = setTimeout(() => {
    if (!document.getElementById('pageLoading')) {
      const el = document.createElement('div');
      el.id = 'pageLoading';
      el.className = 'page-loading';
      el.setAttribute('role', 'status');
      el.textContent = t('Memuat…');
      view.prepend(el);
    }
  }, 150);

  try {
    await renderer(view);
  } catch (error) {
    console.error(error);
    view.innerHTML = `
      <section class="card">
        <p class="empty-state">${t('Gagal memuat halaman: {error}', { error: esc(error?.message || t('kesalahan tidak diketahui')) })}</p>
      </section>`;
    toast(t('Gagal memuat halaman'), 'error');
  }

  clearTimeout(loadingTimer);
  document.getElementById('pageLoading')?.remove();
  view.removeAttribute('aria-busy');
  syncUrlFromState();
  restoreFocusState();
  updateAutoPollUi();
}

function reportError(error) {
  console.error(error);
  toast(error?.message || t('Terjadi kesalahan'), 'error');
}

function bindEvents() {
  window.addEventListener('popstate', async () => {
    if (document.body.classList.contains('auth-locked')) return;
    applyStateFromLocation();
    await renderPage();
  });

  document.addEventListener('click', async (event) => {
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
    if (event.key === 'Escape' && document.body.classList.contains('sidebar-open')) {
      document.body.classList.remove('sidebar-open');
      const toggle = $('#sidebarToggle');
      if (toggle) toggle.setAttribute('aria-expanded', 'false');
      return;
    }

    if (event.key !== 'Enter') return;

    const element = event.target.closest('[data-keydown]');
    if (!element) return;

    const handler = getAction(element.dataset.keydown);
    if (!handler) return;

    event.preventDefault();
    try {
      await handler(element, event);
    } catch (error) {
      reportError(error);
    }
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
          syncUrlFromState({ replace: true });
          await syncBranding();
          await renderPage();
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
  });

  bindEvents();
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

  if ((window.location.pathname.replace(/\/+$/, '') || '/') === '/login') {
    state.page = 'dashboard';
    state.deviceId = null;
  }
  syncUrlFromState({ replace: true });

  await syncBranding();
  await renderPage();
}

initApp().catch(reportError);
