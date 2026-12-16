# ACS Gobes Net

ACS (Auto Configuration Server) TR-069/CWMP milik Gobes Net sendiri:
monitoring dan remote modem pelanggan dalam **satu binary Rust + SQLite**,
tanpa MongoDB dan tanpa Node.js. Ringan untuk STB.

*Created by Cyber 004*

## 🚀 Cara Instal di STB (quick install)

Cukup clone, lalu satu perintah instal. Di STB ACS (`server2-acs`, LAN
`192.168.4.52`, ZeroTier `10.243.176.236`):

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet
sudo bash quick-install.sh
```

Script itu memeriksa arsitektur aarch64 dan glibc ≥ 2.34, membuat token
API acak sendiri bila `ACS_API_TOKEN` tidak diisi (token ditampilkan
**sekali** di akhir — simpan baik-baik), lalu memasang service, panel,
dan backup harian. Bila mau token buatan sendiri:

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

Database modem dan token yang sudah ada **tidak terhapus**; installer
membuat backup pra-pasang lebih dulu. Modem yang data detailnya masih
kosong (RX/SSID/PPPoE/suhu/uptime) akan di-summon otomatis pada inform
berikutnya, jadi detailnya terisi sendiri tanpa perintah manual.

## Fungsi

- **Monitoring modem**: online/offline, terakhir inform, RX/TX optik, suhu
  transceiver, model/firmware/serial, WAN IP, username PPPoE, SSID
  2,4/5 GHz, uptime, dan jumlah perangkat user yang terhubung per SSID.
- **Remote router**: summon/refresh, reboot, ganti SSID, ganti sandi WiFi,
  ganti username/sandi PPPoE, edit nama/tag, pasangkan modem ke pelanggan
  Billing. Setiap tugas tercatat di audit log.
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

- ✅ Lulus uji lokal dengan simulator modem: 14/14 tes unit, 67/67
  pemeriksaan end-to-end dalam 3 putaran, termasuk summon otomatis
  modem baru tanpa perintah manual.
- ✅ Binary aarch64 untuk STB: ±1,6 MB; RAM saat uji simulator ±4,2 MB.
- ⚠️ **Belum terbukti di modem asli.** Pemasangan pertama di STB adalah uji
  nyata pertama: pantau modem yang inform dan bandingkan RX/PPPoE/SSID
  dengan kenyataan, mulai dari kelompok kecil.
- ⚠️ Daftar perangkat terhubung per hostname/MAC/IP: struktur dan parsing
  sudah siap, tetapi kamus lama hanya menghitung jumlah asosiasi, jadi
  daftar ini wajib dibuktikan per model di modem asli.
- ⚠️ Sebagian jalur optik vendor bentuk utuhnya belum terbukti; ditandai di
  kode dan API, tidak dikarang.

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

- Token API dibuat sendiri oleh pemilik saat instal; tidak ada token,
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
SHA256: `f7faa2c5ef51a7b315a0c0b7e6d786a59e86eac97155305c62c89cdccd8ae025`.
Arsip itu ada di repo pada `dist/gobesnet-acs-aarch64.tar.gz` dan
dipakai otomatis oleh `quick-install.sh` sesudah clone — lihat bagian
[Cara Instal di STB](#-cara-instal-di-stb) di atas dan
[`docs/CARA-INSTAL-STB.md`](docs/CARA-INSTAL-STB.md).

Uji lokal:

```bash
cargo test
python3 tools/e2e_test.py
```
