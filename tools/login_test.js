#!/usr/bin/env node
// Uji logika layar login panel dengan stub DOM sederhana (tanpa peramban).
// Membuktikan: belum login -> layar login username+password tampil
// sekali untuk permintaan paralel; password salah -> pesan di form,
// tidak loop; login benar -> panel tampil, antrean jalan; sesi
// berakhir (401) -> kembali ke layar login; Keluar -> sesi dihapus
// dan layar login tampil lagi; wajib ganti password -> layar ganti.
'use strict';
const fs = require('fs');
const path = require('path');
const vm = require('vm');

const panelRs = fs.readFileSync(path.join(__dirname, '..', 'src', 'panel.rs'), 'utf8');
const script = panelRs.split('<script>')[1].split('</script>')[0];
if (script.includes('acs_token') || script.includes("prompt('Masukkan token")) {
  console.error('GAGAL: login token lama masih ada di panel');
  process.exit(1);
}

let failures = 0;
if (!script.includes("e.key==='Escape'") || !script.includes('MutationObserver')) {
  console.error('GAGAL: overlay sheet tanpa Escape/tombol Tutup otomatis'); process.exit(1);
}
function check(name, ok, extra) {
  console.log(`  [${ok ? 'LULUS' : 'GAGAL'}] ${name}${extra ? ' ' + extra : ''}`);
  if (!ok) failures++;
}
const tick = () => new Promise(r => setTimeout(r, 10));

function makeWorld(storedToken) {
  const elements = {};
  function el(id) {
    if (!elements[id]) {
      const classes = new Set();
      elements[id] = {
        id, value: '', textContent: '', innerHTML: '', type: id === 'loginToken' ? 'password' : '',
        disabled: false, dataset: {}, style: {}, listeners: {},
        classList: {
          add: c => classes.add(c), remove: c => classes.delete(c),
          contains: c => classes.has(c), toggle: (c, on) => on ? classes.add(c) : classes.delete(c),
        },
        addEventListener(ev, fn) { this.listeners[ev] = fn; },
        focus() {}, select() {}, scrollIntoView() {}, click() {},
      };
    }
    return elements[id];
  }
  const store = { session: storedToken || null, mustChange: false };
  const storage = {
    getItem: () => null, setItem: () => {}, removeItem: () => {},
  };
  const fetchLog = [];
  const sandbox = {
    console, setTimeout, clearTimeout, Promise, Date, Math, JSON, Object, String, Number, Array,
    localStorage: storage, sessionStorage: { getItem: () => null, removeItem: () => {} },
    document: {
      getElementById: el,
      querySelectorAll: () => [],
      createElement: () => el('__created' + Math.random()),
      documentElement: { dataset: {} }, body: {},
      addEventListener(ev, fn) { (this._l = this._l || {})[ev] = fn; },
    },
    fetch: async (url, opts) => {
      opts = opts || {};
      fetchLog.push(url);
      const reply = (status, body) => ({
        status, ok: status < 300, json: async () => body,
        clone() { return this; },
      });
      if (url === '/api/login') {
        const body = JSON.parse(opts.body);
        if (body.username === 'admin' && body.password === 'password-benar') {
          store.session = 'admin';
          return reply(200, { ok: true, username: 'admin', role: 'admin',
                              must_change: store.mustChange, areas: '' });
        }
        return reply(401, { error: 'Username atau password salah' });
      }
      if (url === '/api/logout') { store.session = null; return reply(200, { ok: true }); }
      if (url === '/api/change-password') {
        const body = JSON.parse(opts.body);
        if (body.current !== 'password-benar') return reply(401, { error: 'password sekarang salah' });
        store.mustChange = false;
        return reply(200, { ok: true });
      }
      if (!store.session) return reply(401, { error: 'belum login' });
      if (url === '/api/me') return reply(200, { username: store.session, role: 'admin',
                                                 must_change: store.mustChange, areas: '' });
      if (store.mustChange) return reply(403, { error: 'wajib ganti password dulu', must_change: true });
      const stats = { total: 1, online: 1, offline: 0, rx_critical: 0,
                      rx_attention: 0, offline_cluster: 0, seen_24h: 1 };
      const body = url.startsWith('/api/dashboard')
        ? { stats, devices: [] }
        : url.startsWith('/api/stats') ? stats : [];
      return reply(200, body);
    },
    setInterval: () => 0, MutationObserver: class { observe() {} },
    addEventListener: () => {}, location: { hash: '#/monitoring' },
    history: { replaceState: (a,b,url) => { sandbox.location.hash = url; } },
    alert: () => {}, confirm: () => true, prompt: () => { throw new Error('prompt tidak boleh dipakai untuk token'); },
    URL: { createObjectURL: () => '', revokeObjectURL: () => {} },
  };
  sandbox.window = sandbox;
  vm.createContext(sandbox);
  vm.runInContext(script, sandbox);
  return { elements, el, store, fetchLog, sandbox };
}

async function submit(world, username, password) {
  world.el('loginUser').value = username;
  world.el('loginToken').value = password;
  await world.el('loginForm').listeners.submit({ preventDefault() {} });
  await tick();
}

(async () => {
  // Skenario 1: belum login.
  let w = makeWorld(null);
  await tick(); await tick();
  check('belum login: layar login username+password tampil', w.el('loginScreen').classList.contains('show'));
  check('belum login: kerangka panel tersembunyi total (tanpa kedip)', w.el('app').style.display === 'none');
  check('belum login: API antre, tidak spam fetch data',
    !w.fetchLog.some(x => x.startsWith('/api/dashboard')), JSON.stringify(w.fetchLog));
  await submit(w, 'admin', 'password-salah');
  check('password salah: pesan di form, tidak loop',
    /Username atau password salah/.test(w.el('loginError').textContent)
    && w.el('loginScreen').classList.contains('show'));
  check('password salah: belum ada sesi', !w.store.session);
  await submit(w, 'admin', 'password-benar');
  check('login benar: sesi terbentuk', w.store.session === 'admin');
  check('login benar: layar login tertutup', !w.el('loginScreen').classList.contains('show'));
  check('login benar: panel baru tampil sesudah sesi terbukti', w.el('app').style.display === 'block');
  check('login benar: antrean paralel jalan (devices dimuat)',
    w.fetchLog.some(x => x.startsWith('/api/dashboard')), JSON.stringify(w.fetchLog));
  check('panel terisi + chip pengguna tampil',
    /Total/.test(w.el('stats').innerHTML) && /admin/.test(w.el('meChip').textContent));
  check('admin: tombol Pengguna tampil', w.el('usersBtn').style.display !== 'none');
  w.el('toggleToken').listeners.click();
  check('tombol Lihat: password tampil', w.el('loginToken').type === 'text');
  w.el('toggleToken').listeners.click();
  check('tombol Sembunyi: password tersembunyi', w.el('loginToken').type === 'password');
  await w.el('logout').listeners.click();
  await tick();
  check('Keluar: sesi dihapus', !w.store.session);
  check('Keluar: kembali ke layar login', w.el('loginScreen').classList.contains('show'));
  check('Keluar: panel disembunyikan lagi', w.el('app').style.display === 'none');

  // Skenario 2: sesi lama masih valid -> langsung panel, tanpa login.
  w = makeWorld('admin');
  await tick(); await tick();
  check('routing hash monitoring dipertahankan', w.sandbox.location.hash === '#/monitoring');
  check('sesi valid: panel langsung tampil', !w.el('loginScreen').classList.contains('show')
    && w.el('app').style.display === 'block'
    && /Total/.test(w.el('stats').innerHTML));

  // Skenario 3: wajib ganti password awal.
  w = makeWorld(null);
  w.store.mustChange = true;
  await tick(); await tick();
  await submit(w, 'admin', 'password-benar');
  check('wajib ganti: layar ganti password tampil', w.el('changeScreen').classList.contains('show'));
  check('wajib ganti: panel tetap tersembunyi', w.el('app').style.display === 'none');
  w.el('changeCurrent').value = 'password-benar';
  w.el('changeNew').value = 'password-baru-123';
  await w.el('changeForm').listeners.submit({ preventDefault() {} });
  await tick(); await tick();
  check('sesudah ganti: layar ganti tertutup + panel jalan',
    !w.el('changeScreen').classList.contains('show') && /Total/.test(w.el('stats').innerHTML));

  console.log(failures ? `LOGIN TEST: ${failures} GAGAL` : 'LOGIN TEST: SEMUA LULUS');
  process.exit(failures ? 1 : 0);
})().catch(e => { console.error('LOGIN TEST ERROR', e); process.exit(1); });
