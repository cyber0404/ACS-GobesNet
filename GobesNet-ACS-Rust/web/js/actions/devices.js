import { $, api, confirmDialog, setPageLoading, toast } from '../core/api.js?v=0.3.37';
import { state } from '../core/state.js?v=0.3.37';
import { updateAutoPollUi } from '../core/status.js?v=0.3.37';
import { refresh } from '../core/actions.js?v=0.3.37';
import { t } from '../core/i18n.js?v=0.3.37';

let searchTimer;

export function updateBulkDevButton() {
  const count = state.selectedDeviceIds.size;
  const button = $('#bulkDelDevBtn');
  const counter = $('#bulkDelDevCnt');

  if (button) button.hidden = count === 0;
  if (counter) counter.textContent = String(count);

  updateAutoPollUi();
}

function closeTagDialog() {
  const dialog = $('#tagDialog');
  if (!dialog) return;
  if (typeof dialog.close === 'function') dialog.close();
  else dialog.removeAttribute('open');
}

async function saveTag(deviceId, tag) {
  const result = await api(`/api/devices/${encodeURIComponent(deviceId)}/tags`, {
    method: 'POST',
    body: JSON.stringify({ tag }),
  });

  if (result.ok) {
    closeTagDialog();
    toast(t('Tag "{tag}" ditambahkan', { tag }));
    await refresh();
    return true;
  }

  const errorEl = $('#tagDialogError');
  if (errorEl) errorEl.textContent = result.error || t('Gagal menambahkan tag');
  return false;
}

function openTagDialog(deviceId, label) {
  const dialog = $('#tagDialog');
  if (!dialog) {
    const tag = prompt(t('Tambah tag untuk {target}:', { target: label || deviceId }));
    if (tag && tag.trim()) saveTag(deviceId, tag.trim());
    return;
  }

  dialog.dataset.deviceId = deviceId;
  const target = $('#tagDialogTarget');
  if (target) target.textContent = label ? t('Perangkat: {label}', { label }) : '';
  const input = $('#tagDialogInput');
  if (input) input.value = '';
  const errorEl = $('#tagDialogError');
  if (errorEl) errorEl.textContent = '';
  dialog.onclick = (event) => {
    if (event.target === dialog) closeTagDialog();
  };

  if (typeof dialog.showModal === 'function') dialog.showModal();
  else dialog.setAttribute('open', '');
  setTimeout(() => input?.focus(), 30);
}

export const deviceActions = {
  'open-device': async (el) => {
    state.page = 'detail';
    state.deviceId = el.dataset.id;
    state.tab = 'summary';
    state.detailSections = {
      deviceInfo: false,
      connection: false,
      optical: false,
      wifi: false,
    };
    await refresh({ skeleton: true });
  },

  'filter-devices': async (el) => {
    state.devFilter = el.dataset.filter || 'all';
    state.selectedDeviceIds.clear();
    state.devPage = 1;
    await refresh({ skeleton: true });
  },

  'set-device-page': async (el) => {
    const page = parseInt(el.dataset.page || '1', 10);
    if (!Number.isFinite(page) || page < 1 || page === state.devPage) return;
    state.devPage = page;
    await refresh({ skeleton: true });
  },

  'set-device-limit': async (el) => {
    const limit = parseInt(el.value || '25', 10);
    if (![25, 50, 100].includes(limit)) return;
    state.devLimit = limit;
    state.devPage = 1;
    try {
      localStorage.setItem('dev_limit', String(limit));
    } catch (_) {}
    await refresh({ skeleton: true });
  },

  'set-device-view': async (el) => {
    state.devViewMode = el.dataset.mode || 'matrix';
    try {
      localStorage.setItem('rust_acs_dev_view', state.devViewMode);
    } catch (_) {}
    await refresh({ skeleton: true });
  },

  'sort-devices': async (el) => {
    state.devSort = el.value;
    state.selectedDeviceIds.clear();
    state.devPage = 1;
    try {
      localStorage.setItem('dev_sort', state.devSort);
    } catch (_) {}
    await refresh({ skeleton: true });
  },

  'search-devices': (el) => {
    state.devSearch = el.value;
    state.selectedDeviceIds.clear();
    state.devPage = 1;
    setPageLoading(true, { resultsSelector: '#devicesResults' });
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => refresh(), 250);
  },

  'toggle-all-devices': (el) => {
    document.querySelectorAll('.chk-dev').forEach((checkbox) => {
      checkbox.checked = el.checked;
      if (el.checked) state.selectedDeviceIds.add(checkbox.value);
      else state.selectedDeviceIds.delete(checkbox.value);
    });
    updateBulkDevButton();
  },

  'toggle-device': (el) => {
    const id = el.dataset.id || el.value;
    if (el.checked) state.selectedDeviceIds.add(id);
    else state.selectedDeviceIds.delete(id);
    updateBulkDevButton();
  },

  'bulk-delete-devices': async () => {
    const ids = [...state.selectedDeviceIds];
    if (ids.length === 0) return;
    if (!await confirmDialog({ title: t('Hapus perangkat terpilih?'), message: t('{count} perangkat ONT terpilih akan dihapus dari database ACS.', { count: ids.length }), confirmLabel: t('Yakin hapus') })) return;

    const result = await api('/api/devices/bulk-delete', {
      method: 'POST',
      body: JSON.stringify({ ids }),
    });

    if (result.ok) {
      state.selectedDeviceIds.clear();
      toast(t('{count} perangkat ONT dihapus', { count: result.deleted }));
      await refresh();
    } else {
      toast(result.error || t('Gagal menghapus perangkat'), 'error');
    }
  },

  'delete-device': async (el) => {
    const id = el.dataset.id;
    const label = el.dataset.label || id;
    if (!await confirmDialog({ title: t('Hapus perangkat ini?'), message: t('Perangkat ONT "{label}" akan dihapus dari database ACS.', { label }), confirmLabel: t('Yakin hapus') })) return;

    const result = await api('/api/devices/' + encodeURIComponent(id), { method: 'DELETE' });
    if (result.ok) {
      state.selectedDeviceIds.delete(id);
      toast(t('Perangkat ONT dihapus'));
      await refresh();
    } else {
      toast(result.error || t('Gagal menghapus perangkat'), 'error');
    }
  },

  'summon-device': async (el) => {
    const id = el.dataset.id;
    toast(t('Mengirim Connection Request...'));
    const result = await api(`/api/devices/${encodeURIComponent(id)}/summon`, { method: 'POST' });
    if (result.ok) toast(result.message || t('Summon dikirim'));
    else toast(result.error || t('Summon gagal'), 'error');
  },

  'add-device-tag': (el) => {
    openTagDialog(el.dataset.id, el.dataset.label || '');
  },

  'close-tag-dialog': () => {
    closeTagDialog();
  },

  'save-device-tag': async () => {
    const dialog = $('#tagDialog');
    const input = $('#tagDialogInput');
    const errorEl = $('#tagDialogError');
    const deviceId = dialog?.dataset.deviceId;
    const tag = (input?.value || '').trim();

    if (!deviceId) return;
    if (!tag) {
      if (errorEl) errorEl.textContent = t('Nama tag wajib diisi');
      input?.focus();
      return;
    }

    if (errorEl) errorEl.textContent = '';
    await saveTag(deviceId, tag);
  },
};
