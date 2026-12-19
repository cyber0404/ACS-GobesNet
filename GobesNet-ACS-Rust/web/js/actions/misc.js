import { $, api, toast } from '../core/api.js?v=0.2.9';
import { state } from '../core/state.js?v=0.2.9';
import { refresh } from '../core/actions.js?v=0.2.9';
import { t } from '../core/i18n.js?v=0.2.9';
import { esc } from '../core/utils.js?v=0.2.9';

let faultTimer;
export const faultsActions = {
  'search-faults': (el) => { state.faultSearch = el.value; state.faultPage = 1; clearTimeout(faultTimer); faultTimer = setTimeout(() => refresh(), 300); },
  'clear-faults': async () => {
    if (!confirm(t('Hapus semua riwayat fault?'))) return;

    const result = await api('/api/faults', { method: 'DELETE' });
    if (result.ok) {
      state.faultPage = 1;
      toast(t('{count} fault dibersihkan', { count: result.deleted }));
      await refresh();
    } else {
      toast(result.error || t('Gagal membersihkan fault'), 'error');
    }
  },

  'set-fault-page': async (el) => {
    const page = parseInt(el.dataset.page || '1', 10);
    if (!Number.isFinite(page) || page < 1 || page === state.faultPage) return;
    state.faultPage = page;
    await refresh({ skeleton: true });
  },

  'set-fault-limit': async (el) => {
    const limit = parseInt(el.value || '25', 10);
    if (![25, 50, 100].includes(limit)) return;
    state.faultLimit = limit;
    state.faultPage = 1;
    await refresh({ skeleton: true });
  },
};

export const importActions = {
  'preview-import': async () => {
    const url = $('#imp_url')?.value || '';
    const box = $('#importPreview');
    if (box) { box.className = 'result-text'; box.textContent = t('Memuat pratinjau…'); }
    const r = await api('/api/import/genieacs/preview', { method: 'POST', body: JSON.stringify({ nbi_url: url }) });
    if (box) box.className = 'result-text' + (r.ok ? '' : ' text-danger');
    if (box) box.innerHTML = r.ok
      ? `<strong>${r.devices} perangkat</strong> (${r.new} baru, ${r.existing} sudah ada) · ${r.presets} preset · ${r.provisions} provision · ${r.virtual_parameters} virtual parameter<br>${(r.sample||[]).map(x=>`${esc(x.manufacturer||'')} ${esc(x.model||'')} ${esc(x.serial||'')}`).join('<br>')}`
      : (r.error || t('Pratinjau gagal'));
  },

  'do-import': async () => {
    const url = $('#imp_url')?.value || '';
    if (!confirm(t('Impor sekarang dari {url}? Data perangkat yang sama akan diperbarui.', { url }))) return;
    toast(t('Mengimpor perangkat ONT, preset, provision, dan virtual parameter...'));

    const result = await api('/api/import/genieacs', {
      method: 'POST',
      body: JSON.stringify({ nbi_url: url }),
    });

    if (result.ok) {
      toast(t('Berhasil impor {count} ONT beserta preset/provision/vparam', { count: result.imported }));
      state.page = 'dashboard';
      state.deviceId = null;
      await refresh();
    } else {
      const box = $('#importPreview');
      if (box) { box.className = 'result-text text-danger'; box.textContent = result.error || t('Impor gagal'); }
      toast(result.error || t('Impor gagal'), 'error');
    }
  },
};
