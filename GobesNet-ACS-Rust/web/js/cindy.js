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

import { api } from './core/api.js?v=0.3.15';
import { refresh } from './core/actions.js?v=0.3.15';
import { state } from './core/state.js?v=0.3.15';

const VOICE_KEY = 'rust_acs_cindy_voice';
const WAKE_KEY = 'rust_acs_cindy_wake';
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
let pending = null; // { token, label, risk, expiresAt, cardEl }
let busy = false;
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

function speak(text) {
  if (!voiceOn || !window.speechSynthesis || !text) return;
  const clean = String(text).replace(/\s+/g, ' ').trim().slice(0, 240);
  if (!clean) return;
  try {
    window.speechSynthesis.cancel(); // tidak antre/menumpuk
    const utter = new SpeechSynthesisUtterance(clean);
    utter.lang = 'id-ID';
    const voice = pickIndonesianVoice();
    if (voice) utter.voice = voice;
    utter.rate = 1;
    utter.pitch = 1.05;
    // Jangan sampai suara Cindy sendiri memicu wake word.
    utter.onstart = () => pauseWakeForSpeech();
    utter.onend = () => resumeWakeAfterSpeech();
    utter.onerror = () => resumeWakeAfterSpeech();
    window.speechSynthesis.speak(utter);
  } catch (_) { /* tanpa TTS: teks tetap jalan */ }
}

function stopSpeaking() {
  try { window.speechSynthesis?.cancel(); } catch (_) {}
  resumeWakeAfterSpeech();
}

// ---------- Panel chat ----------

const ICON_CHAT = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M21 11.5a8.38 8.38 0 0 1-.9 3.8 8.5 8.5 0 0 1-7.6 4.7 8.38 8.38 0 0 1-3.8-.9L3 21l1.9-5.7a8.38 8.38 0 0 1-.9-3.8 8.5 8.5 0 0 1 4.7-7.6 8.38 8.38 0 0 1 3.8-.9h.5a8.48 8.48 0 0 1 8 8v.5z"/></svg>';
const ICON_MIC = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M12 2a3 3 0 0 0-3 3v7a3 3 0 0 0 6 0V5a3 3 0 0 0-3-3z"/><path d="M19 10v2a7 7 0 0 1-14 0v-2M12 19v3"/></svg>';
const ICON_SEND = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="m22 2-7 20-4-9-9-4 20-7z"/><path d="M22 2 11 13"/></svg>';
const ICON_CLOSE = '<svg viewBox="0 0 24 24" aria-hidden="true"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>';
const ICON_SOUND = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M11 5 6 9H2v6h4l5 4V5z"/><path d="M15.5 8.5a5 5 0 0 1 0 7M18.5 5.5a9 9 0 0 1 0 13"/></svg>';
const ICON_EAR = '<svg viewBox="0 0 24 24" aria-hidden="true"><path d="M6 8.5a6.5 6.5 0 1 1 13 0c0 6-6 6-6 10a3.5 3.5 0 1 1-7 0"/><path d="M15 8.5a3 3 0 0 0-6 0c0 3 3 3 3 5"/></svg>';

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

function reply(text, speakText) {
  lastReply = String(text || '').slice(0, 600);
  addMessage('cindy', text);
  speak(speakText || text);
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
    await refresh({ skeleton: false });
  }
}

async function postCindy(body) {
  return api('/api/cindy/command', { method: 'POST', body: JSON.stringify(body) });
}

async function resolvePending(confirmed) {
  if (!pending || busy) return;
  const { token } = pending;
  clearPending();
  busy = true;
  try {
    const data = await postCindy({ confirm_token: token, confirmed });
    if (data?.ok === false) {
      reply(data.error || 'Aksi gagal dijalankan.', 'Aksi gagal dijalankan.');
      return;
    }
    if (data.action) await runFrontendAction(data.action);
    reply(data.reply || 'Selesai.', data.speak);
  } catch (_) {
    reply('Server tidak terjangkau, jadi aksi tidak dijalankan.', 'Server tidak terjangkau.');
  } finally {
    busy = false;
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
  if (!text || busy) return;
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
  const waiting = addMessage('cindy', 'Sebentar, saya cek…');
  try {
    const data = await postCindy({ text });
    waiting.remove();
    if (!data || data.ok === false) {
      reply(data?.error || 'Perintah gagal diproses server.', 'Perintah gagal diproses.');
      return;
    }
    if (data.kind === 'confirm' && data.confirm_token) {
      addMessage('cindy', data.reply);
      speak(data.speak || data.reply);
      showConfirm(data);
      return;
    }
    reply(data.reply || 'Baik.', data.speak);
  } catch (_) {
    waiting.remove();
    reply('Server tidak terjangkau. Periksa koneksi panel, lalu coba lagi.', 'Server tidak terjangkau.');
  } finally {
    busy = false;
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
    el('small', '', 'Status nyata · navigasi · refresh — aksi berisiko wajib konfirmasi'),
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

  const closeBtn = el('button', 'cindy-icon-btn');
  closeBtn.type = 'button';
  closeBtn.title = 'Tutup Cindy';
  closeBtn.setAttribute('aria-label', 'Tutup Cindy');
  closeBtn.innerHTML = ICON_CLOSE;
  closeBtn.addEventListener('click', () => setOpen(false));
  head.append(headText, wakeBtn, voiceBtn, closeBtn);

  logEl = el('div', 'cindy-log');
  logEl.setAttribute('role', 'log');
  logEl.setAttribute('aria-live', 'polite');
  logEl.setAttribute('aria-label', 'Percakapan dengan Cindy');

  const chips = el('div', 'cindy-chips');
  const testBtn = el('button', 'cindy-chip cindy-chip-test');
  testBtn.type = 'button';
  testBtn.innerHTML = `${ICON_SOUND}<span>Tes Suara Cindy</span>`;
  testBtn.title = 'Ucapkan kalimat tes bahasa Indonesia';
  testBtn.addEventListener('click', testVoice);
  chips.appendChild(testBtn);
  ['Ringkasan jaringan', 'Trafik MikroTik', 'Berapa yang terisolir?', 'Status OLT', 'Refresh halaman', 'Bantuan']
    .forEach((label) => {
      const chip = el('button', 'cindy-chip', label);
      chip.type = 'button';
      chip.addEventListener('click', () => handleCommand(label));
      chips.appendChild(chip);
    });

  const form = el('form', 'cindy-form');
  inputEl = el('input', 'cindy-input');
  inputEl.type = 'text';
  inputEl.placeholder = 'Ketik/ucapkan… mis. trafik MikroTik';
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

  const sendBtn = el('button', 'cindy-icon-btn cindy-send');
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

  panelEl.append(head, logEl, chips, form);
  root.append(fabBtn, panelEl);
  document.body.appendChild(root);
  updateVoiceButton();
  updateWakeUi();
  setMicUi();

  addMessage('cindy', 'Halo, saya Cindy. Tanya status modem/OLT/MikroTik/trafik/isolir dari data nyata, atau perintah aman seperti "buka MikroTik" dan "refresh halaman". Aksi berisiko (refresh/reboot modem, poll OLT/MikroTik) hanya jalan sesudah konfirmasi eksplisit Anda.');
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
