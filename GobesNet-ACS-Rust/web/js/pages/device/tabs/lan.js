import { esc } from '../../../core/utils.js?v=0.3.33';
import { t } from '../../../core/i18n.js?v=0.3.33';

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
  // IP yang sama sering dilaporkan dua kali (satu aktif, satu sisa
  // tidak aktif). Satu IP = satu baris; entri aktif menang, lalu
  // yang paling lengkap nama/MAC/jalurnya. IP kosong/0.0.0.0 tidak
  // digabung karena bukan identitas perangkat.
  const hostScore = (host) => {
    const active = ['1', 'true', 'yes'].includes(String(host.Active ?? '').trim().toLowerCase());
    const knownInactive = ['0', 'false', 'no'].includes(String(host.Active ?? '').trim().toLowerCase());
    return (active ? 100 : knownInactive ? 0 : 10)
      + (host.HostName ? 4 : 0) + (host.MACAddress ? 2 : 0) + (host.InterfaceType ? 1 : 0);
  };
  const hostsByIp = new Map();
  const hostsNoIp = [];
  let duplicateHosts = 0;
  for (const host of Object.values(hostMap)) {
    const ip = String(host.IPAddress || '').trim();
    if (!ip || ip === '0.0.0.0') { hostsNoIp.push(host); continue; }
    const previous = hostsByIp.get(ip);
    if (!previous) { hostsByIp.set(ip, host); continue; }
    duplicateHosts += 1;
    if (hostScore(host) > hostScore(previous)) hostsByIp.set(ip, host);
  }
  const hosts = [...hostsByIp.values(), ...hostsNoIp]
    .sort((a, b) => hostScore(b) - hostScore(a)
      || String(a.IPAddress || '').localeCompare(String(b.IPAddress || ''), undefined, { numeric: true }));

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
          ? `<span class="tag tag-on">${t('Terhubung')}</span>`
          : `<span class="tag tag-warn">${esc(!port.leaves.Status || port.leaves.Status === 'Down' ? t('Tidak terhubung') : t('Belum diketahui'))}</span>`}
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
    <h4 class="mb-10">${t('Alamat jaringan rumah (LAN) & pembagian alamat otomatis')}</h4>
    <div class="table-wrap gap-bottom">
      <table class="fit-table">
        <tbody>
          <tr>
            <th class="w-210">${t('IP Modem (LAN)')}</th>
            <td>${editCell(lanIp.path, lanIp.value)}</td>
            <th class="w-210">${t('Masker jaringan')}</th>
            <td>${editCell(lanSubnet.path, lanSubnet.value)}</td>
          </tr>
          <tr>
            <th>${t('Pembagian alamat otomatis')}</th>
            <td>${esc(['1','true','yes'].includes(String(dhcpEnable.value).trim().toLowerCase()) ? t('Aktif') : (dhcpEnable.value === '' || dhcpEnable.value == null ? t('Belum terbaca') : t('Nonaktif')))}</td>
            <th>${t('Server nama (DNS)')}</th>
            <td>${editCell(dnsServers.path, dnsServers.value)}</td>
          </tr>
          <tr>
            <th>${t('Alamat awal yang dibagikan')}</th>
            <td>${editCell(dhcpStart.path, dhcpStart.value)}</td>
            <th>${t('Alamat akhir yang dibagikan')}</th>
            <td>${editCell(dhcpEnd.path, dhcpEnd.value)}</td>
          </tr>
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Colokan kabel LAN ({count})', { count: ethernetPorts.length })}</h4>
    <div class="table-wrap gap-bottom">
      <table class="fit-table">
        <thead>
          <tr>
            <th>${t('Colokan')}</th>
            <th>${t('Aktif/nonaktif')}</th>
            <th>${t('Keadaan')}</th>
            <th>${t('Kecepatan')}</th>
            <th>${t('Arah lalu lintas')}</th>
            <th>${t('MAC')}</th>
          </tr>
        </thead>
        <tbody>
          ${ethernetPorts.length === 0
            ? `<tr><td colspan="6" class="empty-state">${t('Belum ada data colokan LAN. Muat ulang data modem untuk menarik keadaannya.')}</td></tr>`
            : ethRows}
        </tbody>
      </table>
    </div>

    <h4 class="mb-10">${t('Perangkat terhubung ({count})', { count: hosts.length })}</h4>
    ${duplicateHosts ? `<p class="muted fs-115">${esc(t('{count} baris IP yang sama digabung jadi satu; yang aktif ditampilkan.', { count: duplicateHosts }))}</p>` : ''}
    <div class="table-wrap">
      <table class="fit-table">
        <thead>
          <tr>
            <th>#</th>
            <th>${t('Nama perangkat')}</th>
            <th>${t('Alamat IP')}</th>
            <th>${t('Alamat MAC')}</th>
            <th>${t('Keadaan / jalur')}</th>
          </tr>
        </thead>
        <tbody>
          ${hosts.length === 0
            ? `<tr><td colspan="5" class="empty-state">${t('Belum terbaca: aktifkan cek ulang otomatis perangkat terhubung di Pengaturan, atau muat ulang data modem.')}</td></tr>`
            : hostRows}
        </tbody>
      </table>
    </div>`;
}
