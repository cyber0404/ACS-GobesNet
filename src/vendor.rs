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
    pub display_name: &'static str,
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
    // Profil vendor AliJayaNet dari Imam (2026-12-17): match + semua
    // kandidat path persis daftar Imam.
    pub match_manufacturers: &'static [&'static str],
    pub match_models: &'static [&'static str],
    pub match_ouis: &'static [&'static str],
    pub rx_paths: &'static [&'static str],
    pub tx_paths: &'static [&'static str],
    pub temperature_paths: &'static [&'static str],
    pub pon_mode_paths: &'static [&'static str],
    pub wlan_ssid_paths: &'static [&'static str],
    pub wlan_password_paths: &'static [&'static str],
    pub pppoe_user_paths: &'static [&'static str],
    pub pppoe_pass_paths: &'static [&'static str],
    pub pppoe_ip_paths: &'static [&'static str],
    pub vlan_paths: &'static [&'static str],
    pub active_devices_paths: &'static [&'static str],
    pub uptime_paths: &'static [&'static str],
    pub super_admin_user_paths: &'static [&'static str],
    pub super_admin_pass_paths: &'static [&'static str],
}
pub const ALL_PROFILES: &[&Profile] = &[&ZTE,&HUAWEI,&FIBERHOME,&NOKIA,&CIOT_XPON,&GENERIC];

const PPP: &str = "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1";
const WLAN1: &str = "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1";

pub const ZTE: Profile = Profile {
    name: "zte", display_name: "ZTE (F460, F477/V2, F609/V9, F660, F663NV3A/V9, F670L, F673AV9)", optical_assumption: false,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime", firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower", tx_power: "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower", temperature: "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", wifi_password_candidates: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.PreSharedKey"],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ZTE-COM_VlanID", pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    match_manufacturers: &["ZTE", "ZTE Corporation", "ZXHN"],
    match_models: &["F460", "F470", "F477", "F609", "F620", "F623", "F660", "F6610", "F663", "F670", "F673", "F680", "F689", "G680"],
    match_ouis: &["F4B5AA", "D49E04", "18132D", "4413D0", "C0FD84", "94BF80", "44FB5A", "88D274", "9C6F52", "90869B", "1C2704", "309935", "30CC21", "B4DEDF", "E8A1F8", "F4E4AD", "E4CA12", "D49E09", "80B07B", "E447B3", "086083", "D49E05", "24D3F2", "48A74E", "38E1AA"],
    rx_paths: &["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CMCC_EponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CT-COM_EponInterfaceConfig.RXPower"],
    tx_paths: &["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower"],
    temperature_paths: &["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_CT-COM_EponInterfaceConfig.TransceiverTemperature"],
    pon_mode_paths: &["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType", "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.PONMode"],
    wlan_ssid_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"],
    wlan_password_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.PreSharedKey"],
    pppoe_user_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username"],
    pppoe_pass_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Password"],
    pppoe_ip_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.ExternalIPAddress"],
    vlan_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ZTE-COM_VlanID", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CT-COM_VlanID", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID"],
    active_devices_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations", "InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries"],
    uptime_paths: &["InternetGatewayDevice.DeviceInfo.UpTime"],
    super_admin_user_paths: &["InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName", "InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username"],
    super_admin_pass_paths: &["InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword", "InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password"],
};

pub const HUAWEI: Profile = Profile {
    name: "huawei", display_name: "Huawei (HG8245H/H5, HG8546M, HS8145C5, HG8145V5/X6, EG8141A5, EG8145V5)", optical_assumption: false,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime", firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.X_HW_SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower", tx_power: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower", temperature: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", wifi_password_candidates: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.PreSharedKey"],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN", pon_mode: "InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    match_manufacturers: &["Huawei", "Huawei Technologies"],
    match_models: &["HG8245", "HG8546", "HG8145", "HG8346", "HG8247", "HS8145", "HS8545", "HS8546", "HN8145", "EG8141", "EG8145", "EG8041", "K562"],
    match_ouis: &["00259E", "4846FB", "00E0FC", "286ED4", "54A51B", "04F938", "346BD3", "88E3AB", "F4E3FB", "AC853D", "70723C", "D46AA8", "E0247F", "4C5499", "00464B"],
    rx_paths: &["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_HW_EponInterfaceConfig.RXPower"],
    tx_paths: &["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower"],
    temperature_paths: &["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature"],
    pon_mode_paths: &["InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode", "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"],
    wlan_ssid_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"],
    wlan_password_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.PreSharedKey"],
    pppoe_user_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username"],
    pppoe_pass_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Password"],
    pppoe_ip_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.ExternalIPAddress"],
    vlan_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.X_HW_VLAN"],
    active_devices_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations", "InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries"],
    uptime_paths: &["InternetGatewayDevice.DeviceInfo.UpTime"],
    super_admin_user_paths: &["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName", "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName"],
    super_admin_pass_paths: &["InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password", "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password"],
};

pub const FIBERHOME: Profile = Profile {
    name: "fiberhome", display_name: "FiberHome (AN5506, HG6243C, HG6145D2/F, HG6821T, SR1041F)", optical_assumption: false,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime", firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower", tx_power: "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower", temperature: "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", wifi_password_candidates: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_FH_VLAN", pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    match_manufacturers: &["FiberHome", "FH", "Wuhan FiberHome"],
    match_models: &["AN5506", "HG6243", "HG6143", "HG6145", "HG6245", "HG6821", "SR1041"],
    match_ouis: &["001D0F", "0475F5", "7054F5", "C85A9F", "E067B3"],
    rx_paths: &["InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_FH_EponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower"],
    tx_paths: &["InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_FH_EponInterfaceConfig.TXPower"],
    temperature_paths: &["InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_FH_EponInterfaceConfig.TransceiverTemperature"],
    pon_mode_paths: &["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"],
    wlan_ssid_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"],
    wlan_password_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"],
    pppoe_user_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username"],
    pppoe_pass_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password"],
    pppoe_ip_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress"],
    vlan_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_FH_VLAN", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID"],
    active_devices_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations", "InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries"],
    uptime_paths: &["InternetGatewayDevice.DeviceInfo.UpTime"],
    super_admin_user_paths: &["InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperUsername", "InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebUsername"],
    super_admin_pass_paths: &["InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword", "InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebPassword"],
};

pub const NOKIA: Profile = Profile {
    name: "nokia", display_name: "Nokia / Alcatel-Lucent (G-140W-F, G-240W-F, G-2425G-A, G-2426G-A)", optical_assumption: false,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime", firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.RXPower", tx_power: "InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.TXPower", temperature: "InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", wifi_password_candidates: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "Device.WiFi.AccessPoint.1.Security.KeyPassphrase"],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ALU_COM_VlanID", pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    match_manufacturers: &["Nokia", "ALCL", "Alcatel-Lucent", "ALU"],
    match_models: &["G-240W", "G-2425", "G-2426", "G-140W", "G-1425", "G-240G"],
    match_ouis: &["001915", "306893", "7062B8", "A47AA4", "D0768F"],
    rx_paths: &["InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_ALU-COM_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_NOKIA_GponInterfaceConfig.RXPower", "Device.Optical.Interface.1.X_ALU-COM_RxPower"],
    tx_paths: &["InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_NOKIA_GponInterfaceConfig.TXPower"],
    temperature_paths: &["InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_NOKIA_GponInterfaceConfig.TransceiverTemperature"],
    pon_mode_paths: &["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"],
    wlan_ssid_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", "Device.WiFi.SSID.1.SSID"],
    wlan_password_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "Device.WiFi.AccessPoint.1.Security.KeyPassphrase"],
    pppoe_user_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "Device.PPP.Interface.1.Username"],
    pppoe_pass_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", "Device.PPP.Interface.1.Password"],
    pppoe_ip_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", "Device.IP.Interface.1.IPv4Address.1.IPAddress"],
    vlan_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ALU_COM_VlanID", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID"],
    active_devices_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations", "Device.WiFi.AccessPoint.1.AssociatedDeviceNumberOfEntries"],
    uptime_paths: &["InternetGatewayDevice.DeviceInfo.UpTime", "Device.DeviceInfo.UpTime"],
    super_admin_user_paths: &["InternetGatewayDevice.User.1.Username"],
    super_admin_pass_paths: &["InternetGatewayDevice.User.1.Password"],
};

pub const CIOT_XPON: Profile = Profile {
    name: "ciot-xpon", display_name: "CIOT / ZICG / RTEG / CMCC / VSOL / CDATA XPON (GM220-S, GM630, F609V9, F650, FF663008, M63X)", optical_assumption: false,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime", firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower", tx_power: "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TXPower", temperature: "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", wifi_password_candidates: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark", pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    match_manufacturers: &["CIOT", "ZICG", "RTEG", "CMCC", "VSOL", "CDATA", "Raisecom", "BDCOM", "AZVG"],
    match_models: &["GM220", "GM630", "F609V9", "F650", "FF663", "M63X", "V280", "FD5", "ONT", "XPON", "AZV"],
    match_ouis: &["1C25E1", "442295", "14ADCA", "D47EE4", "FCF29F", "A09B12", "2C3341", "44E6B0", "C0D0FF", "94FF61", "B4E46B", "68D482", "84C9C6", "082E27"],
    rx_paths: &["InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CMCC_EponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CT-COM_EponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower"],
    tx_paths: &["InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower"],
    temperature_paths: &["InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_CT-COM_EponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature"],
    pon_mode_paths: &["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"],
    wlan_ssid_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"],
    wlan_password_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase"],
    pppoe_user_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username"],
    pppoe_pass_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password"],
    pppoe_ip_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress"],
    vlan_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CT-COM_VlanID", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID"],
    active_devices_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations", "InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries"],
    uptime_paths: &["InternetGatewayDevice.DeviceInfo.UpTime"],
    super_admin_user_paths: &["InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username", "InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Username", "InternetGatewayDevice.X_CU_Function.Web.UserName"],
    super_admin_pass_paths: &["InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password", "InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Password", "InternetGatewayDevice.X_CU_Function.Web.UserPassword"],
};

pub const GENERIC: Profile = Profile {
    name: "generic", display_name: "Generic TR-098 / TR-181 (TP-Link, Tenda, Netlink, Hioso, MikroTik, Lainnya)", optical_assumption: false,
    uptime: "InternetGatewayDevice.DeviceInfo.UpTime", firmware: "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    serial: "InternetGatewayDevice.DeviceInfo.SerialNumber",
    rx_power: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower", tx_power: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower", temperature: "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature",
    pppoe_username: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", pppoe_status: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus",
    wan_ip: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", mac_address: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress",
    ssid_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", ssid_5: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID",
    wifi_password_24: "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", wifi_password_candidates: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "Device.WiFi.AccessPoint.1.Security.KeyPassphrase"],
    pppoe_password: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", vlan_id: "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN", pon_mode: "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType",
    connection_request_url: "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    match_manufacturers: &[],
    match_models: &[],
    match_ouis: &[],
    rx_paths: &["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower", "InternetGatewayDevice.WANDevice.1.X_CT-COM_GponInterfaceConfig.RXPower"],
    tx_paths: &["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower", "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower"],
    temperature_paths: &["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature", "InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TransceiverTemperature"],
    pon_mode_paths: &["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType", "InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode"],
    wlan_ssid_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"],
    wlan_password_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.PreSharedKey.1.KeyPassphrase", "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.KeyPassphrase", "Device.WiFi.AccessPoint.1.Security.KeyPassphrase"],
    pppoe_user_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username", "Device.PPP.Interface.1.Username"],
    pppoe_pass_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password", "Device.PPP.Interface.1.Password"],
    pppoe_ip_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress", "Device.IP.Interface.1.IPv4Address.1.IPAddress"],
    vlan_paths: &["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ZTE-COM_VlanID", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark", "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID"],
    active_devices_paths: &["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations", "InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries", "Device.WiFi.AccessPoint.1.AssociatedDeviceNumberOfEntries"],
    uptime_paths: &["InternetGatewayDevice.DeviceInfo.UpTime", "Device.DeviceInfo.UpTime"],
    super_admin_user_paths: &["InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName", "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName"],
    super_admin_pass_paths: &["InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword", "InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password"],
};

/// Pilih profil: manufacturer dulu (GM220 FiberHome vs CIOT, GM630
/// ZICG vs ZTE tumpang tindih model), lalu OUI, lalu model.
pub fn profile_for(product_class: &str, manufacturer: &str) -> &'static Profile {
    profile_for_oui(product_class, manufacturer, "")
}
pub fn profile_for_oui(product_class: &str, manufacturer: &str, oui: &str) -> &'static Profile {
    let pc = product_class.to_ascii_uppercase().replace(['-',' '], "");
    let mf = manufacturer.to_ascii_uppercase();
    let oui = oui.to_ascii_uppercase().replace([':', '-'], "");
    for p in ALL_PROFILES.iter().filter(|p| p.name != "generic") {
        if p.match_manufacturers.iter().any(|m| mf.contains(&m.to_ascii_uppercase())) { return p; }
    }
    if !oui.is_empty() {
        for p in ALL_PROFILES.iter().filter(|p| p.name != "generic") {
            if p.match_ouis.iter().any(|o| *o == oui) { return p; }
        }
    }
    // Model terpanjang dulu agar F609V9 (CIOT) menang atas F609 (ZTE).
    let mut best: Option<(&Profile, usize)> = None;
    for p in ALL_PROFILES.iter().filter(|p| p.name != "generic") {
        for m in p.match_models {
            let mm = m.to_ascii_uppercase().replace(['-',' '], "");
            if pc.contains(&mm) && best.map(|(_,l)| mm.len()>l).unwrap_or(true) {
                best = Some((p, mm.len()));
            }
        }
    }
    if let Some((p,_)) = best { return p; }
    &GENERIC
}
pub fn profile_by_name(name: &str) -> Option<&'static Profile> {
    ALL_PROFILES.iter().find(|p| p.name == name).copied()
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
                if (1..=16).contains(&i) {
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
        // Cara TR069-RUST: multi-RPC partial subtree per modul
        // (WAN & Optik, WLAN, Hosts, DeviceInfo), BUKAN satu
        // GetParameterValues raksasa WANDevice.1.+WLAN+Hosts+...
        // Huawei HG8145V5/AZV me-fault/timeout subtree raksasa itu
        // sehingga semua data kosong. Modul sempit + jalur daun
        // vendor Imam: fault satu modul tidak membunuh modul lain.
        if self.name == "huawei" {
            // Persis TR069-RUST refresh_subtrees_for TR-098: satu subtree
            // per RPC, WANDevice.1. utuh (RX X_GponInterfaceConfig +
            // PPPoE semua WANConnectionDevice ikut), bukan modul sempit
            // daun vendor yang di Huawei fault/pending.
            return vec![
                // Modul penting dulu: WAN (RX+PPPoE), WLAN (SSID+device),
                // Hosts. Management/UserInterface terakhir agar sesi
                // pendek Huawei tidak habis sebelum data utama terbaca.
                ("deviceinfo", vec!["InternetGatewayDevice.DeviceInfo.".into()]),
                ("wan", vec!["InternetGatewayDevice.WANDevice.1.".into()]),
                // Persis TR069-RUST/genieacs: subtree WLAN utuh satu RPC.
                // Grup daun 1..8 (Standard/Enable indeks tak ada) me-fault
                // Huawei sehingga SSID 58 HG8145V5 kosong; parent subtree
                // mengembalikan SSID/Enable/TotalAssociations/AssociatedDevice
                // yang didukung saja. Fallback .1. -> .1.SSID di main.rs.
                ("wlan-ssid", (1..=8).flat_map(|i| [format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID",i),format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.Enable",i),format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.TotalAssociations",i)]).collect()),
                ("wlan", vec!["InternetGatewayDevice.LANDevice.1.WLANConfiguration.".into()]),
                ("hosts", vec!["InternetGatewayDevice.LANDevice.1.Hosts.".into()]),
                ("lanhost", vec!["InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.".into()]),
                ("laneth", vec!["InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.".into()]),
                ("management", vec!["InternetGatewayDevice.ManagementServer.".into()]),
                ("userinterface", vec!["InternetGatewayDevice.UserInterface.".into()]),
            ];
        }
        let mut wan: Vec<String> = vec![
            "InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.".into(),
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.".into(),
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.".into(),
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANIPConnection.".into(),
        ];
        if include_optical {
            // Subtree parent optik vendor (sempit): RX/TX/suhu sekaligus,
            // daun yang tidak ada tidak me-fault seluruh modul.
            for x in self.rx_paths.iter().chain(self.tx_paths.iter())
                .chain(self.temperature_paths.iter()) {
                if let Some((parent, _)) = x.rsplit_once('.') {
                    wan.push(format!("{}.", parent));
                }
            }
            if matches!(self.name, "ciot-xpon" | "generic") {
                wan.push("Device.Optical.".into());
            }
        }
        wan.extend(self.pppoe_user_paths.iter().map(|x| x.to_string()));
        wan.extend(self.vlan_paths.iter().map(|x| x.to_string()));
        wan.sort(); wan.dedup();
        let mut groups: Vec<(&'static str, Vec<String>)> = vec![
            ("wan", wan),
            ("wlan-ssid", (1..=8).flat_map(|i| [format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID",i),format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.Enable",i),format!("InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.TotalAssociations",i)]).collect()),
            ("wlan", vec!["InternetGatewayDevice.LANDevice.1.WLANConfiguration.".into()]),
            ("hosts", vec!["InternetGatewayDevice.LANDevice.1.Hosts.".into()]),
            ("identitas", vec![
                "InternetGatewayDevice.DeviceInfo.".into(),
                "InternetGatewayDevice.ManagementServer.".into(),
            ]),
        ];
        if self.wlan_ssid_paths.iter().chain(self.rx_paths.iter())
            .chain(self.pppoe_user_paths.iter()).any(|x| x.starts_with("Device.")) {
            groups.push(("tr181", vec![
                "Device.Optical.".into(), "Device.WiFi.".into(),
                "Device.PPP.".into(), "Device.IP.".into(),
            ]));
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
        if last == "RXPower" || last == "RxPower" || last == "RXOpticalPower"
            || last == "RxOpticalPower" || last == "OpticalRXPower"
            || (last == "OpticalPower" && has("WANCommonInterfaceConfig"))
        {
            return Some("rx_power");
        }
        if last == "TXPower" || last == "TxPower" || last == "TXOpticalPower"
            || last == "TxOpticalPower" || last == "OpticalTXPower" {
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
                || has("LANHostConfigManagement") || has("LANEthernetInterfaceConfig")
                || (has("PPP") && has("Interface")))
        {
            return Some("mac_address");
        }
        // VlanId/vlan -> satu (termasuk X_HW_VLAN, X_CMCC_VLANIDMark,
        // X_BROADCOM_COM_VLANID)
        if matches!(last, "VLANID" | "VlanId" | "VLANId" | "X_HW_VLAN"
            | "X_CMCC_VLANIDMark" | "X_BROADCOM_COM_VLANID" | "X_ZTE-COM_VlanID"
            | "X_CT-COM_VlanID" | "X_ALU-COM_VlanID")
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
        if self.super_admin_user_paths.contains(&p) { return Some("super_admin_user"); }
        if self.super_admin_pass_paths.contains(&p) { return Some("super_admin_pass"); }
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
        assert_eq!(profile_for("HG8145V5", "Huawei").name, "huawei");
        assert_eq!(profile_for("GM220-S", "FiberHome").name, "fiberhome");
        assert_eq!(profile_for("AZV-63V9", "AZVG").name, "ciot-xpon");
        assert_eq!(profile_for("F670L", "ZTE").name, "zte");
        assert_eq!(profile_for("GM630", "ZICG").name, "ciot-xpon");
        assert_eq!(profile_for("GM220-S", "ZICG").name, "ciot-xpon");
        assert_eq!(profile_for("G-2426G-A", "Nokia").name, "nokia");
        assert_eq!(profile_for_oui("XPON", "", "F4B5AA").name, "zte");
        assert_eq!(profile_for("G680L", "").name, "zte");
    }

    #[test]
    fn summon_paths_optical_toggle_and_associations() {
        // Summon subtree parsial (TR069-RUST): modem kirim semua yang
        // didukung, tanpa fault jalur daun.
        let groups = HUAWEI.summon_groups(true);
        let paths: Vec<&String> = groups.iter().flat_map(|(_, v)| v).collect();
        for want in ["InternetGatewayDevice.WANDevice.1.",
                     "InternetGatewayDevice.LANDevice.1.WLANConfiguration.",
                     "InternetGatewayDevice.LANDevice.1.Hosts.",
                     "InternetGatewayDevice.DeviceInfo.",
                     "InternetGatewayDevice.UserInterface."] {
            assert!(paths.iter().any(|p| *p == want), "modul {}", want);
        }
        // Huawei persis TR069-RUST: WANDevice.1. utuh satu RPC.
        assert!(paths.iter().any(|p| *p == "InternetGatewayDevice.WANDevice.1."));
    }

    #[test]
    fn ssid_index_and_labels() {
        for i in 1..=8 {
            assert_eq!(ssid_index(&format!(
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.{}.SSID", i)), Some(i));
            assert_eq!(ssid_index(&format!("Device.WiFi.SSID.{}.SSID", i)), Some(i));
        }
        assert_eq!(ssid_index(
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.9.SSID"), Some(9));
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
                   Some(("GponInterfaceConfig", true)));
        assert_eq!(GENERIC.column_for("InternetGatewayDevice.WANDevice.1.X_ZTE.RXOpticalPower"), Some("rx_power"));
        assert_eq!(GENERIC.column_for("InternetGatewayDevice.WANDevice.1.X_ZTE.TXOpticalPower"), Some("tx_power"));
        assert!(!HUAWEI.summon_paths(true).iter().any(|x| x.ends_with("OperatingFrequencyBand")));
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
