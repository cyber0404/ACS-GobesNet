import { t } from './i18n.js?v=0.3.35';

function readLocalStorage(key, fallback) {
  try {
    return localStorage.getItem(key) || fallback;
  } catch (_) {
    return fallback;
  }
}

const savedDevLimit = parseInt(readLocalStorage('dev_limit', '25'), 10);
const devLimit = [25, 50, 100].includes(savedDevLimit) ? savedDevLimit : 25;

export const AUTO_POLL_OPTIONS = [
  { ms: 0, label: t('Manual') },
  { ms: 5000, label: t('{n} dtk', { n: 5 }) },
  { ms: 10000, label: t('{n} dtk', { n: 10 }) },
  { ms: 15000, label: t('{n} dtk', { n: 15 }) },
  { ms: 30000, label: t('{n} dtk', { n: 30 }) },
  { ms: 60000, label: t('{n} mnt', { n: 1 }) },
  { ms: 300000, label: t('{n} mnt', { n: 5 }) },
];

const pollValues = AUTO_POLL_OPTIONS.map((option) => option.ms);
const savedPollMs = parseInt(readLocalStorage('rust_acs_auto_poll_ms', '15000'), 10);
const autoPollMs = pollValues.includes(savedPollMs) && savedPollMs > 0 ? savedPollMs : 15000;
const autoPollOn = readLocalStorage('rust_acs_auto_poll_on', 'true') !== 'false';
// Hemat data: pilihan tersimpan menang; belum pernah memilih mengikuti
// sinyal Save-Data browser bila ada.
const savedDataSaver = readLocalStorage('rust_acs_data_saver', '');
const dataSaver = savedDataSaver === 'true'
  || (savedDataSaver === '' && typeof navigator !== 'undefined' && Boolean(navigator.connection?.saveData));

export const state = {
  page: 'dashboard',
  deviceId: null,
  tab: 'summary',
  acsTab: 'vparams',
  autoPollOn,
  autoPollMs,
  dataSaver,
  acsSearch: '',
  oltSearch: '', oltFilterOlt: '', oltPort: '', oltStatus: '', oltSort: 'rx_asc',
  devSort: readLocalStorage('dev_sort', 'pppoe_asc'),
  devPage: 1,
  devLimit,
  selectedDeviceIds: new Set(),
  devViewMode: readLocalStorage('rust_acs_dev_view', 'matrix'),
  devFilter: 'all',
  devSearch: '',
  faultPage: 1,
  pusatRange: 7,
  mtRange: 3600,
  mtRouter: null,
  mtInterface: '',
  user: '',
  userName: '',
  userTitle: '',
  role: 'admin',
  faultSearch: '',
  faultLimit: 25,
  acsTaskPage: 1,
  acsTaskLimit: 25,
  acsPresets: [],
  acsProvisions: [],
  acsVparams: [],
  detectedUserPaths: [],
  paramFilter: '',
  paramPage: 1,
  paramDeviceId: null,
  // Rincian di bawah INFO tertutup secara bawaan supaya tab INFO
  // muat satu layar pendek (1366x543); tetap bisa dibuka satu-satu.
  detailSections: {
    deviceInfo: false,
    connection: false,
    optical: false,
    wifi: false,
  },
};

export const pageTitles = {
  dashboard: t('Dasbor'),
  pusat: t('Pusat Kendali'),
  tv: t('Mode TV NOC'),
  devices: t('Daftar modem pelanggan'),
  detail: t('Detail modem'),
  acs: t('Aturan otomatis (ACS)'),
  faults: t('Gangguan'),
  olt: t('SmartOLT (OLT & sinyal modem)'),
  mikrotik: t('MikroTik (trafik, PPPoE & voucher)'),
  briefing: t('Briefing Harian'),
  settings: t('Pengaturan'),
  import: t('Pindah data GenieACS'),
  profiles: t('Profil merek modem'),
};
