import { t, translateServerText } from './i18n.js?v=0.3.16';

export const $ = (selector) => document.querySelector(selector);
export const APP_VERSION = '0.3.16';
let versionReloading = false;

// SPA yang sudah terbuka sebelum deploy tidak memuat modul baru hanya
// karena server berganti. Setiap respons API membawa X-App-Version;
// bila beda, muat ulang sekali agar UI lama tidak terus berjalan.
export function checkServerVersion(serverVersion) {
  if (!serverVersion || serverVersion === APP_VERSION || versionReloading) return false;
  try {
    const key = `rust_acs_version_reload_${serverVersion}`;
    if (sessionStorage.getItem(key)) return false;
    sessionStorage.setItem(key, '1');
  } catch (_) {}
  versionReloading = true;
  window.location.reload();
  return true;
}

let toastTimer;

export function toast(message, kind = 'info') {
  const el = $('#toast');
  if (!el) return;

  el.textContent = message;
  el.dataset.kind = kind;
  el.classList.add('visible');

  clearTimeout(toastTimer);
  toastTimer = setTimeout(() => el.classList.remove('visible'), 3500);
}

export function showLoginOverlay() {
  const overlay = $('#loginOverlay');
  if (overlay) overlay.classList.add('open');
  document.body.classList.add('auth-locked');

  const path = window.location.pathname.replace(/\/+$/, '') || '/';
  if (path !== '/login') {
    window.history.replaceState({}, '', '/login');
  }

  const logout = $('#logoutBtn');
  if (logout) logout.hidden = true;
}

export function hideLoginOverlay() {
  const overlay = $('#loginOverlay');
  if (overlay) overlay.classList.remove('open');
  document.body.classList.remove('auth-locked');
}

function loadingSkeletonHtml() {
  return `<div id="pageLoading" class="page-loading-skeleton" role="status" aria-live="polite">
    <div class="page-loading">${t('Memuat…')}</div>
    <div class="skeleton-row" aria-hidden="true"></div>
    <div class="skeleton-row" aria-hidden="true"></div>
    <div class="skeleton-row short" aria-hidden="true"></div>
  </div>`;
}

// Loading tampil sinkron sebelum fetch/debounce. Mode skeleton/results
// mengosongkan konten lama seketika, jadi hasil lama tidak pernah tampil
// seolah hasil menu/filter/search yang baru.
export function setPageLoading(on, options = {}) {
  const view = $('#view');
  if (!view) return;
  if (on) {
    view.setAttribute('aria-busy', 'true');
    if (options.resultsSelector) {
      const results = view.querySelector(options.resultsSelector);
      if (results && !results.querySelector('#pageLoading')) {
        results.innerHTML = loadingSkeletonHtml();
      }
      return;
    }
    if (options.skeleton) {
      if (!view.querySelector(':scope > #pageLoading.page-loading-skeleton')) {
        view.innerHTML = loadingSkeletonHtml();
      }
      return;
    }
    if (!document.getElementById('pageLoading')) {
      const el = document.createElement('div');
      el.id = 'pageLoading';
      el.className = 'page-loading';
      el.setAttribute('role', 'status');
      el.setAttribute('aria-live', 'polite');
      el.textContent = t('Memuat…');
      view.prepend(el);
    }
  } else {
    document.getElementById('pageLoading')?.remove();
    view.removeAttribute('aria-busy');
  }
}

export async function api(url, options = {}) {
  const response = await fetch(url, {
    headers: { 'Content-Type': 'application/json' },
    ...options,
  });

  if (checkServerVersion(response.headers.get('x-app-version'))) {
    return { ok: false, error: t('Memuat versi baru…') };
  }
  let data = {};
  try {
    data = await response.json();
  } catch (_) {
    data = {};
  }

  if (data && typeof data === 'object') {
    for (const key of ['error', 'message', 'summon']) {
      if (typeof data[key] === 'string') data[key] = translateServerText(data[key]);
    }
  }

  if (response.status === 401 && !url.startsWith('/api/auth/')) {
    showLoginOverlay();
  }
  if (!response.ok && data && typeof data === 'object' && !Array.isArray(data)) {
    data.ok = false;
    if (!data.error) data.error = `Server error (${response.status})`;
  }
  return data;
}
