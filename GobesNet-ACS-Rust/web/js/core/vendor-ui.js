import { t } from './i18n.js?v=0.3.26';

const VENDOR_LIST_FIELDS = [
  // Pencocokan perangkat
  ['match_manufacturers', 'Match manufacturer', 'ZTE, Huawei'],
  ['match_models', 'Match model', 'F460, HG8245'],
  ['match_ouis', 'Match OUI', 'F4B5AA, 00259E'],

  // Optik
  ['rx_power_paths', 'RX power paths', ''],
  ['tx_power_paths', 'TX power paths', ''],
  ['temperature_paths', 'Temperature paths', ''],
  ['pon_mode_paths', 'PON mode paths', ''],

  // WiFi & PPPoE
  ['wlan_ssid_paths', 'WLAN SSID paths', ''],
  ['wlan_password_paths', 'WLAN password paths', ''],
  ['wlan_standard_paths', 'WLAN standard paths', ''],
  ['associated_mac_paths', 'Client MAC paths', ''],
  ['associated_ip_paths', 'Client IP paths', ''],
  ['associated_name_paths', 'Client name paths', ''],
  ['associated_rssi_paths', 'Client RSSI paths', ''],
  ['associated_snr_paths', 'Client SNR paths', ''],
  ['associated_noise_paths', 'Client noise paths', ''],
  ['associated_radio_paths', 'Client band/radio paths', ''],
  ['associated_mode_paths', 'Client mode paths', ''],
  ['associated_rate_paths', 'Client rate paths', ''],
  ['associated_auth_paths', 'Client auth state paths', ''],
  ['pppoe_user_paths', 'PPPoE username paths', ''],
  ['pppoe_pass_paths', 'PPPoE password paths', ''],
  ['pppoe_ip_paths', 'PPPoE IP paths', ''],

  // Jaringan & sistem
  ['vlan_paths', 'VLAN paths', ''],
  ['active_devices_paths', 'Active devices paths', ''],
  ['uptime_paths', 'Uptime paths', ''],
  ['super_admin_user_paths', 'SuperAdmin username paths', ''],
  ['super_admin_pass_paths', 'SuperAdmin password paths', ''],
];

const VENDOR_FORM_GROUPS = [
  [t('Pencocokan perangkat'), ['match_manufacturers', 'match_models', 'match_ouis']],
  [t('Path optik'), ['rx_power_paths', 'tx_power_paths', 'temperature_paths', 'pon_mode_paths']],
  [
    t('WiFi & PPPoE'),
    [
      'wlan_ssid_paths',
      'wlan_password_paths',
      'pppoe_user_paths',
      'pppoe_pass_paths',
      'pppoe_ip_paths',
    ],
  ],
  [
    t('WiFi client (AssociatedDevice)'),
    [
      'wlan_standard_paths',
      'associated_mac_paths',
      'associated_ip_paths',
      'associated_name_paths',
      'associated_rssi_paths',
      'associated_snr_paths',
      'associated_noise_paths',
      'associated_radio_paths',
      'associated_mode_paths',
      'associated_rate_paths',
      'associated_auth_paths',
    ],
  ],
  [
    t('Jaringan & sistem'),
    [
      'vlan_paths',
      'active_devices_paths',
      'uptime_paths',
      'super_admin_user_paths',
      'super_admin_pass_paths',
    ],
  ],
];

const LIST_FIELD_MAP = new Map(VENDOR_LIST_FIELDS.map(([key, label, placeholder]) => [
  key,
  { label, placeholder },
]));

let cachedProfiles = [];

export function setVendorProfilesCache(profiles) {
  cachedProfiles = Array.isArray(profiles) ? profiles : [];
}

export function findVendorProfile(id) {
  return cachedProfiles.find((profile) => profile.id === id) || null;
}

function renderVendorListField(key) {
  const field = LIST_FIELD_MAP.get(key);
  if (!field) return '';
  const isAssociated = key.startsWith('associated_') || key === 'wlan_standard_paths';
  return `
    <div class="field">
      <label for="vf_${key}">${field.label}</label>
      <textarea
        id="vf_${key}"
        class="vendor-mono"
        data-vendor-field="${key}"
        rows="2"
        spellcheck="false"
        placeholder="${field.placeholder || t('Satu path per baris')}"></textarea>
      ${isAssociated ? `<p class="field-hint">${t('Boleh path TR-069 lengkap atau nama leaf saja. Kosongkan untuk memakai mapping bawaan.')}</p>` : ''}
    </div>`;
}

export function renderVendorDialog() {
  return `
    <dialog class="tag-dialog vendor-dialog" id="vendorDialog" aria-labelledby="vendorDialogTitle">
      <div class="tag-dialog-card vendor-dialog-card">
        <div class="tag-dialog-head">
          <div>
            <h3 id="vendorDialogTitle">${t('Tambah profil vendor')}</h3>
            <p class="field-hint" id="vendorDialogHint">${t('Satu baris satu nilai/path; koma juga bisa dipakai sebagai pemisah.')}</p>
          </div>
          <button type="button" class="tag-dialog-close" data-action="close-vendor-dialog" aria-label="${t('Tutup dialog')}">
            <svg class="icon icon-sm" viewBox="0 0 24 24" aria-hidden="true"><line x1="6" y1="6" x2="18" y2="18"/><line x1="18" y1="6" x2="6" y2="18"/></svg>
          </button>
        </div>

        <div class="vendor-dialog-scroll">
          <div class="form-grid vendor-basic-grid">
            <div class="field">
              <label for="vf_id">${t('ID profil')}</label>
              <input id="vf_id" data-vendor-field="id" autocomplete="off" spellcheck="false" placeholder="${t('contoh: vendor-baru')}">
              <p class="field-hint">${t('Huruf, angka, \'-\' atau \'_\'. ID tidak dapat diubah saat edit.')}</p>
            </div>
            <div class="field">
              <label for="vf_name">${t('Nama profil')}</label>
              <input id="vf_name" data-vendor-field="name" autocomplete="off" placeholder="${t('contoh: Vendor ONT')}">
            </div>
          </div>

          ${VENDOR_FORM_GROUPS.map(([title, keys]) => `
            <div class="vendor-form-group">
              <h4>${title}</h4>
              <div class="vendor-fields-grid">
                ${keys.map(renderVendorListField).join('')}
              </div>
            </div>`).join('')}
        </div>

        <div class="form-error" id="vendorDialogError" role="alert"></div>
        <div class="tag-dialog-actions">
          <button type="button" class="btn btn-ghost btn-sm" data-action="close-vendor-dialog">${t('Batal')}</button>
          <button type="button" class="btn btn-sm" id="vendorDialogSave" data-action="save-vendor-profile">${t('Simpan profil')}</button>
        </div>
      </div>
    </dialog>`;
}

export function populateVendorDialog(profile) {
  const editing = Boolean(profile);
  const title = document.getElementById('vendorDialogTitle');
  const hint = document.getElementById('vendorDialogHint');
  const idInput = document.getElementById('vf_id');
  const nameInput = document.getElementById('vf_name');
  const errorEl = document.getElementById('vendorDialogError');
  const saveBtn = document.getElementById('vendorDialogSave');

  if (title) title.textContent = editing ? t('Edit profil vendor') : t('Tambah profil vendor');
  if (hint) {
    hint.textContent = editing
      ? t('Perbarui pencocokan perangkat atau path TR-069. ID profil dikunci.')
      : t('Satu baris satu nilai/path; koma juga bisa dipakai sebagai pemisah.');
  }
  if (idInput) {
    idInput.value = profile?.id || '';
    idInput.readOnly = editing;
  }
  if (nameInput) nameInput.value = profile?.name || '';
  if (errorEl) errorEl.textContent = '';
  if (saveBtn) saveBtn.textContent = editing ? t('Simpan perubahan') : t('Simpan profil');

  for (const [key] of VENDOR_LIST_FIELDS) {
    const textarea = document.querySelector(`[data-vendor-field="${key}"]`);
    if (textarea) textarea.value = Array.isArray(profile?.[key]) ? profile[key].join('\n') : '';
  }
}

export function readVendorDialog() {
  const profile = {
    id: document.getElementById('vf_id')?.value.trim() || '',
    name: document.getElementById('vf_name')?.value.trim() || '',
  };

  for (const [key] of VENDOR_LIST_FIELDS) {
    const raw = document.querySelector(`[data-vendor-field="${key}"]`)?.value || '';
    profile[key] = raw
      .split(/[\r\n,]+/)
      .map((item) => item.trim())
      .filter(Boolean);
  }
  return profile;
}
