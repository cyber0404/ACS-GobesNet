import { $, api, confirmDialog, toast } from '../core/api.js?v=0.3.27';
import { state } from '../core/state.js?v=0.3.27';
import { refresh } from '../core/actions.js?v=0.3.27';
import { t } from '../core/i18n.js?v=0.3.27';
import { esc } from '../core/utils.js?v=0.3.27';

let faultTimer;
export const faultsActions = {
  'search-faults': (el) => { state.faultSearch = el.value; state.faultPage = 1; clearTimeout(faultTimer); faultTimer = setTimeout(() => refresh(), 300); },
  'clear-faults': async () => {
    if (!await confirmDialog({ title: t('Hapus riwayat gangguan?'), message: t('Semua riwayat fault akan dihapus.'), confirmLabel: t('Yakin hapus') })) return;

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

// Validasi alamat impor sama di tombol dan saat klik: wajib
// http/https, ada alamat server, tanpa nama pengguna/kata sandi,
// tanda tanya, atau pagar. Kosong/tidak valid = tombol nonaktif.
function validateImportUrl(raw) {
  const url = String(raw || '').trim().replace(/\/+$/, '');
  if (!url) return { ok: false, url, error: t('Isi dulu alamat jalur data (NBI) server GenieACS lama.') };
  let parsed;
  try { parsed = new URL(url); } catch (_) {
    return { ok: false, url, error: t('Alamat tidak valid. Contoh: http://192.168.1.10:7557') };
  }
  if (!['http:', 'https:'].includes(parsed.protocol) || !parsed.hostname) {
    return { ok: false, url, error: t('Alamat harus diawali http:// atau https:// dan memuat alamat server. Contoh: http://192.168.1.10:7557') };
  }
  if (parsed.username || parsed.password) {
    return { ok: false, url, error: t('Alamat tidak boleh memuat nama pengguna/kata sandi.') };
  }
  if (parsed.search || parsed.hash) {
    return { ok: false, url, error: t('Alamat tidak boleh memuat tanda tanya (?) atau pagar (#).') };
  }
  return { ok: true, url, error: '' };
}

function syncImportButtons() {
  const input = $('#imp_url');
  const check = validateImportUrl(input?.value || '');
  document.querySelectorAll('[data-import-btn]').forEach((btn) => { btn.disabled = !check.ok; });
  const err = $('#imp_url_error');
  if (err) {
    const show = Boolean(input?.value.trim()) && !check.ok;
    err.hidden = !show;
    err.textContent = show ? check.error : '';
  }
  if (input) input.setAttribute('aria-invalid', String(Boolean(input.value.trim()) && !check.ok));
  return check;
}

export const importActions = {
  'sync-import-buttons': () => { syncImportButtons(); },

  'preview-import': async () => {
    const check = syncImportButtons();
    if (!check.ok) { toast(check.error, 'error'); return; }
    const url = check.url;
    const box = $('#importPreview');
    if (box) { box.className = 'result-text'; box.textContent = t('Memuat pratinjau…'); }
    const r = await api('/api/import/genieacs/preview', { method: 'POST', body: JSON.stringify({ nbi_url: url }) });
    if (box) box.className = 'result-text' + (r.ok ? '' : ' text-danger');
    if (box) box.innerHTML = r.ok
      ? `<strong>${r.devices} ${t('perangkat')}</strong> (${r.new} ${t('baru')}, ${r.existing} ${t('sudah ada')}) · ${r.presets} ${t('aturan siap pakai (preset)')} · ${r.provisions} ${t('perintah otomatis (provision)')} · ${r.virtual_parameters} ${t('data buatan (parameter virtual)')}<br>${(r.sample||[]).map(x=>`${esc(x.manufacturer||'')} ${esc(x.model||'')} ${esc(x.serial||'')}`).join('<br>')}`
      : (r.error || t('Pratinjau gagal'));
  },

  'do-import': async () => {
    const check = syncImportButtons();
    if (!check.ok) { toast(check.error, 'error'); return; }
    const url = check.url;
    if (!await confirmDialog({ title: t('Impor sekarang?'), message: t('Impor dari {url}. Data perangkat yang sama akan diperbarui.', { url }), confirmLabel: t('Ya, impor') })) return;
    toast(t('Mengimpor modem, aturan siap pakai, perintah otomatis, dan data buatan...'));

    const result = await api('/api/import/genieacs', {
      method: 'POST',
      body: JSON.stringify({ nbi_url: url }),
    });

    if (result.ok) {
      toast(t('Berhasil impor {count} modem beserta aturan siap pakai, perintah otomatis, dan data buatan', { count: result.imported }));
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
