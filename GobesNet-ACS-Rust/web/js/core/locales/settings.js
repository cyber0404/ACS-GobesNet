export const en = {
  // Panel users: username/password are for login; name/title are identity.
  'Username (untuk login)': 'Username (for login)',
  'Nama orang': 'Person name',
  'Jabatan': 'Job title',
  'Hak akses': 'Access level',
  'Hanya lihat': 'View only',
  'Admin utama — tidak bisa dihapus': 'Main admin — cannot be deleted',
  'Username dan password dipakai untuk login. Nama orang dan jabatan hanya keterangan siapa pemilik akun, tidak dipakai login. Admin utama dari Identitas selalu paling atas dan tidak bisa dihapus.':
    'Username and password are used to log in. Person name and job title only describe who owns the account; they are not used to log in. The main admin from Identity is always at the top and cannot be deleted.',
  '3-32 karakter: huruf, angka, titik, garis bawah, strip.': '3-32 characters: letters, numbers, dot, underscore, dash.',
  'Pengguna baru minimal 8 karakter. Saat edit, kosongkan bila password tidak diganti.':
    'New users need at least 8 characters. When editing, leave empty to keep the current password.',
  'Nama asli pemilik akun, bukan untuk login.': 'The account owner’s real name, not used to log in.',
  'Tulis bebas, contoh: Owner, NOC, Teknisi Lapangan.': 'Free text, e.g. Owner, NOC, Field Technician.',
  'Nonaktif = akun tidak bisa login, data tetap tersimpan.': 'Inactive = the account cannot log in; its data is kept.',
  'Admin: semua pengaturan termasuk pengguna. Teknisi: lihat detail, ganti password WiFi, summon/refresh, reboot, catatan/ODP, polling OLT. Hanya lihat: hanya melihat, tidak mengubah apa pun.':
    'Admin: all settings including users. Technician: view details, change WiFi password, summon/refresh, reboot, notes/ODP, OLT polling. View only: can only look, cannot change anything.',
  'Simpan pengguna': 'Save user',
  'Belum ada pengguna tambahan. Isi form di atas lalu klik Simpan pengguna untuk menambah.':
    'No additional users yet. Fill in the form above and click Save user to add one.',
  'Pengguna tersimpan': 'User saved',
  'Gagal menyimpan pengguna': 'Failed to save user',
  'Gagal menyimpan pengguna: {error}': 'Failed to save user: {error}',
  'Mengedit {username}. Password dikosongkan = password lama dipertahankan.':
    'Editing {username}. Empty password = keep the current password.',
  'username {username} ({name}{title})': 'username {username} ({name}{title})',
  'username {username}': 'username {username}',
  'Hapus pengguna {who}? Akun ini langsung tidak bisa login lagi.':
    'Delete user {who}? This account will immediately be unable to log in.',
  'Pengguna {who} dihapus': 'User {who} deleted',
  'Gagal menghapus pengguna {who}': 'Failed to delete user {who}',
  'Gagal menghapus pengguna {who}: {error}': 'Failed to delete user {who}: {error}',
  // Settings modules
  'Operasional': 'Operations',
  'Refresh, interval & redaman': 'Refresh, intervals & optical power',
  'Identitas': 'Identity',
  'Brand, logo & login admin': 'Brand, logo & admin login',
  'Keamanan': 'Security',
  'Autentikasi NBI & CWMP': 'NBI & CWMP authentication',
  'Massal': 'Bulk',
  'URL ACS & akun ONT': 'ACS URL & ONT accounts',
  'Vendor': 'Vendor',
  'Profil perangkat': 'Device profiles',
  'Konfigurasi': 'Configuration',
  'Kelola operasional ACS, identitas panel, keamanan endpoint, dan aksi massal perangkat.':
    'Manage ACS operations, panel identity, endpoint security, and bulk device actions.',
  'Refresh aktif': 'Refresh on',
  'Refresh off': 'Refresh off',
  'Login admin wajib': 'Admin login required',
  'Login admin off': 'Admin login off',
  'NBI auth': 'NBI auth',
  'NBI open': 'NBI open',
  'CWMP auth': 'CWMP auth',
  'CWMP open': 'CWMP open',
  'Kategori konfigurasi': 'Configuration categories',

  // Auto-refresh section
  '<strong>WAN & optik</strong> (RX/TX, suhu, PPPoE, IP)':
    '<strong>WAN & optical</strong> (RX/TX, temperature, PPPoE, IP)',
  '<strong>WiFi / WLAN</strong> (SSID, security, client WiFi)':
    '<strong>WiFi / WLAN</strong> (SSID, security, WiFi clients)',
  '<strong>LAN & port Ethernet</strong> (DHCP, LAN 1-4)':
    '<strong>LAN & Ethernet ports</strong> (DHCP, LAN 1-4)',
  '<strong>Host / client LAN</strong> (daftar perangkat)':
    '<strong>LAN hosts / clients</strong> (device list)',
  '<strong>Device info</strong> (uptime, firmware, CPU/mem)':
    '<strong>Device info</strong> (uptime, firmware, CPU/mem)',
  '<strong>Akun web GUI</strong> (auto-skip jika tidak ada)':
    '<strong>Web GUI accounts</strong> (auto-skip if none)',
  '1m': '1m',
  '3m': '3m',
  '5m': '5m',
  '10m': '10m',
  'Refresh otomatis & periodic Inform': 'Automatic refresh & periodic Inform',
  'Atur data yang ditarik setiap perangkat mengirim Inform berkala.':
    'Choose which data is fetched each time a device sends a periodic Inform.',
  'Auto-refresh aktif': 'Auto-refresh enabled',
  'Auto-refresh nonaktif': 'Auto-refresh disabled',
  'Status auto-refresh saat Inform': 'Auto-refresh status on Inform',
  'Aktif (tarik data otomatis)': 'Enabled (pull data automatically)',
  'Nonaktif (hanya manual refresh)': 'Disabled (manual refresh only)',
  'Default Periodic Inform Interval (detik)': 'Default Periodic Inform Interval (seconds)',
  'Data yang di-refresh otomatis': 'Data refreshed automatically',
  '<strong>Auto-sync ConnectionRequest</strong> (timpa modem ke kredensial di bawah saat Inform)':
    '<strong>Auto-sync ConnectionRequest</strong> (overwrite modem with credentials below on Inform)',
  '<strong>Auto-set NTP</strong>': '<strong>Auto-set NTP</strong>',
  'Kredensial Connection Request global': 'Global Connection Request credentials',
  'Connection Request Username': 'Connection Request Username',
  'Connection Request Password': 'Connection Request Password',
  'Jika modem sudah memiliki kredensial Connection Request sendiri, isi di sini lalu hapus centang auto-sync agar pengaturan modem tidak ditimpa.':
    'If a modem already has its own Connection Request credentials, enter them here and uncheck auto-sync so the modem settings are not overwritten.',
  'Simpan pengaturan auto-refresh': 'Save auto-refresh settings',
  'Terapkan interval ke ONT online': 'Apply interval to online ONTs',
  'Terapkan ke semua ONT': 'Apply to all ONTs',

  // Branding section
  'Identitas aplikasi': 'Application identity',
  'Nama dan subjudul yang tampil di panel.': 'Name and subtitle shown in the panel.',
  'Nama brand': 'Brand name',
  'Subjudul brand': 'Brand subtitle',
  'Panel pengelola modem pelanggan': 'Customer modem management panel',
  'Nama dan subjudul ini tampil di sidebar dan halaman masuk. Bila subjudul hanya mengulang nama brand, dipakai subjudul bawaan.':
    'This name and subtitle appear in the sidebar and on the sign-in page. If the subtitle only repeats the brand name, the default subtitle is used instead.',
  'Simpan branding': 'Save branding',
  'Logo & akses admin': 'Logo & admin access',
  'Ganti logo panel (PNG/JPG/WebP) dan atur kredensial login.':
    'Change the panel logo (PNG/JPG/WebP) and configure login credentials.',
  'Logo panel': 'Panel logo',
  'Upload logo custom': 'Upload custom logo',
  'Upload': 'Upload',
  'Reset': 'Reset',
  'Hanya PNG, JPG, atau WebP maksimal 2MB. Logo otomatis diperkecil & dikompres (maks 256×256 px). SVG tidak diizinkan.':
    'PNG, JPG, or WebP only, max 2 MB. Logo is automatically resized & compressed (max 256×256 px). SVG is not allowed.',
  'Login admin': 'Admin login',
  'Wajib login admin': 'Require admin login',
  'Aktif': 'Active',
  'Nonaktif': 'Inactive',
  'Username admin': 'Admin username',
  'Password admin': 'Admin password',
  'Mengganti username/password admin akan mengakhiri semua sesi login lama.':
    'Changing the admin username/password will end all existing login sessions.',
  'Simpan pengaturan': 'Save settings',

  // Bulk account section
  'Hanya ONT online (< 10 menit)': 'Online ONTs only (< 10 minutes)',
  'Semua ONT terdaftar (online + offline)': 'All registered ONTs (online + offline)',
  'Khusus vendor: {name}': 'Vendor only: {name}',
  'SuperAdmin': 'SuperAdmin',
  'User Biasa': 'Regular User',
  'WAN Remote User': 'WAN Remote User',
  'Remote access modem via WAN (Tenda)': 'Remote access to modem via WAN (Tenda)',
  'Akun admin penuh web GUI ONT': 'Full ONT web GUI admin account',
  'Akun pengguna biasa web GUI ONT': 'Regular ONT web GUI user account',
  'Status fitur': 'Feature status',
  'Nonaktif (terkunci aman)': 'Disabled (safely locked)',
  'Aktif - siap dijalankan': 'Enabled - ready to run',
  'Target perangkat ONU': 'Target ONU devices',
  'Username {role} baru (opsional)': 'New {role} username (optional)',
  'Kosongkan jika hanya ubah password': 'Leave blank to only change the password',
  'Password {role} baru': 'New {role} password',
  'Masukkan password {role} baru': 'Enter new {role} password',
  '<strong>Auto-terapkan saat ONT baru / reboot</strong> (BOOTSTRAP/BOOT)':
    '<strong>Auto-apply on new ONT / reboot</strong> (BOOTSTRAP/BOOT)',
  'Langsung <strong>Summon</strong> ONT online di background':
    'Immediately <strong>Summon</strong> online ONTs in the background',
  'Simpan': 'Save',
  'Jalankan massal': 'Run bulk',
  'Ganti akun login ONT massal': 'Bulk change ONT login accounts',
  'Pilih SuperAdmin atau User Biasa, lalu ubah username/password massal. Path TR-069 dideteksi otomatis untuk ZTE, Huawei, FiberHome, CIOT/ZICG, dan Nokia.':
    'Choose SuperAdmin or Regular User, then change usernames/passwords in bulk. TR-069 paths are detected automatically for ZTE, Huawei, FiberHome, CIOT/ZICG, and Nokia.',
  'Pilih SuperAdmin, User Biasa, atau WAN Remote User, lalu ubah username/password massal. Path TR-069 dideteksi otomatis untuk ZTE, Huawei, FiberHome, CIOT/ZICG, Tenda/TDTC, dan Nokia.':
    'Choose SuperAdmin, Regular User, or WAN Remote User, then change usernames/passwords in bulk. TR-069 paths are detected automatically for ZTE, Huawei, FiberHome, CIOT/ZICG, Tenda/TDTC, and Nokia.',
  '2 role': '2 roles',
  '3 role': '3 roles',
  'Jenis akun yang diubah': 'Account type to change',
  'Admin penuh ONT': 'Full ONT admin',
  'Akun pengguna ONT': 'ONT user account',

  // Bulk ACS section
  'Semua ONT terdaftar': 'All registered ONTs',
  'Ubah URL ACS massal': 'Bulk ACS URL change',
  'Ganti ManagementServer.URL (contoh <code>http://192.168.8.8:7547/</code>) ke banyak ONU sekaligus tanpa script provision.':
    'Change ManagementServer.URL (example <code>http://192.168.8.8:7547/</code>) on many ONUs at once without a provisioning script.',
  'Status fitur ubah URL': 'URL change feature status',
  'URL ACS baru': 'New ACS URL',
  'ACS username / password (opsional)': 'ACS username / password (optional)',
  'Username': 'Username',
  'Password': 'Password',
  '<strong>Auto-terapkan saat ONT Inform</strong> (jika URL masih berbeda)':
    '<strong>Auto-apply on ONT Inform</strong> (if the URL is still different)',
  'Langsung <strong>Summon</strong> di background':
    'Immediately <strong>Summon</strong> in the background',
  'Jalankan perubahan massal': 'Run bulk change',

  // Optical thresholds section
  'Ambang redaman optik': 'Optical power thresholds',
  'Atur batas kategori sinyal RX untuk panel Sebaran redaman optik di dashboard, filter redaman kritis, dan klasifikasi RX di detail perangkat.':
    'Set RX signal category thresholds for the Optical power distribution panel on the dashboard, the critical power filter, and RX classification in device details.',
  'dBm': 'dBm',
  'Batas Optimal (lebih baik dari)': 'Optimal limit (better than)',
  'Contoh: -20. Nilai RX > batas ini dihitung Optimal.':
    'Example: -20. RX values > this limit are classified as Optimal.',
  'Batas Baik (lebih baik dari)': 'Good limit (better than)',
  'Contoh: -24. Nilai antara batas optimal dan batas ini dihitung Baik.':
    'Example: -24. Values between the optimal limit and this limit are classified as Good.',
  'Ambang Kritis (≤)': 'Critical threshold (≤)',
  'Contoh: -27. Nilai RX ≤ ambang ini dihitung Kritis.':
    'Example: -27. RX values ≤ this threshold are classified as Critical.',
  'Urutan harus: Optimal > Baik > Kritis, misalnya -20 > -24 > -27.':
    'Order must be: Optimal > Good > Critical, for example -20 > -24 > -27.',
  'Simpan ambang redaman': 'Save power thresholds',

  // Security auth section
  'Atur apakah endpoint GenieACS NBI (<code>:7557</code>) dan CWMP/TR-069 (<code>:7547</code>) wajib memakai Basic Auth atau boleh diakses tanpa autentikasi.':
    'Choose whether the GenieACS NBI (<code>:7557</code>) and CWMP/TR-069 (<code>:7547</code>) endpoints require Basic Auth or may be accessed without authentication.',
  'GenieACS NBI API (:7557)': 'GenieACS NBI API (:7557)',
  'Basic Auth': 'Basic Auth',
  'Tanpa auth': 'No auth',
  'Mode autentikasi NBI': 'NBI authentication mode',
  'Tanpa autentikasi': 'No authentication',
  'Wajib Basic Auth': 'Require Basic Auth',
  'NBI Username': 'NBI Username',
  'NBI Password': 'NBI Password',
  'Jika aktif, semua request ke port NBI wajib header <code>Authorization: Basic</code>. Samakan kredensial di aplikasi/klien NBI eksternal.':
    'When enabled, all requests to the NBI port require an <code>Authorization: Basic</code> header. Use the same credentials in external NBI apps/clients.',
  'CWMP / TR-069 (:7547)': 'CWMP / TR-069 (:7547)',
  'Mode autentikasi CWMP': 'CWMP authentication mode',
  'CWMP Username': 'CWMP Username',
  'CWMP Password': 'CWMP Password',
  'Jika aktif, ONT wajib mengirim Basic Auth saat mengakses ACS URL. Sesuaikan kredensial ACS di ONT setelah mengubah pengaturan ini.':
    'When enabled, the ONT must send Basic Auth when accessing the ACS URL. Update the ACS credentials on the ONT after changing this setting.',
  'Simpan pengaturan autentikasi': 'Save authentication settings',

  // Vendor profiles section
  'Edit vendor': 'Edit vendor',
  'Edit vendor {name}': 'Edit vendor {name}',
  'Hapus vendor': 'Delete vendor',
  'Hapus vendor {name}': 'Delete vendor {name}',
  '{count} pola cocok': '{count} matching patterns',
  '{count} path RX': '{count} RX paths',
  '{count} path VLAN': '{count} VLAN paths',
  'Profil vendor terpasang': 'Installed vendor profiles',
  '{count} profil siap dipakai untuk parsing parameter dan path TR-069 perangkat. Perubahan disimpan di database.':
    '{count} profiles ready to use for parsing device parameters and TR-069 paths. Changes are saved to the database.',
  '{count} profil': '{count} profiles',
  'Tambah vendor': 'Add vendor',
  'Belum ada profil vendor terpasang.': 'No vendor profiles installed yet.',
  '1 menit': '1 minute',
  '3 menit': '3 minutes',
  '5 menit': '5 minutes',
  '10 menit': '10 minutes',
  'Cek ulang otomatis & laporan berkala modem': 'Automatic recheck & modem periodic reports',
  'Atur data yang ditarik setiap modem melapor berkala ke ACS.': 'Choose data pulled each time a modem reports periodically to the ACS.',
  'Cek ulang otomatis aktif': 'Automatic recheck active',
  'Cek ulang otomatis nonaktif': 'Automatic recheck inactive',
  'Status cek ulang otomatis saat modem melapor': 'Automatic recheck status when a modem reports',
  'Jeda laporan berkala modem (detik)': 'Modem periodic report interval (seconds)',
  'Modem melapor tiap {n} detik. Template laporan berkala di menu ACS mengikuti angka ini.': 'Modems report every {n} seconds. The periodic-report template in the ACS menu follows this value.',
  'Nilai tersimpan kosong/tidak valid, jadi ditampilkan bawaan 60 detik. Klik Simpan untuk menetapkannya; template ACS memakai 60 detik sampai tersimpan.': 'The saved value is empty/invalid, so the 60-second default is shown. Click Save to set it; ACS templates use 60 seconds until saved.',
  'Simpan pengaturan cek ulang otomatis': 'Save automatic recheck settings',
  'Terapkan jeda laporan ke modem online': 'Apply report interval to online modems',
  'Terapkan ke semua modem': 'Apply to all modems',
  'Rilis GitHub dibuat dari tag versi, contoh v0.3.24.': 'GitHub releases are made from a version tag, for example v0.3.24.',
};
