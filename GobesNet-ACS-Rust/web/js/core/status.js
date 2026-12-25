import { $ } from './api.js?v=0.3.31';
import { refresh } from './actions.js?v=0.3.31';
import { AUTO_POLL_OPTIONS, state } from './state.js?v=0.3.31';
import { t } from './i18n.js?v=0.3.31';

let autoPollTimer = null;

// Hemat data: muat ulang otomatis paling cepat 1 menit.
export function effectivePollMs() {
  return state.dataSaver ? Math.max(60000, state.autoPollMs) : state.autoPollMs;
}

export function formatPollInterval(ms) {
  return ms >= 60000
    ? t('{n} mnt', { n: Math.round(ms / 60000) })
    : t('{n} dtk', { n: Math.round(ms / 1000) });
}

function persistAutoPoll() {
  try {
    localStorage.setItem('rust_acs_auto_poll_on', String(state.autoPollOn));
    localStorage.setItem('rust_acs_auto_poll_ms', String(state.autoPollMs));
  } catch (_) {}
}

export function updateAutoPollUi() {
  const button = $('#autoPollBtn');
  const label = $('#autoPollLabel');
  const select = $('#dashRefreshSelect');
  const intervalLabel = formatPollInterval(effectivePollMs());

  if (button) {
    const held = state.page === 'devices' && state.selectedDeviceIds.size > 0;
    button.setAttribute('aria-pressed', String(state.autoPollOn && !held));
    // Mode TV adalah wallboard: selalu muat ulang otomatis 30 detik
    // dan tidak ikut Mode Manual. Label topbar wajib mengatakan itu,
    // bukan "Manual" yang bertabrakan dengan label TV (audit 0.3.22).
    const labelText = state.page === 'tv'
      ? t('Mode TV selalu muat ulang otomatis tiap 30 detik, tidak ikut Mode Manual. Pengaturan manual/otomatis berlaku untuk halaman lain.')
      : !state.autoPollOn
      ? t('Mode manual: halaman tidak muat ulang otomatis, data bisa basi. Klik untuk mengaktifkan muat ulang otomatis ({interval}).', { interval: intervalLabel })
      : held
        ? t('Muat ulang otomatis dijeda selama perangkat dipilih: data bisa basi. Klik untuk mematikan muat ulang otomatis.')
        : t('Jeda muat ulang otomatis ({interval})', { interval: intervalLabel });
    button.title = labelText;
    button.setAttribute('aria-label', labelText);
  }

  if (select) {
    select.value = String(state.autoPollOn ? state.autoPollMs : 0);
  }

  if (!button || !label) return;

  const selectedCount = state.selectedDeviceIds.size;
  const heldBySelection = state.page === 'devices' && selectedCount > 0;
  const paused = !state.autoPollOn || heldBySelection;

  button.classList.toggle('paused', paused);

  if (state.page === 'tv') {
    label.textContent = t('TV otomatis 30 dtk');
    button.classList.remove('paused');
  } else if (!state.autoPollOn) {
    // Label wajib terbaca sebagai mode, bukan sekadar kata "Manual"
    // yang bisa dikira tombol: data tidak diperbarui sendiri.
    label.textContent = t('Manual · tidak otomatis');
  } else if (heldBySelection) {
    label.textContent = t('Dijeda ({count} dipilih)', { count: selectedCount });
  } else {
    label.textContent = state.dataSaver
      ? t('Auto {interval} · hemat', { interval: intervalLabel })
      : t('Auto {interval}', { interval: intervalLabel });
  }
}

export function startAutoPoll() {
  if (autoPollTimer) clearTimeout(autoPollTimer);

  const tick = async () => {
    autoPollTimer = setTimeout(tick, effectivePollMs());
    if (!state.autoPollOn) return;
    // Hemat data: tab tersembunyi tidak mengambil data sama sekali.
    if (state.dataSaver && document.hidden) return;
    if (state.page === 'devices' && state.selectedDeviceIds.size > 0) return;
    if (document.querySelector('#view')?.getAttribute('aria-busy') === 'true') return;
    if (state.page === 'dashboard' || state.page === 'devices' || state.page === 'pusat') await refresh();
  };

  autoPollTimer = setTimeout(tick, effectivePollMs());
}

// Pilihan hemat data berubah dari panel Tampilan/palet: jadwalkan ulang.
window.addEventListener('ui-prefs-changed', () => {
  startAutoPoll();
  updateAutoPollUi();
});

export function setAutoPollEnabled(enabled) {
  state.autoPollOn = enabled;
  persistAutoPoll();
  startAutoPoll();
  updateAutoPollUi();
}

export function setAutoPollInterval(ms) {
  if (!AUTO_POLL_OPTIONS.some((option) => option.ms === ms)) return;

  if (ms === 0) {
    setAutoPollEnabled(false);
    return;
  }

  state.autoPollMs = ms;
  state.autoPollOn = true;
  persistAutoPoll();
  startAutoPoll();
  updateAutoPollUi();
}
