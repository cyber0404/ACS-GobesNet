import { formatNumber, t, translateServerText } from './i18n.js?v=0.3.37';

export const $ = (selector) => document.querySelector(selector);
export const APP_VERSION = '0.3.37';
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
  // Sumber eksplisit: angka ini hasil PEMBANDING dua sumber
  // (RX laporan modem vs RX bacaan OLT), bukan angka kartu
  // "Sinyal lemah (laporan modem)" dan bukan angka SmartOLT
  // (bacaan OLT saja) — ketiganya wajar beda.
  return parts.length
    ? `${t('pembanding modem vs OLT')}: ${parts.join(' • ')}`
    : '';
}

// Tab lama sesudah server berganti versi: tampilkan banner jelas
// dengan tombol Muat ulang, JANGAN memuat ulang paksa di tengah
// pekerjaan (form bisa hilang) dan jangan mengganggu berulang.
// Banner muncul sekali per versi server per sesi; tombol Nanti
// menyembunyikannya untuk sesi ini, pemeriksaan berkala/visibility
// (app.js) tetap menemukan versi yang lebih baru lagi.
let bannerVersionShown = '';
export function checkServerVersion(serverVersion) {
  const version = String(serverVersion || '').trim().replace(/^v/i, '');
  if (!version || version === APP_VERSION || versionReloading) return false;
  if (bannerVersionShown === version) return false;
  try {
    if (sessionStorage.getItem(`rust_acs_version_banner_dismissed_${version}`)) return false;
  } catch (_) {}
  bannerVersionShown = version;
  showVersionBanner(version);
  return false;
}

function showVersionBanner(version) {
  document.getElementById('versionBanner')?.remove();
  const banner = document.createElement('div');
  banner.id = 'versionBanner';
  banner.className = 'version-banner';
  banner.setAttribute('role', 'status');
  const text = document.createElement('span');
  text.className = 'version-banner-text';
  text.textContent = t('Versi baru v{version} sudah terpasang di server. Tab ini masih memakai v{current}; muat ulang agar tampilan dan data memakai versi baru.', {
    version, current: APP_VERSION,
  });
  const reload = document.createElement('button');
  reload.type = 'button';
  reload.className = 'btn btn-sm version-banner-reload';
  reload.textContent = t('Muat ulang');
  reload.addEventListener('click', () => {
    versionReloading = true;
    window.location.reload();
  });
  const later = document.createElement('button');
  later.type = 'button';
  later.className = 'btn btn-ghost btn-sm version-banner-later';
  later.textContent = t('Nanti');
  later.addEventListener('click', () => {
    try {
      sessionStorage.setItem(`rust_acs_version_banner_dismissed_${version}`, '1');
    } catch (_) {}
    banner.remove();
  });
  banner.append(text, reload, later);
  document.body.appendChild(banner);
}

// ---------- Bahasa sederhana untuk teks dari server ----------
// Permukaan biasa tidak boleh menampilkan kode/path mentah dari
// backend (audit live 0.3.22: /opt/rust-acs/... di audit update,
// mac_serial di tooltip, get_params/Updated di riwayat,
// mikrotik_delete di audit). Helper ini menerjemahkan kelas itu di
// satu tempat; rincian teknis berlabel (Detail teknis) tidak lewat
// sini. Path server diganti sebutan umumnya, bukan dihapus diam-diam
// sampai kalimatnya rusak.
const TASK_TYPE_LABELS = {
  get_params: 'Ambil data modem',
  set_params: 'Ubah pengaturan modem',
  get_parameter_values: 'Ambil data modem',
  set_parameter_values: 'Ubah pengaturan modem',
  reboot: 'Reboot modem',
  factory_reset: 'Reset pabrik modem',
  download: 'Kirim file pembaruan ke modem',
  upload: 'Ambil file dari modem',
  add_object: 'Tambah pengaturan modem',
  delete_object: 'Hapus pengaturan modem',
  summon: 'Panggil modem melapor',
  refresh: 'Muat ulang data modem',
  ping: 'Tes ping dari modem',
  diagnostics: 'Tes dari modem',
};
export function taskTypeLabel(taskType) {
  const raw = String(taskType ?? '').trim();
  if (!raw || /^(null|undefined)$/i.test(raw)) return t('Perintah belum terbaca');
  const known = TASK_TYPE_LABELS[raw.toLowerCase()];
  if (known) return t(known);
  // Kode tak dikenal: kata biasa, bukan snake_case mentah.
  return raw.replace(/[_-]+/g, ' ');
}

const AUDIT_ACTION_LABELS = {
  update_acs: 'Pembaruan ACS', update_acs_gagal: 'Pembaruan ACS gagal',
  login: 'Login', login_failed: 'Login gagal', logout: 'Logout',
  reboot: 'Reboot modem', delete_device: 'Hapus modem',
  bulk_delete_devices: 'Hapus banyak modem',
  restore_device: 'Pulihkan modem', restore_deleted_device: 'Pulihkan modem',
  backup_download: 'Unduh cadangan', download_backup: 'Unduh cadangan',
  settings_update: 'Ubah pengaturan', save_settings: 'Ubah pengaturan',
  user_create: 'Tambah pengguna', save_user: 'Simpan pengguna',
  user_update: 'Ubah pengguna', user_delete: 'Hapus pengguna',
  delete_user: 'Hapus pengguna',
  mikrotik_create: 'Tambah MikroTik', mikrotik_update: 'Ubah MikroTik',
  mikrotik_delete: 'Hapus MikroTik', mikrotik_backup: 'Cadangan MikroTik',
  mikrotik_backup_download: 'Unduh cadangan MikroTik',
  odp_location: 'Ubah lokasi ODP',
  olt_create: 'Tambah OLT', olt_update: 'Ubah OLT', olt_delete: 'Hapus OLT',
  olt_poll: 'Cek OLT', olt_poll_all: 'Cek semua OLT', olt_test: 'Tes OLT',
  onu_map: 'Cocokkan ONU ke modem', onu_unmap: 'Lepas cocokkan ONU',
  device_note: 'Ubah catatan modem', device_odp: 'Ubah data ODP modem',
  device_cr_creds: 'Ubah kata sandi panggilan modem',
  wifi_change: 'Ganti WiFi', factory_reset: 'Reset pabrik modem',
  delete_object: 'Hapus pengaturan modem', add_wan: 'Tambah koneksi internet modem',
  push_firmware: 'Kirim file pembaruan ke modem',
  task_cancel: 'Batalkan perintah', task_retry: 'Ulangi perintah',
  clear_faults: 'Bersihkan riwayat gangguan',
  export_devices_csv: 'Unduh daftar modem', export_olt_csv: 'Unduh daftar ONU',
  daily_report_csv: 'Unduh laporan harian', import_genieacs: 'Impor data modem lama',
  bulk_set_superuser: 'Ubah akun admin banyak modem',
  bulk_set_regular_user: 'Ubah akun biasa banyak modem',
  bulk_set_wan_user: 'Ubah akun jarak jauh banyak modem',
  bulk_inform_interval: 'Ubah jeda laporan banyak modem',
  bulk_set_acs_url: 'Ubah alamat ACS banyak modem',
  acs_save_preset: 'Simpan aturan siap pakai',
  acs_delete_preset: 'Hapus aturan siap pakai',
  acs_save_provision: 'Simpan perintah otomatis',
  acs_delete_provision: 'Hapus perintah otomatis',
  acs_save_vparam: 'Simpan data buatan', acs_delete_vparam: 'Hapus data buatan',
  acs_delete_file: 'Hapus file pembaruan',
  briefing_settings: 'Ubah pengaturan briefing',
  briefing_technician_add: 'Tambah penerima briefing',
  briefing_technician_delete: 'Hapus penerima briefing',
  briefing_wa_connect: 'Hubungkan WhatsApp briefing',
  briefing_wa_disconnect: 'Putuskan WhatsApp briefing',
  briefing_test: 'Tes briefing',
  alarm_webhook_test: 'Tes peringatan luar',
  cindy_reboot: 'Reboot modem lewat Cindy',
  cindy_refresh_device: 'Muat ulang modem lewat Cindy',
  cindy_olt_poll: 'Cek OLT lewat Cindy',
  cindy_mikrotik_poll: 'Cek MikroTik lewat Cindy',
};
export function auditActionLabel(action) {
  const raw = String(action ?? '').trim();
  if (!raw || /^(null|undefined)$/i.test(raw)) return t('Aksi belum terbaca');
  const known = AUDIT_ACTION_LABELS[raw.toLowerCase()];
  if (known) return t(known);
  return raw.replace(/[_-]+/g, ' ');
}

export function plainServerText(value) {
  let text = String(value ?? '');
  if (!text.trim() || /^(null|undefined)$/i.test(text.trim())) return t('belum ada');
  text = text
    // Path folder server (mis. folder cadangan pembaruan) bukan
    // informasi untuk permukaan biasa.
    .replace(/(?:\/(?:opt|root|usr|var|etc|home|tmp|srv|data)(?:\/[\w.\-~]+)+\/?)/g,
      t('folder aplikasi di server'))
    .replace(/\bPUT\s+https?:\/\/\S+/gi, t('unggah lewat jalur aplikasi lain'))
    .replace(/\bKEYPASSPHRASE\b/gi, t('kata sandi WiFi'))
    .replace(/\bKeyPassphrase\b/g, t('kata sandi WiFi'))
    .replace(/\bBEACONTYPE\b/gi, t('keamanan WiFi'))
    .replace(/\bBeaconType\b/g, t('keamanan WiFi'))
    .replace(/\bFault CWMP\b/gi, t('gangguan jalur modem'))
    .replace(/\bCWMP fault\b/gi, t('gangguan jalur modem'))
    .replace(/\bciot_xpon\b/gi, t('profil modem CIOT XPON'))
    .replace(/\bciot_gpon\b/gi, t('profil modem CIOT GPON'))
    .replace(/\bgeneric\b/gi, t('profil modem umum'))
    .replace(/\bpppoe\b/g, 'PPPoE')
    .replace(/\bCWMP\b/g, t('jalur modem melapor'))
    .replace(/\bNBI\b/g, t('jalur aplikasi lain'))
    .replace(/\bWAL\b/g, t('catatan sementara data'))
    .replace(/\bDB\b/g, t('data panel'))
    .replace(/\bN\/A\b/g, t('belum terbaca'))
    .replace(/\bgeneratedAt\b/g, t('waktu data server'))
    .replace(/\bskipped\b/gi, t('Dilewati'))
    .replace(/\bgenerated_at\b/g, t('waktu data server'))
    .replace(/\bsnapshot_at\b/g, t('jam data'))
    .replace(/\bmac_serial\b/gi, t('MAC + nomor seri'))
    .replace(/\bget_params\b/gi, t('ambil data modem'))
    .replace(/\bset_params\b/gi, t('ubah pengaturan modem'))
    .replace(/\bUpdated\b/g, t('Diperbarui'))
    .replace(/\bUpdate\b/g, t('Pembaruan'))
    .replace(/\btrue\b/gi, t('Aktif'))
    .replace(/\bfalse\b/gi, t('Nonaktif'))
    .replace(/\bnull\b/gi, t('belum ada'))
    .replace(/\bundefined\b/gi, t('belum ada'));
  // Kode aksi snake_case yang masih tersisa (mikrotik_delete dll)
  // diterjemahkan lewat peta audit; kode lain jadi kata biasa.
  text = text.replace(/\b[a-z][a-z0-9]*(?:_[a-z0-9]+)+\b/gi, (code) => {
    const label = AUDIT_ACTION_LABELS[code.toLowerCase()]
      || TASK_TYPE_LABELS[code.toLowerCase()];
    return label ? t(label) : code.replace(/_/g, ' ');
  });
  return text.replace(/[ \t]{2,}/g, ' ').trim();
}

// Dialog konfirmasi dalam aplikasi (bukan confirm() bawaan browser):
// audit live 0.3.22 klik Hapus preset tidak memunculkan apa pun —
// confirm() bisa terhalang di HP/PWA/iframe dan tidak meninggalkan
// jejak. Dialog ini selalu tampil sekali klik, fokus awal di Batal
// (pilihan aman), Esc/klik latar = Batal. Cindy sembunyi selama
// dialog terbuka lewat CSS body:has(dialog[open]).
export function confirmDialog({ title, message, confirmLabel, cancelLabel } = {}) {
  return new Promise((resolve) => {
    const dialog = document.createElement('dialog');
    dialog.className = 'confirm-dialog';
    dialog.setAttribute('aria-label', title || t('Konfirmasi'));
    const head = document.createElement('h2');
    head.className = 'confirm-dialog-title';
    head.textContent = title || t('Konfirmasi');
    const body = document.createElement('p');
    body.className = 'confirm-dialog-message';
    body.textContent = message || '';
    const actions = document.createElement('div');
    actions.className = 'confirm-dialog-actions';
    const cancel = document.createElement('button');
    cancel.type = 'button';
    cancel.className = 'btn btn-ghost btn-sm';
    cancel.textContent = cancelLabel || t('Batal');
    const confirm = document.createElement('button');
    confirm.type = 'button';
    confirm.className = 'btn btn-sm btn-danger-solid';
    confirm.textContent = confirmLabel || t('Yakin');
    actions.append(cancel, confirm);
    dialog.append(head, body, actions);
    document.body.appendChild(dialog);
    let settled = false;
    const finish = (value) => {
      if (settled) return;
      settled = true;
      try { dialog.close(); } catch (_) {}
      dialog.remove();
      resolve(value);
    };
    cancel.addEventListener('click', () => finish(false));
    confirm.addEventListener('click', () => finish(true));
    dialog.addEventListener('cancel', (event) => { event.preventDefault(); finish(false); });
    dialog.addEventListener('click', (event) => {
      if (event.target === dialog) finish(false);
    });
    if (typeof dialog.showModal === 'function') dialog.showModal();
    else dialog.setAttribute('open', '');
    cancel.focus({ preventScroll: true });
  });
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

function loadingSkeletonHtml(title = '') {
  return `<div id="pageLoading" class="page-loading-skeleton" role="status" aria-live="polite">
    <div class="page-loading">${title ? t('Memuat {title}…', { title }) : t('Memuat…')}</div>
    <div class="skeleton-row" aria-hidden="true"></div>
    <div class="skeleton-row" aria-hidden="true"></div>
    <div class="skeleton-row short" aria-hidden="true"></div>
  </div>`;
}

// Loading tampil sinkron sebelum fetch/debounce. Mode skeleton/results
// mengosongkan konten lama seketika, jadi hasil lama tidak pernah tampil
// seolah hasil menu/filter/search yang baru.
// Memuat tidak boleh menggantung tanpa batas (audit: >7 menit):
// lewat 20 detik skeleton diganti pesan jujur + tombol Coba muat
// ulang. Render yang akhirnya selesai tetap menimpa pesan ini.
let pageLoadingTimer = null;
const PAGE_LOADING_LIMIT_MS = 20000;
function armPageLoadingLimit() {
  if (pageLoadingTimer) clearTimeout(pageLoadingTimer);
  pageLoadingTimer = setTimeout(() => {
    pageLoadingTimer = null;
    const el = document.getElementById('pageLoading');
    if (!el) return;
    el.classList.remove('page-loading-skeleton');
    el.innerHTML = '';
    const text = document.createElement('p');
    text.className = 'stale-data-banner';
    text.setAttribute('role', 'alert');
    text.textContent = t('Server belum menjawab dalam 20 detik, jadi data halaman ini belum diketahui (bukan kosong). Periksa koneksi panel, lalu coba muat ulang.');
    const retry = document.createElement('button');
    retry.type = 'button';
    retry.className = 'btn btn-sm';
    retry.dataset.action = 'reload-page';
    retry.textContent = t('Coba muat ulang');
    const wrap = document.createElement('div');
    wrap.className = 'row-wrap';
    wrap.appendChild(retry);
    el.append(text, wrap);
    $('#view')?.removeAttribute('aria-busy');
  }, PAGE_LOADING_LIMIT_MS);
}

export function setPageLoading(on, options = {}) {
  const view = $('#view');
  if (!view) return;
  if (on) {
    armPageLoadingLimit();
    view.setAttribute('aria-busy', 'true');
    if (options.resultsSelector) {
      const results = view.querySelector(options.resultsSelector);
      if (results && !results.querySelector('#pageLoading')) {
        results.innerHTML = loadingSkeletonHtml(options.title);
      }
      return;
    }
    if (options.skeleton) {
      if (!view.querySelector(':scope > #pageLoading.page-loading-skeleton')) {
        view.innerHTML = loadingSkeletonHtml(options.title);
      }
      return;
    }
    if (!document.getElementById('pageLoading')) {
      const el = document.createElement('div');
      el.id = 'pageLoading';
      el.className = 'page-loading';
      el.setAttribute('role', 'status');
      el.setAttribute('aria-live', 'polite');
      el.textContent = options.title ? t('Memuat {title}…', { title: options.title }) : t('Memuat…');
      view.prepend(el);
    }
  } else {
    if (pageLoadingTimer) { clearTimeout(pageLoadingTimer); pageLoadingTimer = null; }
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
