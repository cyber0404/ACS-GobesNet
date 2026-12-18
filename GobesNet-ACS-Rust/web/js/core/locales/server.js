export const en = {
  // Server-provided API error and status messages
  'Unauthorized — silakan login terlebih dahulu': 'Unauthorized — please sign in first',
  'Terlalu banyak percobaan login yang gagal. Login dikunci sementara selama 15 menit.':
    'Too many failed login attempts. Login is temporarily locked for 15 minutes.',
  'Username atau password salah': 'Incorrect username or password',
  'Ukuran logo maksimal 2MB': 'Logo size must not exceed 2 MB',
  'Format logo tidak didukung. Gunakan PNG, JPG, atau WebP (SVG tidak diizinkan).':
    'Unsupported logo format. Use PNG, JPG, or WebP (SVG is not allowed).',
  'ID Preset wajib diisi': 'Preset ID is required',
  'Nama Provision wajib diisi': 'Provision name is required',
  'Nama Virtual Parameter wajib diisi': 'Virtual Parameter name is required',
  'Device tidak ditemukan': 'Device not found',
  'Slot WAN tujuan tidak valid': 'Invalid destination WAN slot',
  'Path port mapping tidak valid': 'Invalid port mapping path',
  'Tag kosong': 'Tag is empty',
  'URL Firmware wajib diisi': 'Firmware URL is required',
  'Host tujuan ping wajib diisi': 'Ping destination host is required',
  'Isi SSID, Security Mode, atau Password (min 8 karakter)':
    'Enter SSID, Security Mode, or Password (min. 8 characters)',
  'Fitur Ganti SuperUser Massal masih Nonaktif. Aktifkan & simpan dulu di form.':
    'Bulk SuperUser Change feature is still disabled. Enable and save it in the form first.',
  'Isi minimal Username atau Password SuperAdmin baru terlebih dahulu.':
    'Enter at least a new SuperAdmin Username or Password first.',
  'Fitur Ganti User Biasa Massal masih Nonaktif. Aktifkan & simpan dulu di form.':
    'Bulk Regular User Change feature is still disabled. Enable and save it in the form first.',
  'Isi minimal Username atau Password User Biasa baru terlebih dahulu.':
    'Enter at least a new Regular User Username or Password first.',
  'Fitur Ganti WAN Remote User Massal masih Nonaktif. Aktifkan & simpan dulu di form.':
    'Bulk WAN Remote User Change feature is still disabled. Enable and save it in the form first.',
  'Isi minimal Username atau Password WAN Remote User baru terlebih dahulu.':
    'Enter at least a new WAN Remote User Username or Password first.',
  'Fitur Ubah URL TR-069 Massal masih Nonaktif. Aktifkan & simpan dulu di form.':
    'Bulk TR-069 URL Change feature is still disabled. Enable and save it in the form first.',
  'URL TR-069 wajib diawali http:// atau https:// (contoh: http://192.168.8.8:7547/)':
    'TR-069 URL must start with http:// or https:// (example: http://192.168.8.8:7547/)',
  'Kredensial Connection Request disimpan & diantrekan ke modem':
    'Connection Request credentials saved and queued to modems',
  'Kredensial Connection Request perangkat berhasil disimpan untuk Summon':
    'Device Connection Request credentials saved for Summon',
  'ID profil vendor wajib diisi': 'Vendor profile ID is required',
  "ID profil hanya boleh berisi huruf, angka, '-' atau '_'":
    "Profile ID may only contain letters, numbers, '-' or '_'",
  'Nama profil vendor wajib diisi': 'Vendor profile name is required',
  'ID profil vendor tidak dapat diubah': 'Vendor profile ID cannot be changed',
  'Minimal satu profil vendor harus tersisa': 'At least one vendor profile must remain',
  'Gagal mengunci daftar profil vendor': 'Failed to lock vendor profile list',
  'Gagal membaca gambar logo': 'Failed to read logo image',
  'Dimensi logo tidak valid': 'Invalid logo dimensions',
  'Browser tidak mendukung pemrosesan logo': 'Browser does not support logo processing',
  'Gagal mengompres logo': 'Failed to compress logo',
  'Skipped: tidak ada parameter yang bisa dikirim': 'Skipped: no parameters can be sent',
  'Skipped: subtree opsional tidak didukung model ONT ini':
    'Skipped: optional subtree is not supported by this ONT model',
  'ConnectionRequestURL kosong pada perangkat ini': 'ConnectionRequestURL is empty for this device',
  'ONU sedang cooldown Connection Request (HTTP 401 tanpa WWW-Authenticate) — tunggu 30–60 detik lalu coba lagi':
    'ONU is in Connection Request cooldown (HTTP 401 without WWW-Authenticate) — wait 30–60 seconds and try again',
  'ONU menolak auth Summon (HTTP 401) — isi Connection Request Username/Password asli ONT di Tab INFO (tanpa \'Push ke Modem\' jika pakai password bawaan ONT)':
    'ONU rejected Summon auth (HTTP 401) — fill in the ONT\'s original Connection Request Username/Password in the INFO tab (without \'Push to Modem\' if using the ONT default password)',
};

export const patterns = [
  [/^Berhasil antrekan ganti SuperUser ke (\d+) ONT \((\d+) Summon berjalan di background\)$/,
    'Queued SuperUser change to $1 ONTs ($2 summons running in background)'],
  [/^Berhasil antrekan ganti User Biasa ke (\d+) ONT \((\d+) Summon berjalan di background\)$/,
    'Queued Regular User change to $1 ONTs ($2 summons running in background)'],
  [/^Berhasil antrekan ganti WAN Remote User ke (\d+) ONT \((\d+) Summon berjalan di background\)$/,
    'Queued WAN Remote User change to $1 ONTs ($2 summons running in background)'],
  [/^Interval (\d+) detik diantrekan ke (\d+) ONT \((\d+) Summon di background\)$/,
    'Interval of $1 seconds queued to $2 ONTs ($3 summons in background)'],
  [/^URL TR-069 \((.*)\) diantrekan ke (\d+) ONT \((\d+) Summon di background\)$/,
    'TR-069 URL ($1) queued to $2 ONTs ($3 summons in background)'],
  [/^Autentikasi (.+) aktif: username dan password wajib diisi\.$/,
    '$1 authentication is enabled: username and password are required.'],
  [/^IP tujuan internal wajib diisi$/, 'Internal destination IP is required'],
  [/^Port harus di rentang 1–65535$/, 'Port must be in the range 1–65535'],
  [/^ID profil vendor '(.+)' sudah dipakai$/, "Vendor profile ID '$1' is already in use"],
  [/^Profil vendor '(.+)' tidak ditemukan$/, "Vendor profile '$1' not found"],
  [/^Gagal menyimpan profil vendor ke database: (.*)$/, 'Failed to save vendor profile to database: $1'],
  [/^Gagal serialisasi profil vendor: (.*)$/, 'Failed to serialize vendor profile: $1'],
  [/^Gagal akses GenieACS NBI \((.*)\): (.*)$/, 'Failed to access GenieACS NBI ($1): $2'],
  [/^Gagal parse JSON GenieACS: (.*)$/, 'Failed to parse GenieACS JSON: $1'],
  [/^Terlalu banyak percobaan login\. Coba lagi dalam (\d+) menit\.$/,
    'Too many login attempts. Try again in $1 minutes.'],
  [/^Skipped: parameter dikenal tidak didukung model ONT ini \((.*)\)$/,
    'Skipped: known parameters are not supported by this ONT model ($1)'],
  [/^Applied \(status=(\d+)\) — (\d+) parameter dilewati karena tidak didukung: (.*)$/,
    'Applied (status=$1) — $2 parameters skipped because they are unsupported: $3'],
  [/^Gagal konek ke ONU \((.*)\): (.*)$/, 'Failed to connect to ONU ($1): $2'],
  [/^Summon gagal \(HTTP (\d+)\)$/, 'Summon failed (HTTP $1)'],
];
