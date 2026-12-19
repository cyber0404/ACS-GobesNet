import { $, api, toast } from '../core/api.js?v=0.2.7';
import { logout } from '../core/auth.js?v=0.2.7';
import { state } from '../core/state.js?v=0.2.7';
import {
  formatPollInterval,
  setAutoPollEnabled,
  setAutoPollInterval,
} from '../core/status.js?v=0.2.7';
import { refresh } from '../core/actions.js?v=0.2.7';
import { setLanguage, t, toggleLanguage } from '../core/i18n.js?v=0.2.7';
import { esc } from '../core/utils.js?v=0.2.7';

function setSidebar(open) {
  document.body.classList.toggle('sidebar-open', open);
  const toggle = $('#sidebarToggle');
  if (toggle) toggle.setAttribute('aria-expanded', String(open));
}

let suggestTimer;
let suggestSeq = 0;

function hideSuggest() {
  const box = $('#globalSearchSuggest');
  if (box) { box.hidden = true; box.innerHTML = ''; }
}

async function pickSuggestion(el) {
  hideSuggest();
  const input = $('#globalSearch');
  if (input) input.value = el.dataset.label || input.value;
  if (el.dataset.kind === 'onu') {
    Object.assign(state, { oltSearch: el.dataset.q || '', oltFilterOlt: '', oltPort: '', oltStatus: '', page: 'olt', deviceId: null });
    await refresh({ skeleton: true });
    return;
  }
  state.page = 'detail';
  state.deviceId = el.dataset.id;
  state.tab = 'summary';
  await refresh({ skeleton: true });
}

export const appActions = {
  go: async (el) => {
    state.page = el.dataset.page || 'dashboard';
    state.deviceId = null;
    setSidebar(false);
    await refresh({ skeleton: true });
  },

  'toggle-sidebar': () => {
    setSidebar(!document.body.classList.contains('sidebar-open'));
  },

  'close-sidebar': () => {
    setSidebar(false);
  },

  'toggle-theme': () => {
    const root = document.documentElement;
    const next = root.dataset.theme === 'dark' ? 'dim' : root.dataset.theme === 'dim' ? 'light' : 'dark';
    toast(t('Tema {theme}', { theme: next === 'dim' ? t('Redup') : next === 'light' ? t('Terang') : t('Gelap') }));
    root.dataset.theme = next;
    try {
      localStorage.setItem('rust_acs_theme', next);
    } catch (_) {}
  },

  'toggle-auto-poll': () => {
    const enabled = !state.autoPollOn;
    setAutoPollEnabled(enabled);
    toast(enabled
      ? t('Muat ulang otomatis {interval} aktif', { interval: formatPollInterval(state.autoPollMs) })
      : t('Muat ulang otomatis dijeda'));
  },

  'set-auto-poll-interval': (el) => {
    const ms = parseInt(el.value, 10);
    if (!Number.isFinite(ms)) return;

    setAutoPollInterval(ms);
    toast(ms === 0
      ? t('Muat ulang otomatis dimatikan (refresh manual)')
      : t('Muat ulang otomatis tiap {interval}', { interval: formatPollInterval(ms) }));
  },

  'toggle-language': () => {
    setLanguage(toggleLanguage());
    window.location.reload();
  },

  'reload-page': async () => {
    await refresh({ skeleton: true });
  },

  'global-search-suggest': (el) => {
    const q = el.value.trim();
    clearTimeout(suggestTimer);
    if (q.length < 2) { hideSuggest(); return; }
    const seq = ++suggestSeq;
    suggestTimer = setTimeout(async () => {
      const [devResp, oltResp] = await Promise.all([
        api(`/api/devices?page=1&limit=6&q=${encodeURIComponent(q)}`).catch(() => null),
        api('/api/olt').catch(() => null),
      ]);
      if (seq !== suggestSeq || $('#globalSearch')?.value.trim() !== q) return;
      const needle = q.toLowerCase();
      const modemItems = (devResp?.items || []).slice(0, 6).map((d) => {
        const ssids = (d.wlan_ssids && d.wlan_ssids.length ? d.wlan_ssids : [d.wlan_ssid]).filter(Boolean);
        const label = d.pppoe_username || d.serial_number || d.id;
        return `<button type="button" class="global-suggest-item" role="option" data-action="global-search-pick" data-kind="modem" data-id="${esc(d.id)}" data-label="${esc(label)}">
          <strong>${esc(label)}</strong>
          <small>${t('Modem')} · ${esc(d.model_name || d.product_class || '-')} · ${esc(d.serial_number || '-')}${ssids.length ? ` · SSID ${esc(ssids.join(' • '))}` : ''}</small>
        </button>`;
      });
      const onuItems = (oltResp?.items || [])
        .filter((o) => `${o.name || ''} ${o.mac || ''} ${o.pppoe_username || ''} ${o.serial_number || ''}`.toLowerCase().includes(needle))
        .slice(0, 4)
        .map((o) => `<button type="button" class="global-suggest-item" role="option" data-action="global-search-pick" data-kind="onu" data-q="${esc(o.mac || o.name || q)}" data-label="${esc(o.name || o.mac || q)}">
          <strong>${esc(o.name || o.mac || '-')}</strong>
          <small>ONU SmartOLT · ${esc(o.mac || '-')} · PON ${esc(o.pon_port ?? '-')}</small>
        </button>`);
      const items = [...modemItems, ...onuItems];
      const box = $('#globalSearchSuggest');
      if (!box) return;
      if (!items.length) {
        box.innerHTML = `<span class="global-suggest-empty">${t('Tidak ada saran untuk "{q}". Enter untuk mencari di daftar perangkat.', { q: esc(q) })}</span>`;
      } else {
        box.innerHTML = items.join('')
          + `<span class="global-suggest-hint">${t('Enter membuka saran pertama yang ditandai.')}</span>`;
        box.querySelector('.global-suggest-item')?.classList.add('active');
      }
      box.hidden = false;
    }, 250);
  },

  'global-search-pick': async (el) => { await pickSuggestion(el); },

  'global-search': async (el, event) => {
    if (event && event.key !== 'Enter') return;
    const q = el.value.trim();
    // Enter memilih saran pertama bila dropdown saran sedang tampil.
    const first = document.querySelector('#globalSearchSuggest:not([hidden]) .global-suggest-item');
    if (first) { await pickSuggestion(first); return; }
    hideSuggest();
    if (q) {
      try {
        const r = await api('/api/olt');
        const needle = q.toLowerCase();
        const hit = (r.items || []).some((o) => `${o.name} ${o.mac}`.toLowerCase().includes(needle));
        if (hit) {
          Object.assign(state, { oltSearch: q, oltFilterOlt: '', oltPort: '', oltStatus: '', page: 'olt', deviceId: null });
          await refresh({ skeleton: true });
          return;
        }
      } catch { /* lanjut pencarian perangkat */ }
    }
    state.devSearch = q; state.devFilter = 'all'; state.devPage = 1; state.page = 'devices'; state.deviceId = null;
    await refresh({ skeleton: true });
  },
  logout: async () => {
    await logout();
    toast(t('Anda telah keluar'));
  },
};
