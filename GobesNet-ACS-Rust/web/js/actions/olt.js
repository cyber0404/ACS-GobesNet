import { $, api, toast } from '../core/api.js?v=0.1.18';
import { refresh } from '../core/actions.js?v=0.1.18';
import { t } from '../core/i18n.js?v=0.1.18';

async function poll(path) {
  const box = $('#oltRes');
  if (box) box.textContent = t('Polling OLT…');
  const r = await api(path, { method: 'POST' });
  if (r.ok) {
    toast(t('SmartOLT: {count} ONU terbaca', { count: r.count }));
    await refresh();
  } else {
    if (box) { box.textContent = r.error || t('Polling OLT gagal'); box.className = 'result-text text-danger'; }
    toast(r.error || t('Polling OLT gagal'), 'error');
  }
}

export const oltActions = {
  'olt-poll': () => poll('/api/olt/poll'),
  'olt-test': () => poll('/api/olt/test'),
  'olt-filter': () => {
    const q = ($('#oltSearch')?.value || '').trim().toLowerCase();
    const port = $('#oltPort')?.value || '';
    const status = $('#oltStatus')?.value || '';
    let shown = 0;
    document.querySelectorAll('[data-olt-row]').forEach((row) => {
      const ok = (!q || row.dataset.search.includes(q))
        && (!port || row.dataset.port === port)
        && (!status || row.dataset.status === status);
      row.hidden = !ok;
      if (ok) shown += 1;
    });
    const count = $('#oltCount');
    if (count) count.textContent = `${shown} ONU`;
  },
};
