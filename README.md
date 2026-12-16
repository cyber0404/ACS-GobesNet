# ACS Gobes Net

ACS (Auto Configuration Server) TR-069/CWMP milik Gobes Net sendiri:
monitoring dan remote modem pelanggan dalam **satu binary Rust + SQLite**,
tanpa MongoDB dan tanpa Node.js. Ringan untuk STB.

*Created by Cyber 004*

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

- ✅ Lulus uji lokal dengan simulator modem: 13/13 tes unit, 63/63
  pemeriksaan end-to-end dalam 3 putaran + regresi.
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
deploy/   install.sh, unit systemd, backup harian, contoh konfigurasi
docs/     panduan instal, rancangan, kamus, troubleshooting
```

Arsip siap pasang `gobesnet-acs-aarch64.tar.gz` (binary STB + installer)
SHA256: `94d52427a28e6a28ea719b41698b29324eede3d820ebd4e288c47c4f51869305`.
Bila arsip itu belum ada di repo/release, bangun dari source:

```bash
cargo build --release
ACS_API_TOKEN='token-unik-anda' ./target/release/gobesnet-acs
```

Uji lokal:

```bash
cargo test
python3 tools/e2e_test.py
```
