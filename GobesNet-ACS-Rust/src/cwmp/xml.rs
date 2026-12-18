use quick_xml::events::Event;
use quick_xml::Reader;
use std::collections::HashMap;

#[derive(Debug, Clone, Default)]
pub struct CwmpInform {
    pub cwmp_id: String,
    pub manufacturer: String,
    pub oui: String,
    pub product_class: String,
    pub serial_number: String,
    pub events: Vec<String>,
    pub params: HashMap<String, (String, String)>, // path -> (value, xsd_type)
}

#[derive(Debug, Clone)]
#[allow(dead_code)]
pub enum CwmpMessage {
    Empty,
    Inform(CwmpInform),
    GetParameterValuesResponse {
        cwmp_id: String,
        params: HashMap<String, (String, String)>,
    },
    SetParameterValuesResponse {
        cwmp_id: String,
        status: i32,
    },
    RebootResponse {
        cwmp_id: String,
    },
    AddObjectResponse {
        cwmp_id: String,
        instance_number: u32,
        status: i32,
    },
    DeleteObjectResponse {
        cwmp_id: String,
        status: i32,
    },
    DownloadResponse {
        cwmp_id: String,
        status: i32,
    },
    FactoryResetResponse {
        cwmp_id: String,
    },
    Fault {
        cwmp_id: String,
        code: String,
        message: String,
    },
    Unknown {
        cwmp_id: String,
        method: String,
    },
}

fn local_name(name: &[u8]) -> String {
    let s = String::from_utf8_lossy(name);
    match s.rsplit_once(':') {
        Some((_, loc)) => loc.to_string(),
        None => s.to_string(),
    }
}

/// Tolerant TR-069 SOAP/XML parser supporting ZTE, Huawei, Nokia, FiberHome, CIOT, TR-098 & TR-181 quirks
pub fn parse_cwmp_xml(xml: &str) -> CwmpMessage {
    let trimmed = xml.trim();
    if trimmed.is_empty() {
        return CwmpMessage::Empty;
    }

    let mut reader = Reader::from_str(trimmed);
    reader.config_mut().trim_text(true);

    let mut cwmp_id = "1".to_string();
    let mut method = String::new();
    let mut inform = CwmpInform::default();
    let mut params: HashMap<String, (String, String)> = HashMap::new();
    let mut fault_code = String::new();
    let mut fault_msg = String::new();
    let mut spv_status = 0i32;
    let mut add_instance = 0u32;

    let mut stack: Vec<String> = Vec::new();
    let mut cur_param_name = String::new();
    let mut cur_param_val = String::new();
    let mut cur_param_type = "xsd:string".to_string();
    let mut in_pvs = false;

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let loc = local_name(e.name().as_ref());
                if stack.last().map(|s| s.as_str()) == Some("Body") && method.is_empty() {
                    method = loc.clone();
                }
                if loc == "ParameterValueStruct" {
                    in_pvs = true;
                    cur_param_name.clear();
                    cur_param_val.clear();
                    cur_param_type = "xsd:string".to_string();
                } else if in_pvs && loc == "Value" {
                    for attr in e.attributes().flatten() {
                        let k = local_name(attr.key.as_ref());
                        if k == "type" {
                            cur_param_type = String::from_utf8_lossy(&attr.value).to_string();
                        }
                    }
                }
                stack.push(loc);
            }
            Ok(Event::End(e)) => {
                let loc = local_name(e.name().as_ref());
                if loc == "ParameterValueStruct" && in_pvs {
                    if !cur_param_name.is_empty() {
                        params.insert(
                            cur_param_name.clone(),
                            (cur_param_val.clone(), cur_param_type.clone()),
                        );
                    }
                    in_pvs = false;
                }
                stack.pop();
            }
            Ok(Event::Text(e)) => {
                let text = e
                    .xml10_content()
                    .ok()
                    .and_then(|c| quick_xml::escape::unescape(c.as_ref()).ok().map(|s| s.into_owned()))
                    .unwrap_or_default();
                if text.is_empty() {
                    continue;
                }
                let cur = stack.last().map(|s| s.as_str()).unwrap_or("");
                let parent = if stack.len() >= 2 {
                    stack[stack.len() - 2].as_str()
                } else {
                    ""
                };

                if cur == "ID" && parent == "Header" {
                    cwmp_id = text;
                } else if in_pvs && cur == "Name" {
                    cur_param_name = text;
                } else if in_pvs && cur == "Value" {
                    cur_param_val = text;
                } else if parent == "DeviceId" {
                    match cur {
                        "Manufacturer" => inform.manufacturer = text,
                        "OUI" => inform.oui = text,
                        "ProductClass" => inform.product_class = text,
                        "SerialNumber" => inform.serial_number = text,
                        _ => {}
                    }
                } else if cur == "EventCode" {
                    inform.events.push(text);
                } else if cur == "FaultCode" || cur == "faultcode" {
                    fault_code = text;
                } else if cur == "FaultString" || cur == "faultstring" {
                    fault_msg = text;
                } else if cur == "Status" && (method == "SetParameterValuesResponse" || method == "AddObjectResponse" || method == "DeleteObjectResponse" || method == "DownloadResponse") {
                    spv_status = text.parse().unwrap_or(0);
                } else if cur == "InstanceNumber" && method == "AddObjectResponse" {
                    add_instance = text.parse().unwrap_or(0);
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    match method.as_str() {
        "Inform" => {
            inform.cwmp_id = cwmp_id;
            inform.params = params;
            CwmpMessage::Inform(inform)
        }
        "GetParameterValuesResponse" => CwmpMessage::GetParameterValuesResponse { cwmp_id, params },
        "SetParameterValuesResponse" => CwmpMessage::SetParameterValuesResponse {
            cwmp_id,
            status: spv_status,
        },
        "RebootResponse" => CwmpMessage::RebootResponse { cwmp_id },
        "AddObjectResponse" => CwmpMessage::AddObjectResponse {
            cwmp_id,
            instance_number: add_instance,
            status: spv_status,
        },
        "DeleteObjectResponse" => CwmpMessage::DeleteObjectResponse {
            cwmp_id,
            status: spv_status,
        },
        "DownloadResponse" => CwmpMessage::DownloadResponse {
            cwmp_id,
            status: spv_status,
        },
        "FactoryResetResponse" => CwmpMessage::FactoryResetResponse { cwmp_id },
        "Fault" => CwmpMessage::Fault {
            cwmp_id,
            code: fault_code,
            message: fault_msg,
        },
        "" => CwmpMessage::Empty,
        _ => CwmpMessage::Unknown { cwmp_id, method },
    }
}

#[derive(Debug, Clone, Default)]
pub struct ParameterFault {
    pub name: String,
    pub code: String,
    pub message: String,
}

/// Parse per-parameter faults inside `<SetParameterValuesFault>` blocks.
/// Returns one entry per rejected parameter so the ACS can learn which
/// parameter names are unsupported by a specific ONT.
pub fn parse_set_parameter_faults(xml: &str) -> Vec<ParameterFault> {
    let mut reader = Reader::from_str(xml.trim());
    reader.config_mut().trim_text(true);

    let mut stack: Vec<String> = Vec::new();
    let mut out = Vec::new();
    let mut in_spv = false;
    let mut current = ParameterFault::default();

    loop {
        match reader.read_event() {
            Ok(Event::Start(e)) => {
                let loc = local_name(e.name().as_ref());
                if loc == "SetParameterValuesFault" {
                    in_spv = true;
                    current = ParameterFault::default();
                }
                stack.push(loc);
            }
            Ok(Event::End(e)) => {
                let loc = local_name(e.name().as_ref());
                if loc == "SetParameterValuesFault" && in_spv {
                    if !current.name.is_empty() || !current.code.is_empty() || !current.message.is_empty() {
                        out.push(current.clone());
                    }
                    in_spv = false;
                }
                stack.pop();
            }
            Ok(Event::Text(e)) => {
                if !in_spv {
                    continue;
                }
                let text = e
                    .xml10_content()
                    .ok()
                    .and_then(|c| quick_xml::escape::unescape(c.as_ref()).ok().map(|s| s.into_owned()))
                    .unwrap_or_default();
                if text.trim().is_empty() {
                    continue;
                }
                match stack.last().map(|s| s.as_str()).unwrap_or("") {
                    "ParameterName" => current.name = text.trim().to_string(),
                    "FaultCode" => current.code = text.trim().to_string(),
                    "FaultString" => current.message = text.trim().to_string(),
                    _ => {}
                }
            }
            Ok(Event::Eof) => break,
            Err(_) => break,
            _ => {}
        }
    }

    out
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}

pub fn build_inform_response(cwmp_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:soap-enc="http://schemas.xmlsoap.org/soap/encoding/" xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:InformResponse>
      <MaxEnvelopes>1</MaxEnvelopes>
    </cwmp:InformResponse>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id)
    )
}

pub fn build_get_parameter_values(cwmp_id: &str, paths: &[String]) -> String {
    let mut items = String::new();
    for p in paths {
        items.push_str(&format!("        <string>{}</string>\n", xml_escape(p)));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:soap-enc="http://schemas.xmlsoap.org/soap/encoding/" xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:GetParameterValues>
      <ParameterNames soap-enc:arrayType="xsd:string[{}]">
{}      </ParameterNames>
    </cwmp:GetParameterValues>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id),
        paths.len(),
        items
    )
}

pub fn build_set_parameter_values(cwmp_id: &str, updates: &[(String, String, String)]) -> String {
    let mut items = String::new();
    for (name, val, xsd_type) in updates {
        let t = if xsd_type.is_empty() { "xsd:string" } else { xsd_type };
        items.push_str(&format!(
            "        <ParameterValueStruct>\n          <Name>{}</Name>\n          <Value xsi:type=\"{}\">{}</Value>\n        </ParameterValueStruct>\n",
            xml_escape(name),
            xml_escape(t),
            xml_escape(val)
        ));
    }
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:soap-enc="http://schemas.xmlsoap.org/soap/encoding/" xmlns:xsd="http://www.w3.org/2001/XMLSchema" xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:SetParameterValues>
      <ParameterList soap-enc:arrayType="cwmp:ParameterValueStruct[{}]">
{}      </ParameterList>
      <ParameterKey>rustacs</ParameterKey>
    </cwmp:SetParameterValues>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id),
        updates.len(),
        items
    )
}

pub fn build_reboot(cwmp_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:Reboot>
      <CommandKey>rustacs-reboot</CommandKey>
    </cwmp:Reboot>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id)
    )
}

pub fn build_add_object(cwmp_id: &str, object_name: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:AddObject>
      <ObjectName>{}</ObjectName>
      <ParameterKey>rustacs-addwan</ParameterKey>
    </cwmp:AddObject>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id),
        xml_escape(object_name)
    )
}

pub fn build_delete_object(cwmp_id: &str, object_name: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:DeleteObject>
      <ObjectName>{}</ObjectName>
      <ParameterKey>rustacs-delobj</ParameterKey>
    </cwmp:DeleteObject>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id),
        xml_escape(object_name)
    )
}

pub fn build_download(cwmp_id: &str, file_type: &str, url: &str, file_size: u64) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:Download>
      <CommandKey>rustacs-dl</CommandKey>
      <FileType>{}</FileType>
      <URL>{}</URL>
      <Username></Username>
      <Password></Password>
      <FileSize>{}</FileSize>
      <TargetFileName></TargetFileName>
      <DelaySeconds>0</DelaySeconds>
      <SuccessURL></SuccessURL>
      <FailureURL></FailureURL>
    </cwmp:Download>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id),
        xml_escape(file_type),
        xml_escape(url),
        file_size
    )
}

pub fn build_factory_reset(cwmp_id: &str) -> String {
    format!(
        r#"<?xml version="1.0" encoding="UTF-8"?>
<soap-env:Envelope xmlns:soap-env="http://schemas.xmlsoap.org/soap/envelope/" xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
  <soap-env:Header>
    <cwmp:ID soap-env:mustUnderstand="1">{}</cwmp:ID>
  </soap-env:Header>
  <soap-env:Body>
    <cwmp:FactoryReset/>
  </soap-env:Body>
</soap-env:Envelope>"#,
        xml_escape(cwmp_id)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_set_parameter_value_faults() {
        let xml = r#"<SOAP-ENV:Envelope><SOAP-ENV:Body><SOAP-ENV:Fault><detail><cwmp:Fault>
            <FaultCode>9003</FaultCode>
            <FaultString>Invalid arguments</FaultString>
            <SetParameterValuesFault>
                <ParameterName>InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.X_HW_WPAKey</ParameterName>
                <FaultCode>9005</FaultCode>
                <FaultString>Invalid parameter name</FaultString>
            </SetParameterValuesFault>
            <SetParameterValuesFault>
                <ParameterName>InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.</ParameterName>
                <FaultCode>9002</FaultCode>
                <FaultString>Internal error</FaultString>
            </SetParameterValuesFault>
        </cwmp:Fault></detail></SOAP-ENV:Fault></SOAP-ENV:Body></SOAP-ENV:Envelope>"#;

        let faults = parse_set_parameter_faults(xml);
        assert_eq!(faults.len(), 2);
        assert_eq!(
            faults[0].name,
            "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.X_HW_WPAKey"
        );
        assert_eq!(faults[0].code, "9005");
        assert_eq!(faults[0].message, "Invalid parameter name");
        assert_eq!(faults[1].code, "9002");
    }
}
