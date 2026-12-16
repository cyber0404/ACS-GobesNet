//! Panel admin sederhana, satu halaman HTML tertanam di binary.
//! Token API diminta sekali lalu disimpan persisten di localStorage peramban;
//! token tidak pernah ditampilkan di UI.

pub const PANEL_HTML: &str = r#"<!DOCTYPE html>
<html lang="id">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ACS Gobes Net</title>
<style>
:root{--bg:#0b1220;--card:#111a2e;--line:#1f2c47;--text:#e8eef8;--muted:#93a4bf;--accent:#2f9e6e;--danger:#e5534b;--warn:#e8a33d}
*{box-sizing:border-box}body{margin:0;font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif;background:var(--bg);color:var(--text)}
header{display:flex;align-items:center;gap:12px;padding:14px 18px;border-bottom:1px solid var(--line);flex-wrap:wrap}
.logo{width:40px;height:40px;border-radius:10px;background:var(--accent);display:flex;align-items:center;justify-content:center;font-weight:800;font-size:20px;color:#fff}
h1{font-size:19px;margin:0}h1 small{display:block;font-size:12px;color:var(--muted);font-weight:400}
.stats{margin-left:auto;display:flex;gap:8px;flex-wrap:wrap}
.chip{background:var(--card);border:1px solid var(--line);border-radius:999px;padding:6px 12px;font-size:13px}
.chip b{color:#fff}.chip.bad b{color:var(--danger)}
main{padding:16px 18px;max-width:1200px;margin:0 auto}
.toolbar{display:flex;gap:8px;margin-bottom:12px;flex-wrap:wrap}
input[type=search]{flex:1;min-width:200px;padding:10px 12px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);font-size:15px}
button{padding:9px 14px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);cursor:pointer;font-size:14px}
button:hover{border-color:var(--accent)}button.primary{background:var(--accent);border-color:var(--accent);color:#fff}
button.danger{border-color:var(--danger);color:var(--danger)}
table{width:100%;border-collapse:collapse;background:var(--card);border:1px solid var(--line);border-radius:12px;overflow:hidden}
th,td{padding:10px 12px;text-align:left;font-size:14px;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--muted);font-weight:600;font-size:12px;text-transform:uppercase;letter-spacing:.04em}
tr:last-child td{border-bottom:none}
.dot{display:inline-block;width:9px;height:9px;border-radius:50%;margin-right:6px}
.on{background:var(--accent)}.off{background:var(--danger)}
.rx-bad{color:var(--danger);font-weight:700}.rx-warn{color:var(--warn)}
.muted{color:var(--muted);font-size:12px}
.detail{background:var(--card);border:1px solid var(--line);border-radius:12px;padding:16px;margin-top:14px;display:none}
.detail h2{margin:0 0 4px;font-size:17px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin:12px 0}
.kv{background:var(--bg);border:1px solid var(--line);border-radius:10px;padding:10px}
.kv span{display:block;color:var(--muted);font-size:12px}.kv b{font-size:15px;word-break:break-all}
.actions{display:flex;gap:8px;flex-wrap:wrap;margin-top:10px}
footer{padding:18px;text-align:center;color:var(--muted);font-size:12px}
footer em{font-size:11px}
@media(max-width:720px){.hide-m{display:none}th,td{padding:8px}}
</style>
</head>
<body>
<header>
  <div class="logo">G</div>
  <h1>ACS Gobes Net<small>Monitoring &amp; remote modem pelanggan</small></h1>
  <div class="stats" id="stats"></div>
</header>
<main>
  <div class="toolbar">
    <input type="search" id="q" placeholder="Cari serial, model, PPPoE, SSID, nama pelanggan..." autocomplete="off">
    <button id="refresh">Muat ulang</button>
    <button id="logout" title="Hapus token tersimpan di peramban ini">Keluar</button>
  </div>
  <table>
    <thead><tr>
      <th>Status</th><th>Modem</th><th class="hide-m">PPPoE</th><th>RX</th>
      <th class="hide-m">SSID</th><th>Perangkat</th><th class="hide-m">Terakhir inform</th><th></th>
    </tr></thead>
    <tbody id="rows"><tr><td colspan="8" class="muted">Memuat...</td></tr></tbody>
  </table>
  <section class="detail" id="detail"></section>
</main>
<footer><em>Created by Cyber 004</em></footer>
<script>
// Token disimpan persisten di localStorage: diminta sekali saja, tetap
// tersimpan sesudah tab/peramban ditutup. Token lama di sessionStorage
// (versi panel sebelumnya) dipindahkan sekali. Token tidak ditampilkan.
let token = localStorage.getItem('acs_token') || sessionStorage.getItem('acs_token') || '';
if(token) localStorage.setItem('acs_token', token);
sessionStorage.removeItem('acs_token');
let tokenPrompt = null;
function askToken(message){
  // Satu prompt bersama untuk semua permintaan yang berjalan paralel,
  // supaya tidak muncul berulang-ulang.
  if(!tokenPrompt){
    tokenPrompt = Promise.resolve().then(() => {
      const v = (prompt(message) || '').trim();
      if(v){ token = v; localStorage.setItem('acs_token', token); }
      return v;
    }).finally(() => { tokenPrompt = null; });
  }
  return tokenPrompt;
}
function clearToken(usedToken){
  // Hanya hapus bila token tersimpan masih yang ditolak server; permintaan
  // paralel lain mungkin sudah menggantinya dengan token baru.
  if(token === usedToken){ token = ''; localStorage.removeItem('acs_token'); }
}
async function api(path, opts){
  opts = opts || {};
  if(!token) await askToken('Masukkan token API ACS (cukup sekali, tersimpan di peramban ini):');
  if(!token) throw new Error('token API belum dimasukkan');
  const send = t => fetch(path, Object.assign({}, opts, {
    headers: Object.assign({'X-Api-Token': t, 'Content-Type':'application/json'}, opts.headers||{})
  }));
  const usedToken = token;
  let r = await send(usedToken);
  if(r.status === 401){
    clearToken(usedToken);
    if(!token) await askToken('Token API salah atau sudah diganti. Masukkan token API ACS yang benar:');
    if(!token) throw new Error('token API belum dimasukkan');
    r = await send(token);
    if(r.status === 401){ clearToken(token); throw new Error('token API salah'); }
  }
  if(!r.ok) throw new Error('HTTP ' + r.status);
  return r.json();
}
const esc = s => String(s ?? '-').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
const fmtTime = t => t ? new Date(t*1000).toLocaleString('id-ID') : '-';
const fmtRx = v => v===null||v===undefined ? '-' :
  `<span class="${v<=-28?'rx-bad':v<=-25?'rx-warn':''}">${Number(v).toFixed(1)} dBm</span>`;
async function load(){
  try{
    const [stats, devices] = await Promise.all([
      api('/api/stats'),
      api('/api/devices?q=' + encodeURIComponent(document.getElementById('q').value.trim()))
    ]);
    document.getElementById('stats').innerHTML =
      `<span class="chip">Total <b>${stats.total}</b></span>
       <span class="chip">Online <b>${stats.online}</b></span>
       <span class="chip">Offline <b>${stats.offline}</b></span>
       <span class="chip bad">RX kritis <b>${stats.rx_critical}</b></span>`;
    const rows = document.getElementById('rows');
    if(!devices.length){ rows.innerHTML = '<tr><td colspan="8" class="muted">Belum ada modem yang inform ke ACS ini.</td></tr>'; return; }
    rows.innerHTML = devices.map(d => `<tr>
      <td><span class="dot ${d.online?'on':'off'}"></span>${d.online?'Online':'Offline'}</td>
      <td><b>${esc(d.name || d.product_class || '-')}</b><div class="muted">${esc(d.serial)} · ${esc(d.product_class)}</div></td>
      <td class="hide-m">${esc(d.pppoe_username)}<div class="muted">${esc(d.pppoe_status)}</div></td>
      <td>${fmtRx(d.rx_power)}</td>
      <td class="hide-m">${esc(d.ssid_24)}</td>
      <td>${d.wifi_clients_total ?? 0}</td>
      <td class="hide-m">${fmtTime(d.last_inform)}</td>
      <td><button onclick="showDetail('${esc(d.serial)}')">Detail</button></td>
    </tr>`).join('');
  }catch(e){
    document.getElementById('rows').innerHTML = '<tr><td colspan="8" class="muted">Gagal memuat: ' + esc(e.message) + '</td></tr>';
  }
}
async function showDetail(serial){
  const d = await api('/api/devices/' + encodeURIComponent(serial));
  const el = document.getElementById('detail');
  el.style.display = 'block';
  const kv = (k,v) => `<div class="kv"><span>${k}</span><b>${esc(v ?? '-')}</b></div>`;
  el.innerHTML = `<h2>${esc(d.name || d.product_class)} <span class="muted">${esc(d.serial)}</span></h2>
    <div class="muted">${d.online?'Online':'Offline'} · terakhir inform ${fmtTime(d.last_inform)} · profil ${esc(d.profile)}</div>
    <div class="grid">
      ${kv('RX optik', d.rx_power===null?null:Number(d.rx_power).toFixed(1)+' dBm')}
      ${kv('TX optik', d.tx_power===null?null:Number(d.tx_power).toFixed(1)+' dBm')}
      ${kv('Suhu', d.temperature===null?null:Number(d.temperature).toFixed(1)+' °C')}
      ${kv('PPPoE', d.pppoe_username)}${kv('Status PPPoE', d.pppoe_status)}
      ${kv('WAN IP', d.wan_ip)}${kv('SSID 2,4 GHz', d.ssid_24)}${kv('SSID 5 GHz', d.ssid_5)}
      ${kv('Firmware', d.firmware)}${kv('Uptime (detik)', d.uptime_sec)}
      ${kv('MAC', d.mac_address)}${kv('VLAN', d.vlan_id)}${kv('Mode PON', d.pon_mode)}
      ${kv('Perangkat WiFi terhubung', d.wifi_clients_total)}
      ${(d.wifi_associations||[]).map(a=>kv('Asosiasi SSID '+a.wlan_index, a.count)).join('')}
    </div>
    ${(d.connected_devices||[]).length ? `<div class="muted">Perangkat terhubung (jalur AssociatedDevice/Hosts, belum terbukti di modem asli):</div>
    <table><thead><tr><th>Hostname</th><th>MAC</th><th>IP</th><th>Jalur</th></tr></thead><tbody>
    ${d.connected_devices.map(c=>`<tr><td>${esc(c.hostname||'-')}</td><td>${esc(c.mac||'-')}</td><td>${esc(c.ip||'-')}</td><td>${esc(c.interface||'-')}${c.ssid_index?' SSID '+c.ssid_index:''}</td></tr>`).join('')}
    </tbody></table>` : '<p class="muted">Daftar perangkat per hostname/MAC/IP belum terbukti dari modem ini; yang tercatat jumlah asosiasi WiFi per SSID.</p>'}
    <div class="actions">
      <button class="primary" onclick="task('${esc(d.serial)}','summon')">Summon / refresh</button>
      <button onclick="setSsid('${esc(d.serial)}')">Ganti SSID</button>
      <button onclick="setWifiPass('${esc(d.serial)}')">Ganti sandi WiFi</button>
      <button class="danger" onclick="if(confirm('Reboot modem ${esc(d.serial)} sekarang?')) task('${esc(d.serial)}','reboot')">Reboot modem</button>
    </div>
    <p class="muted">Tugas dikirim saat modem membuka sesi CWMP berikutnya (inform berkala atau connection request).</p>`;
  el.scrollIntoView({behavior:'smooth'});
}
async function task(serial, kind, extra){
  const body = Object.assign({kind}, extra||{});
  const r = await api('/api/devices/' + encodeURIComponent(serial) + '/tasks', {method:'POST', body: JSON.stringify(body)});
  alert('Tugas #' + r.task_id + ' (' + kind + ') masuk antrean.');
  load();
}
function setSsid(serial){ const v = prompt('SSID 2,4 GHz baru:'); if(v) task(serial,'set_ssid',{ssid:v}); }
function setWifiPass(serial){ const v = prompt('Sandi WiFi baru (min. 8 karakter):'); if(v) task(serial,'set_wifi_password',{password:v}); }
let timer;
document.getElementById('q').addEventListener('input', () => { clearTimeout(timer); timer = setTimeout(load, 250); });
document.getElementById('refresh').addEventListener('click', load);
document.getElementById('logout').addEventListener('click', () => {
  token = '';
  localStorage.removeItem('acs_token');
  sessionStorage.removeItem('acs_token');
  document.getElementById('stats').innerHTML = '';
  document.getElementById('detail').style.display = 'none';
  load();
});
load();
setInterval(load, 30000);
</script>
</body>
</html>
"#;
