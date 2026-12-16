# Troubleshooting ACS Gobes Net

## Modem tidak inform / tidak muncul di panel

Periksa berurutan:

1. **Service hidup?**
   `systemctl status gobesnet-acs` dan
   `ss -lntp | grep 7547` harus menunjukkan port 7547 mendengarkan.
2. **ZeroTier STB hidup dengan IP yang benar?**
   `ip -br addr` harus ada antarmuka `zt...` dengan `10.243.176.236/16`,
   dan `zerotier-cli listnetworks` statusnya `OK`. Semua modem menunjuk
   `http://10.243.176.236:7547/`; bila IP ZeroTier berubah, modem tidak
   akan sampai ke ACS.
3. **Sudah menunggu interval inform?** Modem inform berkala ±10 menit.
   Modem yang baru menyala/reboot biasanya inform lebih cepat.
4. **Log ACS**: `journalctl -u gobesnet-acs -f` — lihat apakah ada sesi
   CWMP masuk, fault, atau penolakan kredensial.
5. **Kredensial TR-069 modem**: bila log menunjukkan penolakan auth,
   username/password ManagementServer di modem tidak cocok dengan yang
   diterima ACS. Samakan dulu untuk modem uji, jangan massal.
6. **Jalur jaringan modem ke ZeroTier**: modem harus bisa menjangkau
   `10.243.176.236`. Cek routing/NAT di MikroTik; trafik PPPoE dan
   Voucher tetap terpisah seperti biasa.
7. **Satu modem saja atau semua?** Bila hanya sebagian, bandingkan model
   dan firmware-nya; catat model yang bermasalah untuk profil vendor.

## Panel tidak terbuka

1. `systemctl status gobesnet-acs` — service harus aktif.
2. `ss -lntp | grep 7557` — port panel/API harus mendengarkan.
3. Dari STB sendiri: `curl http://127.0.0.1:7557/api/health`.
   Bila ini gagal, masalahnya di service; baca
   `journalctl -u gobesnet-acs -n 100`.
4. Bila health lokal ok tetapi dari laptop tidak terbuka: cek IP yang
   dipakai (`192.168.4.52` untuk LAN, `10.243.176.236` untuk ZeroTier),
   firewall STB, dan apakah laptop satu LAN/jaringan ZeroTier.
5. Panel meminta token terus: token yang dimasukkan harus sama dengan
   `ACS_API_TOKEN` di `/etc/gobesnet-acs/gobesnet-acs.env`. Sesudah
   mengubah file itu wajib `systemctl restart gobesnet-acs`.
6. Tanpa token terkonfigurasi API/panel memang menolak semua; itu
   disengaja, bukan bug.

## Installer berhenti: glibc terlalu lama

Binary siap pasang butuh glibc ≥ 2.34. Installer berhenti sebelum
memasang apa pun, jadi STB tidak rusak. Pilihan: update sistem STB
(backup dulu), atau build dari source di STB/mesin aarch64 lain.
Detailnya di `docs/CARA-INSTAL-STB.md` bagian akhir.

## Installer berhenti: arsitektur bukan aarch64

Paket ini hanya untuk STB ARM 64-bit. Cek `uname -m` harus `aarch64`.
Untuk arsitektur lain, build dari source: `cargo build --release`.

## Port 7547/7557 sudah dipakai

`ss -lntp | grep -E '7547|7557'` menunjukkan proses lain. Hentikan proses
lama yang memang sudah tidak dipakai (misalnya sisa ACS lama), atau ganti
port ACS lewat `ACS_CWMP_PORT`/`ACS_API_PORT` di file konfigurasi —
tetapi ingat modem menunjuk port 7547, jadi port CWMP jangan diganti
tanpa mengubah setting semua modem.

## Data modem tampil tapi RX/SSID kosong

Jalur parameter tiap merek/firmware berbeda. Catat model + firmware modem
itu dan nilai yang tampil di panel; profil vendor perlu disesuaikan dari
parameter mentah yang dikirim modem. Jangan mengarang jalur — buktikan
dari parameter asli modem tersebut.

## Membaca log

```bash
journalctl -u gobesnet-acs -f          # ikuti log langsung
journalctl -u gobesnet-acs -n 100      # 100 baris terakhir
journalctl -u gobesnet-acs --since today
systemctl status gobesnet-acs gobesnet-acs-backup.timer
```

## Backup tidak jalan

```bash
systemctl status gobesnet-acs-backup.timer
systemctl start gobesnet-acs-backup
ls -lh /opt/gobesnet-acs/backups/
journalctl -u gobesnet-acs-backup -n 50
```
