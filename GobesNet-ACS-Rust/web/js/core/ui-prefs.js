// Preferensi tampilan frontend saja (semua tersimpan di localStorage
// perangkat ini, tanpa endpoint baru):
// - sidebar desktop bisa dilipat (diingat)
// - menu favorit berbintang tampil di atas sidebar (diingat)
// - mode fokus NOC: sembunyikan sidebar/topbar, tombol keluar + Esc
// - tema ikut jam WIB (opsional): terang siang, redup sore, gelap malam
// - hemat data: refresh otomatis diperlambat + animasi/kaca dimatikan
// - Ctrl+K: palet perintah semua halaman + aksi (pencarian modem tetap
//   lewat kotak cari lama, palet menyediakan jalan pintas ke sana)
// - notifikasi anomali dari data Pusat Kendali yang sudah ada
//   (/api/insights): lencana + panel, toast hanya untuk anomali baru
//   dengan jeda anti-spam, tanpa bunyi dan tanpa endpoint tambahan.
// - urutan kartu dasbor naik/turun (diingat)
import { $, api, toast } from './api.js?v=0.3.36';
import { getAction, refresh } from './actions.js?v=0.3.36';
import { state } from './state.js?v=0.3.36';
import { t } from './i18n.js?v=0.3.36';
import { esc, liveAgeHtml, searchMatches, snapshotMsOf, snapshotStampText } from './utils.js?v=0.3.36';

const KEY = {
  collapsed: 'rust_acs_sidebar_collapsed',
  favs: 'rust_acs_fav_pages',
  themeClock: 'rust_acs_theme_clock',
  saver: 'rust_acs_data_saver',
  dashOrder: 'rust_acs_dash_order',
};

function lsGet(key, fallback = null) {
  try {
    const value = localStorage.getItem(key);
    return value === null ? fallback : value;
  } catch (_) { return fallback; }
}
function lsSet(key, value) {
  try { localStorage.setItem(key, value); } catch (_) {}
}
function lsJson(key, fallback) {
  try {
    const parsed = JSON.parse(lsGet(key, 'null'));
    return parsed ?? fallback;
  } catch (_) { return fallback; }
}

const isAuthedUi = () => !document.body.classList.contains('auth-locked')
  && !document.body.classList.contains('auth-pending');

// ---------- Sidebar dilipat (desktop) ----------

export function isSidebarCollapsed() {
  return document.body.classList.contains('sidebar-collapsed');
}

function applySidebarCollapsed(collapsed, { save = true } = {}) {
  document.body.classList.toggle('sidebar-collapsed', collapsed);
  if (save) lsSet(KEY.collapsed, String(collapsed));
  const btn = $('#sidebarCollapseBtn');
  if (btn) {
    btn.setAttribute('aria-expanded', String(!collapsed));
    const label = collapsed ? t('Bentangkan sidebar') : t('Lipat sidebar');
    btn.title = label;
    btn.setAttribute('aria-label', label);
  }
  const check = $('#prefSidebarCollapsed');
  if (check) check.checked = collapsed;
}

// ---------- Menu favorit ----------

function navPages() {
  // Sumber kebenaran = menu sidebar yang benar-benar tampil untuk role
  // ini (auth.js menyembunyikan menu admin untuk role lain).
  return [...document.querySelectorAll('#nav .nav-row')].map((row) => {
    const btn = row.querySelector('button[data-page]');
    if (!btn) return null;
    return {
      page: btn.dataset.page,
      label: btn.querySelector('span')?.textContent.trim() || btn.dataset.page,
      title: btn.title || '',
      icon: btn.querySelector('svg')?.outerHTML || '',
      hidden: row.hidden || btn.hidden,
    };
  }).filter(Boolean);
}

function favPages() {
  const saved = lsJson(KEY.favs, []);
  return Array.isArray(saved) ? saved.filter((p) => typeof p === 'string') : [];
}

export function renderFavorites() {
  const wrap = $('#favNav');
  const pages = navPages();
  const byPage = new Map(pages.map((p) => [p.page, p]));
  const favs = favPages().filter((p) => byPage.has(p) && !byPage.get(p).hidden);
  document.querySelectorAll('[data-action="toggle-fav"]').forEach((star) => {
    const on = favs.includes(star.dataset.favPage);
    star.classList.toggle('on', on);
    star.setAttribute('aria-pressed', String(on));
    const label = byPage.get(star.dataset.favPage)?.label || star.dataset.favPage;
    const text = on
      ? t('Hapus {label} dari favorit', { label })
      : t('Jadikan {label} favorit', { label });
    star.title = text;
    star.setAttribute('aria-label', text);
  });
  if (!wrap) return;
  wrap.hidden = favs.length === 0;
  const list = $('#favNavList');
  if (list) {
    list.innerHTML = favs.map((page) => {
      const item = byPage.get(page);
      return `<button type="button" class="nav-item fav-item" data-action="go" data-page="${esc(page)}" title="${esc(item.title || item.label)}">
        ${item.icon}<span>${esc(item.label)}</span>
      </button>`;
    }).join('');
  }
  // Tandai aktif sama seperti updateChrome (favorit baru dirender).
  const activePage = state.page === 'detail' ? 'devices' : state.page === 'tv' ? 'pusat' : state.page;
  wrap.querySelectorAll('button[data-page]').forEach((btn) => {
    const active = btn.dataset.page === activePage;
    btn.classList.toggle('active', active);
    if (active) btn.setAttribute('aria-current', 'page');
    else btn.removeAttribute('aria-current');
  });
}

function toggleFav(page) {
  const favs = favPages();
  const idx = favs.indexOf(page);
  if (idx >= 0) favs.splice(idx, 1);
  else favs.push(page);
  lsSet(KEY.favs, JSON.stringify(favs));
  renderFavorites();
  const label = navPages().find((p) => p.page === page)?.label || page;
  toast(idx >= 0
    ? t('{label} dihapus dari favorit', { label })
    : t('{label} jadi favorit, tampil di atas sidebar', { label }));
}

// ---------- Mode fokus NOC ----------

export function isFocusMode() {
  return document.body.classList.contains('focus-mode');
}

async function setFocusMode(on, { page = null } = {}) {
  if (on && page && state.page !== page) {
    state.page = page;
    state.deviceId = null;
    await refresh({ skeleton: true });
  }
  document.body.classList.toggle('focus-mode', on);
  document.body.classList.remove('sidebar-open');
  const exit = $('#focusExitBtn');
  if (exit) exit.hidden = !on;
  closePanels();
  if (on) toast(t('Mode fokus aktif. Tekan Esc atau tombol Keluar fokus untuk kembali.'));
}

// ---------- Tema ikut jam (WIB) ----------

export function isThemeClockOn() {
  return lsGet(KEY.themeClock, 'false') === 'true';
}

function wibHour(date = new Date()) {
  try {
    const hour = new Intl.DateTimeFormat('en-GB', {
      timeZone: 'Asia/Jakarta', hour: 'numeric', hour12: false,
    }).format(date);
    const parsed = parseInt(hour, 10);
    if (Number.isFinite(parsed)) return parsed % 24;
  } catch (_) {}
  return date.getHours();
}

// Terang siang 06.00-16.59, redup sore 17.00-18.59, gelap malam sisanya.
export function themeForHour(hour) {
  if (hour >= 6 && hour < 17) return 'light';
  if (hour >= 17 && hour < 19) return 'dim';
  return 'dark';
}

function applyThemeClock() {
  if (!isThemeClockOn()) return;
  const theme = themeForHour(wibHour());
  if (document.documentElement.dataset.theme !== theme) {
    document.documentElement.dataset.theme = theme;
  }
  lsSet('rust_acs_theme', theme);
}

function setThemeClock(on) {
  lsSet(KEY.themeClock, String(on));
  const check = $('#prefThemeClock');
  if (check) check.checked = on;
  if (on) {
    applyThemeClock();
    toast(t('Tema ikut jam aktif: terang siang, redup sore, gelap malam (WIB).'));
  } else {
    toast(t('Tema ikut jam mati. Tema sekarang tetap dipakai.'));
  }
}

// Ganti tema manual mematikan tema-ikut-jam agar tidak bertengkar.
export function disableThemeClockForManual() {
  if (!isThemeClockOn()) return false;
  lsSet(KEY.themeClock, 'false');
  const check = $('#prefThemeClock');
  if (check) check.checked = false;
  return true;
}

// ---------- Hemat data ----------

function applyDataSaver(on, { save = true } = {}) {
  state.dataSaver = on;
  document.body.classList.toggle('data-saver', on);
  if (save) lsSet(KEY.saver, String(on));
  const check = $('#prefDataSaver');
  if (check) check.checked = on;
  // status.js mendengar ini untuk menjadwal ulang muat ulang otomatis.
  window.dispatchEvent(new CustomEvent('ui-prefs-changed'));
  scheduleAnomalyPoll();
}

// ---------- Panel kecil topbar (Tampilan + Anomali) ----------

function closePanels(except = null) {
  ['#tampilanPanel', '#anomalyPanel'].forEach((selector) => {
    const panel = $(selector);
    if (panel && panel !== except) panel.hidden = true;
  });
  $('#tampilanBtn')?.setAttribute('aria-expanded', String($('#tampilanPanel')?.hidden === false));
  $('#anomalyBtn')?.setAttribute('aria-expanded', String($('#anomalyPanel')?.hidden === false));
}

export function anyPanelOpen() {
  return $('#tampilanPanel')?.hidden === false || $('#anomalyPanel')?.hidden === false;
}

function togglePanel(selector) {
  const panel = $(selector);
  if (!panel) return;
  const willOpen = panel.hidden;
  closePanels();
  panel.hidden = !willOpen;
  $('#tampilanBtn')?.setAttribute('aria-expanded', String($('#tampilanPanel')?.hidden === false));
  $('#anomalyBtn')?.setAttribute('aria-expanded', String($('#anomalyPanel')?.hidden === false));
  if (willOpen && selector === '#anomalyPanel') renderAnomalyPanel();
  if (willOpen && selector === '#tampilanPanel') syncTampilanPanel();
}

function syncTampilanPanel() {
  const themeCheck = $('#prefThemeClock');
  if (themeCheck) themeCheck.checked = isThemeClockOn();
  const saverCheck = $('#prefDataSaver');
  if (saverCheck) saverCheck.checked = Boolean(state.dataSaver);
  const collapseCheck = $('#prefSidebarCollapsed');
  if (collapseCheck) collapseCheck.checked = isSidebarCollapsed();
  const userLine = $('#tampilanUser');
  if (userLine) {
    const chip = $('#currentUser');
    userLine.textContent = chip && !chip.hidden ? chip.textContent : '';
    userLine.hidden = !userLine.textContent;
  }
}

// ---------- Notifikasi anomali (data Pusat Kendali) ----------

const anomaly = {
  timer: null,
  baselineDone: false,
  titles: new Set(),
  offline: null,
  critical: null,
  items: [],
  counts: null,
  checkedAt: null,
  snapshotAt: null,
  failed: false,
  lastToastAt: 0,
  inflight: false,
};

const isObj = (v) => v && typeof v === 'object' && !Array.isArray(v);
function pickNum(obj, keys) {
  for (const key of keys) {
    const value = obj?.[key];
    if (Array.isArray(value)) return value.length;
    const n = typeof value === 'number' ? value : Number(value);
    if (value !== null && value !== undefined && value !== '' && Number.isFinite(n)) return n;
  }
  return null;
}
function pickStr(obj, keys) {
  for (const key of keys) {
    const value = obj?.[key];
    if (typeof value === 'string' && value.trim()) return value.trim();
    if (typeof value === 'number') return String(value);
  }
  return '';
}

// Parser ringan yang toleran, meniru alias field di halaman Pusat.
function parseInsights(raw) {
  const root = isObj(raw?.insights) ? raw.insights : isObj(raw?.data) ? raw.data : (isObj(raw) ? raw : {});
  const summaryPart = isObj(root.summary) ? root.summary : isObj(root.ringkasan) ? root.ringkasan : {};
  const summary = { ...root, ...summaryPart };
  let priorities = [];
  for (const key of ['priorities', 'priority_items', 'prioritas', 'perlu_tindakan', 'alerts']) {
    if (Array.isArray(root[key])) { priorities = root[key]; break; }
  }
  const items = priorities.slice(0, 30).map((row) => {
    if (!isObj(row)) return { title: String(row ?? ''), detail: '' };
    return {
      title: pickStr(row, ['title', 'judul', 'name', 'nama', 'label', 'pppoe_username', 'device_name']) || t('Perlu dicek'),
      detail: pickStr(row, ['detail', 'description', 'keterangan', 'message', 'reason', 'alasan', 'note']),
    };
  }).filter((item) => item.title);
  return {
    items,
    snapshotAt: root.generated_at ?? root.snapshot_at ?? root.updated_at ?? null,
    counts: {
      priorities: priorities.length,
      offline: pickNum(summary, ['offline', 'offline_devices', 'modem_offline', 'total_offline']),
      critical: pickNum(summary, ['rx_critical']),
      weak: pickNum(summary, ['weak', 'weak_signal', 'sinyal_lemah', 'high_rx_devices']),
      failed: pickNum(summary, ['failed_tasks', 'failed', 'tugas_gagal']),
    },
  };
}

function updateAnomalyBadge() {
  const badge = $('#anomalyBadge');
  const btn = $('#anomalyBtn');
  if (!badge || !btn) return;
  const count = anomaly.counts?.priorities ?? null;
  badge.hidden = !count;
  badge.textContent = count > 99 ? '99+' : String(count || '');
  const stamp = anomaly.snapshotAt ? ` · ${snapshotStampText(anomaly.snapshotAt)}` : '';
  const failedNote = anomaly.failed
    ? ` · ${t('pemeriksaan terakhir gagal, angka ini data terakhir')}` : '';
  btn.title = (count
    ? t('Anomali: {count} perlu tindakan (dari Pusat Kendali)', { count })
    : t('Anomali jaringan (dari Pusat Kendali)')) + stamp + failedNote;
  btn.setAttribute('aria-label', btn.title);
}

function renderAnomalyPanel() {
  const body = $('#anomalyPanelBody');
  if (!body) return;
  if (!anomaly.checkedAt) {
    body.innerHTML = `<p class="ui-panel-note">${esc(anomaly.failed
      ? t('Data anomali belum bisa dibaca dari Pusat Kendali. Coba lagi sebentar lagi.')
      : t('Memeriksa data Pusat Kendali…'))}</p>`;
    if (!anomaly.failed) pollAnomalies();
    return;
  }
  const c = anomaly.counts || {};
  const chips = [
    [t('Perlu tindakan'), c.priorities],
    [t('Modem offline'), c.offline],
    [t('Sinyal kritis'), c.critical],
    [t('Tugas gagal'), c.failed],
  ].filter(([, value]) => value !== null && value !== undefined);
  const list = anomaly.items.length
    ? `<ul class="anomaly-list">${anomaly.items.slice(0, 8).map((item) => `
        <li><strong>${esc(item.title)}</strong>${item.detail && item.detail !== item.title ? `<small>${esc(item.detail)}</small>` : ''}</li>`).join('')}
      </ul>${anomaly.items.length > 8 ? `<p class="ui-panel-note">${esc(t('…dan {count} lainnya di Pusat Kendali.', { count: anomaly.items.length - 8 }))}</p>` : ''}`
    : `<p class="ui-panel-note">${esc(anomaly.failed
      ? t('Pada data terakhir tidak ada anomali, tetapi pemeriksaan terakhir gagal jadi keadaan sekarang belum diketahui.')
      : t('Tidak ada anomali yang perlu tindakan saat ini.'))}</p>`;
  body.innerHTML = `
    ${anomaly.failed ? `<p class="ui-panel-note">${esc(t('Pemeriksaan anomali terakhir gagal (server belum menjawab dalam 12 detik); angka di bawah data terakhir berlabel jam snapshot.'))}</p>` : ''}
    <div class="anomaly-chips">${chips.map(([label, value]) => `
      <span class="anomaly-chip">${esc(label)} <strong>${esc(value)}</strong></span>`).join('')}
    </div>
    ${list}
    <p class="ui-panel-note">${anomaly.snapshotAt ? liveAgeHtml(anomaly.snapshotAt, 'stamp') : esc(snapshotStampText(anomaly.snapshotAt))} · ${esc(t('Diperiksa {time} WIB · sumber data Pusat Kendali, tanpa bunyi.', {
      time: new Date(anomaly.checkedAt).toLocaleTimeString('id-ID', { timeZone: 'Asia/Jakarta', hour: '2-digit', minute: '2-digit' }),
    }))}</p>`;
}

async function pollAnomalies() {
  if (anomaly.inflight || !isAuthedUi() || document.hidden || state.page === 'tv') return;
  anomaly.inflight = true;
  try {
    const raw = await api('/api/insights', { timeoutMs: 12000 }).catch(() => null);
    if (!raw || raw.ok === false) {
      anomaly.failed = true;
      updateAnomalyBadge();
      if ($('#anomalyPanel')?.hidden === false) renderAnomalyPanel();
      return;
    }
    anomaly.failed = false;
    applyInsights(raw, { toastAllowed: true });
  } finally {
    anomaly.inflight = false;
  }
}

// Satu sumber badge anomali: snapshot yang sedang ditampilkan
// Pusat/TV langsung memperbarui badge (tanpa toast), dan polling
// latar memakai jalur yang sama. Badge tidak boleh beda angka dari
// halaman Pusat yang sedang dibuka hanya karena jam ambilnya beda.
export function noteInsightsSnapshot(raw) {
  if (!raw || raw.ok === false) return;
  const incomingMs = snapshotMsOf(raw.generated_at ?? raw.snapshot_at ?? raw.updated_at);
  const currentMs = snapshotMsOf(anomaly.snapshotAt);
  // Snapshot tampil yang lebih lama dari yang sudah diketahui badge
  // (mis. lukisan cache) tidak menimpa badge yang lebih segar;
  // snapshot sama/lebih baru selalu menyelaraskan badge.
  if (incomingMs !== null && currentMs !== null && incomingMs < currentMs) return;
  applyInsights(raw, { toastAllowed: false });
}

function applyInsights(raw, { toastAllowed }) {
    const parsed = parseInsights(raw);
    const titles = new Set(parsed.items.map((item) => item.title));
    const newTitles = [...titles].filter((title) => !anomaly.titles.has(title));
    const offlineUp = anomaly.offline !== null && parsed.counts.offline !== null
      && parsed.counts.offline > anomaly.offline;
    const criticalUp = anomaly.critical !== null && parsed.counts.critical !== null
      && parsed.counts.critical > anomaly.critical;

    anomaly.failed = false;
    anomaly.items = parsed.items;
    anomaly.counts = parsed.counts;
    anomaly.snapshotAt = parsed.snapshotAt;
    anomaly.checkedAt = Date.now();
    updateAnomalyBadge();
    if ($('#anomalyPanel')?.hidden === false) renderAnomalyPanel();

    // Anti-spam: pemeriksaan pertama hanya jadi patokan (lencana saja),
    // toast hanya untuk anomali yang benar-benar baru/bertambah, jeda
    // minimal 10 menit antar-toast, dan tidak mengganggu saat pengguna
    // sudah membuka Pusat Kendali/Mode TV.
    const now = Date.now();
    const mayToast = toastAllowed && anomaly.baselineDone
      && now - anomaly.lastToastAt >= 10 * 60 * 1000
      && state.page !== 'pusat' && state.page !== 'tv';
    if (mayToast && newTitles.length) {
      anomaly.lastToastAt = now;
      toast(newTitles.length === 1
        ? t('Anomali baru: {title}', { title: newTitles[0] })
        : t('{count} anomali baru, contoh: {title}', { count: newTitles.length, title: newTitles[0] }));
    } else if (mayToast && (offlineUp || criticalUp)) {
      anomaly.lastToastAt = now;
      toast(offlineUp
        ? t('Modem offline bertambah jadi {count}. Lihat Pusat Kendali.', { count: parsed.counts.offline })
        : t('Sinyal kritis bertambah jadi {count} modem. Lihat Pusat Kendali.', { count: parsed.counts.critical }));
    }
    anomaly.titles = titles;
    anomaly.offline = parsed.counts.offline;
    anomaly.critical = parsed.counts.critical;
    anomaly.baselineDone = true;
}

// Judul/aria badge anomali memuat label Segar/Basi + umur: perbarui
// tiap detik dari jam snapshot yang sama, jangan membeku (audit:
// badge "Segar 16 detik lalu" masih tampil 3 menit kemudian).
let anomalyStampTimer = null;
function startAnomalyStampTimer() {
  if (anomalyStampTimer) return;
  anomalyStampTimer = setInterval(() => {
    if (anomaly.snapshotAt) updateAnomalyBadge();
  }, 1000);
}

function scheduleAnomalyPoll() {
  startAnomalyStampTimer();
  if (anomaly.timer) clearTimeout(anomaly.timer);
  const interval = state.dataSaver ? 5 * 60 * 1000 : 2 * 60 * 1000;
  anomaly.timer = setTimeout(async () => {
    // Mode Manual: polling latar berhenti (pemeriksaan awal dan
    // sinkronisasi snapshot Pusat/TV yang sedang ditampilkan tetap
    // jalan, badge tetap seumur halaman).
    if (state.autoPollOn !== false) await pollAnomalies();
    scheduleAnomalyPoll();
  }, interval);
}

// ---------- Palet perintah Ctrl+K ----------

let paletteItems = [];
let paletteActive = 0;

function paletteCatalog(query) {
  const pages = navPages().filter((p) => !p.hidden).map((p) => ({
    kind: t('Halaman'),
    label: p.label,
    hint: p.title,
    keywords: `${p.page} ${p.label} ${p.title}`,
    run: async () => { state.page = p.page; state.deviceId = null; await refresh({ skeleton: true }); },
  }));
  pages.push({
    kind: t('Halaman'), label: t('Mode TV NOC'), hint: t('Wallboard Pusat Kendali layar penuh'),
    keywords: 'tv noc wallboard layar penuh pusat',
    run: async () => { state.page = 'tv'; state.deviceId = null; await refresh({ skeleton: true }); },
  });
  if (state.role === 'admin') {
    pages.push({
      kind: t('Halaman'), label: t('Profil merek modem'), hint: t('Profil parsing parameter per merek modem'),
      keywords: 'profiles profil merek vendor',
      run: async () => { state.page = 'profiles'; state.deviceId = null; await refresh({ skeleton: true }); },
    });
  }
  const actions = [
    { label: t('Muat ulang halaman'), keywords: 'refresh reload muat ulang', run: () => refresh({ skeleton: true, force: true }) },
    { label: t('Cari modem / ONU'), hint: t('Kotak pencarian modem di atas'), keywords: 'cari modem onu pppoe ssid mac serial',
      run: async () => { if (isFocusMode()) await setFocusMode(false); const s = $('#globalSearch'); if (s) { s.focus(); s.select(); } } },
    { label: isFocusMode() ? t('Keluar mode fokus') : t('Mode fokus halaman ini'),
      hint: t('Sembunyikan sidebar dan topbar'), keywords: 'fokus focus noc sembunyi sidebar',
      run: () => setFocusMode(!isFocusMode()) },
    { label: t('Mode fokus Pusat Kendali'), hint: t('Buka Pusat Kendali tanpa sidebar/topbar'),
      keywords: 'fokus pusat kendali noc',
      run: () => setFocusMode(true, { page: 'pusat' }) },
    { label: isSidebarCollapsed() ? t('Bentangkan sidebar') : t('Lipat sidebar'),
      keywords: 'sidebar lipat collapse kecil',
      run: () => applySidebarCollapsed(!isSidebarCollapsed()) },
    { label: t('Ganti tema (Gelap/Redup/Terang)'), keywords: 'tema theme gelap terang redup dark light',
      run: () => getAction('toggle-theme')?.() },
    { label: isThemeClockOn() ? t('Matikan tema ikut jam') : t('Tema ikut jam (terang siang, redup sore, gelap malam)'),
      keywords: 'tema jam otomatis siang sore malam',
      run: () => setThemeClock(!isThemeClockOn()) },
    { label: state.dataSaver ? t('Matikan hemat data') : t('Hemat data (refresh pelan, tanpa animasi)'),
      keywords: 'hemat data saver kuota pelan',
      run: () => { applyDataSaver(!state.dataSaver); toast(state.dataSaver ? t('Hemat data aktif: refresh otomatis paling cepat 1 menit, animasi mati.') : t('Hemat data mati.')); } },
    { label: t('Lihat anomali jaringan'), keywords: 'anomali notifikasi peringatan prioritas',
      run: async () => { if (isFocusMode()) await setFocusMode(false); togglePanel('#anomalyPanel'); } },
    { label: t('Atur ulang urutan kartu dasbor'), keywords: 'dasbor kartu urutan reset',
      run: () => { lsSet(KEY.dashOrder, '[]'); if (state.page === 'dashboard') refresh(); toast(t('Urutan kartu dasbor dikembalikan seperti semula.')); } },
    { label: t('Ganti bahasa / Change language'), keywords: 'bahasa language english indonesia',
      run: () => getAction('toggle-language')?.() },
  ];
  if (!$('#logoutBtn')?.hidden) {
    actions.push({ label: t('Keluar'), keywords: 'logout keluar sign out', run: () => getAction('logout')?.() });
  }
  const all = [...pages, ...actions.map((a) => ({ kind: t('Aksi'), hint: '', ...a }))];
  const q = query.trim();
  const filtered = q
    ? all.filter((item) => searchMatches(q, [item.label, item.hint, item.keywords]))
    : all;
  // Jalan pintas pencarian modem tetap tersedia dari palet.
  if (q) {
    filtered.push({
      kind: t('Cari'),
      label: t('Cari modem/ONU "{q}"', { q: query.trim() }),
      hint: t('Saran modem dan ONU seperti kotak cari di atas'),
      keywords: '',
      run: async () => {
        if (isFocusMode()) await setFocusMode(false);
        const search = $('#globalSearch');
        if (!search) return;
        search.value = query.trim();
        search.focus();
        getAction('global-search-suggest')?.(search);
      },
    });
  }
  return filtered;
}

function renderPaletteList() {
  const list = $('#cmdPaletteList');
  const input = $('#cmdPaletteInput');
  if (!list || !input) return;
  paletteItems = paletteCatalog(input.value);
  paletteActive = Math.min(paletteActive, Math.max(0, paletteItems.length - 1));
  list.innerHTML = paletteItems.length
    ? paletteItems.map((item, idx) => `
      <button type="button" class="cmd-item${idx === paletteActive ? ' active' : ''}" data-cmd-idx="${idx}" role="option" aria-selected="${idx === paletteActive}">
        <span class="cmd-kind">${esc(item.kind)}</span>
        <span class="cmd-label">${esc(item.label)}${item.hint ? `<small>${esc(item.hint)}</small>` : ''}</span>
      </button>`).join('')
    : `<p class="ui-panel-note">${esc(t('Tidak ada halaman/aksi yang cocok.'))}</p>`;
  list.querySelector('.cmd-item.active')?.scrollIntoView({ block: 'nearest' });
}

export function isPaletteOpen() {
  return Boolean($('#cmdPalette')?.open);
}

export function openPalette() {
  const dialog = $('#cmdPalette');
  const input = $('#cmdPaletteInput');
  if (!dialog || !input || dialog.open) return;
  closePanels();
  input.value = '';
  paletteActive = 0;
  renderPaletteList();
  dialog.showModal();
  input.focus();
}

function closePalette() {
  const dialog = $('#cmdPalette');
  if (dialog?.open) dialog.close();
}

async function runPaletteItem(idx) {
  const item = paletteItems[idx];
  if (!item) return;
  closePalette();
  await item.run();
}

// ---------- Urutan kartu dasbor ----------

export const DASH_CARDS = ['sinyal', 'merek', 'kesehatan', 'perhatian'];

export function dashCardOrder() {
  const saved = lsJson(KEY.dashOrder, []);
  const order = [...new Set((Array.isArray(saved) ? saved : []).filter((id) => DASH_CARDS.includes(id)))];
  DASH_CARDS.forEach((id) => { if (!order.includes(id)) order.push(id); });
  return order;
}

export function dashOrderStyle(id) {
  return `order:${dashCardOrder().indexOf(id) + 1}`;
}

export function dashMoveHtml(id) {
  const order = dashCardOrder();
  const idx = order.indexOf(id);
  return `<span class="dash-move" role="group" aria-label="${esc(t('Atur urutan kartu'))}">
    <button type="button" class="dash-move-btn" data-action="dash-move" data-card="${esc(id)}" data-dir="-1"
      ${idx <= 0 ? 'disabled' : ''} title="${esc(t('Pindah kartu ke atas'))}" aria-label="${esc(t('Pindah kartu ke atas'))}">↑</button>
    <button type="button" class="dash-move-btn" data-action="dash-move" data-card="${esc(id)}" data-dir="1"
      ${idx >= order.length - 1 ? 'disabled' : ''} title="${esc(t('Pindah kartu ke bawah'))}" aria-label="${esc(t('Pindah kartu ke bawah'))}">↓</button>
  </span>`;
}

function moveDashCard(id, dir) {
  const order = dashCardOrder();
  const idx = order.indexOf(id);
  const next = idx + dir;
  if (idx < 0 || next < 0 || next >= order.length) return;
  [order[idx], order[next]] = [order[next], order[idx]];
  lsSet(KEY.dashOrder, JSON.stringify(order));
  // Terapkan langsung tanpa muat ulang data: tukar order + perbarui
  // tombol naik/turun di tempat.
  order.forEach((cardId, pos) => {
    const panel = document.querySelector(`[data-card-id="${cardId}"]`);
    if (panel) panel.style.order = String(pos + 1);
    const group = panel?.querySelector('.dash-move');
    if (group) group.outerHTML = dashMoveHtml(cardId);
  });
}

// ---------- Aksi + inisialisasi ----------

export const uiActions = {
  'toggle-sidebar-collapse': () => applySidebarCollapsed(!isSidebarCollapsed()),
  'toggle-fav': (el) => toggleFav(el.dataset.favPage),
  'toggle-focus': () => setFocusMode(!isFocusMode()),
  'exit-focus': () => setFocusMode(false),
  'open-palette': () => openPalette(),
  'toggle-anomaly': () => togglePanel('#anomalyPanel'),
  'toggle-tampilan': () => togglePanel('#tampilanPanel'),
  'dash-move': (el) => moveDashCard(el.dataset.card, parseInt(el.dataset.dir, 10) || 0),
  'dash-reset-order': () => {
    lsSet(KEY.dashOrder, '[]');
    if (state.page === 'dashboard') refresh();
    toast(t('Urutan kartu dasbor dikembalikan seperti semula.'));
  },
};

export function handleUiEscape() {
  if (isPaletteOpen()) { closePalette(); return true; }
  if (anyPanelOpen()) { closePanels(); return true; }
  if (isFocusMode()) { setFocusMode(false); return true; }
  return false;
}

let uiBound = false;

export function initUiPrefs() {
  applySidebarCollapsed(lsGet(KEY.collapsed, 'false') === 'true', { save: false });
  applyDataSaver(Boolean(state.dataSaver), { save: false });
  applyThemeClock();
  renderFavorites();
  syncTampilanPanel();
  updateAnomalyBadge();
  // Tema ikut jam dicek tiap menit; hemat data tidak mengubah ini
  // karena hanya membaca jam lokal, tanpa jaringan.
  setInterval(applyThemeClock, 60 * 1000);
  scheduleAnomalyPoll();
  // Pemeriksaan anomali pertama ditunda agar tidak berebut dengan
  // muat halaman awal; hasilnya hanya lencana, tanpa toast.
  setTimeout(pollAnomalies, 4000);

  if (uiBound) return;
  uiBound = true;

  $('#prefThemeClock')?.addEventListener('change', (event) => setThemeClock(event.target.checked));
  $('#prefDataSaver')?.addEventListener('change', (event) => {
    applyDataSaver(event.target.checked);
    toast(state.dataSaver
      ? t('Hemat data aktif: refresh otomatis paling cepat 1 menit, animasi mati.')
      : t('Hemat data mati.'));
  });
  $('#prefSidebarCollapsed')?.addEventListener('change', (event) => applySidebarCollapsed(event.target.checked));
  $('#prefFocusBtn')?.addEventListener('click', () => setFocusMode(true));
  $('#prefPaletteBtn')?.addEventListener('click', () => openPalette());
  $('#prefDashResetBtn')?.addEventListener('click', () => uiActions['dash-reset-order']());

  // Klik di luar panel topbar menutupnya; klik menu di dalam panel
  // (mis. Buka Pusat Kendali) juga menutup.
  document.addEventListener('click', (event) => {
    if (event.target.closest('#anomalyPanel [data-action="go"]')) { closePanels(); return; }
    if (!event.target.closest('#tampilanPanel, #anomalyPanel, #tampilanBtn, #anomalyBtn')) closePanels();
  });

  const paletteInput = $('#cmdPaletteInput');
  paletteInput?.addEventListener('input', () => { paletteActive = 0; renderPaletteList(); });
  paletteInput?.addEventListener('keydown', (event) => {
    if (event.key === 'ArrowDown' || event.key === 'ArrowUp') {
      event.preventDefault();
      if (!paletteItems.length) return;
      paletteActive = (paletteActive + (event.key === 'ArrowDown' ? 1 : -1) + paletteItems.length) % paletteItems.length;
      renderPaletteList();
    } else if (event.key === 'Enter') {
      event.preventDefault();
      runPaletteItem(paletteActive);
    }
  });
  $('#cmdPaletteList')?.addEventListener('click', (event) => {
    const btn = event.target.closest('[data-cmd-idx]');
    if (btn) runPaletteItem(parseInt(btn.dataset.cmdIdx, 10));
  });
  $('#cmdPaletteList')?.addEventListener('mouseover', (event) => {
    const btn = event.target.closest('[data-cmd-idx]');
    if (!btn) return;
    const idx = parseInt(btn.dataset.cmdIdx, 10);
    if (idx === paletteActive) return;
    paletteActive = idx;
    document.querySelectorAll('#cmdPaletteList .cmd-item').forEach((item, i) => {
      item.classList.toggle('active', i === idx);
      item.setAttribute('aria-selected', String(i === idx));
    });
  });
  // Klik latar dialog palet menutupnya.
  $('#cmdPalette')?.addEventListener('click', (event) => {
    if (event.target === event.currentTarget) closePalette();
  });

  // Kembali ke tab sesudah lama di latar: periksa anomali sekali
  // (tetap tunduk jeda toast), bukan menunggu jadwal berikutnya.
  document.addEventListener('visibilitychange', () => {
    if (document.hidden || state.autoPollOn === false) return;
    if (!anomaly.checkedAt || Date.now() - anomaly.checkedAt > 60 * 1000) pollAnomalies();
  });
}

// Dipanggil sesudah auth diketahui / sesudah login: menu admin yang
// disembunyikan tidak boleh bocor ke favorit, dan anomali mulai dicek.
export function syncUiPrefsAfterAuth() {
  renderFavorites();
  syncTampilanPanel();
  if (isAuthedUi()) setTimeout(pollAnomalies, 1500);
}
