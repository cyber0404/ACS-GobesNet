import { $, api, toast } from '../core/api.js?v=0.2.5';
import { logout } from '../core/auth.js?v=0.2.5';
import { state } from '../core/state.js?v=0.2.5';
import {
  formatPollInterval,
  setAutoPollEnabled,
  setAutoPollInterval,
} from '../core/status.js?v=0.2.5';
import { refresh } from '../core/actions.js?v=0.2.5';
import { setLanguage, t, toggleLanguage } from '../core/i18n.js?v=0.2.5';

function setSidebar(open) {
  document.body.classList.toggle('sidebar-open', open);
  const toggle = $('#sidebarToggle');
  if (toggle) toggle.setAttribute('aria-expanded', String(open));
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

  'global-search': async (el, event) => {
    if (event && event.key !== 'Enter') return;
    const q = el.value.trim();
    // Ikut cari ONU SmartOLT: cocok nama/SN/MAC -> buka SmartOLT tersaring.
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
