import { esc } from '../../../core/utils.js?v=0.3.14';
import { t } from '../../../core/i18n.js?v=0.3.14';

export function renderLanTab({ params, pmap, editCell }) {
  const lhBase = 'InternetGatewayDevice.LANDevice.1.LANHostConfigManagement';
  const ethMap = {};
  const hostMap = {};

  params.forEach((param) => {
    const ethMatch = param.path.match(
      /^(InternetGatewayDevice\.LANDevice\.1\.LANEthernetInterfaceConfig\.(\d+))\.(.+)$/
    );
    if (ethMatch) {
      const index = parseInt(ethMatch[2], 10);
      ethMap[index] = ethMap[index] || { base: ethMatch[1], idx: index, leaves: {} };
      ethMap[index].leaves[ethMatch[3]] = param.value;
    }

    const hostMatch = param.path.match(/Hosts\.Host\.(\d+)\.(.+)$/);
    if (hostMatch) {
      hostMap[hostMatch[1]] = hostMap[hostMatch[1]] || { idx: hostMatch[1] };
      hostMap[hostMatch[1]][hostMatch[2]] = param.value;
    }
  });

  const ethernetPorts = Object.values(ethMap).sort((a, b) => a.idx - b.idx);
  const hosts = Object.values(hostMap);

  const hasValue = (value) => value !== undefined && value !== null && String(value).trim() !== '';
  const lanKeys = Object.keys(pmap)
    .filter((key) => !key.includes('.Stats.') && !/IPv6|DHCPv6/i.test(key))
    .filter((key) => !/(?:Camera|Phone|STB|Computer)-/i.test(key))
    .sort();

  const resolveLanParam = (exactPaths, patterns) => {
    for (const path of exactPaths) {
      if (hasValue(pmap[path])) return { path, value: pmap[path] };
    }
    for (const pattern of patterns) {
      for (const path of lanKeys) {
        if (pattern.test(path) && hasValue(pmap[path])) return { path, value: pmap[path] };
      }
    }
    for (const path of exactPaths) {
      if (pmap[path] !== undefined) return { path, value: pmap[path] };
    }
    for (const pattern of patterns) {
      for (const path of lanKeys) {
        if (pattern.test(path)) return { path, value: pmap[path] };
      }
    }
    return { path: exactPaths[0] || '', value: '' };
  };

  // TR-098 standar memakai IPInterface.1.* / MinAddress / MaxAddress, tetapi
  // beberapa firmware Huawei/ZTE memakai subtree atau prefix vendor berbeda.
  const lanIp = resolveLanParam(
    [
      lhBase + '.IPInterface.1.IPInterfaceIPAddress',
      lhBase + '.IPRouters',
    ],
    [
      /\.IPInterface\.\d+\.IPInterfaceIPAddress$/i,
      /LANHostConfigManagement\..*(?:IPInterfaceIPAddress|IPAddress)$/i,
    ],
  );
  const lanSubnet = resolveLanParam(
    [
      lhBase + '.IPInterface.1.IPInterfaceSubnetMask',
      lhBase + '.SubnetMask',
    ],
    [
      /\.IPInterface\.\d+\.(?:IPInterfaceSubnetMask|SubnetMask)$/i,
      /LANHostConfigManagement\..*(?:IPInterfaceSubnetMask|SubnetMask)$/i,
    ],
  );
  const dhcpEnable = resolveLanParam(
    [
      lhBase + '.DHCPServerEnable',
      lhBase + '.DHCPEnabled',
      lhBase + '.DHCPEnable',
    ],
    [
      /LANHostConfigManagement\..*(?:DHCPServerEnable|DHCPEnabled|DHCPEnable)$/i,
      /LANHostConfigManagement\..*DHCPServer\.\d+\.Enable$/i,
      /\.DHCPv4\.Server\.Pool\.\d+\.Enable$/i,
    ],
  );
  const dnsServers = resolveLanParam(
    [
      lhBase + '.DNSServers',
      lhBase + '.DHCPServer.1.DNSServers',
    ],
    [
      /LANHostConfigManagement\..*DNSServers$/i,
      /LANHostConfigManagement\..*DHCPServer\.\d+\.DNSServers$/i,
      /LANHostConfigManagement\..*(?:DNSAddress|DNSAddresses)$/i,
      /\.DHCPv4\.Server\.Pool\.\d+\.DNSServers$/i,
    ],
  );
  const dhcpStart = resolveLanParam(
    [
      lhBase + '.MinAddress',
      lhBase + '.DHCPServer.1.MinAddress',
    ],
    [
      /LANHostConfigManagement\..*(?:MinAddress|DHCPMinAddress|StartAddress|StartIP)$/i,
      /\.DHCPv4\.Server\.Pool\.\d+\.MinAddress$/i,
    ],
  );
  const dhcpEnd = resolveLanParam(
    [
      lhBase + '.MaxAddress',
      lhBase + '.DHCPServer.1.MaxAddress',
    ],
    [
      /LANHostConfigManagement\..*(?:MaxAddress|DHCPMaxAddress|EndAddress|EndIP)$/i,
      /\.DHCPv4\.Server\.Pool\.\d+\.MaxAddress$/i,
    ],
  );

  const ethRows = ethernetPorts.map((port) => `
    <tr>
      <td><strong>LAN ${port.idx}</strong></td>
      <td>${editCell(port.base + '.Enable', port.leaves.Enable)}</td>
      <td>
        ${port.leaves.Status === 'Up'
          ? `<span class="tag tag-on">${t('Up')}</span>`
          : `<span class="tag tag-warn">${esc(port.leaves.Status || '-')}</span>`}
      </td>
      <td class="mono">${esc(port.leaves.MaxBitRate || '-')}</td>
      <td class="mono">${esc(port.leaves.DuplexMode || '-')}</td>
      <td class="mono">${esc(port.leaves.MACAddress || '-')}</td>
    </tr>`).join('');

  const hostRows = hosts.map((host) => `
    <tr>
      <td class="mono">${esc(host.idx)}</td>
      <td><strong>${esc(host.HostName || '-')}</strong></td>
      <td class="mono">${esc(host.IPAddress || '-')}</td>
      <td class="mono">${esc(host.MACAddress || '-')}</td>
      <td>
        ${host.Active === '1' || host.Active === 'true'
          ? `<span class="tag tag-on">${t('Aktif')}</span>`
          : `<span class="tag tag-warn">${esc(host.Active === '0' || host.Active === 'false' ? t('Tidak aktif') : t('Belum terbaca'))}</span>`}
        <small class="mono muted">${esc(host.InterfaceType || '')}</small>
      </td>
    </tr>`).join('');

  return `
    <h4 class="mb-10">${t('Konfigurasi IP LAN & DHCP server')}</h4>
    <div class="table-wrap gap-bottom">
      <table class="fit-table">
        <tbody>
          <tr>
            <th class="w-210">${t('IP Modem (LAN)')}</th>
            <td>${editCell(lanIp.path, lanIp.value)}</td>
            <th class="w-210">${t('Subnet Mask')}</th>
            <td>${editCell(lanSubnet.path, lanSubnet.value)}</td>
          </tr>
          <tr>
            <th>${t('DHCP Server Enable')}</th>
            <td>${esc(['1','true','yes'].includes(String(dhcpEnable.value).trim().toLowerCase()) ? t('Aktif') : (dhcpEnable.value === '' || dhcpEnable.value == null ? t('Belum terbaca') : t('Nonaktif')))}</td>
            <th>${t('DNS Servers')}</th>
            <td>${editCell(dnsServers.path, dnsServers.value)}</td>
          </tr>
          <tr>
            <th>${t('DHCP Pool Start')}</th>
            <td>${editCell(dhcpStart.path, dhcpStart.value)}</td>
            <th>${t('DHCP Pool End')}</th>
            <td>${editCell(dhcpEnd.path, dhcpEnd.value)}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Port Ethernet LAN ({count})', { count: ethernetPorts.length })}</h4>
    <div class="table-wrap gap-bottom">
      <table class="fit-table">
        <thead>
          <tr>
            <th>${t('Port')}</th>
            <th>${t('Enable')}</th>
            <th>${t('Status')}</th>
            <th>${t('Speed (BitRate)')}</th>
            <th>${t('Duplex')}</th>
            <th>${t('MAC')}</th>
          </tr>
        </thead>
        <tbody>
          ${ethernetPorts.length === 0
            ? `<tr><td colspan="6" class="empty-state">${t('Belum ada data port LAN. Refresh perangkat untuk menarik status.')}</td></tr>`
            : ethRows}
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Client / host terhubung ({count})', { count: hosts.length })}</h4>
    <div class="table-wrap">
      <table class="fit-table">
        <thead>
          <tr>
            <th>#</th>
            <th>${t('Host Name')}</th>
            <th>${t('IP Address')}</th>
            <th>${t('MAC Address')}</th>
            <th>${t('Status / Interface')}</th>
          </tr>
        </thead>
        <tbody>
          ${hosts.length === 0
            ? `<tr><td colspan="5" class="empty-state">${t('Belum terbaca: aktifkan auto-refresh Host/LAN di Pengaturan atau refresh perangkat.')}</td></tr>`
            : hostRows}
        </tbody>
      </table>
    </div>`;
}
