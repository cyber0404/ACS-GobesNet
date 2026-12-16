//! Panel admin sederhana, satu halaman HTML tertanam di binary.
//! Masuk lewat layar login username + password (sesi cookie HttpOnly
//! dari server). Token API hanya untuk Billing di belakang layar,
//! tidak pernah diminta ke manusia dan tidak ditampilkan di UI.

pub fn panel_html() -> String {
    PANEL_TEMPLATE.replace("{{LOGO}}", crate::logo::LOGO_DATA_URI)
}

const PANEL_TEMPLATE: &str = r#"<!DOCTYPE html>
<html lang="id">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ACS Gobes Net</title>
<link rel="icon" type="image/png" href="{{LOGO}}">
<style>
:root{--bg:#0b1220;--card:#111a2e;--line:#1f2c47;--text:#e8eef8;--muted:#93a4bf;--accent:#2f9e6e;--danger:#e5534b;--warn:#e8a33d}
html[data-theme=light]{--bg:#f4f6fa;--card:#ffffff;--line:#d7dee9;--text:#16233a;--muted:#5b6b84}
.banner{background:#4a2b12;border:1px solid var(--warn);color:#ffd9a0;border-radius:12px;padding:12px 14px;margin-bottom:12px;display:none}
html[data-theme=light] .banner{background:#fff3df;color:#7a4a00}
*{box-sizing:border-box}body{margin:0;font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif;background:var(--bg);color:var(--text)}
header{display:flex;align-items:center;gap:12px;padding:14px max(18px,2vw);border-bottom:1px solid var(--line);flex-wrap:wrap}
.brand-logo{background-color:#0b1220;background-image:url({{LOGO}});background-size:contain;background-repeat:no-repeat;background-position:center;border-radius:10px;border:1px solid var(--line)}
header .brand-logo{width:150px;height:46px;flex:none}
@media(max-width:720px){header .brand-logo{width:118px;height:37px}}
h1{font-size:19px;margin:0}h1 small{display:block;font-size:12px;color:var(--muted);font-weight:400}
.stats{margin-left:auto;display:flex;gap:8px;flex-wrap:wrap}
.chip{background:var(--card);border:1px solid var(--line);border-radius:999px;padding:6px 12px;font-size:13px}
.chip b{color:var(--text)}.chip.bad b{color:var(--danger)}
main{padding:16px 18px;max-width:min(1600px,96vw);margin:0 auto;width:100%}
.toolbar{display:flex;gap:8px;margin-bottom:12px;flex-wrap:wrap}
input[type=search]{flex:1;min-width:200px;padding:10px 12px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);font-size:15px}
button{padding:9px 14px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);cursor:pointer;font-size:14px}
button:hover{border-color:var(--accent)}button.primary{background:var(--accent);border-color:var(--accent);color:#fff}
button.danger{border-color:var(--danger);color:var(--danger)}
button.active{background:var(--accent);border-color:var(--accent);color:#fff}
select,input[type=text],input[type=password]{padding:9px 10px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);font-size:14px}
.filters{display:flex;gap:6px;flex-wrap:wrap;margin-bottom:12px;align-items:center}
.editgrid{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:8px;margin:10px 0}
.editgrid label{font-size:12px;color:var(--muted);display:block}
.editgrid input{width:100%;margin-top:4px}
.tablewrap{overflow-x:auto;border-radius:12px}
table{width:100%;border-collapse:collapse;background:var(--card);border:1px solid var(--line);border-radius:12px;overflow:hidden}
th,td{padding:10px 12px;text-align:left;font-size:14px;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--muted);font-weight:600;font-size:12px;text-transform:uppercase;letter-spacing:.04em}
tr:last-child td{border-bottom:none}
.dot{display:inline-block;width:9px;height:9px;border-radius:50%;margin-right:6px}
.on{background:var(--accent)}.off{background:var(--danger)}
.rx-good{color:var(--accent);font-weight:700}.rx-bad{color:var(--danger);font-weight:700}.rx-warn{color:var(--warn);font-weight:700}
.ssid-line{font-size:13px}.ssid-line .muted{font-size:11px}
.muted{color:var(--muted);font-size:12px}
.detail{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:16px;margin-top:14px;display:none}
.detail h2{margin:0 0 4px;font-size:17px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin:12px 0}
.kv{background:var(--bg);border:1px solid var(--line);border-radius:10px;padding:10px}
.kv span{display:block;color:var(--muted);font-size:12px}.kv b{font-size:15px;word-break:break-all}
.actions{display:flex;gap:8px;flex-wrap:wrap;margin-top:10px}
.login{position:fixed;inset:0;background:#0b1220;display:none;align-items:center;justify-content:center;padding:18px;z-index:50}
#app{display:none}
.login.show{display:flex}
.login-card{background:linear-gradient(160deg,#13203a,#0e1830);color:#e8eef8;border:1px solid #24365a;border-radius:18px;padding:36px 34px;width:100%;max-width:460px;text-align:center;box-shadow:0 18px 50px rgba(0,0,0,.45)}
.login-card .brand-logo{margin:0 auto 10px;width:min(320px,100%);height:98px;background-color:transparent;border:none;border-radius:0}
.login-card h1{font-size:22px}.login-card p{color:#b8c6dd;font-size:14px;margin:8px 0 18px;line-height:1.5}
.login-card label{display:block;text-align:left;font-size:13px;color:#c9d6ec;margin-bottom:6px}
.tokenrow{display:flex;gap:8px}.tokenrow input{flex:1;min-width:0;padding:12px;border-radius:10px;border:1px solid #2b4066;background:#0b1220;color:#e8eef8;font-size:15px}
.login-error{display:none;background:#4a1712;border:1px solid var(--danger);color:#ffb4ab;border-radius:10px;padding:10px 12px;font-size:14px;margin:12px 0;text-align:left}
html[data-theme=light] .login-error{background:#fdecea;color:#8c1d18}
.login-card button[type=submit]{width:100%;margin-top:14px;padding:12px;font-size:16px;font-weight:700}
.login-card button[type=submit]:disabled{opacity:.6;cursor:wait}
footer{padding:18px;text-align:center;color:var(--muted);font-size:12px}
footer em{font-size:11px}
.created-by{margin:16px 0 0;font-size:12.5px;color:#c9d6ec}
footer{color:#aebdd6}
html[data-theme=light] footer{color:#43536c}
.created-by em{font-style:italic}
@media(max-width:720px){th,td{padding:8px}}

.overlay{position:fixed;inset:0;background:rgba(3,8,18,.62);display:none;z-index:40}
.overlay.show{display:block}
.detail.sheet{position:fixed;z-index:41;left:50%;top:4vh;transform:translateX(-50%);width:min(1100px,96vw);max-height:92vh;overflow:auto;margin:0;box-shadow:0 22px 60px rgba(0,0,0,.5)}
.detail.sheet .close-x{position:sticky;float:right;top:0;z-index:2}
.detail table{display:block;overflow-x:auto}
.confirm{position:fixed;inset:0;background:rgba(3,8,18,.66);display:none;align-items:center;justify-content:center;z-index:60;padding:16px}
.confirm.show{display:flex}
.confirm-card{background:var(--card);color:var(--text);border:1px solid var(--line);border-radius:16px;padding:22px;width:100%;max-width:440px}
.confirm-card h2{margin:0 0 8px;font-size:18px}
.confirm-card p{color:var(--muted);line-height:1.5}
.confirm-card input{width:100%;margin:8px 0}
.confirm-actions{display:flex;gap:8px;justify-content:flex-end;margin-top:16px;flex-wrap:wrap}
td button{white-space:nowrap;margin:2px 0}
@media(max-width:1100px){.hide-m{display:none}th,td{padding:8px 7px;font-size:13px}.toolbar button{padding:8px 10px;font-size:13px}input[type=search]{min-width:150px}}
@media(max-width:640px){header{padding:10px}.stats{margin-left:0}.chip{padding:5px 9px;font-size:12px}main{padding:10px}.toolbar{display:grid;grid-template-columns:1fr 1fr}.toolbar input[type=search]{grid-column:1/-1;min-width:0}.filters button{padding:7px 9px;font-size:12px}}
</style>
</head>
<body>
<div class="login show" id="loginScreen">
  <form class="login-card" id="loginForm">
    <div class="brand-logo" role="img" aria-label="Logo Gobes.Net"></div>
    <h1>ACS Gobes Net</h1>
    <p>Monitoring &amp; remote modem pelanggan.<br>Masuk dengan username dan password Anda.</p>
    <label for="loginUser">Username</label>
    <div class="tokenrow">
      <input type="text" id="loginUser" name="username" autocomplete="username" placeholder="Username">
    </div>
    <label for="loginToken" style="margin-top:12px">Password</label>
    <div class="tokenrow">
      <input type="password" id="loginToken" name="password" autocomplete="current-password" placeholder="Password">
      <button type="button" id="toggleToken" title="Tampilkan/sembunyikan password">Lihat</button>
    </div>
    <div class="login-error" id="loginError"></div>
    <button type="submit" class="primary" id="loginSubmit">Masuk</button>
    <p class="created-by"><em>Created by Cyber004</em></p>
  </form>
</div>
<div class="login" id="changeScreen">
  <form class="login-card" id="changeForm">
    <div class="brand-logo" role="img" aria-label="Logo Gobes.Net"></div>
    <h1>Ganti Password</h1>
    <p>Password awal wajib diganti sebelum memakai panel.</p>
    <label for="changeCurrent">Password sekarang</label>
    <div class="tokenrow"><input type="password" id="changeCurrent" autocomplete="current-password"></div>
    <label for="changeNew" style="margin-top:12px">Password baru (min. 8 karakter)</label>
    <div class="tokenrow"><input type="password" id="changeNew" autocomplete="new-password"></div>
    <div class="login-error" id="changeError"></div>
    <button type="submit" class="primary" id="changeSubmit">Simpan password baru</button>
    <p class="created-by"><em>Created by Cyber004</em></p>
  </form>
</div>
<div id="app" aria-hidden="true">
<header>
  <div class="brand-logo" role="img" aria-label="Logo Gobes.Net"></div>
  <h1>ACS Gobes Net<small>Monitoring &amp; remote modem pelanggan</small></h1>
  <div class="stats" id="stats"></div>
</header>
<main>
  <div class="toolbar">
    <input type="search" id="q" placeholder="Cari serial / PPPoE / SSID..." autocomplete="off">
    <button id="refresh">Muat ulang</button>
    <button id="exportCsv">Export CSV</button>
    <button id="backupDb">Unduh backup DB</button>
    <button id="historyBtn">Riwayat tugas</button>
    <button id="firmwareBtn">Ringkasan firmware</button>
    <button id="areaBtn">Ringkasan per area</button>
    <button id="reportBtn">Laporan harian</button>
    <button id="summonIncomplete">Summon semua belum lengkap</button>
    <button id="themeBtn">Mode terang/gelap</button>
    <button id="rxSettingsBtn" style="display:none">Ambang RX</button>
    <button id="updateBtn" style="display:none">Update</button>
    <button id="usersBtn" style="display:none">Pengguna</button>
    <span class="chip" id="meChip" style="display:none"></span>
    <button id="logout" title="Keluar dari sesi panel">Keluar</button>
  </div>
  <div class="banner" id="clusterBanner"></div>
  <div class="filters" id="filters">
    <button data-filter="semua" class="active">Semua</button>
    <button data-filter="online">Online</button>
    <button data-filter="offline">Offline</button>
    <button data-filter="rx">RX Kritis</button>
    <button data-filter="attention">Perhatian RX ≤ -27 dB</button>
    <button data-filter="incomplete">Belum Lengkap</button>
    <select id="sort" title="Urutan daftar">
      <option value="inform">Urut: terakhir inform</option>
      <option value="rx">Urut: RX terburuk di atas</option>
      <option value="nama">Urut: nama pelanggan</option>
    </select>
    <span class="muted" id="autoNote">Refresh otomatis tiap 30 detik</span>
  </div>
  <div class="tablewrap"><table>
    <thead><tr>
      <th>Status</th><th>Modem</th><th class="hide-m">PPPoE</th><th>RX</th>
      <th class="hide-m">SSID (4: rumahan + voucher)</th><th>Device terhubung</th><th class="hide-m">Terakhir inform</th><th></th>
    </tr></thead>
    <tbody id="rows"><tr><td colspan="8" class="muted">Memuat...</td></tr></tbody>
  </table></div>
  <section class="detail" id="users" style="display:none"></section>
  <section class="detail" id="history" style="display:none"></section>
  <section class="detail" id="firmware" style="display:none"></section>
  <section class="detail" id="report" style="display:none"></section>
  <section class="detail" id="detail"></section>
</main>
<footer><em>Created by Cyber004</em></footer>
</div>
<div class="overlay" id="overlay"></div>
<div class="confirm" id="confirmBox" role="dialog" aria-modal="true"><div class="confirm-card">
<h2 id="confirmTitle">Konfirmasi</h2><p id="confirmText"></p>
<input type="text" id="confirmInput" style="display:none" autocomplete="off">
<div class="confirm-actions"><button id="confirmCancel">Batal</button>
<button class="primary" id="confirmOk">Ya, lanjutkan</button></div></div></div>
<script>
// Masuk dengan username + password; sesi cookie HttpOnly dari server.
// Token API hanya untuk Billing, tidak diminta ke manusia.
let me = null;          // {username, role, must_change, areas}
let loginWait = null;   // janji bersama: permintaan paralel menunggu login yang sama
let loginResolve = null;
let loginWaiters = 0;
function setPanelVisible(visible){
  const app = document.getElementById('app');
  app.style.display = visible ? 'block' : 'none';
  if(app.setAttribute) app.setAttribute('aria-hidden', visible ? 'false' : 'true');
}
function showLogin(message){
  setPanelVisible(false);
  const err = document.getElementById('loginError');
  if(message){ err.textContent = message; err.style.display = 'block'; }
  else { err.textContent = ''; err.style.display = 'none'; }
  document.getElementById('loginScreen').classList.add('show');
  setTimeout(() => document.getElementById('loginUser').focus(), 50);
}
function hideLogin(){
  document.getElementById('loginScreen').classList.remove('show');
  document.getElementById('loginError').style.display = 'none';
}
function ensureLogin(message){
  if(me && !me.must_change) return Promise.resolve(me);
  loginWaiters++;
  if(!loginWait){
    loginWait = new Promise(resolve => { loginResolve = resolve; });
    if(me && me.must_change) showChange();
    else showLogin(message || '');
  } else if(message){
    showLogin(message);
  }
  return loginWait;
}
function finishLogin(){
  hideLogin();
  setPanelVisible(true);
  document.getElementById('changeScreen').classList.remove('show');
  const resolve = loginResolve;
  const hadWaiters = loginWaiters > 0;
  loginWait = null; loginResolve = null; loginWaiters = 0;
  if(resolve) resolve(me);
  return hadWaiters;
}
function applyRole(){
  const admin = me && me.role === 'admin';
  const viewer = me && me.role === 'viewer';
  document.getElementById('usersBtn').style.display = admin ? '' : 'none';
  document.getElementById('rxSettingsBtn').style.display = admin ? '' : 'none';
  document.getElementById('updateBtn').style.display = admin ? '' : 'none';
  document.getElementById('exportCsv').style.display = admin ? '' : 'none';
  document.getElementById('backupDb').style.display = admin ? '' : 'none';
  document.getElementById('summonIncomplete').style.display = viewer ? 'none' : '';
  const chip = document.getElementById('meChip');
  if(me){ chip.style.display = ''; chip.textContent = me.username + ' · ' + me.role; }
  else chip.style.display = 'none';
}
function showChange(){
  setPanelVisible(false);
  hideLogin();
  document.getElementById('changeScreen').classList.add('show');
  setTimeout(() => document.getElementById('changeCurrent').focus(), 50);
}
async function submitLogin(ev){
  ev.preventDefault();
  const username = document.getElementById('loginUser').value.trim();
  const password = document.getElementById('loginToken').value;
  const err = document.getElementById('loginError');
  const btn = document.getElementById('loginSubmit');
  if(!username || !password){
    err.textContent = 'Username dan password wajib diisi.';
    err.style.display = 'block';
    return;
  }
  btn.disabled = true; btn.textContent = 'Memeriksa...';
  try{
    const r = await fetch('/api/login', {method:'POST',
      headers:{'Content-Type':'application/json'},
      body: JSON.stringify({username, password})});
    const data = await r.json().catch(() => ({}));
    if(!r.ok){
      err.textContent = data.error || ('Login gagal (HTTP ' + r.status + ')');
      err.style.display = 'block';
      document.getElementById('loginToken').select();
      return;
    }
    me = data;
    document.getElementById('loginToken').value = '';
    applyRole();
    if(me.must_change){ showChange(); return; }
    if(!finishLogin()) load();
  }catch(e){
    err.textContent = 'Gagal login (' + e.message + '). Periksa koneksi ke STB, lalu coba lagi.';
    err.style.display = 'block';
  }finally{
    btn.disabled = false; btn.textContent = 'Masuk';
  }
}
document.getElementById('loginForm').addEventListener('submit', submitLogin);
document.getElementById('toggleToken').addEventListener('click', () => {
  const input = document.getElementById('loginToken');
  const show = input.type === 'password';
  input.type = show ? 'text' : 'password';
  document.getElementById('toggleToken').textContent = show ? 'Sembunyi' : 'Lihat';
  input.focus();
});
document.getElementById('changeForm').addEventListener('submit', async ev => {
  ev.preventDefault();
  const err = document.getElementById('changeError');
  const btn = document.getElementById('changeSubmit');
  btn.disabled = true; btn.textContent = 'Menyimpan...';
  try{
    const r = await fetch('/api/change-password', {method:'POST',
      headers:{'Content-Type':'application/json'},
      body: JSON.stringify({
        current: document.getElementById('changeCurrent').value,
        new: document.getElementById('changeNew').value})});
    const data = await r.json().catch(() => ({}));
    if(!r.ok){
      err.textContent = data.error || ('Gagal (HTTP ' + r.status + ')');
      err.style.display = 'block';
      return;
    }
    if(me) me.must_change = false;
    if(!finishLogin()) load();
  }catch(e){
    err.textContent = 'Gagal (' + e.message + ')';
    err.style.display = 'block';
  }finally{
    btn.disabled = false; btn.textContent = 'Simpan password baru';
  }
});
// Permintaan API ber-sesi; 401 -> layar login sekali (single-flight),
// 403 -> pesan peran, tidak loop login.
async function fetchWithAuth(path, opts){
  opts = opts || {};
  await ensureLogin();
  const send = () => fetch(path, Object.assign({}, opts, {
    headers: Object.assign({'Content-Type':'application/json'}, opts.headers||{})
  }));
  let r = await send();
  if(r.status === 401){
    me = null; applyRole();
    await ensureLogin('Sesi berakhir. Masuk lagi untuk melanjutkan.');
    r = await send();
    if(r.status === 401) throw new Error('sesi tidak valid, masuk lagi');
  }
  if(r.status === 403){
    const data = await r.clone().json().catch(() => ({}));
    if(data.must_change && me){ me.must_change = true; showChange(); }
    throw new Error(data.error || 'tidak diizinkan untuk peran Anda');
  }
  return r;
}
async function api(path, opts){
  const r = await fetchWithAuth(path, opts);
  if(!r.ok){
    const data = await r.json().catch(() => ({}));
    throw new Error(data.error || ('HTTP ' + r.status));
  }
  return r.json();
}
const esc = s => String(s ?? '-').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
let confirmResolve=null;
function askConfirm(text,opts){opts=opts||{};
 document.getElementById('confirmTitle').textContent=opts.title||'Konfirmasi';
 document.getElementById('confirmText').textContent=text;
 const input=document.getElementById('confirmInput');
 input.style.display=opts.input?'':'none';input.type=opts.password?'password':'text';
 input.value=opts.value||'';input.placeholder=opts.placeholder||'';
 document.getElementById('confirmOk').textContent=opts.ok||'Ya, lanjutkan';
 document.getElementById('confirmBox').classList.add('show');
 setTimeout(()=>(opts.input?input:document.getElementById('confirmOk')).focus(),50);
 return new Promise(r=>{confirmResolve=r;});}
function closeConfirm(v){document.getElementById('confirmBox').classList.remove('show');
 const r=confirmResolve;confirmResolve=null;if(r)r(v);}
document.getElementById('confirmCancel').addEventListener('click',()=>closeConfirm(null));
document.getElementById('confirmOk').addEventListener('click',()=>{
 const i=document.getElementById('confirmInput');
 closeConfirm(i.style.display==='none'?true:i.value);});
document.getElementById('confirmInput').addEventListener('keydown',e=>{
 if(e.key==='Enter')document.getElementById('confirmOk').click();});
function openSheet(el){document.querySelectorAll('.detail.sheet').forEach(x=>{
  if(x!==el){x.style.display='none';x.classList.remove('sheet');}});
 el.classList.add('sheet');el.style.display='block';
 document.getElementById('overlay').classList.add('show');
 if(!el.querySelector('.close-x')){const b=document.createElement('button');
  b.className='close-x';b.textContent='Tutup ✕';b.addEventListener('click',closeSheets);el.prepend(b);}
 el.scrollTop=0;}
function closeSheets(){ openDetailSerial = null;document.querySelectorAll('.detail.sheet').forEach(x=>{
  x.style.display='none';x.classList.remove('sheet');});
 document.getElementById('overlay').classList.remove('show');}
document.getElementById('overlay').addEventListener('click',closeSheets);
const fmtTime = t => t ? new Date(t*1000).toLocaleString('id-ID') : '-';
// Redaman/RX dalam dB, koma desimal Indonesia, hijau baik / kuning
// waspada (<= -25) / merah kritis (<= -28).
const fmtRx = v => v===null||v===undefined ? '-' :
  `<span class="${v<=-28?'rx-bad':v<=-25?'rx-warn':'rx-good'}">${Number(v).toFixed(1).replace('.',',')} dB</span>`;
const fmtSsids = d => (d.ssids||[]).length
  ? d.ssids.map(x=>`<div class="ssid-line"><span class="muted">${esc(x.label)}:</span> <b>${esc(x.ssid)}</b> <span class="muted">(${x.clients} device)</span></div>`).join('')
  : esc(d.ssid_24);
let activeFilter = 'semua';
document.documentElement.dataset.theme = localStorage.getItem('acs_theme') || 'dark';
const fmtDur = sec => {
  sec = Math.max(0, Math.floor(sec||0));
  const d = Math.floor(sec/86400), h = Math.floor(sec%86400/3600), m = Math.floor(sec%3600/60);
  return d ? `${d} hari ${h} jam` : h ? `${h} jam ${m} menit` : `${m} menit`;
};
const statusText = d => d.online ? 'Online'
  : `Offline sejak ${fmtTime(d.offline_since || d.last_inform)} (${fmtDur(d.offline_duration_sec)})`;
function applyFilterSort(devices){
  let out = devices.filter(d =>
    activeFilter==='semua' ? true :
    activeFilter==='online' ? d.online :
    activeFilter==='offline' ? !d.online :
    activeFilter==='rx' ? (d.rx_power!==null && d.rx_power<=-28) :
    activeFilter==='attention' ? (d.rx_power!==null && d.rx_power<=-27) :
    !!d.incomplete);
  const sort = document.getElementById('sort').value;
  if(sort==='rx') out.sort((a,b)=>(a.rx_power??999)-(b.rx_power??999));
  else if(sort==='nama') out.sort((a,b)=>String(a.name||a.serial).localeCompare(String(b.name||b.serial)));
  else out.sort((a,b)=>b.last_inform-a.last_inform);
  return out;
}
async function download(path, filename){
  const r = await fetchWithAuth(path, {});
  if(!r.ok) throw new Error('HTTP ' + r.status);
  const blob = await r.blob();
  if(!blob.size) throw new Error('file kosong dari server');
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a'); a.href = url; a.download = filename;
  a.style.display='none'; document.body.appendChild(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(url), 4000);
  alert('Unduhan ' + filename + ' dimulai (' + Math.round(blob.size/1024) + ' KB).');
}
let loadRunning = false, loadAgain = false;
async function load(){
  if(loadRunning){ loadAgain = true; return; }
  loadRunning = true;
  try{
    const dash = await api('/api/dashboard?q=' + encodeURIComponent(document.getElementById('q').value.trim()));
    const stats = dash.stats, devices = dash.devices;
    document.getElementById('stats').innerHTML =
      `<span class="chip">Total <b>${stats.total}</b></span>
       <span class="chip">Online <b>${stats.online}</b></span>
       <span class="chip">Offline <b>${stats.offline}</b></span>
       <span class="chip">Terlihat 24 jam <b>${stats.seen_24h ?? '-'}</b></span>
       <span class="chip bad">RX kritis <b>${stats.rx_critical}</b></span>
       <span class="chip">Perhatian RX ≤ -27 dB <b>${stats.rx_attention ?? 0}</b></span>`;
    const banner = document.getElementById('clusterBanner');
    if(stats.offline_cluster >= 5){
      banner.style.display = 'block';
      banner.textContent = 'Peringatan: ' + stats.offline_cluster +
        ' modem offline berdekatan waktunya — dugaan gangguan area/OLT/listrik. Periksa OLT dan area terdampak.';
    } else banner.style.display = 'none';
    const rows = document.getElementById('rows');
    const shown = applyFilterSort(devices);
    if(!shown.length){ rows.innerHTML = '<tr><td colspan="8" class="muted">Tidak ada modem pada filter/pencarian ini.</td></tr>'; return; }
    rows.innerHTML = shown.map(d => `<tr>
      <td><span class="dot ${d.online?'on':'off'}"></span>${statusText(d)}${d.incomplete?'<div class="muted">belum lengkap</div>':''}</td>
      <td><b>${esc(d.name || d.product_class || '-')}</b><div class="muted">${esc(d.serial)} · ${esc(d.product_class)}</div></td>
      <td class="hide-m">${esc(['Connected','Disconnected','Connecting'].includes(d.pppoe_username)?'':d.pppoe_username)}<div class="muted">${esc(d.pppoe_status)}</div></td>
      <td>${fmtRx(d.rx_power)}${d.rx_power!==null&&d.rx_power<=-27?'<div class="muted">perhatian</div>':''}</td>
      <td class="hide-m">${fmtSsids(d)}</td>
      <td><b>${d.wifi_clients_total ?? 0}</b><div class="muted">WiFi${d.connected_total?` · ${d.connected_total} terdaftar`:''}</div></td>
      <td class="hide-m">${fmtTime(d.last_inform)}${d.online?'':'<div class="muted">offline '+fmtDur(d.offline_duration_sec)+'</div>'}</td>
      <td>${me && me.role==='viewer' ? '' : `<button class="primary" onclick="task('${esc(d.serial)}','summon')">Summon</button>`}
      <button onclick="showDetail('${esc(d.serial)}')">Detail</button></td>
    </tr>`).join('');
  }catch(e){
    document.getElementById('rows').innerHTML = '<tr><td colspan="8" class="muted">Gagal memuat: ' + esc(e.message) + '</td></tr>';
  }finally{
    loadRunning = false;
    if(loadAgain){ loadAgain = false; load(); }
  }
}
let openDetailSerial = null;
async function showDetail(serial){
  openDetailSerial = serial;
  const d = await api('/api/devices/' + encodeURIComponent(serial));
  const el = document.getElementById('detail');
  openSheet(el);
  const kv = (k,v) => `<div class="kv"><span>${k}</span><b>${esc(v ?? '-')}</b></div>`;
  const kvHtml = (k,v) => `<div class="kv"><span>${k}</span><b>${v}</b></div>`;
  el.innerHTML = `<h2>${esc(d.name || d.product_class)} <span class="muted">${esc(d.serial)}</span></h2>
    <div class="muted">${statusText(d)} · terakhir inform ${fmtTime(d.last_inform)} · profil ${esc(d.profile)}</div>
    <div class="grid">
      ${kvHtml('Redaman / RX optik', fmtRx(d.rx_power))}
      ${kv('TX optik', d.tx_power===null?null:Number(d.tx_power).toFixed(1)+' dBm')}
      ${kv('Suhu', d.temperature===null?null:Number(d.temperature).toFixed(1)+' °C')}
      ${kv('PPPoE', d.pppoe_username)}${kv('Status PPPoE', d.pppoe_status)}
      ${d.pppoe_changed_at?kv('PPPoE berubah (modem ganti/pindah?)', (d.pppoe_previous||'-')+' → '+d.pppoe_username+' · '+fmtTime(d.pppoe_changed_at)):''}
      ${kv('WAN IP', d.wan_ip)}
      ${(d.ssids||[]).length ? d.ssids.map(x=>kv(x.label, x.ssid+' ('+x.clients+' device)')).join('') : kv('SSID 2,4 GHz', d.ssid_24)+kv('SSID 5 GHz', d.ssid_5)}
      ${kv('Firmware', d.firmware)}${kv('Uptime modem', d.uptime_sec===null?null:fmtDur(d.uptime_sec))}${kv('Uptime PPPoE', d.pppoe_uptime_sec===null||d.pppoe_uptime_sec===undefined?null:fmtDur(d.pppoe_uptime_sec))}
      ${kv('MAC', d.mac_address)}${kv('VLAN', d.vlan_id)}${kv('Mode PON', d.pon_mode)}
      ${kv('Total device WiFi terhubung', d.wifi_clients_total)}
    </div>
    ${(d.ssids_other||[]).length ? '<div class="muted">SSID lain: ' + d.ssids_other.map(x=>esc(x.label)+': <b>'+esc(x.ssid)+'</b> ('+x.clients+' device)').join(' · ') + '</div>' : ''}
    ${(d.connected_devices||[]).length ? `<div class="muted">Perangkat terhubung (jalur AssociatedDevice/Hosts, belum terbukti di modem asli):</div>
    <table><thead><tr><th>Hostname</th><th>MAC</th><th>IP</th><th>Terhubung lewat</th><th>Sinyal WiFi</th></tr></thead><tbody>
    ${d.connected_devices.map(c=>`<tr><td>${esc(c.hostname||'-')}</td><td>${esc(c.mac||'-')}</td><td>${esc(c.ip||'-')}</td><td>${c.ssid?esc(c.ssid_label||'')+' · '+esc(c.ssid):esc(c.interface||'LAN')}</td><td>${esc(c.signal||'-')}</td></tr>`).join('')}
    </tbody></table>` : '<p class="muted">Daftar perangkat per hostname/MAC/IP belum terbukti dari modem ini; yang tercatat jumlah asosiasi WiFi per SSID.</p>'}
    <h3>Riwayat RX 24 jam</h3>
    ${rxGraph(d.rx_history||[])}
    <h3>Nama pelanggan &amp; pairing Billing</h3>
    <div class="editgrid">
      <div><label>Nama pelanggan</label><input type="text" id="editName" value="${esc(d.name||'')}"></div>
      <div><label>Tag / area</label><input type="text" id="editTag" value="${esc(d.tag||'')}"></div>
      <div><label>ID pelanggan Billing</label><input type="text" id="editBilling" value="${esc(d.billing_customer_id||'')}"></div>
    </div>
    <button class="primary" onclick="saveMeta('${esc(d.serial)}')">Simpan nama/tag/pairing</button>
    <h3>Ganti SSID / sandi WiFi per SSID</h3>
    <div class="actions">
      ${(d.ssids||[]).map(x=>`<span><button onclick="setSsid('${esc(d.serial)}',${x.wlan_index},'${esc(x.label)}')">Nama ${esc(x.label)}</button>
      <button onclick="setWifiPass('${esc(d.serial)}',${x.wlan_index},'${esc(x.label)}')">Sandi ${esc(x.label)}</button></span>`).join('')}
    </div>
    <div class="actions">
      <button class="primary" onclick="task('${esc(d.serial)}','summon')">Summon / refresh</button>
      <button class="danger" onclick="confirmReboot('${esc(d.serial)}')">Reboot modem</button>
    </div>
    <h3>Riwayat inform terakhir</h3>
    ${(d.inform_history||[]).length ? d.inform_history.map(x=>'<div class="muted">'+fmtTime(x.created_at)+' · '+esc(x.event||'-')+' · '+esc(x.remote_ip)+'</div>').join('') : '<p class="muted">Belum ada catatan inform (fitur log baru).</p>'}
    <h3>Riwayat tugas modem ini</h3>
    ${(d.tasks||[]).length ? `<table><thead><tr><th>#</th><th>Tugas</th><th>Status</th><th>Oleh</th><th>Dibuat</th><th>Selesai</th><th>Hasil</th></tr></thead><tbody>
      ${d.tasks.map(t=>`<tr><td>${t.id}</td><td>${esc(t.kind)}</td><td>${esc(t.status)}</td><td>${esc(t.created_by)}</td><td>${fmtTime(t.created_at)}</td><td>${fmtTime(t.finished_at)}</td><td>${esc(t.result||'-')}</td></tr>`).join('')}
      </tbody></table>` : '<p class="muted">Belum ada tugas untuk modem ini.</p>'}
    <p class="muted">Tugas dikirim saat modem membuka sesi CWMP berikutnya (inform berkala atau connection request).</p>`;
}
async function task(serial, kind, extra){
  const body = Object.assign({kind}, extra||{});
  const r = await api('/api/devices/' + encodeURIComponent(serial) + '/tasks', {method:'POST', body: JSON.stringify(body)});
  alert('Tugas #' + r.task_id + ' (' + kind + ') diantrekan, dieksekusi pada sesi modem berikutnya.');
  load();
}
async function confirmReboot(serial){
  if(await askConfirm('Reboot modem '+serial+' sekarang? Pelanggan akan terputus sebentar.',
      {title:'Reboot modem',ok:'Ya, reboot'})) task(serial,'reboot');}
async function setSsid(serial, idx, label){
  const v = await askConfirm('Nama SSID baru untuk '+(label||'SSID')+':',
    {title:'Ganti nama SSID',input:true,ok:'Simpan SSID'});
  if(v) task(serial,'set_ssid',{ssid:v, wlan_index:idx});}
async function setWifiPass(serial, idx, label){
  const v = await askConfirm('Sandi WiFi baru untuk '+(label||'SSID')+
    ' (min. 8 karakter). Device pelanggan harus login ulang.',
    {title:'Ganti sandi WiFi',input:true,password:true,ok:'Simpan sandi'});
  if(v && v.length>=8) task(serial,'set_wifi_password',{password:v, wlan_index:idx});
  else if(v) alert('Sandi minimal 8 karakter.');}
function rxGraph(hist){
  if(hist.length < 2) return '<p class="muted">Sampel RX belum cukup untuk grafik (terkumpul tiap summon/inform detail).</p>';
  const vals = hist.map(h=>h.rx_power);
  const min = Math.min(...vals, -30), max = Math.max(...vals, -15);
  const pts = hist.map((h,i)=>{
    const x = (i/(hist.length-1)*560+20).toFixed(1);
    const y = (110 - (h.rx_power-min)/(max-min)*90).toFixed(1);
    return x+','+y;
  }).join(' ');
  const last = vals[vals.length-1];
  return `<svg viewBox="0 0 600 130" style="width:100%;max-width:600px;background:var(--bg);border:1px solid var(--line);border-radius:10px">
    <polyline fill="none" stroke="var(--accent)" stroke-width="2" points="${pts}"/>
    <text x="20" y="18" fill="var(--muted)" font-size="11">terbaru ${String(last.toFixed(1)).replace('.',',')} dB · ${hist.length} sampel/24 jam</text>
  </svg>`;
}
async function saveMeta(serial){
  await api('/api/devices/' + encodeURIComponent(serial), {method:'PATCH', body: JSON.stringify({
    name: document.getElementById('editName').value.trim(),
    tag: document.getElementById('editTag').value.trim(),
    billing_customer_id: document.getElementById('editBilling').value.trim()
  })});
  alert('Nama/tag/pairing Billing tersimpan.');
  load(); showDetail(serial);
}
async function showHistory(){
  const el = document.getElementById('history');
  const tasks = await api('/api/tasks?limit=30');
  openSheet(el);
  el.innerHTML = '<h2>Riwayat tugas semua modem</h2><div class="muted">30 tugas terbaru</div>' + (tasks.length
    ? `<table><thead><tr><th>#</th><th>Modem</th><th>Tugas</th><th>Status</th><th>Oleh</th><th>Dibuat</th><th>Selesai</th></tr></thead><tbody>
       ${tasks.map(t=>`<tr><td>${t.id}</td><td>${esc(t.name||t.product_class||t.serial)}<div class="muted">${esc(t.serial)}</div></td><td>${esc(t.kind)}</td><td>${esc(t.status)}</td><td>${esc(t.created_by)}</td><td>${fmtTime(t.created_at)}</td><td>${fmtTime(t.finished_at)}</td></tr>`).join('')}
       </tbody></table>`
    : '<p class="muted">Belum ada tugas.</p>');
}
let timer;
document.getElementById('q').addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(load, 250); });
document.getElementById('refresh').addEventListener('click', load);
document.querySelectorAll('#filters [data-filter]').forEach(b =>
  b.addEventListener('click', () => {
    activeFilter = b.dataset.filter;
    document.querySelectorAll('#filters [data-filter]').forEach(x =>
      x.classList.toggle('active', x === b));
    load();
  }));
document.getElementById('sort').addEventListener('change', load);
document.getElementById('exportCsv').addEventListener('click', () =>
  download('/api/export.csv','acs-gobesnet-modem.csv').catch(e=>alert('Export gagal: '+e.message)));
document.getElementById('backupDb').addEventListener('click', async () => {
  if(await askConfirm('Unduh backup database ACS sekarang?',{title:'Backup database',ok:'Unduh'}))
    download('/api/backup.db','gobesnet-acs-backup.db').catch(e=>alert('Backup gagal: '+e.message));
});
document.getElementById('themeBtn').addEventListener('click', () => {
  const next = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light';
  document.documentElement.dataset.theme = next;
  localStorage.setItem('acs_theme', next);
});
document.getElementById('summonIncomplete').addEventListener('click', async () => {
  if(!await askConfirm('Summon semua modem yang datanya belum lengkap?',{title:'Summon massal',ok:'Ya, summon'})) return;
  const r = await api('/api/summon-incomplete', {method:'POST', body:'{}'});
  alert(r.queued + ' modem belum lengkap diantrekan summon, dieksekusi pada sesi modem berikutnya.');
  load();
});
document.getElementById('firmwareBtn').addEventListener('click', async () => {
  const rows = await api('/api/firmware-summary');
  const el = document.getElementById('firmware');
  openSheet(el);
  el.innerHTML = '<h2>Ringkasan firmware per model</h2>' + (rows.length
    ? `<table><thead><tr><th>Model</th><th>Firmware</th><th>Jumlah modem</th></tr></thead><tbody>
       ${rows.map(r=>`<tr><td>${esc(r.product_class)}</td><td>${esc(r.firmware)}</td><td>${r.count}</td></tr>`).join('')}
       </tbody></table>` : '<p class="muted">Belum ada modem.</p>');
});
document.getElementById('areaBtn').addEventListener('click', async () => {
  const rows = await api('/api/area-summary');
  const el = document.getElementById('report');
  openSheet(el);
  el.innerHTML = '<h2>Ringkasan per area/tag</h2>' + (rows.length
    ? `<table><thead><tr><th>Area/tag</th><th>Total</th><th>Online</th><th>Offline</th><th>RX kritis</th></tr></thead><tbody>
       ${rows.map(r=>`<tr><td>${esc(r.tag)}</td><td>${r.total}</td><td>${r.online}</td><td>${r.offline}</td><td>${r.rx_critical}</td></tr>`).join('')}
       </tbody></table>` : '<p class="muted">Belum ada modem.</p>');
});
document.getElementById('reportBtn').addEventListener('click', async () => {
  const r = await api('/api/daily-report');
  const el = document.getElementById('report');
  el.style.display = 'block';
  const list = (title, arr) => '<h3>' + title + ' (' + arr.length + ')</h3>' + (arr.length
    ? `<table><thead><tr><th>Modem</th><th>Area</th><th>RX</th><th>Terakhir inform</th></tr></thead><tbody>
       ${arr.slice(0,20).map(d=>`<tr><td>${esc(d.name||d.product_class)}<div class="muted">${esc(d.serial)}</div></td><td>${esc(d.tag||'-')}</td><td>${fmtRx(d.rx_power)}</td><td>${fmtTime(d.last_inform)}</td></tr>`).join('')}
       </tbody></table>` : '<p class="muted">Tidak ada.</p>');
  el.innerHTML = '<h2>Laporan harian</h2><div class="muted">Dibuat ' + fmtTime(r.generated_at) +
    ' · total ' + r.stats.total + ' · online ' + r.stats.online + ' · offline ' + r.stats.offline + '</div>' +
    list('Offline lama (≥ 1 jam)', r.offline_lama) +
    list('RX kritis', r.rx_kritis) +
    list('Modem baru 24 jam', r.modem_baru_24jam);
});
document.getElementById('historyBtn').addEventListener('click', () =>
  showHistory().catch(e=>alert('Riwayat gagal dimuat: '+e.message)));

// --- Menu Pengguna (khusus admin; server yang menegakkan) ---
async function showUsers(){
  const el = document.getElementById('users');
  const users = await api('/api/users');
  openSheet(el);
  el.innerHTML = `<h2>Pengguna panel</h2>
  <div class="muted">Admin: semua. Teknisi: lihat, summon, reboot, ganti SSID/sandi WiFi
  (tanpa pengguna, backup, export, kredensial PPPoE). Viewer: hanya lihat.
  Area/tag: teknisi/viewer hanya melihat modem dengan tag itu (kosong = semua area).
  Akun baru/reset wajib ganti password saat login pertama.</div>
  <table><thead><tr><th>Username</th><th>Peran</th><th>Area/tag</th><th>Aktif</th><th>Login terakhir</th><th></th></tr></thead><tbody>
  ${users.map(u=>`<tr>
    <td><b>${esc(u.username)}</b>${u.must_change?'<div class="muted">wajib ganti password</div>':''}</td>
    <td><select id="role-${esc(u.username)}">
      ${['admin','teknisi','viewer'].map(r=>`<option value="${r}" ${u.role===r?'selected':''}>${r}</option>`).join('')}
    </select></td>
    <td><input type="text" id="areas-${esc(u.username)}" value="${esc(u.areas||'')}" placeholder="mis. RT015,RT016"></td>
    <td><input type="checkbox" id="active-${esc(u.username)}" ${u.active?'checked':''}></td>
    <td>${fmtTime(u.last_login)}</td>
    <td><button onclick="saveUser('${esc(u.username)}')">Simpan</button>
    <button onclick="resetUser('${esc(u.username)}')">Reset password</button>
    <button class="danger" onclick="deleteUser('${esc(u.username)}')">Hapus</button></td>
  </tr>`).join('')}
  </tbody></table>
  <h3>Tambah pengguna</h3>
  <div class="editgrid">
    <div><label>Username</label><input type="text" id="newUser" autocomplete="off"></div>
    <div><label>Password awal (min. 8)</label><input type="password" id="newPass" autocomplete="new-password"></div>
    <div><label>Peran</label><select id="newRole">
      <option value="teknisi">teknisi</option><option value="viewer">viewer</option><option value="admin">admin</option>
    </select></div>
    <div><label>Area/tag (opsional)</label><input type="text" id="newAreas" placeholder="mis. RT015"></div>
  </div>
  <button class="primary" onclick="addUser()">Tambah pengguna</button>`;
}
async function addUser(){
  const username = document.getElementById('newUser').value.trim();
  const password = document.getElementById('newPass').value;
  if(!username || password.length < 8){ alert('Username wajib, password awal minimal 8 karakter.'); return; }
  await api('/api/users', {method:'POST', body: JSON.stringify({
    username, password,
    role: document.getElementById('newRole').value,
    areas: document.getElementById('newAreas').value.trim()})});
  alert('Pengguna ' + username + ' dibuat. Ia wajib ganti password saat login pertama.');
  showUsers();
}
async function saveUser(username){
  await api('/api/users/' + encodeURIComponent(username), {method:'PATCH', body: JSON.stringify({
    role: document.getElementById('role-' + username).value,
    areas: document.getElementById('areas-' + username).value.trim(),
    active: document.getElementById('active-' + username).checked})});
  alert('Pengguna ' + username + ' tersimpan.');
  showUsers();
}
async function resetUser(username){
  const password = await askConfirm('Password baru untuk ' + username + ' (min. 8 karakter). Ia wajib ganti saat login berikutnya:',{title:'Reset password',input:true,password:true,ok:'Reset'});
  if(!password) return;
  if(password.length < 8){ alert('Password minimal 8 karakter.'); return; }
  await api('/api/users/' + encodeURIComponent(username) + '/reset-password',
    {method:'POST', body: JSON.stringify({password})});
  alert('Password ' + username + ' direset.');
  showUsers();
}
async function deleteUser(username){
  if(!await askConfirm('Hapus pengguna ' + username + '? Sesi loginnya langsung berakhir.',{title:'Hapus pengguna',ok:'Ya, hapus'})) return;
  await api('/api/users/' + encodeURIComponent(username), {method:'DELETE'});
  showUsers();
}
document.getElementById('updateBtn').addEventListener('click', async () => {
  const ok = await askConfirm('Update ACS dari GitHub sekarang? Arsip diverifikasi SHA256, binary & database dibackup dulu, rollback otomatis bila health gagal. Panel terputus sesaat saat restart.', {title:'Update satu klik', ok:'Update sekarang'});
  if (!ok) return;
  try { const r = await api('/api/update', {method:'POST'}); alert(r.message || 'Update dimulai.'); }
  catch (e) { alert('Gagal memulai update: ' + e.message); }
});
document.getElementById('rxSettingsBtn').addEventListener('click', async () => {
  const cur = await api('/api/settings');
  const att = await askConfirm('Ambang Perhatian RX dalam dB (mis. -27):',
    {title:'Ambang RX', input:true, value:String(cur.rx_attention_db), ok:'Lanjut'});
  if(att === null) return;
  const crit = await askConfirm('Ambang RX Kritis dalam dB (mis. -28):',
    {title:'Ambang RX', input:true, value:String(cur.rx_critical_db), ok:'Simpan'});
  if(crit === null) return;
  await api('/api/settings', {method:'PATCH', body: JSON.stringify({
    rx_attention_db: parseFloat(att.replace(',','.')),
    rx_critical_db: parseFloat(crit.replace(',','.'))})});
  alert('Ambang RX tersimpan.');
  load();
});
document.getElementById('usersBtn').addEventListener('click', () =>
  showUsers().catch(e=>alert('Pengguna gagal dimuat: '+e.message)));
document.getElementById('logout').addEventListener('click', async () => {
  try{ await fetch('/api/logout', {method:'POST'}); }catch(e){}
  me = null; applyRole();
  document.getElementById('stats').innerHTML = '';
  document.getElementById('rows').innerHTML = '<tr><td colspan="8" class="muted">Sudah keluar.</td></tr>';
  document.getElementById('detail').style.display = 'none';
  document.getElementById('users').style.display = 'none'; closeSheets();
  showLogin('Sudah keluar. Masuk lagi untuk melanjutkan.');
});
(async () => {
  try{
    const r = await fetch('/api/me');
    if(r.ok){ me = await r.json(); applyRole(); }
  }catch(e){}
  if(!me) ensureLogin();
  else if(me.must_change) showChange();
  else { hideLogin(); setPanelVisible(true); }
  load();
})();
setInterval(async () => {
  await load();
  // Detail terbuka ikut refresh: status Online/Offline tidak boleh basi
  // (bukti live Gobes Cell inform lagi tapi detail masih Offline lama).
  const el = document.getElementById('detail');
  const editing = el.contains(document.activeElement) &&
    ['INPUT','SELECT','TEXTAREA'].includes(document.activeElement.tagName);
  if(openDetailSerial && el.classList.contains('sheet') && !editing)
    showDetail(openDetailSerial).catch(()=>{});
}, 30000);
</script>
</body>
</html>
"#;
