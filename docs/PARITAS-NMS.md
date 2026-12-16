# Matriks Paritas Tampilan/Fitur NMS — ACS Gobes Net

Referensi pola umum NMS FTTH (screenshot yang Imam kirim + repo
Masamune21-dev/KusumaVisionNMS, lisensi MIT). Kode, aset, dan identitas
KusumaVision tidak disalin; semua diimplementasikan sendiri versi
Gobes Net / Created by Cyber004 dengan data asli Imam.

| Menu/halaman referensi | ACS Gobes Net | Status |
|---|---|---|
| Dashboard kartu statistik | Total/Online/RX Kritis/Alarm + hero | Ada |
| Tren aktivitas | Tren inform modem 24 jam (data asli) | Ada |
| Donat status ONU | Online/perhatian RX/offline | Ada |
| Alarm terbaru | RX kritis/perhatian, offline lama, fault tugas | Ada |
| Inventory OLT | Inventory model ONU + kartu OLT HSGQ SNMP | Ada |
| SmartOLT | Halaman OLT HSGQ (SNMP sysDescr/uptime/nama) | Ada, perlu ACS_OLT_HOST+COMMUNITY |
| Unconfigured | Modem belum lengkap/belum pairing Billing | Ada |
| Monitoring ONU | Tabel RX pill dB, PPPoE, SSID enable saja, device, filter | Ada |
| Peta ONU | Pin modem/ODP koordinat tersimpan, garis ke ODP, popup, filter, belum dipetakan | Ada |
| ODP | CRUD ODP + koordinat + jumlah modem/online | Ada |
| Alarm | Kartu severity + daftar alarm aktif | Ada |
| Laporan | Laporan harian, firmware, per area, export CSV | Ada |
| Pengguna | Admin/teknisi/viewer + area/tag | Ada |
| Log Audit | Log aktivitas panel/tugas | Ada |
| Pengaturan | Ambang RX, tema, OLT SNMP, update satu klik | Ada |
| Panduan | Halaman panduan panel | Ada |
| Mode terang/gelap | Ada, tersimpan | Ada |
| Detail ONU/port | Detail modem: RX/TX/suhu, SSID, device, grafik RX, inform, tugas, koordinat/ODP | Ada |
| Provisioning OLT ZTE/C-Data | Tidak: OLT Imam HSGQ, provisioning lewat TR-069/Billing | Di luar lingkup |
| Peta tile jalan | Peta pin proyeksi koordinat sendiri tanpa tile eksternal | Ada (pin asli) |
