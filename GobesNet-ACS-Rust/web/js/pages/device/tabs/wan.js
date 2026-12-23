import { esc, taskStatusLabel } from '../../../core/utils.js?v=0.3.20';
import { icon } from '../../../core/icons.js?v=0.3.20';
import { t } from '../../../core/i18n.js?v=0.3.20';
import {
  collectPortMappings,
  collectWanSlots,
  isPortMappingEnabled,
  pickLeaf,
} from '../derive.js?v=0.3.20';

const WAN_SLOTS = [1, 2, 3, 4];
const WLAN_SLOTS = [1, 2, 3, 4, 5, 6, 7, 8];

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

    const shortSlot = wan.base.replace('InternetGatewayDevice.WANDevice.1.', '');
    const status = wan.leaves.ConnectionStatus || '-';
    const isPpp = wan.kind === 'WANPPPConnection';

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
        <td class="mono"><strong>${esc(shortSlot)}</strong></td>
        <td>
          ${status === 'Connected'
            ? `<span class="tag tag-on">${t('Connected')}</span>`
            : `<span class="tag tag-warn">${esc(status)}</span>`}
        </td>
        <td>${editCell(wan.base + '.Enable', wan.leaves.Enable)}</td>
        <td>${editCell(wan.base + '.ConnectionType', wan.leaves.ConnectionType)}</td>
        <td>${svcKey ? editCell(wan.base + '.' + svcKey, svcValue) : '-'}</td>
        <td>${vlanKey ? editCell(wan.base + '.' + vlanKey, vlanValue) : '-'}</td>
        <td>${dhcpValue !== '' ? editCell(wan.base + '.' + dhcpKey, dhcpValue) : '-'}</td>
        <td>${isPpp ? editCell(wan.base + '.Username', wan.leaves.Username) : '-'}</td>
        <td>${isPpp ? editCell(wan.base + '.Password', wan.leaves.Password || '') : '-'}</td>
        <td class="mono">${esc(wan.leaves.ExternalIPAddress || '-')}</td>
        <td class="mono">${esc(wan.leaves.MACAddress || '-')}</td>
        <td>${bindKey ? editCell(wan.base + '.' + bindKey, bindValue) : '-'}</td>
      </tr>`;
  }).join('');

  const wanOptions = sortedWans.length > 0
    ? sortedWans.map((wan) => {
        const shortSlot = wan.base.replace('InternetGatewayDevice.WANDevice.1.', '');
        const status = wan.leaves.ConnectionStatus || '-';
        const ip = wan.leaves.ExternalIPAddress || '';
        const svc = wanService(wan);
        return `<option value="${esc(wan.base)}">${esc(shortSlot)} · ${esc(status)}${svc ? ` · ${esc(svc)}` : ''}${ip ? ` · ${esc(ip)}` : ''}</option>`;
      }).join('')
    : '<option value="InternetGatewayDevice.WANDevice.1.WANConnectionDevice.1.WANPPPConnection.1">WANPPPConnection 1</option>';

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
      ? `${leaves.ExternalPort || '-'}-${externalEnd}`
      : (leaves.ExternalPort || '-');
    const internalEnd = leaves['X_ZTE-COM_InternalPortEndRange'];
    const internalPort = internalEnd && internalEnd !== leaves.InternalPort
      ? `${leaves.InternalPort || '-'}-${internalEnd}`
      : (leaves.InternalPort || '-');

    const objectPath = `${mapping.wanBase}.PortMapping.${mapping.idx}.`;
    const extEndRaw = leaves.ExternalPortEndRange && leaves.ExternalPortEndRange !== leaves.ExternalPort
      ? leaves.ExternalPortEndRange
      : '';
    const intEndRaw = internalEnd && internalEnd !== leaves.InternalPort ? internalEnd : '';

    return `
      <tr>
        <td><strong>${esc(name)}</strong></td>
        <td class="mono">${esc(mapping.wanBase.replace(/^InternetGatewayDevice\.WANDevice\.\d+\./, ''))}</td>
        <td class="mono">${esc(leaves.PortMappingProtocol || '-')}</td>
        <td class="mono">${esc(externalPort)}</td>
        <td class="mono">${esc(leaves.InternalClient || '-')}:${esc(internalPort)}</td>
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
          <label for="aw_slot_type">${t('Tipe slot WAN')}</label>
          <select id="aw_slot_type">
            <option value="WANPPPConnection">${t('WANPPPConnection (PPP)')}</option>
            <option value="WANIPConnection">${t('WANIPConnection (IP)')}</option>
          </select>
        </div>
        <div class="field">
          <label for="aw_mode">${t('Connection Mode')}</label>
          <select id="aw_mode">
            <option value="IP_Routed">${t('IP_Routed (PPPoE/Route standar)')}</option>
            <option value="PPPoE_Routed">${t('PPPoE_Routed (FiberHome)')}</option>
            <option value="PPPoE_Bridged">${t('PPPoE_Bridged (Bridge PPP)')}</option>
            <option value="IP_Bridged">${t('IP_Bridged (Bridge IP)')}</option>
          </select>
        </div>
        <div class="field">
          <label for="aw_svc">${t('Service List')}</label>
          <select id="aw_svc">
            <option value="INTERNET">INTERNET</option>
            <option value="TR069,INTERNET">TR069,INTERNET</option>
            <option value="Other">${t('Other')}</option>
            <option value="VOIP,INTERNET">VOIP,INTERNET</option>
          </select>
        </div>
        <div class="field">
          <label>${t('WANConnDev / Slot Index')}</label>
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
          <label for="aw_dhcp">${t('DHCP Service (Bridge/LAN)')}</label>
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
            ${t('Kirim RPC AddObject')}
          </label>
          <label class="checkbox-row">
            <input type="checkbox" id="aw_f670l">
            ${t('Khusus ZTE F670L')}
          </label>
        </div>
      </div>

      <div class="field mb-10">
        <label>${t('Bind LAN & WLAN interface (SSID 5-8 = 5 GHz)')}</label>
        <div class="bind-group">${bindCheckboxes}</div>
      </div>

      <div class="row">
        <button type="button" class="btn btn-sm" data-action="submit-add-wan" data-id="${esc(device.id)}">
          ${t('Kirim Add WAN & Summon')}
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
            <th>${t('Slot WAN')}</th>
            <th>${t('Status')}</th>
            <th>${t('Enable')}</th>
            <th>${t('Conn Mode')}</th>
            <th>${t('Service List')}</th>
            <th>${t('VLAN ID')}</th>
            <th>${t('DHCP')}</th>
            <th>${t('PPPoE Username')}</th>
            <th>${t('PPPoE Password')}</th>
            <th>${t('External IP')}</th>
            <th>${t('MAC')}</th>
            <th>${t('Port Binding')}</th>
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
          <label for="pf_wan">${t('Slot WAN tujuan')}</label>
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
          ${t('Kirim Add Port Forwarding & Summon')}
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
            <th>${t('Slot WAN')}</th>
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
