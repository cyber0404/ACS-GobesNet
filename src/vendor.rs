//! Profil vendor: pemetaan kolom monitoring -> jalur parameter TR-069.
//!
//! Sumber: klasifikasi 39 virtual parameter ACS lama
//! (files/KLASIFIKASI-KAMUS-VIRTUAL-PARAMETER.md, hasil baca export os1
//! /root/acs-export-20261216). Satu fungsi per data — duplikat kamus lama
//! (MacAddress=PonMac=pppoeMac, pppIP=pppoeIP=IPTR069, temp=gettemp,
//! VlanId=vlan, pppUsername=pppoeUsername=pppoeUsername2,
//! uptimeDevice=getdeviceuptime=getpppuptime) dilebur jadi satu pemetaan.
//!
//! Status bukti: jalur di sini berasal dari kamus yang benar-benar dipakai
//! ACS lama untuk 226 modem Imam, tetapi ACS baru ini BELUM terbukti di
//! modem asli. Sebagian jalur vendor bertanda hubung terpotong saat
//! ekstraksi kamus (X_ALU, X_CT, X_ZTE) — bentuk utuhnya BELUM terbukti
//! dan TIDAK dikarang di sini. Karena itu pemetaan optik memakai pola
//! akhiran (.RXPower/.TransceiverTemperature di bawah WANDevice) yang
//! menangkap semua vendor kamus tanpa mengarang ejaan segmennya:
//! ALU, BDCOM EPON/GPON, CMCC EPON/GPON, CU EPON, FH EPON/GPON,
//! GponInterafceConfig (typo lama), GponInterfaceConfig, NOKIA,
//! RAISCOM EPON/GPON, CDATA, VSOL, ZTE, CT.

/// Token vendor optik dari kamus beserta status bentuk jalurnya.
/// `form_proven=false` = segmen terpotong tanda hubung saat ekstraksi
/// (X_ALU, X_CT, X_ZTE); hanya dikenali dari tokennya, ejaan utuh jalur
/// wajib dibuktikan di modem asli per model.
pub const OPTICAL_VENDORS: &[(&str, bool)] = &[
    ("ALU", false),
    ("BDCOM", true),
    ("CMCC", true),
    ("CU", true),
    ("FH", true),
    ("GponInterafceConfig", true), // typo memang ada di script lama
    ("GponInterfaceConfig", true),
    ("NOKIA", true),
    ("RAISCOM", true),
    ("CDATA", true),
    ("VSOL", true),
    ("ZTE", false),
    ("CT", false),
];

/// Kenali vendor optik dari satu jalur parameter, bila tokennya ada di kamus.
/// Mengembalikan (token, bentuk_jalur_terbukti_di_kamus).
pub fn optical_vendor_of(param: &str) -> Option<(&'static str, bool)> {
    let upper = param.to_ascii_uppercase();
    // Token panjang dicek lebih dulu agar "CT" tidak menelan segmen lain.
    let mut vendors: Vec<&(&str, bool)> = OPTICAL_VENDORS.iter().collect();
    vendors.sort_by_key(|(t, _)| std::cmp::Reverse(t.len()));
    for (token, proven) in vendors {
        let t = token.to_ascii_uppercase();
        // Token harus muncul sebagai bagian segmen X_<token>... atau segmen utuh.
        if upper.contains(&format!("X_{}", t)) || upper.contains(&format!(".{}.", t)) {
            return Some((token, *proven));
        }
    }
    None
}

/// Satu profil = jalur utama (untuk perintah Set/Get) satu keluarga modem.
/// Jalur utama optik per model tetap perlu dibuktikan di modem asli;
/// pembacaan nilai memakai pola multi-vendor di `column_for`.
#[derive(Debug, Clone, Copy)]
pub struct Profile {
    pub name: &'static str,
    /// true = jalur optik utama profil ini belum terbukti di modem asli
    /// (berasal dari kamus, bukan dari uji perangkat).
    pub optical_assumption: bool,
    pub uptime: &'static str,
    pub firmware: &'static str,
    pub serial: &'static str,
    pub rx_power: &'static str,
    pub tx_power: &'static str,
    pub temperature: &'static str,
    pub pppoe_username: &'static str,
    pub pppoe_status: &'static str,
    pub wan_ip: &'static str,
    pub mac_address: &'static str,
    pub ssid_24: &'static str,
    /// Kompatibilitas kolom lama; 4 SSID kini dibaca per indeks 1..8.
    #[allow(dead_code)]
    pub ssid_5: &'static str,
    pub wifi_password_24: &'static str,
    /// Jalur sandi WiFi alternatif dari kamus (X_HW/X_CMCC KeyPassphrase dll).
    #[allow(dead_code)] // kandidat kamus, dipakai saat Set utama fault (belum diimplementasikan)
    pub wifi_password_candidates: &'static [&'static str],
    pub pppoe_password: &'static str,
    pub vlan_id: &'static str,
    pub pon_mode: &'static str,
    pub connection_request_url: &'static str,
}

const PPP: &str = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1";
const WLAN1: &str = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1";

/// Huawei HG8145V5 (58 unit, terbanyak). Segmen optik ejaan typo lama
/// "X_GponInterafceConfig" memang tercatat di kamus.
pub const HUAWEI: Profile = Profile {
    name: "huawei-hg8145v5",
    optical_assumption: true,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime",
    firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.X_HW_SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower",
    tx_power: "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower",
    temperature: "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username",
    pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress",
    mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
    ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase",
    wifi_password_candidates: &[
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.X_HW_KeyPassphrase",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase",
        "Device.WiFi.AccessPoint.1.Security.KeyPassphrase",
    ],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password",
    vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN",
    pon_mode: "InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
};

/// ZTE F670L / GM630 / G680L. Bentuk utuh segmen optik X_ZTE... terpotong
/// di kamus (belum terbukti); jalur utama di bawah adalah tebakan lama yang
/// dipertahankan hanya sebagai kandidat Get, pembacaan memakai pola akhiran.
pub const ZTE: Profile = Profile {
    name: "zte-f670l-gm630",
    optical_assumption: true,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime",
    firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower",
    tx_power: "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower",
    temperature: "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username",
    pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress",
    mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
    ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase",
    wifi_password_candidates: &[
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase",
        "Device.WiFi.AccessPoint.1.Security.KeyPassphrase",
    ],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password",
    vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_BROADCOM_COM_VLANID",
    pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
};

/// FiberHome GM220-S (54 unit). Kamus: jalur FH EPON/GPON.
pub const FIBERHOME: Profile = Profile {
    name: "fiberhome-gm220s",
    optical_assumption: true,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime",
    firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower",
    tx_power: "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower",
    temperature: "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username",
    pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress",
    mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
    ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase",
    wifi_password_candidates: &[
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.X_CMCC_KeyPassphrase",
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase",
        "Device.WiFi.AccessPoint.1.Security.KeyPassphrase",
    ],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password",
    vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark",
    pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
};

/// AZV-63V9 (36 unit) dan model tak dikenal: TR-098/TR-181 generik kamus,
/// termasuk Device.Optical.Interface.1.RXPower dan
/// WANCommonInterfaceConfig.OpticalPower.
pub const GENERIC: Profile = Profile {
    name: "generic-tr098",
    optical_assumption: true,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime",
    firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "Device.Optical.Interface.1.RXPower",
    tx_power: "Device.Optical.Interface.1.TXPower",
    temperature: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username",
    pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress",
    mac_address: "InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID",
    ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase",
    wifi_password_candidates: &[
        "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase",
        "Device.WiFi.AccessPoint.1.Security.KeyPassphrase",
    ],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password",
    vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID",
    pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
};

/// Pilih profil dari ProductClass / Manufacturer pada Inform.
pub fn profile_for(product_class: &str, manufacturer: &str) -> &'static Profile {
    let pc = product_class.to_ascii_uppercase();
    let mf = manufacturer.to_ascii_uppercase();
    if pc.contains("HG8145") || mf.contains("HUAWEI") {
        &HUAWEI
    } else if pc.contains("F670") || pc.contains("GM630") || pc.contains("G680") || mf.contains("ZTE") {
        &ZTE
    } else if pc.contains("GM220") || mf.contains("FIBERHOME") || mf.contains("FIBER HOME") {
        &FIBERHOME
    } else {
        &GENERIC
    }
}

/// Indeks WLAN dari jalur asosiasi kamus:
/// WLANConfiguration.{1,2,3,5}.TotalAssociations /
/// .AssociatedDeviceNumberOfEntries dan
/// Device.WiFi.AccessPoint.*.AssociatedDeviceNumberOfEntries.
/// Mengembalikan indeks SSID-nya.
pub fn association_index(param: &str) -> Option<i64> {
    let seg: Vec<&str> = param.split('.').collect();
    let last = *seg.last()?;
    if last != "TotalAssociations" && last != "AssociatedDeviceNumberOfEntries" {
        return None;
    }
    for w in seg.windows(2) {
        if (w[0] == "WLANConfiguration" || w[0] == "AccessPoint") && seg.len() >= 3 {
            if let Ok(i) = w[1].parse::<i64>() {
                return Some(i);
            }
        }
    }
    None
}

/// Label 4 SSID yang diaktifkan Imam di tiap modem, menurut URUTAN indeks
/// WLAN yang terisi (bukan nomor indeks pasti — indeks per model belum
/// terbukti). Urutan: 2,4 rumahan (IP LAN lokal router), 5 rumahan,
/// 2,4 voucheran (IP pool MikroTik), 5 voucheran. Bila bukti modem asli
/// menunjukkan urutan lain, cukup ubah urutan label di sini.
pub const SSID_LABELS: [&str; 4] = [
    "2,4 GHz Rumahan",
    "5 GHz Rumahan",
    "2,4 GHz Voucher",
    "5 GHz Voucher",
];

/// Label SSID ke-`rank` (0-based) menurut urutan indeks yang terisi.
pub fn ssid_label(rank: usize) -> String {
    SSID_LABELS
        .get(rank)
        .map(|s| s.to_string())
        .unwrap_or_else(|| format!("SSID {}", rank + 1))
}

/// Band WiFi dari nilai parameter modem: "5" / "2.4" / None.
/// OperatingFrequencyBand TR-181 ("5GHz"/"2.4GHz"), Standard 802.11ac/ax
/// pasti 5 GHz, nama SSID mengandung 5G/5GHz juga petunjuk.
pub fn wifi_band(value: &str) -> Option<&'static str> {
    let v = value.to_ascii_lowercase().replace(' ', "");
    if v.contains("5ghz") || v.contains("5g") || v == "5" || v.contains("802.11ac")
        || v.contains("802.11ax") || v.ends_with("ac") && v.contains("802") {
        Some("5")
    } else if v.contains("2.4") || v.contains("2,4") || v.contains("24ghz") || v == "2.4" {
        Some("2.4")
    } else {
        None
    }
}

/// Indeks SSID dari jalur nama SSID:
/// InternetGatewayDevice.LANDevice.1.WLANConfiguration.{1..8}.SSID dan
/// Device.WiFi.SSID.{1..8}.SSID (TR-181).
pub fn ssid_index(param: &str) -> Option<i64> {
    let seg: Vec<&str> = param.split('.').collect();
    if seg.last() != Some(&"SSID") {
        return None;
    }
    for w in seg.windows(2) {
        if w[0] == "WLANConfiguration" || (w[0] == "SSID" && seg.contains(&"WiFi")) {
            if let Ok(i) = w[1].parse::<i64>() {
                if (1..=8).contains(&i) {
                    return Some(i);
                }
            }
        }
    }
    None
}

impl Profile {
    /// Jalur yang diminta saat Summon/refresh, mengikuti baca massal
    /// provision `default` lama (DeviceInfo, WLAN, WAN/PPPoE, VLAN, RX,
    /// suhu) + keempat SSID Imam: semua indeks WLANConfiguration 1..8
    /// dibaca (nama SSID, jumlah asosiasi, subtree perangkat terhubung),
    /// yang tampil hanya yang terisi — indeks pasti per model belum
    /// terbukti, jadi tidak dikarang.
    /// Risiko: sebagian CPE me-fault seluruh GetParameterValues bila satu
    /// jalur tidak ada; jalur optik bisa dimatikan lewat ACS_SUMMON_OPTICAL=0
    /// sampai terbukti per model di modem asli.
    pub fn summon_paths(&self, include_optical: bool) -> Vec<String> {
        self.summon_groups(include_optical)
            .into_iter()
            .flat_map(|(_, paths)| paths)
            .collect()
    }

    /// Summon dipecah per kelompok: satu jalur tidak ada (fault 9005 di
    /// modem asli Imam, mis. LANHostConfigManagement.MACAddress) hanya
    /// menggagalkan kelompoknya, lalu jalur itu dibuang dan sisa kelompok
    /// diantrekan ulang — kelompok lain tetap terbaca.
    pub fn summon_groups(&self, include_optical: bool) -> Vec<(&'static str, Vec<String>)> {
        let ppp = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1";
        let mut groups: Vec<(&'static str, Vec<String>)> = vec![
            ("identitas", vec![
                self.uptime.into(), self.firmware.into(), self.serial.into(),
                self.connection_request_url.into(),
                "InternetGatewayDevice.DeviceInfo.AccessType".into(),
                "InternetGatewayDevice.ManagementServer.PeriodicInformEnable".into(),
                "InternetGatewayDevice.ManagementServer.PeriodicInformInterval".into(),
                "InternetGatewayDevice.ManagementServer.ConnectionRequestUsername".into(),
                "InternetGatewayDevice.ManagementServer.ConnectionRequestPassword".into(),
            ]),
            ("pppoe-wan", vec![
                self.pppoe_username.into(), self.pppoe_status.into(),
                self.wan_ip.into(), self.mac_address.into(),
                format!("{}.MACAddress", ppp),
                format!("{}.Uptime", ppp),
                self.vlan_id.into(), self.pon_mode.into(),
            ]),
        ];
        let mut optik_group = ("optik", Vec::new());
        if include_optical {
            // Kandidat optik: jalur utama profil + alternatif kamus.
            // Yang ditolak modem dibuang otomatis (anti-fault 9005),
            // yang benar mengisi RX/TX/suhu.
            let mut opt = vec![self.rx_power.into(), self.tx_power.into(), self.temperature.into()];
            for alt in [
                "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.OpticalPower",
                "Device.Optical.Interface.1.RXPower",
                "Device.Optical.Interface.1.TXPower",
                "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower",
                "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower",
                "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature",
                "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower",
                "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower",
                "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature",
            ] {
                if !opt.iter().any(|x| x == alt) { opt.push(alt.into()); }
            }
            optik_group = ("optik", opt);
        }
        // 4 SSID Imam: semua indeks WLAN 1..8 dibaca; indeks yang tidak
        // ada di modem ditolak 9005 lalu dibuang, sisanya tetap terbaca.
        let mut ssid_paths: Vec<String> = Vec::new();
        for i in 1..=8 {
            for leaf in ["SSID", "Standard", "OperatingFrequencyBand", "Enable"] {
                ssid_paths.push(format!(
                    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.{}", i, leaf));
            }
        }
        groups.push(("ssid", ssid_paths));
        groups.push(("asosiasi", (1..=8).map(|i| format!(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.TotalAssociations", i)).collect()));
        let mut connected: Vec<String> = (1..=8).map(|i| format!(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.AssociatedDevice.", i)).collect();
        connected.push("InternetGatewayDevice.LANDevice.1.Hosts.Host.".into());
        groups.push(("perangkat-terhubung", connected));
        if include_optical { groups.push(optik_group); }
        // Buang duplikat dalam kelompok (mis. MAC utama = MAC PPPoE).
        for (_, paths) in &mut groups {
            let mut seen = std::collections::HashSet::new();
            paths.retain(|x| seen.insert(x.clone()));
        }
        groups
    }

    /// Petakan nama parameter mentah -> kolom devices. Satu fungsi per data
    /// (duplikat kamus lama dilebur). Pola mengikuti klasifikasi kamus:
    /// TR-098 dan TR-181, multi-vendor untuk optik.
    pub fn column_for(&self, param: &str) -> Option<&'static str> {
        let p = param;
        let seg: Vec<&str> = p.split('.').collect();
        let last = *seg.last().unwrap_or(&"");
        let has = |name: &str| seg.contains(&name);

        // --- Optik (redaman/RXPower + temp/gettemp kamus) ---
        if last == "RXPower" || last == "RxPower"
            || (last == "OpticalPower" && has("WANCommonInterfaceConfig"))
        {
            return Some("rx_power");
        }
        if last == "TXPower" || last == "TxPower" {
            return Some("tx_power");
        }
        if last == "TransceiverTemperature" {
            return Some("temperature");
        }
        // --- Identitas ---
        if last == "SerialNumber" && has("DeviceInfo")
            || last == "X_CU_SerialNumber" || last == "X_HW_SerialNumber"
        {
            return Some("device_serial");
        }
        if last == "SoftwareVersion" && has("DeviceInfo") {
            return Some("firmware");
        }
        if last == "UpTime" && has("DeviceInfo") {
            return Some("uptime_sec");
        }
        if last == "Uptime" && has("WANPPPConnection") {
            return Some("pppoe_uptime_sec");
        }
        if last == "X_HW_UpPortMode" || last == "WANAccessType" {
            return Some("pon_mode");
        }
        if last == "AccessType" && has("DeviceInfo") {
            return Some("access_type");
        }
        // --- PPPoE / WAN (pppUsername/pppoeUsername/pppoeUsername2 -> satu) ---
        if last == "Username" && (has("WANPPPConnection") || (has("PPP") && has("Interface"))) {
            return Some("pppoe_username");
        }
        if last == "ConnectionStatus" && has("WANPPPConnection") {
            return Some("pppoe_status");
        }
        // pppIP/pppoeIP/IPTR069 -> satu
        if last == "ExternalIPAddress" && (has("WANPPPConnection") || has("WANIPConnection")) {
            return Some("wan_ip");
        }
        if last == "IPAddress" && has("IP") && has("Interface") && has("IPv4Address") {
            return Some("wan_ip");
        }
        // MacAddress/PonMac/pppoeMac -> satu
        if last == "MACAddress"
            && (has("WANPPPConnection") || has("WANIPConnection")
                || has("LANHostConfigManagement") || (has("PPP") && has("Interface")))
        {
            return Some("mac_address");
        }
        // VlanId/vlan -> satu (termasuk X_HW_VLAN, X_CMCC_VLANIDMark,
        // X_BROADCOM_COM_VLANID)
        if matches!(last, "VLANID" | "VlanId" | "VLANId" | "X_HW_VLAN"
            | "X_CMCC_VLANIDMark" | "X_BROADCOM_COM_VLANID")
        {
            return Some("vlan_id");
        }
        // --- WiFi SSID ---
        if last == "SSID" {
            for w in seg.windows(2) {
                if w[0] == "WLANConfiguration" {
                    return match w[1] {
                        "1" => Some("ssid_24"),
                        "5" => Some("ssid_5"),
                        _ => None, // SSID 2/3 hanya parameter mentah
                    };
                }
                if w[0] == "SSID" && w[1] == "1" && has("WiFi") {
                    return Some("ssid_24");
                }
            }
        }
        if last == "ConnectionRequestURL" {
            return Some("connection_request_url");
        }
        if last == "ConnectionRequestUsername" {
            return Some("cr_username");
        }
        if last == "ConnectionRequestPassword" {
            return Some("cr_password");
        }
        None
    }
}

// PPP/WLAN1 dipakai dokumentasi jalur utama; cegah peringatan tak terpakai.
#[allow(dead_code)]
const _DOC_PATHS: (&str, &str) = (PPP, WLAN1);

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profile_selection_five_main_models() {
        assert_eq!(profile_for("HG8145V5", "Huawei").name, "huawei-hg8145v5");
        assert_eq!(profile_for("GM220-S", "FiberHome").name, "fiberhome-gm220s");
        assert_eq!(profile_for("AZV-63V9", "").name, "generic-tr098");
        assert_eq!(profile_for("F670L", "ZTE").name, "zte-f670l-gm630");
        assert_eq!(profile_for("GM630", "ZTE").name, "zte-f670l-gm630");
        assert_eq!(profile_for("G680L", "").name, "zte-f670l-gm630");
    }

    #[test]
    fn summon_paths_optical_toggle_and_associations() {
        let with = HUAWEI.summon_paths(true);
        let without = HUAWEI.summon_paths(false);
        assert!(with.len() > without.len());
        assert!(HUAWEI.summon_groups(true).len() >= 6, "summon harus per kelompok");
        assert!(without.iter().all(|p| !p.contains("Power")));
        // Keempat SSID Imam: semua indeks WLAN 1..8 dibaca saat summon.
        for i in 1..=8 {
            assert!(with.iter().any(|p| p == &format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID", i)), "SSID {}", i);
            assert!(with.iter().any(|p| p == &format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.TotalAssociations", i)));
            assert!(with.iter().any(|p| p == &format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.AssociatedDevice.", i)));
        }
    }

    #[test]
    fn ssid_index_and_labels() {
        for i in 1..=8 {
            assert_eq!(ssid_index(&format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID", i)), Some(i));
            assert_eq!(ssid_index(&format!("Device.WiFi.SSID.{}.SSID", i)), Some(i));
        }
        assert_eq!(ssid_index(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.9.SSID"), None);
        assert_eq!(ssid_index(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations"), None);
        assert_eq!(ssid_label(0), "2,4 GHz Rumahan");
        assert_eq!(ssid_label(1), "5 GHz Rumahan");
        assert_eq!(ssid_label(2), "2,4 GHz Voucher");
        assert_eq!(ssid_label(3), "5 GHz Voucher");
    }

    #[test]
    fn optical_dictionary_patterns() {
        // TR-181 dan WANCommonInterfaceConfig dari kamus
        assert_eq!(GENERIC.column_for("Device.Optical.Interface.1.RXPower"), Some("rx_power"));
        assert_eq!(
            GENERIC.column_for("InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.OpticalPower"),
            Some("rx_power")
        );
        // Vendor kamus dikenali dari akhiran tanpa mengarang segmennya
        for seg in ["X_BDCOM_GPON", "X_CMCC_EPON", "X_CU_EPON", "X_FH_GponInterfaceConfig",
                    "X_GponInterafceConfig", "X_GponInterfaceConfig", "X_NOKIA_GPON",
                    "X_RAISCOM_EPON", "X_CDATA_GPON", "X_VSOL_GPON"] {
            let p = format!("InternetGatewayDevice.WANDevice.1.{}.RXPower", seg);
            assert_eq!(GENERIC.column_for(&p), Some("rx_power"), "{}", p);
            let t = format!("InternetGatewayDevice.WANDevice.1.{}.TransceiverTemperature", seg);
            assert_eq!(GENERIC.column_for(&t), Some("temperature"), "{}", t);
        }
        // Segmen terpotong tanda hubung: dikenali tokennya, bentuk belum terbukti
        assert_eq!(optical_vendor_of("InternetGatewayDevice.WANDevice.1.X_ALU_GPON.RXPower"),
                   Some(("ALU", false)));
        assert_eq!(optical_vendor_of("InternetGatewayDevice.WANDevice.1.X_CT_GPON.RXPower"),
                   Some(("CT", false)));
        assert_eq!(optical_vendor_of("InternetGatewayDevice.WANDevice.1.X_ZTE_GPON.RXPower"),
                   Some(("ZTE", false)));
        assert_eq!(optical_vendor_of(HUAWEI.rx_power),
                   Some(("GponInterafceConfig", true)));
    }

    #[test]
    fn pppoe_wan_wifi_dictionary_patterns() {
        let g = GENERIC;
        assert_eq!(g.column_for("Device.PPP.Interface.1.Username"), Some("pppoe_username"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.2.WANConnectionDevice.1.WANPPPConnection.2.Username"),
                   Some("pppoe_username"));
        assert_eq!(g.column_for("Device.IP.Interface.1.IPv4Address.1.IPAddress"), Some("wan_ip"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.1.ExternalIPAddress"),
                   Some("wan_ip"));
        assert_eq!(g.column_for("Device.PPP.Interface.1.MACAddress"), Some("mac_address"));
        assert_eq!(g.column_for("InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.MACAddress"),
                   Some("mac_address"));
        assert_eq!(g.column_for("Device.WiFi.SSID.1.SSID"), Some("ssid_24"));
        assert_eq!(g.column_for("InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID"),
                   Some("ssid_5"));
        assert_eq!(g.column_for("InternetGatewayDevice.DeviceInfo.X_HW_SerialNumber"),
                   Some("device_serial"));
        assert_eq!(g.column_for("InternetGatewayDevice.DeviceInfo.X_CU_SerialNumber"),
                   Some("device_serial"));
        assert_eq!(g.column_for("Device.DeviceInfo.UpTime"), Some("uptime_sec"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Uptime"),
                   Some("pppoe_uptime_sec"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN"),
                   Some("vlan_id"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark"),
                   Some("vlan_id"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_BROADCOM_COM_VLANID"),
                   Some("vlan_id"));
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"),
                   Some("pon_mode"));
        assert_eq!(g.column_for("InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode"),
                   Some("pon_mode"));
        assert_eq!(g.column_for("InternetGatewayDevice.DeviceInfo.Manufacturer"), None);
        // Sandi tidak pernah jadi kolom tampil
        assert_eq!(g.column_for("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.X_HW_KeyPassphrase"), None);
        assert_eq!(g.column_for("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password"), None);
    }

    #[test]
    fn association_index_patterns() {
        for i in [1, 2, 3, 5] {
            let p = format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.TotalAssociations", i);
            assert_eq!(association_index(&p), Some(i));
        }
        assert_eq!(
            association_index("InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.AssociatedDeviceNumberOfEntries"),
            Some(2));
        assert_eq!(
            association_index("Device.WiFi.AccessPoint.3.AssociatedDeviceNumberOfEntries"),
            Some(3));
        assert_eq!(
            association_index("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"),
            None);
    }
}
