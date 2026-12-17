//! CWMP/TR-069: parsing SOAP secukupnya + pembangun pesan RPC.
//! Parser sengaja ringan (tanpa crate XML): mencari tag berdasarkan nama
//! lokal, tahan terhadap prefix namespace apa pun (soap:, SOAP-ENV:, cwmp:).

#[derive(Debug, Clone, PartialEq)]
pub enum CwmpMessage {
    Inform(Inform),
    GetParameterValuesResponse(Vec<(String, String)>),
    GetParameterNamesResponse(Vec<String>),
    SetParameterValuesResponse { status: String },
    RebootResponse,
    FactoryResetResponse,
    Fault { code: String, string: String },
    Empty,
    Unknown(String),
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Inform {
    pub manufacturer: String,
    pub oui: String,
    pub product_class: String,
    pub serial: String,
    pub events: Vec<String>,
    pub params: Vec<(String, String)>,
    pub cwmp_id: String,
}

/// Ambil isi tag pertama dengan nama lokal `local` (abaikan prefix).
pub fn tag_text(xml: &str, local: &str) -> Option<String> {
    let mut rest = xml;
    loop {
        let lt = rest.find('<')?;
        rest = &rest[lt + 1..];
        if rest.starts_with('/') || rest.starts_with('?') || rest.starts_with('!') {
            continue;
        }
        let gt = rest.find('>')?;
        let tag = &rest[..gt];
        let name = tag.split_whitespace().next().unwrap_or("").trim_end_matches('/');
        let lname = name.rsplit(':').next().unwrap_or(name);
        let self_closing = tag.ends_with('/');
        if lname == local {
            if self_closing {
                return Some(String::new());
            }
            let body = &rest[gt + 1..];
            // cari tag penutup dengan nama lokal sama
            let mut scan = body;
            loop {
                let lt2 = scan.find("</")?;
                let after = &scan[lt2 + 2..];
                let gt2 = after.find('>')?;
                let cname = after[..gt2].trim();
                let clocal = cname.rsplit(':').next().unwrap_or(cname);
                if clocal == local {
                    let inner = &body[..body.len() - scan.len() + lt2];
                    return Some(xml_unescape(inner.trim()));
                }
                scan = &scan[lt2 + 2..];
            }
        }
        rest = &rest[gt + 1..];
    }
}

/// Semua pasangan <Name>..</Name><Value>..</Value> di dalam ParameterList /
/// ParameterValueStruct. Juga menangkap EventCode.
fn name_value_pairs(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(pos) = find_open_tag(rest, "Name") {
        let after_name_open = &rest[pos..];
        let name = match tag_text(after_name_open, "Name") {
            Some(n) => n,
            None => break,
        };
        // Value harus muncul sesudah Name ini, sebelum Name berikutnya.
        let tail_start = after_name_open
            .find("</")
            .map(|i| i + 2)
            .unwrap_or(after_name_open.len());
        let tail = &after_name_open[tail_start.min(after_name_open.len())..];
        let next_name = find_open_tag(tail, "Name").unwrap_or(usize::MAX);
        let value = match find_open_tag(tail, "Value") {
            Some(vpos) if vpos < next_name => {
                tag_text(&tail[vpos..], "Value").unwrap_or_default()
            }
            _ => String::new(),
        };
        if !name.is_empty() {
            out.push((name, value));
        }
        // maju melewati Name ini
        let advance = pos + 4;
        if advance >= rest.len() {
            break;
        }
        rest = &rest[advance..];
    }
    out
}

fn find_open_tag(xml: &str, local: &str) -> Option<usize> {
    let mut rest = xml;
    let mut offset = 0usize;
    loop {
        let lt = rest.find('<')?;
        let after = &rest[lt + 1..];
        if after.starts_with('/') || after.starts_with('?') || after.starts_with('!') {
            offset += lt + 1;
            rest = after;
            continue;
        }
        let gt = after.find('>')?;
        let tag = &after[..gt];
        let name = tag.split_whitespace().next().unwrap_or("").trim_end_matches('/');
        let lname = name.rsplit(':').next().unwrap_or(name);
        if lname == local {
            return Some(offset + lt);
        }
        offset += lt + 1 + gt + 1;
        rest = &after[gt + 1..];
    }
}

fn all_tag_texts(xml: &str, local: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = xml;
    while let Some(pos) = find_open_tag(rest, local) {
        let slice = &rest[pos..];
        if let Some(t) = tag_text(slice, local) {
            out.push(t);
        }
        let advance = pos + local.len() + 2;
        if advance >= rest.len() {
            break;
        }
        rest = &rest[advance..];
    }
    out
}

pub fn parse_message(body: &str) -> CwmpMessage {
    let trimmed = body.trim();
    if trimmed.is_empty() {
        return CwmpMessage::Empty;
    }
    if find_open_tag(trimmed, "Inform").is_some()
        && find_open_tag(trimmed, "InformResponse").is_none()
    {
        let inform = Inform {
            manufacturer: tag_text(trimmed, "Manufacturer").unwrap_or_default(),
            oui: tag_text(trimmed, "OUI").unwrap_or_default(),
            product_class: tag_text(trimmed, "ProductClass").unwrap_or_default(),
            serial: tag_text(trimmed, "SerialNumber").unwrap_or_default(),
            events: all_tag_texts(trimmed, "EventCode"),
            params: name_value_pairs(trimmed),
            cwmp_id: tag_text(trimmed, "ID").unwrap_or_default(),
        };
        return CwmpMessage::Inform(inform);
    }
    if find_open_tag(trimmed, "GetParameterNamesResponse").is_some() {
        return CwmpMessage::GetParameterNamesResponse(
            name_value_pairs(trimmed).into_iter().map(|(n, _)| n).collect());
    }
    if find_open_tag(trimmed, "GetParameterValuesResponse").is_some() {
        return CwmpMessage::GetParameterValuesResponse(name_value_pairs(trimmed));
    }
    if find_open_tag(trimmed, "SetParameterValuesResponse").is_some() {
        return CwmpMessage::SetParameterValuesResponse {
            status: tag_text(trimmed, "Status").unwrap_or_default(),
        };
    }
    if find_open_tag(trimmed, "FactoryResetResponse").is_some() {
        return CwmpMessage::FactoryResetResponse;
    }
    if find_open_tag(trimmed, "RebootResponse").is_some() {
        return CwmpMessage::RebootResponse;
    }
    if find_open_tag(trimmed, "Fault").is_some() {
        return CwmpMessage::Fault {
            code: tag_text(trimmed, "FaultCode").unwrap_or_default(),
            string: tag_text(trimmed, "FaultString").unwrap_or_default(),
        };
    }
    CwmpMessage::Unknown(trimmed.chars().take(120).collect())
}

pub fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn xml_unescape(s: &str) -> String {
    s.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
}

fn envelope(id: &str, body_inner: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n\
<soap:Envelope xmlns:soap=\"http://schemas.xmlsoap.org/soap/envelope/\" \
xmlns:soap-enc=\"http://schemas.xmlsoap.org/soap/encoding/\" \
xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" \
xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
xmlns:cwmp=\"urn:dslforum-org:cwmp-1-0\">\n\
<soap:Header><cwmp:ID soap:mustUnderstand=\"1\">{}</cwmp:ID></soap:Header>\n\
<soap:Body>{}</soap:Body>\n</soap:Envelope>",
        xml_escape(id),
        body_inner
    )
}

pub fn inform_response(id: &str) -> String {
    envelope(
        id,
        "<cwmp:InformResponse><MaxEnvelopes>1</MaxEnvelopes></cwmp:InformResponse>",
    )
}

pub fn get_parameter_values(id: &str, paths: &[String]) -> String {
    let mut names = String::new();
    for p in paths {
        names.push_str(&format!("<string>{}</string>", xml_escape(p)));
    }
    envelope(
        id,
        &format!(
            "<cwmp:GetParameterValues><ParameterNames soap-enc:arrayType=\"xsd:string[{}]\">{}</ParameterNames></cwmp:GetParameterValues>",
            paths.len(),
            names
        ),
    )
}

pub fn get_parameter_names(id: &str, path: &str, next_level: bool) -> String {
    envelope(id, &format!(
        "<cwmp:GetParameterNames><ParameterPath>{}</ParameterPath><NextLevel>{}</NextLevel></cwmp:GetParameterNames>",
        xml_escape(path), if next_level { 1 } else { 0 }))
}

pub fn set_parameter_values(id: &str, pairs: &[(String, String)]) -> String {
    let typed: Vec<(String, String, String)> = pairs.iter()
        .map(|(n, v)| (n.clone(), v.clone(), "xsd:string".to_string())).collect();
    set_parameter_values_typed(id, &typed)
}

/// SetParameterValues dengan tipe xsd per parameter: sebagian modem
/// menolak PeriodicInformEnable/Interval bila dikirim xsd:string.
pub fn set_parameter_values_typed(id: &str, pairs: &[(String, String, String)]) -> String {
    let mut structs = String::new();
    for (name, value, ptype) in pairs {
        let ptype = if ptype.starts_with("xsd:") { ptype.as_str() } else { "xsd:string" };
        structs.push_str(&format!(
            "<ParameterValueStruct><Name>{}</Name><Value xsi:type=\"{}\">{}</Value></ParameterValueStruct>",
            xml_escape(name),
            ptype,
            xml_escape(value)
        ));
    }
    envelope(
        id,
        &format!(
            "<cwmp:SetParameterValues><ParameterList soap-enc:arrayType=\"cwmp:ParameterValueStruct[{}]\">{}</ParameterList><ParameterKey>gobesnet-acs</ParameterKey></cwmp:SetParameterValues>",
            pairs.len(),
            structs
        ),
    )
}

pub fn factory_reset(id: &str) -> String {
    envelope(id, "<cwmp:FactoryReset/>")
}

pub fn reboot(id: &str) -> String {
    envelope(
        id,
        "<cwmp:Reboot><CommandKey>gobesnet-acs</CommandKey></cwmp:Reboot>",
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const INFORM: &str = r#"<?xml version="1.0"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
<soap:Header><cwmp:ID>1</cwmp:ID></soap:Header>
<soap:Body><cwmp:Inform>
<DeviceId><Manufacturer>Huawei</Manufacturer><OUI>001E10</OUI><ProductClass>HG8145V5</ProductClass><SerialNumber>HWTC12345678</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>2 PERIODIC</EventCode><CommandKey></CommandKey></EventStruct></Event>
<MaxEnvelopes>1</MaxEnvelopes>
<CurrentTime>2026-12-17T00:30:00</CurrentTime>
<RetryCount>0</RetryCount>
<ParameterList>
<ParameterValueStruct><Name>InternetGatewayDevice.DeviceInfo.UpTime</Name><Value xsi:type="xsd:unsignedInt">86400</Value></ParameterValueStruct>
<ParameterValueStruct><Name>InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress</Name><Value xsi:type="xsd:string">10.10.1.5</Value></ParameterValueStruct>
</ParameterList>
</cwmp:Inform></soap:Body></soap:Envelope>"#;

    #[test]
    fn parse_inform() {
        match parse_message(INFORM) {
            CwmpMessage::Inform(i) => {
                assert_eq!(i.manufacturer, "Huawei");
                assert_eq!(i.product_class, "HG8145V5");
                assert_eq!(i.serial, "HWTC12345678");
                assert_eq!(i.events, vec!["2 PERIODIC".to_string()]);
                assert_eq!(i.params.len(), 2);
                assert_eq!(i.params[0].1, "86400");
                assert_eq!(i.params[1].1, "10.10.1.5");
            }
            other => panic!("bukan Inform: {:?}", other),
        }
    }

    #[test]
    fn parse_get_response_and_fault_and_empty() {
        let g = "<soap:Envelope><soap:Body><cwmp:GetParameterValuesResponse><ParameterList><ParameterValueStruct><Name>A.B</Name><Value>-23.5</Value></ParameterValueStruct></ParameterList></cwmp:GetParameterValuesResponse></soap:Body></soap:Envelope>";
        assert_eq!(
            parse_message(g),
            CwmpMessage::GetParameterValuesResponse(vec![("A.B".into(), "-23.5".into())])
        );
        let f = "<soap:Envelope><soap:Body><soap:Fault><faultcode>Client</faultcode><detail><cwmp:Fault><FaultCode>9005</FaultCode><FaultString>Invalid parameter name</FaultString></cwmp:Fault></detail></soap:Fault></soap:Body></soap:Envelope>";
        assert_eq!(
            parse_message(f),
            CwmpMessage::Fault { code: "9005".into(), string: "Invalid parameter name".into() }
        );
        assert_eq!(parse_message("  "), CwmpMessage::Empty);
        assert_eq!(
            parse_message("<cwmp:SetParameterValuesResponse><Status>0</Status></cwmp:SetParameterValuesResponse>"),
            CwmpMessage::SetParameterValuesResponse { status: "0".into() }
        );
        assert_eq!(
            parse_message("<cwmp:RebootResponse/>"),
            CwmpMessage::RebootResponse
        );
    }

    #[test]
    fn builders_escape_and_shape() {
        let s = set_parameter_values("7", &[("A.SSID".into(), "Gobes<Net>&\"x\"".into())]);
        assert!(s.contains("Gobes&lt;Net&gt;&amp;&quot;x&quot;"));
        assert!(s.contains("cwmp:SetParameterValues"));
        let g = get_parameter_values("8", &["A.B".into(), "C.D".into()]);
        assert!(g.contains("xsd:string[2]"));
        assert!(inform_response("9").contains("MaxEnvelopes"));
        assert!(reboot("10").contains("cwmp:Reboot"));
        let d = get_parameter_names("11", "InternetGatewayDevice.WANDevice.1.", true);
        assert!(d.contains("cwmp:GetParameterNames") && d.contains("<NextLevel>1</NextLevel>"));
        let r = "<cwmp:GetParameterNamesResponse><ParameterList><ParameterInfoStruct><Name>InternetGatewayDevice.WANDevice.1.X_PON.</Name><Writable>0</Writable></ParameterInfoStruct></ParameterList></cwmp:GetParameterNamesResponse>";
        assert_eq!(parse_message(r), CwmpMessage::GetParameterNamesResponse(
            vec!["InternetGatewayDevice.WANDevice.1.X_PON.".into()]));
    }

    #[test]
    fn prefix_variants() {
        let x = "<SOAP-ENV:Envelope><SOAP-ENV:Body><cwmp:Inform><DeviceId><Manufacturer>ZTE</Manufacturer><OUI>1</OUI><ProductClass>F670L</ProductClass><SerialNumber>ZTE123</SerialNumber></DeviceId><ParameterList/></cwmp:Inform></SOAP-ENV:Body></SOAP-ENV:Envelope>";
        match parse_message(x) {
            CwmpMessage::Inform(i) => assert_eq!(i.serial, "ZTE123"),
            other => panic!("{:?}", other),
        }
    }
}
