<div align="center">

<img src="dist/logo-rust-acs.svg" alt="Gobes Net ACS Logo" width="110" />

# ⚡ Gobes Net ACS

**Single-Binary Rust-Based TR-069 / CWMP ACS Server — An Ultra-Lightweight GenieACS Replacement for ISPs**

[Bahasa Indonesia](README.md) | **English**

[![Backend](https://img.shields.io/badge/Backend-Rust%20(Tokio%20%2B%20Axum)-orange?style=flat-square)](#)
[![Frontend](https://img.shields.io/badge/Frontend-Vanilla%20JS%20%2B%20CSS%20(Embedded)-f7df1e?style=flat-square)](#)
[![Binary Size](https://img.shields.io/badge/Binary-~9%20MB-00f5b8?style=flat-square)](#)
[![Arch](https://img.shields.io/badge/Target-Armbian%20ARM64%20%7C%20Linux%20x86__64-6366f1?style=flat-square)](#)
[![NBI](https://img.shields.io/badge/GenieACS%20NBI-Port%207557%20Compatible-10b981?style=flat-square)](#)

</div>

---

## 📚 Table of Contents

- [About the Application](#tentang-aplikasi)
- [Credits & Attribution](#kredit-atribusi)
- [UI Preview](#preview-tampilan)
- [Full Feature Set](#fitur-lengkap)
  - [Core TR-069 / CWMP Engine](#fitur-cwmp)
  - [GenieACS-Compatible NBI API](#fitur-nbi)
  - [Modern Dashboard & UI](#fitur-dashboard-ui)
  - [Complete Settings](#fitur-pengaturan)
  - [Database & Performance](#fitur-database)
- [Default Ports](#daftar-port-default)
- [Installation](#cara-install)
  - [Option 1 — Prebuilt Binary](#opsi-prebuilt)
  - [Option 2 — Build from Source](#opsi-source)
  - [Updating after `git pull`](#update-setelah-git-pull)
- [Service Management & Backup](#manajemen-service-backup)
  - [Service Fails to Start](#service-gagal-start)
- [NBI API Access Examples](#contoh-nbi-api)
- [Security](#keamanan)
- [Admin Page URLs](#url-halaman-admin)

---

<a id="tentang-aplikasi"></a>
## 📖 About the Application

**Gobes Net ACS** is an **Auto Configuration Server (ACS)** application based on the **TR-069 / CWMP** protocol with **its entire backend written from scratch in Rust** — no Node.js, no Python, and no MongoDB. Its Web Dashboard UI is **vanilla HTML/CSS/JavaScript** (no framework, no `npm`, no build step) embedded into the binary at compile time.

Everything needed for **core TR-069** (CWMP Server, GenieACS-Compatible NBI API, Web Dashboard UI, GenieACS Import, and ONT Vendor Profiles) is packaged in **1 single binary file (~9 MB)** + **1 SQLite database file (WAL mode)**. There are no external runtimes to install — just the binary + SQLite.

### 🧱 Stack & Code Composition

| Component | Technology | Location |
| :--- | :--- | :--- |
| **ACS Backend (CWMP, NBI API, DB, Vendor Engine)** | Rust (Tokio + Axum + rusqlite) | `src/` |
| **Dashboard Frontend** | Vanilla JavaScript, CSS, HTML (no framework/bundler) | `web/` |
| **UI Embedding into Binary** | `rust-embed` (`#[folder = "web/"]`) | `src/api/mod.rs` |
| **Installer** | Shell script (`install.sh`) | `install.sh` |

> Note: GitHub's language statistics show a mix of **Rust + JavaScript + CSS + HTML + Shell** because the frontend code is stored in this repo too. The term *single-binary* refers to the deployment result: all `web/` assets are compiled/embedded into the Rust binary and run in the client's browser without a Node.js server or separate process.

---

<a id="kredit-atribusi"></a>
## 🙏 Credits & Attribution




---

| Aspect | Old Stack (GenieACS + MongoDB + Python) | **Gobes Net ACS (Rust Backend + Embedded UI)** |
| :--- | :--- | :--- |
| **RAM Usage** | Heavy (MongoDB + Node.js) | **Lightweight, single binary + SQLite** |
| **Number of Services** | 5–6 separate services | **1 single binary (`systemd`)** |
| **Database** | MongoDB | **SQLite WAL + connection pool + indexes** |
| **Installation** | Node.js, npm, MongoDB, Python, pip | **Copy 1 binary file & run** |
| **NBI Compatibility** | Port `7557` | **Compatible with Port `7557` (+ optional Basic Auth)** |

> Lightweight: a single Rust binary + SQLite, no MongoDB. Fleet RAM/CPU must be proven on your own server.

---

<a id="preview-tampilan"></a>
## 📸 UI Preview

**Sidebar + topbar** layout, **Dark / Light** mode (coffee-accented light mode), mobile responsive, persistent URLs, and 15-second *live auto-refresh*.

### 1. Dashboard — Network Overview & Optical Power Distribution
Shows total devices, online/offline counts, critical optical power, task queue, vendor distribution, and RX signal quality distribution (Optimal / Good / Warning / Critical) with thresholds configurable in Settings.


### 2. ONT Devices — Table/Cards, Filters, Search, Pagination & Tags
Device list with server-side pagination (25/50/100 per page), status/vendor filters, search, Details, Summon, Add Tag, and bulk delete buttons.


### 3. Device Detail — 8 Live CRUD Tabs
Tabs: **Summary, WAN, WLAN, LAN, User, Diagnostics, All Parameters, Tasks**. The `Summary` tab displays ONT identity, optical RX/TX, temperature, WiFi clients per band (2.4 GHz / 5 GHz), uptime/PON mode, PPPoE, VLAN, tags, and a modem Web GUI link.


### 4. WAN & Port Forwarding — Add / Edit / Delete
Complete WAN table with inline editing, WAN slot deletion, **Add WAN**, plus a **Port Forwarding** section with add, edit, and delete rule buttons.


### 5. Settings — Manual Optical Power Thresholds
**Optimal**, **Good**, and **Critical** (dBm) limits can be changed manually. These values are used by the dashboard, the Critical Attenuation filter, the device list RX meter, and RX classification in device details.


### 6. Settings — NBI & CWMP Authentication
Enable/disable **Basic Auth** for GenieACS NBI (`:7557`) and CWMP/TR-069 (`:7547`) along with their credentials.


---

<a id="fitur-lengkap"></a>
## ✨ Full Feature Set

<a id="fitur-cwmp"></a>
### 1. Core TR-069 / CWMP Engine (`:7547`)
- Supports **TR-098 (`InternetGatewayDevice.`)** and **TR-181 (`Device.`)**.
- Complete RPCs: `Inform`, `GetParameterValues`, `SetParameterValues`, `AddObject`, `DeleteObject`, `Reboot`, `FactoryReset`, `Download` (Push Firmware).
- **Optional CWMP Auth**: no authentication or **Basic Auth** (configured in Settings).
- **Instant Summon (Connection Request)**: No-Auth, Basic Auth, and HTTP Digest (MD5 / SHA-256), with global credential fallback.
- **Automatic Connection Request**: credentials managed from global Settings (default `acs` / `acs123`), read from the ONT during Inform and synchronized when Auto-sync is enabled.
- **Automatic anti-fault `9005`**: auto-learns `GetParameterValues` subtrees and `SetParameterValues` parameter names rejected by the ONT model, then skips them on subsequent requests. Task history is automatically pruned (latest 500).
- **Auto-refresh** of WAN/Optical, WLAN, LAN, Hosts, Device Info, and User Interface modules on Inform.

<a id="fitur-nbi"></a>
### 2. GenieACS-Compatible NBI API (`:7557`)
- Endpoints: `/devices`, `/devices/{id}`, `/devices/{id}/tasks`, `/devices/{id}/tags/{tag}`, `/presets`, `/provisions`, `/virtual_parameters`, `/files`, `/tasks`, `/faults`.
- GenieACS-style queries: `$or`, `$and`, `$nor`, `$regex`/regex literal, `$gt/$gte/$lt/$lte`, `$ne/$in/$nin/$exists`, metadata & parameter projections.
- No default limit (supports explicit `limit`/`skip`).
- **Optional NBI Auth**: no authentication or **Basic Auth** (configured in Settings); suitable for external NBI app/client integrations.
- Compatible with external GenieACS NBI clients (search/filter queries, device details, WiFi/WAN editing, subscriber lookup).

<a id="fitur-dashboard-ui"></a>
### 3. Modern Dashboard & UI
- **Sidebar + topbar** layout, **Dark / Light Mode** (coffee-accented light mode), mobile drawer.
- **Persistent URLs**: `/dashboard`, `/devices`, `/devices/<id>?tab=wan`, `/faults`, `/acs?tab=tasks`, `/settings`, `/import`, `/profiles`; refresh stays on the same page, and browser Back/Forward works.
- **Bilingual interface**: Indonesian and English, switchable via the language button (globe icon) in the topbar or login page; the choice is saved in the browser.
- **Full `/login` page** (no dashboard behind it), redirects back to the target page after login.
- **Server-side pagination** for Devices, Tasks, Faults, and device parameters.
- **Tags directly from the device list** (add tag dialog, displayed in tables/cards; remove from details).
- **Port Forwarding CRUD**: add/edit/delete rules, auto-select INTERNET/PPPoE WAN, standard + ZTE parameter support.
- **WAN CRUD**: add WAN (PPPoE Routed, FiberHome, Bridge PPP/IP, VLAN, LAN/SSID binding, ZTE F670L options), inline edit, delete WAN.
- **WLAN**: multi-SSID 2.4/5 GHz, edit SSID/password/security/channel/power, client list + RSSI.
- **LAN**: IP/DHCP/DNS, Ethernet port 1–4 status, host list.
- **Diagnostics**: Ping from ONT, Full Scan root, NTP/Time.
- **Tasks & All Parameters** with search/filter.

<a id="fitur-pengaturan"></a>
### 4. Complete Settings
- **Global Auto-refresh & Periodic Inform**, selectable refresh modules.
- Manual **optical power thresholds** (`Optimal > Good > Critical`).
- **NBI & CWMP authentication** (no auth / Basic Auth).
- **Application identity & logo** — upload only **PNG / JPG / WebP max 2 MB** (SVG rejected), automatically resized & compressed to max 256×256 px to keep pages fast.
- **Admin login**: login required by default, change password.
- **Login security**: rate limit **max 5 failed attempts**, **15-minute lockout**; changing the admin username/password immediately **invalidates all old login sessions**.
- **Scriptless bulk provisioning**: bulk ACS URL change, bulk Web GUI SuperUser change, global Periodic Inform, Auto-Set NTP.
- Built-in **Vendor Profiles** for ZTE, Huawei, FiberHome, Nokia, CIOT/ZICG/RTEG/CMCC, VSOL, CDATA, Raisecom, BDCOM, Tenda, TP-Link, Netlink, Hioso, etc. Profiles can be **added, edited, and deleted** from **Settings → Vendor** or the **Vendor Profiles** page; changes are saved in the database so they are not overwritten on update/reinstall.

<a id="fitur-database"></a>
### 5. Database & Performance
- SQLite WAL + connection pool (`DB_POOL_SIZE`, default 6), `busy_timeout`, `synchronous=NORMAL`, cache & temp store tuning.
- Indexes for `last_inform`, `rx_power`, `manufacturer`, `vendor_profile`, `tasks(created_at)`, `faults(created_at)`.
- Heavy list/statistics queries moved to `spawn_blocking`.
- One-click GenieACS import via NBI URL.

---

<a id="daftar-port-default"></a>
## 🔌 Default Ports

| Port | Service | Description |
| :---: | :--- | :--- |
| **`15100`** | Admin Web Dashboard | `http://<SERVER-IP>:15100` |
| **`7547`** | CWMP / TR-069 Server | ONT ACS URL: `http://<SERVER-IP>:7547/` |
| **`7557`** | GenieACS NBI API | NBI & firmware file server for external integrations |

---

<a id="cara-install"></a>
## 🚀 Installation

<a id="opsi-prebuilt"></a>
### Option 1 — Prebuilt Binary (no build)

The installer automatically downloads the ready-to-use binary for your architecture (`x86_64`/`aarch64`) from GitHub Releases. If a prebuilt binary is unavailable, the installer falls back to building from source.

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet/GobesNet-ACS-Rust
sudo bash install.sh
```

Or download the binary manually:

```bash
# Change x86_64 -> aarch64 according to your server architecture
curl -fL -o rust-acs-linux-x86_64 \
  https://github.com/cyber0404/ACS-GobesNet/releases/latest/download/rust-acs-linux-x86_64
chmod +x rust-acs-linux-x86_64
sudo bash install.sh
```

Optional installer variables:
- `RUST_ACS_BIN=/path/to/rust-acs` — use a local binary.
- `RUST_ACS_BIN_URL=<url>` — download the binary from a specific URL.
- `RUST_ACS_RELEASE_BASE=<url>` — override the release base URL (default GitHub Releases).
- `RUST_ACS_FORCE_BUILD=1 sudo -E bash install.sh` — force a build from source (e.g. after changing code).

<a id="opsi-source"></a>
### Option 2 — Build from Source

```bash
git clone https://github.com/cyber0404/ACS-GobesNet.git
cd ACS-GobesNet/GobesNet-ACS-Rust

# Requires a Rust toolchain:
# curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y

RUST_ACS_FORCE_BUILD=1 sudo -E bash install.sh
```

The installer detects your architecture (`x86_64`/`aarch64`), installs the binary to `/opt/rust-acs`, copies profiles to `/opt/rust-acs/profiles`, and creates the `rust-acs` systemd service.

> Prebuilt binary releases are built automatically by the `.github/workflows/release.yml` workflow when a `v*` tag is pushed to GitHub. Generated assets: `rust-acs-linux-x86_64` and `rust-acs-linux-aarch64` (plus `.sha256` files).
>

<a id="update-setelah-git-pull"></a>
### Updating after `git pull`

Web UI assets are embedded into the binary at build time, so after pulling new changes the binary must be updated and the service restarted:

```bash
cd ACS-GobesNet/GobesNet-ACS-Rust
git pull
sudo bash install.sh
```

If `target/release/rust-acs` exists but is older than the source (`src/`, `web/`, `Cargo.toml`, etc.), `install.sh` automatically rebuilds from source. To force a rebuild even if the binary appears up to date:

```bash
RUST_ACS_FORCE_BUILD=1 sudo -E bash install.sh
```

The installer replaces the binary in `/opt/rust-acs` and restarts the `rust-acs` service. The database in `/opt/rust-acs/rust-acs.db` is not deleted.

The installer also now:
- stops the service before upgrading and ensures ports `7547/7557/15100` are free (fails fast with a clear message if still in use);
- backs up the DB to `/opt/rust-acs/rust-acs.db.bak-<date>` (keeps the latest 5 backups);
- runs a binary smoke test (`rust-acs --version`) before installing;
- uses `target/release/rust-acs` only if it is newer than all source files; if stale, the installer rebuilds from source automatically. The `dist/` folder is only used as a last resort and triggers a warning;
- prints `journalctl` logs and exits with code 1 if the service fails to start.

> Local Windows/Linux test:
> ```powershell
> $env:ADMIN_PORT="3069"; $env:CWMP_PORT="7549"; $env:NBI_PORT="7557"
> cargo run --release
> ```

---

<a id="manajemen-service-backup"></a>
## ⚙️ Service Management & Backup

```bash
sudo systemctl status rust-acs
sudo systemctl restart rust-acs
sudo journalctl -u rust-acs -f

# Backup database + WAL (safe while service is running)
sqlite3 /opt/rust-acs/rust-acs.db ".backup '/root/backup-rust-acs-$(date +%F).db'"

# Check installed binary version
/opt/rust-acs/rust-acs --version
```

<a id="service-gagal-start"></a>
### Service Fails to Start (`status=1/FAILURE`)

Exit code 1 means `main()` returned an `Err`, and the cause line always starts with `Error:`:

```bash
sudo journalctl -u rust-acs --no-pager | grep "Error:" | tail -5
```

Common causes:
- `Address already in use (os error 98)` — port used by another process: `sudo ss -lntp | grep -E ':(7547|7557|15100)\b'`.
- `unable to open database file` / `disk is full` — `/opt/rust-acs` read-only or disk full: check `mount | grep /opt` and `df -h /opt`.
- `Exec format error` / status `203/EXEC` — wrong architecture binary or corrupted file; reinstall with `sudo bash install.sh`.

### Environment Variables
- `CWMP_PORT` (default `7547`)
- `NBI_PORT` (default `7557`)
- `ADMIN_PORT` (default `15100`)
- `DB_PATH` (default `rust-acs.db`; service uses `/opt/rust-acs/rust-acs.db`)
- `PROFILES_DIR` (default `profiles`)
- `DB_POOL_SIZE` (default `6`)
- `RUST_LOG` (default service: `rust_acs=info,tower_http=warn`; set `rust_acs=debug` for diagnostics)

---

<a id="contoh-nbi-api"></a>
## 🔗 NBI API Access Examples (`:7557`)

If NBI authentication is **disabled**, no auth header is needed:

```bash
curl http://<SERVER-IP>:7557/devices
```

If NBI authentication is **enabled** in Settings (example `acs` / `acs123`):

```bash
curl -u acs:acs123 "http://<SERVER-IP>:7557/devices?limit=50&skip=0"

# Send reboot + summon
curl -u acs:acs123 -X POST \
  "http://<SERVER-IP>:7557/devices/<DEVICE_ID>/tasks?connection_request" \
  -H "Content-Type: application/json" \
  -d '{"name":"reboot"}'

# Upload firmware
curl -u acs:acs123 -X PUT "http://<SERVER-IP>:7557/files/firmware.bin" --data-binary @firmware.bin
```

---

<a id="keamanan"></a>
## 🔐 Security

- Admin login is enabled by default (`admin` / `admin123`) — **change it before exposing to the public**.
- Login is protected by rate limiting/lockout: **5 failed attempts → 15-minute lockout** (per IP + username).
- Changing the admin username/password immediately ends **all old login sessions**.
- **NBI & CWMP authentication** can be enabled/disabled separately via **Settings → NBI & CWMP Authentication**.
- Logo uploads are limited to **PNG / JPG / WebP** (max 2 MB); SVG is rejected.
- Default Connection Request credentials are `acs` / `acs123` and are managed automatically from global settings.
- For production, recommended: put an HTTPS reverse proxy (Nginx/Caddy) in front, restrict ports `15100`/`7557`/`7547` with firewall/VPN, run the service as a non-root user, and `chmod 600 /opt/rust-acs/rust-acs.db*`.

---

<a id="url-halaman-admin"></a>
## 🗺️ Admin Page URLs

| URL | Page |
| :--- | :--- |
| `/login` | Admin login |
| `/dashboard` | Dashboard |
| `/devices` | Device list (filter/search/page stored in URL query) |
| `/devices/<device-id>?tab=wan` | Device detail + active tab |
| `/faults` | Fault history |
| `/acs?tab=tasks` | ACS Engine |
| `/settings` | Settings |
| `/import` | GenieACS Import |
| `/profiles` | Vendor Profiles |

---

<div align="center">
Built with ⚡ <b>Rust + Tokio + Axum + SQLite</b> &nbsp;·&nbsp; <b>Vanilla JS/CSS</b> UI embedded in 1 binary<br>
</div>


*Created by Cyber004*
