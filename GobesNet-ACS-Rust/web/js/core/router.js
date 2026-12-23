import { state } from './state.js?v=0.3.22';

const FILTERS = new Set(['all', 'online', 'offline', 'crit', 'incomplete', 'zte', 'ciot', 'huawei', 'zicg', 'nokia', 'fiberhome', 'other']);
const SORTS = new Set(['pppoe_asc', 'serial_asc', 'online_first', 'rx_worst', 'inform_desc']);
const LIMITS = new Set([25, 50, 100]);
const DETAIL_TABS = new Set(['summary', 'wan', 'wlan', 'lan', 'user', 'diag', 'params', 'tasks']);
const ACS_TABS = new Set(['vparams', 'provisions', 'presets', 'files', 'tasks']);
const SIMPLE_PAGES = new Set(['dashboard', 'pusat', 'tv', 'devices', 'faults', 'olt', 'mikrotik', 'briefing', 'acs', 'settings', 'import', 'profiles']);

function parsePositiveInt(raw, fallback = 1) {
  const value = parseInt(raw || '', 10);
  return Number.isFinite(value) && value >= 1 ? value : fallback;
}

function safeDecode(value) {
  try {
    return decodeURIComponent(value);
  } catch (_) {
    return value;
  }
}

export function applyStateFromLocation() {
  const rawPath = window.location.pathname.replace(/\/+$/, '') || '/';
  const params = new URLSearchParams(window.location.search);

  if (rawPath === '/' || rawPath === '/dashboard') {
    state.page = 'dashboard';
    state.deviceId = null;
    return;
  }

  if (rawPath.startsWith('/devices/')) {
    const idPart = rawPath.slice('/devices/'.length);
    state.page = 'detail';
    state.deviceId = idPart ? safeDecode(idPart) : null;
    const tab = params.get('tab');
    state.tab = DETAIL_TABS.has(tab) ? tab : 'summary';
    return;
  }

  if (rawPath === '/devices') {
    state.page = 'devices';
    state.deviceId = null;
    state.devSearch = params.get('q') || '';
    const filter = params.get('filter');
    state.devFilter = FILTERS.has(filter) ? filter : 'all';
    const sort = params.get('sort');
    state.devSort = SORTS.has(sort) ? sort : 'pppoe_asc';
    state.devPage = parsePositiveInt(params.get('page'), 1);
    const limit = parseInt(params.get('limit') || '25', 10);
    state.devLimit = LIMITS.has(limit) ? limit : 25;
    return;
  }

  if (rawPath === '/acs') {
    state.page = 'acs';
    state.deviceId = null;
    const tab = params.get('tab');
    state.acsTab = ACS_TABS.has(tab) ? tab : 'vparams';
    return;
  }

  if (rawPath === '/faults') {
    state.page = 'faults';
    state.deviceId = null;
    state.faultPage = parsePositiveInt(params.get('page'), 1);
    return;
  }

  const simple = rawPath.slice(1);
  if (SIMPLE_PAGES.has(simple)) {
    state.page = simple;
    state.deviceId = null;
    if (simple === 'devices') {
      state.devSearch = '';
      state.devFilter = 'all';
      state.devSort = 'pppoe_asc';
      state.devPage = 1;
    }
    if (simple === 'pusat') {
      state.pusatRange = params.get('range') === '30' ? 30 : 7;
    }
    if (simple === 'mikrotik') {
      // Pilihan router/rentang/interface ikut URL: reload halaman
      // menampilkan analitik yang sama, tidak reset ke router pertama
      // + 1 jam seolah bagian lain hilang. Nilai basi (router/interface
      // sudah tidak ada) dikoreksi halaman MikroTik sesudah fetch.
      const routerId = parseInt(params.get('router') || '', 10);
      state.mtRouter = Number.isFinite(routerId) && routerId >= 1 ? routerId : null;
      const range = parseInt(params.get('range') || '', 10);
      state.mtRange = [3600, 86400, 604800, 2592000].includes(range) ? range : 3600;
      state.mtInterface = (params.get('interface') || '').slice(0, 80);
    }
    return;
  }

  state.page = 'dashboard';
  state.deviceId = null;
}

export function serializeStateToUrl() {
  const params = new URLSearchParams();
  let path = '/dashboard';

  switch (state.page) {
    case 'devices':
      path = '/devices';
      if (state.devSearch.trim()) params.set('q', state.devSearch.trim());
      if (state.devFilter !== 'all') params.set('filter', state.devFilter);
      if (state.devSort !== 'pppoe_asc') params.set('sort', state.devSort);
      if (state.devPage > 1) params.set('page', String(state.devPage));
      if (state.devLimit !== 25) params.set('limit', String(state.devLimit));
      break;
    case 'detail':
      path = state.deviceId ? `/devices/${encodeURIComponent(state.deviceId)}` : '/devices';
      if (state.deviceId && state.tab !== 'summary') params.set('tab', state.tab);
      break;
    case 'acs':
      path = '/acs';
      if (state.acsTab !== 'vparams') params.set('tab', state.acsTab);
      break;
    case 'pusat':
      path = '/pusat';
      if (state.pusatRange === 30) params.set('range', '30');
      break;
    case 'tv':
      path = '/tv';
      break;
    case 'olt':
      path = '/olt';
      break;
    case 'mikrotik':
      path = '/mikrotik';
      if (state.mtRouter) params.set('router', String(state.mtRouter));
      if (state.mtRange && state.mtRange !== 3600) params.set('range', String(state.mtRange));
      if (state.mtInterface) params.set('interface', state.mtInterface);
      break;
    case 'briefing':
      path = '/briefing';
      break;
    case 'faults':
      path = '/faults';
      if (state.faultPage > 1) params.set('page', String(state.faultPage));
      break;
    case 'settings':
      path = '/settings';
      break;
    case 'import':
      path = '/import';
      break;
    case 'profiles':
      path = '/profiles';
      break;
    default:
      path = '/dashboard';
  }

  const query = params.toString();
  return query ? `${path}?${query}` : path;
}

export function syncUrlFromState({ replace = false } = {}) {
  const target = serializeStateToUrl();
  const current = window.location.pathname + window.location.search;
  if (target === current) return;

  const targetPath = target.split('?')[0];
  if (replace || window.location.pathname === targetPath) {
    window.history.replaceState({}, '', target);
  } else {
    window.history.pushState({}, '', target);
  }
}
