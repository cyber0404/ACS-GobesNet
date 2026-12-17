#!/usr/bin/env python3
"""Simulator modem TR-069 untuk uji lokal ACS Gobes Net.

Mengirim Inform, lalu membuka sesi (POST kosong) dan menjawab RPC dari ACS:
GetParameterValues, SetParameterValues, Reboot. Nilai parameter contoh
meniru Huawei HG8145V5. Ini BUKAN bukti perilaku modem asli.

Pakai: python3 tools/simulator.py [url_cwmp] [serial]
Default: http://127.0.0.1:7547/ HWTCSIM00001
"""
import http.client
import os
import re
import sys
from urllib.parse import urlparse

PARAMS = {
    "InternetGatewayDevice.DeviceInfo.Manufacturer": "Huawei",
    "InternetGatewayDevice.DeviceInfo.ModelName": "HG8145V5",
    "InternetGatewayDevice.DeviceInfo.SoftwareVersion": "V5R021C00S100",
    "InternetGatewayDevice.DeviceInfo.UpTime": "86400",
    "InternetGatewayDevice.ManagementServer.ConnectionRequestURL": "http://192.168.4.100:7547/",
    "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.RXPower": "-23.5",
    "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TXPower": "2.1",
    "InternetGatewayDevice.WANDevice.1.X_GponInterafceConfig.TransceiverTemperature": "41.0",
    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Username": "pelanggan01",
    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ConnectionStatus": "Connected",
    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress": "10.10.1.5",
    # 4 SSID seperti modem Imam: indeks 1,2,5,6 (rumahan 2,4/5 lalu
    # voucher 2,4/5 menurut urutan indeks terisi).
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID": "GobesNet-Wifi",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.SSID": "GobesNet-Voucher",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.SSID": "GobesNet-Wifi-5G",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.6.SSID": "GobesNet-Voucher-5G",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations": "3",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.TotalAssociations": "1",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.TotalAssociations": "2",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.6.TotalAssociations": "4",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.Status": "Up",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.AssociatedDevice.1.MACAddress": "AA:BB:CC:DD:EE:01",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.AssociatedDevice.1.IPAddress": "192.168.1.10",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.AssociatedDevice.1.AssociatedDeviceHostname": "hp-rumahan",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.AssociatedDevice.1.SignalStrength": "-55",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.AssociatedDevice.1.MACAddress": "AA:BB:CC:DD:EE:03",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.AssociatedDevice.1.IPAddress": "10.5.50.7",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.AssociatedDevice.1.AssociatedDeviceHostname": "hp-voucher",
    "InternetGatewayDevice.LANDevice.1.WLANConfiguration.2.AssociatedDevice.1.SignalStrength": "-70",
    "InternetGatewayDevice.LANDevice.1.Hosts.Host.1.HostName": "hp-pelanggan",
    "InternetGatewayDevice.LANDevice.1.Hosts.Host.1.MACAddress": "AA:BB:CC:DD:EE:02",
    "InternetGatewayDevice.LANDevice.1.Hosts.Host.1.IPAddress": "192.168.1.11",
    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.MACAddress": "00:1E:10:AA:BB:CC",
    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN": "100",
    "InternetGatewayDevice.DeviceInfo.X_HW_UpPortMode": "GPON",
    "InternetGatewayDevice.DeviceInfo.X_HW_SerialNumber": "HWTCSIM00001",
}

ENVELOPE = """<?xml version="1.0" encoding="UTF-8"?>
<soap:Envelope xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
 xmlns:xsi="http://www.w3.org/2001/XMLSchema-instance"
 xmlns:xsd="http://www.w3.org/2001/XMLSchema"
 xmlns:cwmp="urn:dslforum-org:cwmp-1-0">
<soap:Header><cwmp:ID>{rid}</cwmp:ID></soap:Header>
<soap:Body>{body}</soap:Body></soap:Envelope>"""


# Inform modem asli hanya membawa identitas + sedikit parameter
# (terbukti di STB Imam 2026-12-17: serial/model/firmware/WAN IP saja,
# RX/SSID/PPPoE kosong). Data detail harus diambil ACS lewat summon.
INFORM_PARAMS = [
    "InternetGatewayDevice.DeviceInfo.Manufacturer",
    "InternetGatewayDevice.DeviceInfo.ModelName",
    "InternetGatewayDevice.DeviceInfo.SoftwareVersion",
    "InternetGatewayDevice.ManagementServer.ConnectionRequestURL",
    "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.ExternalIPAddress",
]


# Model simulator: SIM_MODEL=huawei|zte|azv. Jalur yang ditolak 9005
# seperti modem asli Imam: SIM_REJECT="path1,path2" (fault menyebut nama
# parameter persis). SIM_NO_COOKIE=1: modem tidak mengembalikan cookie.
MODEL = os.environ.get("SIM_MODEL", "huawei")
REJECT = [x for x in os.environ.get("SIM_REJECT", "").split(",") if x]
NO_COOKIE = os.environ.get("SIM_NO_COOKIE") == "1"
MODELS = {
    "huawei": ("Huawei", "HG8145V5", "001E10"),
    "zte": ("ZTE", "F670L", "001E20"),
    "azv": ("AZVG", "AZV-63V9", "001E30"),
    "xp80": ("XP", "XP80DB", "001E40"),
    "zl": ("ZL", "ZL-2113X", "001E50"),
    "fiberhome": ("FiberHome", "HG6145D2", "001D0F"),
    "nokia": ("Nokia", "G-2426G-A", "001915"),
    "ciot": ("ZICG", "GM630", "1C25E1"),
    "generic": ("TP-Link", "Archer", "001E60"),
}
if MODEL != "huawei":
    for _k in [k for k in PARAMS if "X_GponInterafceConfig" in k]:
        del PARAMS[_k]
if MODEL == "zte":
    PARAMS["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.RXPower"] = "-24.0"
    PARAMS["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TXPower"] = "1.8"
    PARAMS["InternetGatewayDevice.WANDevice.1.X_ZTE-COM_WANPONInterfaceConfig.TransceiverTemperature"] = "42.0"
    PARAMS["InternetGatewayDevice.DeviceInfo.SerialNumber"] = "ZTE-SIM"
    PARAMS["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_BROADCOM_COM_VLANID"] = "200"
    PARAMS["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"] = "GPON"
if MODEL == "azv":
    PARAMS["Device.Optical.Interface.1.RXPower"] = "-22.0"
    PARAMS["Device.Optical.Interface.1.TXPower"] = "2.0"
    PARAMS["InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature"] = "40.0"
    PARAMS["InternetGatewayDevice.DeviceInfo.SerialNumber"] = "AZV-SIM"
    PARAMS["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.VLANID"] = "300"
    PARAMS["InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType"] = "EPON"
    # Jalur yang terbukti fault di modem asli Imam (RTEGC12271A6):
    REJECT.append("InternetGatewayDevice.LANDevice.1.LANHostConfigManagement.MACAddress")
if MODEL in ("xp80", "zl"):
    # Jalur optik segmen vendor tak dikenal kamus: hanya ketemu lewat
    # discovery GetParameterNames. SSID 8 indeks ala XP80DB audit live:
    # 1-4 band 2,4, 5-8 band 5, sebagian placeholder ".".
    PARAMS["InternetGatewayDevice.WANDevice.1.X_XP_PONInterfaceConfig.RXPower"] = "-25.5"
    PARAMS["InternetGatewayDevice.WANDevice.1.X_XP_PONInterfaceConfig.TXPower"] = "1.5"
    PARAMS["InternetGatewayDevice.WANDevice.1.X_XP_PONInterfaceConfig.TransceiverTemperature"] = "43.0"
    for i, name in [(1,"Rumah-2.4G"),(2,"Voucher-2.4G"),(3,"."),(4,"Cadangan-2.4G"),
                    (5,"Rumah-5G"),(6,"Voucher-5G"),(7,"."),(8,"Cadangan-5G")]:
        PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.SSID"] = name
        PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.TotalAssociations"] = str(i)
        PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.OperatingFrequencyBand"] = "5GHz" if i>=5 else "2.4GHz"
        PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.Standard"] = "802.11ac" if i>=5 else "802.11n"
        PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{i}.Enable"] = "1"
if MODEL == "fiberhome":
    PARAMS['InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.RXPower'] = '-24.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TXPower'] = '1.9'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_FH_GponInterfaceConfig.TransceiverTemperature'] = '41.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType'] = 'GPON'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_FH_VLAN'] = '400'
    PARAMS['InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperUsername'] = 'superadmin-sim'
    PARAMS['InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword'] = 'rahasia-sim'
    PARAMS['InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations'] = '7'
if MODEL == "nokia":
    PARAMS['InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.RXPower'] = '-24.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.TXPower'] = '1.9'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_ALU_COM_GponInterfaceConfig.TransceiverTemperature'] = '41.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType'] = 'GPON'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_ALU_COM_VlanID'] = '400'
    PARAMS['InternetGatewayDevice.User.1.Username'] = 'superadmin-sim'
    PARAMS['InternetGatewayDevice.User.1.Password'] = 'rahasia-sim'
    PARAMS['InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations'] = '7'
if MODEL == "ciot":
    PARAMS['InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.RXPower'] = '-24.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TXPower'] = '1.9'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_CMCC_GponInterfaceConfig.TransceiverTemperature'] = '41.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType'] = 'GPON'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_CMCC_VLANIDMark'] = '400'
    PARAMS['InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username'] = 'superadmin-sim'
    PARAMS['InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password'] = 'rahasia-sim'
    PARAMS['InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations'] = '7'
if MODEL == "generic":
    PARAMS['InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower'] = '-24.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TXPower'] = '1.9'
    PARAMS['InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.TransceiverTemperature'] = '41.5'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANCommonInterfaceConfig.WANAccessType'] = 'GPON'
    PARAMS['InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.X_HW_VLAN'] = '400'
    PARAMS['InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName'] = 'superadmin-sim'
    PARAMS['InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword'] = 'rahasia-sim'
    PARAMS['InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations'] = '7'
for _p in ["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Password",
 "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Username",
 "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.Password",
 "InternetGatewayDevice.WANDevice.1.WANConnectionDevice.2.WANPPPConnection.1.ExternalIPAddress",
 "Device.PPP.Interface.1.Username","Device.PPP.Interface.1.Password",
 "Device.IP.Interface.1.IPv4Address.1.IPAddress"]:
    PARAMS.setdefault(_p,"pelanggan01" if _p.endswith("Username") else "10.10.1.5" if "IP" in _p else "rahasia-sim")
PARAMS["InternetGatewayDevice.DeviceInfo.AccessType"] = "GPON"
PARAMS["InternetGatewayDevice.ManagementServer.ConnectionRequestUsername"] = "acs-cr"
PARAMS["InternetGatewayDevice.ManagementServer.ConnectionRequestPassword"] = "cr-sim"
for _i in (1,2,5,6):
    PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{_i}.Standard"] = "802.11ac" if _i>=5 else "802.11n"
    PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{_i}.OperatingFrequencyBand"] = "5GHz" if _i>=5 else "2.4GHz"
    PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{_i}.Enable"] = "1"
for _i in [x for x in os.environ.get("SIM_SSID_DISABLED","").split(",") if x]:
    PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{_i}.Enable"] = "0"
# Enable bersarang ala subtree Huawei datang SESUDAH Enable langsung:
# WPS mati bukan SSID mati, tidak boleh menyaring SSID HG8145V5.
for _i in (1,2,5,6):
    PARAMS[f"InternetGatewayDevice.LANDevice.1.WLANConfiguration.{_i}.WPS.Enable"] = "0"
PARAMS["InternetGatewayDevice.ManagementServer.PeriodicInformEnable"] = "1"
PARAMS["InternetGatewayDevice.ManagementServer.PeriodicInformInterval"] = "600"
PARAMS["InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1.Uptime"] = "3600"


def fault_xml(path):
    body = f"""<soap:Fault><faultcode>Client</faultcode><faultstring>CWMP fault</faultstring>
<detail><cwmp:Fault><FaultCode>9005</FaultCode>
<FaultString>Invalid parameter name:{path}</FaultString></cwmp:Fault></detail></soap:Fault>"""
    return ENVELOPE.format(rid="sim-fault", body=body)


def inform_xml(serial):
    structs = "".join(
        f"<ParameterValueStruct><Name>{k}</Name>"
        f'<Value xsi:type="xsd:string">{PARAMS[k]}</Value></ParameterValueStruct>'
        for k in INFORM_PARAMS
    )
    body = f"""<cwmp:Inform>
<DeviceId><Manufacturer>{MODELS[MODEL][0]}</Manufacturer><OUI>{MODELS[MODEL][2]}</OUI>
<ProductClass>{MODELS[MODEL][1]}</ProductClass><SerialNumber>{serial}</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>2 PERIODIC</EventCode><CommandKey></CommandKey></EventStruct></Event>
<MaxEnvelopes>1</MaxEnvelopes><CurrentTime>2026-12-17T00:30:00</CurrentTime><RetryCount>0</RetryCount>
<ParameterList>{structs}</ParameterList></cwmp:Inform>"""
    return ENVELOPE.format(rid="sim-inform", body=body)


def post(conn, path, body, cookie=None):
    headers = {"Content-Type": "text/xml; charset=utf-8"}
    if cookie:
        headers["Cookie"] = cookie
    conn.request("POST", path, body=body.encode(), headers=headers)
    resp = conn.getresponse()
    data = resp.read().decode(errors="replace")
    set_cookie = resp.getheader("Set-Cookie")
    return resp.status, data, set_cookie


def main():
    url = urlparse(sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:7547/")
    serial = sys.argv[2] if len(sys.argv) > 2 else "HWTCSIM00001"
    path = url.path or "/"
    conn = http.client.HTTPConnection(url.hostname, url.port or 80, timeout=10)

    status, data, set_cookie = post(conn, path, inform_xml(serial))
    print(f"Inform -> HTTP {status}, InformResponse={'InformResponse' in data}")
    if os.environ.get("SIM_INFORM_ONLY") == "1":
        # Tutup sesi dengan POST kosong sekali (modem siap, ACS boleh
        # mengirim RPC pertama; kita tidak menjawabnya di mode ini).
        post(conn, path, "", set_cookie.split(";")[0] if set_cookie and not NO_COOKIE else None)
        print("Mode inform saja selesai.")
        return
    cookie = None if NO_COOKIE else (set_cookie.split(";")[0] if set_cookie else None)

    handled = []
    # data = RPC dari ACS yang menunggu ditangani (bisa datang sebagai
    # respons atas jawaban kita, bukan hanya atas POST kosong).
    status, data, _ = post(conn, path, "", cookie)
    for _ in range(120):
        if status == 204 or not data.strip():
            print("Sesi selesai (204, tidak ada tugas lagi).")
            break
        if "GetParameterNames" in data and "GetParameterNamesResponse" not in data:
            m = re.search(r"<ParameterPath>([^<]*)</ParameterPath>", data)
            base = m.group(1) if m else ""
            children = {}
            for k in PARAMS:
                if k.startswith(base) and k != base:
                    rest = k[len(base):]
                    seg = rest.split(".")[0]
                    # Objek anak bila masih ada segmen sesudahnya.
                    children[base + seg + ("." if "." in rest else "")] = "0"
            structs = "".join(
                f"<ParameterInfoStruct><Name>{n}</Name><Writable>{w}</Writable></ParameterInfoStruct>"
                for n, w in sorted(children.items()))
            reply = ENVELOPE.format(rid="sim-names",
                body=f"<cwmp:GetParameterNamesResponse><ParameterList>{structs}</ParameterList></cwmp:GetParameterNamesResponse>")
            handled.append(f"GetParameterNames({base} -> {len(children)})")
            status, data, _ = post(conn, path, reply, cookie)
            continue
        if "GetParameterValues" in data and "GetParameterValuesResponse" not in data:
            names = re.findall(r"<string>([^<]+)</string>", data)
            bad = next((n for n in names
                        if n in REJECT or (not n.endswith(".") and n not in PARAMS)), None)
            if bad:
                handled.append(f"Fault9005({bad})")
                status, data, _ = post(conn, path, fault_xml(bad), cookie)
                continue
            pairs = []
            for n in names:
                if n.endswith("."):
                    # Nama parsial: kembalikan seluruh subtree yang cocok.
                    pairs.extend((k, v) for k, v in PARAMS.items() if k.startswith(n))
                else:
                    pairs.append((n, PARAMS.get(n, "")))
            structs = "".join(
                f"<ParameterValueStruct><Name>{n}</Name>"
                f'<Value xsi:type="xsd:string">{v}</Value></ParameterValueStruct>'
                for n, v in pairs
            )
            reply = ENVELOPE.format(
                rid="sim-get",
                body=f"<cwmp:GetParameterValuesResponse><ParameterList>{structs}</ParameterList></cwmp:GetParameterValuesResponse>",
            )
            handled.append(f"GetParameterValues({','.join(names)})")
            status, data, _ = post(conn, path, reply, cookie)
            if os.environ.get("SIM_BREAK_AFTER_WAN") == "1" and any("WANDevice.1." == n.split("WANDevice.1.")[-1] or n.endswith("WANDevice.1.") for n in names):
                print("Sesi diputus sesudah WAN (simulasi Huawei).")
                break
            continue
        if "SetParameterValues" in data and "SetParameterValuesResponse" not in data:
            pairs = re.findall(r"<Name>([^<]+)</Name><Value[^>]*>([^<]*)</Value>", data)
            bad = next((n for n, _ in pairs if n in REJECT), None)
            if bad:
                handled.append(f"Fault9005Set({bad})")
                status, data, _ = post(conn, path, fault_xml(bad), cookie)
                continue
            for name, value in pairs:
                PARAMS[name] = value
            handled.append(f"SetParameterValues({', '.join(n + '=' + v for n, v in pairs)})")
            reply = ENVELOPE.format(
                rid="sim-set",
                body="<cwmp:SetParameterValuesResponse><Status>0</Status></cwmp:SetParameterValuesResponse>",
            )
            status, data, _ = post(conn, path, reply, cookie)
            continue
        if "FactoryReset" in data and "FactoryResetResponse" not in data:
            handled.append("FactoryReset")
            status, data, _ = post(conn, path, ENVELOPE.format(rid="sim-fr", body="<cwmp:FactoryResetResponse/>"), cookie)
            continue
        if "Reboot" in data and "RebootResponse" not in data:
            handled.append("Reboot")
            post(conn, path, ENVELOPE.format(rid="sim-reboot", body="<cwmp:RebootResponse/>"), cookie)
            break
        print("RPC tidak dikenal:", data[:200])
        break

    print("RPC ditangani simulator:", "; ".join(handled) if handled else "(tidak ada)")
    print("SSID sekarang:", PARAMS["InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID"])


if __name__ == "__main__":
    main()
