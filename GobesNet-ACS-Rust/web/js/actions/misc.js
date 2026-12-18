import { $, api, toast } from '../core/api.js?v=0.1.15';
import { state } from '../core/state.js?v=0.1.15';
import { refresh } from '../core/actions.js?v=0.1.15';
import { t } from '../core/i18n.js?v=0.1.15';

export const faultsActions = {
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
  'do-import': async () => {
    const url = $('#imp_url')?.value || '';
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
      toast(result.error || t('Impor gagal'), 'error');
    }
  },
};
