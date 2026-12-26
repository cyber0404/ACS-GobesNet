import { esc, taskStatusLabel } from '../../../core/utils.js?v=0.3.36';
import { icon } from '../../../core/icons.js?v=0.3.36';
import { t } from '../../../core/i18n.js?v=0.3.36';
import {
  collectPortMappings,
  collectWanSlots,
  isPortMappingEnabled,
  pickLeaf,
} from '../derive.js?v=0.3.36';

const WAN_SLOTS = [1, 2, 3, 4];
const WLAN_SLOTS = [1, 2, 3, 4, 5, 6, 7, 8];


// Tampilan Internet memakai bahasa biasa; path TR-069 penuh hanya
// di Rincian teknis (admin tetap bisa melihat/mengeditnya).
export function wanSlotLabel(base) {
  const text = String(base || '');
  const m = text.match(/WANConnectionDevice\.(\d+)\.WAN(PPP|IP)Connection\.(\d+)/);
  if (m) {
    return m[2] === 'PPP'
      ? t('Koneksi internet PPPoE {n} (slot WAN {slot})', { n: m[3], slot: m[1] })
      : t('Koneksi internet IP {n} (slot WAN {slot})', { n: m[3], slot: m[1] });
  }
  const leaf = text.split('.').filter(Boolean).pop();
  return leaf ? t('Koneksi WAN {name}', { name: leaf }) : t('Koneksi WAN belum terbaca');
}
export function wanStatusLabel(status) {
  const raw = String(status ?? '').trim();
  if (!raw || /^(null|undefined|-)$/i.test(raw)) return t('belum terbaca');
  const labels = {
    connected: 'Terhubung', disconnected: 'Terputus',
    connecting: 'Sedang menghubungkan', authenticating: 'Sedang login PPPoE',
    unconfigured: 'Belum diatur', error: 'Gagal terhubung',
  };
  return labels[raw.toLowerCase()] ? t(labels[raw.toLowerCase()]) : raw;
}
export function wanDisplayValue(value) {
  if (value === null || value === undefined) return t('belum terbaca');
  const text = String(value).trim();
  if (!text || /^(null|undefined|nan|-)$/i.test(text)) return t('belum terbaca');
  return String(value);
}
function cleanWanValue(value) {
  return wanDisplayValue(value) === t('belum terbaca') && String(value ?? '').trim() !== t('belum terbaca')
    ? '' : value;
}
// editCell menampilkan '-'/'null' untuk kosong: rapikan tampilannya
// saja, tombol edit + nilai aslinya tidak diubah.
function humanEditCell(html) {
  return String(html)
    .replace('<span class="mono">-</span>', `<span class="muted">${t('belum terbaca')}</span>`)
    .replace('<span class="mono">null</span>', `<span class="muted">${t('belum terbaca')}</span>`)
    .replace('<span class="mono">undefined</span>', `<span class="muted">${t('belum terbaca')}</span>`);
}
function wanModeLabel(value) {
  const labels = {
    IP_Routed: 'Internet routed (PPPoE)', PPPoE_Routed: 'Internet routed PPPoE (FiberHome)',
    PPPoE_Bridged: 'Bridge PPPoE', IP_Bridged: 'Bridge IP',
  };
  return labels[String(value || '').trim()] ? t(labels[String(value).trim()]) : null;
}
function wanServiceLabel(value) {
  const raw = String(value || '').trim();
  if (!raw) return null;
  return raw.split(',').map((part) => {
    const key = part.trim().toUpperCase();
    if (key === 'INTERNET') return t('Internet');
    if (key === 'TR069') return t('ACS/TR-069');
    if (key === 'VOIP') return t('Telepon (VoIP)');
    if (key === 'OTHER') return t('Lainnya');
    return part.trim();
  }).join(', ');
}
// Daftar port terikat: path LAN/WLAN jadi "LAN 1, WiFi (SSID) 2".
export function wanBindLabel(value) {
  const raw = String(value ?? '').trim();
  if (!raw || /^(null|undefined)$/i.test(raw)) return t('belum terbaca');
  return raw.split(',').map((part) => {
    const text = part.trim();
    const lan = text.match(/LANEthernetInterfaceConfig\.(\d+)/);
    if (lan) return `LAN ${lan[1]}`;
    const wlan = text.match(/WLANConfiguration\.(\d+)/);
    if (wlan) return t('WiFi (SSID) {n}', { n: wlan[1] });
    return text.split('.').filter(Boolean).slice(-2).join(' ') || text;
  }).join(', ');
}

export function renderWanTab({ device, params, editCell, tasks = [] }) {
  const wans = collectWanSlots(params);
  const portMappings = collectPortMappings(params);

  const wanService = (wan) => {
    for (const key of ['X_CMCC_ServiceList', 'X_ZTE-COM_ServiceList', 'X_HW_SERVICELIST', 'X_FH_ServiceList', 'X_CT-COM_ServiceList', 'Name']) {
      if (wan.leaves[key]) return String(wan.leaves[key]);
    }
    return '';
  };
  const wanRank = (wan) => {
    const svc = wanService(wan).toUpperCase();
    const ip = wan.leaves.ExternalIPAddress || '';
    const status = (wan.leaves.ConnectionStatus || '').toLowerCase();
    let score = 0;
    if (svc.includes('INTERNET')) score += 8;
    if (svc.includes('TR069') && !svc.includes('INTERNET')) score -= 6;
    if (wan.kind === 'WANPPPConnection') score += 4;
    if (status === 'connected') score += 2;
    if (ip && ip !== '0.0.0.0') score += 1;
    return score;
  };
  const sortedWans = [...wans].sort((a, b) => wanRank(b) - wanRank(a) || a.base.localeCompare(b.base));

  const bindCheckboxes = [
    ...WAN_SLOTS.map((n) => `
      <label class="checkbox-row">
        <input type="checkbox" class="aw-bind" value="InternetGatewayDevice.LANDevice.1.LANEthernetInterfaceConfig.${n}">
        LAN ${n}
      </label>`),
    ...WLAN_SLOTS.map((n) => `
      <label class="checkbox-row">
        <input type="checkbox" class="aw-bind" value="InternetGatewayDevice.LANDevice.1.WLANConfiguration.${n}">
        SSID ${n}
      </label>`),
  ].join('');

  const rows = wans.map((wan) => {
    const [svcKey, svcValue] = pickLeaf(wan, [
      'X_CMCC_ServiceList', 'X_ZTE-COM_ServiceList', 'X_HW_SERVICELIST',
      'X_FH_ServiceList', 'X_CT-COM_ServiceList', 'Name',
    ]);
    const [vlanKey, vlanValue] = pickLeaf(wan, [
      'X_CMCC_VLANIDMark', 'X_ZTE-COM_VLANID', 'X_ZTE-COM_VlanID', 'X_HW_VLAN',
      'X_FH_VLAN', 'X_CT-COM_VlanID', 'X_ALU_COM_VlanID', 'VLANID',
    ]);
    const [dhcpKey, dhcpValue] = pickLeaf(wan, [
      'X_CT-COM_LanInterface-DHCPEnable', 'X_ZTE-COM_LanInterface-DHCPEnable',
      'X_CMCC_LanInterface-DHCPEnable', 'X_HW_DHCPEnable', 'X_FH_DHCPEnable',
    ]);
    const [bindKey, bindValue] = pickLeaf(wan, [
      'X_CMCC_LanInterface', 'X_ZTE-COM_LanInterface', 'X_HW_LanInterface',
      'X_FH_LanInterface', 'X_CT-COM_LanInterface',
    ]);

    const status = wanStatusLabel(wan.leaves.ConnectionStatus);
    const isPpp = wan.kind === 'WANPPPConnection';
    const cell = (path, value, display) => {
      const html = humanEditCell(editCell(path, cleanWanValue(value)));
      return display ? html.replace(/<span class="mono">[^<]*<\/span>/,
        `<span>${esc(display)}</span>`) : html;
    };
    const emptyCell = `<span class="muted">${t('belum terbaca')}</span>`;

    return `
      <tr>
        <td>
          <button
            type="button"
            class="btn btn-danger btn-sm"
            title="${t('Hapus WAN')}"
            aria-label="${t('Hapus WAN')}"
            data-action="delete-wan"
            data-id="${esc(device.id)}"
            data-object="${esc(wan.base + '.')}">
            ${icon('trash', 'icon-sm')}
          </button>
        </td>
        <td><strong>${esc(wanSlotLabel(wan.base))}</strong>
          <details class="advanced-box"><summary>${t('Rincian teknis')}</summary>
          <span class="mono muted wrap-anywhere">${esc(wan.base)}</span></details></td>
        <td>
          ${status === t('Terhubung')
            ? `<span class="tag tag-on">${esc(status)}</span>`
            : `<span class="tag tag-warn">${esc(status)}</span>`}
        </td>
        <td>${cell(wan.base + '.Enable', wan.leaves.Enable)}</td>
        <td>${cell(wan.base + '.ConnectionType', wan.leaves.ConnectionType, wanModeLabel(wan.leaves.ConnectionType))}</td>
        <td>${svcKey ? cell(wan.base + '.' + svcKey, svcValue, wanServiceLabel(svcValue)) : emptyCell}</td>
        <td>${vlanKey ? cell(wan.base + '.' + vlanKey, vlanValue) : emptyCell}</td>
        <td>${dhcpKey && dhcpValue !== '' ? cell(wan.base + '.' + dhcpKey, dhcpValue) : emptyCell}</td>
        <td>${isPpp ? cell(wan.base + '.Username', wan.leaves.Username) : emptyCell}</td>
        <td>${isPpp ? humanEditCell(editCell(wan.base + '.Password', cleanWanValue(wan.leaves.Password || ''))) : emptyCell}</td>
        <td class="mono">${esc(wanDisplayValue(wan.leaves.ExternalIPAddress))}</td>
        <td class="mono">${esc(wanDisplayValue(wan.leaves.MACAddress))}</td>
        <td>${bindKey ? `<span>${esc(wanBindLabel(bindValue))}</span>
          <details class="advanced-box"><summary>${t('Rincian teknis / edit')}</summary>
          ${cell(wan.base + '.' + bindKey, bindValue)}</details>` : emptyCell}</td>
      </tr>`;
  }).join('');

  const wanOptions = sortedWans.length > 0
    ? sortedWans.map((wan) => {
        const status = wanStatusLabel(wan.leaves.ConnectionStatus);
        const ip = wanDisplayValue(wan.leaves.ExternalIPAddress);
        const svc = wanServiceLabel(wanService(wan));
        return `<option value="${esc(wan.base)}">${esc(wanSlotLabel(wan.base))} · ${esc(status)}${svc ? ` · ${esc(svc)}` : ''}${ip !== t('belum terbaca') ? ` · ${esc(ip)}` : ''}</option>`;
      }).join('')
    : `<option value="InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1">${esc(wanSlotLabel('InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1'))}</option>`;

  const lastMappingTask = tasks.find((task) => (task.payload || '').includes('PortMapping'));
  const mappingTaskNotice = lastMappingTask && ['pending', 'running', 'failed'].includes(lastMappingTask.status)
    ? `<div class="row-wrap mb-10">
        <span class="muted fs-115">${t('Task Port Forwarding terakhir:')}</span>
        <span class="tag ${lastMappingTask.status === 'failed' ? 'tag-off' : 'tag-warn'}">${esc(taskStatusLabel(lastMappingTask.status))}</span>
        ${lastMappingTask.result ? `<span class="muted fs-115 wrap-anywhere">${esc(lastMappingTask.result)}</span>` : ''}
      </div>`
    : '';

  const activeMappings = portMappings.filter(isPortMappingEnabled);
  const mappingRows = portMappings.map((mapping) => {
    const leaves = mapping.leaves;
    const enabled = isPortMappingEnabled(mapping);
    const name = leaves['X_ZTE-COM_Name'] || leaves.PortMappingDescription || t('Mapping {index}', { index: mapping.idx });
    const externalEnd = leaves.ExternalPortEndRange;
    const externalPort = externalEnd && externalEnd !== leaves.ExternalPort
      ? `${leaves.ExternalPort || ''}-${externalEnd}`
      : (leaves.ExternalPort || '');
    const internalEnd = leaves['X_ZTE-COM_InternalPortEndRange'];
    const internalPort = internalEnd && internalEnd !== leaves.InternalPort
      ? `${leaves.InternalPort || ''}-${internalEnd}`
      : (leaves.InternalPort || '');

    const objectPath = `${mapping.wanBase}.PortMapping.${mapping.idx}.`;
    const extEndRaw = leaves.ExternalPortEndRange && leaves.ExternalPortEndRange !== leaves.ExternalPort
      ? leaves.ExternalPortEndRange
      : '';
    const intEndRaw = internalEnd && internalEnd !== leaves.InternalPort ? internalEnd : '';

    return `
      <tr>
        <td><strong>${esc(name)}</strong></td>
        <td><strong>${esc(wanSlotLabel(mapping.wanBase))}</strong>
          <details class="advanced-box"><summary>${t('Rincian teknis')}</summary>
          <span class="mono muted wrap-anywhere">${esc(mapping.wanBase)}</span></details></td>
        <td class="mono">${esc(wanDisplayValue(leaves.PortMappingProtocol))}</td>
        <td class="mono">${esc(wanDisplayValue(externalPort))}</td>
        <td class="mono">${esc(wanDisplayValue(leaves.InternalClient))}:${esc(wanDisplayValue(internalPort))}</td>
        <td>
          ${enabled
            ? `<span class="tag tag-on">${t('Aktif')}</span>`
            : `<span class="tag tag-warn">${t('Nonaktif')}</span>`}
        </td>
        <td>
          <div class="row row-actions">
            <button
              type="button"
              class="btn btn-ghost btn-sm"
              title="${t('Edit port forwarding')}"
              aria-label="${t('Edit {label}', { label: esc(name) })}"
              data-action="edit-port-mapping"
              data-id="${esc(device.id)}"
              data-object="${esc(objectPath)}"
              data-wan="${esc(mapping.wanBase)}"
              data-name="${esc(name)}"
              data-proto="${esc(leaves.PortMappingProtocol || 'TCP')}"
              data-ext="${esc(leaves.ExternalPort || '')}"
              data-ext-end="${esc(extEndRaw)}"
              data-int="${esc(leaves.InternalPort || '')}"
              data-int-end="${esc(intEndRaw)}"
              data-client="${esc(leaves.InternalClient || '')}"
              data-remote="${esc(leaves.RemoteHost || '')}"
              data-enabled="${enabled ? '1' : '0'}">
              ${icon('edit', 'icon-sm')}
            </button>
            <button
              type="button"
              class="btn btn-ghost btn-sm btn-danger-ghost"
              title="${t('Hapus port forwarding')}"
              aria-label="${t('Hapus {label}', { label: esc(name) })}"
              data-action="delete-port-mapping"
              data-id="${esc(device.id)}"
              data-object="${esc(objectPath)}"
              data-label="${esc(name)}">
              ${icon('trash', 'icon-sm')}
            </button>
          </div>
        </td>
      </tr>`;
  }).join('');

  return `
    <div class="row-between gap-bottom">
      <strong>${t('Konfigurasi WAN ({count} slot)', { count: wans.length })}</strong>
      <div class="row-wrap">
        <button type="button" class="btn btn-sm" data-action="toggle-panel" data-target="addWanBox">
          ${icon('plus', 'icon-sm')} ${t('Tambah WAN')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="refresh-device" data-id="${esc(device.id)}">
          ${icon('refresh', 'icon-sm')} ${t('Refresh WAN')}
        </button>
      </div>
    </div>

    <div class="subpanel" id="addWanBox" hidden>
      <div class="row-between gap-bottom">
        <h4>${t('Tambah konfigurasi WAN baru')}</h4>
        <div class="row-wrap">
          <button type="button" class="chip" data-action="apply-wan-preset" data-preset="pppoe">${t('PPPoE Routed')}</button>
          <button type="button" class="chip" data-action="apply-wan-preset" data-preset="fh">${t('FiberHome PPPoE')}</button>
          <button type="button" class="chip" data-action="apply-wan-preset" data-preset="bridge_ppp">${t('Bridge (WAN PPP)')}</button>
          <button type="button" class="chip" data-action="apply-wan-preset" data-preset="bridge_ip">${t('Bridge (WAN IP)')}</button>
        </div>
      </div>

      <div class="form-grid gap-bottom">
        <div class="field">
          <label for="aw_slot_type">${t('Jenis koneksi WAN')}</label>
          <select id="aw_slot_type">
            <option value="WANPPPConnection">${t('Koneksi PPPoE (PPP)')}</option>
            <option value="WANIPConnection">${t('Koneksi IP')}</option>
          </select>
        </div>
        <div class="field">
          <label for="aw_mode">${t('Mode koneksi')}</label>
          <select id="aw_mode">
            <option value="IP_Routed">${t('Internet routed (PPPoE standar)')}</option>
            <option value="PPPoE_Routed">${t('Internet routed PPPoE (FiberHome)')}</option>
            <option value="PPPoE_Bridged">${t('Bridge PPPoE')}</option>
            <option value="IP_Bridged">${t('Bridge IP')}</option>
          </select>
        </div>
        <div class="field">
          <label for="aw_svc">${t('Layanan')}</label>
          <select id="aw_svc">
            <option value="INTERNET">INTERNET</option>
            <option value="TR069,INTERNET">TR069,INTERNET</option>
            <option value="Other">${t('Other')}</option>
            <option value="VOIP,INTERNET">VOIP,INTERNET</option>
          </select>
        </div>
        <div class="field">
          <label>${t('Nomor slot WAN')}</label>
          <div class="row">
            <input id="aw_wcd" type="number" value="1">
            <input id="aw_idx" type="number" value="${wans.length + 1}">
          </div>
        </div>
        <div class="field">
          <label for="aw_vlan">${t('VLAN ID (opsional)')}</label>
          <input id="aw_vlan" class="mono" placeholder="${t('mis. 100')}">
        </div>
        <div class="field">
          <label for="aw_dhcp">${t('DHCP untuk LAN')}</label>
          <select id="aw_dhcp">
            <option value="">${t('Default modem')}</option>
            <option value="false">${t('Nonaktif (Bridge / Hotspot)')}</option>
            <option value="true">${t('Aktif (DHCP dari modem)')}</option>
          </select>
        </div>
        <div class="field">
          <label for="aw_user">${t('PPPoE Username')}</label>
          <input id="aw_user" class="mono" placeholder="${t('user@isp')}">
        </div>
        <div class="field">
          <label for="aw_pass">${t('PPPoE Password')}</label>
          <input id="aw_pass" type="password" autocomplete="new-password" class="mono" placeholder="${t('password')}">
        </div>
        <div class="field field-stack">
          <label class="checkbox-row">
            <input type="checkbox" id="aw_create" checked>
            ${t('Buat slot WAN baru di modem')}
          </label>
          <label class="checkbox-row">
            <input type="checkbox" id="aw_f670l">
            ${t('Khusus ZTE F670L')}
          </label>
        </div>
      </div>

      <div class="field mb-10">
        <label>${t('Ikat ke port LAN & WiFi (SSID 5-8 = 5 GHz)')}</label>
        <div class="bind-group">${bindCheckboxes}</div>
      </div>

      <div class="row">
        <button type="button" class="btn btn-sm" data-action="submit-add-wan" data-id="${esc(device.id)}">
          ${t('Kirim WAN baru ke modem')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="toggle-panel" data-target="addWanBox">
          ${t('Batal')}
        </button>
      </div>
    </div>

    <div class="table-wrap gap-bottom">
      <table>
        <thead>
          <tr>
            <th>${t('Hapus')}</th>
            <th>${t('Koneksi WAN')}</th>
            <th>${t('Status')}</th>
            <th>${t('Aktif')}</th>
            <th>${t('Mode koneksi')}</th>
            <th>${t('Layanan')}</th>
            <th>${t('VLAN ID')}</th>
            <th>${t('DHCP')}</th>
            <th>${t('PPPoE Username')}</th>
            <th>${t('PPPoE Password')}</th>
            <th>${t('IP luar')}</th>
            <th>${t('MAC')}</th>
            <th>${t('Port terikat (LAN/WiFi)')}</th>
          </tr>
        </thead>
        <tbody>
          ${wans.length === 0
            ? `<tr><td colspan="13" class="empty-state">${t('Belum ada slot WAN terbaca. Tambahkan WAN atau refresh perangkat.')}</td></tr>`
            : rows}
        </tbody>
      </table>
    </div>

    <div class="row-between gap-bottom">
      <h4 class="mb-0">${t('Port forwarding ({active} aktif / {total} entri)', { active: activeMappings.length, total: portMappings.length })}</h4>
      <button type="button" class="btn btn-sm" data-action="open-add-port-mapping">
        ${icon('plus', 'icon-sm')} ${t('Tambah Port Forwarding')}
      </button>
    </div>
    ${mappingTaskNotice}

    <div class="subpanel" id="addPortForwardBox" hidden>
      <div class="row-between gap-bottom">
        <h4 id="pf_panel_title">${t('Tambah aturan port forwarding')}</h4>
      </div>
      <input type="hidden" id="pf_edit_object" value="">
      <div class="form-grid gap-bottom">
        <div class="field">
          <label for="pf_wan">${t('Koneksi WAN tujuan')}</label>
          <select id="pf_wan">${wanOptions}</select>
          <p class="field-hint">${t('Pilih WAN yang dipakai internet (biasanya PPPoE dengan Service INTERNET).')}</p>
        </div>
        <div class="field">
          <label for="pf_name">${t('Nama / deskripsi')}</label>
          <input id="pf_name" placeholder="${t('mis. CCTV, Server, Game')}">
        </div>
        <div class="field">
          <label for="pf_proto">${t('Protokol')}</label>
          <select id="pf_proto">
            <option value="TCP">TCP</option>
            <option value="UDP">UDP</option>
            <option value="TCP/UDP">TCP/UDP</option>
          </select>
        </div>
        <div class="field">
          <label for="pf_client">${t('IP tujuan internal')}</label>
          <input id="pf_client" class="mono" placeholder="${t('mis. 192.168.1.10')}">
        </div>
        <div class="field">
          <label>${t('Port eksternal (awal–akhir)')}</label>
          <div class="row">
            <input id="pf_ext" type="number" min="1" max="65535" placeholder="${t('8080')}">
            <input id="pf_ext_end" type="number" min="1" max="65535" placeholder="${t('opsional')}">
          </div>
        </div>
        <div class="field">
          <label>${t('Port internal (awal–akhir)')}</label>
          <div class="row">
            <input id="pf_int" type="number" min="1" max="65535" placeholder="${t('80')}">
            <input id="pf_int_end" type="number" min="1" max="65535" placeholder="${t('opsional')}">
          </div>
        </div>
        <div class="field">
          <label for="pf_remote">${t('Remote host (opsional)')}</label>
          <input id="pf_remote" class="mono" placeholder="${t('Kosong = semua')}">
        </div>
        <div class="field field-stack">
          <label class="checkbox-row">
            <input type="checkbox" id="pf_enabled" checked>
            ${t('Langsung aktifkan aturan')}
          </label>
        </div>
      </div>
      <div class="row">
        <button type="button" id="pf_submit_btn" class="btn btn-sm" data-action="submit-add-port-mapping" data-id="${esc(device.id)}">
          ${t('Kirim port forwarding ke modem')}
        </button>
        <button type="button" class="btn btn-ghost btn-sm" data-action="toggle-panel" data-target="addPortForwardBox">
          ${t('Batal')}
        </button>
      </div>
    </div>

    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>${t('Nama')}</th>
            <th>${t('Koneksi WAN')}</th>
            <th>${t('Protokol')}</th>
            <th>${t('Port Eksternal')}</th>
            <th>${t('Target Internal')}</th>
            <th>${t('Status')}</th>
            <th>${t('Aksi')}</th>
          </tr>
        </thead>
        <tbody>
          ${portMappings.length === 0
            ? `<tr><td colspan="7" class="empty-state">${t('Belum ada aturan port forwarding pada perangkat ini.')}</td></tr>`
            : mappingRows}
        </tbody>
      </table>
    </div>`;
}
