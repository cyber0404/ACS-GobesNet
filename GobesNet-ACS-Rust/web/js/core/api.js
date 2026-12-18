import { t, translateServerText } from './i18n.js?v=0.1.12';

export const $ = (selector) => document.querySelector(selector);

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

// Loading selalu tampil seketika saat transisi/filter/search fetch, supaya
// konten lama tidak pernah tampil tanpa tanda sedang dimuat ulang.
export function setPageLoading(on) {
  const view = $('#view');
  if (!view) return;
  if (on) {
    view.setAttribute('aria-busy', 'true');
    if (!document.getElementById('pageLoading')) {
      const el = document.createElement('div');
      el.id = 'pageLoading';
      el.className = 'page-loading';
      el.setAttribute('role', 'status');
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
