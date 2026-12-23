import { formatNumber, t, translateServerText } from './i18n.js?v=0.3.22';

export const $ = (selector) => document.querySelector(selector);
export const APP_VERSION = '0.3.22';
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

// Jeda coba-lagi bertahap: 2, 4, 8, lalu mentok 15 detik (basis dan
// batas bisa diganti pemanggil, mis. TV tanpa data mulai 5 detik).
// attempt 0 = kegagalan pertama.
export function retryDelayMs(attempt, baseMs = 2000, capMs = 15000) {
  const n = Math.max(0, Math.floor(Number(attempt) || 0));
  return Math.min(capMs, baseMs * (2 ** n));
}

// Data terakhir yang berhasil (last-good) untuk Dasbor/Pusat/TV:
// server lambat/timeout tidak boleh menampilkan angka 0 atau kosong
// palsu. Halaman menampilkan data ini berlabel basi + jamnya, lalu
// menggantinya begitu data segar tiba dan mencoba lagi otomatis.
// - Disimpan per pengguna+peran (scope dari pemanggil): hasil saringan
//   server untuk admin tidak tampil ke peran lain di browser yang sama.
// - Kunci berbau rahasia (password/token/community/dll) dibuang
//   rekursif sebelum disimpan; tidak ada kredensial di cache.
// - localStorage supaya Mode TV sesudah browser dibuka ulang tetap
//   punya angka terakhir; salinan memori jadi cadangan bila storage
//   penuh/diblokir. Umur maksimum 24 jam, lewat itu dibuang.
const LAST_GOOD_PREFIX = 'rust_acs_lastgood_v1_';
const LAST_GOOD_MAX_AGE_MS = 24 * 60 * 60 * 1000;
const LAST_GOOD_MAX_BYTES = 600000;
const lastGoodMemory = new Map();
const SENSITIVE_CACHE_KEY = /(password|passwd|secret|token|community|credential|api[_-]?key|private[_-]?key)/i;

export function sanitizeForCache(value, depth = 0) {
  if (value === null || typeof value !== 'object') return value;
  if (depth > 8) return null;
  if (Array.isArray(value)) {
    // Daftar panjang dipotong: cache hanya untuk tampilan terakhir,
    // bukan salinan penuh data server.
    return value.slice(0, 100).map((item) => sanitizeForCache(item, depth + 1));
  }
  const out = {};
  for (const [key, item] of Object.entries(value)) {
    if (SENSITIVE_CACHE_KEY.test(key)) continue;
    out[key] = sanitizeForCache(item, depth + 1);
  }
  return out;
}

function lastGoodStorageKey(key, scope) {
  return `${LAST_GOOD_PREFIX}${key}_${scope || 'anon'}`;
}

export function storeLastGood(key, scope, data) {
  if (!data || typeof data !== 'object' || data.ok === false) return false;
  const entry = { at: Date.now(), data: sanitizeForCache(data) };
  lastGoodMemory.set(lastGoodStorageKey(key, scope), entry);
  try {
    const raw = JSON.stringify(entry);
    if (raw.length <= LAST_GOOD_MAX_BYTES) {
      localStorage.setItem(lastGoodStorageKey(key, scope), raw);
    }
  } catch (_) { /* storage penuh/diblokir: salinan memori tetap dipakai */ }
  return true;
}

export function readLastGood(key, scope) {
  const storageKey = lastGoodStorageKey(key, scope);
  let entry = lastGoodMemory.get(storageKey) || null;
  if (!entry) {
    try {
      const raw = localStorage.getItem(storageKey);
      entry = raw ? JSON.parse(raw) : null;
    } catch (_) { entry = null; }
  }
  if (!entry || !Number.isFinite(entry.at) || !entry.data
      || typeof entry.data !== 'object' || entry.data.ok === false
      || Date.now() - entry.at > LAST_GOOD_MAX_AGE_MS) {
    lastGoodMemory.delete(storageKey);
    try { localStorage.removeItem(storageKey); } catch (_) {}
    return null;
  }
  let data;
  try { data = structuredClone(entry.data); } catch (_) {
    try { data = JSON.parse(JSON.stringify(entry.data)); } catch (_) { return null; }
  }
  return { at: entry.at, data };
}

export function clearLastGood() {
  lastGoodMemory.clear();
  try {
    for (let i = localStorage.length - 1; i >= 0; i -= 1) {
      const key = localStorage.key(i);
      if (key && key.startsWith(LAST_GOOD_PREFIX)) localStorage.removeItem(key);
    }
  } catch (_) {}
}

// Wording hitungan sinyal satu definisi untuk Dasbor/Pusat/TV:
// rx_weak_confirmed backend adalah TOTAL terkonfirmasi dan sudah
// termasuk yang kritis. Menulis "kritis 1 + lemah terkonfirmasi 4"
// terbaca seolah totalnya 5, padahal 4. Jadi selalu tampil sebagai
// "4 terkonfirmasi (3 lemah + 1 kritis)": lemah non-kritis =
// total - kritis, tidak pernah negatif dan jumlahnya selalu pas.
// Field belum dikirim backend = bagian itu tidak ditampilkan
// (jangan tampil 0 palsu).
export function weakConfirmedSummaryText(source, criticalCount) {
  if (!source || typeof source !== 'object') return '';
  const num = (value) => {
    if (value === null || value === undefined || value === '') return null;
    const n = Number(value);
    return Number.isFinite(n) ? Math.max(0, Math.round(n)) : null;
  };
  const total = num(source.rx_weak_confirmed);
  const unconfirmed = num(source.rx_weak_unconfirmed);
  const needsCheck = num(source.rx_needs_check);
  const criticalRaw = num(source.rx_critical_confirmed ?? criticalCount);
  const parts = [];
  if (total !== null) {
    if (criticalRaw !== null) {
      const critical = Math.min(criticalRaw, total);
      parts.push(t('{total} terkonfirmasi ({weak} lemah + {critical} kritis)', {
        total: formatNumber(total),
        weak: formatNumber(total - critical),
        critical: formatNumber(critical),
      }));
    } else {
      parts.push(t('{total} terkonfirmasi', { total: formatNumber(total) }));
    }
  }
  if (unconfirmed !== null) {
    parts.push(t('belum terkonfirmasi {n}', { n: formatNumber(unconfirmed) }));
  }
  if (needsCheck !== null) {
    parts.push(t('perlu cek mapping/konektor {n}', { n: formatNumber(needsCheck) }));
  }
  return parts.join(' • ');
}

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
// - Permintaan ber-timeout TETAP didedupe: dulu timeoutMs membuat
//   tiap pemanggil (Pusat, TV, auto-poll, coba-lagi) menembak server
//   sendiri-sendiri, server makin sibuk, semua timeout berurutan dan
//   halaman kosong >75 detik. Sekarang satu fetch bersama; timeout
//   tiap pemanggil hanya membatalkan penantiannya sendiri (race),
//   fetch bersama diteruskan sampai selesai (batas keras 60 detik)
//   supaya coba-lagi berikutnya bergabung, bukan menambah beban.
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

function timeoutResult(timeoutMs) {
  return { ok: false, timeout: true,
    error: t('Server belum menjawab dalam {n} detik. Data belum diketahui, bukan kosong. Coba lagi sebentar lagi.',
      { n: Math.round((timeoutMs || 0) / 1000) }) };
}

export async function api(url, options = {}) {
  const method = String(options.method || 'GET').toUpperCase();
  const cacheable = method === 'GET' && !options.signal
    && !url.startsWith('/api/auth/') && options.cache !== 'no-store';
  // Data live (trafik MikroTik 5 detik, status update) tidak masuk
  // cache TTL: dedupe bersamaan tetap jalan, hasil tidak disimpan.
  // Cache TTL 3 detik tetap hanya untuk pemanggil tanpa timeout
  // (semantik lama dipertahankan); pemanggil ber-timeout hanya
  // berbagi fetch yang sedang berjalan, hasilnya tidak disimpan.
  const storable = cacheable && !options.timeoutMs
    && !url.startsWith('/api/mikrotiks')
    && !url.startsWith('/api/update/');
  if (method !== 'GET') {
    clearApiCache();
    try { return await apiFetch(url, options); }
    finally { clearApiCache(); } // GET bersamaan saat mutasi tidak meninggalkan data basi
  }
  if (cacheable) {
    const hit = storable && !options.timeoutMs ? apiCache.get(url) : null;
    if (hit && Date.now() - hit.at < API_CACHE_TTL_MS) return cloneData(hit.data);
    let promise = apiInflight.get(url);
    const joined = Boolean(promise);
    if (!promise) {
      // Fetch bersama tidak ikut dibatalkan timeout pemanggil pertama;
      // batas keras 60 detik supaya inflight tidak menggantung selamanya.
      promise = apiFetch(url, { ...options, timeoutMs: 60000 })
        .then((data) => {
          if (storable && data && data.ok !== false) {
            if (apiCache.size > 200) apiCache.clear();
            apiCache.set(url, { at: Date.now(), data: cloneData(data) });
          }
          return data;
        })
        .finally(() => {
          if (apiInflight.get(url) === promise) apiInflight.delete(url);
        });
      apiInflight.set(url, promise);
    }
    const timeoutMs = Number(options.timeoutMs) || 0;
    if (timeoutMs > 0) {
      let timer = null;
      const timedOut = new Promise((resolve) => {
        timer = setTimeout(() => resolve(timeoutResult(timeoutMs)), timeoutMs);
      });
      try {
        const data = await Promise.race([promise, timedOut]);
        return data && data.timeout ? data : cloneData(data);
      } finally {
        clearTimeout(timer);
      }
    }
    const data = await promise;
    return joined ? cloneData(data) : data;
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
    if (error?.name === 'AbortError') return timeoutResult(timeoutMs);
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
    // Sesi berakhir: data terakhir tidak boleh tertinggal untuk
    // pengguna berikutnya di browser yang sama.
    clearLastGood();
    showLoginOverlay();
  }
  if (!response.ok && data && typeof data === 'object' && !Array.isArray(data)) {
    data.ok = false;
    if (!data.error) data.error = `Server error (${response.status})`;
  }
  return data;
}
