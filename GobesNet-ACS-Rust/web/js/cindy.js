// Cindy — asisten chat/suara Gobes Net ACS.
//
// Keamanan: pemahaman perintah + konfirmasi ada di backend
// (POST /api/cindy/command, allowlist). File ini hanya menampilkan
// jawaban, kartu konfirmasi dari server, dan menjalankan aksi
// tampilan yang sudah disahkan server (navigasi/cari/saring/refresh
// halaman). Aksi berisiko (reboot/refresh modem, poll OLT/MikroTik)
// dieksekusi server sesudah token konfirmasi sekali pakai dikirim
// balik; frontend tidak pernah memanggil endpoint reboot/poll langsung.
//
// Suara:
// - Mic tekan-untuk-bicara (Web Speech id-ID) bila browser mendukung.
// - Wake "Halo Cindy" / "Hey Jarvis": OPT-IN lewat tombol di panel,
//   mati secara bawaan, indikator jelas di tombol Cindy. Browser
//   butuh izin mic + halaman aman (HTTPS/localhost); tanpa itu wake
//   dinyatakan tidak tersedia, chat ketik tetap jalan. Wake berhenti
//   saat panel ditutup? Tidak — wake memang untuk membuka panel; ia
//   berhenti bila dimatikan, izin ditolak, atau pengguna logout.
// - TTS hanya untuk balasan penting (field `speak` pendek dari
//   server + prompt konfirmasi), bisa dimatikan, tidak menumpuk.

import { api } from './core/api.js?v=0.3.34';
import { refresh } from './core/actions.js?v=0.3.34';
import { state } from './core/state.js?v=0.3.34';
import { snapshotMsOf, snapshotStampText } from './core/utils.js?v=0.3.34';

const VOICE_KEY = 'rust_acs_cindy_voice';
const WAKE_KEY = 'rust_acs_cindy_wake';
const DISCLAIMER_KEY = 'rust_acs_cindy_disclaimer_shown';
// Disclaimer pendek hanya sekali per sesi browser (sessionStorage):
// buka-tutup panel / login ulang di sesi yang sama tidak mengulanginya,
// sesi browser baru menampilkannya lagi sekali.
let disclaimerShown = false;
try { disclaimerShown = sessionStorage.getItem(DISCLAIMER_KEY) === '1'; } catch (_) {}
function markDisclaimerShown() {
  disclaimerShown = true;
  try { sessionStorage.setItem(DISCLAIMER_KEY, '1'); } catch (_) {}
}
const PAGES = new Set([
  'dashboard', 'pusat', 'tv', 'devices', 'faults', 'olt', 'mikrotik',
  'briefing', 'acs', 'settings', 'import', 'profiles',
]);
const FILTERS = new Set(['all', 'online', 'offline', 'crit', 'incomplete']);

let root = null;
let panelEl = null;
let logEl = null;
let inputEl = null;
let micBtn = null;
let voiceBtn = null;
let wakeBtn = null;
let fabBtn = null;
let chipsEl = null;
let sendBtn = null;
let minimizeBtn = null;
let speakingBar = null;
let speaking = false;
let speakToken = 0;
let pending = null; // { token, label, risk, expiresAt, cardEl }
let busy = false;
let activeRequest = null; // { controller, reason } untuk batal/timeout jujur

// Batas tunggu di browser. Pertanyaan status: server sendiri
// berhenti di 20 detik, browser memberi sedikit kelonggaran lalu
// berhenti menunggu dan mengatakannya (bukan menggantung 30–45
// detik tanpa kabar). Aksi terkonfirmasi (poll OLT/MikroTik) memang
// bisa lama, jadi batasnya lebih panjang — progres + detik tetap
// tampil, dan membatalkan menunggu TIDAK membatalkan aksi yang
// sudah terkirim ke server.
const ANSWER_TIMEOUT_MS = 25_000;
const ACTION_TIMEOUT_MS = 120_000;
let lastCommand = '';
let lastReply = '';
let lastSuggestedPage = '';

let voiceOn = true;
try { voiceOn = localStorage.getItem(VOICE_KEY) !== 'false'; } catch (_) {}
let wakeOn = false;
try { wakeOn = localStorage.getItem(WAKE_KEY) === 'true'; } catch (_) {}

// ---------- TTS (suara penting saja) ----------

function pickIndonesianVoice() {
  try {
    const voices = window.speechSynthesis?.getVoices() || [];
    return voices.find((v) => /^id([-_]|$)/i.test(v.lang || ''))
      || voices.find((v) => /indonesia/i.test(v.name || ''))
      || null;
  } catch (_) { return null; }
}

// Bilah "Cindy sedang bicara" + tombol Berhenti hanya tampil selama
// suara benar-benar jalan, supaya pengguna bisa memotong ucapan
// panjang tanpa mematikan suara Cindy seterusnya.
function setSpeaking(on) {
  speaking = on;
  if (speakingBar) speakingBar.hidden = !on;
}

function speak(text) {
  if (!voiceOn || !window.speechSynthesis || !text) return;
  const clean = String(text).replace(/\s+/g, ' ').trim().slice(0, 240);
  if (!clean) return;
  try {
    const token = ++speakToken;
    window.speechSynthesis.cancel(); // tidak antre/menumpuk
    const utter = new SpeechSynthesisUtterance(clean);
    utter.lang = 'id-ID';
    const voice = pickIndonesianVoice();
    if (voice) utter.voice = voice;
    utter.rate = 1;
    utter.pitch = 1.05;
    // Jangan sampai suara Cindy sendiri memicu wake word. Token
    // menjaga onend/onerror ucapan lama (akibat cancel) tidak
    // menyembunyikan bilah Berhenti milik ucapan yang baru.
    utter.onstart = () => { if (token === speakToken) { setSpeaking(true); pauseWakeForSpeech(); } };
    utter.onend = () => { if (token === speakToken) { setSpeaking(false); resumeWakeAfterSpeech(); } };
    utter.onerror = () => { if (token === speakToken) { setSpeaking(false); resumeWakeAfterSpeech(); } };
    setSpeaking(true); // sebagian browser lambat memicu onstart
    window.speechSynthesis.speak(utter);
  } catch (_) { setSpeaking(false); /* tanpa TTS: teks tetap jalan */ }
}

function stopSpeaking() {
  speakToken += 1; // abaikan onend/onerror susulan dari ucapan ini
  try { window.speechSynthesis?.cancel(); } catch (_) {}
  setSpeaking(false);
  resumeWakeAfterSpeech();
}

// ---------- Panel chat ----------

const ICON_CHAT = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z"/></svg>';
const ICON_MIC = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2M12 19v3"/></svg>';
const ICON_SEND = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m22 2-7 20-4-9-9-4 20-7z"/><path d="M22 2 11 13"/></svg>';
const ICON_CLOSE = '<svg viewBox="0 0 24 24" aria-hidden="true"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>';
const ICON_SOUND = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M11 5 6 9H2v6h4l5 4V5z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/></svg>';
const ICON_EAR = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 8.5a6.5 6.5 0 1 1 13 0c0 6-6 6-6 10a3.5 3.5 0 1 1-7 0"/><path d="M15 8.5a3 3 0 0 0-6 0c0 3 3 3 3 5"/></svg>';
const ICON_MINIMIZE = '<svg viewBox="0 0 24 24" aria-hidden="true"><line x1="5" y1="12" x2="19" y2="12"/></svg>';

function el(tag, className, text) {
  const node = document.createElement(tag);
  if (className) node.className = className;
  if (text !== undefined) node.textContent = text;
  return node;
}

function scrollLog() {
  if (logEl) logEl.scrollTop = logEl.scrollHeight;
}

// Semua teks lewat textContent: ketikan pengguna/jawaban server tidak
// bisa menyuntikkan markup.
function addMessage(who, text) {
  const row = el('div', `cindy-msg cindy-msg-${who}`);
  row.appendChild(el('span', 'cindy-msg-who', who === 'user' ? 'Anda' : 'Cindy'));
  row.appendChild(el('p', 'cindy-msg-text', text));
  logEl.appendChild(row);
  scrollLog();
  return row;
}

function stampEl(snapshotAt, { help = false } = {}) {
  // Bantuan adalah penjelasan umum, bukan data jaringan saat ini:
  // labeli begitu, jangan beri cap jam snapshot seolah angka live.
  if (help) {
    return el('small', 'cindy-snapshot-stamp',
      'Bantuan umum — bukan data jaringan saat ini, jadi tidak ada jam snapshot untuk jawaban ini.');
  }
  const stamp = el('small', 'cindy-snapshot-stamp',
    snapshotAt === null || snapshotAt === ''
      ? 'Jam data belum dikirim server untuk jawaban ini; angka di atas belum bisa dipastikan umurnya.'
      : snapshotStampText(snapshotAt));
  const ms = snapshotMsOf(snapshotAt);
  if (ms !== null) {
    // Umur berjalan tiap detik (app.js), satu jam snapshot yang
    // sama dengan badge/Dasbor/Pusat/TV.
    stamp.dataset.liveAt = String(ms);
    stamp.dataset.liveKind = 'stamp';
  }
  return stamp;
}

function reply(text, speakText, snapshotAt, opts = {}) {
  lastReply = String(text || '').slice(0, 600);
  const row = addMessage('cindy', text);
  // Jam snapshot tiap jawaban data dari server, kata/ambang sama
  // dengan Dasbor/Pusat/TV. Semua intent data berlabel jam;
  // Bantuan berlabel bantuan umum (bukan data).
  if (snapshotAt !== undefined || opts.help) {
    row.appendChild(stampEl(snapshotAt, opts));
  }
  speak(speakText || text);
}

function snapshotOf(data) {
  // Jawaban server selalu diberi cap: jam snapshot bila dikirim,
  // atau label jujur jam data belum dikirim (null). Hanya jawaban
  // lokal tanpa panggilan server yang tanpa cap.
  if (!data || typeof data !== 'object') return null;
  for (const key of ['snapshot_at', 'generated_at', 'snapshotAt', 'generatedAt', 'data_at', 'dataAt']) {
    if (key in data && data[key] !== null && data[key] !== '') return data[key];
  }
  return null;
}

// Selama menunggu server: tombol kirim/chip/mic nonaktif supaya
// klik tidak hilang diam-diam, panel berlabel sibuk untuk pembaca
// layar. Input tetap bisa diketik untuk perintah berikutnya.
function setBusyUi(on) {
  panelEl?.setAttribute('aria-busy', String(on));
  if (sendBtn) sendBtn.disabled = on;
  if (micBtn && speechRecognitionCtor()) micBtn.disabled = on;
  chipsEl?.querySelectorAll('button').forEach((b) => { b.disabled = on; });
  if (inputEl) {
    inputEl.placeholder = on ? 'Menunggu jawaban…' : 'Ketik perintah…';
  }
}

// Indikator progres jujur: label tahap + detik berjalan nyata +
// batas tunggu, bukan persen karangan. Tombol batal hanya berhenti
// menunggu di browser; untuk aksi terkonfirmasi server bisa tetap
// menjalankannya, dan itu dinyatakan apa adanya.
function showProgress(label, timeoutMs, { cancellableAction = false } = {}) {
  const row = el('div', 'cindy-msg cindy-msg-cindy cindy-progress');
  row.setAttribute('role', 'status');
  row.appendChild(el('span', 'cindy-msg-who', 'Cindy'));
  const text = el('p', 'cindy-msg-text', label);
  const bar = el('div', 'cindy-progress-bar');
  bar.setAttribute('aria-hidden', 'true');
  bar.appendChild(el('span', 'cindy-progress-fill'));
  const meta = el('p', 'cindy-progress-meta', '');
  const cancel = el('button', 'cindy-progress-cancel', 'Batalkan menunggu');
  cancel.type = 'button';
  cancel.addEventListener('click', () => {
    if (activeRequest) {
      activeRequest.reason = 'cancelled';
      activeRequest.controller.abort();
    }
  });
  row.append(text, bar, meta, cancel);
  logEl.appendChild(row);
  scrollLog();

  const startedAt = Date.now();
  const limitSecs = Math.round(timeoutMs / 1000);
  const render = () => {
    const secs = Math.floor((Date.now() - startedAt) / 1000);
    const stage = secs < 2
      ? 'Mengirim ke server…'
      : secs < 8
        ? 'Menunggu jawaban server…'
        : 'Server lebih lambat dari biasanya, masih ditunggu…';
    meta.textContent = `${stage} ${secs} detik (batas tunggu ${limitSecs} detik).`
      + (cancellableAction
        ? ' Membatalkan hanya berhenti menunggu; aksi yang sudah terkirim bisa tetap jalan di server.'
        : '');
  };
  render();
  const timer = setInterval(render, 1000);
  return {
    done() {
      clearInterval(timer);
      row.remove();
    },
  };
}

function clearPending() {
  if (pending?.cardEl) pending.cardEl.remove();
  pending = null;
}

function showConfirm(data) {
  clearPending();
  const risky = data.risk === 'berisiko';
  const card = el('div', `cindy-confirm${risky ? ' is-risky' : ''}`);
  card.appendChild(el('p', 'cindy-confirm-text',
    `${risky ? 'Aksi berisiko: ' : ''}${data.confirm_label}?`));
  if (risky) {
    card.appendChild(el('p', 'cindy-confirm-note',
      'Hanya jalan bila Anda tekan "Ya, jalankan" (atau jawab "ya") dalam 60 detik.'));
  }
  const actions = el('div', 'cindy-confirm-actions');
  const yes = el('button', 'btn btn-sm', risky ? 'Ya, jalankan' : 'Ya, lanjutkan');
  yes.type = 'button';
  const no = el('button', 'btn btn-ghost btn-sm', 'Batal');
  no.type = 'button';
  yes.addEventListener('click', () => resolvePending(true));
  no.addEventListener('click', () => resolvePending(false));
  actions.append(yes, no);
  card.appendChild(actions);
  logEl.appendChild(card);
  scrollLog();
  pending = {
    token: data.confirm_token,
    label: data.confirm_label,
    risk: data.risk,
    expiresAt: Date.now() + (Number(data.expires_in_secs) || 60) * 1000,
    cardEl: card,
  };
  yes.focus({ preventScroll: true });
}

async function runFrontendAction(action) {
  if (!action || typeof action !== 'object') return;
  // Aksi tampilan (navigasi/refresh) tidak boleh membuat Cindy
  // berstatus sibuk tanpa batas bila render halaman lambat:
  // jawaban sudah tampil, render diteruskan di latar.
  const work = runFrontendActionInner(action);
  await Promise.race([
    work,
    new Promise((resolve) => setTimeout(resolve, 15000)),
  ]);
}

async function runFrontendActionInner(action) {
  // Daftar putih kedua di frontend: payload server pun tidak bisa
  // mengarahkan ke halaman/filter di luar yang dikenal panel.
  if (action.kind === 'navigate' && PAGES.has(action.page)) {
    state.page = action.page;
    state.deviceId = null;
    await refresh({ skeleton: true });
  } else if (action.kind === 'search_devices') {
    Object.assign(state, {
      devSearch: String(action.term || '').slice(0, 80),
      devFilter: 'all', devPage: 1, page: 'devices', deviceId: null,
    });
    await refresh({ skeleton: true });
  } else if (action.kind === 'search_onu') {
    Object.assign(state, {
      oltSearch: String(action.term || '').slice(0, 80),
      oltFilterOlt: '', oltPort: '', oltStatus: '', page: 'olt', deviceId: null,
    });
    await refresh({ skeleton: true });
  } else if (action.kind === 'filter_devices' && FILTERS.has(action.filter)) {
    Object.assign(state, {
      devSearch: '', devFilter: action.filter, devPage: 1,
      page: 'devices', deviceId: null,
    });
    await refresh({ skeleton: true });
  } else if (action.kind === 'refresh_page') {
    await refresh({ skeleton: false, force: true });
  }
}

// POST ke Cindy dengan batas tunggu nyata (AbortController).
// `progressLabel` null = diam-diam (pembatalan konfirmasi lama).
// Kegagalan dibedakan: timeout / dibatalkan pengguna / jaringan,
// supaya pesan ke pengguna jujur soal apa yang terjadi.
async function postCindy(body, { timeoutMs = ANSWER_TIMEOUT_MS, progressLabel = null, cancellableAction = false } = {}) {
  const controller = new AbortController();
  const request = { controller, reason: null };
  const progress = progressLabel
    ? showProgress(progressLabel, timeoutMs, { cancellableAction })
    : null;
  if (progress) activeRequest = request;
  const startedAt = Date.now();
  // Detik nyata yang sudah ditunggu; untuk timeout tidak pernah
  // kurang dari batasnya. Akar bug audit "0 detik": api() di
  // core/api.js mengubah AbortError menjadi balasan
  // { ok:false, timeout:true, error:"...dalam 0 detik" } karena
  // pemanggil ber-signal tidak mengirim timeoutMs, dan balasan itu
  // tidak pernah masuk catch di sini. Perbaikannya di sisi Cindy:
  // kirim timeoutMs juga, dan balasan timeout/batal apa pun
  // diubah jadi error berdetik benar di bawah.
  const waitedSecs = () => Math.max(
    Math.round(timeoutMs / 1000),
    Math.round((Date.now() - startedAt) / 1000),
    1,
  );
  const wrapReason = (reason) => {
    const wrapped = new Error(reason);
    wrapped.cindyReason = reason;
    wrapped.timeoutSecs = waitedSecs();
    return wrapped;
  };
  const timer = setTimeout(() => {
    request.reason = 'timeout';
    controller.abort();
  }, timeoutMs);
  try {
    const data = await api('/api/cindy/command', {
      method: 'POST',
      body: JSON.stringify(body),
      signal: controller.signal,
      timeoutMs,
    });
    if (request.reason) throw wrapReason(request.reason);
    if (data?.ok === false && data?.timeout) throw wrapReason('timeout');
    return data;
  } catch (err) {
    if (err?.cindyReason) throw err;
    if (request.reason === 'timeout' || request.reason === 'cancelled') {
      throw wrapReason(request.reason);
    }
    throw err;
  } finally {
    clearTimeout(timer);
    progress?.done();
    if (activeRequest === request) activeRequest = null;
  }
}

async function resolvePending(confirmed) {
  if (!pending || busy) return;
  const { token, label } = pending;
  clearPending();
  busy = true;
  setBusyUi(true);
  try {
    const data = await postCindy(
      { confirm_token: token, confirmed },
      confirmed
        ? {
          timeoutMs: ACTION_TIMEOUT_MS,
          progressLabel: `Menjalankan: ${label}…`,
          cancellableAction: true,
        }
        : { progressLabel: 'Membatalkan…' },
    );
    if (data?.ok === false) {
      reply(data.error || 'Aksi gagal dijalankan.', 'Aksi gagal dijalankan.', snapshotOf(data));
      return;
    }
    reply(data.reply || 'Selesai.', data.speak, snapshotOf(data));
    if (data.action) await runFrontendAction(data.action);
  } catch (err) {
    if (err?.cindyReason === 'timeout') {
      reply(
        `Belum ada kabar dari server dalam ${err.timeoutSecs} detik, jadi saya berhenti menunggu. Aksi yang sudah terkirim bisa tetap jalan di server — periksa halaman terkait sebelum mengulang, supaya tidak dobel.`,
        'Server belum menjawab, saya berhenti menunggu.',
        null,
      );
    } else if (err?.cindyReason === 'cancelled') {
      reply(
        'Menunggu dibatalkan. Aksi yang sudah terkirim bisa tetap jalan di server — periksa halaman terkait sebelum mengulang.',
        'Menunggu dibatalkan.',
        null,
      );
    } else {
      reply('Server tidak terjangkau. Bila aksi sempat terkirim, periksa halaman terkait sebelum mengulang.', 'Server tidak terjangkau.', null);
    }
  } finally {
    busy = false;
    setBusyUi(false);
  }
}

function testVoice() {
  if (!window.speechSynthesis || typeof SpeechSynthesisUtterance === 'undefined') {
    addMessage('cindy', 'Browser ini tidak mendukung suara (TTS), jadi saya tidak bisa bicara di sini. Chat teks tetap bisa dipakai; untuk suara, coba Chrome di HP/laptop.');
    return;
  }
  let note = '';
  if (!voiceOn) {
    voiceOn = true;
    try { localStorage.setItem(VOICE_KEY, 'true'); } catch (_) {}
    updateVoiceButton();
    note = ' Suara Cindy tadi mati, sekarang saya nyalakan.';
  }
  if ((window.speechSynthesis.getVoices() || []).length && !pickIndonesianVoice()) {
    note += ' Suara bahasa Indonesia tidak ditemukan di browser ini, jadi memakai suara bawaan — pengucapannya mungkin kurang pas.';
  }
  addMessage('cindy', `Mengucapkan kalimat tes: "Halo, saya Cindy, asisten Gobes Net. Suara saya terdengar jelas?"${note}`);
  speak('Halo, saya Cindy, asisten Gobes Net. Suara saya terdengar jelas?');
}

async function handleCommand(rawText) {
  const text = String(rawText || '').trim().slice(0, 200);
  if (!text) return;
  if (busy) {
    // Jangan telan perintah diam-diam saat masih menunggu server.
    addMessage('cindy', 'Sebentar, saya masih menunggu jawaban server untuk perintah sebelumnya. Tunggu selesai (atau batalkan menunggu), lalu kirim lagi.');
    return;
  }
  addMessage('user', text);

  // Jawaban konfirmasi didahulukan.
  const normalized = text.toLowerCase().replace(/[?!.,;:]+/g, ' ').replace(/\s+/g, ' ').trim()
    .replace(/^(halo|hai|hey|hei)\s+(cindy|cindi|jarvis)\s+/, '');
  if (pending && Date.now() > pending.expiresAt) {
    clearPending();
    addMessage('cindy', 'Konfirmasi sebelumnya kedaluwarsa, jadi tidak dijalankan.');
  } else if (pending && /^(ya|iya|oke|ok|lanjut|lanjutkan|setuju|boleh|gas|jalankan)$/.test(normalized)) {
    await resolvePending(true);
    return;
  } else if (pending && /^(tidak|batal|batalkan|jangan|nggak|enggak|no)$/.test(normalized)) {
    await resolvePending(false);
    return;
  } else if (pending) {
    // Perintah baru: konfirmasi lama dibatalkan di server juga.
    const { token } = pending;
    clearPending();
    postCindy({ confirm_token: token, confirmed: false }).catch(() => {});
  }

  if (/^(berhenti bicara|stop bicara|diam|berhenti|stop)$/.test(normalized)) {
    const wasSpeaking = speaking;
    stopSpeaking();
    addMessage('cindy', wasSpeaking ? 'Baik, saya berhenti bicara.' : 'Saya sedang tidak bicara.');
    return;
  }
  if (/^(tes|uji|cek) suara( cindy)?$/.test(normalized)) { testVoice(); return; }
  if (/^(ulangi|ulang|apa tadi|tadi apa|katakan lagi)$/.test(normalized)) {
    if (lastCommand) { await handleCommand(lastCommand); return; }
    reply(lastReply || 'Belum ada yang bisa diulangi di sesi ini. Contoh: "ringkasan jaringan" dulu, lalu "ulangi".');
    return;
  }
  const only = normalized.match(/^(?:yang|tampilkan yang|lihat yang|saring yang)?\s*(offline|online|kritis|sinyal lemah|belum lengkap)\s*(saja|aja|dong)?$/);
  if (only && lastCommand) { await handleCommand(`tampilkan modem ${only[1]}`); return; }
  if (/^(buka itu|bukakan itu|ke sana|bukakan)$/.test(normalized) && lastSuggestedPage) {
    await handleCommand(`buka ${lastSuggestedPage}`);
    return;
  }

  lastCommand = text;
  const topicPage = /mikrotik|trafik|pppoe|voucher|isolir/.test(normalized) ? 'MikroTik'
    : /\bolt\b|\bonu\b/.test(normalized) ? 'SmartOLT'
    : /sinyal|modem|offline|online/.test(normalized) ? 'Perangkat'
    : /prioritas|odp|firmware|antrean/.test(normalized) ? 'Pusat Kendali' : '';
  if (topicPage) lastSuggestedPage = topicPage;

  busy = true;
  setBusyUi(true);
  const progressLabel = /trafik|traffic|bandwidth/.test(normalized)
    ? 'Mengecek trafik dari snapshot panel terakhir…'
    : /sinyal|rx|lemah|kritis|spam|notifikasi|alarm|laporan|briefing/.test(normalized)
      ? 'Mengecek snapshot panel terakhir…'
      : 'Mengecek data panel…';
  try {
    const data = await postCindy({ text }, { progressLabel });
    if (!data || data.ok === false) {
      reply(data?.error || 'Perintah gagal diproses server.', 'Perintah gagal diproses.', snapshotOf(data));
      return;
    }
    if (data.kind === 'confirm' && data.confirm_token) {
      const row = addMessage('cindy', data.reply);
      row.appendChild(stampEl(snapshotOf(data)));
      speak(data.speak || data.reply);
      showConfirm(data);
      return;
    }
    const isHelp = /^(help|bantuan)$/i.test(String(data.kind || ''))
      || /^(bantuan|help|tolong)$/.test(normalized);
    reply(data.reply || 'Baik.', data.speak, snapshotOf(data), { help: isHelp });
    if (data.action) await runFrontendAction(data.action);
  } catch (err) {
    if (err?.cindyReason === 'timeout') {
      reply(
        `Server belum menjawab dalam ${err.timeoutSecs} detik, jadi saya berhenti menunggu dan tidak mengarang angka. Server mungkin sedang sibuk — coba lagi sebentar lagi.`,
        'Server belum menjawab, saya berhenti menunggu.',
        null,
      );
    } else if (err?.cindyReason === 'cancelled') {
      reply('Menunggu dibatalkan. Silakan kirim perintah lain bila perlu.', 'Menunggu dibatalkan.', null);
    } else {
      reply('Server tidak terjangkau. Periksa koneksi panel, lalu coba lagi.', 'Server tidak terjangkau.', null);
    }
  } finally {
    busy = false;
    setBusyUi(false);
  }
}

// ---------- Mic: tekan-untuk-bicara + wake "Halo Cindy" ----------

function speechRecognitionCtor() {
  return window.SpeechRecognition || window.webkitSpeechRecognition || null;
}

let recognition = null;
let recMode = null; // 'command' | 'wake'
let wakeRestartTimer = null;
let wakePausedForSpeech = false;
let commandListening = false;

function setMicUi() {
  micBtn?.classList.toggle('is-listening', commandListening);
  micBtn?.setAttribute('aria-pressed', String(commandListening));
  if (micBtn && !micBtn.disabled) {
    micBtn.title = commandListening
      ? 'Berhenti mendengarkan'
      : 'Tekan lalu bicara (bahasa Indonesia)';
  }
}

function updateWakeUi() {
  const supported = Boolean(speechRecognitionCtor());
  if (wakeBtn) {
    wakeBtn.disabled = !supported;
    wakeBtn.setAttribute('aria-pressed', String(wakeOn && supported));
    wakeBtn.classList.toggle('is-off', !(wakeOn && supported));
    wakeBtn.title = !supported
      ? 'Browser ini tidak mendukung wake word — pakai tombol mic/ketik'
      : wakeOn
        ? 'Wake "Halo Cindy" aktif — tekan untuk mematikan'
        : 'Aktifkan wake "Halo Cindy" (mic mendengarkan terus, butuh izin)';
  }
  fabBtn?.classList.toggle('is-wake', wakeOn && supported);
  if (fabBtn) {
    fabBtn.title = wakeOn && supported
      ? 'Cindy — wake "Halo Cindy" aktif'
      : 'Tanya Cindy (status, navigasi, refresh — aksi berisiko wajib konfirmasi)';
  }
}

function stopRecognition() {
  clearTimeout(wakeRestartTimer);
  wakeRestartTimer = null;
  const rec = recognition;
  recognition = null;
  recMode = null;
  commandListening = false;
  setMicUi();
  try { rec?.stop(); } catch (_) {}
}

function scheduleWakeRestart(delay = 600) {
  clearTimeout(wakeRestartTimer);
  if (!wakeOn || wakePausedForSpeech || commandListening) return;
  if (document.body.classList.contains('auth-locked') || document.body.classList.contains('auth-pending') || document.body.classList.contains('tv-mode')) return;
  wakeRestartTimer = setTimeout(() => startWake(), delay);
}

function pauseWakeForSpeech() {
  if (recMode === 'wake') {
    wakePausedForSpeech = true;
    stopRecognition();
  }
}

function resumeWakeAfterSpeech() {
  if (!wakePausedForSpeech) return;
  wakePausedForSpeech = false;
  scheduleWakeRestart(400);
}

const WAKE_RE = /\b(halo|hai|hey|hei)\s+(cindy|cindi|jarvis)\b[,.!]?\s*(.*)$/i;

function startWake() {
  const Ctor = speechRecognitionCtor();
  if (!Ctor || !wakeOn || recognition || commandListening || wakePausedForSpeech) return;
  if (document.body.classList.contains('auth-locked') || document.body.classList.contains('auth-pending') || document.body.classList.contains('tv-mode')) return;
  const rec = new Ctor();
  recognition = rec;
  recMode = 'wake';
  rec.lang = 'id-ID';
  rec.interimResults = false;
  rec.continuous = true;
  rec.maxAlternatives = 1;
  let heardWake = false;
  rec.onresult = (event) => {
    for (let i = event.resultIndex; i < event.results.length; i += 1) {
      if (!event.results[i].isFinal) continue;
      const transcript = event.results[i][0].transcript.trim();
      const match = transcript.match(WAKE_RE);
      if (!match) continue;
      heardWake = true;
      const rest = (match[3] || '').trim();
      stopRecognition();
      setOpen(true);
      if (rest) {
        handleCommand(rest);
      } else {
        reply('Ya, saya Cindy. Silakan perintahnya — misalnya "ringkasan jaringan".',
          'Ya, saya Cindy. Silakan perintahnya.');
        // Lanjut dengarkan satu perintah tanpa tekan mic.
        setTimeout(() => startCommandListening({ fromWake: true }), 350);
      }
      return;
    }
  };
  rec.onerror = (event) => {
    if (recognition === rec) { recognition = null; recMode = null; }
    if (event.error === 'not-allowed' || event.error === 'service-not-allowed') {
      wakeOn = false;
      try { localStorage.setItem(WAKE_KEY, 'false'); } catch (_) {}
      updateWakeUi();
      setOpen(true);
      reply('Izin mic ditolak browser, jadi wake "Halo Cindy" dimatikan. Izinkan mic untuk panel ini bila mau mengaktifkannya, atau pakai ketik/tombol mic.',
        'Izin mic ditolak, wake Cindy dimatikan.');
      return;
    }
    if (!heardWake) scheduleWakeRestart(event.error === 'network' ? 5000 : 1200);
  };
  rec.onend = () => {
    if (recognition === rec) { recognition = null; recMode = null; }
    if (!heardWake) scheduleWakeRestart();
  };
  try {
    rec.start();
  } catch (_) {
    recognition = null;
    recMode = null;
    scheduleWakeRestart(3000);
  }
}

function startCommandListening({ fromWake = false } = {}) {
  const Ctor = speechRecognitionCtor();
  if (!Ctor) {
    reply('Browser ini tidak mendukung perintah suara (Web Speech). Silakan ketik perintahnya, atau pakai Chrome di HP/laptop.',
      'Browser ini tidak mendukung perintah suara.');
    return;
  }
  if (commandListening) {
    stopRecognition();
    scheduleWakeRestart();
    return;
  }
  stopRecognition(); // hentikan wake dulu, satu mic satu pendengar
  stopSpeaking(); // suara Cindy sendiri jangan tertangkap mic
  const rec = new Ctor();
  recognition = rec;
  recMode = 'command';
  commandListening = true;
  setMicUi();
  rec.lang = 'id-ID';
  rec.interimResults = true;
  rec.continuous = false;
  rec.maxAlternatives = 1;
  let finalText = '';
  rec.onresult = (event) => {
    let interim = '';
    for (const result of event.results) {
      if (result.isFinal) finalText += result[0].transcript;
      else interim += result[0].transcript;
    }
    inputEl.value = (finalText || interim).trim();
  };
  rec.onerror = (event) => {
    const messages = {
      'not-allowed': 'Izin mic ditolak browser. Izinkan mic untuk panel ini, atau ketik perintahnya.',
      'service-not-allowed': 'Layanan suara browser tidak diizinkan di halaman ini (butuh HTTPS/localhost). Silakan ketik perintahnya.',
      'no-speech': fromWake
        ? 'Perintah tidak terdengar. Tekan mic atau ucapkan "Halo Cindy" lagi.'
        : 'Suara tidak terdengar. Tekan mic lagi lalu bicara lebih dekat.',
      'audio-capture': 'Mic tidak ditemukan di perangkat ini. Silakan ketik perintahnya.',
      network: 'Layanan suara browser butuh internet dan sedang gagal. Silakan ketik perintahnya.',
    };
    if (event.error !== 'aborted') reply(messages[event.error] || 'Perintah suara gagal. Silakan ketik perintahnya.');
  };
  rec.onend = () => {
    if (recognition === rec) { recognition = null; recMode = null; }
    commandListening = false;
    setMicUi();
    const spoken = inputEl.value.trim();
    if (spoken) {
      inputEl.value = '';
      handleCommand(spoken).finally(() => scheduleWakeRestart());
    } else {
      scheduleWakeRestart();
    }
  };
  try {
    rec.start();
  } catch (_) {
    recognition = null;
    recMode = null;
    commandListening = false;
    setMicUi();
    reply('Mic gagal dimulai. Silakan ketik perintahnya.');
    scheduleWakeRestart();
  }
}

function setWake(on, { announce = true } = {}) {
  const supported = Boolean(speechRecognitionCtor());
  if (on && !supported) {
    reply('Browser ini tidak mendukung wake word "Halo Cindy" (Web Speech tidak tersedia). Pakai tombol mic atau ketik; Chrome di HP/laptop biasanya mendukung.',
      'Wake word tidak didukung browser ini.');
    return;
  }
  wakeOn = on;
  try { localStorage.setItem(WAKE_KEY, String(on)); } catch (_) {}
  updateWakeUi();
  if (on) {
    if (announce) {
      reply('Wake "Halo Cindy" aktif. Browser mungkin meminta izin mic. Ucapkan "Halo Cindy" lalu perintahnya; matikan kapan saja dari tombol telinga ini.',
        'Wake Halo Cindy aktif.');
    }
    // Mulai sesudah ucapan pengumuman selesai agar tidak memicu diri.
    setTimeout(() => scheduleWakeRestart(200), announce ? 1200 : 0);
  } else {
    if (recMode === 'wake') stopRecognition();
    clearTimeout(wakeRestartTimer);
    if (announce) reply('Wake "Halo Cindy" mati. Mic hanya mendengar saat tombol mic ditekan.', 'Wake Cindy mati.');
  }
}

// ---------- Bangun UI ----------

function updateVoiceButton() {
  if (!voiceBtn) return;
  voiceBtn.setAttribute('aria-pressed', String(voiceOn));
  voiceBtn.title = voiceOn
    ? 'Suara Cindy aktif — tekan untuk mematikan'
    : 'Suara Cindy mati — tekan untuk mengaktifkan';
  voiceBtn.classList.toggle('is-off', !voiceOn);
}

function setOpen(open) {
  if (!panelEl) return;
  panelEl.hidden = !open;
  fabBtn.setAttribute('aria-expanded', String(open));
  root.classList.toggle('is-open', open);
  if (open) {
    panelEl.classList.remove('is-minimized');
    root.classList.remove('is-minimized');
    minimizeBtn?.setAttribute('aria-expanded', 'true');
    inputEl.focus({ preventScroll: true });
    scrollLog();
  } else {
    if (commandListening) stopRecognition();
    stopSpeaking();
    scheduleWakeRestart();
    fabBtn.focus({ preventScroll: true });
  }
}

export function initCindy() {
  if (root) {
    // Login ulang sesudah logout: tampilkan lagi + wake sesuai setelan.
    root.hidden = false;
    updateWakeUi();
    scheduleWakeRestart();
    return;
  }

  root = el('div', 'cindy-root');

  fabBtn = el('button', 'cindy-fab');
  fabBtn.type = 'button';
  fabBtn.setAttribute('aria-expanded', 'false');
  fabBtn.setAttribute('aria-controls', 'cindyPanel');
  fabBtn.innerHTML = `${ICON_CHAT}<span>Cindy</span><span class="cindy-wake-dot" aria-hidden="true"></span>`;

  panelEl = el('section', 'cindy-panel');
  panelEl.id = 'cindyPanel';
  panelEl.hidden = true;
  panelEl.setAttribute('role', 'dialog');
  panelEl.setAttribute('aria-label', 'Asisten Cindy');

  const head = el('div', 'cindy-head');
  const headText = el('div', 'cindy-head-text');
  headText.append(
    el('strong', '', 'Cindy'),
    el('small', '', 'Status nyata · aksi berisiko wajib konfirmasi'),
  );
  wakeBtn = el('button', 'cindy-icon-btn');
  wakeBtn.type = 'button';
  wakeBtn.innerHTML = ICON_EAR;
  wakeBtn.setAttribute('aria-label', 'Wake word Halo Cindy');
  wakeBtn.addEventListener('click', () => setWake(!wakeOn));

  voiceBtn = el('button', 'cindy-icon-btn');
  voiceBtn.type = 'button';
  voiceBtn.innerHTML = ICON_SOUND;
  voiceBtn.setAttribute('aria-label', 'Suara Cindy');
  voiceBtn.addEventListener('click', () => {
    voiceOn = !voiceOn;
    try { localStorage.setItem(VOICE_KEY, String(voiceOn)); } catch (_) {}
    updateVoiceButton();
    if (voiceOn) speak('Suara Cindy aktif.');
    else stopSpeaking();
  });

  // Kecilkan: panel menyusut jadi bilah judul saja supaya kartu/
  // footer di belakangnya terlihat lagi tanpa menutup percakapan.
  minimizeBtn = el('button', 'cindy-icon-btn');
  minimizeBtn.type = 'button';
  minimizeBtn.title = 'Kecilkan panel Cindy';
  minimizeBtn.setAttribute('aria-label', 'Kecilkan panel Cindy');
  minimizeBtn.setAttribute('aria-expanded', 'true');
  minimizeBtn.innerHTML = ICON_MINIMIZE;
  minimizeBtn.addEventListener('click', () => {
    const minimized = panelEl.classList.toggle('is-minimized');
    // Root ikut berlabel supaya CSS ruang isi tahu panel menyusut
    // (sebelumnya selector CSS mencari is-minimized di root yang
    // tidak pernah ada, jadi ruang kanan tidak pernah dilepas).
    root.classList.toggle('is-minimized', minimized);
    minimizeBtn.setAttribute('aria-expanded', String(!minimized));
    minimizeBtn.title = minimized ? 'Besarkan panel Cindy' : 'Kecilkan panel Cindy';
    minimizeBtn.setAttribute('aria-label', minimizeBtn.title);
    if (!minimized) scrollLog();
  });

  const closeBtn = el('button', 'cindy-icon-btn');
  closeBtn.type = 'button';
  closeBtn.title = 'Tutup Cindy';
  closeBtn.setAttribute('aria-label', 'Tutup Cindy');
  closeBtn.innerHTML = ICON_CLOSE;
  closeBtn.addEventListener('click', () => setOpen(false));
  head.append(headText, wakeBtn, voiceBtn, minimizeBtn, closeBtn);

  logEl = el('div', 'cindy-log');
  logEl.setAttribute('role', 'log');
  logEl.setAttribute('aria-live', 'polite');
  logEl.setAttribute('aria-label', 'Percakapan dengan Cindy');

  chipsEl = el('div', 'cindy-chips');
  const testBtn = el('button', 'cindy-chip cindy-chip-test');
  testBtn.type = 'button';
  testBtn.innerHTML = `${ICON_SOUND}<span>Tes Suara Cindy</span>`;
  testBtn.title = 'Ucapkan kalimat tes bahasa Indonesia';
  testBtn.addEventListener('click', testVoice);
  chipsEl.appendChild(testBtn);
  ['Ringkasan jaringan', 'Sinyal lemah siapa saja?', 'Trafik MikroTik', 'Berapa yang terisolir?', 'Status OLT', 'Refresh halaman', 'Bantuan']
    .forEach((label) => {
      const chip = el('button', 'cindy-chip', label);
      chip.type = 'button';
      chip.addEventListener('click', () => handleCommand(label));
      chipsEl.appendChild(chip);
    });

  speakingBar = el('div', 'cindy-speaking');
  speakingBar.hidden = true;
  speakingBar.setAttribute('role', 'status');
  const speakingText = el('span', 'cindy-speaking-text', 'Cindy sedang bicara…');
  const stopSpeakBtn = el('button', 'cindy-stop-speak', 'Berhenti bicara');
  stopSpeakBtn.type = 'button';
  stopSpeakBtn.title = 'Potong suara Cindy sekarang (suara tetap aktif untuk balasan berikutnya)';
  stopSpeakBtn.setAttribute('aria-label', 'Berhenti bicara');
  stopSpeakBtn.addEventListener('click', () => stopSpeaking());
  speakingBar.append(speakingText, stopSpeakBtn);

  const form = el('form', 'cindy-form');
  inputEl = el('input', 'cindy-input');
  inputEl.type = 'text';
  inputEl.placeholder = 'Ketik perintah…';
  inputEl.title = 'Ketik atau ucapkan perintah, mis. trafik MikroTik';
  inputEl.setAttribute('aria-label', 'Perintah untuk Cindy');
  inputEl.autocomplete = 'off';
  inputEl.maxLength = 200;

  micBtn = el('button', 'cindy-icon-btn cindy-mic');
  micBtn.type = 'button';
  micBtn.innerHTML = ICON_MIC;
  micBtn.setAttribute('aria-label', 'Perintah suara');
  micBtn.setAttribute('aria-pressed', 'false');
  if (!speechRecognitionCtor()) {
    micBtn.disabled = true;
    micBtn.title = 'Browser ini tidak mendukung perintah suara — silakan ketik';
  }
  micBtn.addEventListener('click', () => startCommandListening());

  sendBtn = el('button', 'cindy-icon-btn cindy-send');
  sendBtn.type = 'submit';
  sendBtn.title = 'Kirim';
  sendBtn.setAttribute('aria-label', 'Kirim perintah');
  sendBtn.innerHTML = ICON_SEND;

  form.append(inputEl, micBtn, sendBtn);
  form.addEventListener('submit', (event) => {
    event.preventDefault();
    const value = inputEl.value.trim();
    if (!value) return;
    inputEl.value = '';
    handleCommand(value);
  });

  panelEl.append(head, logEl, chipsEl, speakingBar, form);
  root.append(fabBtn, panelEl);
  document.body.appendChild(root);
  updateVoiceButton();
  updateWakeUi();
  setMicUi();

  if (!disclaimerShown) {
    markDisclaimerShown();
    const note = addMessage('cindy', 'Halo, saya Cindy. Jawaban dari data panel nyata; aksi berisiko wajib konfirmasi Anda dulu.');
    note.classList.add('cindy-disclaimer');
  } else {
    addMessage('cindy', 'Halo, saya Cindy. Tanya status atau beri perintah, mis. "ringkasan jaringan".');
  }
  if (!speechRecognitionCtor()) {
    addMessage('cindy', 'Browser ini tidak mendukung perintah suara/wake "Halo Cindy" — chat ketik tetap bisa. Chrome di HP/laptop biasanya mendukung suara.');
  } else if (wakeOn) {
    addMessage('cindy', 'Wake "Halo Cindy" aktif (titik di tombol Cindy). Matikan dari tombol telinga di atas bila tidak perlu.');
  }

  fabBtn.addEventListener('click', () => setOpen(panelEl.hidden));
  document.addEventListener('keydown', (event) => {
    if (event.key === 'Escape' && panelEl && !panelEl.hidden) setOpen(false);
  });
  // Logout/layar login: mic wake wajib berhenti, panel disembunyikan
  // CSS (body.auth-locked) dan pendengar dimatikan di sini.
  new MutationObserver(() => {
    if (document.body.classList.contains('auth-locked') || document.body.classList.contains('tv-mode')) {
      stopRecognition();
      stopSpeaking();
      clearPending();
      if (panelEl) panelEl.hidden = true;
      root.classList.remove('is-open', 'is-minimized');
    } else {
      scheduleWakeRestart();
    }
  }).observe(document.body, { attributes: true, attributeFilter: ['class'] });

  try {
    window.speechSynthesis?.getVoices();
    window.speechSynthesis?.addEventListener?.('voiceschanged', pickIndonesianVoice);
  } catch (_) {}

  // Wake yang pernah diaktifkan pengguna: mulai lagi (browser tetap
  // menegakkan izin mic; tanpa izin wake mati sendiri + diberitahu).
  if (wakeOn) scheduleWakeRestart(800);
}
