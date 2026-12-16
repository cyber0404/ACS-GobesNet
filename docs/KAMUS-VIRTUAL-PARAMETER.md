# Klasifikasi 39 Virtual Parameter ACS Lama

*Hasil baca export os1 `/root/acs-export-20261216`, 17 Desember 2026. Read-only, tanpa nilai kredensial.*

## Kesimpulan

- Tidak ada satu pun virtual parameter WA/GPS/ODP/peta/portal. Semuanya monitoring/remote/identitas — semua dipakai, tidak ada yang dibuang atas dasar itu.
- Banyak duplikat: MacAddress=PonMac=pppoeMac, pppIP=pppoeIP=IPTR069, temp=gettemp, VlanId=vlan, pppUsername=pppoeUsername=pppoeUsername2, uptimeDevice=getdeviceuptime=getpppuptime. Di ACS baru cukup satu fungsi per data.
- URL ACS di semua modem menurut Imam: `http://10.243.176.236:7547/` (IP ZeroTier STB ACS).

## Kelompok fungsi

### Optik
- `redaman` dan `RXPower` (versi lebih lengkap, tambah CDATA/VSOL): `Device.Optical.Interface.1.RXPower`, `InternetGatewayDevice.WANDevice.*.WANCommonInterfaceConfig.OpticalPower`, dan jalur vendor `InternetGatewayDevice.WANDevice.*.<vendor>.RXPower` untuk ALU, BDCOM EPON/GPON, CMCC EPON/GPON, CU EPON, FH EPON/GPON, GponInterafceConfig (typo di script lama), GponInterfaceConfig, NOKIA, RAISCOM EPON/GPON, CDATA, VSOL, ZTE, CT.
- `temp`/`gettemp`: jalur vendor yang sama dengan akhiran `TransceiverTemperature`.
- Catatan: sebagian jalur vendor bertanda hubung terpotong saat ekstraksi (X_ALU, X_CT, X_ZTE) — bentuk utuhnya wajib dibuktikan di modem asli per model.

### PPPoE / WAN
- Username: `Device.PPP.Interface.*.Username`, `InternetGatewayDevice.WANDevice.*.WANConnectionDevice.*.WANPPPConnection.*.Username`.
- Sandi PPPoE: `WANPPPConnection.*.Password` (jalur saja; nilai tidak pernah ditampilkan).
- IP WAN: `Device.IP.Interface.*.IPv4Address.*.IPAddress`, `WANIPConnection.*.ExternalIPAddress`, `WANPPPConnection.*.ExternalIPAddress`, plus varian instance tetap 1/2.
- MAC: `Device.PPP.Interface.*.MACAddress`, `LANHostConfigManagement.MACAddress`, `WANIP/WANPPPConnection.*.MACAddress`.
- Tipe WAN, VLAN ID/mode (termasuk X_HW_VLAN, X_CMCC_VLANIDMark, X_BROADCOM_COM_VLANID), mode PON (`WANCommonInterfaceConfig.WANAccessType`, `DeviceInfo.X_HW_UpPortMode`), tipe akses (`DeviceInfo.AccessType`).

### WiFi dan perangkat terhubung
- SSID: `Device.WiFi.SSID.1.SSID`, `InternetGatewayDevice.LANDevice.*.WLANConfiguration.1.SSID`.
- Sandi WiFi: `Device.WiFi.AccessPoint.*.Security.KeyPassphrase`, `WLANConfiguration.*.KeyPassphrase`, `PreSharedKey.1.KeyPassphrase`, `X_CMCC_KeyPassphrase`, `X_HW_KeyPassphrase`.
- Jumlah perangkat terhubung: `WLANConfiguration.1.TotalAssociations`, `WLANConfiguration.2/3/5.TotalAssociations`, `Device.WiFi.AccessPoint.*.AssociatedDeviceNumberOfEntries`, `WLANConfiguration.*.AssociatedDeviceNumberOfEntries/TotalAssociations`.
- Kamus lama hanya menghitung jumlah asosiasi; daftar hostname/MAC/IP per perangkat belum ada di kamus dan harus dibuktikan dari jalur AssociatedDevice/Hosts per model saat uji modem asli.

### Identitas perangkat
- Serial: `DeviceInfo.SerialNumber` (TR-098 dan TR-181), `X_CU_SerialNumber`, `X_HW_SerialNumber`.
- Firmware: `DeviceInfo.SoftwareVersion`.
- Uptime: `DeviceInfo.UpTime`, `WANPPPConnection.*.Uptime`.

### Akun modem
- Superadmin/admin biasa username+sandi lewat jalur vendor FH/HW/ZTE/CT/CU/CMCC dan `InternetGatewayDevice.User.1/2`. Di ACS baru: hanya admin, tidak tampil di daftar, tercatat audit.

## Provision lama

- `bootstrap`: deklarasi virtual parameter/tag.
- `default`: baca massal DeviceInfo, LAN/DHCP, WLAN, WAN/PPPoE, VLAN, RX, suhu.
- `inform`: ManagementServer username/password, ConnectionRequest username/password, PeriodicInformEnable/Interval (TR-098 dan TR-181).

## ZeroTier (cek dari os1, 17 Des 2026)

- Jaringan `OLT Gobes Net`, IP ZeroTier os1 `10.243.23.186/16`.
- Peer STB ACS terbukti dari path LAN `192.168.4.52`, status DIRECT — ZeroTier di STB ACS hidup, tidak ikut terhapus.
- Namun ping ke `10.243.176.236` dari os1 100% loss dan port 22/7547 tertutup dari os1. Penyebab belum terbukti: IP antarmuka berubah, IP tidak terpasang, atau firewall. Wajib dicek di STB ACS sendiri (`ip -br addr`, `zerotier-cli listnetworks`) sebelum ACS baru dipasang, karena semua modem menunjuk ke IP itu.
