use crate::db::Db;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt;
use std::path::Path;
use std::sync::{Arc, RwLock};

const EMBEDDED_PROFILES: &str = include_str!("../../profiles/indonesian_onts.toml");
const PROFILES_SETTING_KEY: &str = "vendor_profiles_json";

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct ProfileFile {
    pub profiles: Vec<VendorProfile>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct VendorProfile {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub match_manufacturers: Vec<String>,
    #[serde(default)]
    pub match_models: Vec<String>,
    #[serde(default)]
    pub match_ouis: Vec<String>,
    #[serde(default)]
    pub rx_power_paths: Vec<String>,
    #[serde(default)]
    pub tx_power_paths: Vec<String>,
    #[serde(default)]
    pub temperature_paths: Vec<String>,
    #[serde(default)]
    pub pon_mode_paths: Vec<String>,
    #[serde(default)]
    pub wlan_ssid_paths: Vec<String>,
    #[serde(default)]
    pub wlan_password_paths: Vec<String>,
    #[serde(default)]
    pub wlan_standard_paths: Vec<String>,
    #[serde(default)]
    pub associated_mac_paths: Vec<String>,
    #[serde(default)]
    pub associated_ip_paths: Vec<String>,
    #[serde(default)]
    pub associated_name_paths: Vec<String>,
    #[serde(default)]
    pub associated_rssi_paths: Vec<String>,
    #[serde(default)]
    pub associated_snr_paths: Vec<String>,
    #[serde(default)]
    pub associated_noise_paths: Vec<String>,
    #[serde(default)]
    pub associated_radio_paths: Vec<String>,
    #[serde(default)]
    pub associated_mode_paths: Vec<String>,
    #[serde(default)]
    pub associated_rate_paths: Vec<String>,
    #[serde(default)]
    pub associated_auth_paths: Vec<String>,
    #[serde(default)]
    pub pppoe_user_paths: Vec<String>,
    #[serde(default)]
    pub pppoe_pass_paths: Vec<String>,
    #[serde(default)]
    pub pppoe_ip_paths: Vec<String>,
    #[serde(default)]
    pub vlan_paths: Vec<String>,
    #[serde(default)]
    pub active_devices_paths: Vec<String>,
    #[serde(default)]
    pub uptime_paths: Vec<String>,
    #[serde(default)]
    pub super_admin_user_paths: Vec<String>,
    #[serde(default)]
    pub super_admin_pass_paths: Vec<String>,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct NormalizedTelemetry {
    pub vendor_profile: String,
    pub rx_power: Option<f64>,
    pub rx_source_path: String,
    pub rx_raw_value: String,
    pub tx_power: Option<f64>,
    pub temperature: Option<f64>,
    pub pon_mode: String,
    pub pon_mac: String,
    pub wlan_ssid: String,
    pub wlan_password: String,
    pub pppoe_username: String,
    pub pppoe_ip: String,
    pub wan_mac: String,
    pub vlan_id: String,
    pub active_devices: i64,
    pub uptime_seconds: i64,
}

#[derive(Clone)]
pub struct VendorEngine {
    profiles: Arc<RwLock<Vec<VendorProfile>>>,
    db: Option<Db>,
}

impl fmt::Debug for VendorEngine {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("VendorEngine")
            .field("profiles", &self.len())
            .field("persistent", &self.db.is_some())
            .finish()
    }
}

impl VendorEngine {
    pub fn load(profiles_dir: Option<&str>, db: Option<Db>) -> Self {
        let mut profiles = Vec::new();

        // Profil yang sudah diedit lewat UI disimpan di tabel settings agar tidak
        // tertimpa file TOML bawaan saat upgrade/install ulang.
        if let Some(database) = db.as_ref() {
            if let Ok(settings) = database.get_all_settings() {
                if let Some(raw) = settings.get(PROFILES_SETTING_KEY) {
                    if let Ok(stored) = serde_json::from_str::<Vec<VendorProfile>>(raw) {
                        if !stored.is_empty() {
                            profiles = stored;
                        }
                    }
                }
            }
        }

        if profiles.is_empty() {
            if let Some(dir) = profiles_dir {
                let p = Path::new(dir).join("indonesian_onts.toml");
                if let Ok(content) = std::fs::read_to_string(&p) {
                    if let Ok(parsed) = toml::from_str::<ProfileFile>(&content) {
                        profiles = parsed.profiles;
                    }
                }
            }
        }
        // Profil tersimpan dari UI tidak boleh membekukan jalur
        // parameter versi lama: jalur bawaan baru (mis. RX F477V2
        // X_CU_WANEPON) digabung ke profil tersimpan, urutan bawaan
        // menang, jalur kustom Imam dipertahankan sesudahnya.
        {
            let embedded: ProfileFile =
                toml::from_str(EMBEDDED_PROFILES).expect("Embedded indonesian_onts.toml invalid");
            if profiles.is_empty() {
                profiles = embedded.profiles;
            } else {
                for emb in embedded.profiles {
                    if let Some(stored) = profiles.iter_mut().find(|p| p.id == emb.id) {
                        macro_rules! merge_paths {
                            ($field:ident) => {{
                                let mut merged = emb.$field.clone();
                                for path in stored.$field.iter() {
                                    if !merged.contains(path) { merged.push(path.clone()); }
                                }
                                stored.$field = merged;
                            }};
                        }
                        merge_paths!(rx_power_paths);
                        merge_paths!(tx_power_paths);
                        merge_paths!(temperature_paths);
                        merge_paths!(pon_mode_paths);
                        merge_paths!(pppoe_user_paths);
                        merge_paths!(pppoe_ip_paths);
                    } else {
                        profiles.push(emb);
                    }
                }
            }
        }
        Self {
            profiles: Arc::new(RwLock::new(profiles)),
            db,
        }
    }

    pub fn len(&self) -> usize {
        self.profiles.read().map(|p| p.len()).unwrap_or(0)
    }

    pub fn list_profiles(&self) -> Vec<VendorProfile> {
        self.profiles
            .read()
            .map(|profiles| profiles.clone())
            .unwrap_or_default()
    }

    pub fn profile_for_device(
        &self,
        oui: &str,
        manufacturer: &str,
        model: &str,
    ) -> Option<VendorProfile> {
        let profiles = self
            .profiles
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if profiles.is_empty() {
            return None;
        }
        detect_profile_in(&profiles, oui, manufacturer, model).cloned()
    }

    /// Jalur RX persis profil modem untuk refresh redaman ringan:
    /// hanya parameter optik, bukan subtree WAN penuh.
    pub fn rx_refresh_paths(&self, oui: &str, manufacturer: &str, model: &str) -> Vec<String> {
        let profiles = self.profiles.read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let Some(profile) = detect_profile_in(&profiles, oui, manufacturer, model) else {
            return Vec::new();
        };
        let generic = profiles.iter().find(|p| p.id == "generic");
        let mut out: Vec<String> = Vec::new();
        for path in profile.rx_power_paths.iter()
            .chain(generic.iter().flat_map(|g| g.rx_power_paths.iter()))
            .chain(profile.pon_mode_paths.iter())
        {
            if !out.contains(path) { out.push(path.clone()); }
        }
        out
    }

    fn persist_profiles(&self, profiles: &[VendorProfile]) -> Result<(), String> {
        let Some(database) = self.db.as_ref() else {
            return Ok(());
        };
        let raw = serde_json::to_string(profiles)
            .map_err(|e| format!("Gagal serialisasi profil vendor: {e}"))?;
        let mut items = HashMap::new();
        items.insert(PROFILES_SETTING_KEY.to_string(), raw);
        database
            .save_settings(&items)
            .map_err(|e| format!("Gagal menyimpan profil vendor ke database: {e}"))
    }

    pub fn create_profile(&self, profile: VendorProfile) -> Result<VendorProfile, String> {
        let normalized = normalize_vendor_profile(profile)?;
        let mut guard = self
            .profiles
            .write()
            .map_err(|_| "Gagal mengunci daftar profil vendor".to_string())?;
        if guard.iter().any(|p| p.id == normalized.id) {
            return Err(format!("ID profil vendor '{}' sudah dipakai", normalized.id));
        }
        let mut next = guard.clone();
        next.push(normalized.clone());
        self.persist_profiles(&next)?;
        *guard = next;
        Ok(normalized)
    }

    pub fn update_profile(
        &self,
        existing_id: &str,
        profile: VendorProfile,
    ) -> Result<VendorProfile, String> {
        let incoming_id = profile.id.trim();
        if !incoming_id.is_empty() && !incoming_id.eq_ignore_ascii_case(existing_id) {
            return Err("ID profil vendor tidak dapat diubah".to_string());
        }
        let mut incoming = profile;
        incoming.id = existing_id.to_string();
        let normalized = normalize_vendor_profile(incoming)?;

        let mut guard = self
            .profiles
            .write()
            .map_err(|_| "Gagal mengunci daftar profil vendor".to_string())?;
        let Some(pos) = guard.iter().position(|p| p.id == existing_id) else {
            return Err(format!("Profil vendor '{}' tidak ditemukan", existing_id));
        };
        let mut next = guard.clone();
        next[pos] = normalized.clone();
        self.persist_profiles(&next)?;
        *guard = next;
        Ok(normalized)
    }

    pub fn delete_profile(&self, id: &str) -> Result<(), String> {
        let mut guard = self
            .profiles
            .write()
            .map_err(|_| "Gagal mengunci daftar profil vendor".to_string())?;
        let Some(pos) = guard.iter().position(|p| p.id == id) else {
            return Err(format!("Profil vendor '{}' tidak ditemukan", id));
        };
        if guard.len() <= 1 {
            return Err("Minimal satu profil vendor harus tersisa".to_string());
        }
        let mut next = guard.clone();
        next.remove(pos);
        self.persist_profiles(&next)?;
        *guard = next;
        Ok(())
    }

    /// Build TR-069 partial subtree paths (trailing '.') so CPE returns all supported vendor params without 9005 Faults
    pub fn refresh_subtrees_for(&self, data_model: &str) -> Vec<String> {
        if data_model == "TR-181" {
            vec![
                "Device.DeviceInfo.".to_string(),
                "Device.ManagementServer.".to_string(),
                "Device.Optical.".to_string(),
                "Device.WiFi.".to_string(),
                "Device.PPP.".to_string(),
                "Device.IP.".to_string(),
            ]
        } else {
            vec![
                "InternetGatewayDevice.DeviceInfo.".to_string(),
                "InternetGatewayDevice.ManagementServer.".to_string(),
                "InternetGatewayDevice.WANDevice.1.".to_string(),
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.".to_string(),
                "InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.".to_string(),
                "InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.".to_string(),
                "InternetGatewayDevice.LANDevice.1.Hosts.".to_string(),
                "InternetGatewayDevice.UserInterface.".to_string(),
                "InternetGatewayDevice.X_TDTC_UserInterface.".to_string(),
            ]
        }
    }

    /// Normalize raw TR-069 parameters into unified telemetry fields
    pub fn extract_telemetry(
        &self,
        oui: &str,
        manufacturer: &str,
        model: &str,
        params: &HashMap<String, String>,
    ) -> NormalizedTelemetry {
        let profiles = self
            .profiles
            .read()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if profiles.is_empty() {
            return NormalizedTelemetry::default();
        }
        let profile = detect_profile_in(&profiles, oui, manufacturer, model)
            .unwrap_or(&profiles[0]);
        let generic = profiles
            .iter()
            .find(|p| p.id == "generic")
            .unwrap_or(profile);

        let find_val = |primary: &[String], fallback: &[String], suffix: &str| -> Option<String> {
            for p in primary.iter().chain(fallback.iter()) {
                if let Some(v) = params.get(p) {
                    if !v.trim().is_empty() {
                        return Some(v.trim().to_string());
                    }
                }
            }
            // Wildcard suffix scan (e.g. WANConnectionDevice.2.WANPPPConnection.1.Username).
            // Urutan kunci deterministik: iterasi HashMap acak membuat
            // nilai slot lain (SSID/RX/MAC) berganti-ganti antar poll
            // seolah telemetri berubah, padahal modem sama.
            if !suffix.is_empty() {
                let mut keys: Vec<&String> = params.keys()
                    .filter(|k| k.ends_with(suffix)).collect();
                keys.sort();
                for k in keys {
                    let v = &params[k];
                    if !v.trim().is_empty() {
                        return Some(v.trim().to_string());
                    }
                }
            }
            None
        };

        // Kandidat telemetri numerik dicoba berurutan sampai ada yang
        // sah: nilai 0/tak masuk akal di path pertama (sensor belum
        // terbaca) tidak boleh menutupi nilai nyata di path lain,
        // dan tidak boleh tampil sebagai 0 palsu.
        let numeric_candidates = |primary: &[String], fallback: &[String],
                                  suffixes: &[&str]| -> Vec<(String, String)> {
            let mut out: Vec<(String, String)> = Vec::new();
            for path in primary.iter().chain(fallback.iter()) {
                if let Some(v) = params.get(path) {
                    if !v.trim().is_empty() && !out.iter().any(|(p, _)| p == path) {
                        out.push((path.clone(), v.trim().to_string()));
                    }
                }
            }
            for suffix in suffixes {
                let mut keys: Vec<&String> = params.keys()
                    .filter(|k| k.ends_with(suffix)).collect();
                keys.sort();
                for k in keys {
                    let v = params[k].trim().to_string();
                    if !v.is_empty() && !out.iter().any(|(p, _)| p == k) {
                        out.push((k.clone(), v));
                    }
                }
            }
            out
        };
        let pon_mode = find_val(&profile.pon_mode_paths, &generic.pon_mode_paths, ".WANAccessType")
            .or_else(|| find_val(&[], &[], ".X_HW_UpPortMode"))
            .unwrap_or_default();
        // Modem XPON menyimpan nilai sisa antarmuka EPON dan GPON
        // sekaligus. Jalur yang cocok dengan mode PON aktif harus
        // menang; nilai antarmuka lain bisa basi dan jauh dari OLT.
        let pon_upper = pon_mode.to_uppercase();
        let rank_pon = |path: &str| -> i32 {
            let p = path.to_uppercase();
            let is_epon = p.contains("EPON");
            let is_gpon = p.contains("GPON") || p.contains("GPONINTERAFCE");
            if pon_upper.contains("EPON") {
                if is_epon { 0 } else if is_gpon { 2 } else { 1 }
            } else if pon_upper.contains("GPON") {
                if is_gpon { 0 } else if is_epon { 2 } else { 1 }
            } else { 1 }
        };
        let mut rx_candidates = numeric_candidates(
                &profile.rx_power_paths, &generic.rx_power_paths,
                &[".RXPower", ".OpticalPower", ".RxPower", ".OpticalSignalLevel"]);
        rx_candidates.sort_by_key(|(path, _)| rank_pon(path));
        let (rx_power, rx_source_path, rx_raw_value) = rx_candidates.iter()
            .find_map(|(path, raw)| normalize_rx_power(raw)
                .map(|v| (Some(v), path.clone(), raw.clone())))
            .unwrap_or((None, String::new(), String::new()));
        let tx_power = numeric_candidates(
                &profile.tx_power_paths, &generic.tx_power_paths,
                &[".TXPower", ".TxPower"])
            .iter().find_map(|(_, v)| normalize_tx_power(v));
        let temperature = numeric_candidates(
                &profile.temperature_paths, &generic.temperature_paths,
                &[".TransceiverTemperature", ".Temperature"])
            .iter().find_map(|(_, v)| normalize_temperature(v));

        let wlan_ssid = find_val(&profile.wlan_ssid_paths, &generic.wlan_ssid_paths, ".WLANConfiguration.1.SSID")
            .or_else(|| find_val(&[], &[], ".SSID"))
            .unwrap_or_default();
        let wlan_password = find_val(
            &profile.wlan_password_paths,
            &generic.wlan_password_paths,
            ".KeyPassphrase",
        )
        .or_else(|| find_val(&[], &[], ".PreSharedKey"))
        .unwrap_or_default();
        // Smart Multi-WAN PPPoE extraction: scans ALL WANDevice.*.WANConnectionDevice.*.WANPPPConnection.*
        // (WAN1, WAN2, WAN3, WAN4, etc.) and picks the active INTERNET PPPoE slot (never ManagementServer.Username)
        let mut wan_slots: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (k, v) in params {
            if let Some(idx) = k.find(".WANPPPConnection.") {
                let after = &k[idx + ".WANPPPConnection.".len()..];
                if let Some((inst, leaf)) = after.split_once('.') {
                    let base = format!("{}.WANPPPConnection.{}", &k[..idx], inst);
                    wan_slots
                        .entry(base)
                        .or_default()
                        .insert(leaf.to_string(), v.trim().to_string());
                }
            }
        }

        let mut best_wan: Option<(i32, String, &HashMap<String, String>)> = None;
        for (base, leaves) in &wan_slots {
            let user = leaves.get("Username").map(|s| s.as_str()).unwrap_or("");
            if user.is_empty() {
                continue;
            }
            let mut score = 10i32;
            let status = leaves.get("ConnectionStatus").map(|s| s.as_str()).unwrap_or("");
            if status.eq_ignore_ascii_case("Connected") {
                score += 50;
            }
            let enable = leaves.get("Enable").map(|s| s.as_str()).unwrap_or("");
            if enable == "1" || enable.eq_ignore_ascii_case("true") {
                score += 20;
            }
            let svc = leaves
                .iter()
                .find(|(lk, _)| lk.to_lowercase().contains("servicelist") || *lk == "Name")
                .map(|(_, lv)| lv.to_uppercase())
                .unwrap_or_default();
            if svc.contains("INTERNET") {
                score += 30;
            } else if svc == "TR069" {
                score -= 25;
            }
            if let Some(ip) = leaves.get("ExternalIPAddress") {
                if !ip.is_empty() && ip != "0.0.0.0" {
                    score += 15;
                }
            }
            if best_wan
                .as_ref()
                .map(|(bs, bbase, _)| score > *bs || (score == *bs && base < bbase))
                .unwrap_or(true)
            {
                best_wan = Some((score, base.clone(), leaves));
            }
        }

        let (pppoe_username, pppoe_ip, vlan_id, wan_mac) = if let Some((_, _, leaves)) = best_wan {
            let u = leaves.get("Username").cloned().unwrap_or_default();
            let ip = leaves
                .get("ExternalIPAddress")
                .filter(|s| !s.is_empty() && *s != "0.0.0.0")
                .cloned()
                .or_else(|| find_val(&profile.pppoe_ip_paths, &generic.pppoe_ip_paths, ".ExternalIPAddress"))
                .unwrap_or_default();
            let vlan = ["X_CMCC_VLANIDMark", "X_ZTE-COM_VLANID", "X_ZTE-COM_VlanID", "X_HW_VLAN", "X_FH_VLAN", "X_CT-COM_VlanID", "X_ALU_COM_VlanID", "VLANID"]
                .iter()
                .find_map(|k| leaves.get(*k).filter(|v| !v.is_empty() && *v != "-1").cloned())
                .or_else(|| find_val(&profile.vlan_paths, &generic.vlan_paths, "VLANIDMark"))
                .or_else(|| find_val(&[], &[], "VlanID"))
                .or_else(|| find_val(&[], &[], "X_HW_VLAN"))
                .unwrap_or_default();
            let mac = leaves
                .get("MACAddress")
                .filter(|s| !s.is_empty())
                .cloned()
                .or_else(|| {
                    {
                        let mut keys: Vec<&String> = params.keys()
                            .filter(|k| k.ends_with(".MACAddress")
                                && !params[*k].trim().is_empty()).collect();
                        keys.sort();
                        keys.first().map(|k| params[*k].trim().to_string())
                    }
                })
                .unwrap_or_default();
            (u, ip, vlan, mac)
        } else {
            let u = find_val(&profile.pppoe_user_paths, &generic.pppoe_user_paths, "PPP.Interface.1.Username")
                .unwrap_or_default();
            let ip = find_val(&profile.pppoe_ip_paths, &generic.pppoe_ip_paths, ".ExternalIPAddress")
                .unwrap_or_default();
            let vlan = find_val(&profile.vlan_paths, &generic.vlan_paths, "VLANIDMark")
                .or_else(|| find_val(&[], &[], "VlanID"))
                .or_else(|| find_val(&[], &[], "X_HW_VLAN"))
                .or_else(|| find_val(&[], &[], ".VLANID"))
                .unwrap_or_default();
            let mac = {
                let mut keys: Vec<&String> = params.keys()
                    .filter(|k| k.ends_with(".MACAddress")
                        && !params[*k].trim().is_empty()).collect();
                keys.sort();
                keys.first().map(|k| params[*k].trim().to_string())
                    .unwrap_or_default()
            };
            (u, ip, vlan, mac)
        };
        // Jumlah client daftar harus sama sumbernya dengan detail: detail
        // menghitung client terhubung dari AssociatedDevice/Hosts, sedangkan
        // cara lama hanya mengambil TotalAssociations WLAN pertama yang
        // ketemu (1) padahal total client 2. Hitung semua sumber lalu ambil
        // nilai terbesar (sumber-sumber itu mewakili client yang sama).
        let total_associations: i64 = params
            .iter()
            .filter(|(k, _)| k.contains("WLANConfiguration.") && k.ends_with(".TotalAssociations"))
            .filter_map(|(_, v)| v.trim().parse::<i64>().ok())
            .filter(|n| *n > 0)
            .sum();
        let mut assoc_macs = std::collections::HashSet::new();
        let mut host_macs = std::collections::HashSet::new();
        // Kumpulkan leaf Hosts.Host.N dulu untuk menilai Active + WiFi.
        let mut hosts: HashMap<String, HashMap<String, String>> = HashMap::new();
        for (k, v) in params {
            if k.contains(".AssociatedDevice.") && k.ends_with("MACAddress") && !v.trim().is_empty() {
                assoc_macs.insert(v.trim().to_uppercase());
            }
            if let Some(pos) = k.find(".Hosts.Host.") {
                let rest = &k[pos + ".Hosts.Host.".len()..];
                if let Some((inst, leaf)) = rest.split_once('.') {
                    hosts.entry(inst.to_string()).or_default()
                        .insert(leaf.to_string(), v.trim().to_string());
                }
            }
        }
        for leaves in hosts.values() {
            let active = leaves.get("Active").map(|v| v == "1" || v.eq_ignore_ascii_case("true")).unwrap_or(false);
            let iface = leaves.get("InterfaceType").cloned().unwrap_or_default();
            let layer2 = leaves.get("Layer2Interface").cloned().unwrap_or_default();
            let wifi = iface.contains("802.11") || layer2.contains("WLANConfiguration");
            if active && wifi {
                if let Some(mac) = leaves.get("MACAddress").filter(|m| !m.trim().is_empty()) {
                    host_macs.insert(mac.trim().to_uppercase());
                }
            }
        }
        let configured_active = find_val(
            &profile.active_devices_paths,
            &generic.active_devices_paths,
            "",
        )
        .and_then(|v| v.parse::<i64>().ok())
        .unwrap_or(0);
        let active_devices = total_associations
            .max(assoc_macs.len() as i64)
            .max(host_macs.len() as i64)
            .max(configured_active);
        // Uptime hanya dari DeviceInfo perangkat. Suffix scan ".UpTime" lama
        // mengambil path acak dari HashMap (WAN/PON/session uptime), sehingga
        // nilai menurun antar-tab. Urutan deterministik, path persis dulu.
        let uptime_seconds = find_val(&profile.uptime_paths, &generic.uptime_paths, "")
            .or_else(|| params.get("InternetGatewayDevice.DeviceInfo.UpTime").cloned())
            .or_else(|| params.get("Device.DeviceInfo.UpTime").cloned())
            .or_else(|| {
                let mut keys: Vec<&String> = params.keys()
                    .filter(|k| k.ends_with(".DeviceInfo.UpTime"))
                    .collect();
                keys.sort();
                keys.first().and_then(|k| params.get(*k)).cloned()
            })
            .and_then(|v| v.trim().parse::<i64>().ok())
            .filter(|n| *n > 0)
            .unwrap_or(0);

        NormalizedTelemetry {
            vendor_profile: profile.id.clone(),
            rx_power,
            rx_source_path,
            rx_raw_value,
            tx_power,
            temperature,
            pon_mode,
            pon_mac: wan_mac.clone(),
            wlan_ssid,
            wlan_password,
            pppoe_username,
            pppoe_ip,
            wan_mac,
            vlan_id,
            active_devices,
            uptime_seconds,
        }
    }
}

fn detect_profile_in<'a>(
    profiles: &'a [VendorProfile],
    oui: &str,
    manufacturer: &str,
    model: &str,
) -> Option<&'a VendorProfile> {
    let oui_up = oui.trim().to_uppercase();
    let man_up = manufacturer.trim().to_uppercase();
    let mod_up = model.trim().to_uppercase();

    // 1. Exact OUI match
    for p in profiles {
        if p.match_ouis
            .iter()
            .any(|o| !oui_up.is_empty() && o.to_uppercase() == oui_up)
        {
            return Some(p);
        }
    }
    // 2. Manufacturer substring match
    for p in profiles {
        if p.match_manufacturers
            .iter()
            .any(|m| !m.is_empty() && man_up.contains(&m.to_uppercase()))
        {
            return Some(p);
        }
    }
    // 3. Model substring match
    for p in profiles {
        if p.match_models
            .iter()
            .any(|m| !m.is_empty() && mod_up.contains(&m.to_uppercase()))
        {
            return Some(p);
        }
    }
    // 4. Fallback to generic
    profiles
        .iter()
        .find(|p| p.id == "generic")
        .or_else(|| profiles.first())
}

fn clean_list(items: Vec<String>) -> Vec<String> {
    let mut out = Vec::new();
    for item in items {
        let cleaned = item.trim();
        if !cleaned.is_empty() && !out.iter().any(|existing: &String| existing == cleaned) {
            out.push(cleaned.to_string());
        }
    }
    out
}

fn normalize_vendor_profile(mut profile: VendorProfile) -> Result<VendorProfile, String> {
    profile.id = profile.id.trim().to_lowercase();
    profile.name = profile.name.trim().to_string();

    if profile.id.is_empty() {
        return Err("ID profil vendor wajib diisi".to_string());
    }
    if !profile
        .id
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("ID profil hanya boleh berisi huruf, angka, '-' atau '_'".to_string());
    }
    if profile.name.is_empty() {
        return Err("Nama profil vendor wajib diisi".to_string());
    }

    profile.match_manufacturers = clean_list(profile.match_manufacturers);
    profile.match_models = clean_list(profile.match_models);
    profile.match_ouis = clean_list(profile.match_ouis);
    profile.rx_power_paths = clean_list(profile.rx_power_paths);
    profile.tx_power_paths = clean_list(profile.tx_power_paths);
    profile.temperature_paths = clean_list(profile.temperature_paths);
    profile.pon_mode_paths = clean_list(profile.pon_mode_paths);
    profile.wlan_ssid_paths = clean_list(profile.wlan_ssid_paths);
    profile.wlan_password_paths = clean_list(profile.wlan_password_paths);
    profile.wlan_standard_paths = clean_list(profile.wlan_standard_paths);
    profile.associated_mac_paths = clean_list(profile.associated_mac_paths);
    profile.associated_ip_paths = clean_list(profile.associated_ip_paths);
    profile.associated_name_paths = clean_list(profile.associated_name_paths);
    profile.associated_rssi_paths = clean_list(profile.associated_rssi_paths);
    profile.associated_snr_paths = clean_list(profile.associated_snr_paths);
    profile.associated_noise_paths = clean_list(profile.associated_noise_paths);
    profile.associated_radio_paths = clean_list(profile.associated_radio_paths);
    profile.associated_mode_paths = clean_list(profile.associated_mode_paths);
    profile.associated_rate_paths = clean_list(profile.associated_rate_paths);
    profile.associated_auth_paths = clean_list(profile.associated_auth_paths);
    profile.pppoe_user_paths = clean_list(profile.pppoe_user_paths);
    profile.pppoe_pass_paths = clean_list(profile.pppoe_pass_paths);
    profile.pppoe_ip_paths = clean_list(profile.pppoe_ip_paths);
    profile.vlan_paths = clean_list(profile.vlan_paths);
    profile.active_devices_paths = clean_list(profile.active_devices_paths);
    profile.uptime_paths = clean_list(profile.uptime_paths);
    profile.super_admin_user_paths = clean_list(profile.super_admin_user_paths);
    profile.super_admin_pass_paths = clean_list(profile.super_admin_pass_paths);
    Ok(profile)
}

/// Normalize optical RX/TX power across ZTE, Huawei, FiberHome, Nokia, CIOT, ZICG, RTEG units into dBm
pub fn normalize_rx_power(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().trim_end_matches("dBm").trim();
    let val: f64 = cleaned.parse().ok()?;
    // 0 dan 65535 adalah penanda LOS/tidak ada sinyal pada
    // antarmuka CTC, bukan daya optik. 65535 bila dikonversi
    // 0,1 uW menjadi +8,16 dBm palsu.
    if val == 0.0 || val >= 65535.0 || !val.is_finite() {
        return None;
    }
    let dbm = if val < 0.0 && val > -50.0 {
        val
    } else if val <= -50.0 {
        val / 100.0
    } else {
        // Positive raw optical power in 0.1 uW (SFF-8472, e.g., 70 -> -21.55 dBm, 374 -> -14.27 dBm)
        30.0 + (val * 1e-7).log10() * 10.0
    };
    if dbm <= -50.0 || dbm > 15.0 || dbm.is_nan() {
        return None;
    }
    Some((dbm * 100.0).round() / 100.0)
}

/// Normalize optical TX power into dBm. Newer ONTs report TX directly in dBm
/// (typically 0..+7 dBm for GPON ONUs), while older ZTE F660 firmware exposes raw
/// SFF-8472 optical power in 0.1 uW units (e.g., 17106 -> +2.33 dBm).
pub fn normalize_tx_power(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().trim_end_matches("dBm").trim();
    let val: f64 = cleaned.parse().ok()?;
    if !val.is_finite() || val == 0.0 {
        return None;
    }
    let dbm = if val > -15.0 && val < 15.0 {
        val
    } else if val > 0.0 {
        let converted = 30.0 + (val * 1e-7).log10() * 10.0;
        if !converted.is_finite() || converted <= -15.0 || converted >= 15.0 {
            return None;
        }
        converted
    } else {
        return None;
    };
    Some((dbm * 100.0).round() / 100.0)
}

/// Suhu modul optik yang masuk akal (°C). Di luar rentang ini nilai
/// dianggap belum terbaca, bukan ditampilkan apa adanya: audit live
/// menemukan "1,6°C" (nilai mentah sensor yang salah tafsir) tampil
/// seperti suhu asli. Batas bawah 10°C: modul optik modem yang
/// menyala di Indonesia tidak pernah 1,6°C.
pub fn sane_temperature_c(value: f64) -> Option<f64> {
    if value.is_finite() && (10.0..=100.0).contains(&value) {
        Some(value)
    } else {
        None
    }
}

/// Normalize transceiver temperature (handles direct °C, raw 1/256 °C, and linear sensor values).
/// Hasil konversi apa pun wajib lolos sane_temperature_c.
pub fn normalize_temperature(raw: &str) -> Option<f64> {
    let cleaned = raw.trim().trim_end_matches('C').trim_end_matches('°').trim();
    let val: f64 = cleaned.parse().ok()?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    // Konversi lama dipertahankan persis (langsung °C / 1-256 °C /
    // linear sensor); yang baru: hasilnya wajib masuk akal, jadi
    // 1,6°C dan hasil linear sangat rendah menjadi belum terbaca.
    let c = if val < 150.0 {
        val
    } else {
        let mut t = val / 256.0;
        if t > 100.0 || t < 10.0 {
            t = (val * 0.0038) + 1.5;
        }
        t
    };
    sane_temperature_c(c).map(|t| (t * 10.0).round() / 10.0)
}


// ---------------------------------------------------------------------------
// Kamus parameter lintas merk (0.3.24): nilai mentah modem tidak
// pernah tampil apa adanya di permukaan biasa. RX mentah 19 adalah
// -27,21 dBm (0,1 uW), voltase 32440 adalah 3,244 V (100 uV),
// suhu 11776 adalah 46,0 °C (1/256 °C), uptime detik jadi bahasa
// manusia. Yang tidak terbaca = None (belum terbaca), bukan 0.
// ---------------------------------------------------------------------------

/// Tegangan suplai modul optik dalam volt dari nilai mentah
/// lintas merk: V langsung (3,3), mV (3300), atau satuan
/// 100 uV SFF-8472 (32440 -> 3,244 V).
pub fn normalize_voltage(raw: &str) -> Option<f64> {
    let val: f64 = raw.trim().trim_end_matches('V').trim().parse().ok()?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    let v = if val >= 10_000.0 {
        val / 10_000.0
    } else if val > 100.0 {
        val / 1_000.0
    } else {
        val
    };
    if !(1.0..=6.0).contains(&v) {
        return None;
    }
    Some((v * 1000.0).round() / 1000.0)
}

/// Arus bias laser dalam mA: langsung, atau satuan 2 uA
/// SFF-8472 (6825 -> 13,65 mA).
pub fn normalize_bias_current(raw: &str) -> Option<f64> {
    let val: f64 = raw.trim().parse().ok()?;
    if !val.is_finite() || val <= 0.0 {
        return None;
    }
    let ma = if val > 100.0 { val / 500.0 } else { val };
    if !(0.1..=100.0).contains(&ma) {
        return None;
    }
    Some((ma * 100.0).round() / 100.0)
}

/// Durasi detik -> bahasa manusia persis (tidak dibulatkan
/// menyesatkan): "2 hari 3 jam", "1 jam 5 menit", "45 detik".
pub fn human_duration(secs: i64) -> Option<String> {
    if secs <= 0 {
        return None;
    }
    let (d, h, m, s) = (
        secs / 86_400,
        (secs % 86_400) / 3_600,
        (secs % 3_600) / 60,
        secs % 60,
    );
    let mut parts = Vec::new();
    if d > 0 { parts.push(format!("{d} hari")); }
    if h > 0 { parts.push(format!("{h} jam")); }
    if m > 0 { parts.push(format!("{m} menit")); }
    if s > 0 && d == 0 && h == 0 { parts.push(format!("{s} detik")); }
    if parts.is_empty() {
        return Some("0 detik".into());
    }
    Some(parts.join(" "))
}

fn param_leaf(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

/// Label bahasa biasa + nilai tampil ternormalisasi untuk satu
/// parameter modem. Mengembalikan (label, nilai_tampil, satuan).
/// Nilai tampil None = belum terbaca/tidak masuk akal, jangan
/// tampilkan mentahnya. Password selalu tersamar di sini.
pub fn parameter_display(
    path: &str,
    raw: &str,
) -> (String, Option<String>, Option<&'static str>) {
    let low = path.to_lowercase();
    let leaf = param_leaf(path);
    let value = raw.trim();
    let fmt2 = |v: f64| format!("{v:.2}").replace('.', ",");
    let fmt1 = |v: f64| format!("{v:.1}").replace('.', ",");
    let fmt3 = |v: f64| format!("{v:.3}").replace('.', ",");

    if low.contains("password") || low.contains("keypassphrase")
        || low.contains("presharedkey") || low.contains("wpakey")
        || low.contains("sharedsecret") || low.contains("authkey")
    {
        return ("Kata sandi".into(),
                if value.is_empty() { None } else { Some("••••••".into()) },
                None);
    }
    if leaf.eq_ignore_ascii_case("RXPower") || leaf.eq_ignore_ascii_case("RxPower")
        || leaf.eq_ignore_ascii_case("OpticalPower")
    {
        return ("Sinyal masuk RX".into(),
                normalize_rx_power(value).map(fmt2), Some("dBm"));
    }
    if leaf.eq_ignore_ascii_case("TXPower") || leaf.eq_ignore_ascii_case("TxPower") {
        return ("Sinyal keluar TX".into(),
                normalize_tx_power(value).map(fmt2), Some("dBm"));
    }
    if low.contains("supplyvo") || leaf.eq_ignore_ascii_case("Voltage") {
        return ("Tegangan suplai".into(),
                normalize_voltage(value).map(fmt3), Some("V"));
    }
    if leaf.eq_ignore_ascii_case("BiasCurrent") {
        return ("Arus bias laser".into(),
                normalize_bias_current(value).map(fmt2), Some("mA"));
    }
    if leaf.eq_ignore_ascii_case("TransceiverTemperature")
        || (leaf.eq_ignore_ascii_case("Temperature")
            && (low.contains("optical") || low.contains("interfaceconfig")
                || low.contains("pon")))
    {
        return ("Suhu modul optik".into(),
                normalize_temperature(value).map(fmt1), Some("°C"));
    }
    if leaf.eq_ignore_ascii_case("UpTime") || leaf.eq_ignore_ascii_case("Uptime") {
        let label = if low.contains("wanpppconnection") || low.contains("ppp.interface") {
            "Lama sesi PPPoE"
        } else if low.contains("pon") || low.contains("optical") {
            "Lama sambungan PON"
        } else if low.contains("deviceinfo") {
            "Lama modem menyala"
        } else {
            "Lama berjalan"
        };
        let secs = value.parse::<i64>().ok().filter(|n| *n > 0);
        return (label.into(), secs.and_then(human_duration), None);
    }
    if leaf.eq_ignore_ascii_case("SSID") {
        return ("Nama WiFi (SSID)".into(),
                if value.is_empty() { None } else { Some(value.to_string()) },
                None);
    }
    if leaf.eq_ignore_ascii_case("TotalAssociations")
        || leaf.eq_ignore_ascii_case("AssociatedDeviceNumberOfEntries")
    {
        let n = value.parse::<i64>().ok().filter(|n| *n >= 0);
        return ("Jumlah client WiFi".into(),
                n.map(|n| n.to_string()), Some("client"));
    }
    if leaf.eq_ignore_ascii_case("Username") && low.contains("ppp") {
        return ("Akun PPPoE".into(),
                if value.is_empty() { None } else { Some(value.to_string()) },
                None);
    }
    if leaf.eq_ignore_ascii_case("ExternalIPAddress") {
        return ("Alamat IP WAN".into(),
                if value.is_empty() || value == "0.0.0.0" {
                    None
                } else {
                    Some(value.to_string())
                },
                None);
    }
    // Parameter lain: label dari daun path, nilai apa adanya
    // (bukan angka optik mentah — yang itu sudah ditangani di atas).
    (leaf.to_string(),
     if value.is_empty() { None } else { Some(value.to_string()) },
     None)
}

/// Cari nilai parameter pertama yang cocok predikat path
/// (urutan kunci deterministik, nilai kosong dilewati).
fn find_param<'a>(
    params: &'a HashMap<String, String>,
    pred: impl Fn(&str) -> bool,
) -> Option<(&'a str, &'a str)> {
    let mut keys: Vec<&String> = params.keys()
        .filter(|k| pred(k) && !params[*k].trim().is_empty())
        .collect();
    keys.sort();
    keys.first().map(|k| (k.as_str(), params[*k].trim()))
}

/// Band WLAN satu slot dari parameternya: kanal > 14 atau
/// band/standard 5 GHz; slot >= 5 adalah patokan Huawei/ZTE
/// dual-band (WLAN5-8 = 5 GHz) bila parameter band tidak ada.
pub fn wlan_band(params: &HashMap<String, String>, idx: i64) -> &'static str {
    let prefix = format!(".WLANConfiguration.{idx}.");
    let leaf = |name: &str| find_param(params, |k| {
        k.contains(&prefix) && param_leaf(k).eq_ignore_ascii_case(name)
    }).map(|(_, v)| v.to_string());
    if let Some(ch) = leaf("Channel").and_then(|v| v.parse::<i64>().ok()) {
        if ch > 0 {
            return if ch > 14 { "5 GHz" } else { "2,4 GHz" };
        }
    }
    for name in ["OperatingFrequencyBand", "X_ZTE-COM_OperatingFrequencyBand",
                 "Radio", "Standard", "X_HW_Radio"] {
        if let Some(v) = leaf(name) {
            let low = v.to_lowercase();
            if low.contains('5') || low.contains("11a") || low.contains("11ac")
                || low.contains("11ax")
            {
                return "5 GHz";
            }
            if low.contains("2.4") || low.contains("11b") || low.contains("11g") {
                return "2,4 GHz";
            }
        }
    }
    if idx >= 5 { "5 GHz" } else { "2,4 GHz" }
}

/// Ringkasan kamus parameter satu modem untuk tab INFO:
/// voltase, PON uptime, PPPoE uptime, total client, SSID utama
/// + SSID 5 GHz, suhu — semua ternormalisasi, yang belum
/// terbaca null (jujur), tanpa password apa pun.
pub fn parameter_summary(
    params: &HashMap<String, String>,
) -> serde_json::Value {
    let voltage = find_param(params, |k| {
        let low = k.to_lowercase();
        low.contains("supplyvo") || param_leaf(k).eq_ignore_ascii_case("Voltage")
    }).and_then(|(_, v)| normalize_voltage(v));
    let bias = find_param(params, |k| {
        param_leaf(k).eq_ignore_ascii_case("BiasCurrent")
    }).and_then(|(_, v)| normalize_bias_current(v));
    let temperature = find_param(params, |k| {
        let leaf = param_leaf(k);
        leaf.eq_ignore_ascii_case("TransceiverTemperature")
            || (leaf.eq_ignore_ascii_case("Temperature")
                && (k.to_lowercase().contains("optical")
                    || k.to_lowercase().contains("interfaceconfig")
                    || k.to_lowercase().contains("pon")))
    }).and_then(|(_, v)| normalize_temperature(v));
    let pon_uptime = find_param(params, |k| {
        let low = k.to_lowercase();
        param_leaf(k).eq_ignore_ascii_case("UpTime")
            && (low.contains("pon") || low.contains("optical"))
            && !low.contains("wanpppconnection")
    }).and_then(|(_, v)| v.parse::<i64>().ok()).filter(|n| *n > 0);
    // PPPoE uptime: slot WANPPPConnection dengan UpTime terbesar
    // (sesi internet aktif; slot TR069 biasanya tidak punya sesi
    // PPPoE pelanggan).
    let pppoe_uptime = params.iter()
        .filter(|(k, _)| {
            let low = k.to_lowercase();
            param_leaf(k).eq_ignore_ascii_case("UpTime")
                && (low.contains("wanpppconnection") || low.contains("ppp.interface"))
        })
        .filter_map(|(_, v)| v.trim().parse::<i64>().ok())
        .filter(|n| *n > 0)
        .max();
    let device_uptime = find_param(params, |k| {
        k.to_lowercase().contains("deviceinfo")
            && param_leaf(k).eq_ignore_ascii_case("UpTime")
    }).and_then(|(_, v)| v.parse::<i64>().ok()).filter(|n| *n > 0);
    // Total client: jumlah TotalAssociations semua slot; tanpa
    // sumber parameter apa pun = null, bukan 0 karangan. Nol
    // hanya bila modem benar-benar melaporkan 0.
    let mut client_total: Option<i64> = None;
    for (k, v) in params {
        if k.contains("WLANConfiguration.")
            && param_leaf(k).eq_ignore_ascii_case("TotalAssociations")
        {
            if let Ok(n) = v.trim().parse::<i64>() {
                if n >= 0 {
                    client_total = Some(client_total.unwrap_or(0) + n);
                }
            }
        }
    }
    if client_total.is_none() {
        let assoc: std::collections::HashSet<String> = params.iter()
            .filter(|(k, v)| k.contains(".AssociatedDevice.")
                && param_leaf(k).eq_ignore_ascii_case("MACAddress")
                && !v.trim().is_empty())
            .map(|(_, v)| v.trim().to_uppercase())
            .collect();
        if !assoc.is_empty() {
            client_total = Some(assoc.len() as i64);
        }
    }
    // SSID utama (slot 1 aktif pertama) + SSID 5 GHz pertama aktif.
    let mut ssid_main: Option<String> = None;
    let mut ssid_5ghz: Option<String> = None;
    let mut ssid_24ghz: Option<String> = None;
    for idx in 1..=16i64 {
        let prefix = format!(".WLANConfiguration.{idx}.");
        let ssid = find_param(params, |k| {
            k.contains(&prefix) && param_leaf(k).eq_ignore_ascii_case("SSID")
        }).map(|(_, v)| v.to_string());
        let Some(ssid) = ssid.filter(|v| !v.trim().is_empty()) else { continue };
        let enable = find_param(params, |k| {
            k.contains(&prefix) && param_leaf(k).eq_ignore_ascii_case("Enable")
        }).map(|(_, v)| v.to_string());
        let active = enable.as_deref()
            .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
            .unwrap_or(true);
        if ssid_main.is_none() && active {
            ssid_main = Some(ssid.clone());
        }
        match wlan_band(params, idx) {
            "5 GHz" if ssid_5ghz.is_none() && active => ssid_5ghz = Some(ssid),
            "2,4 GHz" if ssid_24ghz.is_none() && active => ssid_24ghz = Some(ssid),
            _ => {}
        }
    }
    serde_json::json!({
        "supply_voltage_v": voltage,
        "bias_current_ma": bias,
        "temperature_c": temperature,
        "pon_uptime_secs": pon_uptime,
        "pon_uptime_label": pon_uptime.and_then(human_duration),
        "pppoe_uptime_secs": pppoe_uptime,
        "pppoe_uptime_label": pppoe_uptime.and_then(human_duration),
        "device_uptime_secs": device_uptime,
        "device_uptime_label": device_uptime.and_then(human_duration),
        "total_clients": client_total,
        "ssid_main": ssid_main,
        "ssid_5ghz": ssid_5ghz,
        "ssid_24ghz": ssid_24ghz,
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn kamus_parameter_mentah_jadi_manusiawi() {
        // RX mentah 19 = -27,21 dBm, bukan "19".
        let (label, display, unit) = parameter_display(
            "InternetGatewayDevice.WANDevice.1.X_GPONInterfaceConfig.RXPower", "19");
        assert_eq!(label, "Sinyal masuk RX");
        assert_eq!(display.as_deref(), Some("-27,21"));
        assert_eq!(unit, Some("dBm"));
        assert_eq!(normalize_voltage("32440"), Some(3.244));
        assert_eq!(normalize_voltage("3300"), Some(3.3));
        assert_eq!(normalize_voltage("3.3"), Some(3.3));
        assert_eq!(normalize_voltage("99999"), None);
        assert_eq!(normalize_voltage(""), None);
        assert_eq!(human_duration(183_900).as_deref(), Some("2 hari 3 jam 5 menit"));
        assert_eq!(human_duration(0), None);
        let (_, pw, _) = parameter_display(
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password",
            "rahasia");
        assert_eq!(pw.as_deref(), Some("••••••"));
    }

    #[test]
    fn ringkasan_parameter_uptime_client_ssid_5ghz() {
        let mut params = HashMap::new();
        let base = "InternetGatewayDevice.LANDevice.1.WLANConfiguration";
        params.insert(format!("{base}.1.SSID"), "Rumah".into());
        params.insert(format!("{base}.1.Enable"), "1".into());
        params.insert(format!("{base}.1.Channel"), "6".into());
        params.insert(format!("{base}.1.TotalAssociations"), "3".into());
        params.insert(format!("{base}.5.SSID"), "Rumah-5G".into());
        params.insert(format!("{base}.5.Enable"), "1".into());
        params.insert(format!("{base}.5.Channel"), "36".into());
        params.insert(format!("{base}.5.TotalAssociations"), "2".into());
        params.insert(
            "InternetGatewayDevice.WANDevice.1.X_GPONInterfaceConfig.SupplyVoltage".into(),
            "32440".into());
        params.insert(
            "InternetGatewayDevice.WANDevice.1.X_GPONInterfaceConfig.UpTime".into(),
            "86400".into());
        params.insert(
            "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.UpTime".into(),
            "3600".into());
        let summary = parameter_summary(&params);
        assert_eq!(summary["supply_voltage_v"], 3.244);
        assert_eq!(summary["pon_uptime_label"], "1 hari");
        assert_eq!(summary["pppoe_uptime_label"], "1 jam");
        assert_eq!(summary["total_clients"], 5);
        assert_eq!(summary["ssid_main"], "Rumah");
        assert_eq!(summary["ssid_5ghz"], "Rumah-5G");
        assert_eq!(summary["ssid_24ghz"], "Rumah");
        // Tanpa sumber: belum terbaca jujur, bukan 0 karangan.
        let empty = parameter_summary(&HashMap::new());
        assert!(empty["total_clients"].is_null());
        assert!(empty["supply_voltage_v"].is_null());
        assert!(empty["ssid_5ghz"].is_null());
    }

    use super::*;

    #[test]
    fn suhu_tidak_wajar_belum_terbaca() {
        assert_eq!(normalize_temperature("1.6"), None);
        assert_eq!(normalize_temperature("1,6"), None);
        assert_eq!(normalize_temperature("46"), Some(46.0));
        assert_eq!(normalize_temperature("11776"), Some(46.0));
        assert_eq!(sane_temperature_c(1.6), None);
        assert_eq!(sane_temperature_c(46.0), Some(46.0));
        let (_, display, _) = parameter_display(
            "InternetGatewayDevice.WANDevice.1.X_GPONInterfaceConfig.TransceiverTemperature",
            "1.6");
        assert_eq!(display, None);
    }

    #[test]
    fn uptime_only_from_device_info_and_clients_from_all_wlans() {
        let engine = VendorEngine::load(None, None);
        let mut params = HashMap::new();
        // Uptime sesi WAN/PON lebih kecil tidak boleh menang atas DeviceInfo.
        params.insert("InternetGatewayDevice.DeviceInfo.UpTime".into(), "9060".into());
        params.insert("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.UpTime".into(), "60".into());
        params.insert("InternetGatewayDevice.WANDevice.1.X_HW_PON.UpTime".into(), "5100".into());
        // Client tersebar di WLAN1 dan WLAN5: daftar harus 2, sama detail.
        params.insert("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations".into(), "1".into());
        params.insert("InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.TotalAssociations".into(), "1".into());
        params.insert("InternetGatewayDevice.LANDevice.1.Hosts.Host.1.Active".into(), "1".into());
        params.insert("InternetGatewayDevice.LANDevice.1.Hosts.Host.1.InterfaceType".into(), "802.11".into());
        params.insert("InternetGatewayDevice.LANDevice.1.Hosts.Host.1.MACAddress".into(), "AA:BB:CC:DD:EE:01".into());
        params.insert("InternetGatewayDevice.LANDevice.1.Hosts.Host.2.Active".into(), "1".into());
        params.insert("InternetGatewayDevice.LANDevice.1.Hosts.Host.2.Layer2Interface".into(), "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5".into());
        params.insert("InternetGatewayDevice.LANDevice.1.Hosts.Host.2.MACAddress".into(), "AA:BB:CC:DD:EE:02".into());
        let tel = engine.extract_telemetry("00259E", "Huawei", "HG8145V5", &params);
        assert_eq!(tel.uptime_seconds, 9060);
        assert_eq!(tel.active_devices, 2);
    }

    #[test]
    fn telemetri_nol_tidak_menutupi_nilai_nyata_dan_suffix_deterministik() {
        let engine = VendorEngine::load(None, None);
        let mut params = HashMap::new();
        // Slot pertama 0 (belum terbaca), slot kedua nyata: yang
        // nyata yang dipakai, bukan None/0 palsu. Urutan sisip
        // dibalik untuk membuktikan bukan urutan HashMap.
        params.insert("InternetGatewayDevice.WANDevice.1.X_HW_PON.2.RXPower".into(), "-21.5".into());
        params.insert("InternetGatewayDevice.WANDevice.1.X_HW_PON.1.RXPower".into(), "0".into());
        params.insert("InternetGatewayDevice.WANDevice.1.X_HW_PON.2.TXPower".into(), "2.5".into());
        params.insert("InternetGatewayDevice.WANDevice.1.X_HW_PON.1.TXPower".into(), "0".into());
        let tel = engine.extract_telemetry("", "TidakDikenal", "X", &params);
        assert_eq!(tel.rx_power, Some(-21.5));
        assert_eq!(tel.tx_power, Some(2.5));
        // Semua nol = belum diketahui.
        let mut zero = HashMap::new();
        zero.insert("InternetGatewayDevice.WANDevice.1.X_HW_PON.1.RXPower".into(), "0".into());
        let tel = engine.extract_telemetry("", "TidakDikenal", "X", &zero);
        assert_eq!(tel.rx_power, None);
    }

    #[test]
    fn rx_mentah_minus_2602_jadi_minus_26_02_bukan_placeholder() {
        // Tiga modem persis -26,02 di audit live: raw sensor -2602
        // dibagi 100 dan dibulatkan 2 desimal; tidak ada konstanta
        // placeholder -26,02 di kode.
        assert_eq!(normalize_rx_power("-2602"), Some(-26.02));
        assert_eq!(normalize_rx_power("-26.0206"), Some(-26.02));
        assert_eq!(normalize_rx_power("-26.4"), Some(-26.4));
    }
    #[test]
    fn rx_los_dan_jalur_cu_serta_mode_pon_aktif_menang() {
        assert_eq!(normalize_rx_power("65535"), None);
        assert_eq!(normalize_rx_power("19"), Some(-27.21));
        let engine = VendorEngine::load(None, None);
        let mut params = HashMap::new();
        params.insert("InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType".into(), "EPON".into());
        params.insert("InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower".into(), "-19.0".into());
        params.insert("InternetGatewayDevice.WANDevice.1.X_CU_WANEPONInterfaceConfig.OpticalTransceiver.RXPower".into(), "59".into());
        let tel = engine.extract_telemetry("", "ZTE", "F477", &params);
        assert_eq!(tel.rx_power, Some(-22.29));
        assert!(tel.rx_source_path.contains("X_CU_WANEPON"), "{}", tel.rx_source_path);
        assert_eq!(tel.rx_raw_value, "59");
    }
}
