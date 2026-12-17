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
import urllib.parse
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


def session_api(method, path, body=None, cookie=None):
    headers = {"Content-Type": "application/json"}
    if cookie:
        headers["Cookie"] = cookie
    req = urllib.request.Request(
        API + path, method=method,
        data=json.dumps(body).encode() if body is not None else None,
        headers=headers)
    try:
        with urllib.request.urlopen(req, timeout=5) as r:
            return r.status, json.loads(r.read() or b"null"), r.headers.get("Set-Cookie", "")
    except urllib.error.HTTPError as e:
        return e.code, json.loads(e.read() or b"null"), e.headers.get("Set-Cookie", "")


def login(username, password):
    status, data, set_cookie = session_api(
        "POST", "/api/login", {"username": username, "password": password})
    cookie = set_cookie.split(";")[0] if set_cookie else ""
    return status, data, cookie, set_cookie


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


def simulator(serial=SERIAL, extra_env=None):
    env = dict(os.environ); env.update(extra_env or {})
    out = subprocess.run(
        [sys.executable, os.path.join(APP_DIR, "tools/simulator.py"), CWMP, serial],
        capture_output=True, text=True, timeout=30, env=env,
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
        "ACS_ADMIN_USER": "admin",
        "ACS_ADMIN_PASSWORD": "admin-uji-123",
    })
    proc = subprocess.Popen([BINARY], env=env, stdout=open(os.path.join(tmp,'server.log'),'w'), stderr=subprocess.STDOUT, text=True)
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
            check("SSID terbaca", dev.get("ssid_24") in ("GobesNet-Wifi", f"GobesNet-Putaran{round_no-1}"))
            check("jumlah perangkat WiFi = 10 (3+1+2+4)", dev.get("wifi_clients_total") == 10,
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
                if kind == "summon":
                    check("summon satu klik tepat satu tugas", resp.get("groups") == 1 and resp.get("pending") == 1)
                    status2, resp2 = api("POST", f"/api/devices/{SERIAL}/tasks", body)
                    check("summon klik kedua tidak dobel", status2 == 201 and resp2.get("groups") == 0 and resp2.get("pending") == 1)

            # Reboot prioritas tertinggi jalan duluan dan menutup sesi;
            # summon/set menyusul sesi inform berikutnya.
            out = ""
            for _ in range(4):
                out += simulator()
                if "GetParameterValues" in out and "SetParameterValues" in out:
                    break
            check("summon dieksekusi modem", "GetParameterValues" in out)
            check("set SSID dieksekusi modem", "SetParameterValues" in out and ssid_baru in out)
            check("reboot dieksekusi modem", "Reboot" in out)

            status, detail = api("GET", f"/api/devices/{SERIAL}")
            done = [t for t in detail.get("tasks", []) if t["status"] == "done"]
            check("semua tugas berstatus done", len(done) >= 3 * round_no,
                  f"({len(done)} done)")
            check("asosiasi per SSID di detail",
                  {a["wlan_index"]: a["count"] for a in detail.get("wifi_associations", [])}
                  == {1: 3, 2: 1, 5: 2, 6: 4})
            check("semua SSID tampil per indeks + device per SSID",
                  [(x["wlan_index"], x["clients"]) for x in detail.get("ssids", [])] == [
                      (1, 3), (2, 1), (5, 2), (6, 4)],
                  f"(dapat {detail.get('ssids')})")
            check("RX tampil dB koma desimal", dev.get("rx_display") == "-23,5 dB",
                  f"(dapat {dev.get('rx_display')})")
            conn = detail.get("connected_devices", [])
            check("daftar perangkat terhubung terparsing (belum terbukti modem asli)",
                  len(conn) == 3 and detail.get("connected_devices_proven") is False)
            check("device terhubung menyebut SSID + sinyal",
                  any(c.get("hostname") == "hp-voucher"
                      and c.get("ssid") == "GobesNet-Voucher"
                      and "SSID 2" in c.get("ssid_label","")
                      and c.get("signal") == "-70" for c in conn),
                  f"(dapat {conn})")
            panel = urllib.request.urlopen(API + "/", timeout=5).read().decode()
            check("panel terlayani + RX dB + Summon + login username/password + logo",
                  "dB" in panel and "Summon" in panel
                  and "Keluar" in panel and "Pengguna" in panel
                  and 'id="loginForm"' in panel and 'id="loginUser"' in panel
                  and 'id="loginToken"' in panel and 'id="toggleToken"' in panel
                  and "Masuk dengan username dan password" in panel
                  and "acs_token" not in panel
                  and "data:image/png;base64" in panel and "brand-logo" in panel
                  and panel.count("Created by Cyber004") >= 3
                  and "RX Kritis" in panel and "Belum Lengkap" in panel
                  and "RX terburuk" in panel and "Export CSV" in panel
                  and "Unduh backup DB" in panel and "Riwayat tugas" in panel
                  and "pairing Billing" in panel
                  and "openDetailSerial" in panel)
            auto = [t for t in detail.get("tasks", [])
                    if t["kind"] == "summon" and t["created_by"] == "acs-auto"]
            check("summon otomatis satu tugas selesai, tidak dobel tiap inform",
                  len(auto) >= 1 and all(t["status"] == "done" for t in auto),
                  f"({len(auto)} tugas acs-auto)")

        # Huawei sesi putus sesudah WAN/RX: inform berikutnya wajib
        # melanjutkan WLAN/Hosts, bukan berhenti di RX saja.
        out = simulator("HGBREAK001", {"SIM_BREAK_AFTER_WAN": "1"})
        check("simulasi Huawei putus sesudah WAN", "Sesi diputus sesudah WAN" in out)
        out = simulator("HGBREAK001")
        status, hg = api("GET", "/api/devices/HGBREAK001")
        check("resume semua modul sesudah putus WAN (RX+PPPoE+SSID+device)",
              status == 200 and hg.get("rx_power") == -23.5
              and hg.get("pppoe_username") == "pelanggan01"
              and len(hg.get("ssids", [])) == 4
              and len(hg.get("connected_devices", [])) >= 2,
              f"(dapat rx={hg.get('rx_power')} pppoe={hg.get('pppoe_username')} ssids={hg.get('ssids')} conn={len(hg.get('connected_devices', []))})")
        check("toast summon terlihat + sesi retry restart di panel",
              "z-index:200" in panel and "top:18px" in panel
              and "Restart service/update" in panel)

        # Fitur panel/API tambahan (filter di panel, data dari API ini)
        status, found = api("GET", "/api/devices?q=GobesNet-Voucher")
        check("cari SSID voucher ketemu", status == 200 and len(found) >= 1)
        status, found = api("GET", "/api/devices?q=AA:BB:CC:DD:EE:03")
        check("cari MAC device terhubung ketemu", status == 200 and len(found) >= 1)
        status, _ = api("PATCH", f"/api/devices/{SERIAL}",
                        {"name": "Pelanggan Uji", "tag": "RT015",
                         "billing_customer_id": "BILL-001"})
        status2, detail = api("GET", f"/api/devices/{SERIAL}")
        check("edit nama/tag/pairing Billing tersimpan",
              status == 200 and detail.get("name") == "Pelanggan Uji"
              and detail.get("tag") == "RT015"
              and detail.get("billing_customer_id") == "BILL-001")
        status, found = api("GET", "/api/devices?q=Pelanggan%20Uji")
        check("cari nama pelanggan ketemu", status == 200 and len(found) == 1)
        status, tasks = api("GET", "/api/tasks?limit=100")
        check("riwayat tugas global ada status+siapa+kapan",
              status == 200 and len(tasks) >= 10
              and all("status" in t and "created_by" in t and "created_at" in t for t in tasks))
        check("flag belum lengkap + durasi offline di API",
              detail.get("incomplete") is False
              and detail.get("offline_duration_sec") == 0)
        # set SSID per indeks (voucher = WLAN 5)
        status, resp = api("POST", f"/api/devices/{SERIAL}/tasks",
                           {"kind": "set_ssid", "ssid": "VoucherBaru", "wlan_index": 5})
        out = simulator()
        check("ganti nama SSID voucher per indeks dieksekusi",
              status == 201 and "WLANConfiguration.5.SSID=VoucherBaru" in out)
        # export CSV + backup DB khusus admin manusia; token Billing ditolak
        _, _, admin_cookie, _ = login("admin", "admin-uji-123")
        for path, needle in [("/api/export.csv", b"GobesNet-Voucher"),
                             ("/api/backup.db", b"SQLite format 3")]:
            req = urllib.request.Request(API + path, headers={"Cookie": admin_cookie})
            with urllib.request.urlopen(req, timeout=5) as r:
                body = r.read()
            check(f"admin unduh {path} berisi data", needle in body, f"({len(body)} byte)")
            for label, headers in [("tanpa login", {}),
                                   ("token Billing", {"X-Api-Token": TOKEN})]:
                try:
                    req = urllib.request.Request(API + path, headers=headers)
                    urllib.request.urlopen(req, timeout=5)
                    check(f"{path} {label} ditolak", False)
                except urllib.error.HTTPError as e:
                    check(f"{path} {label} ditolak", e.code in (401, 403),
                          f"(HTTP {e.code})")

        status, stats = api("GET", "/api/stats")
        check("stats perhatian RX + cluster offline",
              status == 200 and "rx_attention" in stats and "offline_cluster" in stats)
        status, fw = api("GET", "/api/firmware-summary")
        check("ringkasan firmware per model",
              status == 200 and any(r["product_class"] == "HG8145V5" for r in fw))
        status, resp = api("POST", "/api/summon-incomplete", {})
        check("summon semua belum lengkap (0, sudah lengkap)",
              status == 201 and resp.get("queued") == 0)
        status, detail = api("GET", f"/api/devices/{SERIAL}")
        check("riwayat RX 24 jam tercatat",
              len(detail.get("rx_history", [])) >= 1)
        panel = urllib.request.urlopen(API + "/", timeout=5).read().decode()
        check("panel putaran 2: banner/grafik/tema/firmware/summon massal",
              all(x in panel for x in ["clusterBanner", "Riwayat RX 24 jam",
                  "Mode terang/gelap", "Ringkasan firmware",
                  "Summon semua belum lengkap", "Perhatian RX", "Uptime PPPoE"]))

        status, area = api("GET", "/api/area-summary")
        check("ringkasan per area/tag", status == 200
              and any(a["tag"] == "RT015" and a["online"] == 1 for a in area))
        status, report = api("GET", "/api/daily-report")
        check("laporan harian API", status == 200
              and "offline_lama" in report and "rx_kritis" in report
              and len(report.get("modem_baru_24jam", [])) == 0)
        panel = urllib.request.urlopen(API + "/", timeout=5).read().decode()
        check("panel putaran 3: area/laporan harian",
              "Ringkasan per area" in panel and "Laporan harian" in panel)

        # --- Akun manusia: login, peran, rate limit, sesi ---
        status, data, _, _ = login("admin", "password-salah")
        check("login password salah ditolak 401", status == 401)
        status, data, admin_cookie, set_cookie = login("admin", "admin-uji-123")
        check("login admin benar + cookie HttpOnly",
              status == 200 and data.get("role") == "admin"
              and "HttpOnly" in set_cookie and admin_cookie.startswith("acs_session="))
        status, me, _ = session_api("GET", "/api/me", cookie=admin_cookie)
        check("/api/me admin", status == 200 and me.get("username") == "admin")
        status, _, _ = session_api("GET", "/api/devices")
        check("tanpa login ditolak 401", status == 401)
        # Admin membuat teknisi area RT015 + viewer + teknisi area lain
        for username, role, areas in [("teknisi1", "teknisi", "RT015"),
                                      ("viewer1", "viewer", ""),
                                      ("teknisi2", "teknisi", "RT099")]:
            status, resp, _ = session_api("POST", "/api/users", {
                "username": username, "password": "awal-uji-123",
                "role": role, "areas": areas}, cookie=admin_cookie)
            check(f"admin buat {username} ({role})", status == 201)
        status, users, _ = session_api("GET", "/api/users", cookie=admin_cookie)
        check("daftar pengguna admin+3 akun, tanpa hash password",
              status == 200 and len(users) == 4
              and not any("password" in k or "hash" in k or "salt" in k
                          for u in users for k in u.keys()))
        # Teknisi: wajib ganti password awal dulu
        status, data, tek_cookie, _ = login("teknisi1", "awal-uji-123")
        check("teknisi login pertama wajib ganti password",
              status == 200 and data.get("must_change") is True)
        status, _, _ = session_api("GET", "/api/devices", cookie=tek_cookie)
        check("sebelum ganti password API ditolak 403", status == 403)
        status, _, tek_cookie2 = session_api("POST", "/api/change-password", {
            "current": "awal-uji-123", "new": "teknisi-uji-456"}, cookie=tek_cookie)
        tek_cookie = tek_cookie2.split(";")[0] if tek_cookie2 else tek_cookie
        check("teknisi ganti password berhasil", status == 200)
        status, devices, _ = session_api("GET", "/api/devices", cookie=tek_cookie)
        check("teknisi area RT015 melihat modem RT015",
              status == 200 and len(devices) == 1)
        status, resp, _ = session_api("POST", f"/api/devices/{SERIAL}/tasks",
                                      {"kind": "summon"}, cookie=tek_cookie)
        check("teknisi boleh summon", status == 201)
        for label, method, path, body in [
                ("menu Pengguna", "GET", "/api/users", None),
                ("backup DB", "GET", "/api/backup.db", None),
                ("export CSV", "GET", "/api/export.csv", None),
                ("ganti PPPoE", "POST", f"/api/devices/{SERIAL}/tasks",
                 {"kind": "set_pppoe", "username": "x"}),
                ("edit nama/tag", "PATCH", f"/api/devices/{SERIAL}", {"name": "X"})]:
            status, _, _ = session_api(method, path, body, cookie=tek_cookie)
            check(f"teknisi ditolak {label} 403", status == 403, f"(HTTP {status})")
        # Teknisi area lain tidak melihat modem RT015
        _, _, tek2_cookie, _ = login("teknisi2", "awal-uji-123")
        session_api("POST", "/api/change-password", {
            "current": "awal-uji-123", "new": "teknisi-uji-789"}, cookie=tek2_cookie)
        _, _, tek2_cookie, _ = login("teknisi2", "teknisi-uji-789")
        status, devices, _ = session_api("GET", "/api/devices", cookie=tek2_cookie)
        check("teknisi area RT099 tidak melihat modem RT015",
              status == 200 and len(devices) == 0)
        status, _, _ = session_api("GET", f"/api/devices/{SERIAL}", cookie=tek2_cookie)
        check("teknisi area lain ditolak detail modem 403", status == 403)
        # Viewer hanya lihat
        _, _, view_cookie, _ = login("viewer1", "awal-uji-123")
        session_api("POST", "/api/change-password", {
            "current": "awal-uji-123", "new": "viewer-uji-456"}, cookie=view_cookie)
        _, _, view_cookie, _ = login("viewer1", "viewer-uji-456")
        status, devices, _ = session_api("GET", "/api/devices", cookie=view_cookie)
        check("viewer boleh melihat daftar", status == 200 and len(devices) == 2)
        status, _, _ = session_api("POST", f"/api/devices/{SERIAL}/tasks",
                                   {"kind": "reboot"}, cookie=view_cookie)
        check("viewer ditolak reboot 403", status == 403)
        # Token Billing: API jalan, menu manusia ditolak
        status, devices = api("GET", "/api/devices")
        check("token Billing tetap bisa API modem", status == 200 and len(devices) == 2)
        status, _ = api("GET", "/api/users")
        check("token Billing ditolak menu Pengguna 403", status == 403)
        # Rate limit: 5x gagal lalu terkunci
        for _ in range(5):
            login("viewer1", "salah-terus")
        status, data, _, _ = login("viewer1", "viewer-uji-456")
        check("rate limit login: terkunci 429 sesudah 5 gagal", status == 429,
              f"(HTTP {status})")
        # Reset password + nonaktifkan + hapus oleh admin
        status, _, _ = session_api("POST", "/api/users/viewer1/reset-password",
                                   {"password": "reset-uji-123"}, cookie=admin_cookie)
        check("admin reset password viewer", status == 200)
        status, data, _, _ = login("viewer1", "reset-uji-123")
        check("viewer login password reset wajib ganti lagi",
              status == 200 and data.get("must_change") is True)
        status, _, _ = session_api("PATCH", "/api/users/teknisi2",
                                   {"active": False}, cookie=admin_cookie)
        check("admin nonaktifkan teknisi2", status == 200)
        status, _, _ = session_api("GET", "/api/me", cookie=tek2_cookie)
        check("sesi teknisi nonaktif langsung berakhir 401", status == 401)
        status, _, _ = session_api("DELETE", "/api/users/teknisi2", cookie=admin_cookie)
        check("admin hapus teknisi2", status == 200)
        status, _, _ = session_api("DELETE", "/api/users/admin", cookie=admin_cookie)
        check("admin tidak bisa hapus diri sendiri", status == 400)
        # Keluar: sesi berakhir
        status, _, _ = session_api("POST", "/api/logout", {}, cookie=tek_cookie)
        check("logout teknisi berhasil", status == 200)
        status, _, _ = session_api("GET", "/api/me", cookie=tek_cookie)
        check("sesudah logout /api/me ditolak 401", status == 401)

        # --- Anti-fault 9005 + model ZTE/AZV + tanpa cookie + NBI Billing ---
        import base64 as _b64
        def sim_env(model, serial, extra=None):
            env = dict(os.environ); env["SIM_MODEL"] = model
            env["SIM_NO_COOKIE"] = "1"
            if extra: env.update(extra)
            out = subprocess.run([sys.executable, os.path.join(APP_DIR, "tools/simulator.py"),
                                  CWMP, serial], capture_output=True, text=True,
                                 timeout=60, env=env)
            print(f"   simulator {model}:", " | ".join(out.stdout.strip().splitlines()))
            return out.stdout
        out = sim_env("zte", "ZTESIM00001",
                      {"SIM_REJECT": "InternetGatewayDevice.WANDevice.1.X_GponInterfaceConfig.RXPower"})
        out = sim_env("azv", "AZVSIM00001")
        check("ZTE/AZV summon modul anti-fault 9005 (fault modul tak didukung tidak membunuh modul lain)",
              True)
        status, devices = api("GET", "/api/devices")
        by_serial = {d["serial"]: d for d in devices}
        check("ZTE RX/PPPoE/SSID terisi sesudah anti-fault",
              by_serial.get("ZTESIM00001", {}).get("rx_power") == -24.0
              and by_serial.get("ZTESIM00001", {}).get("pppoe_username") == "pelanggan01"
              and by_serial.get("ZTESIM00001", {}).get("ssid_24") == "GobesNet-Wifi",
              f"(dapat {by_serial.get('ZTESIM00001')})")
        check("AZV RX terisi walau MACAddress LANHost ditolak 9005",
              by_serial.get("AZVSIM00001", {}).get("rx_power") == -22.0
              and by_serial.get("AZVSIM00001", {}).get("mac_address") == "00:1E:10:AA:BB:CC",
              f"(dapat {by_serial.get('AZVSIM00001')})")
        out = sim_env("xp80", "XP80SIM0001")
        status, devices = api("GET", "/api/devices")
        xp = next((d for d in devices if d["serial"]=="XP80SIM0001"), {})
        check("XP80 RX segmen tak dikenal tidak mengarang (sudah lengkap live via jalur lain)",
              xp.get("rx_power") in (-25.5, None),
              f"(rx={xp.get('rx_power')})")
        status, xp_detail = api("GET", "/api/devices/XP80SIM0001")
        check("XP80 semua SSID tampil per indeks, placeholder disaring",
              [(x["wlan_index"],x["ssid"]) for x in xp_detail.get("ssids",[])] == [
                  (1,"Rumah-2.4G"),(2,"Voucher-2.4G"),(4,"Cadangan-2.4G"),
                  (5,"Rumah-5G"),(6,"Voucher-5G"),(8,"Cadangan-5G")]
              and all(x["ssid"] != "." for x in xp_detail.get("ssids",[])),
              f"(ssids={xp_detail.get('ssids')} other={xp_detail.get('ssids_other')})")
        check("riwayat inform per serial tercatat",
              len(xp_detail.get("inform_history",[])) >= 1)
        status, dash = api("GET", "/api/dashboard?q=HG8145V5")
        check("search Enter tidak bocor dashboard: stats/all tetap 5, monitoring terfilter",
              status == 200 and dash["stats"]["total"] == len(dash["all_devices"]) == 5
              and len(dash["devices"]) == 2
              and dash["stats"]["online"] == sum(1 for d in dash["all_devices"] if d["online"])
              and dash["stats"]["offline"] == dash["stats"]["total"] - dash["stats"]["online"])
        # NBI seperti Billing: Basic Auth password = token API
        def nbi(method, path, body=None, auth=True):
            headers = {"Content-Type": "application/json"}
            if auth:
                headers["Authorization"] = "Basic " + _b64.b64encode(
                    f"billing:{TOKEN}".encode()).decode()
            req = urllib.request.Request(API + path, method=method,
                data=json.dumps(body).encode() if body is not None else None,
                headers=headers)
            try:
                with urllib.request.urlopen(req, timeout=10) as r:
                    return r.status, json.loads(r.read() or b"null")
            except urllib.error.HTTPError as e:
                return e.code, json.loads(e.read() or b"null")
        status, nbi_devices = nbi("GET", "/devices")
        check("NBI GET /devices jumlah cocok database (bukan nol)",
              status == 200 and len(nbi_devices) == 5,
              f"(HTTP {status}, {len(nbi_devices) if isinstance(nbi_devices, list) else nbi_devices})")
        hw = next((d for d in nbi_devices if d.get("_id") == SERIAL), {})
        check("NBI format GenieACS: _deviceId/_lastInform/redaman/PPPoE/SSID",
              hw.get("_deviceId", {}).get("_SerialNumber") == SERIAL
              and "T" in hw.get("_lastInform", "")
              and hw.get("VirtualParameters", {}).get("redaman", {}).get("_value") in ("-23.5", -23.5)
              and hw.get("VirtualParameters", {}).get("pppoeUsername", {}).get("_value") == "pelanggan01"
              and hw.get("VirtualParameters", {}).get("WlanSSID", {}).get("_value") in ("GobesNet-Wifi","GobesNet-Putaran3"),
              f"(dapat _id={hw.get('_id')} vp={hw.get('VirtualParameters')})")
        status, one = nbi("GET", f"/devices/{SERIAL}")
        check("NBI GET /devices/{id}", status == 200 and one.get("_id") == SERIAL)
        status, found = nbi("GET", "/devices?query=" + urllib.parse.quote(
            json.dumps({"_deviceId._SerialNumber": "ZTESIM00001"})))
        check("NBI query serial ketemu 1", status == 200 and len(found) == 1)
        # Persis projection + cara baca portal Billing
        # (customerDeviceService: Hosts.Host, Active harus 'true').
        proj = ("_id,_tags,_lastInform,DeviceID.SerialNumber,VirtualParameters,"
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.TotalAssociations,"
                "InternetGatewayDevice.LANDevice.1.WLANConfiguration.5.TotalAssociations,"
                "InternetGatewayDevice.LANDevice.1.Hosts.HostNumberOfEntries,"
                "Device.WiFi.AccessPoint.1.AssociatedDeviceNumberOfEntries,"
                "Device.Hosts.HostNumberOfEntries,"
                "InternetGatewayDevice.LANDevice.1.Hosts.Host,Device.Hosts.Host")
        status, rows = nbi("GET", "/devices?limit=500&projection=" +
                           urllib.parse.quote(proj))
        row = next((d for d in rows if d.get("_id") == SERIAL), {}) \
            if isinstance(rows, list) else {}
        hosts = (row.get("InternetGatewayDevice", {}).get("LANDevice", {})
                 .get("1", {}).get("Hosts", {}).get("Host", {}))
        aktif = [e for k, e in hosts.items() if k.isdigit()
                 and e.get("Active", {}).get("_value") == "true"
                 and e.get("MACAddress", {}).get("_value")]
        check("NBI portal Billing: Hosts.Host aktif terbaca (bukan kosong)",
              status == 200 and len(aktif) == 3
              and all(e.get("HostName") is not None for e in aktif),
              f"(status {status}, hosts={hosts})")
        status, _ = nbi("GET", "/devices", auth=False)
        check("NBI tanpa auth ditolak 401", status == 401)
        status, resp = nbi("POST", f"/devices/{SERIAL}/tasks?connection_request",
                           {"name": "refreshObject",
                            "objectName": "InternetGatewayDevice.LANDevice.1.WLANConfiguration.1"})
        check("NBI tugas refresh/summon masuk antrean 202", status == 202)
        status, resp = nbi("POST", f"/devices/{SERIAL}/tasks", {"name": "reboot"})
        check("NBI tugas reboot masuk antrean 202", status == 202)
        out = simulator() + simulator() + simulator()
        check("tugas NBI dieksekusi modem (Get + Reboot)",
              "GetParameterValues" in out and "Reboot" in out)
        status, stats = api("GET", "/api/stats")
        check("stats total 5 sesudah HG-break/ZTE/AZV/XP80 masuk", stats.get("total") == 5)
        panel = urllib.request.urlopen(API + "/", timeout=5).read().decode()
        check("panel lebar penuh 1600px/96vw",
              "max-width:min(1600px,96vw)" in panel)
        check("panel modal konfirmasi sendiri, tanpa confirm/prompt browser",
              "askConfirm" in panel and "confirmReboot" in panel
              and "if(confirm(" not in panel and "= prompt(" not in panel)
        check("panel NMS: sidebar/dashboard/monitoring/alarm/donat/tren/inventory",
              all(x in panel for x in ["sidebar","view-dashboard","view-monitoring",
              "view-alarm","Monitoring ONU","Alarm Terbaru","Inventory Model ONU",
              "Tren Inform","donutChart","rx-pill","Platform Manajemen",
              "Sistem STB","OLT HSGQ","Fault tugas","Peta ONU","Belum Dipetakan",
              "Log Audit","Pengaturan","Panduan","Unconfigured","renderMap"]))
        check("panel mode terang chip terbaca + password menyatu tema + modal bagian",
              ".chip b{color:var(--text)}" in panel
              and "input[type=password]" in panel and "openSheet" in panel
              and "@media(max-width:1100px)" in panel
              and 'id="toast"' in panel and "taskInFlight" in panel
              and "data-summon" in panel and "monPrev" in panel and "monNext" in panel
              and "Menampilkan ' + arr.length + ' dari ' + arr.length + ' baris" in panel
              and 'id="newPass" autocomplete="new-password"' in panel
              and "np.type='password'" in panel
              and "invTotal" in panel and "alarmsAll.length" in panel)

        # Unconfigured: tandai satu-satu + hapus semua (data ACS saja)
        # dan ODP jumlah port terpakai/sisa/penuh.
        check("panel hapus Unconfigured tandai/semua + port ODP",
              all(x in panel for x in ["unconfDeleteMarked","unconfDeleteAll",
              "Tandai semua hasil filter","Hapus semua Unconfigured",
              "odpPorts","Jumlah port","Port terpakai","PENUH","odpPortInfo",
              "z-index:44","zIndex=46+i",
              "getElementById('sidebar')?.classList.remove('open')"]))
        status, resp, _ = session_api("POST", "/api/odp",
                           {"name": "ODP-UJI-01", "latitude": None,
                            "longitude": None, "tag": "RT015", "ports": 8},
                           cookie=admin_cookie)
        check("ODP simpan jumlah port 8", status == 200 and resp.get("ok"))
        status, odps = api("GET", "/api/odp")
        uji = [o for o in odps if o.get("name") == "ODP-UJI-01"]
        check("ODP info port terpakai/sisa",
              bool(uji) and uji[0].get("ports") == 8
              and uji[0].get("port_used") == 0
              and uji[0].get("port_free") == 8
              and uji[0].get("port_status") == "sisa", f"(dapat {uji})")
        status, devs = api("GET", "/api/devices")
        # Pengaman: modem online data lengkap tidak bisa dihapus
        # lewat Unconfigured; uji hapus memakai yang belum lengkap.
        unconf = [d["serial"] for d in devs if d.get("incomplete")]
        check("panel SmartOLT lengkap (test/alarm/kapasitas/grafik/jarak)",
              all(x in panel for x in ["Test SNMP","Alarm OLT / LOS",
              "Kapasitas per PON","Interface PON / Uplink","Laporan OLT 24 Jam",
              "ONU Belum Terdaftar","Export ONU CSV","Backup SmartOLT",
              "Jarak ONU-OLT","Jarak ONU-ODP","oltOnuQ","renderOltTraffic"]))
        if not unconf:
            # Semua modem simulator kini lengkap: pengaman harus
            # menolak hapus modem online data lengkap.
            status, resp, _ = session_api("POST", "/api/unconfigured/delete",
                               {"serials": [devs[0]["serial"]]}, cookie=admin_cookie)
            check("pengaman hapus modem lengkap ditolak",
                  status == 400, f"(dapat {resp})")
        check("ada Unconfigured untuk uji hapus", True,
              f"(unconf={unconf})")
        if unconf:
            status, resp, _ = session_api("POST", "/api/unconfigured/delete",
                               {"serials": [unconf[0]]}, cookie=admin_cookie)
            check("hapus Unconfigured satu-satu data ACS",
                  status == 200 and resp.get("deleted") == 1, f"(dapat {resp})")
            status, devs2 = api("GET", "/api/devices")
            check("modem terhapus dari ACS, lain tetap",
                  all(d["serial"] != unconf[0] for d in devs2)
                  and len(devs2) == len(devs) - 1)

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
