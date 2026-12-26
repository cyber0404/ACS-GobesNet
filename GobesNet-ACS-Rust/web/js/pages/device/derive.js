import { formatNumber, t } from '../../core/i18n.js?v=0.3.35';
import { rxLevel } from '../../core/utils.js?v=0.3.35';

const WAN_VLAN_KEYS = [
  'X_CMCC_VLANIDMark',
  'X_ZTE-COM_VLANID',
  'X_ZTE-COM_VlanID',
  'X_HW_VLAN',
  'X_FH_VLAN',
  'X_CT-COM_VlanID',
  'X_ALU_COM_VlanID',
  'VLANID',
  'VLANIDMark',
];

function toNumber(value) {
  if (value === null || value === undefined || value === '') return null;
  const parsed = Number(String(value).trim().replace(/[^\d+.-]/g, ''));
  return Number.isFinite(parsed) ? parsed : null;
}

function round(value, digits = 2) {
  if (value === null || value === undefined) return null;
  const factor = 10 ** digits;
  return Math.round(value * factor) / factor;
}

export function pickLeaf(wan, keys) {
  for (const key of keys) {
    if (wan.leaves[key] !== undefined) return [key, wan.leaves[key]];
  }
  return [keys[0], ''];
}

export function collectWanSlots(params) {
  const wanMap = {};

  params.forEach((param) => {
    const match = param.path.match(
      /^(InternetGatewayDevice\.WANDevice\.\d+\.WANConnectionDevice\.\d+\.(WANPPPConnection|WANIPConnection)\.\d+)\.(.+)$/
    );
    if (!match) return;

    const base = match[1];
    wanMap[base] = wanMap[base] || { base, kind: match[2], leaves: {} };
    wanMap[base].leaves[match[3]] = param.value;
  });

  return Object.values(wanMap).sort((a, b) => a.base.localeCompare(b.base));
}

function isEnabled(value) {
  const normalized = String(value ?? '').trim().toLowerCase();
  return normalized === '1' || normalized === 'true' || normalized === 'yes';
}

function scoreWan(wan) {
  const leaves = wan.leaves;
  let score = 10;
  if (String(leaves.ConnectionStatus || '').toLowerCase() === 'connected') score += 50;
  if (isEnabled(leaves.Enable)) score += 20;

  const serviceText = [leaves['X_ZTE-COM_ServiceList'], leaves['X_CMCC_ServiceList'], leaves.Name]
    .filter(Boolean)
    .join(' ')
    .toUpperCase();
  if (serviceText.includes('INTERNET')) score += 30;
  else if (serviceText === 'TR069') score -= 25;

  const ip = leaves.ExternalIPAddress || '';
  if (ip && ip !== '0.0.0.0') score += 15;
  if (wan.kind === 'WANPPPConnection') score += 5;
  return score;
}

export function getPrimaryWan(wans) {
  if (!wans.length) return null;
  return [...wans].sort((a, b) => {
    const diff = scoreWan(b) - scoreWan(a);
    if (diff !== 0) return diff;
    return a.base.localeCompare(b.base);
  })[0];
}

export function getPrimaryVlan(wans) {
  const primaryWan = getPrimaryWan(wans);
  if (!primaryWan) return { value: '', path: '', key: '', wan: null };

  const [key, rawValue] = pickLeaf(primaryWan, WAN_VLAN_KEYS);
  const value = rawValue === undefined || rawValue === null ? '' : String(rawValue).trim();
  const valid = value && value !== '-1' ? value : '';
  return {
    value: valid,
    key,
    path: valid ? `${primaryWan.base}.${key}` : '',
    wan: primaryWan,
  };
}

export function collectPortMappings(params) {
  const mappingMap = {};

  params.forEach((param) => {
    const match = param.path.match(
      /^(InternetGatewayDevice\.WANDevice\.\d+\.WANConnectionDevice\.\d+\.(?:WANPPPConnection|WANIPConnection)\.\d+)\.PortMapping\.(\d+)\.(.+)$/
    );
    if (!match) return;

    const key = `${match[1]}.${match[2]}`;
    mappingMap[key] = mappingMap[key] || {
      wanBase: match[1],
      idx: parseInt(match[2], 10),
      leaves: {},
    };
    mappingMap[key].leaves[match[3]] = param.value;
  });

  return Object.values(mappingMap).sort((a, b) => {
    const byWan = a.wanBase.localeCompare(b.wanBase);
    return byWan || a.idx - b.idx;
  });
}

export function isPortMappingEnabled(mapping) {
  const flag = mapping.leaves.PortMappingEnabled;
  return flag === undefined || flag === '' ? true : isEnabled(flag);
}

export function getOpticalInfo(pmap, device) {
  const keys = Object.keys(pmap).sort((a, b) => {
    const aPrimary = a.startsWith('InternetGatewayDevice.WANDevice.1.') ? 0 : 1;
    const bPrimary = b.startsWith('InternetGatewayDevice.WANDevice.1.') ? 0 : 1;
    return aPrimary - bPrimary || a.localeCompare(b);
  });

  const findValue = (patterns) => {
    for (const pattern of patterns) {
      for (const key of keys) {
        if (!pattern.test(key) || key.includes('.Stats.')) continue;
        const value = pmap[key];
        if (value !== undefined && value !== null && String(value).trim() !== '') {
          return value;
        }
      }
    }
    return null;
  };

  const rawOpticalToDbm = (value) => {
    if (!(value > 0)) return null;
    const dbm = 30 + Math.log10(value * 1e-7) * 10;
    return Number.isFinite(dbm) ? dbm : null;
  };

  const rawRx = toNumber(findValue([
    /(?:Interface|Interafce)Config\.RXPower$/i,
    /(?:Interface|Interafce)Config\.RxPower$/i,
    /(?:Interface|Interafce)Config\.OpticalPower$/i,
    /^Device\.Optical\..*\.RxPower$/i,
  ]));
  let rx = device.rx_power;
  if (rawRx !== null && rawRx !== 0) {
    if (rawRx < 0 && rawRx > -50) rx = rawRx;
    else if (rawRx <= -50) rx = rawRx / 100;
    else {
      const dbm = rawOpticalToDbm(rawRx);
      if (dbm !== null && dbm > -50 && dbm <= 15) rx = dbm;
    }
  }

  const rawTx = toNumber(findValue([
    /(?:Interface|Interafce)Config\.TXPower$/i,
    /(?:Interface|Interafce)Config\.TxPower$/i,
    /^Device\.Optical\..*\.TxPower$/i,
  ]));
  let tx = device.tx_power;
  if (rawTx !== null && rawTx !== 0) {
    if (rawTx > -15 && rawTx < 15) {
      tx = rawTx;
    } else if (rawTx > 0) {
      // Older ZTE F660 firmware reports raw SFF-8472 power in 0.1 uW units.
      const dbm = rawOpticalToDbm(rawTx);
      if (dbm !== null && dbm > -15 && dbm < 15) tx = dbm;
    }
  }

  const rawTemp = toNumber(findValue([
    /(?:Interface|Interafce)Config\.TransceiverTemperature$/i,
    /(?:Interface|Interafce)Config\.Temperature$/i,
    /^Device\.Optical\..*\.Temperature$/i,
  ]));
  let temperature = device.temperature;
  if (rawTemp !== null) {
    temperature = rawTemp > 150 ? rawTemp / 256 : rawTemp;
    temperature = round(temperature, 1);
  }

  const rawBias = toNumber(findValue([
    /(?:Interface|Interafce)Config\.BiasCurrent$/i,
    /^Device\.Optical\..*\.BiasCurrent$/i,
  ]));
  // Engineering unit is mA, but older ZTE F660 firmware reports raw SFF-8472
  // bias current in 2 uA units (e.g., 6825 -> 13.65 mA).
  const biasCurrent = round(
    rawBias !== null && rawBias > 100 ? rawBias / 500 : rawBias,
    2,
  );

  const rawVoltage = toNumber(findValue([
    /(?:Interface|Interafce)Config\.SupplyVo[lt]tage$/i,
    /^Device\.Optical\..*\.SupplyVo[lt]tage$/i,
  ]));
  // Older ZTE F660 reports raw SFF-8472 voltage in 100 uV units (32440 -> 3.244 V),
  // some vendors report mV (3300 -> 3.3 V), others report V directly.
  const supplyVoltage = rawVoltage === null
    ? null
    : round(
      rawVoltage >= 10000
        ? rawVoltage / 10000
        : rawVoltage > 100
          ? rawVoltage / 1000
          : rawVoltage,
      3,
    );

  const ponStatus = findValue([
    /(?:Interface|Interafce)Config\.Status$/i,
    /^Device\.Optical\..*\.Status$/i,
    /^InternetGatewayDevice\.WANDevice\.\d+\.WANCommonInterfaceConfig\.PhysicalLinkStatus$/i,
  ]);

  const statsValue = (suffix) => keys
    .filter((key) => key.includes('InterfaceConfig.Stats.') && key.endsWith(suffix))
    .map((key) => pmap[key])
    .find((value) => value !== undefined && value !== null && String(value).trim() !== '') ?? null;

  return {
    rx: round(rx, 2),
    tx: round(tx, 2),
    temperature,
    biasCurrent,
    supplyVoltage,
    ponStatus: ponStatus ? String(ponStatus) : '',
    fecError: statsValue('FECError'),
    hecError: statsValue('HECError'),
    dropPackets: statsValue('DropPackets'),
    bytesReceived: statsValue('BytesReceived'),
    bytesSent: statsValue('BytesSent'),
  };
}

export function rxQuality(rx, thresholds = null, key = '') {
  if (rx === null || rx === undefined) return { label: t(t('belum terbaca')), className: 'tag-warn' };
  // Label sama dengan meter RX di daftar: histeresis 0,5 dB supaya
  // tidak berkedip saat RX berosilasi di sekitar ambang.
  const level = rxLevel(rx, thresholds, key);
  if (level === 'optimal') return { label: t('Optimal'), className: 'tag-on' };
  if (level === 'good') return { label: t('Baik'), className: 'tag-on' };
  if (level === 'warning') return { label: t('Waspada'), className: 'tag-warn' };
  return { label: t('Kritis'), className: 'tag-off' };
}

export function formatDbm(value, signed = false) {
  if (value === null || value === undefined || Number.isNaN(Number(value))) return '-';
  const numeric = Number(value);
  const prefix = signed && numeric > 0 ? '+' : '';
  return `${prefix}${formatNumber(numeric, 2)} dBm`;
}

export function getWlanBand(leaves, idx) {
  const channel = Number(String(leaves.Channel ?? '').trim());
  if (Number.isFinite(channel) && channel > 0) {
    return channel > 14 ? '5GHz' : '2.4GHz';
  }
  const raw = leaves['X_ZTE-COM_OperatingFrequencyBand']
    || leaves['OperatingFrequencyBand']
    || leaves['X_ZTE-COM_WLAN_Radio']
    || leaves['Radio']
    || '';
  const rawText = String(raw).toLowerCase();
  if (rawText.includes('5')) return '5GHz';
  if (rawText.includes('2.4')) return '2.4GHz';
  const ssid = String(leaves.SSID ?? '').trim().toLowerCase();
  if (/(?:^|[-_\s])5g(?:hz)?$/.test(ssid) || ssid.includes('5ghz')) return '5GHz';
  if (/(?:^|[-_\s])2\.4g(?:hz)?$/.test(ssid) || ssid.includes('2.4ghz')) return '2.4GHz';
  return idx >= 5 ? '5GHz' : '2.4GHz';
}
export function shortBand(band) {
  const text = String(band ?? '').toLowerCase();
  if (!text) return '-';
  return text.includes('5') ? '5G' : '2.4G';
}

function isActiveHost(host) {
  const value = String(host?.Active ?? '').trim().toLowerCase();
  return value === '' || value === '1' || value === 'true' || value === 'yes';
}

function isWifiHost(host) {
  const value = String(host?.InterfaceType ?? '').toLowerCase();
  if (value.includes('802.11') || value.includes('wifi') || value.includes('wlan')) return true;
  // Sebagian vendor tidak mengisi InterfaceType, tetapi Layer2Interface
  // menunjuk slot WLAN: itu bukti host WiFi (sama seperti backend).
  const layer2 = String(host?.Layer2Interface || host?.['X_HW_Layer2Interface'] || '');
  return /WLANConfiguration\.\d+/.test(layer2);
}

export function formatClientRate(raw) {
  const numeric = toNumber(raw);
  if (numeric === null || numeric <= 0) return raw ? String(raw) : '-';
  if (numeric >= 1000) {
    const mbps = numeric / 1000;
    return `${Number.isInteger(mbps) ? formatNumber(mbps) : formatNumber(mbps, 1)} Mbps`;
  }
  return `${numeric} Mbps`;
}

function pickLeafValue(leaves, names) {
  for (const name of names) {
    const value = leaves[name];
    if (value !== undefined && value !== null && String(value).trim() !== '') {
      return String(value).trim();
    }
  }
  const lowerLeaves = {};
  for (const [key, value] of Object.entries(leaves)) {
    if (value === undefined || value === null || String(value).trim() === '') continue;
    const lowerKey = key.toLowerCase();
    if (lowerLeaves[lowerKey] === undefined) lowerLeaves[lowerKey] = String(value).trim();
  }
  for (const name of names) {
    const value = lowerLeaves[name.toLowerCase()];
    if (value !== undefined) return value;
  }
  return '';
}

function normalizeClientMode(raw) {
  const text = String(raw ?? '').trim();
  if (!text) return '';
  const lower = text.toLowerCase();
  if (lower.includes('ax')) return '11ax';
  if (lower.includes('ac')) return '11ac';
  if (lower.includes('n')) return '11n';
  if (lower.includes('g')) return '11g';
  if (lower.includes('b')) return '11b';
  if (lower.includes('a')) return '11a';
  return text;
}

// Fallback aliases so profil vendor lama yang belum memiliki field associated_*
// tetap berfungsi. Path dari profil vendor (boleh full TR-069 path atau leaf saja)
// selalu dicek lebih dulu.
const DEFAULT_WIFI_LEAF_PATHS = {
  wlanStandard: [
    'Standard',
    'X_ZTE-COM_Standard',
    'X_ZTE-COM_WLAN_Standard',
    'X_ZTE-COM_WLAN_Mode',
    'X_ZTE-COM_Mode',
  ],
  mac: [
    'AssociatedDeviceMACAddress',
    'X_ZTE-COM_MACAddress',
    'X_ZTE-COM_MAC',
    'MACAddress',
  ],
  ip: [
    'AssociatedDeviceIPAddress',
    'X_ZTE-COM_IPAddress',
    'IPAddress',
  ],
  name: [
    'X_ZTE-COM_AssociatedDeviceName',
    'X_ZTE-COM_DeviceName',
    'X_ZTE-COM_ClientName',
    'X_ZTE-COM_Name',
    'X_HW_AssociatedDevicedescriptions',
    'X_HW_AssociatedDeviceDescriptions',
    'X_HW_DeviceName',
    'AssociatedDeviceName',
  ],
  rssi: [
    'X_ZTE-COM_WLAN_RSSI',
    'X_ZTE-COM_RSSI',
    'X_ZTE-COM_Rssi',
    'AssociatedDeviceRssi',
    'X_ZTE-COM_WLAN_ClientSignalStrength',
    'X_ZTE-COM_SignalStrength',
    'X_HW_AssociatedDeviceRssi',
    'X_HW_RSSI',
    'X_HW_WLAN_RSSI',
    'X_CMCC_RSSI',
    'X_CT_COM_RSSI',
    'RSSI',
  ],
  snr: [
    'X_ZTE-COM_WLAN_SNR',
    'X_ZTE-COM_SNR',
    'X_HW_AssociatedDeviceSNR',
    'AssociatedDeviceSNR',
    'SNR',
  ],
  noise: [
    'X_ZTE-COM_WLAN_Noise',
    'X_ZTE-COM_Noise',
    'Noise',
  ],
  radio: [
    'X_ZTE-COM_WLAN_Radio',
    'X_ZTE-COM_OperatingFrequencyBand',
    'X_ZTE-COM_WLAN_SupportedFrequencyBands',
  ],
  mode: [
    'X_ZTE-COM_WLAN_ClientMode',
    'X_ZTE-COM_WLAN_ClientStandard',
    'X_ZTE-COM_ClientMode',
    'X_ZTE-COM_ClientStandard',
    'X_ZTE-COM_WLAN_Mode',
    'X_ZTE-COM_WLAN_Standard',
    'X_ZTE-COM_Mode',
    'X_ZTE-COM_Standard',
    'X_ZTE-COM_WIFI_Standard',
    'X_ZTE-COM_WirelessStandard',
    'X_HW_AssociatedDeviceMode',
    'X_HW_AssociatedDeviceStandard',
    'X_HW_WLAN_ClientMode',
    'AssociatedDeviceMode',
    'AssociatedDeviceStandard',
    'OperatingStandard',
    'Standard',
  ],
  rate: [
    'X_ZTE-COM_WLAN_ClientDataRate',
    'X_ZTE-COM_ClientDataRate',
    'X_HW_AssociatedDeviceRate',
    'X_HW_AssociatedDeviceDataRate',
    'X_HW_WLAN_ClientDataRate',
    'AssociatedDeviceRate',
    'NegotiatedRate',
    'X_HW_NegotiatedRate',
    'LastDataTransmitRate',
    'X_ZTE-COM_WLAN_ClientTxRate',
    'X_ZTE-COM_TXRate',
    'X_ZTE-COM_WLAN_ClientRxRate',
    'X_ZTE-COM_RXRate',
    'X_ZTE-COM_DataRate',
    'X_ZTE-COM_Rate',
    'Rate',
  ],
  auth: [
    'AssociatedDeviceAuthenticationState',
    'AuthenticationState',
    'X_ZTE-COM_AuthenticationState',
    'AuthState',
  ],
};

function leafFromPath(path) {
  const text = String(path ?? '').trim().replace(/\.+$/, '');
  if (!text) return '';
  return text.split('.').pop().trim();
}

function wifiLeafAliases(profile, profileKey, defaults) {
  const configured = Array.isArray(profile?.[profileKey])
    ? profile[profileKey].map(leafFromPath).filter(Boolean)
    : [];
  const seen = new Set(configured.map((name) => name.toLowerCase()));
  const merged = [...configured];
  for (const name of defaults) {
    const lower = name.toLowerCase();
    if (seen.has(lower)) continue;
    seen.add(lower);
    merged.push(name);
  }
  return merged;
}

// Semua slot WLAN harus tampil di ringkasan dan tab WLAN dengan daftar yang
// sama. Slot yang belum terbaca (mis. WLAN4 HG8145V5) ditandai synthetic
// "Belum terbaca", bukan disembunyikan dan bukan dikarang aktif/nonaktif.
export function withAllWlanSlots(wlans = [], expectedMaxIdx = 0) {
  const byIdx = {};
  wlans.forEach((wlan) => { byIdx[wlan.idx] = wlan; });
  const maxIdx = Math.max(4, Number(expectedMaxIdx) || 0, ...wlans.map((wlan) => wlan.idx || 0));
  const all = [];
  for (let i = 1; i <= maxIdx; i++) {
    all.push(byIdx[i] || {
      base: `InternetGatewayDevice.LANDevice.1.WLANConfiguration.${i}`,
      idx: i,
      band: i >= 5 ? '5GHz' : '2.4GHz',
      enabled: false,
      ssid: '',
      leaves: { Enable: 'false', SSID: '', BeaconType: 'None' },
      synthetic: true,
    });
  }
  return all;
}

export function getWifiSummary(params, profile = null, device = null) {
  const aliases = {
    wlanStandard: wifiLeafAliases(profile, 'wlan_standard_paths', DEFAULT_WIFI_LEAF_PATHS.wlanStandard),
    mac: wifiLeafAliases(profile, 'associated_mac_paths', DEFAULT_WIFI_LEAF_PATHS.mac),
    ip: wifiLeafAliases(profile, 'associated_ip_paths', DEFAULT_WIFI_LEAF_PATHS.ip),
    name: wifiLeafAliases(profile, 'associated_name_paths', DEFAULT_WIFI_LEAF_PATHS.name),
    rssi: wifiLeafAliases(profile, 'associated_rssi_paths', DEFAULT_WIFI_LEAF_PATHS.rssi),
    snr: wifiLeafAliases(profile, 'associated_snr_paths', DEFAULT_WIFI_LEAF_PATHS.snr),
    noise: wifiLeafAliases(profile, 'associated_noise_paths', DEFAULT_WIFI_LEAF_PATHS.noise),
    radio: wifiLeafAliases(profile, 'associated_radio_paths', DEFAULT_WIFI_LEAF_PATHS.radio),
    mode: wifiLeafAliases(profile, 'associated_mode_paths', DEFAULT_WIFI_LEAF_PATHS.mode),
    rate: wifiLeafAliases(profile, 'associated_rate_paths', DEFAULT_WIFI_LEAF_PATHS.rate),
    auth: wifiLeafAliases(profile, 'associated_auth_paths', DEFAULT_WIFI_LEAF_PATHS.auth),
  };

  const wlanMap = {};
  const assocMap = {};
  const hostMap = {};

  params.forEach((param) => {
    const wlanMatch = param.path.match(/^(InternetGatewayDevice\.LANDevice\.1\.WLANConfiguration\.(\d+))\.(.+)$/);
    if (wlanMatch) {
      const idx = parseInt(wlanMatch[2], 10);
      wlanMap[idx] = wlanMap[idx] || { base: wlanMatch[1], idx, leaves: {} };
      wlanMap[idx].leaves[wlanMatch[3]] = param.value;
    }

    const assocMatch = param.path.match(/WLANConfiguration\.(\d+)\.AssociatedDevice\.(\d+)\.(.+)$/);
    if (assocMatch) {
      const key = `${assocMatch[1]}.${assocMatch[2]}`;
      assocMap[key] = assocMap[key] || {
        wlan: parseInt(assocMatch[1], 10),
        idx: parseInt(assocMatch[2], 10),
        leaves: {},
      };
      assocMap[key].leaves[assocMatch[3]] = param.value;
    }

    const hostMatch = param.path.match(/Hosts\.Host\.(\d+)\.(.+)$/);
    if (hostMatch) {
      hostMap[hostMatch[1]] = hostMap[hostMatch[1]] || { idx: parseInt(hostMatch[1], 10) };
      hostMap[hostMatch[1]][hostMatch[2]] = param.value;
    }
  });

  const wlans = Object.values(wlanMap)
    .map((wlan) => ({
      ...wlan,
      band: getWlanBand(wlan.leaves, wlan.idx),
      enabled: isEnabled(wlan.leaves.Enable),
      ssid: wlan.leaves.SSID || '',
      standard: pickLeafValue(wlan.leaves, aliases.wlanStandard),
    }))
    .sort((a, b) => a.idx - b.idx);

  // Slot tertinggi bisa hanya terlihat dari AssociatedDevice/Layer2Interface
  // atau daftar backend device.wlan_ssids (mis. WLAN5 HG8145V5), sedangkan
  // WLAN4 tidak punya leaf SSID/Enable. Ringkasan dan tab WLAN wajib memakai
  // daftar yang sama persis, jadi celah slot diisi di sumber data ini.
  let expectedMaxIdx = Math.max(0, ...wlans.map((wlan) => wlan.idx || 0));
  params.forEach((param) => {
    const pathMatch = String(param.path || '').match(/WLANConfiguration\.(\d+)\./);
    if (pathMatch) expectedMaxIdx = Math.max(expectedMaxIdx, parseInt(pathMatch[1], 10));
    const layer2Match = String(param.value || '').match(/WLANConfiguration\.(\d+)/);
    if (/Layer2Interface/i.test(String(param.path || '')) && layer2Match) {
      expectedMaxIdx = Math.max(expectedMaxIdx, parseInt(layer2Match[1], 10));
    }
  });
  // Backend detail/list mengirim wlan_ssids lengkap 1..=tertinggi
  // (mis. WLAN4 Belum terbaca di antara WLAN3 dan WLAN5). Gabungkan
  // entri itu ke daftar slot, bukan hanya ambil indeks tertingginya,
  // supaya Ringkasan tidak pernah kehilangan slot yang daftar/tab tampilkan.
  const backendWlans = [];
  (device?.wlan_ssids || []).forEach((entry) => {
    const text = String(entry);
    const match = text.match(/WLAN\s*(\d+)\s*:\s*(.*?)\s*\((Aktif|Nonaktif|Belum terbaca)\)\s*$/i);
    if (!match) {
      const loose = text.match(/WLAN\s*(\d+)/i);
      if (loose) expectedMaxIdx = Math.max(expectedMaxIdx, parseInt(loose[1], 10));
      return;
    }
    const idx = parseInt(match[1], 10);
    expectedMaxIdx = Math.max(expectedMaxIdx, idx);
    const status = match[3].toLowerCase();
    backendWlans.push({
      base: `InternetGatewayDevice.LANDevice.1.WLANConfiguration.${idx}`,
      idx,
      band: idx >= 5 ? '5GHz' : '2.4GHz',
      enabled: status === 'aktif',
      ssid: match[2] === '(kosong)' ? '' : match[2],
      leaves: { Enable: status === 'aktif' ? 'true' : 'false', SSID: match[2] === '(kosong)' ? '' : match[2], BeaconType: 'None' },
      synthetic: status === 'belum terbaca',
      fromBackend: true,
    });
  });
  const mergedWlans = [...backendWlans];
  wlans.forEach((wlan) => {
    const at = mergedWlans.findIndex((item) => item.idx === wlan.idx);
    if (at >= 0) mergedWlans[at] = { ...mergedWlans[at], ...wlan, synthetic: false };
    else mergedWlans.push(wlan);
  });
  const allWlans = withAllWlanSlots(mergedWlans, expectedMaxIdx);

  const hostByMac = {};
  Object.values(hostMap).forEach((host) => {
    if (host.MACAddress && host.HostName) {
      hostByMac[String(host.MACAddress).toUpperCase()] = host.HostName;
    }
  });

  const wlanByIdx = Object.fromEntries(allWlans.map((wlan) => [wlan.idx, wlan]));
  const associated = Object.values(assocMap)
    .map((item) => {
      const leaves = item.leaves;
      const wlan = wlanByIdx[item.wlan];
      // Older ZTE (e.g., F660) uses different casing/vendor leaf names than
      // newer ZTE (F670L), so match names case-insensitively and accept aliases.
      const pickLeaf = (names) => pickLeafValue(leaves, names);

      const mac = pickLeaf(aliases.mac) || '-';
      const hostName = hostByMac[String(mac).toUpperCase()] || '';
      const name = pickLeaf(aliases.name) || hostName || '';
      const rssi = pickLeaf(aliases.rssi);
      const noise = pickLeaf(aliases.noise);
      let snr = pickLeaf(aliases.snr);
      if (!snr && rssi && noise) {
        const rssiNum = toNumber(rssi);
        const noiseNum = toNumber(noise);
        if (rssiNum !== null && noiseNum !== null && rssiNum > noiseNum) {
          snr = String(Math.round(rssiNum - noiseNum));
        }
      }
      const radio = pickLeaf(aliases.radio) || (wlan ? wlan.band : '');
      const auth = pickLeaf(aliases.auth);
      const isConnected = auth === ''
        || auth === '1'
        || String(auth).toLowerCase() === 'true';
      // F660 does not expose per-client ClientMode; fall back to the WLAN slot's
      // Standard value (e.g. "b,g,n" -> 11n, "a,n,ac" -> 11ac).
      const mode = pickLeaf(aliases.mode) || (wlan ? wlan.standard : '');
      return {
        ...item,
        mac,
        ip: pickLeaf(aliases.ip),
        name,
        hostName,
        rssi,
        snr,
        radio: radio || '2.4GHz',
        mode: normalizeClientMode(mode),
        rate: pickLeaf(aliases.rate),
        auth,
        isConnected,
        ssid: wlan ? wlan.ssid : '',
      };
    })
    .sort((a, b) => a.wlan - b.wlan || a.idx - b.idx);

  // SSID aktif dihitung dari daftar gabungan (parameter + backend),
  // sama dengan daftar yang ditampilkan: klien bisa terpetakan ke slot
  // backend yang leaf parameternya belum terbaca, dan SSID itu tidak
  // boleh terhitung 0 aktif padahal ada kliennya.
  const activeWlans = allWlans.filter((wlan) => wlan.enabled && wlan.ssid);

  // Sebagian ONT (mis. ZTE F663NV3a) tidak membuka subtree
  // WLANConfiguration.N.AssociatedDevice.* dan hanya melaporkan TotalAssociations.
  // Daftar client WiFi yang sebenarnya tersedia di Hosts.Host.* dengan
  // InterfaceType 802.11 + Active=1, jadi pakai itu sebagai fallback.
  const loneActiveWlan = activeWlans.length === 1 ? activeWlans[0] : null;
  const activeBands = [...new Set(activeWlans.map((wlan) => wlan.band).filter(Boolean))];
  const onlyActiveBand = activeBands.length === 1 ? activeBands[0] : '';
  const seenMac = new Set(
    associated
      .map((client) => String(client.mac || '').toUpperCase())
      .filter((mac) => mac && mac !== '-'),
  );
  const hasAssociatedDevices = associated.some((client) => client.mac && client.mac !== '-');
  // Hosts.* hanya fallback bila subtree AssociatedDevice benar-benar tidak tersedia.
  // Jika AssociatedDevice sudah ada, daftar itu yang jadi sumber client WiFi aktif;
  // Hosts bisa berisi lease lama/nonaktif yang membuat jumlah client menggelembung.
  // Host WiFi aktif selalu digabung (MAC yang sudah ada dilewati di
  // bawah): AssociatedDevice sebagian vendor hanya memuat sebagian
  // klien, sehingga total klien 1 tetapi semua SSID terhitung 0.
  const wifiHosts = Object.values(hostMap)
      .filter((host) => isWifiHost(host) && isActiveHost(host))
      .sort((a, b) => a.idx - b.idx);

  wifiHosts.forEach((host) => {
    const mac = String(host.MACAddress || '-');
    const macKey = mac.toUpperCase();
    if (mac !== '-' && seenMac.has(macKey)) return;
    if (mac !== '-') seenMac.add(macKey);

    // Huawei HG8145V5 melaporkan client lewat Hosts.Host.* dengan
    // Layer2Interface menunjuk WLANConfiguration.N, plus X_HW_RSSI dan
    // NegotiatedRate di leaf host yang sama. Petakan semuanya, jangan
    // tampilkan kosong padahal parameternya ada.
    const layer2 = String(host.Layer2Interface || host['X_HW_Layer2Interface'] || '');
    const wlanMatch = layer2.match(/WLANConfiguration\.(\d+)/);
    const hostWlanIdx = wlanMatch ? parseInt(wlanMatch[1], 10) : null;
    const hostWlan = hostWlanIdx != null ? wlanByIdx[hostWlanIdx] : null;
    const pickHost = (names) => {
      for (const name of names) {
        const hit = Object.keys(host).find((k) => k.toLowerCase() === name.toLowerCase());
        if (hit && String(host[hit]).trim() !== '') return String(host[hit]);
      }
      return '';
    };
    associated.push({
      wlan: hostWlanIdx ?? (loneActiveWlan ? loneActiveWlan.idx : null),
      idx: host.idx,
      fromHost: true,
      mac,
      ip: host.IPAddress || '',
      name: host.HostName || '',
      hostName: host.HostName || '',
      rssi: pickHost(['X_HW_RSSI', 'RSSI', 'X_HW_AssociatedDeviceRssi']),
      snr: pickHost(['X_HW_SNR', 'SNR']),
      radio: hostWlan ? hostWlan.band : (loneActiveWlan ? loneActiveWlan.band : onlyActiveBand),
      mode: normalizeClientMode(pickHost(['X_HW_Mode', 'Mode', 'Standard']) || (hostWlan ? hostWlan.standard : '')),
      rate: pickHost(['NegotiatedRate', 'X_HW_NegotiatedRate', 'Rate', 'LastDataTransmitRate']),
      auth: '1',
      isConnected: true,
      ssid: hostWlan ? hostWlan.ssid : (loneActiveWlan ? loneActiveWlan.ssid : ''),
    });
  });

  // Satu MAC = satu klien: entri dobel (AssociatedDevice + Host, atau
  // dua slot saat roaming) tidak boleh membuat total beda dari jumlah
  // per SSID.
  const dedupedConnected = [];
  const seenConnectedMac = new Set();
  associated.filter((client) => client.isConnected).forEach((client) => {
    const key = String(client.mac || '').toUpperCase();
    if (key && key !== '-') {
      if (seenConnectedMac.has(key)) return;
      seenConnectedMac.add(key);
    }
    dedupedConnected.push(client);
  });

  const clientsByBand = { '2.4GHz': 0, '5GHz': 0, unknown: 0 };
  dedupedConnected.forEach((client) => {
    if (!client.radio) {
      clientsByBand.unknown += 1;
      return;
    }
    const band = shortBand(client.radio) === '5G' ? '5GHz' : '2.4GHz';
    clientsByBand[band] += 1;
  });

  // Kelompokkan client terhubung per slot SSID supaya Ringkasan dan tab
  // WLAN menampilkan siapa terhubung ke SSID mana, bukan hanya jumlah.
  // Client tanpa pemetaan slot yang jujur masuk kelompok terpisah.
  const clientsByWlan = {};
  const unmappedClients = [];
  dedupedConnected.forEach((client) => {
    if (client.wlan != null && wlanByIdx[client.wlan]) {
      (clientsByWlan[client.wlan] = clientsByWlan[client.wlan] || []).push(client);
    } else {
      unmappedClients.push(client);
    }
  });

  // Modem kadang hanya melaporkan jumlah klien per SSID
  // (TotalAssociations) tanpa detail kliennya. Jumlah per SSID memakai
  // angka terbesar antara detail terbaca dan laporan modem, dan total
  // klien mengikuti jumlah itu, supaya "1 klien" tidak pernah tampil
  // bersama semua SSID 0. Detail yang belum terbaca ditandai jujur.
  const clientCountByWlan = {};
  let reportedTotal = 0;
  allWlans.forEach((wlan) => {
    const reported = Number.parseInt(
      wlan.leaves?.TotalAssociations ?? wlan.leaves?.AssociatedDeviceNumberOfEntries ?? '', 10);
    const detail = (clientsByWlan[wlan.idx] || []).length;
    const detailAll = associated.filter((c) => c.wlan === wlan.idx).length;
    const reportedOnlyCount = Number.isFinite(reported) && reported > detailAll ? reported - detailAll : 0;
    const count = detail + reportedOnlyCount;
    clientCountByWlan[wlan.idx] = count;
    reportedTotal += count;
    // Klien yang hanya dilaporkan sebagai angka (tanpa detail) tetap
    // masuk distribusi band SSID-nya: total 1 tidak boleh tampil
    // bersama baris 2,4 GHz 0 dan 5 GHz 0.
    const reportedOnly = reportedOnlyCount;
    if (reportedOnly > 0) {
      const band = !wlan.band ? 'unknown'
        : shortBand(wlan.band) === '5G' ? '5GHz' : '2.4GHz';
      clientsByBand[band] += reportedOnly;
    }
  });
  // Total = klien terpetakan (detail/laporan modem) + klien detail yang
  // belum terpetakan, sama dengan jumlah baris band dan per SSID.
  const activeClientCount = reportedTotal + unmappedClients.length;

  return {
    wlans: allWlans,
    associated,
    activeWlans,
    clientsByBand,
    clientsByWlan,
    clientCountByWlan,
    unmappedClients,
    connectedClients: dedupedConnected,
    unauthenticatedClients: associated.filter((c) => !c.isConnected),
    reportedOnlyClientCount: Math.max(0, reportedTotal - (dedupedConnected.length - unmappedClients.length)),
    activeClientCount,
  };
}

export function bandBreakdownHtml(clientsByBand) {
  const count24 = Number(clientsByBand?.['2.4GHz'] || 0);
  const count5 = Number(clientsByBand?.['5GHz'] || 0);
  const unknown = Number(clientsByBand?.unknown || 0);

  const item = (label, count) => `
    <span class="band-item">
      <span class="band-label">${label}:</span>
      <strong class="band-count">${count}</strong>
      <span class="band-unit">${t('klien')}</span>
    </span>`;

  return `<span class="band-breakdown">${item('2.4 GHz', count24)}${item('5 GHz', count5)}${unknown > 0 ? item(t('Tanpa band'), unknown) : ''}</span>`;
}

export function clientDisplayName(client) {
  return client.name || client.hostName || t('Tanpa nama');
}

export function ssidClientListHtml(wifi, escFn) {
  const esc = escFn;
  const clientLine = (client) => {
    const bits = [
      client.mac && client.mac !== '-' ? client.mac : '',
      client.ip || '',
      client.radio ? shortBand(client.radio) : '',
      client.rssi !== '' && client.rssi != null ? `${client.rssi} dBm` : '',
      client.rate ? formatClientRate(client.rate) : '',
    ].filter(Boolean).join(' · ');
    return `<details class="ssid-client"><summary><strong>${esc(clientDisplayName(client))}</strong>${bits ? ` <small class="muted mono">${esc(bits)}</small>` : ''}</summary>
      <div class="muted fs-115 mono">MAC ${esc(client.mac || '-')} · IP ${esc(client.ip || '-')} · Band ${esc(shortBand(client.radio) || '-')} · RSSI ${client.rssi !== '' && client.rssi != null ? esc(client.rssi) + ' dBm' : '-'} · SNR ${client.snr !== '' && client.snr != null ? esc(client.snr) + ' dB' : '-'} · Mode ${esc(client.mode || '-')} · Rate ${esc(formatClientRate(client.rate))}</div></details>`;
  };
  const seenIdx = new Set();
  const groups = (wifi.wlans || []).filter((wlan) => {
    if (seenIdx.has(wlan.idx)) return false;
    seenIdx.add(wlan.idx);
    return true;
  }).map((wlan) => {
    const seenMac = new Set();
    const clients = (wifi.clientsByWlan?.[wlan.idx] || []).filter((client) => {
      const key = String(client.mac || '').toUpperCase();
      if (!key || key === '-') return true;
      if (seenMac.has(key)) return false;
      seenMac.add(key);
      return true;
    });
    const unauthHere = (wifi.unauthenticatedClients || []).filter((c) => c.wlan === wlan.idx).length;
    const status = wlan.synthetic
      ? ((clients.length || unauthHere) ? t('Nama SSID belum terbaca, kliennya terbaca') : t('Belum terbaca'))
      : wlan.enabled ? t('Aktif') : t('Nonaktif');
    const count = wifi.clientCountByWlan?.[wlan.idx] ?? clients.length;
    const meta = [shortBand(wlan.band), status, t('{count} klien', { count })].filter(Boolean).join(' · ');
    const reportedOnly = Math.max(0, count - clients.length);
    const body = (clients.length ? clients.map(clientLine).join('') : '')
      + (reportedOnly > 0 ? `<div class="muted fs-115">${t('Modem melaporkan {count} klien lagi di SSID ini, detail kliennya belum terbaca ACS.', { count: reportedOnly })}</div>` : '')
      + (unauthHere ? `<div class="muted fs-115">${t('{count} entri belum terautentikasi di slot ini tidak dihitung sebagai klien terhubung (baru mencoba masuk / ditolak modem).', { count: unauthHere })}</div>` : '')
      + (!clients.length && count === 0 && !unauthHere ? `<div class="muted fs-115">${t('Tidak ada klien terhubung')}</div>` : '');
    return `<div class="ssid-client-group">
      <div><strong>WLAN ${wlan.idx}: ${esc(wlan.ssid || t('(SSID kosong)'))}</strong> <small class="muted">${esc(meta)}</small></div>
      ${body}
    </div>`;
  }).join('');
  const unmapped = wifi.unmappedClients || [];
  const unmappedHtml = unmapped.length ? `<div class="ssid-client-group">
      <div><strong>Client belum terpetakan ke SSID</strong> <small class="muted">${unmapped.length} client · modem tidak melaporkan slot WLAN-nya</small></div>
      ${unmapped.map(clientLine).join('')}
    </div>` : '';
  const mappedCount = Object.values(wifi.clientCountByWlan || {}).reduce((a, b) => a + b, 0);
  const reconcile = unmapped.length
    ? `<div class="muted fs-115">${t('{total} klien terhubung: {mapped} terpetakan ke SSID, {unmapped} belum terpetakan (modem tidak melaporkan slot WLAN-nya).', { total: wifi.activeClientCount ?? (mappedCount + unmapped.length), mapped: mappedCount, unmapped: unmapped.length })}</div>`
    : '';
  return reconcile + groups + unmappedHtml || '<div class="muted fs-115">Belum ada slot SSID terbaca dari modem ini.</div>';
}
