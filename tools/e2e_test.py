#!/usr/bin/env python3
"""Uji end-to-end lokal ACS Gobes Net dengan simulator modem.

Menjalankan binary, mengirim Inform, membuat tugas lewat API (summon,
set_ssid, reboot), menjalankan simulator lagi untuk mengeksekusi tugas,
lalu memeriksa hasil lewat API + panel. Diulang 3 putaran.

Pakai: python3 tools/e2e_test.py [path_binary]
"""
import json
import os
import subprocess
import sys
import tempfile
import time
import urllib.request

APP_DIR = os.path.dirname(os.path.dirname(os.path.abspath(__file__)))
BINARY = sys.argv[1] if len(sys.argv) > 1 else os.path.join(APP_DIR, "target/release/gobesnet-acs")
CWMP = "http://127.0.0.1:17547/"
API = "http://127.0.0.1:17557"
TOKEN = "token-uji-lokal-bukan-rahasia"
SERIAL = "HWTCSIM00001"

checks = []


def check(name, ok, extra=""):
    checks.append((name, ok))
    print(f"  [{'LULUS' if ok else 'GAGAL'}] {name} {extra}")


def api(method, path, body=None, token=TOKEN):
    req = urllib.request.Request(
        API + path,
        method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers={"X-Api-Token": token, "Content-Type": "application/json"},
    )
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            return r.status, json.loads(r.read() or b"null")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null")


def simulator():
    out = subprocess.run(
        [sys.executable, os.path.join(APP_DIR, "tools/simulator.py"), CWMP, SERIAL],
        capture_output=True, text=True, timeout=30,
    )
    print("   simulator:", " | ".join(out.stdout.strip().splitlines()))
    if out.returncode != 0:
        print(out.stderr)
    return out.stdout


def main():
    tmp = tempfile.mkdtemp(prefix="gobesnet-acs-e2e-")
    env = dict(os.environ)
    env.update({
        "ACS_CWMP_PORT": "17547",
        "ACS_API_PORT": "17557",
        "ACS_DB": os.path.join(tmp, "acs.db"),
        "ACS_API_TOKEN": TOKEN,
    })
    proc = subprocess.Popen([BINARY], env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT, text=True)
    try:
        for _ in range(50):
            try:
                status, _ = api("GET", "/api/health")
                if status == 200:
                    break
            except Exception:
                pass
            time.sleep(0.1)
        else:
            raise RuntimeError("server tidak kunjung jalan")

        for round_no in range(1, 4):
            print(f"Putaran {round_no}:")
            out = simulator()
            check("Inform diterima + InformResponse", "InformResponse=True" in out)
            if round_no == 1:
                # Inform simulator minim seperti modem asli: data detail
                # hanya bisa terisi bila ACS summon otomatis sendiri.
                check("summon otomatis tanpa perintah manual",
                      "GetParameterValues" in out)

            status, devices = api("GET", "/api/devices")
            check("API daftar modem", status == 200 and len(devices) == 1)
            dev = devices[0] if devices else {}
            check("RX terbaca -23.5", dev.get("rx_power") == -23.5, f"(dapat {dev.get('rx_power')})")
            check("PPPoE terbaca", dev.get("pppoe_username") == "pelanggan01")
            check("online", dev.get("online") is True)
            check("suhu terbaca 41.0", dev.get("temperature") == 41.0, f"(dapat {dev.get('temperature')})")
            check("SSID terbaca", dev.get("ssid_24") == "GobesNet-Wifi")
            check("jumlah perangkat WiFi = 5 (3+2)", dev.get("wifi_clients_total") == 5,
                  f"(dapat {dev.get('wifi_clients_total')})")
            check("VLAN/mode PON/MAC terbaca",
                  dev.get("vlan_id") == "100" and dev.get("pon_mode") == "GPON"
                  and dev.get("mac_address") == "00:1E:10:AA:BB:CC")
            check("tidak ada kolom sandi di daftar",
                  not any("password" in k or "sandi" in k for k in dev.keys()))

            status, _ = api("GET", "/api/devices", token="token-salah")
            check("token salah ditolak 401", status == 401)

            ssid_baru = f"GobesNet-Putaran{round_no}"
            for kind, body in [
                ("summon", {"kind": "summon"}),
                ("set_ssid", {"kind": "set_ssid", "ssid": ssid_baru}),
                ("reboot", {"kind": "reboot"}),
            ]:
                status, resp = api("POST", f"/api/devices/{SERIAL}/tasks", body)
                check(f"tugas {kind} dibuat", status == 201, f"(task {resp.get('task_id')})")

            out = simulator()
            check("summon dieksekusi modem", "GetParameterValues" in out)
            check("set SSID dieksekusi modem", "SetParameterValues" in out and ssid_baru in out)
            check("reboot dieksekusi modem", "Reboot" in out)

            status, detail = api("GET", f"/api/devices/{SERIAL}")
            done = [t for t in detail.get("tasks", []) if t["status"] == "done"]
            check("semua tugas berstatus done", len(done) >= 3 * round_no,
                  f"({len(done)} done)")
            check("asosiasi per SSID di detail",
                  {a["wlan_index"]: a["count"] for a in detail.get("wifi_associations", [])} == {1: 3, 5: 2})
            check("daftar perangkat terhubung terparsing (belum terbukti modem asli)",
                  len(detail.get("connected_devices", [])) == 2
                  and detail.get("connected_devices_proven") is False)
            check("panel terlayani", urllib.request.urlopen(API + "/", timeout=5).status == 200)
            auto = [t for t in detail.get("tasks", [])
                    if t["kind"] == "summon" and t["created_by"] == "acs-auto"]
            check("summon otomatis tepat satu, tidak dobel tiap inform",
                  len(auto) == 1 and auto[0]["status"] == "done",
                  f"({len(auto)} tugas acs-auto)")

        # RAM proses server
        with open(f"/proc/{proc.pid}/status") as f:
            rss = [l for l in f if l.startswith("VmRSS")]
        print("RAM server (VmRSS):", rss[0].strip() if rss else "tidak terbaca")
    finally:
        proc.terminate()
        try:
            proc.wait(timeout=5)
        except subprocess.TimeoutExpired:
            proc.kill()

    failed = [n for n, ok in checks if not ok]
    print(f"\nHasil: {len(checks) - len(failed)}/{len(checks)} pemeriksaan lulus.")
    if failed:
        print("GAGAL:", ", ".join(failed))
        sys.exit(1)


if __name__ == "__main__":
    main()
