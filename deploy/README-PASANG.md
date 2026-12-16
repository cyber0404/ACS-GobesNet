# Pasang ACS Gobes Net di STB

*Created by Cyber 004*

Paket ini untuk STB ACS Imam (`server2-acs`, LAN `192.168.4.52`,
ZeroTier `10.243.176.236`, Armbian aarch64). Semua modem sudah menunjuk
`http://10.243.176.236:7547/`, jadi sesudah ACS hidup modem inform sendiri
dalam ±10 menit (interval inform modem), tanpa setting ulang.

## Isi paket

- `gobesnet-acs` — binary aarch64 (CWMP 7547 + API/panel 7557, bind 0.0.0.0)
- `install.sh` — pemasang idempoten, aman dijalankan ulang
- `gobesnet-acs.service`, `gobesnet-acs-backup.service`,
  `gobesnet-acs-backup.timer` — unit systemd + backup harian 02.30, simpan 14 hari
- `gobesnet-acs-backup.sh` — script backup SQLite
- `gobesnet-acs.env.example` — contoh konfigurasi tanpa kredensial

Token API dan sandi admin **tidak ada di paket**; dibuat Imam saat pemasangan.

## Syarat

- STB aarch64, glibc minimal 2.34 (installer memeriksa dan berhenti bila kurang).
- ZeroTier hidup dengan IP `10.243.176.236` (sudah terbukti di STB Imam).
- Port 7547 dan 7557 bebas.

## Langkah pasang

Salin arsip ke STB, ekstrak, lalu:

```bash
tar xzf gobesnet-acs-aarch64.tar.gz
cd gobesnet-acs-aarch64
ACS_API_TOKEN='token-unik-buatan-imam' sudo -E ./install.sh
```

Installer akan: memeriksa arsitektur/glibc, membuat pengguna sistem
`gobesnet`, backup binary/config lama ke
`/opt/gobesnet-acs/backups/preinstall-<waktu>/`, memasang binary ke
`/opt/gobesnet-acs/`, data SQLite di `/opt/gobesnet-acs/data/`, konfigurasi
`/etc/gobesnet-acs/gobesnet-acs.env` (izin 600), mengaktifkan service +
timer backup, lalu memverifikasi port 7547/7557 mendengarkan dan
`/api/health` + panel menjawab. Database yang sudah ada tidak pernah dihapus.

Bila token belum diisi saat install, isi
`/etc/gobesnet-acs/gobesnet-acs.env` lalu `systemctl restart gobesnet-acs`.
Tanpa token, CWMP tetap menerima modem tetapi API/panel menolak semua.

## Buat pengguna panel (opsional)

```bash
sudo -u gobesnet env ACS_DB=/opt/gobesnet-acs/data/gobesnet-acs.db \
  ACS_NEW_PASSWORD='sandi-kuat-buatan-imam' \
  /opt/gobesnet-acs/gobesnet-acs create-user cyber admin
```

## Periksa sesudah pasang

```bash
systemctl status gobesnet-acs
ss -lntp | grep -E '7547|7557'
curl http://127.0.0.1:7557/api/health
journalctl -u gobesnet-acs -f
```

Panel: `http://192.168.4.52:7557/` atau `http://10.243.176.236:7557/`
(masukkan token API saat diminta).

## Backup dan restore

Backup otomatis tiap 02.30 ke `/opt/gobesnet-acs/backups/gobesnet-acs-*.db`,
simpan 14 hari. Manual: `sudo systemctl start gobesnet-acs-backup`.
Restore: hentikan service, salin file backup menimpa
`/opt/gobesnet-acs/data/gobesnet-acs.db`, betulkan pemilik
`chown gobesnet:gobesnet`, nyalakan lagi service.

## Catatan jujur

Binary lulus uji lokal dengan simulator modem; belum terbukti di modem asli
Imam. Pemasangan pertama adalah uji nyata: pantau modem yang inform,
bandingkan RX/PPPoE/SSID dengan kenyataan, mulai dari kelompok kecil.
