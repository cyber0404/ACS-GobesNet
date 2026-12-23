import { t, translateServerText } from './i18n.js?v=0.3.21';

export const $ = (selector) => document.querySelector(selector);
export const APP_VERSION = '0.3.21';
let versionReloading = false;

// Penjaga race navigasi: tiap renderPage menaikkan nomor render.
// Renderer menangkap nomor saat mulai dan wajib memeriksa
// renderStale() sesudah await sebelum menulis isi halaman, supaya
// respons halaman lama (mis. Briefing lambat) tidak menimpa halaman
// yang sedang dibuka (temuan audit live 0.3.20).
let renderSeq = 0;
export function beginRender() { return ++renderSeq; }
export function currentRenderSeq() { return renderSeq; }
export function renderStale(seq) { return seq !== renderSeq; }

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

// Cache/cepat yang aman untuk angka nyata:
// - GET yang sama yang berjalan bersamaan (auto-poll + klik manual,
//   dua panel meminta endpoint sama) berbagi satu fetch.
// - Hasil GET sukses disimpan 3 detik saja: pindah menu bolak-balik
//   seketika terasa, tetapi auto-poll 15 detik dan muat ulang manual
//   sesudah itu selalu mengambil data segar dari server.
// - Setiap mutasi (POST/PUT/DELETE) membuang seluruh cache, jadi data
//   sesudah simpan/hapus/poll tidak pernah tampil basi dari cache.
// - Endpoint auth tidak dicache; permintaan ber-signal (Cindy) tidak
//   dicache/didedupe supaya batal/timeout tetap milik pemanggilnya.
// Salinan dalam (structuredClone) mencegah pemanggil yang mengubah
// objek hasil ikut mengubah isi cache.
const API_CACHE_TTL_MS = 3000;
const apiCache = new Map(); // url -> { at, data }
const apiInflight = new Map(); // url -> Promise

export function clearApiCache() {
  apiCache.clear();
}

function cloneData(data) {
  try { return structuredClone(data); } catch (_) {
    try { return JSON.parse(JSON.stringify(data)); } catch (_) { return data; }
  }
}

export async function api(url, options = {}) {
  const method = String(options.method || 'GET').toUpperCase();
  const cacheable = method === 'GET' && !options.signal && !options.timeoutMs
    && !url.startsWith('/api/auth/') && options.cache !== 'no-store';
  // Data live (trafik MikroTik 5 detik, status update) tidak masuk
  // cache TTL: dedupe bersamaan tetap jalan, hasil tidak disimpan.
  const storable = cacheable && !url.startsWith('/api/mikrotiks')
    && !url.startsWith('/api/update/');
  if (method !== 'GET') {
    clearApiCache();
    try { return await apiFetch(url, options); }
    finally { clearApiCache(); } // GET bersamaan saat mutasi tidak meninggalkan data basi
  }
  if (cacheable) {
    const hit = storable ? apiCache.get(url) : null;
    if (hit && Date.now() - hit.at < API_CACHE_TTL_MS) return cloneData(hit.data);
    const pending = apiInflight.get(url);
    if (pending) return cloneData(await pending);
    const promise = apiFetch(url, options);
    apiInflight.set(url, promise);
    try {
      const data = await promise;
      if (storable && data && data.ok !== false) {
        if (apiCache.size > 200) apiCache.clear();
        apiCache.set(url, { at: Date.now(), data: cloneData(data) });
      }
      return data;
    } finally {
      if (apiInflight.get(url) === promise) apiInflight.delete(url);
    }
  }
  return apiFetch(url, options);
}

async function apiFetch(url, options = {}) {
  const { timeoutMs, ...fetchOptions } = options;
  let signal = fetchOptions.signal;
  let timer = null;
  if (timeoutMs > 0 && !signal) {
    const controller = new AbortController();
    signal = controller.signal;
    timer = setTimeout(() => controller.abort(), timeoutMs);
  }
  let response;
  try {
    response = await fetch(url, {
      headers: { 'Content-Type': 'application/json' },
      cache: 'no-store',
      ...fetchOptions,
      signal,
    });
  } catch (error) {
    if (error?.name === 'AbortError') {
      return { ok: false, timeout: true,
        error: t('Server belum menjawab dalam {n} detik. Data belum diketahui, bukan kosong. Coba lagi sebentar lagi.',
          { n: Math.round((timeoutMs || 0) / 1000) }) };
    }
    throw error;
  } finally {
    if (timer) clearTimeout(timer);
  }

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
