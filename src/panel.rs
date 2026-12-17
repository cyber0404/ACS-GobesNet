//! Panel admin sederhana, satu halaman HTML tertanam di binary.
//! Masuk lewat layar login username + password (sesi cookie HttpOnly
//! dari server). Token API hanya untuk Billing di belakang layar,
//! tidak pernah diminta ke manusia dan tidak ditampilkan di UI.

pub fn panel_html() -> String {
    // Panel+logo dibangun sekali, bukan tiap request (CPU STB).
    static CACHE: std::sync::OnceLock<String> = std::sync::OnceLock::new();
    CACHE.get_or_init(|| PANEL_TEMPLATE.replace("{{LOGO}}", crate::logo::LOGO_DATA_URI)).clone()
}

const PANEL_TEMPLATE: &str = r#"<!DOCTYPE html>
<html lang="id">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>ACS Gobes Net</title>
<link rel="icon" type="image/png" href="{{LOGO}}">
<style>
:root{--bg:#070d1a;--bg2:#0a1428;--card:#0e1a30;--card2:#12233f;--line:#1d3050;--text:#e9f1fc;--muted:#93a7c4;--accent:#12b5e5;--accent2:#0e8fd6;--green:#2fbf71;--danger:#f0564f;--warn:#f0a13c;--violet:#9b6df0}
html[data-theme=light]{--bg:#eef3f9;--bg2:#e2ebf6;--card:#ffffff;--card2:#f4f8fc;--line:#d3deeb;--text:#14263f;--muted:#5d718c}
*{box-sizing:border-box}body{margin:0;font-family:system-ui,-apple-system,Segoe UI,Roboto,sans-serif;background:radial-gradient(1100px 520px at 78% -10%,rgba(18,181,229,.20),transparent 60%),linear-gradient(180deg,var(--bg2),var(--bg));color:var(--text);min-height:100vh}
button{padding:9px 14px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);cursor:pointer;font-size:14px}
button:hover{border-color:var(--accent)}button.primary{background:linear-gradient(90deg,var(--accent2),var(--accent));border-color:transparent;color:#fff;font-weight:600}
button.danger{border-color:var(--danger);color:var(--danger)}button.active{background:linear-gradient(90deg,var(--accent2),var(--accent));border-color:transparent;color:#fff}
select,input[type=text],input[type=password],input[type=search]{padding:10px 12px;border-radius:10px;border:1px solid var(--line);background:var(--card);color:var(--text);font-size:14px}
.brand-logo{background-color:#0b1220;background-image:url({{LOGO}});background-size:contain;background-repeat:no-repeat;background-position:center;border-radius:10px}
#app{display:none}
.shell{display:flex;min-height:100vh}
.sidebar{width:236px;flex:none;background:linear-gradient(180deg,rgba(10,22,42,.96),rgba(7,13,26,.96));border-right:1px solid var(--line);padding:16px 12px;display:flex;flex-direction:column;gap:4px;position:sticky;top:0;height:100vh;overflow:auto}
html[data-theme=light] .sidebar{background:#fff}
.side-brand{display:flex;flex-direction:column;align-items:flex-start;gap:6px;padding:2px 6px 14px;border-bottom:1px solid var(--line);margin-bottom:10px}
.side-brand .brand-logo{width:168px;max-width:100%;height:52px;flex:none;background-position:left center}
.side-brand b{font-size:15px;display:block}.side-brand span{font-size:11px;color:var(--muted)}
.nav-group{font-size:10.5px;letter-spacing:.14em;color:var(--muted);margin:14px 8px 5px;text-transform:uppercase}
.nav-item{display:flex;align-items:center;gap:10px;width:100%;text-align:left;border:none;background:transparent;padding:10px 12px;border-radius:10px;font-size:14px}
.nav-item:hover{background:var(--card2)}.nav-item.active{background:linear-gradient(90deg,var(--accent2),var(--accent));color:#fff;font-weight:600}
.nav-item .ic{width:18px;text-align:center;flex:none}
.side-foot{margin-top:auto;border:1px solid var(--line);border-radius:12px;padding:10px 12px;font-size:12px;color:var(--muted);background:var(--card)}
.side-foot b{color:var(--text)}
.content{flex:1;min-width:0}
.topbar{display:flex;align-items:center;gap:10px;padding:12px 20px;border-bottom:1px solid var(--line);flex-wrap:wrap;position:sticky;top:0;background:color-mix(in srgb,var(--bg) 86%,transparent);backdrop-filter:blur(8px);z-index:20}
.topbar input[type=search]{flex:1;min-width:200px;max-width:560px;border-radius:12px}
.chip{background:var(--card);border:1px solid var(--line);border-radius:999px;padding:6px 12px;font-size:13px}
.chip b{color:var(--text)}.chip.bad b{color:var(--danger)}
main{padding:18px 20px;max-width:min(1600px,96vw);margin:0 auto;width:100%}
.hero{background:linear-gradient(100deg,#0d2b4d,#0a4a73 55%,#0e7fa8);border:1px solid var(--line);border-radius:16px;padding:22px 24px;margin-bottom:16px;color:#eaf6ff}
html[data-theme=light] .hero{background:linear-gradient(100deg,#dceefb,#c4e4f7);color:#0d2b4d}
.hero h1{margin:0;font-size:26px}.hero h1 em{font-style:normal;color:var(--accent)}
.hero p{margin:6px 0 0;color:inherit;opacity:.82;font-size:14px}
.cards{display:grid;grid-template-columns:repeat(auto-fit,minmax(220px,1fr));gap:14px;margin-bottom:14px}
.stat-card{background:var(--card);border:1px solid var(--line);border-radius:16px;padding:16px 18px}
.stat-card .lbl{font-size:11px;letter-spacing:.1em;color:var(--muted);text-transform:uppercase}
.stat-card .num{font-size:34px;font-weight:800;margin:4px 0}
.stat-card .sub{font-size:12.5px;color:var(--muted)}
.stat-card .sub .g{color:var(--green)}.stat-card .sub .r{color:var(--danger)}.stat-card .sub .w{color:var(--warn)}
.dash-grid{display:grid;grid-template-columns:2fr 1fr 1fr;gap:14px;margin-bottom:14px}
.panel-card{background:var(--card);border:1px solid var(--line);border-radius:16px;padding:16px 18px;min-width:0}
.panel-card h3{margin:0 0 4px;font-size:15.5px}.panel-card .muted{margin-bottom:8px}
.donut-wrap{display:flex;align-items:center;gap:16px;flex-wrap:wrap}
.legend{font-size:13px;line-height:1.9}.legend i{display:inline-block;width:10px;height:10px;border-radius:3px;margin-right:7px}
.alarm-row{display:flex;gap:10px;align-items:center;padding:9px 0;border-bottom:1px solid var(--line);font-size:13.5px}
.alarm-row:last-child{border-bottom:none}
.sev{font-size:10.5px;font-weight:700;letter-spacing:.06em;padding:3px 8px;border-radius:999px;text-transform:uppercase;flex:none}
.sev.critical{background:rgba(240,86,79,.16);color:var(--danger)}.sev.major{background:rgba(240,161,60,.16);color:var(--warn)}.sev.warning{background:rgba(240,161,60,.12);color:var(--warn)}
.inv-row{display:flex;justify-content:space-between;gap:8px;padding:9px 0;border-bottom:1px solid var(--line);font-size:13.5px}
.inv-row:last-child{border-bottom:none}
.badge{font-size:11px;padding:3px 9px;border-radius:999px;border:1px solid var(--line)}
.badge.up{color:var(--green);border-color:var(--green)}
.banner{background:#4a2b12;border:1px solid var(--warn);color:#ffd9a0;border-radius:12px;padding:12px 14px;margin-bottom:12px;display:none}
html[data-theme=light] .banner{background:#fff3df;color:#7a4a00}
.toolbar{display:flex;gap:8px;margin-bottom:12px;flex-wrap:wrap}
.filters{display:flex;gap:6px;flex-wrap:wrap;margin-bottom:12px;align-items:center}
.editgrid{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:8px;margin:10px 0}
.editgrid label{font-size:12px;color:var(--muted);display:block}.editgrid input{width:100%;margin-top:4px}
.tablewrap{overflow-x:auto;border-radius:16px;border:1px solid var(--line);background:var(--card)}
table{width:100%;border-collapse:collapse;background:var(--card)}
th,td{padding:10px 12px;text-align:left;font-size:14px;border-bottom:1px solid var(--line);vertical-align:top}
th{color:var(--muted);font-weight:600;font-size:11.5px;text-transform:uppercase;letter-spacing:.05em}
tr:last-child td{border-bottom:none}
.dot{display:inline-block;width:9px;height:9px;border-radius:50%;margin-right:6px}
.on{background:var(--green)}.off{background:var(--danger)}
.rx-pill{display:inline-block;padding:3px 10px;border-radius:999px;font-weight:700;font-size:13px;background:rgba(47,191,113,.14);color:var(--green)}
.rx-pill.warn{background:rgba(240,161,60,.16);color:var(--warn)}.rx-pill.bad{background:rgba(240,86,79,.16);color:var(--danger)}
.rx-good{color:var(--green);font-weight:700}.rx-bad{color:var(--danger);font-weight:700}.rx-warn{color:var(--warn);font-weight:700}
.ssid-line{font-size:13px}.ssid-line .muted{font-size:11px}
.muted{color:var(--muted);font-size:12px}
.detail{background:var(--card);border:1px solid var(--line);border-radius:16px;padding:18px;margin-top:14px;display:none}
.detail h2{margin:0 0 4px;font-size:17px}
.grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(180px,1fr));gap:10px;margin:12px 0}
.kv{background:var(--bg);border:1px solid var(--line);border-radius:12px;padding:10px}
.kv span{display:block;color:var(--muted);font-size:12px}.kv b{font-size:15px;word-break:break-all}
.actions{display:flex;gap:8px;flex-wrap:wrap;margin-top:10px}
.view{display:none}.view.active{display:block}
.page-head{display:flex;align-items:center;gap:12px;flex-wrap:wrap;margin-bottom:14px}
.page-head h2{margin:0;font-size:22px}.page-head p{margin:2px 0 0;color:var(--muted);font-size:13.5px}
.page-head .spacer{flex:1}
.login{position:fixed;inset:0;background:radial-gradient(900px 500px at 70% -10%,rgba(18,181,229,.25),transparent 60%),#070d1a;display:none;align-items:center;justify-content:center;padding:18px;z-index:50}
.login.show{display:flex}
.login-card{background:linear-gradient(160deg,#12233f,#0b1830);color:#e8eef8;border:1px solid #24365a;border-radius:18px;padding:36px 34px;width:100%;max-width:460px;text-align:center;box-shadow:0 18px 50px rgba(0,0,0,.45)}
.login-card .brand-logo{margin:0 auto 10px;width:min(320px,100%);height:98px;background-color:transparent;border:none;border-radius:0}
.login-card h1{font-size:22px;margin:0}.login-card p{color:#b8c6dd;font-size:14px;margin:8px 0 18px;line-height:1.5}
.login-card label{display:block;text-align:left;font-size:13px;color:#c9d6ec;margin-bottom:6px}
.tokenrow{display:flex;gap:8px}.tokenrow input{flex:1;min-width:0;padding:12px;border-radius:10px;border:1px solid #2b4066;background:#0b1220;color:#e8eef8;font-size:15px}
.login-error{display:none;background:#4a1712;border:1px solid var(--danger);color:#ffb4ab;border-radius:10px;padding:10px 12px;font-size:14px;margin:12px 0;text-align:left}
.login-card button[type=submit]{width:100%;margin-top:14px;padding:12px;font-size:16px;font-weight:700}
.login-card button[type=submit]:disabled{opacity:.6;cursor:wait}
footer{padding:16px;text-align:center;color:var(--muted);font-size:12px}
footer em,.created-by em{font-style:italic}
.created-by{margin:16px 0 0;font-size:12.5px;color:#c9d6ec}
.overlay{position:fixed;inset:0;background:rgba(3,8,18,.62);display:none;z-index:44}
.overlay.show{display:block}
.detail.sheet{position:fixed;z-index:46;left:50%;top:4vh;transform:translateX(-50%);width:min(1100px,96vw);min-height:min(70vh,640px);max-height:92vh;overflow:auto;margin:0;box-shadow:0 22px 60px rgba(0,0,0,.5)}
.detail.sheet .close-x{position:sticky;float:right;top:0;z-index:2}
.detail table{display:block;overflow-x:auto}
.confirm{position:fixed;inset:0;background:rgba(3,8,18,.66);display:none;align-items:center;justify-content:center;z-index:60;padding:16px}
.confirm.show{display:flex}
.confirm-card{background:var(--card);color:var(--text);border:1px solid var(--line);border-radius:16px;padding:22px;width:100%;max-width:440px}
.confirm-card h2{margin:0 0 8px;font-size:18px}.confirm-card p{color:var(--muted);line-height:1.5}
.confirm-card input{width:100%;margin:8px 0}
.confirm-actions{display:flex;gap:8px;justify-content:flex-end;margin-top:16px;flex-wrap:wrap}
td button{white-space:nowrap;margin:2px 0}
.menu-btn{display:none}
.pager{display:flex;gap:8px;align-items:center;flex-wrap:wrap;margin-top:10px}.user-actions{position:sticky;right:0;background:var(--card);white-space:normal;min-width:210px}.user-actions button{margin:2px}.toast{position:fixed;left:50%;transform:translateX(-50%);top:18px;z-index:200;font-weight:700;font-size:15px;text-align:center;background:var(--card);color:var(--text);border:1px solid var(--accent);border-radius:12px;padding:12px 16px;box-shadow:0 14px 40px rgba(0,0,0,.4);display:none;max-width:min(440px,92vw)}
.toast.show{display:block}
input[type=password]{-webkit-text-security:disc}
html[data-theme=light] .kv{background:var(--card2)}html[data-theme=light] .detail.sheet,html[data-theme=light] table{color:var(--text)}
html[data-theme=light] .side-foot{background:var(--card2)}button:disabled{opacity:.45;cursor:not-allowed}
.loading{opacity:.55;pointer-events:none}
.map-svg{width:100%;height:min(62vh,560px);background:linear-gradient(rgba(18,181,229,.05) 1px,transparent 1px),linear-gradient(90deg,rgba(18,181,229,.05) 1px,transparent 1px),var(--bg);background-size:36px 36px;border:1px solid var(--line);border-radius:14px}
.pin{cursor:pointer}.pin text{fill:var(--text);font-size:11px}
.confirm-error{display:none;background:#4a1712;border:1px solid var(--danger);color:#ffb4ab;border-radius:10px;padding:9px 11px;font-size:13px;margin:8px 0;text-align:left}
.tablewrap table{min-width:780px}
@media(max-width:1200px){.dash-grid{grid-template-columns:1fr 1fr}}
@media(max-width:980px){.sidebar{width:202px;padding:12px 8px}.side-brand{flex-direction:row;align-items:center;flex-wrap:wrap}.side-brand .brand-logo{width:92px;height:34px}.topbar{gap:7px;padding:10px 12px}.topbar input[type=search]{order:5;flex:1 1 100%;max-width:none;min-width:0}.topbar .chip{max-width:42vw;overflow:hidden;text-overflow:ellipsis;white-space:nowrap}main{padding:14px 12px}}
@media(max-width:1100px){.hide-m{display:none}th,td{padding:8px 7px;font-size:13px}}
@media(max-width:860px){.sidebar{position:fixed;z-index:45;left:0;top:0;transform:translateX(-100%);transition:transform .2s}.sidebar.open{transform:none;box-shadow:0 0 60px rgba(0,0,0,.5)}.menu-btn{display:inline-block}.dash-grid{grid-template-columns:1fr}}
@media(max-width:640px){main{padding:12px}.topbar{padding:10px 12px}.hero h1{font-size:20px}.stat-card .num{font-size:27px}.filters button{padding:7px 9px;font-size:12px}}
</style>
</head>
<body>
<div class="login" id="loginScreen">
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
<div class="shell">
<aside class="sidebar" id="sidebar">
  <div class="side-brand"><div class="brand-logo" role="img" aria-label="Logo Gobes.Net"></div>
  <div><b>ACS Gobes Net</b><span>TR-069 · Monitoring ONU</span></div></div>
  <div class="nav-group">Ringkasan</div>
  <button class="nav-item active" data-view="dashboard"><span class="ic">▦</span>Dashboard</button>
  <div class="nav-group">Jaringan</div>
  <button class="nav-item" data-view="olt"><span class="ic">▥</span>SmartOLT</button>
  <button class="nav-item" data-view="unconfigured"><span class="ic">?</span>Unconfigured</button>
  <button class="nav-item" data-view="monitoring"><span class="ic">◎</span>Monitoring ONU</button>
  <button class="nav-item" data-view="alarm"><span class="ic">⚠</span>Alarm<span class="chip bad" id="alarmCount" style="margin-left:auto;padding:1px 8px">0</span></button>
  <div class="nav-group">Lapangan</div>
  <button class="nav-item" data-view="peta"><span class="ic">⌖</span>Peta ONU</button>
  <button class="nav-item" data-view="odp"><span class="ic">⑂</span>ODP</button>
  <div class="nav-group">Pantauan</div>
  <button class="nav-item" id="reportBtn"><span class="ic">▤</span>Laporan harian</button>
  <button class="nav-item" id="firmwareBtn"><span class="ic">▧</span>Ringkasan firmware</button>
  <button class="nav-item" id="areaBtn"><span class="ic">⌖</span>Ringkasan per area</button>
  <button class="nav-item" id="historyBtn"><span class="ic">☰</span>Riwayat tugas</button>
  <div class="nav-group">Administrasi</div>
  <button class="nav-item" id="usersBtn" style="display:none"><span class="ic">👥</span>Pengguna</button>
  <button class="nav-item" data-view="audit" id="auditNav" style="display:none"><span class="ic">☷</span>Log Audit</button>
  <button class="nav-item" data-view="pengaturan"><span class="ic">⚙</span>Pengaturan</button>
  <button class="nav-item" id="rxSettingsBtn" style="display:none"><span class="ic">⚙</span>Ambang RX</button>
  <button class="nav-item" id="updateBtn" style="display:none"><span class="ic">⬆</span>Update</button>
  <button class="nav-item" id="exportCsv"><span class="ic">⬇</span>Export CSV</button>
  <button class="nav-item" id="backupDb"><span class="ic">⛁</span>Unduh backup DB</button>
  <div class="nav-group">Bantuan</div>
  <button class="nav-item" data-view="panduan"><span class="ic">▤</span>Panduan</button>
  <div class="side-foot"><b>Sistem</b><br>ACS Gobes Net · TR-069<br><span id="sideStats">Memuat…</span><br><em>Created by Cyber004</em></div>
</aside>
<div class="content">
<header class="topbar">
  <button class="menu-btn" id="menuBtn" title="Menu">☰</button>
  <input type="search" id="q" placeholder="Cari serial, PPPoE, SSID, nama pelanggan..." autocomplete="off">
  <button id="refresh">Muat ulang</button>
  <button id="themeBtn" title="Mode terang/gelap">◐ Terang/Gelap</button>
  <span class="chip" id="meChip" style="display:none"></span>
  <button id="logout" title="Keluar dari sesi panel">Keluar</button>
</header>
<main>
  <div class="banner" id="clusterBanner"></div>
  <section class="view active" id="view-dashboard">
    <div class="hero"><h1>Platform Manajemen &amp; Monitoring <em>OLT &amp; ONU Gobes Net</em></h1>
    <p>Monitor dan kelola perangkat OLT dan ONU secara terpusat.</p></div>
    <div class="cards" id="stats"></div>
    <div class="dash-grid">
      <div class="panel-card"><h3>Tren Inform Modem (24 jam)</h3><div class="muted">Modem berbeda yang inform per jam (log inform asli, bukan inform terakhir)</div><div id="trendChart"></div></div>
      <div class="panel-card"><h3>Status ONU</h3><div class="muted">Online RX normal / online perhatian RX / offline (jumlah = total ONU)</div><div id="donutChart"></div></div>
      <div class="panel-card"><h3>Inventory Model ONU</h3><div class="muted">Jumlah modem per model (total = total ONU)</div><div id="inventoryList"></div></div>
    </div>
    <div class="dash-grid">
      <div class="panel-card"><h3>Alarm Terbaru</h3><div class="muted">RX kritis, RX perhatian, offline lama</div><div id="alarmList"></div></div>
      <div class="panel-card"><h3>Aksi Cepat</h3><div class="muted">Summon massal &amp; pantau</div>
        <div class="actions"><button class="primary" id="summonIncomplete">Summon semua belum lengkap</button>
        <button data-goto="monitoring">Monitoring ONU</button><button data-goto="alarm">Lihat Alarm</button></div></div>
      <div class="panel-card"><h3>Sistem STB &amp; OLT</h3><div class="muted">Data asli server ACS dan OLT HSGQ (SNMP)</div><div id="systemCard"></div></div>
      <div class="panel-card"><h3>Distribusi RX</h3><div class="muted">Kualitas redaman modem terbaca</div><div id="rxDist"></div></div>
    </div>
  </section>
  <section class="view" id="view-monitoring">
    <div class="page-head"><div><h2>Monitoring ONU</h2><p>Seluruh modem TR-069: RX dB, PPPoE, 4 SSID rumahan + voucher, device terhubung.</p></div>
    <div class="spacer"></div><span class="muted" id="autoNote">Refresh otomatis tiap 30 detik</span></div>
    <div class="filters" id="filters">
      <button data-filter="semua" class="active">Semua</button>
      <button data-filter="online">Online</button>
      <button data-filter="offline">Offline</button>
      <button data-filter="rx">RX Kritis</button>
      <button data-filter="warning" id="warningFilter">Warning RX</button><button data-filter="attention" id="attentionFilter">Perhatian RX ≤ -27 dB</button>
      <button data-filter="incomplete">Belum Lengkap</button><button data-filter="rxunknown">RX Belum Terbaca</button><button data-filter="rxgood">RX Baik</button>
      <select id="sort" title="Urutan daftar">
        <option value="inform">Urut: terakhir inform</option>
        <option value="rx">Urut: RX terburuk di atas</option>
        <option value="nama">Urut: nama pelanggan</option>
      </select>
    </div>
    <div class="tablewrap"><table>
      <thead><tr><th>Status</th><th>Modem</th><th>PPPoE</th><th>RX</th>
      <th>Semua SSID</th><th>Device terhubung</th><th class="hide-m">Terakhir inform</th><th>Aksi</th></tr></thead>
      <tbody id="rows"><tr><td colspan="8" class="muted">Memuat...</td></tr></tbody>
    </table></div>
    <div class="filters" style="margin-top:10px"><button id="monPrev">‹ Sebelumnya</button>
    <span class="muted" id="monCount">Memuat…</span><button id="monNext">Berikutnya ›</button></div>
  </section>
  <section class="view" id="view-alarm">
    <div class="page-head"><div><h2>Alarm</h2><p>RX kritis/perhatian dan modem offline lama, dari data ACS asli.</p></div></div>
    <div class="cards" id="alarmCards"></div>
    <div class="panel-card"><h3>Alarm Aktif</h3><div class="filters"><input type="search" id="alarmQ" placeholder="Cari alarm, serial, PPPoE..."><select id="alarmSev"><option value="semua">Semua severity</option><option value="critical">Critical</option><option value="major">Major</option><option value="warning">Warning</option></select></div><div id="alarmFull"></div><div class="pager"><button id="alarmPrev">‹ Sebelumnya</button><span class="muted" id="alarmCountText"></span><button id="alarmNext">Berikutnya ›</button></div></div>
  </section>

  <section class="view" id="view-olt">
    <div class="page-head"><div><h2>SmartOLT</h2><p>Tambah, edit, hapus device OLT dan status SNMP asli.</p></div>
    <div class="spacer"></div><button onclick="testOlt()">Test SNMP</button><button onclick="syncOlt()">⟳ Sinkron sekarang</button><button onclick="location.href='/api/olt-devices/export.csv'">Export ONU CSV</button><button onclick="location.href='/api/olt-devices/backup'">Backup SmartOLT</button><button class="primary" onclick="oltForm()">+ Tambah Device OLT</button></div>
    <div class="panel-card"><h3>Inventory OLT</h3><div id="oltList"></div></div>
    <div class="panel-card"><h3>Alarm OLT / LOS</h3><div id="oltAlarms"></div></div>
    <div class="dash-grid"><div class="panel-card"><h3>Detail OLT &amp; Status Port</h3><div id="oltCard"></div></div>
    <div class="panel-card"><h3>Optical / SFP (Redaman &amp; Suhu)</h3><div id="oltOptical"></div></div></div>
    <div class="panel-card"><h3>Kapasitas per PON</h3><div id="oltCapacity"></div></div>
    <div class="panel-card"><h3>Interface PON / Uplink</h3><div id="oltInterfaces"></div></div>
    <div class="panel-card"><h3>Trafik &amp; Histori (grafik)</h3><div id="oltTraffic"></div></div>
    <div class="panel-card"><h3>Laporan OLT 24 Jam</h3><div id="oltReport"></div></div>
    <div class="panel-card"><h3>ONU Terdaftar per PON</h3><div class="muted">Sinkron SNMP OLT: PON otomatis mengikuti OLT (4 PON / 8 PON). Jarak OLT dari SNMP, jarak ODP dari koordinat ONU-ODP.</div>
    <div class="filters"><input type="search" id="oltOnuQ" placeholder="Cari ONU, serial, MAC, pelanggan, PPPoE, ODP..." oninput="oltOnuQuery=this.value;renderOltInventory()"><select id="oltOnuStatus" onchange="oltOnuStatus=this.value;renderOltInventory()"><option value="">Semua status</option><option value="online">Online</option><option value="offline">Offline/LOS</option><option value="unregistered">Belum terdaftar</option></select></div>
    <div id="oltInventory"></div></div>
    <div class="panel-card"><h3>ONU Belum Terdaftar di ACS</h3><div id="oltUnregistered"></div></div>
    <div class="panel-card"><h3>Sistem STB ACS</h3><div id="oltSystem"></div></div>
  </section>
  <section class="view" id="view-unconfigured">
    <div class="page-head"><div><h2>Unconfigured</h2><p>Definisi: data modem belum lengkap ATAU belum dipasangkan ID pelanggan Billing (pairing). Belum pairing bukan berarti modem rusak; satu modem bisa masuk dua sebab, total dihitung sekali.</p></div></div>
    <div class="cards" id="unconfCards"></div><div class="panel-card"><div class="filters"><input type="search" id="unconfQ" placeholder="Cari serial, nama, model, PPPoE..."><select id="unconfReason"><option value="semua">Semua sebab</option><option value="incomplete">Data belum lengkap</option><option value="billing">Belum dipasangkan ID Billing</option><option value="both">Dua-duanya</option></select></div>
    <div class="filters" id="unconfActions" style="align-items:center">
      <button id="unconfMarkPage">Tandai halaman ini</button>
      <button id="unconfMarkAll">Tandai semua hasil filter</button>
      <button id="unconfClearMark">Batalkan tanda</button>
      <button class="danger" id="unconfDeleteMarked">Hapus yang ditandai (0)</button>
      <button class="danger" id="unconfDeleteAll">Hapus semua Unconfigured</button>
      <span class="muted">Hapus hanya data di ACS ini (diarsipkan 30 hari, pulih otomatis bila modem inform lagi). Modem online data lengkap tidak ikut terhapus. Modem tidak direset/tidak dihapus.</span>
    </div>
    <div id="unconfList"></div><div class="pager"><button id="unconfPrev">‹ Sebelumnya</button><span class="muted" id="unconfCount"></span><button id="unconfNext">Berikutnya ›</button></div></div>
  </section>
  <section class="view" id="view-peta">
    <div class="page-head"><div><h2>Peta ONU &amp; ODP</h2><p>Pin dari koordinat yang benar-benar tersimpan. Modem tanpa koordinat tidak dikarang posisinya.</p></div>
    <div class="spacer"></div>
    <select id="mapFilter"><option value="semua">Semua status</option><option value="online">Online</option>
    <option value="offline">Offline</option><option value="rx">RX perhatian/kritis</option></select></div>
    <div class="panel-card"><div id="mapBox"></div><div id="mapPopup" class="muted" style="margin-top:8px">Klik pin untuk ringkasan modem/ODP.</div></div>
    <div class="panel-card" style="margin-top:14px"><h3>Belum Dipetakan</h3>
    <div class="muted">Isi latitude/longitude + ODP lewat Detail modem.</div><div class="filters"><input type="search" id="mapQ" placeholder="Cari modem belum dipetakan..."></div><div id="unmappedList"></div><div class="pager"><button id="mapPrev">‹ Sebelumnya</button><span class="muted" id="mapCount"></span><button id="mapNext">Berikutnya ›</button></div></div>
  </section>
  <section class="view" id="view-odp">
    <div class="page-head"><div><h2>ODP</h2><p>Splitter/ODP, koordinat, dan modem yang terhubung.</p></div></div>
    <div class="cards" id="odpCards"></div>
    <div class="panel-card"><div id="odpList"></div>
    <h3>Tambah / ubah ODP (admin)</h3>
    <div class="editgrid">
      <div><label>Nama ODP</label><input type="text" id="odpName" placeholder="mis. ODP-MDM-01"></div>
      <div><label>Jumlah port</label><select id="odpPorts">
        <option value="">Pilih jumlah port…</option>
        <option value="4">4 port</option><option value="8">8 port</option>
        <option value="12">12 port</option><option value="16">16 port</option>
        <option value="24">24 port</option><option value="32">32 port</option>
        <option value="48">48 port</option><option value="64">64 port</option>
      </select></div>
      <div><label>Port lain (isi bila tidak ada di pilihan)</label><input type="number" id="odpPortsCustom" min="1" max="256" placeholder="mis. 6"></div>
      <div><label>Latitude</label><input type="text" id="odpLat" placeholder="-7.123456"></div>
      <div><label>Longitude</label><input type="text" id="odpLng" placeholder="109.123456"></div>
      <div><label>Area/tag</label><input type="text" id="odpTag" placeholder="mis. RT015"></div>
    </div>
    <button class="primary" id="odpSave">Simpan ODP</button></div>
  </section>
  <section class="view" id="view-audit">
    <div class="page-head"><div><h2>Log Audit</h2><p>Aktivitas panel, tugas, dan perubahan data.</p></div></div>
    <div class="panel-card"><div class="filters"><input type="search" id="auditQ" placeholder="Cari pengguna, aksi, serial..."><select id="auditKind"><option value="tanpa_fault">Tanpa fault (anti-spam)</option><option value="semua">Semua</option><option value="fault">Fault saja</option></select></div><div id="auditList"></div><div class="pager"><button id="auditPrev">‹ Sebelumnya</button><span class="muted" id="auditCount"></span><button id="auditNext">Berikutnya ›</button></div></div>
  </section>
  <section class="view" id="view-pengaturan">
    <div class="page-head"><div><h2>Pengaturan</h2><p>Ambang RX, tema, OLT SNMP, dan update.</p></div></div>
    <div class="panel-card"><div id="settingsBox"></div>
    <div class="actions"><button id="settingsRx">Atur ambang RX</button><button id="settingsRetention">Retensi &amp; pruning DB</button><button id="settingsPrune">Pruning sekarang</button><button id="settingsTheme">Mode terang/gelap</button><button id="settingsUsers">Pengguna</button><button id="settingsUpdate">Update</button><button id="settingsBackup">Backup DB</button></div>
    <p class="muted">OLT: tambah device + community SNMP lewat menu
    SmartOLT. Jumlah PON dan ONU per port terbaca otomatis.</p>
    <div class="actions"><button id="settingsChangePass">Ganti password saya</button>
    <button id="settingsUpdateStatus">Lihat status update</button></div></div>
  </section>
  <section class="view" id="view-panduan">
    <div class="page-head"><div><h2>Panduan</h2><p>Cara memakai ACS Gobes Net.</p></div></div>
    <div class="panel-card">
    <p><b>Dashboard</b> ringkasan total/online/RX/alarm. <b>Monitoring ONU</b>
    daftar modem: RX dB, PPPoE, semua SSID rumahan+voucher,
    device terhubung, Summon/Detail/Reboot/ganti SSID &amp; sandi WiFi.</p>
    <p><b>Peta ONU</b> pin modem/ODP dari koordinat tersimpan; isi
    latitude/longitude/ODP di Detail modem dan menu ODP.
    <b>Alarm</b> RX kritis/perhatian, offline lama, fault tugas.</p>
    <p><b>SmartOLT</b> tambah device OLT + community SNMP, klik
    Test SNMP lalu Sinkron. PON otomatis 4/8, kapasitas per PON,
    ONU per PON, alarm LOS, interface uplink, suhu SFP, trafik dan
    histori, laporan 24 jam, ONU belum terdaftar, export CSV dan
    backup konfigurasi (community tidak ikut backup). Jarak ONU-OLT
    dari SNMP; jarak ONU-ODP dihitung dari koordinat ONU dan ODP
    (isi latitude/longitude keduanya, kosong = belum terbaca).</p>
    <p><b>Pengguna</b> admin membuat akun teknisi (lihat, summon, reboot,
    ganti WiFi) dan viewer (hanya lihat), bisa dibatasi area/tag.
    <b>Billing</b> membaca ACS lewat NBI port 7557.</p>
    <p class="muted">Created by Cyber004</p></div>
  </section>
  <section class="detail" id="users" style="display:none"></section>
  <section class="detail" id="history" style="display:none"></section>
  <section class="detail" id="firmware" style="display:none"></section>
  <section class="detail" id="report" style="display:none"></section>
  <section class="detail" id="updateSheet" style="display:none"></section>
  <section class="detail" id="detail"></section>
</main>
<footer>ACS Gobes Net · <em>Created by Cyber004</em></footer>
</div>
</div>
</div>
<div class="overlay" id="overlay"></div><div class="toast" id="toast" role="status" aria-live="polite"></div>
<div class="confirm" id="confirmBox" role="dialog" aria-modal="true"><div class="confirm-card">
<h2 id="confirmTitle">Konfirmasi</h2><p id="confirmText"></p>
<input type="text" id="confirmInput" style="display:none" autocomplete="off"><div class="confirm-error" id="confirmError"></div>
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
  document.getElementById('auditNav').style.display = admin ? '' : 'none';
  document.getElementById('rxSettingsBtn').style.display = admin ? '' : 'none';
  document.getElementById('updateBtn').style.display = admin ? '' : 'none';
  document.getElementById('exportCsv').style.display = admin ? '' : 'none';
  document.getElementById('backupDb').style.display = admin ? '' : 'none';
  document.getElementById('summonIncomplete').style.display = viewer ? 'none' : '';
  for(const id of ['settingsRx','settingsRetention','settingsPrune','settingsUsers','settingsUpdate','settingsBackup','odpSave']){
    const el=document.getElementById(id); if(el) el.style.display = admin ? '' : 'none';
  }
  document.querySelectorAll('#view-olt .page-head button').forEach(b=>{
    b.style.display = admin ? '' : 'none'; });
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
    const ctl = typeof AbortController!=='undefined' ? new AbortController() : null;
    const to = setTimeout(()=>{ if(ctl) ctl.abort(); }, 20000);
    const r = await fetch('/api/login', {method:'POST', signal: ctl?ctl.signal:undefined,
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
    const ctl = typeof AbortController!=='undefined' ? new AbortController() : null;
    const to = setTimeout(()=>{ if(ctl) ctl.abort(); }, 20000);
    const r = await fetch('/api/change-password', {method:'POST', signal: ctl?ctl.signal:undefined,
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
const sleep=ms=>new Promise(r=>setTimeout(r,ms));
async function fetchWithAuth(path, opts){
  opts = opts || {};
  await ensureLogin();
  const send = () => {
    const ctl = typeof AbortController!=='undefined' ? new AbortController() : null;
    const to = setTimeout(()=>{ if(ctl) ctl.abort(); }, opts.timeoutMs||20000);
    const p = fetch(path, Object.assign({}, opts, {signal: ctl?ctl.signal:undefined,
      headers: Object.assign({'Content-Type':'application/json'}, opts.headers||{})
    }));
    if(p && p.finally) p.finally(()=>clearTimeout(to)); else clearTimeout(to);
    return p;
  };
  // Restart service/update: retry otomatis hanya GET: POST non-idempoten (reboot, ganti
  // sandi, buat pengguna) tidak boleh terkirim dua kali.
  const idempotent = !opts.method || opts.method === 'GET';
  let r;
  try{ r = await send(); }
  catch(e){ if(e.name==='AbortError') throw new Error('permintaan timeout, coba lagi');
    if(!idempotent) throw e;
    await sleep(2000); r = await send(); }
  if(idempotent && (r.status === 502 || r.status === 503)){ await sleep(2000); r = await send(); }
  if(idempotent && r.status === 401){
    await sleep(2000); r = await send();
  }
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
let toastTimer=null;
function toast(msg){const el=document.getElementById('toast');el.textContent=msg;
 el.classList.add('show');clearTimeout(toastTimer);
 toastTimer=setTimeout(()=>el.classList.remove('show'),8000);}
const esc = s => String(s ?? '-').replace(/[&<>"']/g, c => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
// Untuk argumen string JS di dalam onclick="fn('...')": esc() saja
// tidak cukup, entitas &#39; didekode browser sebelum JS jalan
// sehingga serial/SSID/nama berisi ' memecah handler (XSS).
const escJs = s => String(s ?? '').replace(/\\/g,'\\\\').replace(/'/g,"\\'").replace(/</g,'\\x3c').replace(/"/g,'\\x22').replace(/\n/g,'\\n').replace(/\r/g,'\\r');
let confirmResolve=null, confirmValidate=null;
function askConfirm(text,opts){opts=opts||{};
 document.getElementById('sidebar')?.classList.remove('open');
 if(confirmResolve){const old=confirmResolve;confirmResolve=null;old(null);}
 confirmValidate=opts.validate||null;
 document.getElementById('confirmError').style.display='none';
 document.getElementById('confirmTitle').textContent=opts.title||'Konfirmasi';
 document.getElementById('confirmText').textContent=text;
 const input=document.getElementById('confirmInput');
 input.style.display=opts.input?'':'none';input.type=opts.password?'password':'text';input.autocomplete=opts.password?'new-password':'off';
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
 const v=i.style.display==='none'?true:i.value;
 if(confirmValidate){const msg=confirmValidate(v); if(msg){const e=document.getElementById('confirmError');e.textContent=msg;e.style.display='block';i.focus();return;}}
 closeConfirm(v);});
document.getElementById('confirmInput').addEventListener('keydown',e=>{
 if(e.key==='Enter')document.getElementById('confirmOk').click();});
let sheetStack=[];
function openSheet(el){
  // Mode HP: menu sidebar (z45) wajib tertutup dan sheet di atasnya
  // (z46+), dulu Laporan/firmware/area/riwayat/pengguna terbuka di
  // bawah menu sehingga terhalang dan tidak bisa diklik.
  document.getElementById('sidebar')?.classList.remove('open');
  sheetStack=sheetStack.filter(x=>x!==el); sheetStack.push(el);
  sheetStack.forEach((x,i)=>{x.classList.add('sheet');x.style.display='block';x.style.zIndex=46+i;});
  document.getElementById('overlay').classList.add('show');
  if(!el.querySelector('.close-x')){const b=document.createElement('button');
   b.className='close-x';b.textContent='Tutup ✕';b.addEventListener('click',()=>closeSheet(el));el.prepend(b);}
  el.scrollTop=0;}
if(window.MutationObserver) new MutationObserver(ms=>{for(const m of ms){const el=m.target;
 if(el.classList&&el.classList.contains('sheet')&&!el.querySelector('.close-x')){
  const b=document.createElement('button');b.className='close-x';
  b.textContent='Tutup ✕';b.addEventListener('click',()=>closeSheet(el));el.prepend(b);}}})
 .observe(document.body,{childList:true,subtree:true});
function closeSheet(el){
  el=el||sheetStack[sheetStack.length-1]; if(!el)return;
  sheetStack=sheetStack.filter(x=>x!==el);
  el.style.display='none';el.classList.remove('sheet');el.style.zIndex='';
  if(el.id==='detail')openDetailSerial=null;
  if(el.id==='updateSheet' && typeof updatePollTimer!=='undefined' && updatePollTimer){
    clearInterval(updatePollTimer); updatePollTimer=null; }
  if(!sheetStack.length)document.getElementById('overlay').classList.remove('show');}
function closeSheets(){while(sheetStack.length)closeSheet();}
document.getElementById('overlay').addEventListener('click',()=>closeSheet());
document.addEventListener('keydown',e=>{if(e.key==='Escape'){
  if(document.getElementById('confirmBox').classList.contains('show'))closeConfirm(null);
  else closeSheet();}});
const kindLabel = k => ({summon:'Summon/refresh',get:'Baca data',reboot:'Reboot',factory_reset:'Reset pabrik',set:'Ubah parameter',set_ssid:'Ganti nama WiFi',set_wifi_password:'Ganti sandi WiFi',set_pppoe:'Ganti PPPoE',discover:'Discovery'}[k]||k);
const statusLabel = s => ({pending:'antre',sent:'terkirim',done:'selesai',failed:'gagal'}[s]||s);
const fmtTime = t => t ? new Date(t*1000).toLocaleString('id-ID') : '-';
// Redaman/RX dalam dB, koma desimal Indonesia, hijau baik / kuning
// waspada (<= -25) / merah kritis (<= -28).
const fmtRx = v => v===null||v===undefined || v>=0 || v<-45 ? '-' :
  `<span class="rx-pill ${v<=rxCrit?'bad':v<=rxAtt?'warn':''}">${Number(v).toFixed(1).replace('.',',')} dB</span>`;
const fmtSsids = d => (d.ssids||[]).length
  ? d.ssids.map(x=>`<div class="ssid-line"><span class="muted">${esc(x.label)}:</span> <b>${esc(x.ssid)}</b> <span class="muted">(${x.clients} device · ${x.enabled===false?'nonaktif':x.enabled===true?'aktif':'status belum terbaca'})</span></div>`).join('')
  : esc(d.ssid_24);
let activeFilter = 'semua'; let alarmPage=0,unconfPage=0,mapPage=0,auditPage=0; let lastAlarms=[],lastAudit=[]; const PAGE_PER=25;
function pageSlice(rows,page){const pages=Math.max(1,Math.ceil(rows.length/PAGE_PER));page=Math.min(Math.max(0,page),pages-1);return{rows:rows.slice(page*PAGE_PER,(page+1)*PAGE_PER),page,pages,total:rows.length};}
function pagerText(p){return 'Menampilkan '+(p.total?p.page*PAGE_PER+1:0)+'–'+(p.page*PAGE_PER+p.rows.length)+' dari '+p.total+' · halaman '+(p.page+1)+'/'+p.pages;}
const matchQ=(d,q)=>!q||((q.toLowerCase()==='voucher'||q.toLowerCase()==='voc')&&(d.ssids||[]).some(x=>(x.ssid||'').toLowerCase().includes('vo')))||[d.serial,d.name,d.product_class,d.pppoe_username,d.tag,d.odp,d.ssid_24,d.ssid_5,...(d.ssids||[]).flatMap(x=>[x.ssid,x.label])].join(' ').toLowerCase().includes(q.toLowerCase()); let rxAtt=-27, rxCrit=-28; let monPage=0; const MON_PER=50;
try{document.documentElement.dataset.theme = localStorage.getItem('acs_theme') || 'dark';}catch(e){document.documentElement.dataset.theme='dark';}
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
    activeFilter==='rx' ? (d.rx_power!==null && d.rx_power<=rxCrit) :
    activeFilter==='warning' ? (d.rx_power!==null && d.rx_power<=rxAtt && d.rx_power>rxCrit) :
    activeFilter==='attention' ? (d.rx_power!==null && d.rx_power<=rxAtt) :
    activeFilter==='rxunknown' ? d.rx_power===null||d.rx_power===undefined :
    activeFilter==='rxgood' ? (d.rx_power!==null && d.rx_power>rxAtt) :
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

const VIEW_NAMES=['dashboard','olt','unconfigured','monitoring','alarm','peta','odp','audit','pengaturan','panduan'];
function switchView(name,fromHash){
  if(!VIEW_NAMES.includes(name)) name='dashboard';
  if(name==='audit' && !(me && me.role==='admin')) name='dashboard';
  closeSheets();
  if(name==='alarm'){alarmPage=0;const q=document.getElementById('alarmQ');if(q)q.value='';const sev=document.getElementById('alarmSev');if(sev)sev.value='semua';renderAlarmPage();}
  if(name==='audit'){auditPage=0;const q=document.getElementById('auditQ');if(q)q.value='';const k=document.getElementById('auditKind');if(k)k.value='tanpa_fault';}
  document.querySelectorAll('.view').forEach(v=>v.classList.toggle('active', v.id==='view-'+name));
  document.querySelectorAll('.nav-item[data-view]').forEach(b=>b.classList.toggle('active', b.dataset.view===name));
  document.getElementById('sidebar').classList.remove('open');
  if(!fromHash && location.hash!=='#/'+name) history.replaceState(null,'','#/'+name);
  if(name==='audit') fetchAudit();
}
window.addEventListener('hashchange',()=>switchView((location.hash||'').replace('#/',''),true));
document.querySelectorAll('.nav-item[data-view]').forEach(b=>b.addEventListener('click',()=>switchView(b.dataset.view)));
document.querySelectorAll('[data-goto]').forEach(b=>b.addEventListener('click',()=>switchView(b.dataset.goto)));
document.getElementById('menuBtn').addEventListener('click',()=>
  document.getElementById('sidebar').classList.toggle('open'));
function alarmsOf(devices){
  const out=[];
  devices.forEach(d=>{
    if(d.rx_power!==null && d.rx_power<=rxCrit) out.push({sev:'critical',label:'RX Kritis',d,msg:'Redaman '+Number(d.rx_power).toFixed(1).replace('.',',')+' dB'});
    else if(d.rx_power!==null && d.rx_power<=rxAtt) out.push({sev:'warning',label:'RX Perhatian',d,msg:'Redaman '+Number(d.rx_power).toFixed(1).replace('.',',')+' dB'});
    else if(!d.online && (d.offline_duration_sec||0)>=3600) out.push({sev:'major',label:'ONU offline',d,msg:'Offline '+fmtDur(d.offline_duration_sec)});
  });
  return out.sort((a,b)=>({critical:0,major:1,warning:2}[a.sev]-{critical:0,major:1,warning:2}[b.sev]));
}
const alarmRow = a => `<div class="alarm-row"><span class="sev ${a.sev}">${({critical:'Kritis',major:'Penting',warning:'Perhatian'}[a.sev]||a.sev)}</span>
  <div style="flex:1;min-width:0"><b>${esc(a.label)}</b> · ${esc(a.d.name||a.d.pppoe_username||a.d.product_class||'-')}
  <div class="muted">${esc(a.d.serial)} · ${esc(a.msg)} · inform ${fmtTime(a.d.last_inform)}</div></div>
  <button onclick="showDetail('${escJs(a.d.serial)}')">Detail</button></div>`;
function renderAlarmPage(){
  const q=document.getElementById('alarmQ')?.value.trim()||'';
  const sev=document.getElementById('alarmSev')?.value||'semua';
  const rows=lastAlarms.filter(a=>(sev==='semua'||a.sev===sev)&&matchQ(a.d,q)||(sev==='semua'||a.sev===sev)&&(a.label+' '+a.msg).toLowerCase().includes(q.toLowerCase()));
  const p=pageSlice(rows,alarmPage); alarmPage=p.page;
  document.getElementById('alarmFull').innerHTML=p.rows.map(alarmRow).join('')||'<p class="muted">Tidak ada alarm pada filter ini.</p>';
  document.getElementById('alarmCountText').textContent=pagerText(p);
  document.getElementById('alarmPrev').disabled=p.page<=0;document.getElementById('alarmNext').disabled=p.page>=p.pages-1;}
let unconfSelected=new Set(), unconfFiltered=[];
function unconfIsAdmin(){return me&&me.role==='admin';}
function renderUnconf(devices){
  const all=devices.filter(d=>d.incomplete||!d.billing_customer_id);
  const inc=all.filter(d=>d.incomplete).length,bill=all.filter(d=>!d.billing_customer_id).length,both=all.filter(d=>d.incomplete&&!d.billing_customer_id).length;
  document.getElementById('unconfCards').innerHTML=[['Total Unconfigured',all.length],['Data belum lengkap',inc],['Belum dipasangkan ID Billing',bill],['Dua-duanya',both]].map(([l,v])=>`<div class="stat-card"><div class="lbl">${l}</div><div class="num">${v}</div></div>`).join('');
  const q=document.getElementById('unconfQ')?.value.trim()||'',reason=document.getElementById('unconfReason')?.value||'semua';
  const rows=all.filter(d=>matchQ(d,q)&&(reason==='semua'||(reason==='incomplete'&&d.incomplete)||(reason==='billing'&&!d.billing_customer_id)||(reason==='both'&&d.incomplete&&!d.billing_customer_id)));
  unconfFiltered=rows;
  // Tanda hanya untuk modem yang masih Unconfigured.
  const alive=new Set(all.map(d=>d.serial));
  unconfSelected=new Set([...unconfSelected].filter(x=>alive.has(x)));
  const admin=unconfIsAdmin();
  const act=document.getElementById('unconfActions');
  if(act)act.style.display=admin?'':'none';
  const delBtn=document.getElementById('unconfDeleteMarked');
  if(delBtn){delBtn.textContent='Hapus yang ditandai ('+unconfSelected.size+')';delBtn.disabled=!unconfSelected.size;}
  const allBtn=document.getElementById('unconfDeleteAll');
  if(allBtn)allBtn.disabled=!rows.length;
  const p=pageSlice(rows,unconfPage);unconfPage=p.page;
  document.getElementById('unconfList').innerHTML=p.rows.length?p.rows.map(d=>`<div class="alarm-row">${admin?`<input type="checkbox" aria-label="Tandai ${esc(d.serial)}" ${unconfSelected.has(d.serial)?'checked':''} onchange="toggleUnconfMark('${escJs(d.serial)}',this.checked)">`:''}<span class="dot ${d.online?'on':'off'}"></span><div style="flex:1"><b>${esc(d.name||d.product_class||'-')}</b><div class="muted">${esc(d.serial)} · ${d.incomplete?'data belum lengkap':''}${d.incomplete&&!d.billing_customer_id?' + ':''}${!d.billing_customer_id?'belum dipasangkan ID Billing':''} · inform ${fmtTime(d.last_inform)}</div></div><button onclick="showDetail('${escJs(d.serial)}')">Detail</button>${admin?`<button class="danger" onclick="deleteUnconfOne('${escJs(d.serial)}')">Hapus</button>`:''}</div>`).join(''):'<p class="muted">Tidak ada modem pada filter ini.</p>';
  document.getElementById('unconfCount').textContent=pagerText(p)+(unconfSelected.size?' · ditandai '+unconfSelected.size:'');
  document.getElementById('unconfPrev').disabled=p.page<=0;document.getElementById('unconfNext').disabled=p.page>=p.pages-1;}
function toggleUnconfMark(serial,on){if(on)unconfSelected.add(serial);else unconfSelected.delete(serial);renderUnconf(lastDevices);}
async function deleteUnconfRequest(body,label){
  try{
    const r=await api('/api/unconfigured/delete',{method:'POST',body:JSON.stringify(body)});
    unconfSelected.clear(); unconfPage=0;
    toast(label+': '+r.deleted+' data ACS dihapus. Modem tidak disentuh.');
    await load();
  }catch(e){toast('Gagal hapus: '+e.message);}
}
async function deleteUnconfOne(serial){
  if(!await askConfirm('Hapus data modem '+serial+' dari ACS saja? Modem fisik tidak direset/tidak dihapus. Bila modem masih mengarah ke ACS ini, ia akan inform lagi dan muncul kembali.',{title:'Hapus data Unconfigured',ok:'Ya, hapus data ACS'}))return;
  await deleteUnconfRequest({serials:[serial]},'Hapus satu-satu');
}
let auditSeq=0,auditTimer=null;
async function fetchAudit(){const seq=++auditSeq;const q=document.getElementById('auditQ')?.value.trim()||'',kind=document.getElementById('auditKind')?.value||'tanpa_fault';
  document.getElementById('auditList').innerHTML='<p class="muted">Mencari di server…</p>';
  try{const rows=await api('/api/audit?limit=500&kind='+encodeURIComponent(kind)+'&q='+encodeURIComponent(q));
    if(seq!==auditSeq)return; lastAudit=rows; renderAuditPage();
  }catch(e){if(seq===auditSeq)document.getElementById('auditList').innerHTML='<p class="muted">Gagal memuat audit: '+esc(e.message)+'</p>';}}
function renderAuditPage(){
  const kind=document.getElementById('auditKind')?.value||'tanpa_fault';
  const isFault=r=>String(r.action).includes('fault');
  const rows=lastAudit; // sudah difilter server (kind+q)
  const p=pageSlice(rows,auditPage);auditPage=p.page;
  document.getElementById('auditList').innerHTML=p.rows.length?`<table><thead><tr><th>Waktu</th><th>Pengguna</th><th>Aksi</th><th>Modem</th><th>Rincian</th></tr></thead><tbody>${p.rows.map(r=>`<tr><td>${fmtTime(r.created_at)}</td><td>${esc(r.actor)}</td><td>${esc(r.action)}</td><td>${esc(r.serial||'-')}</td><td>${esc(r.detail||'-')}</td></tr>`).join('')}</tbody></table>`:'<p class="muted">Tidak ada log pada filter ini.</p>';
  document.getElementById('auditCount').textContent=pagerText(p)+(kind==='tanpa_fault'?' · fault disembunyikan server':'');
  document.getElementById('auditPrev').disabled=p.page<=0;document.getElementById('auditNext').disabled=p.page>=p.pages-1;}
function renderDashboard(stats, devices, dash){ dash = dash || {};
  rxAtt = Math.min(-20, Math.max(-30, stats.rx_attention_db ?? -27)); rxCrit = Math.min(-25, Math.max(-32, stats.rx_critical_db ?? -28)); if(rxCrit>=rxAtt) rxCrit=rxAtt-1;
  document.getElementById('attentionFilter').textContent='Perhatian RX ≤ '+String(rxAtt).replace('.',',')+' dB';document.getElementById('warningFilter').textContent='Warning RX '+String(rxCrit).replace('.',',')+' s.d. '+String(rxAtt).replace('.',',')+' dB';
  const alarmsAll = alarmsOf(devices).concat((dash.failed_tasks||[]).map(t=>({
    sev:'major', label:'Fault tugas '+t.kind,
    d:{name:t.name||t.pppoe_username||t.product_class, pppoe_username:t.pppoe_username, serial:t.serial, last_inform:t.finished_at||t.created_at},
    msg:(t.result||'gagal').slice(0,90)})));
  const pct = stats.total ? (stats.online/stats.total*100).toFixed(1).replace('.',',') : '0';
  document.getElementById('stats').innerHTML =
   `<div class="stat-card" style="cursor:pointer" onclick="switchView('olt')"><div class="lbl">Total OLT</div><div class="num">${(dash.olt_devices||[]).length||((dash.olt||{}).configured?1:0)}</div><div class="sub">${(dash.olt||{}).reachable?'● Online SNMP':'● Belum terhubung SNMP'} · klik kelola OLT</div></div>
    <div class="stat-card"><div class="lbl">Total ONU</div><div class="num">${stats.total}</div>
     <div class="sub"><span class="g">● Online ${stats.online}</span> · <span class="r">● Offline ${stats.offline}</span></div></div>
    <div class="stat-card"><div class="lbl">ONU Online</div><div class="num">${stats.online}</div>
     <div class="sub">${pct}% dari total ONU · terlihat 24 jam ${stats.seen_24h ?? '-'}</div></div>
    <div class="stat-card"><div class="lbl">RX Kritis</div><div class="num" style="color:var(--danger)">${stats.rx_critical}</div>
     <div class="sub"><span class="w">Perhatian RX ≤ ${String(rxAtt).replace('.',',')} dB: ${stats.rx_attention ?? 0}</span></div></div>
    <div class="stat-card"><div class="lbl">Alarm Aktif</div><div class="num" style="color:var(--violet)">${alarmsAll.length}</div>
     <div class="sub">RX kritis/perhatian + offline ≥ 1 jam + fault tugas</div></div>`;
  document.getElementById('sideStats').textContent =
    'Total '+stats.total+' · Online '+stats.online+' · Offline '+stats.offline;
  // Tren inform 24 jam komplit: batang total inform + garis modem
  // berbeda, sumbu jam, ringkasan puncak/jam ini/total.
  const trend = Array.isArray(dash.inform_trend)&&dash.inform_trend.length===24
    ? dash.inform_trend.map(x=>typeof x==='number'?{modems:x,informs:x}:x)
    : Array.from({length:24},()=>({modems:0,informs:0}));
  const peakM=Math.max(...trend.map(x=>x.modems||0),0); const maxM=Math.max(peakM,1), maxI=Math.max(...trend.map(x=>x.informs||0),1);
  const X=i=>36+i/(23)*540, Ym=v=>118-(v/maxM)*92, Yi=v=>118-(v/maxI)*92;
  const bars=trend.map((x,i)=>`<rect x="${(X(i)-8).toFixed(1)}" y="${Yi(x.informs||0).toFixed(1)}" width="16" height="${(118-Yi(x.informs||0)).toFixed(1)}" rx="3" fill="var(--accent)" opacity=".28"><title>${23-i} jam lalu: ${x.informs||0} inform dari ${x.modems||0} modem</title></rect>`).join('');
  const pts=trend.map((x,i)=>X(i).toFixed(1)+','+Ym(x.modems||0).toFixed(1)).join(' ');
  const dots=trend.map((x,i)=>`<circle cx="${X(i).toFixed(1)}" cy="${Ym(x.modems||0).toFixed(1)}" r="3" fill="var(--accent)"><title>${23-i} jam lalu: ${x.modems||0} modem inform (${x.informs||0} kejadian)</title></circle>`).join('');
  const axis=[0,6,12,18,23].map(i=>`<text x="${X(i).toFixed(1)}" y="134" text-anchor="middle" fill="var(--muted)" font-size="11">${i===23?'sekarang':'-'+(23-i)+' jam'}</text>`).join('');
  const totInf=trend.reduce((a,x)=>a+(x.informs||0),0);
  const since=dash.inform_log_since?new Date(dash.inform_log_since*1000):null;
  const sinceTxt=since&&Date.now()-since.getTime()<86400000
    ? ' · log baru tercatat sejak '+since.toLocaleString('id-ID')+', jam sebelumnya belum ada data' : '';
  document.getElementById('trendChart').innerHTML =
   `<div class="muted">Puncak ${peakM} modem/jam · jam ini ${trend[23].modems||0} modem (${trend[23].informs||0} inform) · total 24 jam ${totInf} inform${sinceTxt}</div>
    <svg viewBox="0 0 600 142" style="width:100%">
    <line x1="36" y1="118" x2="576" y2="118" stroke="var(--line)"/>
    <text x="4" y="30" fill="var(--muted)" font-size="11">${maxM}</text>
    <text x="4" y="118" fill="var(--muted)" font-size="11">0</text>
    ${bars}<polyline fill="none" stroke="var(--accent)" stroke-width="2.5" points="${pts}"/>${dots}${axis}</svg>
    <div class="muted">Garis = modem berbeda inform/jam · batang = total kejadian inform/jam. Arahkan kursor untuk rincian tiap jam.</div>`;
  // Donat status
  const warn = devices.filter(d=>d.online && d.rx_power!==null && d.rx_power<=rxAtt).length;
  const unknownOn = devices.filter(d=>d.online && (d.rx_power===null||d.rx_power===undefined)).length;
  const ok = devices.filter(d=>d.online && d.rx_power!==null && d.rx_power!==undefined && d.rx_power>rxAtt).length;
  const off = devices.filter(d=>!d.online).length;
  const tot = Math.max(1, stats.total);
  const C = 2*Math.PI*52; let acc = 0;
  const seg = (v,color,f,label)=>{ const len=v/tot*C, el=`<circle cx="70" cy="70" r="52" fill="none" stroke="${color}" stroke-width="20" stroke-dasharray="${len} ${C-len}" stroke-dashoffset="${-acc}" transform="rotate(-90 70 70)" style="cursor:pointer" onclick="gotoFilter('${f}')"><title>${label}: ${v} modem — klik untuk melihat</title></circle>`; acc+=len; return el; };
  document.getElementById('donutChart').innerHTML =
   `<div class="donut-wrap"><svg viewBox="0 0 140 140" style="width:140px;height:140px">${seg(ok,'var(--green)','rxgood','Online RX normal')}${seg(warn,'var(--warn)','attention','Online perhatian/kritis RX')}${seg(unknownOn,'#7d8aa0','rxunknown','Online RX belum terbaca')}${seg(off,'var(--danger)','offline','Offline')}
    <text x="70" y="68" text-anchor="middle" fill="var(--text)" font-size="24" font-weight="800">${stats.total}</text>
    <text x="70" y="86" text-anchor="middle" fill="var(--muted)" font-size="10">Total ONU</text></svg>
    <div class="legend">
    <div style="cursor:pointer" onclick="gotoFilter('rxgood')"><i style="background:var(--green)"></i>Online, RX normal ${ok} ›</div>
    <div style="cursor:pointer" onclick="gotoFilter('attention')"><i style="background:var(--warn)"></i>Online, perhatian/kritis RX ${warn} ›</div>
    <div style="cursor:pointer" onclick="gotoFilter('rxunknown')"><i style="background:#7d8aa0"></i>Online, RX belum terbaca ${unknownOn} ›</div>
    <div style="cursor:pointer" onclick="gotoFilter('offline')"><i style="background:var(--danger)"></i>Offline ${off} ›</div>
    <div class="muted">Klik segmen/legenda untuk membuka daftarnya.</div></div></div>`;
  // Inventory model
  const byModel = {};
  devices.forEach(d=>{ const k=d.model||d.product_class||'Tidak diketahui'; byModel[k]=(byModel[k]||0)+1; });
  // Semua model ditampilkan (bukan 6 teratas): jumlah inventory harus
  // sama total ONU (206 dari 226 pernah tampil karena model kecil
  // terpotong slice). Baris total menegaskan angkanya.
  const invEntries = Object.entries(byModel).sort((a,b)=>b[1]-a[1]);
  const invTotal = invEntries.reduce((a,[,v])=>a+v,0);
  document.getElementById('inventoryList').innerHTML = invEntries.length
    ? invEntries.map(([k,v])=>`<div class="inv-row"><span><b>${esc(k)}</b></span><span class="badge up">${v} modem</span></div>`).join('')
      + `<div class="inv-row"><span><b>Total</b></span><span class="badge up">${invTotal} modem</span></div>`
    : '<p class="muted">Belum ada modem.</p>';
  // Alarm
  const alarms = alarmsAll;
  document.getElementById('alarmCount').textContent = alarms.length;
  document.getElementById('alarmList').innerHTML = alarms.slice(0,6).map(alarmRow).join('')
    || '<p class="muted">Tidak ada alarm aktif.</p>';
  lastAlarms=alarms; renderAlarmPage();
  const cnt = sev => alarms.filter(a=>a.sev===sev).length;
  document.getElementById('alarmCards').innerHTML =
   [['Critical',cnt('critical'),'var(--danger)'],['Major',cnt('major'),'var(--warn)'],
    ['Warning',cnt('warning'),'var(--warn)'],['Total Alarm',alarms.length,'var(--violet)']]
    .map(([l,v,c])=>`<div class="stat-card"><div class="lbl">${l}</div><div class="num" style="color:${c}">${v}</div></div>`).join('');
  const sys = dash.system || {}, olt = dash.olt || {};
  document.getElementById('systemCard').innerHTML =
   `<div class="inv-row"><span>RAM STB tersedia</span><b>${sys.mem_available_mb ?? '-'} / ${sys.mem_total_mb ?? '-'} MB</b></div>
    <div class="inv-row"><span>RAM proses ACS</span><b>${sys.acs_rss_mb ?? '-'} MB</b></div>
    <div class="inv-row"><span>Load STB</span><b>${esc(sys.load || '-')}</b></div>
    <div class="inv-row"><span>Uptime STB</span><b>${sys.uptime_sec ? fmtDur(sys.uptime_sec) : '-'}</b></div>
    <div class="inv-row"><span>OLT HSGQ</span><b>${olt.reachable ? esc(olt.sys_name || olt.host) + ' · terhubung SNMP'
      : olt.configured ? 'tidak menjawab SNMP' : 'belum terhubung'}</b></div>
    ${olt.sys_descr ? '<div class="muted">'+esc(olt.sys_descr)+'</div>' : ''}
    ${olt.note ? '<div class="muted">'+esc(olt.note)+'</div>' : ''}`;
  // Distribusi RX
  const rx = devices.map(d=>d.rx_power).filter(v=>v!==null && v!==undefined && v<0 && v>=-45);
  const band = (lo,hi)=>rx.filter(v=>v>lo && v<=hi).length;
  document.getElementById('rxDist').innerHTML = rx.length ?
   [[`Baik (> ${String(rxAtt).replace('.',',')} dB)`,band(rxAtt,99),'var(--green)','rxgood'],
    [`Perhatian (${String(rxCrit).replace('.',',')} s.d. ${String(rxAtt).replace('.',',')} dB)`,band(rxCrit,rxAtt),'var(--warn)','warning'],
    [`Kritis (≤ ${String(rxCrit).replace('.',',')} dB)`,band(-99,rxCrit),'var(--danger)','rx']]
    .map(([l,v,c,f])=>`<div class="inv-row" style="cursor:pointer" onclick="gotoFilter('${f}')" title="Klik untuk melihat daftarnya"><span><i style="display:inline-block;width:10px;height:10px;border-radius:3px;background:${c};margin-right:7px"></i>${l}</span><b>${v} ›</b></div>`).join('')
    + `<div class="inv-row" style="cursor:pointer" onclick="gotoFilter('rxunknown')" title="Klik untuk melihat daftarnya"><span><i style="display:inline-block;width:10px;height:10px;border-radius:3px;background:#7d8aa0;margin-right:7px"></i>Belum terbaca</span><b>${stats.rx_unknown ?? (stats.total-rx.length)} ›</b></div>`
    + `<div class="muted" style="margin-top:8px">${rx.length} dari ${stats.total} modem RX-nya terbaca</div>`
   : '<p class="muted">RX belum terbaca dari modem mana pun.</p>';
  lastDevices = devices; lastDash = dash;
  renderExtraViews(stats, devices, dash);
}
let lastDevices = [], lastDash = {}, lastOdp = [];
async function renderExtraViews(stats, devices, dash){
  const olt = dash.olt || {}, sys = dash.system || {};
  const olts=dash.olt_devices||[];
  window._lastOlts=olts; window._lastOltDevices=devices;
  const o0=olts[0]||{};
  document.getElementById('oltCard').innerHTML =
    `<div class="inv-row"><span>Status SNMP</span><b>${olt.reachable?'● Terhubung SNMP':olt.configured?'● Tidak menjawab SNMP':'Belum terhubung'}</b></div>
     <div class="inv-row"><span>Host</span><b>${esc(olt.host||o0.host||'-')}</b></div>
     <div class="inv-row"><span>Nama OLT</span><b>${esc(o0.sys_name||olt.sys_name_olt||o0.name||'-')}</b></div>
     <div class="inv-row"><span>Firmware</span><b>${esc(o0.firmware||olt.firmware||'belum terbaca')}</b></div>
     <div class="inv-row"><span>Uptime OLT</span><b>${o0.sys_uptime_sec?fmtDur(o0.sys_uptime_sec):'belum terbaca'}</b></div>
     <div class="inv-row"><span>Latensi SNMP</span><b>${o0.last_latency_ms?o0.last_latency_ms+' ms':'-'}</b></div>
     <div class="inv-row"><span>PON</span><b>${o0.pon_count?o0.pon_count+' PON (otomatis)':'belum terbaca'}</b></div>
     <div class="inv-row"><span>ONU sisi OLT</span><b>${o0.onu_online||0}/${o0.onu_total||0} online</b></div>
     <div class="inv-row"><span>ONU sisi TR-069</span><b>${stats.online}/${stats.total} online</b></div>
     ${(o0.sys_descr||olt.sys_descr)?'<div class="muted">'+esc(o0.sys_descr||olt.sys_descr)+'</div>':''}
     ${olt.note?'<div class="muted">'+esc(olt.note)+'</div>':''}`;
  document.getElementById('oltList').innerHTML=olts.length?olts.map(o=>`<div class="inv-row"><span><b>${esc(o.name)}</b><div class="muted">${esc(o.model||'OLT')} · ${esc(o.host)}:${o.port} · ${esc(o.location||'-')} · community ${o.community_set?'•••••••• tersimpan':'belum diisi'} · ${o.pon_count?o.pon_count+' PON (otomatis)':'PON belum terbaca'} · kapasitas ${o.pon_capacity||64} ONU/PON · ONU OLT ${o.onu_online||0}/${o.onu_total||0} online${o.last_poll?' · sinkron '+fmtTime(o.last_poll):''}${o.last_error?' · <span style="color:var(--danger)">'+esc(o.last_error)+'</span>':''}</div></span><span class="badge ${o.reachable?'up':'down'}">${o.reachable?'Menjawab SNMP':o.enabled?'Diaktifkan, belum menjawab':'Nonaktif'}</span>${me&&me.role==='admin'?`<button onclick="testOlt(${o.id})">Test SNMP</button><button onclick="syncOlt(${o.id})">Sinkron</button><button onclick="oltForm(JSON.parse(decodeURIComponent('${encodeURIComponent(JSON.stringify(o)).replace(/'/g,'%27')}')))">Edit</button><button class="danger" onclick="deleteOlt(${o.id})">Hapus</button>`:''}</div>`).join(''):'<p class="muted">Belum ada device OLT. Klik + Tambah Device OLT, isi host + community SNMP, PON terbaca otomatis.</p>';
  const alarms=olts.flatMap(o=>(o.alarms||[]).map(a=>({...a,olt:o.name})));
  document.getElementById('oltAlarms').innerHTML=alarms.length?alarms.map(a=>`<div class="alarm-row"><span class="dot ${a.severity==='critical'?'off':'on'}"></span><div style="flex:1"><b>${esc(a.severity==='critical'?'Kritis':'Peringatan')}</b><div class="muted">${esc(a.olt)} · ${esc(a.message)}</div></div></div>`).join(''):'<p class="muted">Tidak ada alarm OLT/LOS dari poll terakhir.</p>';
  const ifaces=olts.flatMap(o=>(o.interfaces||[]).map(x=>({...x,olt:o.name})));
  const sfps=ifaces.filter(x=>x.sfp_temp_c!=null||x.sfp_rx!=null||x.sfp_tx!=null);
  document.getElementById('oltOptical').innerHTML=sfps.length?sfps.map(x=>`<div class="inv-row"><span>${esc(x.name)} (${esc(x.kind)})</span><b>${x.sfp_temp_c!=null?x.sfp_temp_c+' °C':'suhu -'} · RX ${x.sfp_rx??'-'} · TX ${x.sfp_tx??'-'}</b></div>`).join('')
    :`<div class="muted">${olt.reachable?'OLT menjawab SNMP tetapi suhu/RX/TX SFP tidak diekspos MIB standar; angka tidak dikarang.':'SFP belum terbaca karena SNMP belum menjawab (community sudah '+(o0.community_set?'tersimpan':'belum diisi')+'); cek Test SNMP, NAT UDP 161, dan ACL OLT.'}</div>`;
  document.getElementById('oltCapacity').innerHTML=olts.length&&olts.some(o=>(o.ports||[]).length)?olts.map(o=>`<div class="muted"><b>${esc(o.name)}</b></div>`+(o.ports||[]).map(pt=>`<div class="inv-row"><span>PON ${pt.port} · online ${pt.online} · offline/LOS ${pt.offline} · RX kritis ${pt.rx_critical}</span><b>${pt.total}/${pt.capacity} (${pt.percent}%) · sisa ${pt.free}${pt.full?' · PENUH':''}</b></div><div style="height:8px;background:var(--border);border-radius:4px;overflow:hidden"><div style="height:100%;width:${Math.min(100,pt.percent)}%;background:${pt.full?'var(--danger)':pt.percent>=80?'#d97706':'var(--accent)'}"></div></div>`).join('')).join(''):'<p class="muted">Kapasitas PON belum terbaca (SNMP belum sinkron).</p>';
  document.getElementById('oltInterfaces').innerHTML=ifaces.length?`<div class="tablewrap"><table><thead><tr><th>Interface</th><th>Jenis</th><th>Status</th><th>Speed</th><th>Error in/out</th><th>Suhu SFP</th></tr></thead><tbody>${ifaces.map(x=>`<tr><td><b>${esc(x.name)}</b><div class="muted">${esc(x.olt)}</div></td><td>${esc(x.kind)}</td><td><span class="dot ${x.up?'on':'off'}"></span>${x.up?'up':'down'}</td><td>${x.speed_mbps?x.speed_mbps+' Mbps':'-'}</td><td>${x.in_errors}/${x.out_errors}</td><td>${x.sfp_temp_c!=null?x.sfp_temp_c+' °C':'-'}</td></tr>`).join('')}</tbody></table></div>`:'<p class="muted">Interface PON/uplink belum terbaca (SNMP belum sinkron).</p>';
  document.getElementById('oltTraffic').innerHTML=renderOltTraffic(olts);
  document.getElementById('oltReport').innerHTML=olts.length?olts.map(o=>{const r=o.report_24h||{};return `<div class="inv-row"><span><b>${esc(o.name)}</b><div class="muted">poll ${r.polls||0} · berhasil ${r.reachable_polls||0} · ONU online min ${r.onu_online_min??'-'} / maks ${r.onu_online_max??'-'} · trafik maks in ${fmtBps(r.traffic_in_bps_max)} out ${fmtBps(r.traffic_out_bps_max)}</div></span><b>${r.availability_percent!=null?r.availability_percent+'% tersedia':'belum ada histori'}</b></div>`;}).join(''):'<p class="muted">Belum ada OLT.</p>';
  renderOltInventory();
  const unreg=olts.flatMap(o=>(o.unregistered||[]).map(u=>({...u,olt:o.name})));
  document.getElementById('oltUnregistered').innerHTML=unreg.length?`<div class="tablewrap"><table><thead><tr><th>ONU OLT</th><th>MAC</th><th>PON</th><th>Status</th><th>RX</th><th>Jarak OLT</th></tr></thead><tbody>${unreg.map(u=>`<tr><td><b>${esc(u.name||'-')}</b><div class="muted">${esc(u.olt)}</div></td><td>${esc(u.mac)}</td><td>PON ${u.port}</td><td>${esc(u.status)}</td><td>${fmtRx(u.rx_power)}</td><td>${u.distance_olt_m!=null?u.distance_olt_m+' m':'-'}</td></tr>`).join('')}</tbody></table></div>`:'<p class="muted">Tidak ada ONU belum terdaftar pada poll terakhir (atau SNMP belum sinkron).</p>';
  document.getElementById('oltSystem').innerHTML =
    document.getElementById('systemCard').innerHTML;
  renderUnconf(devices);
  document.getElementById('settingsBox').innerHTML =
    `<div class="inv-row"><span>Ambang Perhatian RX</span><b>${stats.rx_attention_db ?? -27} dB</b></div>
     <div class="inv-row"><span>Ambang RX Kritis</span><b>${stats.rx_critical_db ?? -28} dB</b></div>
     <div class="inv-row"><span>Port CWMP / Panel-API</span><b>${dash.cwmp_port||7547} / ${dash.api_port||7557}</b></div>
     <div class="inv-row"><span>Refresh berkala</span><b>${dash.refresh_interval_min?dash.refresh_interval_min+' menit':'mati'}</b></div>
     <div class="inv-row"><span>Retensi audit / tugas selesai</span><b>${dash.audit_retention_days||90} / ${dash.task_retention_days||30} hari</b></div>
     <div class="inv-row"><span>Device stale / pruning</span><b>>${dash.device_stale_hours||24} jam ditandai stale</b></div>
     <div class="inv-row"><span>Database</span><b>${dash.db_size_mb??'-'} MB · audit ${dash.audit_rows??'-'} · tugas ${dash.task_rows??'-'}</b></div>
     <div class="inv-row"><span>OLT HSGQ</span><b>${olt.reachable?'terhubung':olt.configured?'tidak menjawab':'belum terhubung'}</b></div>
     <div class="inv-row"><span>Host OLT</span><b>${esc(olt.host||'-')}</b></div>`;
  try{ lastOdp = await api('/api/odp'); }catch(e){ lastOdp = []; }
  renderOdp(); renderMap();
  if(me && me.role==='admin' && document.getElementById('view-audit').classList.contains('active')){
    try{ await fetchAudit(); }catch(e){}
  }
}
let oltPonFilter=0, oltOnuQuery='', oltOnuStatus='';
function fmtBps(v){if(v==null)return '-';if(v>=1e9)return (v/1e9).toFixed(2)+' Gbps';if(v>=1e6)return (v/1e6).toFixed(1)+' Mbps';if(v>=1e3)return (v/1e3).toFixed(1)+' kbps';return v+' bps';}
function renderOltTraffic(olts){
  const hist=(olts[0]&&olts[0].history)||[];
  if(hist.length<2) return '<p class="muted">Histori trafik belum cukup (butuh minimal 2 poll SNMP berhasil). Poll otomatis tiap 5 menit.</p>';
  const pts=hist.slice(-96);
  const max=Math.max(1,...pts.map(h=>Math.max(h.traffic_in_bps||0,h.traffic_out_bps||0)));
  const line=(key,color)=>`<polyline fill="none" stroke="${color}" stroke-width="2" points="${pts.map((h,i)=>`${(i/(pts.length-1)*560+20).toFixed(1)},${(150-((h[key]||0)/max)*130).toFixed(1)}`).join(' ')}"/>`;
  const last=pts[pts.length-1];
  return `<div class="muted">Trafik interface OLT terakhir in ${fmtBps(last.traffic_in_bps)} · out ${fmtBps(last.traffic_out_bps)} · ${pts.length} titik histori · ONU online ${last.onu_online}/${last.onu_total}</div>
  <svg viewBox="0 0 600 170" style="width:100%;height:auto" role="img" aria-label="Grafik trafik OLT">${line('traffic_in_bps','#0ea5e9')}${line('traffic_out_bps','#f59e0b')}</svg>
  <div class="muted"><span style="color:#0ea5e9">— masuk</span> <span style="color:#f59e0b">— keluar</span> · skala maks ${fmtBps(max)}</div>`;
}
function renderOltInventory(){
  document.getElementById('oltInventory').innerHTML =
    renderOltOnus(window._lastOlts||[], window._lastOltDevices||[]);
}
function renderOltOnus(olts, devices){
  const withOnus=(olts||[]).filter(o=>(o.onus||[]).length);
  if(!withOnus.length){
    const known=(devices||[]).filter(d=>d.olt_port);
    if(!known.length) return '<p class="muted">Belum ada data ONU per PON. Tambah device OLT + community SNMP lalu Test SNMP / Sinkron sekarang; jumlah PON (4/8) dan ONU per port terbaca otomatis dari OLT.</p>';
    return '<p class="muted">SNMP OLT belum sinkron; berikut modem TR-069 yang PON-nya sudah diketahui:</p>'
      + known.map(d=>`<div class="alarm-row"><span class="dot ${d.online?'on':'off'}"></span><div style="flex:1"><b>${esc(d.name||d.pppoe_username||d.serial)}</b><div class="muted">${esc(d.serial)} · PON ${d.olt_port} · RX ${d.rx_power??'-'} · jarak OLT ${d.distance_olt_m??d.distance_m??'-'} m · ODP ${esc(d.odp||'-')} · jarak ODP ${d.distance_odp_m??'-'} m</div></div><button onclick="showDetail('${escJs(d.serial)}')">Detail</button></div>`).join('');
  }
  const q=(oltOnuQuery||'').toLowerCase();
  return withOnus.map(o=>{
    const pon=o.pon_count||Math.max(0,...(o.ports||[]).map(p=>p.port));
    const chips=Array.from({length:pon},(_,i)=>i+1).map(p=>{
      const st=(o.ports||[]).find(x=>x.port===p)||{total:0,online:0};
      return `<button class="${oltPonFilter===p?'active':''}" onclick="oltPonFilter=${p};renderOltInventory()">PON ${p} · ${st.online}/${st.total}</button>`;}).join(' ');
    const rows=(o.onus||[]).filter(x=>(!oltPonFilter||x.port===oltPonFilter)
      &&(!oltOnuStatus||(oltOnuStatus==='unregistered'?!x.registered:x.status===oltOnuStatus))
      &&(!q||[x.name,x.serial,x.mac,x.customer,x.pppoe_username,x.odp].join(' ').toLowerCase().includes(q)));
    return `<div class="muted"><b>${esc(o.name)}</b> · ${pon} PON · ${o.onu_online}/${o.onu_total} ONU online · belum terdaftar ${o.unregistered_total||0} · sinkron ${fmtTime(o.last_poll)} · tampil ${rows.length}</div>
    <div class="filters"><button class="${!oltPonFilter?'active':''}" onclick="oltPonFilter=0;renderOltInventory()">Semua PON</button>${chips}</div>
    <div class="tablewrap"><table><thead><tr><th>ONU / Pelanggan</th><th>Serial/MAC</th><th>PON</th><th>RX/TX</th><th>Status</th><th>Jarak OLT</th><th>ODP / Jarak ODP</th><th>Aksi</th></tr></thead><tbody>
    ${rows.map(x=>`<tr><td><b>${esc(x.customer||x.name||x.serial||'-')}</b><div class="muted">${esc(x.pppoe_username||x.name||'')}${x.registered?'':' · belum terdaftar'}</div></td><td>${esc(x.serial||x.mac)}<div class="muted">${esc(x.mac)}</div></td><td>PON ${x.port}</td><td>${fmtRx(x.rx_power)} / ${fmtRx(x.tx_power)}</td><td><span class="dot ${x.status==='online'?'on':'off'}"></span>${esc(x.status)}</td><td>${x.distance_olt_m!=null?x.distance_olt_m+' m':'-'}</td><td>${esc(x.odp||'-')}<div class="muted">${x.distance_odp_m!=null?x.distance_odp_m+' m':'jarak belum terbaca'}</div></td><td>${x.serial?`<button onclick="showDetail('${escJs(x.serial)}')">Detail</button>`:''}</td></tr>`).join('')||'<tr><td colspan="8" class="muted">Tidak ada ONU pada filter ini.</td></tr>'}
    </tbody></table></div>`;}).join('');
}
async function testOlt(id){
  toast('Test SNMP OLT berjalan…');
  try{const r=await api('/api/olt-devices/test'+(id?'?id='+id:''),{method:'POST',body:'{}',timeoutMs:30000});
    toast('SNMP menjawab di '+r.result.host+' ('+r.result.latency_ms+' ms): '+(r.result.sys_name||r.result.sys_descr||'')); await load();}
  catch(e){toast('Test SNMP gagal: '+e.message); await load();}
}
async function syncOlt(id){
  toast('Sinkron SNMP OLT berjalan…');
  try{const r=await api('/api/olt-devices/sync'+(id?'?id='+id:''),{method:'POST',body:'{}',timeoutMs:60000});
    toast('Sinkron OLT selesai: '+r.total+' ONU terbaca, '+r.matched+' cocok modem ACS.'); await load();}
  catch(e){toast('Sinkron OLT gagal: '+e.message); await load();}
}
async function oltForm(o){o=o||{};
  const name=await askConfirm('Nama OLT:',{title:o.id?'Edit Device OLT':'Tambah Device OLT',input:true,value:o.name||'',ok:'Lanjut',validate:x=>x.trim()?'':'Nama wajib diisi.'}); if(name===null)return;
  const model=await askConfirm('Model OLT (mis. HSGQ-E04ID):',{title:'Device OLT',input:true,value:o.model||'',ok:'Lanjut'}); if(model===null)return;
  const host=await askConfirm('Host/IP OLT:',{title:'Device OLT',input:true,value:o.host||'',ok:'Lanjut',validate:x=>x.trim()?'':'Host wajib diisi.'}); if(host===null)return;
  const port=await askConfirm('Port SNMP:',{title:'Device OLT',input:true,value:String(o.port||161),ok:'Lanjut',validate:x=>{const n=Number(x);return n>=1&&n<=65535?'':'Port 1-65535.'}}); if(port===null)return;
  const community=await askConfirm('Community SNMP'+(o.community_set?' (kosongkan = tetap, tersimpan tersamar)':'')+' — jumlah PON terbaca otomatis dari OLT:',{title:'Device OLT',input:true,password:true,value:'',ok:'Lanjut'}); if(community===null)return;
  const capacity=await askConfirm('Kapasitas ONU per PON (EPON umumnya 64):',{title:'Device OLT',input:true,value:String(o.pon_capacity||64),ok:'Lanjut',validate:x=>{const n=Number(x);return n>=1&&n<=256?'':'Kapasitas 1-256.'}}); if(capacity===null)return;
  const location=await askConfirm('Lokasi/deskripsi:',{title:'Device OLT',input:true,value:o.location||'',ok:'Simpan OLT'}); if(location===null)return;
  try{const r=await api('/api/olt-devices',{method:'POST',body:JSON.stringify({id:o.id||0,name,model,host,port:Number(port),community,location,enabled:o.enabled!==false,pon_capacity:Number(capacity)})});
    toast(r.ok?'Device OLT tersimpan, sinkron SNMP dimulai…':'Gagal simpan OLT.');
    await load(); if(r.ok) syncOlt(o.id||undefined);}catch(e){toast('Gagal simpan OLT: '+e.message);}}
async function deleteOlt(id){const ok=await askConfirm('Hapus device OLT ini?',{title:'Hapus OLT',ok:'Hapus'}); if(!ok)return;
  try{await api('/api/olt-devices?id='+id,{method:'DELETE'}); toast('Device OLT dihapus.'); await load();}catch(e){toast('Gagal hapus: '+e.message);}}
function odpPortInfo(o){
  const ports=o.ports||0, used=o.port_used??o.modem_total??0;
  if(!ports) return {total:'belum diisi',used,sisa:'-',status:'<span class="muted">port belum diisi</span>'};
  const sisa=Math.max(0,ports-used), over=Math.max(0,used-ports);
  return {total:ports,used,sisa,
    status: used>=ports
      ? '<b style="color:var(--danger)">PENUH</b>'+(over?' <span class="muted">(kelebihan '+over+')</span>':'')
      : '<b style="color:var(--green)">Sisa '+sisa+' port</b>'};
}
function renderOdp(){
  const totalPort=lastOdp.reduce((a,o)=>a+(o.ports||0),0);
  const terpakai=lastOdp.reduce((a,o)=>a+(o.port_used??o.modem_total??0),0);
  const sisa=lastOdp.reduce((a,o)=>a+(o.port_free||0),0);
  const penuh=lastOdp.filter(o=>o.port_full).length;
  const belum=lastOdp.filter(o=>!(o.ports>0)).length;
  const cards=document.getElementById('odpCards');
  if(cards)cards.innerHTML=[['Total ODP',lastOdp.length],['Total port',totalPort],
    ['Port terpakai',terpakai],['Port sisa',sisa],
    ['ODP penuh',penuh],['Port belum diisi',belum]]
    .map(([l,v])=>`<div class="stat-card"><div class="lbl">${l}</div><div class="num">${v}</div></div>`).join('');
  document.getElementById('odpList').innerHTML = lastOdp.length ?
   `<table><thead><tr><th>ODP</th><th>Area</th><th>Koordinat</th><th>Port</th><th>Terpakai</th><th>Sisa</th><th>Status port</th><th>Online</th><th></th></tr></thead><tbody>
    ${lastOdp.map(o=>{const pi=odpPortInfo(o);return `<tr><td><b>${esc(o.name)}</b></td><td>${esc(o.tag||'-')}</td>
     <td>${o.latitude ?? '-'}, ${o.longitude ?? '-'}</td><td>${pi.total}</td><td>${pi.used}</td><td>${pi.sisa}</td><td>${pi.status}</td><td>${o.modem_online}</td>
     <td>${me&&me.role==='admin'?`<button onclick="editOdp('${escJs(o.name)}')">Edit</button> <button class="danger" onclick="deleteOdp('${escJs(o.name)}')">Hapus</button>`:''}</td></tr>`;}).join('')}
    </tbody></table>` : '<p class="muted">Belum ada ODP tersimpan. Tambahkan di bawah (admin).</p>';
}
function editOdp(name){
  const o=lastOdp.find(x=>x.name===name); if(!o)return;
  document.getElementById('odpName').value=o.name;
  document.getElementById('odpLat').value=o.latitude??'';
  document.getElementById('odpLng').value=o.longitude??'';
  document.getElementById('odpTag').value=o.tag||'';
  const sel=document.getElementById('odpPorts'), custom=document.getElementById('odpPortsCustom');
  if(o.ports && [...sel.options].some(x=>x.value===String(o.ports))){
    sel.value=String(o.ports); custom.value='';
  }else if(o.ports){ sel.value=''; custom.value=o.ports; }
  else { sel.value=''; custom.value=''; }
  document.getElementById('odpName').focus();
  toast('Edit ODP '+name+': ubah lalu Simpan ODP.');
}
async function deleteOdp(name){
  if(!await askConfirm('Hapus ODP '+name+'? Modemnya dilepas dari ODP ini.',{title:'Hapus ODP',ok:'Ya, hapus'})) return;
  try{ await api('/api/odp?name='+encodeURIComponent(name), {method:'DELETE'});
    toast('ODP dihapus.'); load();
  }catch(e){ toast('Gagal hapus ODP: '+e.message); }
}
document.getElementById('odpSave').addEventListener('click', async () => {
  const num = id => { const v=document.getElementById(id).value.trim();
    return v==='' ? null : Number(v.replace(',','.')); };
  const name=document.getElementById('odpName').value.trim(), lat=num('odpLat'), lng=num('odpLng');
  if(!name){alert('Nama ODP wajib diisi.');document.getElementById('odpName').focus();return;}
  if((lat===null)!==(lng===null)){alert('Latitude dan longitude ODP isi dua-duanya atau kosongkan dua-duanya.');return;}
  if(lat!==null&&(!Number.isFinite(lat)||lat<-90||lat>90)){alert('Latitude ODP harus angka -90 sampai 90.');return;}
  if(lng!==null&&(!Number.isFinite(lng)||lng<-180||lng>180)){alert('Longitude ODP harus angka -180 sampai 180.');return;}
  const customPorts=document.getElementById('odpPortsCustom').value.trim();
  const ports=customPorts!==''?Number(customPorts):Number(document.getElementById('odpPorts').value||0);
  if(!Number.isInteger(ports)||ports<0||ports>256){alert('Jumlah port ODP harus angka 1-256, atau kosongkan bila belum tahu.');return;}
  try{ await api('/api/odp', {method:'POST', body: JSON.stringify({name,latitude:lat,longitude:lng,ports,
    tag: document.getElementById('odpTag').value.trim()})});
  alert('ODP tersimpan.'); for(const id of ['odpName','odpLat','odpLng','odpTag','odpPorts','odpPortsCustom'])document.getElementById(id).value=''; load(); }catch(e){alert('ODP gagal disimpan: '+e.message);}
});
document.getElementById('mapFilter').addEventListener('change', renderMap);
[['alarmQ','input',()=>{alarmPage=0;renderAlarmPage()}],['alarmSev','change',()=>{alarmPage=0;renderAlarmPage()}],
['unconfQ','input',()=>{unconfPage=0;renderUnconf(lastDevices)}],['unconfReason','change',()=>{unconfPage=0;renderUnconf(lastDevices)}],
['mapQ','input',()=>{mapPage=0;renderMap()}],['auditQ','input',()=>{auditPage=0;clearTimeout(auditTimer);auditTimer=setTimeout(fetchAudit,250)}],['auditKind','change',()=>{auditPage=0;fetchAudit()}]]
.forEach(([id,ev,fn])=>document.getElementById(id)?.addEventListener(ev,fn));
document.getElementById('alarmPrev').addEventListener('click',()=>{alarmPage--;renderAlarmPage()});
document.getElementById('alarmNext').addEventListener('click',()=>{alarmPage++;renderAlarmPage()});
document.getElementById('unconfPrev').addEventListener('click',()=>{unconfPage--;renderUnconf(lastDevices)});
document.getElementById('unconfMarkPage').addEventListener('click',()=>{const p=pageSlice(unconfFiltered,unconfPage);p.rows.forEach(d=>unconfSelected.add(d.serial));renderUnconf(lastDevices);});
document.getElementById('unconfMarkAll').addEventListener('click',()=>{unconfFiltered.forEach(d=>unconfSelected.add(d.serial));renderUnconf(lastDevices);});
document.getElementById('unconfClearMark').addEventListener('click',()=>{unconfSelected.clear();renderUnconf(lastDevices);});
document.getElementById('unconfDeleteMarked').addEventListener('click',async()=>{
  const n=unconfSelected.size; if(!n)return;
  if(!await askConfirm('Hapus '+n+' data modem yang ditandai dari ACS saja? Modem fisik tidak direset/tidak dihapus. Modem yang masih mengarah ke ACS ini akan inform lagi dan muncul kembali.',{title:'Hapus yang ditandai',ok:'Ya, hapus '+n+' data ACS'}))return;
  await deleteUnconfRequest({serials:[...unconfSelected]},'Hapus yang ditandai');
});
document.getElementById('unconfDeleteAll').addEventListener('click',async()=>{
  const reason=document.getElementById('unconfReason')?.value||'semua';
  const n=unconfFiltered.length; if(!n)return;
  const sebab={semua:'semua sebab',incomplete:'data belum lengkap',billing:'belum dipasangkan ID Billing',both:'dua-duanya'}[reason]||reason;
  if(!await askConfirm('Hapus SEMUA '+n+' data Unconfigured ('+sebab+') dari ACS saja? Ini menghapus catatan ACS-nya, bukan modemnya: modem tidak direset, pelanggan tidak terputus. Modem yang masih mengarah ke ACS ini akan inform lagi dan muncul kembali sebagai data baru.',{title:'Hapus semua Unconfigured',ok:'Lanjut, saya paham'}))return;
  if(!await askConfirm('Yakin terakhir: '+n+' data ACS akan dihapus sekarang. Lanjutkan?',{title:'Konfirmasi terakhir',ok:'Ya, hapus semua '+n}))return;
  await deleteUnconfRequest({serials:unconfFiltered.map(d=>d.serial),reason},'Hapus semua Unconfigured');
});
document.getElementById('unconfNext').addEventListener('click',()=>{unconfPage++;renderUnconf(lastDevices)});
document.getElementById('mapPrev').addEventListener('click',()=>{mapPage--;renderMap()});
document.getElementById('mapNext').addEventListener('click',()=>{mapPage++;renderMap()});
document.getElementById('auditPrev').addEventListener('click',()=>{auditPage--;renderAuditPage()});
document.getElementById('auditNext').addEventListener('click',()=>{auditPage++;renderAuditPage()});
document.getElementById('settingsUsers').addEventListener('click',()=>document.getElementById('usersBtn').click());
document.getElementById('settingsUpdate').addEventListener('click',()=>document.getElementById('updateBtn').click());
document.getElementById('settingsBackup').addEventListener('click',()=>document.getElementById('backupDb').click());
document.getElementById('settingsPrune').addEventListener('click',async()=>{if(!await askConfirm('Pruning audit/tugas/log lama sekarang? Data modem tidak dihapus.',{title:'Pruning DB',ok:'Ya, pruning'}))return;const r=await api('/api/settings/prune',{method:'POST',body:'{}'});alert('Pruning selesai.');load();});
document.getElementById('settingsRetention').addEventListener('click',async()=>{const cur=await api('/api/settings');const a=await askConfirm('Retensi audit (hari):',{title:'Retensi DB',input:true,value:String(cur.audit_retention_days||90),ok:'Lanjut',validate:v=>/^\d+$/.test(v.trim())&&+v>=7&&+v<=365?'':'Retensi audit harus angka 7–365 hari.'});if(a===null)return;const t=await askConfirm('Retensi tugas selesai (hari):',{title:'Retensi DB',input:true,value:String(cur.task_retention_days||30),ok:'Lanjut',validate:v=>/^\d+$/.test(v.trim())&&+v>=3&&+v<=365?'':'Retensi tugas harus angka 3–365 hari.'});if(t===null)return;const h=await askConfirm('Device stale sesudah (jam):',{title:'Retensi DB',input:true,value:String(cur.device_stale_hours||24),ok:'Simpan',validate:v=>/^\d+$/.test(v.trim())&&+v>=1&&+v<=720?'':'Device stale harus angka 1–720 jam.'});if(h===null)return;await api('/api/settings',{method:'PATCH',body:JSON.stringify({rx_attention_db:cur.rx_attention_db,rx_critical_db:cur.rx_critical_db,audit_retention_days:parseInt(a),task_retention_days:parseInt(t),device_stale_hours:parseInt(h)})});alert('Retensi tersimpan.');load();});
document.getElementById('settingsRx').addEventListener('click', () =>
  document.getElementById('rxSettingsBtn').click());
document.getElementById('settingsTheme').addEventListener('click', () =>
  document.getElementById('themeBtn').click());
document.getElementById('settingsChangePass').addEventListener('click', () => showChange());
document.getElementById('settingsUpdateStatus').addEventListener('click', () => showUpdateStatus());
// Handler async tanpa catch tidak boleh gagal diam.
window.addEventListener('unhandledrejection', e => {
  toast('Gagal: ' + ((e.reason && e.reason.message) || e.reason || 'tidak diketahui'));
});
function mapPopup(html){ document.getElementById('mapPopup').innerHTML = html; }
function renderMap(){
  const f = document.getElementById('mapFilter').value;
  const mapped = lastDevices.filter(d=>d.latitude!==null && d.latitude!==undefined
    && d.longitude!==null && d.longitude!==undefined
    && (f==='semua' || (f==='online'&&d.online) || (f==='offline'&&!d.online)
        || (f==='rx'&&d.rx_power!==null&&d.rx_power<=rxAtt)));
  const unmapped = lastDevices.filter(d=>d.latitude===null || d.latitude===undefined
    || d.longitude===null || d.longitude===undefined);
  const mq=document.getElementById('mapQ')?.value.trim()||'';
  const unmappedFiltered=unmapped.filter(d=>matchQ(d,mq));
  const mp=pageSlice(unmappedFiltered,mapPage);mapPage=mp.page;
  document.getElementById('unmappedList').innerHTML =
    '<p class="muted">'+unmapped.length+' modem belum punya koordinat.</p>' +
    mp.rows.map(d=>`<div class="alarm-row"><span class="dot ${d.online?'on':'off'}"></span>
      <div style="flex:1"><b>${esc(d.name||d.product_class||'-')}</b>
      <div class="muted">${esc(d.serial)} · ODP ${esc(d.odp||'-')}</div></div>
      <button onclick="showDetail('${escJs(d.serial)}')">Isi koordinat</button></div>`).join('');
  document.getElementById('mapCount').textContent=pagerText(mp);
  document.getElementById('mapPrev').disabled=mp.page<=0;document.getElementById('mapNext').disabled=mp.page>=mp.pages-1;
  const pts = mapped.map(d=>({lat:d.latitude,lng:d.longitude,d}))
    .concat(lastOdp.filter(o=>o.latitude!==null&&o.longitude!==null)
      .map(o=>({lat:o.latitude,lng:o.longitude,odp:o})));
  const box = document.getElementById('mapBox');
  if(!pts.length){
    box.innerHTML = '<p class="muted">Belum ada koordinat tersimpan, peta kosong. '
      + 'Isi latitude/longitude modem lewat Detail dan ODP lewat menu ODP; '
      + 'posisi tidak dikarang.</p>';
    return;
  }
  let minLat=Math.min(...pts.map(p=>p.lat)), maxLat=Math.max(...pts.map(p=>p.lat));
  let minLng=Math.min(...pts.map(p=>p.lng)), maxLng=Math.max(...pts.map(p=>p.lng));
  if(maxLat-minLat<0.002){minLat-=0.001;maxLat+=0.001;}
  if(maxLng-minLng<0.002){minLng-=0.001;maxLng+=0.001;}
  const X=lng=>40+(lng-minLng)/(maxLng-minLng)*920;
  const Y=lat=>520-(lat-minLat)/(maxLat-minLat)*480;
  const odpByName={}; lastOdp.forEach(o=>{odpByName[o.name]=o;});
  const lines = mapped.filter(d=>d.odp && odpByName[d.odp]
      && odpByName[d.odp].latitude!==null)
    .map(d=>`<line x1="${X(odpByName[d.odp].longitude)}" y1="${Y(odpByName[d.odp].latitude)}"
      x2="${X(d.longitude)}" y2="${Y(d.latitude)}" stroke="var(--accent)" stroke-opacity=".45"/>`).join('');
  const pins = pts.map(p=>{
    if(p.odp){const pi=odpPortInfo(p.odp);return `<g class="pin" onclick="mapPopup('<b>ODP ${esc(p.odp.name)}</b> · port terpakai ${pi.used}/${pi.total} · ${p.odp.port_full?'PENUH':(p.odp.ports?'sisa '+pi.sisa+' port':'port belum diisi')} · ${p.odp.modem_online} modem online · ${p.lat}, ${p.lng}')">
      <rect x="${X(p.lng)-8}" y="${Y(p.lat)-8}" width="16" height="16" rx="4" fill="var(--warn)"/>
      <text x="${X(p.lng)+12}" y="${Y(p.lat)+4}">${esc(p.odp.name)}</text></g>`;}
    const d=p.d, color=!d.online?'var(--danger)':(d.rx_power!==null&&d.rx_power<=rxAtt)?'var(--warn)':'var(--green)';
    return `<g class="pin" onclick="mapPopup('<b>${esc(d.name||d.product_class||'-')}</b> ${esc(d.serial)} · ${d.online?'Online':'Offline'} · RX ${d.rx_power===null?'-':Number(d.rx_power).toFixed(1).replace('.',',')+' dB'} · PPPoE ${esc(d.pppoe_username||'-')} · ODP ${esc(d.odp||'-')} <button onclick=&quot;showDetail(\'${escJs(d.serial)}\')&quot;>Detail</button>')">
      <circle cx="${X(p.lng)}" cy="${Y(p.lat)}" r="8" fill="${color}" stroke="white" stroke-width="2"/>
      <text x="${X(p.lng)+12}" y="${Y(p.lat)+4}">${esc(d.name||d.serial)}</text></g>`;
  }).join('');
  box.innerHTML = `<svg class="map-svg" viewBox="0 0 1000 560">${lines}${pins}</svg>
    <div class="muted">${mapped.length} modem terpetakan · ${lastOdp.length} ODP · garis = modem ke ODP-nya</div>`;
}

let lastMonDevices=[];
function renderMonitoring(){
const rows = document.getElementById('rows');
const shownAll = applyFilterSort(lastMonDevices);
const pages = Math.max(1, Math.ceil(shownAll.length / MON_PER));
monPage = Math.min(Math.max(0,monPage), pages - 1);
const shown = shownAll.slice(monPage*MON_PER, (monPage+1)*MON_PER);
document.getElementById('monCount').textContent =
  'Menampilkan ' + (shownAll.length ? (monPage*MON_PER+1) : 0) + '–' +
  (monPage*MON_PER+shown.length) + ' dari ' + shownAll.length +
  ' modem · halaman ' + (monPage+1) + '/' + pages;
document.getElementById('monPrev').disabled = monPage <= 0;
document.getElementById('monNext').disabled = monPage >= pages - 1;
if(!shown.length){ rows.innerHTML = '<tr><td colspan="8" class="muted">Tidak ada modem pada filter/pencarian ini.</td></tr>'; return; }
rows.innerHTML = shown.map(d => `<tr>
  <td><span class="dot ${d.online?'on':'off'}"></span>${statusText(d)}${d.incomplete?'<div class="muted">belum lengkap: '+esc((d.incomplete_reasons||[]).join(', '))+'</div>':''}</td>
  <td><b>${esc(d.name || d.product_class || '-')}</b><div class="muted">${esc(d.serial)} · ${esc(d.product_class)}${d.olt_port?' · PON '+d.olt_port:''}${d.distance_m?' · '+d.distance_m+' m':''}</div></td>
  <td>${esc(['Connected','Disconnected','Connecting'].includes(d.pppoe_username)?'':d.pppoe_username)}<div class="muted">${esc(d.pppoe_status)}</div></td>
  <td>${fmtRx(d.rx_power)}${d.rx_power!==null&&d.rx_power<=rxCrit?'<div class="muted">kritis</div>':d.rx_power!==null&&d.rx_power<=rxAtt?'<div class="muted">perhatian</div>':''}</td>
  <td>${fmtSsids(d)}</td>
  <td><b>${d.wifi_clients_total ?? 0}</b><div class="muted">WiFi${d.connected_total?` · ${d.connected_total} terdaftar`:''}</div></td>
  <td class="hide-m">${fmtTime(d.last_inform)}${d.online?'':'<div class="muted">offline '+fmtDur(d.offline_duration_sec)+'</div>'}</td>
  <td>${me && me.role==='viewer' ? '' : `<button class="primary" data-summon="${esc(d.serial)}" onclick="task('${escJs(d.serial)}','summon')">Summon</button>`}
  <button onclick="showDetail('${escJs(d.serial)}')">Detail</button></td>
</tr>`).join('');
}
let loadSeq = 0, loadBusy = false, loadPending = false;
async function load(){
  if(loadBusy){ loadPending = true; return; }
  loadBusy = true;
  const seq = ++loadSeq;
  const q = document.getElementById('q').value.trim();
  const refreshBtn=document.getElementById('refresh'); if(refreshBtn){refreshBtn.disabled=true;refreshBtn.textContent='Memuat…';
    setTimeout(()=>{const b=document.getElementById('refresh'); if(b&&b.disabled){b.disabled=false;b.textContent='Muat ulang'; loadBusy=false;}},25000);}
  document.getElementById('monCount').textContent='Memuat data…';
  if(q && !lastDevices.length) document.getElementById('rows').innerHTML =
    '<tr><td colspan="8" class="muted">Mencari “'+esc(q)+'”…</td></tr>';
  try{
    const dash = await api('/api/dashboard?q=' + encodeURIComponent(q), {timeoutMs:20000});
    if(seq !== loadSeq) return; // hasil basi, pencarian lebih baru menang
    lastDash = dash; const stats = dash.stats, devices = dash.devices;
    // Dashboard/alarm/peta dari SEMUA modem; search hanya Monitoring.
    renderDashboard(stats, dash.all_devices || devices, dash);
    const banner = document.getElementById('clusterBanner');
    if(stats.offline_cluster >= 5){
      banner.style.display = 'block';
      banner.textContent = 'Peringatan: ' + stats.offline_cluster +
        ' modem offline berdekatan waktunya — dugaan gangguan area/OLT/listrik. Periksa OLT dan area terdampak.';
    } else banner.style.display = 'none';
    lastMonDevices = devices;
    renderMonitoring();
  }catch(e){
    if(seq === loadSeq){document.getElementById('rows').innerHTML = '<tr><td colspan="8" class="muted">Gagal memuat: ' + esc(e.message) + ' — klik Refresh untuk coba lagi.</td></tr>';
      document.getElementById('monCount').textContent='Gagal memuat';}
  }finally{
    loadBusy = false;
    const b=document.getElementById('refresh');
    if(b){b.disabled=false;b.textContent='Muat ulang';}
    if(loadPending){ loadPending=false; load(); }
  }
}
let openDetailSerial = null; let detailSeq = 0;
async function showDetail(serial, preserve){
  openDetailSerial = serial;
  const seq = ++detailSeq;
  const el = document.getElementById('detail');
  const scroll = preserve ? el.scrollTop : 0;
  if(!preserve){ openSheet(el); el.innerHTML='<h2>Detail modem</h2><p class="muted">Memuat…</p>'; }
  let d;
  try{ d = await api('/api/devices/' + encodeURIComponent(serial)); }
  catch(e){ if(seq===detailSeq && !preserve)
    el.innerHTML='<h2>Detail modem</h2><p class="muted">Gagal memuat: '+esc(e.message)+'</p>';
    return; }
  if(seq !== detailSeq) return; // klik modem lain lebih baru menang
  const kv = (k,v) => `<div class="kv"><span>${k}</span><b>${esc(v ?? '-')}</b></div>`;
  const kvHtml = (k,v) => `<div class="kv"><span>${k}</span><b>${v}</b></div>`;
  el.innerHTML = `<h2>${esc(d.name || d.product_class)} <span class="muted">${esc(d.serial)}</span></h2>
    <div class="muted">${statusText(d)} · terakhir inform ${fmtTime(d.last_inform)} · profil ${esc(d.profile)}</div>
    <div class="grid">
      ${kvHtml('Redaman / RX optik', fmtRx(d.rx_power))}
      ${kv('TX optik', d.tx_power===null?null:Number(d.tx_power).toFixed(1)+' dBm')}
      ${kv('Suhu', d.temperature===null?null:Number(d.temperature).toFixed(1)+' °C'+(d.temperature>65?' (panas!)':''))}
      ${kv('PPPoE', d.pppoe_username)}${kv('Status PPPoE', d.pppoe_status)}
      ${d.pppoe_changed_at?kv('PPPoE berubah (modem ganti/pindah?)', (d.pppoe_previous||'-')+' → '+d.pppoe_username+' · '+fmtTime(d.pppoe_changed_at)):''}
      ${kv('WAN IP', d.wan_ip)}
      ${(d.ssids||[]).length ? d.ssids.map(x=>kv(x.label, x.ssid+' ('+x.clients+' device · '+(x.enabled===false?'nonaktif':x.enabled===true?'aktif':'status belum terbaca')+')')).join('') : kv('SSID 2,4 GHz', d.ssid_24)+kv('SSID 5 GHz', d.ssid_5)}
      ${kv('Firmware', d.firmware)}${kv('Uptime modem', !d.uptime_sec?null:fmtDur(d.uptime_sec))}${kv('Uptime PPPoE', d.pppoe_uptime_sec?fmtDur(d.pppoe_uptime_sec):(d.pppoe_status==='Connected'?'Connected, uptime belum dilaporkan modem':'belum terbaca'))}
      ${kv('MAC', d.mac_address)}${kv('Port PON OLT', d.olt_port)}${kv('Status OLT', d.olt_status||(d.online?'Online (inform modem)':'Offline (inform modem)'))}${kv('Jarak ONU-OLT', (d.distance_olt_m??d.distance_m)?(d.distance_olt_m??d.distance_m)+' m':'belum terbaca (OLT SNMP belum terhubung)')}${kv('ODP', d.odp||'belum diisi')}${kv('Jarak ONU-ODP', d.distance_odp_m!=null?d.distance_odp_m+' m':'belum terbaca (koordinat ONU/ODP belum lengkap)')}${kv('Sumber RX', d.rx_source||(d.rx_power!==null&&d.rx_power!==undefined?'Modem (TR-069)':'RX belum terbaca'))}${kv('VLAN', d.vlan_id)}${kv('Mode PON', d.pon_mode)}
      ${kv('Total device WiFi terhubung', d.wifi_clients_total)}
    </div>
    ${(d.ssids_other||[]).length ? '<div class="muted">SSID lain: ' + d.ssids_other.map(x=>esc(x.label)+': <b>'+esc(x.ssid)+'</b> ('+x.clients+' device)').join(' · ') + '</div>' : ''}
    ${(d.connected_devices||[]).length ? `<div class="muted">Perangkat terhubung (jalur AssociatedDevice/Hosts, belum terbukti di modem asli):</div>
    <table><thead><tr><th>Hostname</th><th>MAC</th><th>IP</th><th>Terhubung lewat</th><th>Sinyal WiFi</th><th>Terakhir terlihat</th></tr></thead><tbody>
    ${d.connected_devices.map(c=>`<tr><td>${esc(c.hostname||'-')}</td><td>${esc(c.mac||'-')}</td><td>${esc(c.ip||'-')}</td><td>${c.ssid?esc(c.ssid_label||'')+' · '+esc(c.ssid):esc(c.interface||'LAN')}</td><td>${esc(c.signal||'-')}</td><td>${fmtTime(c.updated_at)}${c.stale?' <span class="muted">(stale)</span>':''}</td></tr>`).join('')}
    </tbody></table>` : '<p class="muted">Daftar perangkat per hostname/MAC/IP belum terbukti dari modem ini; yang tercatat jumlah asosiasi WiFi per SSID.</p>'}
    <h3>Riwayat RX 24 jam</h3>
    ${rxGraph(d.rx_history||[])}
    <h3>Nama pelanggan &amp; pairing Billing</h3>
    <div class="editgrid">
      <div><label>Nama pelanggan</label><input type="text" id="editName" value="${esc(d.name||'')}"></div>
      <div><label>Tag / area</label><input type="text" id="editTag" value="${esc(d.tag||'')}"></div>
      <div><label>ID pelanggan Billing</label><input type="text" id="editBilling" value="${esc(d.billing_customer_id||'')}"></div>
      <div><label>Latitude (peta)</label><input type="text" id="editLat" value="${d.latitude ?? ''}" placeholder="-7.123456"></div>
      <div><label>Longitude (peta)</label><input type="text" id="editLng" value="${d.longitude ?? ''}" placeholder="109.123456"></div>
      <div><label>ODP</label><input type="text" id="editOdp" value="${esc(d.odp||'')}" placeholder="mis. ODP-MDM-01"></div>
    </div>
    <button class="primary" onclick="saveMeta('${escJs(d.serial)}')">Simpan nama/tag/pairing</button>
    <h3>Ganti SSID / sandi WiFi per SSID</h3>
    <div class="actions">
      ${(d.ssids||[]).map(x=>`<span><button onclick="setSsid('${escJs(d.serial)}',${x.wlan_index},'${escJs(x.label)}',decodeURIComponent('${encodeURIComponent(x.ssid).replace(/'/g,'%27')}'))">Nama ${esc(x.label)}: <b>${esc(x.ssid)}</b></button>
      <button onclick="setWifiPass('${escJs(d.serial)}',${x.wlan_index},'${escJs(x.label)}: '+decodeURIComponent('${encodeURIComponent(x.ssid).replace(/'/g,'%27')}'))">Sandi ${esc(x.label)}: <b>${esc(x.ssid)}</b></button></span>`).join('')}
    </div>
    <div class="actions">
      <button class="primary" data-summon="${esc(d.serial)}" onclick="task('${escJs(d.serial)}','summon')">Summon / refresh</button>
      <button class="danger" onclick="confirmReboot('${escJs(d.serial)}')">Reboot modem</button>
    </div>
    <h3>Riwayat inform terakhir</h3>
    ${(d.inform_history||[]).length ? d.inform_history.map(x=>'<div class="muted">'+fmtTime(x.created_at)+' · '+esc(x.event||'-')+' · '+esc(x.remote_ip)+'</div>').join('') : '<p class="muted">Belum ada catatan inform (fitur log baru).</p>'}
    <h3>Riwayat tugas modem ini</h3>
    ${(d.tasks||[]).length ? `<table><thead><tr><th>#</th><th>Tugas</th><th>Status</th><th>Oleh</th><th>Dibuat</th><th>Selesai</th><th>Hasil</th></tr></thead><tbody>
      ${d.tasks.map(t=>`<tr><td>${t.id}</td><td>${esc(kindLabel(t.kind))}</td><td>${esc(statusLabel(t.status))}</td><td>${esc(t.created_by)}</td><td>${fmtTime(t.created_at)}</td><td>${fmtTime(t.finished_at)}</td><td>${esc(t.result||'-')}</td></tr>`).join('')}
      </tbody></table>` : '<p class="muted">Belum ada tugas untuk modem ini.</p>'}
    <p class="muted">Tugas dikirim saat modem membuka sesi CWMP berikutnya (inform berkala atau connection request).</p>`;
  if(preserve) el.scrollTop = scroll;
  if(me && me.role==='viewer'){
    el.querySelectorAll('button').forEach(b=>{
      if(!b.classList.contains('close-x')) b.style.display='none'; });
    el.querySelectorAll('input').forEach(i=>{ i.disabled=true; });
  }
}
const taskInFlight = new Set();
async function task(serial, kind, extra){
  const key = serial + ':' + kind;
  if(taskInFlight.has(key)){ toast('Tugas ' + kind + ' untuk ' + serial + ' sedang dikirim, tidak didobelkan.'); return; }
  taskInFlight.add(key);
  document.querySelectorAll('[data-summon="' + serial + '"]').forEach(b=>b.disabled=true);
  try{
    const body = Object.assign({kind}, extra||{});
    const r = await api('/api/devices/' + encodeURIComponent(serial) + '/tasks', {method:'POST', body: JSON.stringify(body)});
    toast(kind==='summon' && r.groups===0
      ? 'Summon ' + serial + ' sudah antre (' + (r.pending ?? 1) + ' tugas), tidak didobelkan.'
      : 'Tugas ' + kind + ' ' + serial + ' diantrekan, dieksekusi pada sesi modem berikutnya.');
    load();
  }catch(e){ toast('Gagal antre tugas ' + kind + ': ' + e.message); }
  finally{
    taskInFlight.delete(key);
    document.querySelectorAll('[data-summon="' + serial + '"]').forEach(b=>b.disabled=false);
  }
}
async function confirmReboot(serial){
  if(await askConfirm('Reboot modem '+serial+' sekarang? Pelanggan akan terputus sebentar.',
      {title:'Reboot modem',ok:'Ya, reboot'})) task(serial,'reboot');}
async function setSsid(serial, idx, label, current){
  const v = await askConfirm('Nama SSID baru untuk '+(label||'SSID')+':',
    {title:'Ganti nama SSID',input:true,value:current||'',ok:'Simpan SSID',
     validate:x=>x.trim()&&x.trim().length<=32?'':'Nama SSID wajib diisi, maksimal 32 karakter.'});
  if(v!==null) task(serial,'set_ssid',{ssid:v.trim(), wlan_index:idx});}
async function setWifiPass(serial, idx, label){
  const v = await askConfirm('Sandi WiFi baru untuk '+(label||'SSID')+
    ' (min. 8 karakter). Device pelanggan harus login ulang.',
    {title:'Ganti sandi WiFi',input:true,password:true,ok:'Simpan sandi',
     validate:x=>x.length>=8&&x.length<=63?'':'Sandi WiFi harus 8–63 karakter.'});
  if(v!==null) task(serial,'set_wifi_password',{password:v, wlan_index:idx});}
function rxGraph(hist){
  if(!hist.length) return '<p class="muted">Belum ada sampel RX. Sampel tercatat tiap inform/summon sesudah RX terbaca.</p>';
  const vals=hist.map(h=>h.rx_power);
  const min=Math.min(...vals,rxCrit-2), max=Math.max(...vals,-15);
  const X=i=>hist.length===1?300:44+i/(hist.length-1)*532;
  const Y=v=>112-(v-min)/(max-min)*88;
  const pts=hist.map((h,i)=>X(i).toFixed(1)+','+Y(h.rx_power).toFixed(1)).join(' ');
  const dots=hist.map((h,i)=>`<circle cx="${X(i).toFixed(1)}" cy="${Y(h.rx_power).toFixed(1)}" r="3" fill="var(--accent)"><title>${fmtTime(h.created_at)}: ${Number(h.rx_power).toFixed(1).replace('.',',')} dB</title></circle>`).join('');
  const last=vals[vals.length-1], lo=Math.min(...vals), hi=Math.max(...vals);
  const thr=(v,c,l)=>v>=min&&v<=max?`<line x1="44" y1="${Y(v).toFixed(1)}" x2="576" y2="${Y(v).toFixed(1)}" stroke="${c}" stroke-dasharray="5 4"/><text x="48" y="${(Y(v)-4).toFixed(1)}" fill="${c}" font-size="10">${l} ${String(v).replace('.',',')} dB</text>`:'';
  return `<div class="muted">Terbaru ${String(last.toFixed(1)).replace('.',',')} dB · terendah ${String(lo.toFixed(1)).replace('.',',')} · tertinggi ${String(hi.toFixed(1)).replace('.',',')} · ${hist.length} sampel/24 jam (tiap inform/summon)</div>
  <svg viewBox="0 0 600 132" style="width:100%;max-width:600px;background:var(--bg);border:1px solid var(--line);border-radius:10px">
    <text x="4" y="28" fill="var(--muted)" font-size="10">${String(max.toFixed(0))} dB</text>
    <text x="4" y="112" fill="var(--muted)" font-size="10">${String(min.toFixed(0))} dB</text>
    ${thr(rxAtt,'var(--warn)','perhatian')}${thr(rxCrit,'var(--danger)','kritis')}
    <polyline fill="none" stroke="var(--accent)" stroke-width="2.5" points="${pts}"/>${dots}
    <text x="44" y="128" fill="var(--muted)" font-size="10">${new Date((hist[0].created_at)*1000).toLocaleString('id-ID',{day:'2-digit',month:'2-digit',hour:'2-digit',minute:'2-digit'})}</text>
    <text x="470" y="128" fill="var(--muted)" font-size="10">${new Date((hist[hist.length-1].created_at)*1000).toLocaleString('id-ID',{day:'2-digit',month:'2-digit',hour:'2-digit',minute:'2-digit'})} (sekarang)</text>
  </svg>`;
}
async function saveMeta(serial){
  const latV=document.getElementById('editLat').value.trim(),lngV=document.getElementById('editLng').value.trim();
  const lat=latV===''?null:Number(latV.replace(',','.')),lng=lngV===''?null:Number(lngV.replace(',','.'));
  if((lat!==null&&!Number.isFinite(lat))||(lng!==null&&!Number.isFinite(lng))){alert('Latitude/longitude harus angka.');return;}
  if((lat!==null&&!(lat>=-90&&lat<=90))||(lng!==null&&!(lng>=-180&&lng<=180))){alert('Latitude -90..90, longitude -180..180.');return;}
  if((lat===null)!==(lng===null)){alert('Latitude dan longitude isi dua-duanya atau kosongkan dua-duanya.');return;}
  try{ await api('/api/devices/' + encodeURIComponent(serial), {method:'PATCH', body: JSON.stringify({
    name: document.getElementById('editName').value.trim(),
    tag: document.getElementById('editTag').value.trim(),
    billing_customer_id: document.getElementById('editBilling').value.trim(),
    latitude: document.getElementById('editLat').value.trim()==='' ? null
      : lat,
    longitude: document.getElementById('editLng').value.trim()==='' ? null
      : lng,
    odp: document.getElementById('editOdp').value.trim()
  })}); }catch(e){alert('Gagal menyimpan: '+e.message);return;}
  alert('Nama/tag/pairing Billing tersimpan.');
  load(); showDetail(serial);
}
let histRows=[],histPage=0;
async function showHistory(){
  const el = document.getElementById('history'); openSheet(el);
  el.innerHTML='<h2>Riwayat tugas semua modem</h2><p class="muted">Memuat riwayat…</p>';
  histRows = await api('/api/tasks?limit=500'); histPage=0; renderHistory();
}
function renderHistory(){
  const el=document.getElementById('history');
  const q=(document.getElementById('histQ')?.value||'').trim().toLowerCase();
  const st=document.getElementById('histStatus')?.value||'semua';
  const kind=document.getElementById('histKind')?.value||'semua';
  const rows=histRows.filter(t=>(st==='semua'||t.status===st)&&(kind==='semua'||t.kind===kind)&&
    (!q||[t.serial,t.name,t.product_class,t.kind,t.status,t.created_by,t.result].join(' ').toLowerCase().includes(q)));
  const p=pageSlice(rows,histPage);histPage=p.page;
  const kinds=[...new Set(histRows.map(t=>t.kind))].sort();
  el.innerHTML=`<h2>Riwayat tugas semua modem</h2>
  <div class="filters"><input type="search" id="histQ" placeholder="Cari serial, nama, hasil..." value="${esc(q)}">
  <select id="histStatus"><option value="semua">Semua status</option>${['pending','sent','done','failed'].map(x=>`<option ${st===x?'selected':''}>${x}</option>`).join('')}</select>
  <select id="histKind"><option value="semua">Semua tugas</option>${kinds.map(x=>`<option ${kind===x?'selected':''}>${esc(x)}</option>`).join('')}</select></div>
  ${p.rows.length?`<table><thead><tr><th>#</th><th>Modem</th><th>Tugas</th><th>Status</th><th>Oleh</th><th>Dibuat</th><th>Selesai</th><th>Hasil</th></tr></thead><tbody>
  ${p.rows.map(t=>`<tr><td>${t.id}</td><td>${esc(t.name||t.pppoe_username||t.product_class||t.serial)}<div class="muted">${esc(t.serial)}</div></td><td>${esc(t.kind)}</td><td>${esc(t.status)}</td><td>${esc(t.created_by)}</td><td>${fmtTime(t.created_at)}</td><td>${fmtTime(t.finished_at)}</td><td>${esc(t.result||'-')}</td></tr>`).join('')}
  </tbody></table>`:'<p class="muted">Tidak ada tugas pada filter ini.</p>'}
  <div class="pager"><button id="histPrev">‹ Sebelumnya</button><span class="muted">${pagerText(p)}</span><button id="histNext">Berikutnya ›</button></div>`;
  document.getElementById('histQ').addEventListener('input',e=>{histPage=0;const v=e.target.value;renderHistory();const n=document.getElementById('histQ');n.focus();n.setSelectionRange(v.length,v.length);});
  document.getElementById('histStatus').addEventListener('change',()=>{histPage=0;renderHistory();});
  document.getElementById('histKind').addEventListener('change',()=>{histPage=0;renderHistory();});
  document.getElementById('histPrev').disabled=p.page<=0;document.getElementById('histNext').disabled=p.page>=p.pages-1;
  document.getElementById('histPrev').addEventListener('click',()=>{histPage--;renderHistory();});
  document.getElementById('histNext').addEventListener('click',()=>{histPage++;renderHistory();});
}
let timer;
function gotoFilter(f){ const q=document.getElementById('q'); if(q)q.value='';activeFilter=f;monPage=0;
 document.querySelectorAll('#filters [data-filter]').forEach(x=>x.classList.toggle('active',x.dataset.filter===f));
 switchView('monitoring'); if(lastMonDevices.length)renderMonitoring(); else load();}
function resetMonFilter(){activeFilter='semua';monPage=0;
 document.querySelectorAll('#filters [data-filter]').forEach(x=>x.classList.toggle('active',x.dataset.filter==='semua'));}
document.getElementById('q').addEventListener('input', () => { resetMonFilter();
  if(document.getElementById('q').value.trim()) switchView('monitoring');
  clearTimeout(timer); timer = setTimeout(load, 350); });
document.getElementById('q').addEventListener('keydown', e => {
  if(e.key === 'Enter'){ e.preventDefault(); resetMonFilter(); switchView('monitoring');
    clearTimeout(timer); load(); } });
document.getElementById('refresh').addEventListener('click', load);
setInterval(()=>{ const b=document.getElementById('refresh');
  if(b && b.disabled && !loadBusy){ b.disabled=false; b.textContent='Muat ulang'; } }, 5000);
document.getElementById('monPrev').addEventListener('click',()=>{monPage=Math.max(0,monPage-1);renderMonitoring();});
document.getElementById('monNext').addEventListener('click',()=>{monPage++;renderMonitoring();});
document.querySelectorAll('#filters [data-filter]').forEach(b =>
  b.addEventListener('click', () => {
    activeFilter = b.dataset.filter; monPage=0;
    document.querySelectorAll('#filters [data-filter]').forEach(x =>
      x.classList.toggle('active', x === b));
    if(lastMonDevices.length) renderMonitoring(); else load();
  }));
document.getElementById('sort').addEventListener('change', ()=>{monPage=0;if(lastMonDevices.length)renderMonitoring();else load();});
document.getElementById('exportCsv').addEventListener('click', () =>
  download('/api/export.csv','acs-gobesnet-modem.csv').catch(e=>alert('Export gagal: '+e.message)));
document.getElementById('backupDb').addEventListener('click', async () => {
  if(await askConfirm('Unduh backup database ACS sekarang?',{title:'Backup database',ok:'Unduh'}))
    download('/api/backup.db','gobesnet-acs-backup.db').catch(e=>alert('Backup gagal: '+e.message));
});
document.getElementById('themeBtn').addEventListener('click', () => {
  const next = document.documentElement.dataset.theme === 'light' ? 'dark' : 'light';
  document.documentElement.dataset.theme = next;
  try{localStorage.setItem('acs_theme', next)}catch(e){};
});
document.getElementById('summonIncomplete').addEventListener('click', async () => {
  const nInc=(lastDevices||[]).filter(d=>d.incomplete&&d.online).length;
  if(!await askConfirm('Summon '+nInc+' modem online yang datanya belum lengkap? Satu tugas per modem, dieksekusi pada sesi inform berikutnya.',{title:'Summon massal',ok:'Ya, summon'})) return;
  const r = await api('/api/summon-incomplete', {method:'POST', body:'{}'});
  toast(r.queued + ' dari ' + (r.total_incomplete ?? nInc) + ' modem belum lengkap diantrekan summon'
    + (r.already_queued ? ', ' + r.already_queued + ' sudah antre (tidak didobelkan)' : '')
    + '. Pantau turunnya di filter Belum Lengkap.');
  load();
});
document.getElementById('firmwareBtn').addEventListener('click', async () => {
  const el = document.getElementById('firmware'); openSheet(el); el.innerHTML='<h2>Ringkasan firmware per model</h2><p class="muted">Memuat…</p>';
  const rows = await api('/api/firmware-summary');
  el.innerHTML = '<h2>Ringkasan firmware per model</h2>' + (rows.length
    ? `<table><thead><tr><th>Model</th><th>Firmware</th><th>Jumlah modem</th></tr></thead><tbody>
       ${rows.map(r=>`<tr><td>${esc(r.model||r.product_class)}</td><td>${esc(r.firmware)}</td><td>${r.count}</td></tr>`).join('')}
       </tbody></table>` : '<p class="muted">Belum ada modem.</p>');
});
document.getElementById('areaBtn').addEventListener('click', async () => {
  const el = document.getElementById('report');
  openSheet(el); el.innerHTML='<h2>Ringkasan per area/tag</h2><p class="muted">Memuat…</p>';
  const rows = (lastDash && lastDash.area_summary) || await api('/api/area-summary');
  el.innerHTML = '<h2>Ringkasan per area/tag</h2>' + (rows.length
    ? `<table><thead><tr><th>Area/tag</th><th>Total</th><th>Online</th><th>Offline</th><th>RX kritis</th></tr></thead><tbody>
       ${rows.map(r=>`<tr><td>${esc(r.tag)}</td><td>${r.total}</td><td>${r.online}</td><td>${r.offline}</td><td>${r.rx_critical}</td></tr>`).join('')}
       </tbody></table>` : '<p class="muted">Belum ada modem.</p>');
});
document.getElementById('reportBtn').addEventListener('click', async () => {
  const el = document.getElementById('report'); openSheet(el); el.innerHTML='<h2>Laporan harian</h2><p class="muted">Memuat…</p>';
  const r = await api('/api/daily-report');
  const list = (title, arr) => '<h3>' + title + ' (' + arr.length + ')</h3><div class="muted">Menampilkan ' + arr.length + ' dari ' + arr.length + ' baris</div>' + (arr.length
    ? `<table><thead><tr><th>Modem</th><th>Area</th><th>RX</th><th>Terakhir inform</th></tr></thead><tbody>
       ${arr.map(d=>`<tr><td>${esc(d.name||d.product_class)}<div class="muted">${esc(d.serial)}</div></td><td>${esc(d.tag||'-')}</td><td>${fmtRx(d.rx_power)}</td><td>${fmtTime(d.last_inform)}</td></tr>`).join('')}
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
  const el = document.getElementById('users'); openSheet(el); el.innerHTML='<h2>Pengguna panel</h2><p class="muted">Memuat…</p>';
  const users = await api('/api/users');
  el.innerHTML = `<h2>Pengguna panel</h2>
  <div class="muted">Admin: semua. Teknisi: lihat, summon, reboot, ganti SSID/sandi WiFi
  (tanpa pengguna, backup, export, kredensial PPPoE). Viewer: hanya lihat.
  Area/tag: teknisi/viewer hanya melihat modem dengan tag itu (kosong = semua area).
  Akun baru/reset wajib ganti password saat login pertama.</div>
  <table><thead><tr><th>Username</th><th>Password</th><th>Peran</th><th>Area/tag</th><th>Aktif</th><th>Login terakhir</th><th></th></tr></thead><tbody>
  ${users.map(u=>`<tr>
    <td><b>${esc(u.username)}</b>${me&&u.username===me.username?'<div class="muted">akun Anda</div>':''}${u.must_change?'<div class="muted">wajib ganti password</div>':''}</td>
    <td class="muted">••••••••</td>
    <td><select id="role-${esc(u.username)}" ${me&&u.username===me.username?'disabled title="Tidak bisa mengubah peran akun sendiri"':''}>
      ${['admin','teknisi','viewer'].map(r=>`<option value="${r}" ${u.role===r?'selected':''}>${r}</option>`).join('')}
    </select></td>
    <td><input type="text" id="areas-${esc(u.username)}" value="${esc(u.areas||'')}" placeholder="mis. RT015,RT016"></td>
    <td><input type="checkbox" id="active-${esc(u.username)}" ${u.active?'checked':''} ${me&&u.username===me.username?'disabled title="Tidak bisa menonaktifkan akun sendiri"':''}></td>
    <td>${fmtTime(u.last_login)}</td>
    <td class="user-actions"><button onclick="saveUser('${escJs(u.username)}')">Edit/Simpan</button>
    ${me&&u.username===me.username?'<span class="muted">ganti sandi sendiri lewat login</span>':`<button onclick="resetUser('${escJs(u.username)}')">Reset password</button>`}
    ${me&&u.username===me.username?'<span class="muted">tidak bisa hapus diri</span>':`<button class="danger" onclick="deleteUser('${escJs(u.username)}')">Hapus</button>`}</td>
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
  const np=document.getElementById('newPass'); if(np) np.type='password';
}
async function addUser(){
  const username = document.getElementById('newUser').value.trim();
  const password = document.getElementById('newPass').value;
  if(!/^[A-Za-z0-9._-]{3,32}$/.test(username) || password.length < 8){ alert('Username 3-32 karakter huruf/angka/titik/strip/garis bawah, password minimal 8.'); return; }
  await api('/api/users', {method:'POST', body: JSON.stringify({
    username, password,
    role: document.getElementById('newRole').value,
    areas: document.getElementById('newAreas').value.trim()})});
  alert('Pengguna ' + username + ' dibuat. Ia wajib ganti password saat login pertama.');
  showUsers();
}
async function saveUser(username){
  if(me&&username===me.username && document.getElementById('role-'+username).value!==me.role){alert('Tidak bisa mengubah peran akun sendiri.');return;}
  try{ await api('/api/users/' + encodeURIComponent(username), {method:'PATCH', body: JSON.stringify({
    role: document.getElementById('role-' + username).value,
    areas: document.getElementById('areas-' + username).value.trim(),
    active: document.getElementById('active-' + username).checked})}); }catch(e){alert('Gagal menyimpan pengguna: '+e.message);return;}
  alert('Pengguna ' + username + ' tersimpan.');
  showUsers();
}
async function resetUser(username){
  if(me&&username===me.username){alert('Tidak bisa reset password akun sendiri dari menu ini.');return;}
  const password = await askConfirm('Password baru untuk ' + username + ' (min. 8 karakter). Ia wajib ganti saat login berikutnya:',{title:'Reset password',input:true,password:true,ok:'Reset',validate:v=>v.length>=8?'':'Password minimal 8 karakter.'});
  if(password===null) return;
  await api('/api/users/' + encodeURIComponent(username) + '/reset-password',
    {method:'POST', body: JSON.stringify({password})});
  alert('Password ' + username + ' direset.');
  showUsers();
}
async function deleteUser(username){
  if(me&&username===me.username){alert('Tidak bisa menghapus akun sendiri.');return;}
  if(!await askConfirm('Hapus pengguna ' + username + '? Sesi loginnya langsung berakhir.',{title:'Hapus pengguna',ok:'Ya, hapus'})) return;
  await api('/api/users/' + encodeURIComponent(username), {method:'DELETE'});
  showUsers();
}
let updatePollTimer = null;
async function showUpdateStatus(firstMsg){
  const el = document.getElementById('updateSheet');
  el.innerHTML = '<h2>Update satu klik</h2><p id="updateState"></p>' +
    '<pre id="updateLog" style="white-space:pre-wrap;max-height:46vh;overflow:auto;font-size:12px"></pre>';
  document.getElementById('updateState').textContent = firstMsg || '';
  openSheet(el);
  const tick = async () => {
    try {
      const st = await api('/api/update/status');
      const el = document.getElementById('updateState');
      const lg = document.getElementById('updateLog');
      if(!el || !lg){ clearInterval(updatePollTimer); return; }
      const label = {antre:'Antre — menunggu unit update…', berjalan:'Berjalan…',
        berhasil:'BERHASIL', gagal:'GAGAL', rollback:'ROLLBACK (versi lama dipulihkan)',
        belum_pernah:'Belum pernah update'}[st.state] || st.state;
      el.textContent = label + (st.message ? ' — ' + st.message : '') +
        (st.updated ? ' (' + st.updated + ')' : '');
      lg.textContent = st.log || '(log belum ada)';
      lg.scrollTop = lg.scrollHeight;
      if(st.state === 'berhasil'){ clearInterval(updatePollTimer);
        el.textContent += ' Panel dimuat ulang…';
        setTimeout(() => location.reload(), 2500); }
      if(st.state === 'gagal' || st.state === 'rollback')
        clearInterval(updatePollTimer);
    } catch(e) {
      const el = document.getElementById('updateState');
      if(el) el.textContent = 'Panel terputus (service restart?) — mencoba lagi…';
    }
  };
  clearInterval(updatePollTimer);
  tick(); updatePollTimer = setInterval(tick, 3000);
}
document.getElementById('updateBtn').addEventListener('click', async () => {
  const ok = await askConfirm('Update ACS dari GitHub sekarang? Arsip diverifikasi SHA256, binary & database dibackup dulu, rollback otomatis bila health gagal. Panel terputus sesaat saat restart.', {title:'Update satu klik', ok:'Update sekarang'});
  if (!ok) return;
  try {
    const r = await api('/api/update', {method:'POST'});
    showUpdateStatus(r.message || 'Update antre.');
  } catch (e) { alert('Gagal memulai update: ' + e.message); }
});
document.getElementById('rxSettingsBtn').addEventListener('click', async () => {
  const cur = await api('/api/settings');
  const att = await askConfirm('Ambang Perhatian RX dalam dB (mis. -27):',
    {title:'Ambang RX', input:true, value:String(cur.rx_attention_db), ok:'Lanjut', validate:v=>{const n=Number(v.replace(',','.'));return Number.isFinite(n)&&n>=-30&&n<=-20?'':'Ambang perhatian harus angka -30 sampai -20 dB.';}});
  if(att === null) return;
  const crit = await askConfirm('Ambang RX Kritis dalam dB (mis. -28):',
    {title:'Ambang RX', input:true, value:String(cur.rx_critical_db), ok:'Simpan', validate:v=>{const n=Number(v.replace(',','.'));const a=Number(att.replace(',','.'));return Number.isFinite(n)&&n>=-32&&n<=-25&&n<a?'':'Ambang kritis harus angka -32 sampai -25 dB dan lebih kecil dari ambang perhatian.';}});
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
  if(typeof updatePollTimer!=='undefined' && updatePollTimer){
    clearInterval(updatePollTimer); updatePollTimer=null; }
  lastDevices=[]; lastMonDevices=[]; lastAlarms=[]; lastOdp=[];
  const q=document.getElementById('q'); if(q)q.value='';
  document.getElementById('stats').innerHTML = '';
  document.getElementById('rows').innerHTML = '<tr><td colspan="8" class="muted">Sudah keluar.</td></tr>';
  document.getElementById('detail').style.display = 'none';
  document.getElementById('users').style.display = 'none'; closeSheets();
  showLogin('Sudah keluar. Masuk lagi untuk melanjutkan.');
});
(async () => {
  for(let i=0;i<8 && !me;i++){
    try{
      const r = await fetch('/api/me');
      if(r.ok){ me = await r.json(); applyRole(); break; }
      if(r.status === 401) break;
    }catch(e){}
    await sleep(2000);
  }
  if(!me) ensureLogin();
  else if(me.must_change) showChange();
  else { hideLogin(); setPanelVisible(true); }
  switchView((location.hash||'').replace('#/','')||'dashboard',true);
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
    showDetail(openDetailSerial, true).catch(()=>{});
}, 30000);
</script>
</body>
</html>
"#;
