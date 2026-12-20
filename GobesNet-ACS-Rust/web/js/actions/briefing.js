import { $, api, toast } from '../core/api.js?v=0.3.11';
import { refresh } from '../core/actions.js?v=0.3.11';
import { t } from '../core/i18n.js?v=0.3.11';
import { briefingTimeRowHtml, briefingTimesEmptyRowHtml } from '../pages/briefing.js?v=0.3.11';

async function run(el, work) {
  if (el && 'disabled' in el) el.disabled = true;
  try {
    await work();
  } finally {
    if (el && el.isConnected && 'disabled' in el) el.disabled = false;
  }
}

export const briefingActions = {
  'briefing-wa-connect': async (el) => {
    await run(el, async () => {
      const result = await api('/api/briefing/wa/connect', { method: 'POST' });
      if (result.ok === false) {
        toast(result.error || t('Gagal menghubungkan WhatsApp.'), 'error');
        return;
      }
      toast(t('Scan QR yang muncul memakai HP nomor khusus briefing.'));
      await refresh();
    });
  },

  'briefing-wa-disconnect': async (el) => {
    if (!confirm(t('Putuskan WhatsApp? Briefing tidak terkirim sampai dihubungkan dan scan QR lagi.'))) return;
    await run(el, async () => {
      const result = await api('/api/briefing/wa/disconnect', { method: 'POST' });
      if (result.ok === false) {
        toast(result.error || t('Gagal memutuskan WhatsApp.'), 'error');
        return;
      }
      toast(t('WhatsApp diputuskan.'));
      await refresh();
    });
  },

  'briefing-add-technician': async (el) => {
    const name = $('#briefingTechName')?.value.trim() || '';
    const role = $('#briefingTechRole')?.value.trim() || '';
    const phone = $('#briefingTechPhone')?.value.trim() || '';
    if (!name || !role || !phone) {
      toast(t('Isi nama, jabatan, dan nomor WhatsApp penerima dulu.'), 'error');
      (!name ? $('#briefingTechName') : !role ? $('#briefingTechRole') : $('#briefingTechPhone'))?.focus();
      return;
    }
    await run(el?.tagName === 'BUTTON' ? el : null, async () => {
      const result = await api('/api/briefing/technicians', {
        method: 'POST',
        body: JSON.stringify({ name, role, phone }),
      });
      if (result.ok === false) {
        toast(result.error || t('Gagal menambah penerima.'), 'error');
        return;
      }
      toast(t('Penerima {name} ditambahkan.', { name }));
      await refresh();
    });
  },

  'briefing-delete-technician': async (el) => {
    const label = [el.dataset.name, el.dataset.role, el.dataset.phone].filter(Boolean).join(' · ');
    if (!confirm(t('Hapus {label} dari penerima briefing?', { label }))) return;
    await run(el, async () => {
      const result = await api(`/api/briefing/technicians/${encodeURIComponent(el.dataset.id)}`, { method: 'DELETE' });
      if (result.ok === false) {
        toast(result.error || t('Gagal menghapus penerima.'), 'error');
        return;
      }
      toast(t('Penerima dihapus.'));
      await refresh();
    });
  },

  // Tambah/hapus jam hanya mengubah daftar di layar; berlaku sesudah Simpan.
  'briefing-add-time': async () => {
    const input = $('#briefingNewTime');
    const time = input?.value || '';
    if (!/^\d{2}:\d{2}$/.test(time)) {
      toast(t('Pilih jam yang mau ditambah dulu.'), 'error');
      input?.focus();
      return;
    }
    const existing = [...document.querySelectorAll('.briefing-time')].map((node) => node.value);
    if (existing.includes(time)) {
      toast(t('Jam {time} sudah ada di daftar.', { time }), 'error');
      return;
    }
    document.getElementById('briefingTimesEmpty')?.remove();
    document.getElementById('briefingTimesBody')?.insertAdjacentHTML('beforeend', briefingTimeRowHtml(time));
    if (input) input.value = '';
  },

  'briefing-remove-time': async (el) => {
    el.closest('tr')?.remove();
    const body = document.getElementById('briefingTimesBody');
    if (body && !body.querySelector('.briefing-time')) {
      body.insertAdjacentHTML('beforeend', briefingTimesEmptyRowHtml());
    }
  },

  'briefing-save-settings': async (el) => {
    const times = [...new Set(
      [...document.querySelectorAll('.briefing-time')].map((node) => node.value),
    )].sort();
    const enabled = $('#briefingEnabled')?.checked === true;
    if (!times.length || times.some((time) => !/^\d{2}:\d{2}$/.test(time))) {
      toast(t('Tambah minimal satu jam kirim dulu.'), 'error');
      $('#briefingNewTime')?.focus();
      return;
    }
    await run(el, async () => {
      const result = await api('/api/briefing/settings', {
        method: 'PUT',
        body: JSON.stringify({ enabled, times }),
      });
      if (result.ok === false) {
        toast(result.error || t('Gagal menyimpan jam kirim.'), 'error');
        return;
      }
      toast(enabled
        ? t('Tersimpan. Briefing aktif, dikirim jam {times} WIB.', { times: times.join(', ') })
        : t('Tersimpan. Briefing nonaktif, tidak dikirim otomatis.'));
      await refresh();
    });
  },

  'briefing-test': async (el) => {
    const select = $('#briefingTestPhone');
    const phone = select?.value || '';
    const label = select?.selectedOptions?.[0]?.textContent?.trim() || phone;
    if (!phone) {
      toast(t('Tambahkan penerima dulu di Langkah 2.'), 'error');
      return;
    }
    if (!confirm(t('Kirim tes briefing ke {label} sekarang?', { label }))) return;
    await run(el, async () => {
      const result = await api('/api/briefing/test', {
        method: 'POST',
        body: JSON.stringify({ phone }),
      });
      if (result.ok === false) {
        toast(result.error || t('Tes kirim gagal.'), 'error');
      } else {
        toast(t('Tes terkirim ke {label}.', { label }));
      }
      await refresh();
    });
  },
};
