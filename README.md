# ACS Gobes Net

ACS (Auto Configuration Server) TR-069/CWMP milik Gobes Net sendiri:
monitoring dan remote modem pelanggan dalam **satu binary Rust + SQLite**,
tanpa MongoDB dan tanpa Node.js. Ringan untuk STB.

*Created by Cyber004*

## 🚀 Cara Instal di STB (quick install)

Cukup clone, lalu satu perintah instal. Di STB ACS (`server2-acs`, LAN
`192.168.4.52`, ZeroTier `10.243.176.236`):

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet
sudo bash quick-install.sh
```

Script itu memeriksa arsitektur aarch64 dan glibc ≥ 2.34, lalu memasang
service, panel, dan backup harian.

**Login panel memakai username + password** (logo resmi Gobes.Net di
layar login dan header). Akun admin pertama dibuat saat instal pertama:
bila tidak ditentukan, username `admin` dengan password acak
ditampilkan **sekali** di output installer dan **wajib diganti** saat
login pertama. Mau menentukan sendiri:

```bash
ACS_ADMIN_USER=imam ACS_ADMIN_PASSWORD='password-pilihan-imam' sudo -E bash quick-install.sh
```

Update **tidak menimpa** akun/password yang sudah ada. Akun teknisi/
viewer dibuat admin lewat menu **Pengguna** di panel (tambah/edit/
nonaktifkan/hapus, reset password, peran, area/tag tugas).

Token API hanya untuk API Billing di belakang layar, bukan login
manusia: dibuat acak hanya pada instal pertama, pada update berikutnya
**token lama dipertahankan**. Rotasi eksplisit:

```bash
ACS_API_TOKEN='token-unik-buatan-anda' sudo -E bash quick-install.sh
```

Quick install memakai arsip siap pasang
`dist/gobesnet-acs-aarch64.tar.gz` yang ada di repo ini, sesudah
memverifikasi SHA256-nya — **tidak perlu cargo/Rust dan tidak perlu
build**. Bila arsip tidak ada (mis. clone lama), script membangun binary
dari source dengan cargo bila tersedia.

Sesudah instal, verifikasi:

```bash
systemctl status gobesnet-acs
ss -lntp | grep -E '7547|7557'
curl http://127.0.0.1:7557/api/health
journalctl -u gobesnet-acs -f
```

Panel dibuka di `http://192.168.4.52:7557/` (LAN) atau
`http://10.243.176.236:7557/` (ZeroTier). Semua modem sudah menunjuk
`http://10.243.176.236:7547/`, jadi modem inform sendiri dalam ±10 menit
tanpa setting ulang.

Cara arsip manual (alternatif) dan rincian lengkap:
**[`docs/CARA-INSTAL-STB.md`](docs/CARA-INSTAL-STB.md)**.

### Update versi yang sudah terpasang

Di folder clone yang sama di STB:

```bash
git pull
sudo bash quick-install.sh
```

Database modem, akun/password, dan token API Billing yang sudah ada
**dipertahankan apa adanya**; installer
membuat backup pra-pasang lebih dulu. Modem yang data detailnya masih
kosong (RX/SSID/PPPoE/suhu/uptime) akan di-summon otomatis pada inform
berikutnya, jadi detailnya terisi sendiri tanpa perintah manual.

## Fungsi

- **Monitoring modem**: online/offline + offline sejak kapan, terakhir
  inform, redaman/RX dalam dB berwarna (hijau/kuning/merah, perhatian
  ≤ -27 dB, kritis ≤ -28 dB) + grafik riwayat RX 24 jam, TX/suhu,
  model/firmware/serial, WAN IP, PPPoE, uptime modem + PPPoE.
- **4 SSID per modem**: 2,4/5 GHz rumahan (IP LAN lokal router) dan
  2,4/5 GHz voucheran (IP pool MikroTik), dibaca dari semua indeks WLAN
  1–8, berlabel menurut urutan indeks terisi, lengkap jumlah device
  terhubung per SSID dan daftar device (hostname/MAC/IP/SSID/sinyal).
- **Panel**: filter Semua/Online/Offline/RX Kritis/Perhatian RX/Belum
  Lengkap, urut RX terburuk, cari serial/nama/PPPoE/SSID/MAC langsung
  saring, refresh otomatis 30 detik, mode terang/gelap tersimpan, login
  username+password (sesi cookie HttpOnly, rate limit login gagal,
  menu Pengguna khusus admin, peran admin/teknisi/viewer ditegakkan di
  server, teknisi bisa dibatasi area/tag, sesi teknisi keluar sendiri
  sesudah 30 menit diam, audit log siapa login/aksi), banner dugaan gangguan area/OLT/listrik bila banyak
  modem offline bergerombol, ringkasan per area/tag + firmware per model,
  laporan harian, riwayat tugas per modem + global, export CSV, unduh
  backup database, summon semua modem belum lengkap satu klik.
- **Remote router**: summon manual (daftar + detail) dan otomatis,
  refresh berkala bertahap (`ACS_REFRESH_INTERVAL_MIN`, bawaan 60 menit,
  0=mati), reboot, ganti nama SSID + sandi WiFi per SSID, ganti
  PPPoE, edit nama/tag/pairing Billing, deteksi modem ganti/pindah
  (serial sama, PPPoE berubah) tercatat di detail + audit log.
- **Notifikasi opsional** modem offline lama / RX kritis lewat webhook
  Telegram/WA relay (`ACS_NOTIFY_WEBHOOK_URL`, kosong = mati, anti-spam
  6 jam per modem). Webhook harus `http://` relay lokal/LAN.
- **API internal untuk Billing** (port 7557, wajib header token
  `X-Api-Token`): statistik, daftar/detail modem, buat tugas remote.
- **Panel admin sederhana** di port yang sama: statistik, daftar + cari
  modem, detail, tombol aksi dengan konfirmasi. Tidak ada kolom sandi;
  sandi modem tidak pernah ditampilkan.
- **Profil vendor** dari kamus 39 virtual parameter ACS lama: jalur optik
  multi-vendor (Huawei, ZTE, FiberHome, dan lain-lain), PPPoE, WiFi,
  VLAN, mode PON. Lihat `docs/KAMUS-VIRTUAL-PARAMETER.md`.

## Yang sengaja TIDAK ada

AI, Voice AI, Bot WA, Peta ODP, portal pelanggan, donasi. Semua itu sudah
ada di Billing Gobes Net dan tidak diduplikasi di ACS. ACS adalah mesin
kecil di belakang layar; Billing wajah utamanya.

## Status (jujur)

- ✅ Lulus uji lokal dengan simulator modem: 17/17 tes unit (3x),
  95/95 pemeriksaan end-to-end dalam 3 putaran, termasuk summon otomatis,
  4 SSID berlabel, device terhubung, CSV/backup, laporan harian.
- ✅ Modem asli sudah inform ke ACS ini di STB Imam (23 online dalam
  4 menit pertama); kelengkapan data detail per model masih dibuktikan
  bertahap dari panel.
- ✅ Binary aarch64 untuk STB: ±1,6 MB; RAM saat uji simulator ±4,2 MB.
- ⚠️ **Belum terbukti di modem asli.** Pemasangan pertama di STB adalah uji
  nyata pertama: pantau modem yang inform dan bandingkan RX/PPPoE/SSID
  dengan kenyataan, mulai dari kelompok kecil.
- ⚠️ Daftar perangkat terhubung per hostname/MAC/IP: struktur dan parsing
  sudah siap, tetapi kamus lama hanya menghitung jumlah asosiasi, jadi
  daftar ini wajib dibuktikan per model di modem asli.
- ⚠️ Sebagian jalur optik vendor bentuk utuhnya belum terbukti; ditandai di
  kode dan API, tidak dikarang.

## Tahap berikutnya (belum dikerjakan, butuh langkah/izin Imam)

1. Route Cloudflare untuk panel ACS (subdomain + tunnel).
2. Update satu klik dari panel.
3. Integrasi Billing live (ACS dihubungkan ke Billing yang sedang
   melayani pembayaran asli) — hanya dengan izin spesifik + backup dulu.

## Alamat dan port

Semua modem Gobes Net diarahkan ke alamat ACS ini (IP ZeroTier STB ACS):

```
http://10.243.176.236:7547/
```

| Port | Fungsi | Catatan |
|---|---|---|
| `7547` | CWMP/TR-069 untuk modem | Bind semua interface (`0.0.0.0`), termasuk ZeroTier |
| `7557` | API internal + panel admin | Wajib token API; tanpa token API menolak semua |

STB ACS: LAN `192.168.4.52`, ZeroTier `10.243.176.236`. Panel dibuka di
`http://192.168.4.52:7557/` atau `http://10.243.176.236:7557/`.

## Keamanan

- Password akun di-hash PBKDF2-HMAC-SHA256 210.000 iterasi + salt acak;
  sesi cookie HttpOnly, yang disimpan server hanya hash token sesi.
- Token API Billing dibuat saat instal; tidak ada token,
  sandi, atau kredensial asli di repo ini.
- Tanpa token terkonfigurasi, API/panel menolak semua permintaan
  (CWMP modem tetap diterima).
- Sandi pengguna panel disimpan ter-hash dengan salt.
- Sandi WiFi/PPPoE modem tidak pernah ditampilkan di daftar, detail,
  maupun API.
- API internal hanya untuk LAN/ZeroTier + token; jangan diekspos ke
  internet publik tanpa HTTPS dan firewall.

## Dokumentasi

- [`docs/CARA-INSTAL-STB.md`](docs/CARA-INSTAL-STB.md) — instal sendiri di
  STB langkah demi langkah.
- [`docs/RANCANGAN.md`](docs/RANCANGAN.md) — rancangan dan alasan desain.
- [`docs/KAMUS-VIRTUAL-PARAMETER.md`](docs/KAMUS-VIRTUAL-PARAMETER.md) —
  klasifikasi kamus parameter modem dari ACS lama.
- [`docs/TROUBLESHOOTING.md`](docs/TROUBLESHOOTING.md) — modem tidak
  inform, panel tidak terbuka, glibc lama, dan cara membaca log.

## Struktur repo

```
src/      source Rust (CWMP, database, vendor, panel, auth)
tools/    simulator modem + uji end-to-end
quick-install.sh  instal satu perintah sesudah clone
deploy/   install.sh, unit systemd, backup harian, contoh konfigurasi
docs/     panduan instal, rancangan, kamus, troubleshooting
```

Arsip siap pasang `gobesnet-acs-aarch64.tar.gz` (binary STB + installer)
SHA256: `6cf2ad7fd4016186e4404453f8fb0ea0c9151cbe4ee42385ef63605659522d53`.
Arsip itu ada di repo pada `dist/gobesnet-acs-aarch64.tar.gz` dan
dipakai otomatis oleh `quick-install.sh` sesudah clone — lihat bagian
[Cara Instal di STB](#-cara-instal-di-stb) di atas dan
[`docs/CARA-INSTAL-STB.md`](docs/CARA-INSTAL-STB.md).

Uji lokal:

```bash
cargo test
python3 tools/e2e_test.py
```

## Menghubungkan Billing ke ACS Gobes Net (NBI GenieACS)

Billing membaca ACS lewat endpoint kompatibel GenieACS di port yang sama
dengan panel, **7557**: `GET /devices`, `GET /devices/{serial}`,
`POST /devices/{serial}/tasks`, `POST /tasks`, `PUT /devices/{serial}`
(tags). Format device sama seperti ACS lama: `_id`, `_tags`,
`_lastInform`, `_deviceId._SerialNumber`, parameter bersarang `_value`,
dan `VirtualParameters.redaman` / `RXPower` / `pppoeUsername` / `WlanSSID`.

Langkah sederhana di pengaturan ACS/GenieACS Billing:

1. URL ACS: `http://192.168.4.52:7557` (LAN yang sama dengan Billing;
   atau `http://10.243.176.236:7557` lewat ZeroTier).
2. Username: bebas, misalnya `billing`.
3. Password: **token API** ACS (nilai `ACS_API_TOKEN` di
   `/etc/gobesnet-acs/gobesnet-acs.env` STB ACS). Token tidak dibagikan
   ke chat/repo.
4. Simpan, lalu buka daftar device ACS di Billing: jumlah device harus
   sama dengan total modem di panel ACS, bukan nol.

Tugas dari Billing (refresh/summon, reboot, ganti SSID/sandi lewat
`setParameterValues`) masuk antrean dan dieksekusi pada sesi inform
modem berikutnya (maksimal ±10 menit; connection request instan belum
ada). `ACS_NBI_NO_AUTH=1` membuka NBI tanpa autentikasi — berbahaya,
hanya bila Billing lama memang begitu dan port 7557 dibatasi LAN
tepercaya dengan firewall. Bawaan mati.

## Pembaruan 2026-12-17

- Discovery `GetParameterNames`: ACS menelusuri sendiri jalur optik/SSID
  modem yang segmen vendornya tidak dikenal kamus, lalu membaca RX/TX/suhu
  dari jalur yang modem laporkan. SSID dipetakan per band yang modem
  laporkan (2,4/5 GHz), SSID kosong/`"."` disaring, tampil maksimal
  4 label (Rumahan/Voucher) + SSID lain di detail.
- Inform selalu dicatat dulu sebelum tugas apa pun (`inform_log` per
  serial, tampil di detail), koreksi otomatis PeriodicInform 600 detik,
  chip "Terlihat 24 jam".
- Connection request instan ke modem (Digest/Basic dari kredensial CR
  yang modem laporkan) untuk summon/reboot/ganti WiFi; gagal = tetap
  antre sampai inform berikutnya.
- Modal konfirmasi panel sendiri (reboot/ganti SSID/sandi/hapus pengguna),
  detail terbuka ikut refresh 30 detik, panel Pengguna/Riwayat/Ringkasan
  sebagai modal, mode terang terbaca, responsif jendela sempit/HP,
  satu snapshot dashboard (angka sinkron), ambang RX bisa diatur admin.
- Tombol **Update** khusus admin di panel: cek GitHub, verifikasi SHA256
  arsip, backup binary+database, pasang, cek health, rollback otomatis
  bila health gagal. Log di `/opt/gobesnet-acs/update.log`.
- Binary aarch64 statis (static-pie): tidak menuntut versi glibc STB.
## Tampilan panel (NMS)

Panel bergaya NMS modern versi Gobes Net sendiri: sidebar berkelompok
(Dashboard, Monitoring ONU, Alarm, Laporan, Administrasi), kartu
statistik, grafik tren inform 24 jam, donat status ONU, alarm terbaru
(RX kritis/perhatian, offline lama, fault tugas), inventory model,
distribusi RX, kartu Sistem STB & OLT, mode terang/gelap, responsif
HP/desktop. SSID yang ditampilkan hanya yang **enable** di ONU
(enable 2 tampil 2, enable 4 tampil 4). OLT HSGQ tampil dari SNMP asli
bila `ACS_OLT_HOST` + `ACS_OLT_COMMUNITY` diatur; tanpa itu statusnya
jujur "belum terhubung", tanpa angka karangan.
