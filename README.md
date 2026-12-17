# ACS Gobes Net

Monitoring dan remote modem pelanggan lewat TR-069/CWMP. Satu binary Rust +
SQLite, tanpa MongoDB/Node.js. Tanpa AI, Voice AI, Bot WA, dan Peta ODP —
itu semua urusan Billing.

*Created by Cyber 004*

## Status

Prototype inti, putaran koreksi kamus. Jalur parameter mengikuti klasifikasi
39 virtual parameter ACS lama
(`../files/KLASIFIKASI-KAMUS-VIRTUAL-PARAMETER.md`): optik multi-vendor
(ALU, BDCOM, CMCC, CU, FH, GponInterafceConfig typo lama,
GponInterfaceConfig, NOKIA, RAISCOM, CDATA, VSOL, ZTE, CT,
`Device.Optical.Interface.1.RXPower`,
`WANCommonInterfaceConfig.OpticalPower`), PPPoE username/IP/MAC, SSID dan
sandi WiFi (termasuk `X_HW_`/`X_CMCC_KeyPassphrase`), serial/firmware/uptime,
VLAN, mode PON, dan jumlah asosiasi WiFi per SSID
(`TotalAssociations` WLAN 1/2/3/5, `AssociatedDeviceNumberOfEntries`).
Duplikat kamus lama dilebur: satu fungsi per data.

Terbukti jalan dengan simulator modem lokal (`tools/e2e_test.py`), **belum
terbukti di modem asli**. Catatan belum terbukti:

- Bentuk utuh segmen optik yang terpotong tanda hubung saat ekstraksi kamus
  (X_ALU, X_CT, X_ZTE) — dikenali dari tokennya saja, tidak dikarang.
- Daftar perangkat terhubung per hostname/MAC/IP: tabel dan parsing
  AssociatedDevice/Hosts sudah siap dan tampil di API/panel dengan penanda
  `connected_devices_proven: false`; kamus lama hanya menghitung jumlah
  asosiasi, jadi daftar ini wajib dibuktikan per model di modem asli.

## Alamat ACS di modem Imam

Semua modem Imam diarahkan ke:

```
http://10.243.176.236:7547/
```

Itu IP ZeroTier STB ACS (LAN STB `192.168.4.52`). Karena itu server CWMP
**wajib bind semua interface (`0.0.0.0:7547`)**, bukan hanya LAN, dan
ZeroTier di STB harus hidup dengan IP yang sama agar modem tersambung lagi
sendiri tanpa setting ulang. Perhatian dari klasifikasi kamus: ping ke
`10.243.176.236` dari os1 sempat 100% loss — cek `ip -br addr` dan
`zerotier-cli listnetworks` di STB ACS sebelum pemasangan.

## Menjalankan

```bash
cargo build --release
ACS_API_TOKEN='token-unik-anda' ./target/release/gobesnet-acs
```

Konfigurasi lewat environment:

| Variabel | Default | Keterangan |
|---|---|---|
| `ACS_CWMP_PORT` | `7547` | Port TR-069 untuk modem (bind `0.0.0.0`) |
| `ACS_API_PORT` | `7557` | Port API internal + panel (bind `0.0.0.0`) |
| `ACS_DB` | `gobesnet-acs.db` | File SQLite |
| `ACS_API_TOKEN` | *(wajib)* | Token API; tanpa ini API menolak semua |
| `ACS_SUMMON_OPTICAL` | `1` | `0` = summon tidak meminta jalur optik |

Buat pengguna panel:

```bash
ACS_NEW_PASSWORD='sandi-kuat' ./target/release/gobesnet-acs create-user cyber admin
```

## API internal (header `X-Api-Token`)

- `GET /api/stats` — total/online/offline/RX kritis
- `GET /api/devices?q=` — daftar/cari modem (tanpa kolom sandi), termasuk
  `wifi_clients_total`, MAC, VLAN, mode PON
- `GET /api/devices/{serial}` — detail + `wifi_associations` per SSID +
  `connected_devices` (belum terbukti modem asli) + parameter mentah
  (sandi disamarkan) + tugas
- `PATCH /api/devices/{serial}` — `{name, tag, billing_customer_id}`
- `POST /api/devices/{serial}/tasks` — `{kind: summon|reboot|set_ssid|set_wifi_password|set_pppoe, ...}`

Panel di `http://<host>:7557/` menampilkan statistik, daftar modem dengan
jumlah perangkat WiFi, dan detail berisi RX/TX/suhu, PPPoE, SSID, asosiasi
per SSID, serta daftar perangkat terhubung bila modem mengirimnya.

Tugas dikirim ke modem pada sesi CWMP berikutnya. Semua pembuatan tugas
tercatat di `audit_log`.

## Uji

```bash
cargo test
python3 tools/e2e_test.py   # 3 putaran simulator end-to-end
```
