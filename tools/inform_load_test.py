#!/usr/bin/env python3
"""Uji inform berulang 200 modem bertahap ke ACS lokal.

Kirim Inform 200 serial berbeda (bertahap, tanpa menjawab RPC summon),
lalu pastikan semuanya tercatat online + inform_log lewat API stats.
Pakai: ACS_API_TOKEN=... python3 tools/inform_load_test.py [cwmp] [api]
"""
import http.client
import json
import os
import sys
import time
import urllib.request
from urllib.parse import urlparse

CWMP = sys.argv[1] if len(sys.argv) > 1 else "http://127.0.0.1:17547/"
API = sys.argv[2] if len(sys.argv) > 2 else "http://127.0.0.1:17557"
TOKEN = os.environ.get("ACS_API_TOKEN", "")
N = int(os.environ.get("INFORM_N", "200"))

ENVELOPE = """<?xml version="1.0"?><soap:Envelope
 xmlns:soap="http://schemas.xmlsoap.org/soap/envelope/"
 xmlns:cwmp="urn:dslforum-org:cwmp-1-0"><soap:Body><cwmp:Inform>
<DeviceId><Manufacturer>ZTE</Manufacturer><OUI>001E20</OUI>
<ProductClass>GM630</ProductClass><SerialNumber>{serial}</SerialNumber></DeviceId>
<Event><EventStruct><EventCode>2 PERIODIC</EventCode></EventStruct></Event>
<ParameterList/></cwmp:Inform></soap:Body></soap:Envelope>"""


def main():
    url = urlparse(CWMP)
    ok = 0
    start = time.time()
    for i in range(N):
        serial = f"LOAD{i:05d}"
        conn = http.client.HTTPConnection(url.hostname, url.port or 80, timeout=10)
        conn.request("POST", url.path or "/", body=ENVELOPE.format(serial=serial).encode(),
                     headers={"Content-Type": "text/xml"})
        resp = conn.getresponse()
        data = resp.read().decode(errors="replace")
        cookie = (resp.getheader("Set-Cookie") or "").split(";")[0]
        if resp.status == 200 and "InformResponse" in data:
            ok += 1
        # POST kosong: ACS boleh kirim RPC pertama; sesi ditutup dari sini
        # (modem berikutnya inform, tugas pending tidak menghalangi inform).
        conn.request("POST", url.path or "/", body=b"",
                     headers={"Cookie": cookie} if cookie else {})
        conn.getresponse().read()
        conn.close()
        if i % 50 == 49:
            print(f"  {i+1}/{N} inform terkirim ({time.time()-start:.1f} dtk)")
    print(f"Inform diterima {ok}/{N} dalam {time.time()-start:.1f} detik")
    if ok != N:
        sys.exit(1)
    req = urllib.request.Request(API + "/api/dashboard",
                                 headers={"X-Api-Token": TOKEN})
    dash = json.loads(urllib.request.urlopen(req, timeout=10).read())
    load = [d for d in dash["devices"] if d["serial"].startswith("LOAD")]
    print(f"Dashboard: total={dash['stats']['total']} online={dash['stats']['online']} "
          f"seen_24h={dash['stats'].get('seen_24h')} modem beban tercatat={len(load)}")
    if len(load) != N or dash["stats"]["online"] < N:
        print("GAGAL: tidak semua modem beban tercatat online")
        sys.exit(1)
    print("LULUS uji inform 200 modem")


if __name__ == "__main__":
    main()
