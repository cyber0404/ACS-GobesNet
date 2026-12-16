# Rancangan ACS Gobes Net

*Created by Cyber 004 — rancangan awal 17 Desember 2026*

## Tujuan

ACS milik Gobes Net sendiri: ringan, cepat, dan fokus. Hanya dua tugas:

1. **Monitoring modem pelanggan** — online/offline, sinyal optik, dan perangkat yang terhubung.
2. **Remote router** — summon, reboot, ganti SSID/sandi WiFi, ganti PPPoE, tanpa datang ke rumah pelanggan.

Terhubung ke **Billing** sebagai wajah utama. ACS adalah mesin kecil di belakang layar.

## Yang sengaja TIDAK dibuat

AI, Voice AI, Bot WA, Peta ODP, portal pelanggan, donasi. Semua itu sudah ada di Billing — tidak diduplikasi di ACS.

## Keadaan awal (terbukti 17 Des 2026)

- ACS lama (GenieACS + MongoDB) sudah dihapus permanen dari STB `192.168.4.52` (`server2-acs`).
- STB sekarang lega: RAM terpakai 221 MB dari 1,8 GB, disk 38% (bebas 8,6 GB).
- Export kamus lama aman di os1 `/root/acs-export-20261216`: 39 virtual parameter, 3 preset, 3 provision (JSON valid + SHA256).
- Armada modem terakhir tercatat 226 CPE. Model terbanyak:
  HG8145V5 (58), GM220-S (54), AZV-63V9 (36), F670L XPON (26), GM630 XPON (21).
  Lima model ini = 195 dari 226 modem (86%).
- Route tunnel `acs.gobes.my.id` masih ada, mengarah ke origin yang sudah mati (502).

## Arsitektur

Satu program **Rust**, satu binary, database **SQLite**. Tanpa MongoDB, tanpa Node.js.

```
Modem pelanggan ──TR-069/CWMP──▶ ACS Gobes Net (STB .52)
                                   ├─ CWMP server        :7547
                                   ├─ API internal       :7557 (khusus LAN + token)
                                   ├─ Panel admin sederhana
                                   └─ SQLite (satu file)
Billing (STB .53) ──API internal──▶ ACS
```

- Target desain RAM di bawah 50 MB untuk 226 modem. Ini target, bukan janji — wajib dibuktikan dengan pengukuran di STB Imam.
- Port CWMP tetap **7547** dan IP tetap **192.168.4.52**, supaya modem yang alamat ACS-nya menunjuk ke sana tersambung lagi sendiri tanpa diubah satu-satu.
- Panel admin hanya untuk teknisi: daftar modem, cari, detail, tugas, fault, pengguna, backup. Tampilan modern, responsif HP/laptop/tablet, logo Gobes Net, *Created by Cyber 004* kecil miring.

## Fitur monitoring

- Online/offline + terakhir inform, uptime modem.
- RX/TX optik, suhu, peringatan RX kritis (≤ -28 dBm).
- Model, firmware, serial number, WAN IP.
- Username PPPoE dan status koneksinya.
- SSID 2,4 GHz dan 5 GHz.
- **Perangkat user yang terhubung**: hostname, MAC, IP, WiFi/LAN, sinyal WiFi bila modem mengeksposnya.
  Kelengkapan daftar ini tergantung data yang disediakan tiap modem lewat TR-069 — dibuktikan per model saat uji.

## Fitur remote

- Summon / refresh data modem.
- Reboot modem.
- Ganti SSID dan sandi WiFi.
- Ganti username/sandi PPPoE.
- Edit nama/tag modem, pasangkan modem ke pelanggan Billing (serial atau username PPPoE).
- Setiap perubahan wajib konfirmasi + tercatat di audit log (siapa, kapan, apa yang diubah).

## Kamus modem (profil vendor)

39 virtual parameter lama adalah kamus jalur parameter tiap merek modem. Script JavaScript GenieACS-nya tidak ditempel mentah; logikanya diterjemahkan menjadi **profil vendor** di dalam program Rust.

- Prioritas profil: HG8145V5, GM220-S, AZV-63V9, F670L, GM630.
- Parameter terkait WA/GPS/ODP/peta dibuang — itu urusan Billing.
- Model lain menyusul dari data inform nyata.

## Keamanan (pelajaran dari ACS lama)

- Kredensial TR-069 unik, bukan generik/default, dan tidak pernah tampil plaintext di daftar/detail.
- Tidak ada kolom sandi di daftar modem.
- Peran teknisi sempit: lihat + aksi remote yang diizinkan; ubah config/preset hanya admin.
- API internal hanya LAN + token; panel publik lewat tunnel HTTPS saja.
- Backup SQLite harian, simpan 14 hari di STB + salinan berkala ke luar STB, dan uji restore sebelum go-live.

## Integrasi Billing

- Billing membaca status modem pelanggan dari API ACS (online, RX, perangkat terhubung).
- Billing memerintahkan aksi remote lewat API yang sama, dengan audit log di sisi ACS.
- Pemasangan modem ↔ pelanggan memakai serial number atau username PPPoE.
- Server Billing live hanya diubah atas izin spesifik Imam, backup dulu, seperti aturan yang berlaku sekarang.

## Urutan pengerjaan dan estimasi

1. **Klasifikasi kamus** — baca 39 virtual parameter, pilah pakai/buang, susun profil 5 model utama.
2. **Inti ACS** — CWMP (Inform, Get/SetParameterValues, Reboot), SQLite, panel sederhana, API internal.
   Perkiraan: prototype + 1 model dalam beberapa hari kerja fokus.
3. **Uji modem nyata** — 1 modem cadangan, lalu 5 model terbanyak; bandingkan nilai RX/PPPoE/SSID/perangkat terhubung dengan kenyataan.
4. **Integrasi Billing** — API + pemasangan pelanggan.
   Perkiraan tahap 2–4: sekitar 1–2 minggu.
5. **Migrasi 226 modem bertahap** — kelompok kecil dulu, pantau stabilitas, baru massal.
   Perkiraan: 1–2 minggu lagi tergantung hasil uji modem nyata.

Tidak ada tanggal selesai yang dijanjikan sebelum uji modem nyata membuktikan perilakunya.

## Risiko yang diakui sejak awal

- Perilaku TR-069 tiap merek/firmware berbeda; sebagian modem bisa menolak perintah tertentu.
- Daftar perangkat terhubung bisa tidak lengkap pada model tertentu.
- Modem yang alamat ACS-nya bukan ke `.52:7547` perlu diarahkan ulang.
- Selama ACS baru belum jadi, 226 modem tidak termonitor dari ACS (internet pelanggan tetap jalan lewat MikroTik).
