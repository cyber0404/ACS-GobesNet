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

## Langkah 1 — Siapkan arsip siap pasang

> ⚠️ **Arsip `gobesnet-acs-aarch64.tar.gz` saat ini belum ada di repo
> GitHub ini** (belum ada di halaman repo maupun Release), jadi arsip itu
> **belum bisa diunduh dari GitHub**. Jangan mencari tombol unduh arsip di
> repo — memang belum ada. Pilih salah satu jalan berikut.

**Pilihan A — arsip yang sudah dilampirkan di chat (paling mudah):**

1. Upload manual file `gobesnet-acs-aarch64.tar.gz` dari lampiran chat ke
   Release/repo ini dari halaman GitHub, lalu unduh di STB, **atau**
   langsung salin file itu dari laptop ke STB di LAN yang sama:

   ```bash
   scp gobesnet-acs-aarch64.tar.gz root@192.168.4.52:/root/
   ```

2. Lanjut ke Langkah 2 (cek SHA256).

**Pilihan B — build dari source repo ini:**

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet
cargo build --release --target aarch64-unknown-linux-gnu
```

Perintah build itu butuh toolchain Rust + target
`aarch64-unknown-linux-gnu` dan linker aarch64 terpasang di mesin build.
Binary hasil build ada di
`target/aarch64-unknown-linux-gnu/release/gobesnet-acs`. Salin binary itu
bersama isi folder `deploy/` ke satu folder di STB, lalu jalankan
`install.sh` dari folder itu seperti Langkah 4. Pada pilihan ini tidak ada
arsip `.tar.gz`, jadi Langkah 2–3 (cek SHA256 dan ekstrak arsip) dilewati.

## Langkah 2 — Cek SHA256 arsip

Di STB, pastikan arsip utuh dan asli:

```bash
cd /root
sha256sum gobesnet-acs-aarch64.tar.gz
```

Hasilnya harus persis:

```
94d52427a28e6a28ea719b41698b29324eede3d820ebd4e288c47c4f51869305
```

Bila berbeda, **jangan dipasang** — unduh ulang arsipnya.

## Langkah 3 — Ekstrak

```bash
tar xzf gobesnet-acs-aarch64.tar.gz
cd gobesnet-acs-aarch64
ls
```

Isi folder: binary `gobesnet-acs`, `install.sh`, unit systemd
(`gobesnet-acs.service`, `gobesnet-acs-backup.service`,
`gobesnet-acs-backup.timer`), script backup, dan contoh konfigurasi.
Tidak ada token atau sandi di dalam paket.

## Langkah 4 — Buat token API sendiri, lalu instal

Token API adalah kunci panel dan API Billing. Buat token unik yang panjang
dan acak, simpan di tempat aman, **jangan dibagikan ke chat/repo**.
Contoh membuat token acak di STB:

```bash
openssl rand -hex 24
```

Lalu instal dengan token itu (ganti contoh di bawah dengan token Anda):

```bash
ACS_API_TOKEN='token-unik-buatan-anda' sudo -E ./install.sh
```

Installer akan:

1. Memeriksa arsitektur dan versi glibc; berhenti bila tidak memenuhi.
2. Membuat pengguna sistem khusus `gobesnet`.
3. Membackup binary/config/unit lama (bila ada) ke
   `/opt/gobesnet-acs/backups/preinstall-<waktu>/`.
4. Memasang binary ke `/opt/gobesnet-acs/`, data SQLite di
   `/opt/gobesnet-acs/data/`, konfigurasi
   `/etc/gobesnet-acs/gobesnet-acs.env` dengan izin `600`.
5. Mengaktifkan service + timer backup harian (02.30, simpan 14 hari).
6. Memverifikasi port 7547/7557 mendengarkan, `/api/health` menjawab,
   dan panel HTTP 200.

Database SQLite yang sudah ada **tidak pernah dihapus** oleh installer,
jadi aman dijalankan ulang untuk update.

Bila token belum diisi saat instal: edit
`/etc/gobesnet-acs/gobesnet-acs.env`, isi `ACS_API_TOKEN=...`, lalu
`systemctl restart gobesnet-acs`. Tanpa token, CWMP tetap menerima modem
tetapi API/panel menolak semua.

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

Masukkan token API saat diminta. Bandingkan RX, username PPPoE, dan SSID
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
