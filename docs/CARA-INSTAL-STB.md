# Cara Instal ACS Gobes Net di STB

Panduan instal sendiri untuk STB ACS Gobes Net (`server2-acs`, Armbian
aarch64, LAN `192.168.4.52`, ZeroTier `10.243.176.236`).

Semua modem sudah menunjuk `http://10.243.176.236:7547/`, jadi sesudah ACS
hidup modem akan inform sendiri dalam ±10 menit (interval inform modem),
tanpa setting ulang satu-satu.

## Syarat sebelum mulai

1. STB arsitektur **aarch64** (ARM 64-bit).
2. **glibc minimal 2.34.** Installer memeriksa ini dan berhenti dengan
   pesan jelas bila glibc STB lebih lama — tidak memasang setengah-setengah.
   Cek manual: `ldd --version`.
3. ZeroTier hidup dengan IP `10.243.176.236`. Cek:
   `ip -br addr` dan `zerotier-cli listnetworks` (status harus `OK`).
4. Port `7547` dan `7557` bebas. Cek: `ss -lntp | grep -E '7547|7557'`
   harus kosong sebelum instal.
5. Akses root/sudo di STB.

## Cara utama — quick install dari clone

Tidak perlu download arsip manual. Di STB:

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet
sudo bash quick-install.sh
```

Yang dilakukan script:

1. Memeriksa root, arsitektur aarch64, dan glibc ≥ 2.34; berhenti dengan
   pesan jelas bila tidak memenuhi.
2. Akun admin pertama dibuat hanya bila belum ada pengguna (lihat
   keterangan quick install di atas).
3. Memasang binary + service + backup harian lewat `deploy/install.sh`,
   lalu memverifikasi port 7547/7557 dan panel.

Quick install memakai arsip siap pasang
`dist/gobesnet-acs-aarch64.tar.gz` di repo ini sesudah verifikasi SHA256
`c1cbb667e7f0aca9ab904de6ec17298d6e3bf3bbd6a3ed9a6b1c120b145dacb0` —
tidak perlu cargo dan tidak perlu build. Bila arsip tidak ada (clone
lama), script membangun dari source dengan cargo bila tersedia, atau
berhenti dengan petunjuk cara manual di bawah.

Uji aman tanpa memasang apa pun:
`QUICK_INSTALL_DRY_RUN=1 ./quick-install.sh`.

Sesudah quick install berhasil, lanjut ke Langkah 5 (pengguna panel) dan
Langkah 6–7 (verifikasi + pantau modem). Langkah 1–4 di bawah adalah
cara alternatif arsip manual.

## Langkah 1 — Siapkan arsip siap pasang (alternatif manual)

Arsip ada di repo pada `dist/gobesnet-acs-aarch64.tar.gz`; cara manual
ini hanya perlu bila quick install tidak dipakai. Salin dari clone/laptop
ke STB:

```bash
scp gobesnet-acs-aarch64.tar.gz root@192.168.4.52:/root/
```

## Langkah 2 — Cek SHA256 arsip

```bash
cd /root
sha256sum gobesnet-acs-aarch64.tar.gz
```

Hasilnya harus persis
`c1cbb667e7f0aca9ab904de6ec17298d6e3bf3bbd6a3ed9a6b1c120b145dacb0`.
Bila berbeda, **jangan dipasang** — salin ulang arsipnya.

## Langkah 3 — Ekstrak

```bash
tar xzf gobesnet-acs-aarch64.tar.gz
cd gobesnet-acs-aarch64
ls
```

Isi folder: binary `gobesnet-acs`, `install.sh`, unit systemd, script
backup, dan contoh konfigurasi. Tidak ada token atau sandi di paket.

## Langkah 4 — Instal arsip manual

```bash
ACS_API_TOKEN='token-unik-buatan-anda' sudo -E ./install.sh
```

Installer memeriksa arsitektur/glibc, membuat pengguna sistem
`gobesnet`, membackup binary/config lama, memasang ke
`/opt/gobesnet-acs/` dengan konfigurasi
`/etc/gobesnet-acs/gobesnet-acs.env` izin `600`, mengaktifkan service +
timer backup harian, dan memverifikasi port serta panel. Database SQLite
yang sudah ada tidak pernah dihapus, jadi aman dijalankan ulang.

## Langkah 5 — Buat pengguna panel (opsional)

```bash
sudo -u gobesnet env ACS_DB=/opt/gobesnet-acs/data/gobesnet-acs.db \
  ACS_NEW_PASSWORD='sandi-kuat-buatan-anda' \
  /opt/gobesnet-acs/gobesnet-acs create-user cyber admin
```

Ganti `cyber` dan sandinya sesuai keinginan. Sandi tidak disimpan mentah.

## Langkah 6 — Verifikasi

```bash
systemctl status gobesnet-acs
ss -lntp | grep -E '7547|7557'
curl http://127.0.0.1:7557/api/health
```

Ketiganya harus menunjukkan service aktif, dua port mendengarkan, dan
health menjawab ok.

## Langkah 7 — Pantau modem inform masuk

```bash
journalctl -u gobesnet-acs -f
```

Dalam ±10 menit modem-modem mulai inform ke
`http://10.243.176.236:7547/`. Buka panel untuk melihatnya:

- LAN: `http://192.168.4.52:7557/`
- ZeroTier: `http://10.243.176.236:7557/`

Panel membuka **layar login** logo Gobes.Net: masukkan **username +
password** lalu klik **Masuk** (tombol Lihat/Sembunyi untuk memeriksa
password). Password awal acak wajib diganti saat login pertama.
Sesudah masuk, sesi tersimpan sebagai cookie HttpOnly; tombol
**Keluar** mengakhiri sesi. Akun teknisi/viewer dibuat admin di menu
**Pengguna**: isi username, password awal, peran (teknisi/viewer),
area/tag tugas bila dibatasi (mis. `RT015,RT016`, kosong = semua).
Teknisi wajib ganti password awalnya saat login pertama. Bandingkan RX, username PPPoE, dan SSID
beberapa modem dengan kenyataan sebelum percaya penuh — pemasangan pertama
adalah uji nyata pertama, karena sebelumnya baru lulus uji simulator.

## Backup dan restore

- Backup otomatis tiap 02.30 ke
  `/opt/gobesnet-acs/backups/gobesnet-acs-*.db`, simpan 14 hari.
- Backup manual sekarang: `sudo systemctl start gobesnet-acs-backup`.
- Restore: hentikan service, salin file backup menimpa
  `/opt/gobesnet-acs/data/gobesnet-acs.db`, betulkan pemilik
  `chown gobesnet:gobesnet`, nyalakan lagi service:

```bash
systemctl stop gobesnet-acs
cp /opt/gobesnet-acs/backups/gobesnet-acs-<tanggal>.db \
   /opt/gobesnet-acs/data/gobesnet-acs.db
chown gobesnet:gobesnet /opt/gobesnet-acs/data/gobesnet-acs.db
systemctl start gobesnet-acs
```

## Berhenti / uninstall

Berhenti sementara (data tetap aman):

```bash
systemctl stop gobesnet-acs
```

Uninstall total:

```bash
systemctl disable --now gobesnet-acs gobesnet-acs-backup.timer
rm -f /etc/systemd/system/gobesnet-acs.service \
      /etc/systemd/system/gobesnet-acs-backup.service \
      /etc/systemd/system/gobesnet-acs-backup.timer
systemctl daemon-reload
rm -rf /opt/gobesnet-acs /etc/gobesnet-acs
```

Perintah terakhir menghapus data dan backup — salin dulu bila masih perlu.

## Bila glibc STB lebih lama dari 2.34

Installer berhenti dan tidak memasang apa pun. Pilihan:

1. Update sistem STB (Armbian) ke versi yang glibc-nya ≥ 2.34, lalu ulangi
   instal. Backup STB dulu sebelum update sistem.
2. Bangun binary dari source langsung di STB atau mesin aarch64 lain:
   `cargo build --release`, lalu pakai binary hasil build itu menggantikan
   binary di folder paket dan jalankan `install.sh` lagi.

Jangan memaksa binary berjalan dengan mengganti library sistem satu-satu;
itu mudah merusak STB.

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
