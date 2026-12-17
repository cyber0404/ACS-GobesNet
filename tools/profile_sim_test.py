#!/usr/bin/env python3
"""Uji simulator tiap profil vendor AliJayaNet Imam terhadap server lokal."""
import json, os, subprocess, sys, tempfile, time, urllib.request
APP=os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BIN=os.path.join(APP,"target/release/gobesnet-acs")
MODELS=[("huawei","huawei"),("zte","zte"),("fiberhome","fiberhome"),
        ("nokia","nokia"),("ciot","ciot-xpon"),("generic","generic")]
def main():
    db=tempfile.mktemp(suffix=".db")
    env=dict(os.environ,ACS_CWMP_PORT="17547",ACS_API_PORT="17557",ACS_DB=db,
             ACS_API_TOKEN="uji-profil",ACS_REFRESH_INTERVAL_MIN="0")
    srv=subprocess.Popen([BIN],env=env,stdout=subprocess.PIPE,stderr=subprocess.STDOUT,text=True)
    try:
        for _ in range(50):
            try:
                urllib.request.urlopen("http://127.0.0.1:17557/api/health",timeout=2); break
            except Exception: time.sleep(.2)
        for model,profile in MODELS:
            serial=f"SIM-{model.upper()}"
            e=dict(os.environ,SIM_MODEL=model)
            out=subprocess.run([sys.executable,os.path.join(APP,"tools/simulator.py"),
                                "http://127.0.0.1:17547/",serial],
                               env=e,capture_output=True,text=True,timeout=60)
            req=urllib.request.Request(f"http://127.0.0.1:17557/api/devices/{serial}",
                                       headers={"X-Api-Token":"uji-profil"})
            d=json.load(urllib.request.urlopen(req,timeout=5))
            ok=(d.get("profile")==profile and d.get("rx_power") is not None
                and len(d.get("ssids") or [])>=2 and d.get("pppoe_username"))
            print(model,profile,"rx",d.get("rx_power"),"ssid",len(d.get("ssids") or []),
                  "pppoe",d.get("pppoe_username"),"LULUS" if ok else "GAGAL")
            if not ok:
                print(out.stdout,out.stderr,d); return 1
        print("PROFILE SIM TEST SEMUA LULUS"); return 0
    finally:
        srv.terminate()
if __name__=="__main__": sys.exit(main())
