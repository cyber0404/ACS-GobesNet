use crate::db::{Db, DeviceRecord};
use crate::vendor::VendorEngine;
use serde_json::Value;
use std::collections::HashMap;

/// Flatten nested GenieACS JSON document into TR-069 parameter map
fn flatten_genie_params(prefix: &str, val: &Value, out: &mut HashMap<String, (String, String)>) {
    let Some(obj) = val.as_object() else { return };
    if let Some(v) = obj.get("_value") {
        let val_str = match v {
            Value::String(s) => s.clone(),
            Value::Number(n) => n.to_string(),
            Value::Bool(b) => b.to_string(),
            _ => v.to_string(),
        };
        let ptype = obj
            .get("_type")
            .and_then(|t| t.as_str())
            .unwrap_or("xsd:string")
            .to_string();
        if !prefix.is_empty() {
            out.insert(prefix.to_string(), (val_str, ptype));
        }
        return;
    }
    for (k, child) in obj {
        if k.starts_with('_') {
            continue;
        }
        let next = if prefix.is_empty() {
            k.clone()
        } else {
            format!("{}.{}", prefix, k)
        };
        flatten_genie_params(&next, child, out);
    }
}


fn validate_nbi_url(nbi_url: &str) -> Result<String, String> {
    let base = nbi_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("Alamat jalur data (NBI) GenieACS lama wajib diisi. Contoh: http://192.168.1.10:7557".into());
    }
    let parsed = reqwest::Url::parse(base)
        .map_err(|_| "Alamat jalur data (NBI) GenieACS lama tidak valid. Contoh: http://192.168.1.10:7557".to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
        return Err("Alamat jalur data (NBI) harus diawali http:// atau https:// dan memuat alamat server yang jelas".into());
    }
    if parsed.query().is_some() || parsed.fragment().is_some() {
        return Err("Alamat jalur data (NBI) tidak boleh memuat tanda tanya (?) atau pagar (#)".into());
    }
    if !parsed.username().is_empty() || parsed.password().is_some() {
        return Err("Alamat jalur data (NBI) tidak boleh memuat nama pengguna/kata sandi".into());
    }
    Ok(base.to_string())
}

fn nbi_client(timeout_secs: u64) -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .connect_timeout(std::time::Duration::from_secs(3))
        .timeout(std::time::Duration::from_secs(timeout_secs))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("Gagal menyiapkan koneksi GenieACS NBI: {}", e.without_url()))
}

pub async fn preview_from_genieacs_nbi(nbi_url: &str, db: &Db) -> Result<Value, String> {
    let base = validate_nbi_url(nbi_url)?;
    // Batas pendek: pratinjau tidak boleh menggantung sampai proxy
    // mengganti respons JSON jujur menjadi 502 generik.
    let client = nbi_client(12)?;
    let fetch = |path: &'static str| {
        let client = client.clone(); let url = format!("{base}/{path}");
        async move {
            let resp = client.get(&url).send().await.map_err(|e| {
                if e.is_timeout() {
                    "GenieACS NBI tidak menjawab dalam 12 detik; periksa IP/port dan pastikan server sumber menyala".to_string()
                } else if e.is_connect() {
                    "Tidak bisa terhubung ke GenieACS NBI; periksa IP/port dan jaringan server sumber".to_string()
                } else {
                    format!("Gagal akses GenieACS NBI: {}", e.without_url())
                }
            })?;
            if !resp.status().is_success() { return Err(format!("GenieACS NBI menolak permintaan (HTTP {})", resp.status().as_u16())); }
            let bytes = resp.bytes().await.map_err(|e| e.without_url().to_string())?;
            if bytes.len() > 20 * 1024 * 1024 { return Err("Respons GenieACS terlalu besar (>20 MB)".into()); }
            serde_json::from_slice::<Vec<Value>>(&bytes).map_err(|e| format!("Gagal parse JSON GenieACS: {e}"))
        }
    };
    let devices = fetch("devices").await?;
    let (presets, provisions, vparams) = tokio::join!(
        fetch("presets"),
        fetch("provisions"),
        fetch("virtual_parameters")
    );
    let presets = presets.map_err(|e| format!("Preset GenieACS gagal dibaca: {e}"))?;
    let provisions = provisions.map_err(|e| format!("Provision GenieACS gagal dibaca: {e}"))?;
    let vparams = vparams.map_err(|e| format!("Virtual parameter GenieACS gagal dibaca: {e}"))?;
    let mut existing = 0usize; let mut sample = Vec::new();
    for d in &devices {
        let Some(id) = d.get("_id").and_then(|v| v.as_str()) else { continue };
        match db.get_device(id) {
            Ok(Some(_)) => existing += 1,
            Ok(None) => {}
            Err(e) => return Err(format!("Database lokal gagal dibaca: {e}")),
        }
        if sample.len() < 10 {
            let did = d.get("_deviceId");
            sample.push(serde_json::json!({
                "serial": did.and_then(|x| x.get("_SerialNumber")).and_then(|v| v.as_str()).unwrap_or(""),
                "model": did.and_then(|x| x.get("_ProductClass")).and_then(|v| v.as_str()).unwrap_or(""),
                "manufacturer": did.and_then(|x| x.get("_Manufacturer")).and_then(|v| v.as_str()).unwrap_or(""),
            }));
        }
    }
    let total = devices.iter().filter(|d| d.get("_id").and_then(|v| v.as_str()).map(|x| !x.is_empty()).unwrap_or(false)).count();
    Ok(serde_json::json!({
        "ok": true, "devices": total, "existing": existing, "new": total.saturating_sub(existing),
        "presets": presets.len(), "provisions": provisions.len(), "virtual_parameters": vparams.len(), "sample": sample,
    }))
}

/// Import all devices directly from an existing GenieACS NBI server (e.g. http://192.168.8.89:7557)
pub async fn import_from_genieacs_nbi(
    nbi_url: &str,
    db: &Db,
    vendor: &VendorEngine,
) -> Result<usize, String> {
    let base_input = validate_nbi_url(nbi_url)?;
    let url = format!("{}/devices", base_input);
    let client = nbi_client(30)?;

    let resp = client
        .get(&url)
        .send()
        .await
        .map_err(|e| {
            if e.is_timeout() {
                "GenieACS NBI tidak menjawab dalam 30 detik; periksa IP/port dan pastikan server sumber menyala".to_string()
            } else if e.is_connect() {
                "Tidak bisa terhubung ke GenieACS NBI; periksa IP/port dan jaringan server sumber".to_string()
            } else {
                format!("Gagal akses GenieACS NBI: {}", e.without_url())
            }
        })?;

    if !resp.status().is_success() {
        return Err(format!("GenieACS NBI menolak permintaan (HTTP {})", resp.status().as_u16()));
    }

    let bytes = resp.bytes().await.map_err(|e| format!("Gagal baca respons GenieACS: {}", e.without_url()))?;
    if bytes.len() > 20 * 1024 * 1024 {
        return Err("Respons GenieACS terlalu besar (>20 MB)".to_string());
    }
    let list: Vec<Value> = serde_json::from_slice(&bytes)
        .map_err(|e| format!("Gagal parse JSON GenieACS: {}", e))?;

    let mut imported = 0usize;
    let mut failures: Vec<String> = Vec::new();
    for d in list {
        let Some(id) = d.get("_id").and_then(|v| v.as_str()) else {
            continue;
        };
        let did = d.get("_deviceId");
        let oui = did.and_then(|x| x.get("_OUI")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let man = did.and_then(|x| x.get("_Manufacturer")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let pc = did.and_then(|x| x.get("_ProductClass")).and_then(|v| v.as_str()).unwrap_or("").to_string();
        let sn = did.and_then(|x| x.get("_SerialNumber")).and_then(|v| v.as_str()).unwrap_or("").to_string();

        let mut raw_params: HashMap<String, (String, String)> = HashMap::new();
        if let Some(igd) = d.get("InternetGatewayDevice") {
            flatten_genie_params("InternetGatewayDevice", igd, &mut raw_params);
        }
        if let Some(dev) = d.get("Device") {
            flatten_genie_params("Device", dev, &mut raw_params);
        }

        let simple_map: HashMap<String, String> = raw_params
            .iter()
            .map(|(k, (v, _))| (k.clone(), v.clone()))
            .collect();

        let data_model = if d.get("Device").is_some() && d.get("InternetGatewayDevice").is_none() {
            "TR-181".to_string()
        } else {
            "TR-098".to_string()
        };

        let model_name = simple_map
            .get("InternetGatewayDevice.DeviceInfo.ModelName")
            .or_else(|| simple_map.get("Device.DeviceInfo.ModelName"))
            .cloned()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| pc.clone());

        let mut tel = vendor.extract_telemetry(&oui, &man, &model_name, &simple_map);

        // Fallback to GenieACS VirtualParameters if raw path wasn't fetched on an older/offline device
        if let Some(vp) = d.get("VirtualParameters").and_then(|v| v.as_object()) {
            let vp_str = |keys: &[&str]| -> Option<String> {
                for k in keys {
                    if let Some(s) = vp.get(*k).and_then(|o| o.get("_value")).and_then(|v| {
                        v.as_str().map(|s| s.to_string()).or_else(|| Some(v.to_string()))
                    }) {
                        let clean = s.trim().trim_matches('"').to_string();
                        if !clean.is_empty() && clean != "-" && clean != "N/A" && clean != "null" {
                            return Some(clean);
                        }
                    }
                }
                None
            };
            if tel.rx_power.is_none() {
                tel.rx_power = vp_str(&["RXPower", "redaman"]).and_then(|v| crate::vendor::normalize_rx_power(&v));
            }
            if tel.temperature.is_none() {
                tel.temperature = vp_str(&["temp", "gettemp"]).and_then(|v| crate::vendor::normalize_temperature(&v));
            }
            if tel.wlan_ssid.is_empty() {
                if let Some(v) = vp_str(&["WlanSSID"]) { tel.wlan_ssid = v; }
            }
            if tel.wlan_password.is_empty() {
                if let Some(v) = vp_str(&["WlanPassword"]) { tel.wlan_password = v; }
            }
            if tel.pppoe_username.is_empty() {
                if let Some(v) = vp_str(&["pppoeUsername", "pppUsername", "pppoeUsername2"]) { tel.pppoe_username = v; }
            }
            if tel.pppoe_ip.is_empty() {
                if let Some(v) = vp_str(&["pppoeIP", "pppIP", "WanIP"]) { tel.pppoe_ip = v; }
            }
            if tel.vlan_id.is_empty() {
                if let Some(v) = vp_str(&["VlanID", "vlan"]) { tel.vlan_id = v; }
            }
            if tel.pon_mode.is_empty() {
                if let Some(v) = vp_str(&["PonMode", "getponmode"]) { tel.pon_mode = v; }
            }
            if tel.active_devices == 0 {
                if let Some(v) = vp_str(&["activedevices", "userconnected"]).and_then(|s| s.parse::<i64>().ok()) {
                    tel.active_devices = v;
                }
            }
        }

        let conn_url = simple_map
            .get("InternetGatewayDevice.ManagementServer.ConnectionRequestURL")
            .or_else(|| simple_map.get("Device.ManagementServer.ConnectionRequestURL"))
            .cloned()
            .unwrap_or_default();
        let ip_address = conn_url
            .strip_prefix("http://")
            .or_else(|| conn_url.strip_prefix("https://"))
            .and_then(|s| s.split(':').next())
            .and_then(|s| s.split('/').next())
            .unwrap_or("")
            .to_string();

        let tags: Vec<String> = d
            .get("_tags")
            .and_then(|v| v.as_array())
            .map(|arr| arr.iter().filter_map(|x| x.as_str().map(|s| s.to_string())).collect())
            .unwrap_or_default();

        let rec = DeviceRecord {
            id: id.to_string(),
            oui,
            manufacturer: man,
            product_class: pc,
            model_name,
            serial_number: sn,
            software_version: simple_map
                .get("InternetGatewayDevice.DeviceInfo.SoftwareVersion")
                .cloned()
                .unwrap_or_default(),
            hardware_version: simple_map
                .get("InternetGatewayDevice.DeviceInfo.HardwareVersion")
                .cloned()
                .unwrap_or_default(),
            data_model,
            vendor_profile: tel.vendor_profile,
            connection_request_url: conn_url,
            connection_request_user: simple_map
                .get("InternetGatewayDevice.ManagementServer.ConnectionRequestUsername")
                .cloned()
                .unwrap_or_default(),
            connection_request_pass: simple_map
                .get("InternetGatewayDevice.ManagementServer.ConnectionRequestPassword")
                .cloned()
                .unwrap_or_default(),
            ip_address,
            last_inform: d.get("_lastInform").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            inform_events: "IMPORTED".to_string(),
            tags,
            rx_power: tel.rx_power,
            rx_updated_at: String::new(),
            rx_source_path: tel.rx_source_path.clone(),
            tx_power: tel.tx_power,
            temperature: tel.temperature,
            pon_mode: tel.pon_mode,
            wlan_ssid: tel.wlan_ssid,
            wlan_ssids: Vec::new(),
            wlan_password: tel.wlan_password,
            pppoe_username: tel.pppoe_username,
            pppoe_ip: tel.pppoe_ip,
            wan_mac: tel.wan_mac,
            vlan_id: tel.vlan_id,
            active_devices: tel.active_devices,
            uptime_seconds: tel.uptime_seconds,
                online: false,
                online_state: String::new(),
                online_label: String::new(),
                online_reason: String::new(),
                online_evidence: Vec::new(),
        };

        match db.upsert_device_inform(&rec, &raw_params) {
            Ok(()) => imported += 1,
            Err(e) => failures.push(format!("perangkat {id}: {e}")),
        }
    }

    // Also import Presets, Provisions, and Virtual Parameters from GenieACS NBI!
    let base = &base_input;
    let fetch_items = |path: &'static str| {
        let client = client.clone();
        let url = format!("{base}/{path}");
        async move {
            let resp = client.get(&url).send().await
                .map_err(|e| format!("{path}: {}", e.without_url()))?;
            if !resp.status().is_success() {
                return Err(format!("{path}: HTTP {}", resp.status().as_u16()));
            }
            let bytes = resp.bytes().await.map_err(|e| format!("{path}: {}", e.without_url()))?;
            if bytes.len() > 20 * 1024 * 1024 { return Err(format!("{path}: respons >20 MB")); }
            serde_json::from_slice::<Vec<Value>>(&bytes).map_err(|e| format!("{path}: JSON tidak valid: {e}"))
        }
    };
    match fetch_items("presets").await {
        Ok(items) => for item in items {
            match item["_id"].as_str() {
                Some(id) => {
                    let p = crate::db::PresetRecord {
                        id: id.to_string(),
                        channel: item["channel"].as_str().unwrap_or("").to_string(),
                        weight: item["weight"].as_i64().unwrap_or(0),
                        precondition: item["precondition"].as_str().unwrap_or("").to_string(),
                        events: item.get("events").cloned().unwrap_or_else(|| serde_json::json!({})),
                        configurations: item.get("configurations").cloned().unwrap_or_else(|| serde_json::json!([])),
                    };
                    if let Err(e) = db.upsert_preset(&p) { failures.push(format!("preset {id}: {e}")); }
                }
                None => failures.push("preset tanpa _id".into()),
            }
        },
        Err(e) => failures.push(e),
    }
    match fetch_items("provisions").await {
        Ok(items) => for item in items {
            match item["_id"].as_str() {
                Some(id) => if let Err(e) = db.upsert_provision(id, item["script"].as_str().unwrap_or("")) {
                    failures.push(format!("provision {id}: {e}"));
                },
                None => failures.push("provision tanpa _id".into()),
            }
        },
        Err(e) => failures.push(e),
    }
    match fetch_items("virtual_parameters").await {
        Ok(items) => for item in items {
            match item["_id"].as_str() {
                Some(id) => if let Err(e) = db.upsert_virtual_parameter(id, item["script"].as_str().unwrap_or("")) {
                    failures.push(format!("virtual_parameter {id}: {e}"));
                },
                None => failures.push("virtual_parameter tanpa _id".into()),
            }
        },
        Err(e) => failures.push(e),
    }
    if !failures.is_empty() {
        return Err(format!("Impor parsial: {imported} perangkat masuk, {} kegagalan: {}",
            failures.len(), failures.into_iter().take(5).collect::<Vec<_>>().join("; ")));
    }

    Ok(imported)
}

#[cfg(test)]
mod tests {
    use super::validate_nbi_url;

    #[test]
    fn validate_nbi_url_rejects_empty_and_bad_scheme() {
        assert!(validate_nbi_url("").is_err());
        assert!(validate_nbi_url("192.168.1.10:7557").is_err());
        assert!(validate_nbi_url("ftp://192.168.1.10:7557").is_err());
        assert!(validate_nbi_url("http://user:pass@192.168.1.10:7557").is_err());
        assert!(validate_nbi_url("http://192.168.1.10:7557/?x=1").is_err());
        assert!(validate_nbi_url("http://192.168.1.10:7557/#frag").is_err());
        assert_eq!(
            validate_nbi_url(" http://192.168.1.10:7557/ ").unwrap(),
            "http://192.168.1.10:7557"
        );
    }
}
