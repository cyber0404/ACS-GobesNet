<div align="center">

<img src="dist/logo-rust-acs.svg" alt="Gobes Net ACS Logo" width="110" />

# ⚡ Gobes Net ACS

**Server ACS TR-069 / CWMP Single-Binary Berbasis Rust — Pengganti GenieACS Super Ringan untuk ISP**

**Bahasa Indonesia** | [English](README.en.md)

[![Backend](https://img.shields.io/badge/Backend-Rust%20(Tokio%20%2B%20Axum)-orange?style=flat-square)](#)
[![Frontend](https://img.shields.io/badge/Frontend-Vanilla%20JS%20%2B%20CSS%20(Embedded)-f7df1e?style=flat-square)](#)
[![Binary Size](https://img.shields.io/badge/Binary-~9%20MB-00f5b8?style=flat-square)](#)
[![Arch](https://img.shields.io/badge/Target-Armbian%20ARM64%20%7C%20Linux%20x86__64-6366f1?style=flat-square)](#)
[![NBI](https://img.shields.io/badge/GenieACS%20NBI-Port%207557%20Compatible-10b981?style=flat-square)](#)

</div>

---

## 📚 Daftar Isi

- [Tentang Aplikasi](#tentang-aplikasi)
- [Kredit & Atribusi](#kredit-atribusi)
- [Preview Tampilan](#preview-tampilan)
- [Fitur Lengkap](#fitur-lengkap)
  - [Core TR-069 / CWMP Engine](#fitur-cwmp)
  - [GenieACS-Compatible NBI API](#fitur-nbi)
  - [Dashboard & UI Modern](#fitur-dashboard-ui)
  - [Pengaturan Lengkap](#fitur-pengaturan)
  - [Database & Performa](#fitur-database)
- [Daftar Port Default](#daftar-port-default)
- [Cara Install](#cara-install)
  - [Opsi 1 — Binary prebuilt](#opsi-prebuilt)
  - [Opsi 2 — Build dari source](#opsi-source)
  - [Update setelah `git pull`](#update-setelah-git-pull)
- [Manajemen Service & Backup](#manajemen-service-backup)
  - [Service gagal start](#service-gagal-start)
- [Contoh Akses NBI API](#contoh-nbi-api)
- [Keamanan](#keamanan)
- [URL Halaman Admin](#url-halaman-admin)

---

<a id="tentang-aplikasi"></a>
## 📖 Tentang Aplikasi

**Gobes Net ACS** adalah aplikasi **Auto Configuration Server (ACS)** berbasis protokol **TR-069 / CWMP** dengan **seluruh backend ditulis dari nol dalam bahasa Rust** — tanpa Node.js, tanpa Python, dan tanpa MongoDB. Dashboard Web UI-nya adalah **HTML/CSS/JavaScript vanilla** (tanpa framework, tanpa `npm`, tanpa build step) yang di-embed ke dalam binary saat kompilasi.

Seluruh kebutuhan **core TR-069** (CWMP Server, GenieACS-Compatible NBI API, Dashboard Web UI, Import GenieACS, dan Profil Vendor ONT) dikemas dalam **1 file binary tunggal (~9 MB)** + **1 file database SQLite (WAL mode)**. Tidak ada runtime eksternal yang perlu dipasang — cukup binary + SQLite.

### 🧱 Stack & Komposisi Kode

| Komponen | Teknologi | Lokasi |
| :--- | :--- | :--- |
| **Backend ACS (CWMP, NBI API, DB, Vendor Engine)** | Rust (Tokio + Axum + rusqlite) | `src/` |
| **Frontend Dashboard** | Vanilla JavaScript, CSS, HTML (tanpa framework/bundler) | `web/` |
| **Embedding UI ke binary** | `rust-embed` (`#[folder = "web/"]`) | `src/api/mod.rs` |
| **Installer** | Shell script (`install.sh`) | `install.sh` |

> Catatan: statistik bahasa GitHub menunjukkan campuran **Rust + JavaScript + CSS + HTML + Shell** karena kode frontend ikut tersimpan di repo ini. Istilah *single-binary* merujuk pada hasil deploy: seluruh aset `web/` dikompilasi/embed ke dalam binary Rust, dan dijalankan di browser klien tanpa server Node.js atau proses terpisah.

---

<a id="kredit-atribusi"></a>
## 🙏 Kredit & Atribusi




---

| Aspek | Stack Lama (GenieACS + MongoDB + Python) | **Gobes Net ACS (Rust Backend + Embedded UI)** |
| :--- | :--- | :--- |
| **Pemakaian RAM** | Besar (MongoDB + Node.js) | **Ringan, satu binary + SQLite** |
| **Jumlah Service** | 5–6 service terpisah | **1 binary tunggal (`systemd`)** |
| **Database** | MongoDB | **SQLite WAL + connection pool + index** |
| **Instalasi** | Node.js, npm, MongoDB, Python, pip | **Copy 1 file binary & jalankan** |
| **Kompatibilitas NBI** | Port `7557` | **Kompatibel Port `7557` (+ Basic Auth opsional)** |

> Ringan: satu binary Rust + SQLite, tanpa MongoDB. Pemakaian RAM/CPU fleet penuh wajib dibuktikan di server masing-masing.

---

<a id="preview-tampilan"></a>
## 📸 Preview Tampilan

Tampilan **sidebar + topbar**, mode **Dark / Light (aksen coffee)**, responsif mobile, URL persistent, dan *live auto-refresh* 15 detik.

### 1. Dashboard — Ringkasan Jaringan & Sebaran Redaman Optik
Menampilkan total perangkat, online/offline, redaman kritis, antrean task, distribusi vendor, serta sebaran kualitas sinyal RX (Optimal / Baik / Waspada / Kritis) dengan ambang yang bisa diatur di Pengaturan.


### 2. Perangkat ONT — Tabel/Kartu, Filter, Pencarian, Pagination & Tag
Daftar perangkat dengan pagination server-side (25/50/100 per halaman), filter status/vendor, pencarian, tombol Detail, Summon, Tambah Tag, dan Hapus massal.


### 3. Detail Perangkat — 8 Tab Live CRUD
Tab: **Summary, WAN, WLAN, LAN, User, Diagnostik, Semua parameter, Tasks**. Tab `Summary` menampilkan identitas ONT, RX/TX optik, suhu, client WiFi per band (2.4 GHz / 5 GHz), uptime/PON mode, PPPoE, VLAN, tags, dan link Web GUI modem.


### 4. WAN & Port Forwarding — Tambah / Edit / Hapus
Tabel WAN lengkap dengan edit inline, hapus slot WAN, **Tambah WAN**, serta section **Port Forwarding** dengan tombol tambah, edit, dan hapus aturan.


### 5. Pengaturan — Ambang Redaman Optik Manual
Batas **Optimal**, **Baik**, dan **Kritis** (dBm) dapat diubah manual. Nilai ini dipakai dashboard, filter Redaman kritis, meter RX daftar perangkat, dan klasifikasi RX di detail perangkat.


### 6. Pengaturan — Autentikasi NBI & CWMP
Aktifkan/nonaktifkan **Basic Auth** untuk GenieACS NBI (`:7557`) dan CWMP/TR-069 (`:7547`) beserta kredensialnya.


---

<a id="fitur-lengkap"></a>
## ✨ Fitur Lengkap

<a id="fitur-cwmp"></a>
### 1. Core TR-069 / CWMP Engine (`:7547`)
- Mendukung **TR-098 (`InternetGatewayDevice.`)** dan **TR-181 (`Device.`)**.
- RPC lengkap: `Inform`, `GetParameterValues`, `SetParameterValues`, `AddObject`, `DeleteObject`, `Reboot`, `FactoryReset`, `Download` (Push Firmware).
- **Auth CWMP opsional**: tanpa autentikasi atau **Basic Auth** (diatur dari Pengaturan).
- **Summon Instan (Connection Request)**: No-Auth, Basic Auth, dan HTTP Digest (MD5 / SHA-256), fallback kredensial global.
- **Connection Request otomatis**: kredensial dikelola dari Pengaturan global (default `acs` / `acs123`), dibaca dari ONT saat Inform dan disinkronkan saat Auto-sync aktif.
- **Anti-fault `9005` otomatis**: auto-learn subtree `GetParameterValues` dan nama parameter `SetParameterValues` yang ditolak model ONT, lalu melewati parameter tersebut pada request berikutnya. Riwayat task di-prune otomatis (500 terbaru).
- **Refresh otomatis** modul WAN/Optik, WLAN, LAN, Hosts, Device Info, User Interface saat Inform.

<a id="fitur-nbi"></a>
### 2. GenieACS-Compatible NBI API (`:7557`)
- Endpoint: `/devices`, `/devices/{id}`, `/devices/{id}/tasks`, `/devices/{id}/tags/{tag}`, `/presets`, `/provisions`, `/virtual_parameters`, `/files`, `/tasks`, `/faults`.
- Query style GenieACS: `$or`, `$and`, `$nor`, `$regex`/regex literal, `$gt/$gte/$lt/$lte`, `$ne/$in/$nin/$exists`, projection metadata & parameter.
- Tanpa limit default (mendukung `limit`/`skip` eksplisit).
- **Auth NBI opsional**: tanpa autentikasi atau **Basic Auth** (diatur dari Pengaturan); cocok untuk integrasi aplikasi/klien NBI eksternal.
- Kompatibel dengan klien GenieACS NBI eksternal (query search/filter, detail perangkat, edit WiFi/WAN, lookup pelanggan).

<a id="fitur-dashboard-ui"></a>
### 3. Dashboard & UI Modern
- Layout **sidebar + topbar**, **Tema Gelap / Redup / Terang** tersimpan di browser, mobile drawer.
- **URL persistent**: `/dashboard`, `/devices`, `/devices/<id>?tab=wan`, `/faults`, `/acs?tab=tasks`, `/settings`, `/import`, `/profiles`; refresh tetap di halaman yang sama, Back/Forward browser berfungsi.
- **Dua bahasa antarmuka**: Indonesia dan English, dapat diganti lewat tombol bahasa (ikon globe) di topbar maupun halaman login; pilihan tersimpan di browser.
- **Halaman login `/login`** penuh (tanpa dashboard di belakang), redirect kembali ke halaman tujuan setelah login.
- **Pagination server-side** untuk Perangkat, Tasks, Faults, dan parameter device.
- **Tag langsung dari daftar perangkat** (dialog tambah tag, tampil di tabel/kartu; hapus dari detail).
- **Port Forwarding CRUD**: tambah/edit/hapus aturan, auto pilih WAN INTERNET/PPPoE, dukungan parameter standar + ZTE.
- **WAN CRUD**: tambah WAN (PPPoE Routed, FiberHome, Bridge PPP/IP, VLAN, binding LAN/SSID, opsi ZTE F670L), edit inline, hapus WAN.
- **WLAN**: multi-SSID 2.4/5 GHz, edit SSID/password/security/channel/power, daftar client + RSSI.
- **LAN**: IP/DHCP/DNS, status port Ethernet 1–4, daftar host.
- **Diagnostik**: Ping dari ONT, Full Scan root, NTP/Time.
- **Tasks & Semua parameter** dengan pencarian/filter.
- **Semua SSID tampil termasuk nonaktif**, pencarian mencakup semua slot SSID/tag/MAC, filter **Belum lengkap**, dan **Export CSV** sesuai filter.
- **Kesehatan ACS** di Dashboard/Pengaturan: versi, uptime proses, ukuran DB/WAL, antrean, fault, inform terakhir, modem baru, serial duplikat, RX memburuk, inventaris firmware, dan **laporan harian CSV**.
- **Pencarian global** modem/SSID/PPPoE/MAC dari topbar, **catatan teknisi per modem**, dan **label modem siap cetak**.
- **Histori RX ringan** (sampel perubahan/5 menit, retensi 30 hari) dengan grafik di detail perangkat.

<a id="fitur-pengaturan"></a>
### 4. Pengaturan Lengkap
- **Auto-refresh & Periodic Inform global**, pilihan modul refresh.
- **Ambang redaman optik** manual (`Optimal > Baik > Kritis`).
- **Autentikasi NBI & CWMP** (tanpa auth / Basic Auth).
- **Identitas aplikasi & logo** — upload hanya **PNG / JPG / WebP maks 2 MB** (SVG ditolak), otomatis diperkecil & dikompres ke maks 256×256 px agar halaman tetap cepat.
- **Login admin**: wajib login aktif default, ganti password.
- **Keamanan login**: rate limit **maks 5 percobaan gagal**, lockout **15 menit**; mengganti username/password admin langsung **mematikan semua sesi lama**.
- **Bulk provisioning tanpa script**: ubah URL ACS massal, ganti SuperUser Web GUI massal, atur Periodic Inform global, Auto-Set NTP.
- **Vendor Profiles** bawaan untuk ZTE, Huawei, FiberHome, Nokia, CIOT/ZICG/RTEG/CMCC, VSOL, CDATA, Raisecom, BDCOM, Tenda, TP-Link, Netlink, Hioso, dll. Profil bisa **ditambah, diedit, dan dihapus** dari **Pengaturan → Vendor** atau halaman **Profil Vendor**; perubahan disimpan di database sehingga tidak tertimpa saat update/install ulang.

<a id="fitur-database"></a>
### 5. Database & Performa
- SQLite WAL + connection pool (`DB_POOL_SIZE`, default 6), `busy_timeout`, `synchronous=NORMAL`, cache & temp store tuning.
- Index untuk `last_inform`, `rx_power`, `manufacturer`, `vendor_profile`, `tasks(created_at)`, `faults(created_at)`.
- Query daftar/statistik berat dipindah ke `spawn_blocking`.
- Import GenieACS 1-klik via NBI URL.
- **Alarm webhook generik opsional** (nonaktif default) untuk offline/RX kritis dengan cooldown anti-spam, tes kirim, dan secret tersamar; **backup DB otomatis harian** opsional dengan retensi.
- **Task pending bisa dibatalkan, task gagal bisa dicoba lagi** (konfirmasi + audit log); **Faults bisa dicari** per device/kode/pesan.
- **Pratinjau target massal** dan **pratinjau impor GenieACS** sebelum eksekusi.
- **Audit log aksi admin** (maks 5.000 entri) dan **download backup DB** dari Pengaturan → Operasional.
- Secret settings tidak dikembalikan API; password kosong saat simpan berarti mempertahankan nilai lama.

---

<a id="daftar-port-default"></a>
## 🔌 Daftar Port Default

| Port | Layanan | Keterangan |
| :---: | :--- | :--- |
| **`15100`** | Admin Web Dashboard | `http://<IP-SERVER>:15100` |
| **`7547`** | CWMP / TR-069 Server | ACS URL ONT: `http://<IP-SERVER>:7547/` |
| **`7557`** | GenieACS NBI API | NBI & firmware file server untuk integrasi eksternal |

---

<a id="cara-install"></a>
## 🚀 Cara Install

<a id="opsi-prebuilt"></a>
### Opsi 1 — Binary prebuilt (tanpa build)

Installer otomatis mengunduh binary siap pakai sesuai arsitektur (`x86_64`/`aarch64`) dari GitHub Releases. Jika binary prebuilt belum/tidak tersedia, installer otomatis fallback build dari source.

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet/GobesNet-ACS-Rust
sudo bash install.sh
```

Atau unduh binary langsung secara manual:

```bash
# Ganti x86_64 -> aarch64 sesuai arsitektur server
curl -fL -o rust-acs-linux-x86_64 \
  https://github.com/cyber0404/ACS-GobesNet/releases/latest/download/rust-acs-linux-x86_64
chmod +x rust-acs-linux-x86_64
sudo bash install.sh
```

Variabel opsional installer:
- `RUST_ACS_BIN=/path/ke/rust-acs` — pakai binary lokal.
- `RUST_ACS_BIN_URL=<url>` — unduh binary dari URL tertentu.
- `RUST_ACS_RELEASE_BASE=<url>` — ganti base URL release (default GitHub Releases).
- `RUST_ACS_FORCE_BUILD=1 sudo -E bash install.sh` — paksa build dari source (mis. setelah mengubah kode).

<a id="opsi-source"></a>
### Opsi 2 — Build dari source

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet/GobesNet-ACS-Rust

# Butuh Rust toolchain:
# curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y

RUST_ACS_FORCE_BUILD=1 sudo -E bash install.sh
```

Installer mendeteksi arsitektur (`x86_64`/`aarch64`), menginstal binary ke `/opt/rust-acs`, menyalin profil ke `/opt/rust-acs/profiles`, dan membuat service systemd `rust-acs`.

> Rilis binary prebuilt dibangun otomatis oleh workflow `.github/workflows/release.yml` saat tag `v*` di-push ke GitHub. Asset yang dihasilkan: `rust-acs-linux-x86_64` dan `rust-acs-linux-aarch64` (beserta `.sha256`).
>

<a id="update-setelah-git-pull"></a>
### Update setelah `git pull`

Asset Web UI di-embed ke dalam binary saat build, jadi setelah menarik perubahan baru binary harus diperbarui lalu service di-restart:

```bash
cd ACS-GobesNet/GobesNet-ACS-Rust
git pull
sudo bash install.sh
```

Jika `target/release/rust-acs` sudah ada tetapi lebih lama dari source (`src/`, `web/`, `Cargo.toml`, dll), `install.sh` otomatis build ulang dari source. Untuk memaksa build ulang walau binary terlihat masih baru:

```bash
RUST_ACS_FORCE_BUILD=1 sudo -E bash install.sh
```

Installer mengganti binary di `/opt/rust-acs` dan me-restart service `rust-acs`. Database di `/opt/rust-acs/rust-acs.db` tidak dihapus.

Selain itu installer sekarang:
- menghentikan service sebelum upgrade dan memastikan port `7547/7557/15100` bebas (gagal cepat dengan pesan jelas jika masih dipakai);
- mem-backup DB ke `/opt/rust-acs/rust-acs.db.bak-<tanggal>` (2 backup terbaru disimpan);
- menjalankan smoke test binary (`rust-acs --version`) sebelum dipasang;
- memakai `target/release/rust-acs` hanya jika lebih baru dari seluruh source; jika sudah stale, installer otomatis build ulang dari source. Folder `dist/` hanya dipakai sebagai upaya terakhir dan memunculkan peringatan;
- mencetak log `journalctl` lalu keluar dengan kode 1 bila service gagal start.

> Uji lokal Windows/Linux:
> ```powershell
> $env:ADMIN_PORT="3069"; $env:CWMP_PORT="7549"; $env:NBI_PORT="7557"
> cargo run --release
> ```

---

<a id="manajemen-service-backup"></a>
## ⚙️ Manajemen Service & Backup

```bash
sudo systemctl status rust-acs
sudo systemctl restart rust-acs
sudo journalctl -u rust-acs -f

# Backup database + WAL (aman saat service jalan)
sqlite3 /opt/rust-acs/rust-acs.db ".backup '/root/backup-rust-acs-$(date +%F).db'"

# Cek versi binary yang terpasang
/opt/rust-acs/rust-acs --version
```

<a id="service-gagal-start"></a>
### Service gagal start (`status=1/FAILURE`)

Exit code 1 berarti `main()` mengembalikan `Err`, dan baris penyebabnya selalu diawali `Error:`:

```bash
sudo journalctl -u rust-acs --no-pager | grep "Error:" | tail -5
```

Penyebab umum:
- `Address already in use (os error 98)` — port dipakai proses lain: `sudo ss -lntp | grep -E ':(7547|7557|15100)\b'`.
- `unable to open database file` / `disk is full` — `/opt/rust-acs` read-only atau disk penuh: cek `mount | grep /opt` dan `df -h /opt`.
- `Exec format error` / status `203/EXEC` — binary arsitektur salah atau file rusak; pasang ulang dengan `sudo bash install.sh`.

### Environment Variables
- `CWMP_PORT` (default `7547`)
- `NBI_PORT` (default `7557`)
- `ADMIN_PORT` (default `15100`)
- `DB_PATH` (default `rust-acs.db`; service memakai `/opt/rust-acs/rust-acs.db`)
- `PROFILES_DIR` (default `profiles`)
- `DB_POOL_SIZE` (default `6`)
- `RUST_LOG` (default service: `rust_acs=info,tower_http=warn`; set `rust_acs=debug` untuk diagnosa)

---

<a id="contoh-nbi-api"></a>
## 🔗 Contoh Akses NBI API (`:7557`)

Jika autentikasi NBI **nonaktif**, tanpa header auth:

```bash
curl http://<IP-SERVER>:7557/devices
```

Jika autentikasi NBI **aktif** di Pengaturan (contoh `acs` / `acs123`):

```bash
curl -u acs:acs123 "http://<IP-SERVER>:7557/devices?limit=50&skip=0"

# Kirim reboot + summon
curl -u acs:acs123 -X POST \
  "http://<IP-SERVER>:7557/devices/<DEVICE_ID>/tasks?connection_request" \
  -H "Content-Type: application/json" \
  -d '{"name":"reboot"}'

# Upload firmware
curl -u acs:acs123 -X PUT "http://<IP-SERVER>:7557/files/firmware.bin" --data-binary @firmware.bin
```

---

<a id="keamanan"></a>
## 🔐 Keamanan

- Login admin aktif secara default (`admin` / `admin123`) — **wajib diganti** sebelum diekspos ke publik.
- Login dilindungi rate limit/lockout: **5 percobaan gagal → terkunci 15 menit** (per IP + username).
- Mengganti username/password admin langsung mengakhiri **semua sesi login lama**.
- **Autentikasi NBI & CWMP** dapat diaktifkan/nonaktifkan terpisah lewat **Pengaturan → Autentikasi NBI & CWMP**.
- Upload logo hanya **PNG / JPG / WebP** (maks 2 MB); SVG ditolak.
- Kredensial Connection Request default `acs` / `acs123` dan dikelola otomatis dari pengaturan global.
- Untuk produksi, disarankan: pasang reverse proxy HTTPS (Nginx/Caddy), batasi port `15100`/`7557`/`7547` dengan firewall/VPN, jalankan service sebagai user non-root, dan `chmod 600 /opt/rust-acs/rust-acs.db*`.

---

<a id="url-halaman-admin"></a>
## 🗺️ URL Halaman Admin

| URL | Halaman |
| :--- | :--- |
| `/login` | Login admin |
| `/dashboard` | Dashboard |
| `/devices` | Daftar perangkat (filter/search/page tersimpan di query URL) |
| `/devices/<device-id>?tab=wan` | Detail perangkat + tab aktif |
| `/faults` | Riwayat fault |
| `/acs?tab=tasks` | ACS Engine |
| `/settings` | Pengaturan |
| `/import` | Import GenieACS |
| `/profiles` | Profil Vendor |
| `/pusat` | Pusat Kendali |
| `/tv` | Mode TV NOC |
| `/olt` | SmartOLT |
| `/mikrotik` | MikroTik (trafik, PPPoE & voucher) |
| `/briefing` | Briefing Harian |

---

<div align="center">
Dibangun dengan ⚡ <b>Rust + Tokio + Axum + SQLite</b> &nbsp;·&nbsp; UI <b>Vanilla JS/CSS</b> ter-embed dalam 1 binary<br>
</div>


*Created by Cyber004*

## 0.3.9

- Versi footer/login/Mode TV disamakan dengan versi aplikasi (tes
  konsistensi), label RX menyebut sumbernya (laporan modem vs bacaan
  OLT) di daftar/detail/histori/Pusat Kendali, saran mapping menyebut
  sumber ONU (nama OLT) vs modem (PPPoE) + lencana nama beda, durasi
  periode dibulatkan persis, kesegaran data SmartOLT + interval + label
  BASI/segar, antrean header satu sumber dengan daftar tugas, fault CWMP
  dibedakan dari tugas gagal, label ambang Lemah/Waspada diperjelas,
  MikroTik kosong tampil belum diketahui bukan nol.

## 0.3.6

- Analitik MikroTik tetap tampil sesudah muat ulang, grafik sinyal,
  label sumber RX, drawer ONU, durasi persis, log anti-ganda,
  peringatan nama OLT vs PPPoE beda.

## 0.3.5

- **Menu MikroTik**: tambah berapa pun router (nama bebas, IP/host, port
  API 8728, username, kata sandi tersamar tidak pernah tampil lagi),
  tes koneksi, edit, hapus konfirmasi, aktif/nonaktif. Protokol API
  RouterOS biner murni Rust, bekerja di RouterOS 6 dan 7 (login lama
  dan baru). Admin mengelola, teknisi/viewer hanya melihat.
- Grafik trafik live tiap 5 detik: Download (RX) oranye, Upload (TX)
  biru, sumbu Mbps, pilihan MikroTik, riwayat 1 jam/24 jam/7 hari/30
  hari, grafik per interface, banding antar MikroTik, dan grafik
  gabungan di Pusat Kendali + Mode TV (dengan suara peringatan saat
  MikroTik offline). Interface WAN/uplink dipilih per router, boleh
  lebih dari satu; total hari/minggu/bulan dihitung dari counter byte
  interface terpilih yang disimpan berkala (tahan counter reset).
- PPPoE dan voucher aktif/offline/isolir terpisah (isolir hanya
  terdeteksi dari profil/address-list bernama isolir, selain itu
  belum diketahui), pengguna trafik terbesar, puncak jam sibuk,
  prediksi kapasitas dari riwayat, riwayat offline, ping
  latency+loss ke gateway/target, peringatan offline/trafik turun
  drastis/CPU/RAM tinggi, peta MikroTik-OLT-ODP dengan lokasi manual,
  export CSV/Excel dan cetak/PDF.
- Backup config `.rsc` manual + terjadwal harian (butuh service FTP
  aktif di router), tersimpan di server ACS, hanya admin mengunduh.
- **Update ACS dari panel** (Pengaturan → Umum): Cek versi terbaru
  GitHub, Update Sekarang khusus admin utama, backup binary+DB dulu,
  unduh binary rilis + cek SHA256, pasang + restart sendiri, health
  gagal rollback otomatis. Asset rilis dibuat workflow
  `.github/workflows/release-acs.yml` di root repo (tag `vX.Y.Z`)
  atau manual `scripts/buat-rilis.sh`.
- Perbaikan audit: grafik sinyal Pusat/TV tidak terpotong, judul
  keamanan tidak bertentangan isi, lencana SmartOLT tidak menutupi
  RX, pencocokan ONU-modem disamakan (nama/@/PPPoE), klien WLAN belum
  terautentikasi tidak dihitung terhubung, durasi periode dibulatkan
  ke menit tampil, awal periode sesudah reboot dinyatakan perkiraan,
  redaksi firmware + cakupannya ditegaskan, dan hitungan pengguna
  panel menyertakan admin utama.

## 0.2.0

- **Multi-OLT SmartOLT**: banyak OLT sekaligus, tiap OLT punya
  nama/host/port/community tersamar (tidak pernah tampil di API/log),
  profil `HSGQ_E04ID_50224`/`generic`, polling aktif/nonaktif, interval,
  dan ambang RX lemah sendiri. Menu SmartOLT berisi kartu per OLT
  (total/online/offline/lemah + ringkasan per PON + cache/error jujur),
  Tambah/Edit/Hapus (konfirmasi, cache+histori OLT itu ikut terhapus),
  Tes koneksi + Refresh per OLT, Refresh semua, dan filter OLT pada
  daftar ONU gabungan. Detail ONU dan export CSV menyebut OLT asal
  (kolom `olt_id,olt`). Polling berkala berjalan per OLT menurut
  interval masing-masing; alarm webhook per OLT dengan ambangnya.
- Migrasi otomatis: setting SmartOLT lama (`olt_*`, host bawaan
  10.243.48.8) menjadi OLT pertama tanpa hilang, cache ONU + histori
  lama diberi `olt_id`. API: CRUD `/api/olts` (admin mengubah, teknisi
  polling/tes + lihat, viewer lihat), `/api/olts/{id}/poll|test`,
  `/api/olts/poll-all`, `/api/olt?olt_id=` gabungan/terfilter,
  `/api/olt/{idx}?olt_id=` detail. Semua CRUD/poll teraudit.

## 0.1.18

- Role panel admin/teknisi/viewer dengan manajemen user di Pengaturan,
  password hash aman, audit log aktor+role. Teknisi terbatas pada detail,
  password WiFi, summon/refresh, reboot, catatan/ODP, dan polling OLT.
- SmartOLT HSGQ-E04ID EPON 4 PON (profil HSGQ_E04ID_50224): total/online/
  offline/sinyal lemah per PON, daftar ONU RX/TX/jarak, cache + waktu
  polling + error jujur, pengaturan host/port/community tersamar
  (nonaktif bawaan), tes koneksi, data OLT + jarak ODP di detail modem.
  Polling asli dari STB ACS mungkin perlu izin sumber ACS di MikroTik
  UDP 161 ke OLT.
- Refresh terjadwal berjitter, riwayat offline/uptime per modem,
  QR code sungguhan pada label modem (tanpa password), dan export
  laporan CSV terjadwal opsional.
