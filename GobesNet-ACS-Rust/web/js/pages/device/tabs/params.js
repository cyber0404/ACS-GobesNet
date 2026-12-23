import { esc } from '../../../core/utils.js?v=0.3.22';
import { t } from '../../../core/i18n.js?v=0.3.22';
import { state } from '../../../core/state.js?v=0.3.22';
import { isSensitivePath } from '../context.js?v=0.3.22';

export const PARAM_PAGE_SIZE = 100;

// Konteks render terakhir disimpan di modul agar aksi filter/pager bisa
// menggambar ulang hanya tbody + pager tanpa memuat ulang halaman dan
// tanpa menaruh ribuan baris di DOM (100 baris per halaman).
let lastRender = null;


// Label manusiawi parameter: ringkasan memakai nama biasa, path
// TR-069 penuh tetap bisa dilihat admin di Rincian teknis.
const LEAF_LABELS = {
  SSID: 'Nama WiFi (SSID)', Enable: 'Aktif/nonaktif', Channel: 'Kanal WiFi',
  Standard: 'Standar WiFi', BeaconType: 'Keamanan WiFi',
  PeriodicInformInterval: 'Jeda laporan berkala modem (detik)',
  PeriodicInformEnable: 'Laporan berkala modem',
  ConnectionRequestURL: 'Alamat permintaan koneksi modem',
  Manufacturer: 'Merek modem', ModelName: 'Model modem',
  SerialNumber: 'Nomor seri modem', SoftwareVersion: 'Versi perangkat lunak',
  HardwareVersion: 'Versi perangkat keras', UpTime: 'Lama modem menyala (detik)',
  ExternalIPAddress: 'IP luar modem', MACAddress: 'Alamat MAC',
  Username: 'Username', ConnectionStatus: 'Status koneksi',
  ConnectionType: 'Mode koneksi', Name: 'Nama',
  RXPower: 'Sinyal masuk (RX)', TxPower: 'Sinyal keluar (TX)',
  Temperature: 'Suhu modem', IPAddress: 'Alamat IP',
  SubnetMask: 'Subnet mask', DNSServers: 'Server DNS',
  DHCPServerEnable: 'Server DHCP', MinAddress: 'IP awal DHCP',
  MaxAddress: 'IP akhir DHCP', LeaseTime: 'Masa sewa IP DHCP (detik)',
};
const SEGMENT_LABELS = {
  WLANConfiguration: 'WiFi', WANPPPConnection: 'Koneksi internet PPPoE',
  WANIPConnection: 'Koneksi internet IP', ManagementServer: 'Server ACS',
  DeviceInfo: 'Info modem', LANDevice: 'Jaringan lokal (LAN)',
  WANDevice: 'Jaringan internet (WAN)', LANEthernetInterfaceConfig: 'Port LAN',
  Hosts: 'Perangkat terhubung', PortMapping: 'Port forwarding',
  Time: 'Jam modem', UserInterface: 'Tampilan modem',
};
export function paramLabel(path) {
  const parts = String(path || '').split('.').filter(Boolean);
  if (!parts.length) return t('Parameter belum terbaca');
  const leaf = parts[parts.length - 1];
  const leafLabel = LEAF_LABELS[leaf]
    ? t(LEAF_LABELS[leaf])
    : leaf.replace(/([a-z0-9])([A-Z])/g, '$1 $2').replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2');
  // Konteks terdekat yang dikenal + nomor slotnya, mis. "WiFi 1".
  for (let i = parts.length - 2; i >= 0; i -= 1) {
    if (SEGMENT_LABELS[parts[i]]) {
      const slot = /^\d+$/.test(parts[i + 1] || '') ? ` ${parts[i + 1]}` : '';
      return `${t(SEGMENT_LABELS[parts[i]])}${slot} — ${leafLabel}`;
    }
  }
  return leafLabel;
}
export function paramDisplayValue(value) {
  if (value === null || value === undefined) return t('belum ada/belum terbaca');
  const text = String(value).trim();
  if (!text || /^(null|undefined|nan)$/i.test(text)) return t('belum ada/belum terbaca');
  return String(value);
}
export function paramTypeLabel(type) {
  const raw = String(type || '').trim();
  if (!raw || /^(null|undefined)$/i.test(raw)) return t('belum terbaca');
  const key = raw.toLowerCase().replace(/^xsd:/, '');
  const labels = {
    string: 'Teks', boolean: 'Pilihan aktif/nonaktif', int: 'Angka bulat',
    unsignedint: 'Angka bulat', long: 'Angka bulat', unsignedlong: 'Angka bulat',
    datetime: 'Tanggal/jam', base64: 'Data terenkode', hexbinary: 'Data heksadesimal',
  };
  return labels[key] ? t(labels[key]) : raw;
}

function filteredParams() {
  const query = (state.paramFilter || '').trim().toLowerCase();
  const params = lastRender?.params || [];
  if (!query) return params;
  return params.filter((param) => {
    if (String(param.path || '').toLowerCase().includes(query)) return true;
    if (paramLabel(param.path).toLowerCase().includes(query)) return true;
    // Nilai sensitif tidak ikut dicari: pencarian tidak boleh jadi
    // oracle untuk menebak password WLAN/akun.
    if (isSensitivePath(param.path)) return false;
    return String(param.value ?? '').toLowerCase().includes(query)
      || String(param.param_type || '').toLowerCase().includes(query);
  });
}

function paramRow(param) {
  const { editButton, secretRevealHtml } = lastRender;
  const sensitive = isSensitivePath(param.path);
  // Nilai true/false mentah tidak pernah tampil, apa pun tipe yang
  // dilaporkan modem (tipe boolean kadang tidak dikirim).
  const rawBool = String(param.value ?? '').trim().toLowerCase();
  const boolValue = ['true', 'false'].includes(rawBool)
    ? (rawBool === 'true' ? t('Aktif') : t('Nonaktif'))
    : /boolean/i.test(param.param_type || '')
      ? (rawBool === '1' ? t('Aktif') : rawBool === '0' ? t('Nonaktif') : null)
      : null;
  const emptyValue = param.value === '' || param.value == null
    || /^(null|undefined)$/i.test(String(param.value).trim());
  const valueHtml = sensitive && !emptyValue
    ? secretRevealHtml(param.path, param.value)
    : emptyValue
      ? `<span class="muted">${esc(paramDisplayValue(param.value))}</span>`
      : `<span class="mono">${esc(boolValue ?? paramDisplayValue(param.value))}</span>`;
  return `
    <tr>
      <td>${editButton(param.path, emptyValue ? '' : param.value)}</td>
      <td><strong>${esc(paramLabel(param.path))}</strong>
        <details class="advanced-box"><summary>${t('Rincian teknis')}</summary>
        <span class="mono muted wrap-anywhere">${esc(param.path || t('belum terbaca'))}</span></details></td>
      <td>${valueHtml}</td>
      <td class="muted">${esc(paramTypeLabel(param.param_type))}</td>
    </tr>`;
}

export function renderParamPageHtml() {
  const all = lastRender?.params || [];
  const filtered = filteredParams();
  const totalPages = Math.max(1, Math.ceil(filtered.length / PARAM_PAGE_SIZE));
  if (state.paramPage > totalPages) state.paramPage = totalPages;
  if (state.paramPage < 1) state.paramPage = 1;
  const start = (state.paramPage - 1) * PARAM_PAGE_SIZE;
  const pageRows = filtered.slice(start, start + PARAM_PAGE_SIZE);
  const rows = pageRows.map(paramRow).join('');
  const from = filtered.length ? start + 1 : 0;
  const to = start + pageRows.length;
  const info = state.paramFilter
    ? t('Menampilkan {from}–{to} dari {filtered} hasil filter ({total} parameter total)', {
      from, to, filtered: filtered.length, total: all.length,
    })
    : t('Menampilkan {from}–{to} dari {total} parameter', { from, to, total: all.length });
  return {
    rows: filtered.length
      ? rows
      : `<tr><td colspan="4" class="empty-state">${all.length ? t('Tidak ada parameter yang cocok dengan filter ini.') : t('Belum ada parameter terbaca. Refresh perangkat untuk menarik parameter.')}</td></tr>`,
    pager: `
      <div class="param-pager row-between gap-top">
        <span class="muted fs-115">${info}</span>
        <span class="row-wrap">
          <button type="button" class="btn btn-ghost btn-sm" data-action="param-page" data-dir="-1" ${state.paramPage <= 1 ? 'disabled title="' + t('Sudah di halaman pertama') + '"' : ''}>${t('Sebelumnya')}</button>
          <span class="muted fs-115">${t('Halaman {page} dari {totalPages}', { page: state.paramPage, totalPages })}</span>
          <button type="button" class="btn btn-ghost btn-sm" data-action="param-page" data-dir="1" ${state.paramPage >= totalPages ? 'disabled title="' + t('Sudah di halaman terakhir') + '"' : ''}>${t('Berikutnya')}</button>
        </span>
      </div>`,
  };
}

export function refreshParamPageDom() {
  const tbody = document.querySelector('#pTable tbody');
  const pager = document.querySelector('#paramPager');
  if (!tbody || !lastRender) return;
  const { rows, pager: pagerHtml } = renderParamPageHtml();
  tbody.innerHTML = rows;
  if (pager) pager.innerHTML = pagerHtml;
}

export function renderParamsTab({ device, params, editButton, secretRevealHtml }) {
  if (state.paramDeviceId !== device?.id) {
    state.paramDeviceId = device?.id || null;
    state.paramFilter = '';
    state.paramPage = 1;
  }
  lastRender = { params: params || [], editButton, secretRevealHtml };
  const { rows, pager } = renderParamPageHtml();
  return `
    <input
      id="paramFilterInput"
      class="input-search gap-bottom"
      type="search"
      placeholder="${t('Cari parameter, mis. WiFi / sinyal / PPPoE…')}"
      title="${t('Filter nama parameter TR-069...')}"
      aria-label="${t('Filter parameter')}"
      value="${esc(state.paramFilter || '')}"
      data-input="filter-params">
    <div class="table-wrap tall">
      <table id="pTable" class="fit-table param-table">
        <thead>
          <tr>
            <th>${t('Edit')}</th>
            <th>${t('Parameter')}</th>
            <th>${t('Nilai')}</th>
            <th>${t('Tipe')}</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    </div>
    <div id="paramPager">${pager}</div>`;
}
