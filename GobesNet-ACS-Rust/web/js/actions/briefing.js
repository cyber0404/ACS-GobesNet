import { $, api, confirmDialog, toast } from '../core/api.js?v=0.3.30';
import { refresh } from '../core/actions.js?v=0.3.30';
import { t } from '../core/i18n.js?v=0.3.30';
import { BRIEFING_DEFAULT_TIMES, briefingHourlyTimes, briefingTimeRowHtml, briefingTimesEmptyRowHtml } from '../pages/briefing.js?v=0.3.30';

async function run(el, work) {
  if (el && 'disabled' in el) el.disabled = true;
  try {
    await work();
  } finally {
    if (el && el.isConnected && 'disabled' in el) el.disabled = false;
  }
}

// Nama berkas bertanggal WIB, contoh laporan-briefing-2026-12-21-0745-WIB.txt
function briefingDownloadFilename(now = new Date()) {
  const parts = Object.fromEntries(
    new Intl.DateTimeFormat('en-CA', {
      timeZone: 'Asia/Jakarta',
      year: 'numeric', month: '2-digit', day: '2-digit',
      hour: '2-digit', minute: '2-digit', hourCycle: 'h23',
    }).formatToParts(now).map((part) => [part.type, part.value]),
  );
  return `laporan-briefing-${parts.year}-${parts.month}-${parts.day}-${parts.hour}${parts.minute}-WIB.txt`;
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
    if (!await confirmDialog({ title: t('Putuskan WhatsApp?'), message: t('Briefing tidak terkirim sampai dihubungkan dan scan QR lagi.'), confirmLabel: t('Ya, putuskan') })) return;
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
    if (!await confirmDialog({ title: t('Hapus penerima briefing?'), message: t('{label} akan dihapus dari penerima briefing.', { label }), confirmLabel: t('Yakin hapus') })) return;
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

  // Preset hanya mengisi daftar di layar; berlaku sesudah Simpan.
  'briefing-preset-hourly': async () => {
    const body = document.getElementById('briefingTimesBody');
    if (!body) return;
    body.innerHTML = briefingHourlyTimes().map(briefingTimeRowHtml).join('');
    toast(t('Daftar jam diisi tiap jam (00.00–23.00). Klik Simpan jam kirim dan aktifkan briefing agar laporan terkirim tiap jam.'));
  },

  'briefing-preset-default': async () => {
    const body = document.getElementById('briefingTimesBody');
    if (!body) return;
    body.innerHTML = BRIEFING_DEFAULT_TIMES.map(briefingTimeRowHtml).join('');
    toast(t('Daftar jam diisi pagi & sore (07.00 & 17.00). Klik Simpan jam kirim agar berlaku.'));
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
      const hourly = times.length === 24
        && times.every((time, i) => time === briefingHourlyTimes()[i]);
      toast(!enabled
        ? t('Tersimpan. Briefing nonaktif, tidak dikirim otomatis.')
        : hourly
          ? t('Tersimpan. Laporan rinci aktif tiap jam (00.00–23.00 WIB).')
          : t('Tersimpan. Briefing aktif, dikirim jam {times} WIB.', { times: times.join(', ') }));
      await refresh();
    });
  },

  // Unduh .txt: isi persis pratinjau laporan rinci terbaru dari
  // server (sama dengan isi WhatsApp). Tanpa nomor WhatsApp/kata
  // sandi, tetap bisa walau WhatsApp belum terhubung. Ini unduhan,
  // bukan pengiriman; tidak dinyatakan terkirim ke siapa pun.
  'briefing-download-preview': async (el) => {
    await run(el, async () => {
      const data = await api('/api/briefing').catch(() => null);
      const preview = typeof data?.preview === 'string' && data.preview
        ? data.preview
        : document.querySelector('.briefing-preview')?.textContent || '';
      if (!preview) {
        toast(t('Pratinjau belum tersedia, belum ada yang bisa diunduh.'), 'error');
        return;
      }
      const content = preview.endsWith('\n') ? preview : `${preview}\n`;
      const url = URL.createObjectURL(new Blob([content], { type: 'text/plain;charset=utf-8' }));
      try {
        const link = document.createElement('a');
        link.href = url;
        link.download = briefingDownloadFilename();
        document.body.appendChild(link);
        link.click();
        link.remove();
      } finally {
        setTimeout(() => URL.revokeObjectURL(url), 1000);
      }
      toast(t('Laporan briefing diunduh (.txt).'));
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
    if (!await confirmDialog({ title: t('Kirim tes briefing?'), message: t('Tes briefing dikirim ke {label} sekarang.', { label }), confirmLabel: t('Ya, kirim tes') })) return;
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
