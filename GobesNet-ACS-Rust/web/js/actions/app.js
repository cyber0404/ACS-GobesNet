import { $, api, clearApiCache, toast } from '../core/api.js?v=0.3.28';
import { logout } from '../core/auth.js?v=0.3.28';
import { state } from '../core/state.js?v=0.3.28';
import {
  formatPollInterval,
  setAutoPollEnabled,
  setAutoPollInterval,
} from '../core/status.js?v=0.3.28';
import { refresh } from '../core/actions.js?v=0.3.28';
import { setLanguage, t, toggleLanguage } from '../core/i18n.js?v=0.3.28';
import { backendSearchTerms, deviceSearchFields, esc, parseWlanSsids, searchMatches } from '../core/utils.js?v=0.3.28';
import { disableThemeClockForManual } from '../core/ui-prefs.js?v=0.3.28';

function setSidebar(open) {
  document.body.classList.toggle('sidebar-open', open);
  const toggle = $('#sidebarToggle');
  if (toggle) toggle.setAttribute('aria-expanded', String(open));
}

let suggestTimer;
let suggestSeq = 0;
let oltSuggestCache = { at: 0, items: [] };
let suggestInFlight = null; // janji pencarian saran yang sedang jalan (Enter menunggu ini)

function hideSuggest() {
  clearTimeout(suggestTimer);
  suggestSeq += 1; // batalkan saran yang masih dalam perjalanan
  const box = $('#globalSearchSuggest');
  if (box) { box.hidden = true; box.innerHTML = ''; }
  $('#globalSearch')?.setAttribute('aria-expanded', 'false');
}

// Panah atas/bawah memindah tanda saran (berputar), Enter membuka yang ditandai.
function moveSuggest(dir) {
  const items = [...document.querySelectorAll('#globalSearchSuggest:not([hidden]) .global-suggest-item')];
  if (!items.length) return false;
  const cur = items.findIndex((item) => item.classList.contains('active'));
  const next = cur < 0
    ? (dir > 0 ? 0 : items.length - 1)
    : (cur + dir + items.length) % items.length;
  items.forEach((item, idx) => {
    item.classList.toggle('active', idx === next);
    item.setAttribute('aria-selected', String(idx === next));
  });
  items[next].scrollIntoView({ block: 'nearest' });
  return true;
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

window.__hideGlobalSuggest = hideSuggest;

export const appActions = {
  go: async (el) => {
    state.page = el.dataset.page || 'dashboard';
    if (el.dataset.tab) state.acsTab = el.dataset.tab;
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
    // Tema manual mematikan tema-ikut-jam agar tidak bertengkar.
    const clockWasOn = disableThemeClockForManual();
    const root = document.documentElement;
    const next = root.dataset.theme === 'dark' ? 'dim' : root.dataset.theme === 'dim' ? 'light' : 'dark';
    toast(t('Tema {theme}', { theme: next === 'dim' ? t('Redup') : next === 'light' ? t('Terang') : t('Gelap') })
      + (clockWasOn ? ` ${t('(tema ikut jam dimatikan)')}` : ''));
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

  // Muat ulang manual = paksa segar: cache frontend dibuang dan
  // halaman snapshot (Dasbor/Pusat/TV) meminta ?force=1 ke server.
  // Bila server tetap memberi snapshot basi, halaman menyatakannya
  // jujur + tombol coba lagi, bukan diam-diam menampilkan data lama.
  'reload-page': async () => {
    clearApiCache();
    await refresh({ skeleton: true, force: true });
  },

  'global-search-suggest': (el) => {
    const q = el.value.trim();
    clearTimeout(suggestTimer);
    if (!q) { hideSuggest(); return; }
    const seq = ++suggestSeq;
    // Umpan balik seketika: pengguna tahu pencarian berjalan, bukan diam.
    const box0 = $('#globalSearchSuggest');
    if (box0) {
      box0.innerHTML = `<span class="global-suggest-empty">${t('Mencari…')}</span>`;
      box0.hidden = false;
      el.setAttribute('aria-expanded', 'true');
    }
    const renderSuggest = (modemItems, onuItems, done, note = '') => {
      if (seq !== suggestSeq || $('#globalSearch')?.value.trim() !== q) return;
      const box = $('#globalSearchSuggest');
      if (!box) return;
      const items = [...modemItems, ...onuItems];
      if (!items.length) {
        box.innerHTML = `<span class="global-suggest-empty">${done
          ? (note || t('Tidak ada saran untuk "{q}". Enter untuk mencari di daftar perangkat.', { q: esc(q) }))
          : t('Mencari…')}</span>`
          + (done && note
            ? `<button type="button" class="global-suggest-item" data-action="global-search-retry"><strong>${esc(t('Coba cari lagi'))}</strong><small>${esc(t('Atau tekan Enter untuk mencari di daftar perangkat.'))}</small></button>`
            : '');
      } else {
        box.innerHTML = items.join('')
          + `<span class="global-suggest-hint">${done ? (note || t('Klik saran, atau ↑↓ pilih lalu Enter buka, Esc tutup.')) : t('Mencari…')}</span>`
          + (done && note
            ? `<button type="button" class="global-suggest-item" data-action="global-search-retry"><strong>${esc(t('Coba cari lagi'))}</strong></button>`
            : '');
        const first = box.querySelector('.global-suggest-item[data-action="global-search-pick"]');
        first?.classList.add('active');
        first?.setAttribute('aria-selected', 'true');
      }
      box.hidden = false;
      $('#globalSearch')?.setAttribute('aria-expanded', 'true');
    };
    suggestTimer = setTimeout(() => {
      suggestInFlight = (async () => {
      // Batas tunggu nyata: "Mencari…" tidak boleh menggantung tanpa
      // batas. Lewat batas tampil gagal jujur + tombol Coba lagi,
      // tidak pernah berubah jadi "tidak ada hasil".
      const renderSearchFailed = () => {
        if (seq !== suggestSeq || $('#globalSearch')?.value.trim() !== q) return;
        const box = $('#globalSearchSuggest');
        if (!box) return;
        box.innerHTML = `<span class="global-suggest-empty">${esc(t('Pencarian gagal, coba lagi — server belum menjawab, jadi hasilnya belum diketahui (bukan tidak ada hasil).'))}</span>`
          + `<button type="button" class="global-suggest-item" data-action="global-search-retry"><strong>${esc(t('Coba cari lagi'))}</strong><small>${esc(t('Atau tekan Enter untuk mencari di daftar perangkat.'))}</small></button>`;
        box.hidden = false;
        $('#globalSearch')?.setAttribute('aria-expanded', 'true');
      };
      // TMP5-ROFIQ harus ketemu walau tersimpan TMP5 ROFIQ/TMP5_ROFIQ/
      // TMP5ROFIQ/TMP5-ROFIQ@domain: ambil per potongan kata ke backend,
      // gabung tanpa dobel, saring ternormalisasi (nama/PPPoE/serial/SSID).
      const terms = backendSearchTerms(q);
      // Modem + ONU dicari PARALEL: sebelumnya berurutan sehingga
      // "Mencari…" bisa menggantung 8+8 detik. Kegagalan sebagian
      // dinyatakan jujur, tidak berubah jadi "tidak ada hasil".
      const oltPromise = Date.now() - oltSuggestCache.at <= 30000
        ? Promise.resolve({ items: oltSuggestCache.items, failed: false })
        : api('/api/olt', { timeoutMs: 12000 })
          .then((r) => {
            if (r?.items) oltSuggestCache = { at: Date.now(), items: r.items };
            return { items: r?.items || [], failed: !r?.items };
          })
          .catch(() => ({ items: [], failed: true }));
      const devResps = await Promise.all(terms.map((term) =>
        api(`/api/devices?page=1&limit=50&q=${encodeURIComponent(term)}`, { timeoutMs: 12000 }).catch(() => null)));
      if (seq !== suggestSeq || $('#globalSearch')?.value.trim() !== q) return;
      const devicesFailed = !devResps.some((r) => r && r.ok !== false);
      const byId = new Map();
      for (const r of devResps) {
        for (const item of r?.items || []) if (!byId.has(item.id)) byId.set(item.id, item);
      }
      // Satu kata (mis. ROFIQ): hasil yang backend kembalikan untuk
      // kata itu tidak dibuang penyaringan frontend — backend bisa
      // cocok lewat field yang tidak dikenal frontend. Penyaringan
      // ternormalisasi hanya untuk gabungan multi-potongan.
      // Hasil backend ditampilkan apa adanya: penyaringan frontend
      // hanya mengurutkan yang paling cocok ke atas, tidak membuang
      // hasil backend (backend bisa cocok lewat bidang yang tidak
      // dikenal frontend; membuangnya = "Tidak ada saran" palsu).
      const modemItems = [...byId.values()]
        .sort((a, b) => Number(searchMatches(q, deviceSearchFields(b)))
          - Number(searchMatches(q, deviceSearchFields(a))))
        .slice(0, 6).map((d) => {
        const ssids = parseWlanSsids(d).map((x) => x.name);
        const label = d.customer_name || d.pppoe_username || d.serial_number || d.id;
        return `<button type="button" class="global-suggest-item" role="option" aria-selected="false" data-action="global-search-pick" data-kind="modem" data-id="${esc(d.id)}" data-label="${esc(label)}">
          <strong>${esc(label)}</strong>
          <small>${t('Modem')} · ${esc(d.model_name || d.product_class || '-')} · ${esc(d.serial_number || '-')}${ssids.length ? ` · SSID ${esc(ssids.join(' • '))}` : ''}</small>
        </button>`;
      });
      if (!devicesFailed) renderSuggest(modemItems, [], false);
      const olt = await oltPromise;
      if (seq !== suggestSeq || $('#globalSearch')?.value.trim() !== q) return;
      if (devicesFailed && olt.failed) { renderSearchFailed(); return; }
      const onuItems = olt.items
        .filter((o) => searchMatches(q, [o.name, o.mac, o.pppoe_username, o.serial_number, o.odp_name, o.customer_name]))
        .slice(0, 4)
        .map((o) => `<button type="button" class="global-suggest-item" role="option" aria-selected="false" data-action="global-search-pick" data-kind="onu" data-q="${esc(o.mac || o.name || q)}" data-label="${esc(o.name || o.mac || q)}"${o.name_warning ? ` title="${esc(o.name_warning)}"` : ''}>
          <strong>${esc(o.name || o.mac || '-')}</strong>
          <small>ONU SmartOLT · ${esc(o.mac || '-')} · PON ${esc(o.pon_port ?? '-')}${o.name_mismatch ? ` · ${esc(t('nama beda'))} (${esc(o.pppoe_username || '-')})` : ''}</small>
        </button>`);
      const partialNote = devicesFailed
        ? t('Pencarian gagal, coba lagi — pencarian modem belum dijawab server, jadi hasil modem belum diketahui (bukan tidak ada hasil); hasil ONU di bawah bila ada.')
        : olt.failed
          ? t('Pencarian ONU gagal, coba lagi — server belum menjawab, jadi hasil ONU belum diketahui; hasil modem di atas tetap ditampilkan apa adanya.')
          : '';
      renderSuggest(modemItems, onuItems, true, partialNote);
      })();
    }, 200);
  },

  'global-search-pick': async (el) => { await pickSuggestion(el); },

  'global-search-retry': () => {
    const input = $('#globalSearch');
    if (input) appActions['global-search-suggest'](input);
  },

  'global-search': async (el, event) => {
    if (event?.key === 'ArrowDown' || event?.key === 'ArrowUp') {
      event.preventDefault();
      moveSuggest(event.key === 'ArrowDown' ? 1 : -1);
      return;
    }
    if (event?.key === 'Escape') { hideSuggest(); return; }
    if (event && event.key !== 'Enter') return;
    const q = el.value.trim();
    const pickFirst = () => document.querySelector('#globalSearchSuggest:not([hidden]) .global-suggest-item.active[data-action="global-search-pick"]')
      || document.querySelector('#globalSearchSuggest:not([hidden]) .global-suggest-item[data-action="global-search-pick"]');
    // Enter memilih saran yang ditandai (panah/hover), bukan selalu yang pertama.
    let picked = pickFirst();
    if (!picked && q && suggestInFlight) {
      // Enter ditekan selagi "Mencari…": tunggu pencarian itu selesai
      // lalu buka hasil pertama, jangan lompat ke Perangkat 0 hasil.
      await suggestInFlight.catch(() => {});
      if (el.value.trim() !== q) return;
      picked = pickFirst();
    }
    if (picked) { await pickSuggestion(picked); return; }
    if (document.querySelector('#globalSearchSuggest:not([hidden]) [data-action="global-search-retry"]')) {
      appActions['global-search-retry']();
      return;
    }
    hideSuggest();
    if (q) {
      try {
        const r = await api('/api/olt', { timeoutMs: 12000 });
        const hit = (r.items || []).some((o) => searchMatches(q, [o.name, o.mac, o.pppoe_username, o.odp_name]));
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
