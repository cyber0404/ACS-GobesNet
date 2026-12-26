import { $, api, confirmDialog, toast } from '../core/api.js?v=0.3.35';
import { refresh } from '../core/actions.js?v=0.3.35';
import { formatNumber, t } from '../core/i18n.js?v=0.3.35';
import { esc } from '../core/utils.js?v=0.3.35';
import { state } from '../core/state.js?v=0.3.35';
import { clearMtPendingDelete, fmtBytes, fmtMbps, fmtTotalBytes, getMtData, getMtPendingDelete, mtDeleteConfirmHtml, mtInterfaceCheckboxes, refreshMtLive, setMtPendingDelete } from '../pages/mikrotik.js?v=0.3.35';

function setResult(text, isError = false) {
  const box = $('#mtFormRes');
  if (box) {
    box.textContent = text;
    box.className = 'result-text' + (isError ? ' text-danger' : '');
  }
}
function formValue(id) { return document.getElementById(id)?.value ?? ''; }
// Samakan normalisasi dengan backend: nama tidak peka huruf besar/
// spasi berlebih, host tidak peka huruf besar dan titik di akhir.
function normMtName(v) { return String(v || '').trim().replace(/\s+/g, ' ').toLowerCase(); }
function normMtHost(v) { return String(v || '').trim().toLowerCase().replace(/\.+$/, ''); }
export function mtDuplicateMessage(payload, routers) {
  const others = (routers || []).filter((r) => String(r.id) !== String(payload.id ?? ''));
  const byName = others.find((r) => normMtName(r.name) === normMtName(payload.name));
  if (byName) return t('MikroTik duplikat: nama "{name}" sudah dipakai MikroTik lain. Ganti nama agar mudah dibedakan.', { name: byName.name });
  const byHost = others.find((r) => normMtHost(r.host) === normMtHost(payload.host)
    && Number(r.port) === Number(payload.port));
  if (byHost) return t('MikroTik duplikat: alamat {host}:{port} sudah tercatat sebagai "{name}". Router yang sama tidak perlu ditambah lagi; edit yang sudah ada bila perlu.', {
    host: byHost.host, port: byHost.port, name: byHost.name });
  return '';
}
function selectedInterfaces() {
  return [...document.querySelectorAll('[data-mt-iface]:checked')].map((el) => el.value);
}
function formPayload() {
  const lat = formValue('mtFormLat').trim();
  const lng = formValue('mtFormLng').trim();
  const capacity = formValue('mtFormCapacity').trim();
  return {
    id: formValue('mtFormId') ? Number(formValue('mtFormId')) : null,
    name: formValue('mtFormName').trim(),
    host: formValue('mtFormHost').trim(),
    port: Number(formValue('mtFormPort')) || 8728,
    username: formValue('mtFormUsername').trim(),
    password: formValue('mtFormPassword'),
    enabled: formValue('mtFormEnabled') === 'true',
    selected_interfaces: selectedInterfaces(),
    location: formValue('mtFormLocation').trim(),
    latitude: lat === '' ? null : Number(lat),
    longitude: lng === '' ? null : Number(lng),
    capacity_mbps: capacity === '' ? 0 : Number(capacity),
    ping_target: formValue('mtFormPing').trim(),
    backup_enabled: formValue('mtFormBackup') === 'true',
    backup_time: formValue('mtFormBackupTime') || '03:00',
  };
}
function openForm(router = null) {
  const panel = $('#mtFormPanel');
  if (!panel) return;
  panel.hidden = false;
  $('#mtFormTitle').textContent = router ? t('Edit MikroTik') : t('Tambah MikroTik');
  $('#mtFormId').value = router?.id || '';
  $('#mtFormName').value = router?.name || '';
  $('#mtFormHost').value = router?.host || '';
  $('#mtFormPort').value = router?.port || 8728;
  $('#mtFormUsername').value = router?.username || '';
  $('#mtFormPassword').value = '';
  $('#mtFormPassword').placeholder = router?.password_set
    ? t('Tersimpan (tersamar), kosong = dipertahankan') : t('Belum diisi');
  $('#mtFormEnabled').value = router && !router.enabled ? 'false' : 'true';
  $('#mtFormCapacity').value = router?.capacity_mbps || '';
  $('#mtFormPing').value = router?.ping_target || '';
  $('#mtFormLocation').value = router?.location || '';
  $('#mtFormLat').value = router?.latitude ?? '';
  $('#mtFormLng').value = router?.longitude ?? '';
  $('#mtFormBackup').value = router?.backup_enabled ? 'true' : 'false';
  $('#mtFormBackupTime').value = router?.backup_time || '03:00';
  $('#mtFormInterfaces').innerHTML = router?.interfaces?.length
    ? mtInterfaceCheckboxes(router.interfaces, router.selected_interfaces)
    : `<p class="muted">${t('Belum ada daftar interface. Isi alamat + username + kata sandi, lalu klik Tes koneksi.')}</p>`;
  setResult('');
  panel.scrollIntoView({ behavior: 'smooth', block: 'start' });
}

// Panel konfirmasi hapus tepat di kolom aksi: penjelasan + Yakin hapus
// + Batal eksplisit, berlaku 30 detik. State di modul halaman membuat
// muat ulang manual tidak menimpa panel dan tidak mengulang durasi.
let mtDeleteTimer = null;
function closeMtDeleteConfirm(id, { focus = false } = {}) {
  const key = CSS.escape(String(id));
  const panel = document.querySelector(`[data-mt-delete-confirm="${key}"]`);
  const name = panel?.querySelector('[data-action="mt-delete"]')?.dataset.name
    || getMtPendingDelete()?.name || '';
  clearMtPendingDelete(id);
  if (mtDeleteTimer) { clearTimeout(mtDeleteTimer); mtDeleteTimer = null; }
  let btn = document.querySelector(`[data-action="mt-delete"][data-id="${key}"]:not([data-confirm="1"])`);
  if (!btn && panel) {
    // Sesudah muat ulang manual tombol Hapus memang tidak dirender selama
    // konfirmasi menunggu; kembalikan tombolnya saat panel ditutup.
    const actions = panel.closest('td')?.querySelector('.mt-actions');
    if (actions) {
      actions.insertAdjacentHTML('beforeend',
        `<button type="button" class="btn btn-ghost btn-sm btn-danger-ghost mt-delete-btn" aria-label="${esc(t('Hapus MikroTik {label}', { label: name }))}" data-action="mt-delete" data-id="${esc(id)}" data-name="${esc(name)}">${esc(t('Hapus'))}</button>`);
      btn = actions.querySelector(`[data-action="mt-delete"][data-id="${key}"]`);
    }
  }
  panel?.remove();
  if (btn) { btn.hidden = false; if (focus) btn.focus({ preventScroll: true }); }
}
function armMtDelete(el) {
  const pending = { id: el.dataset.id, name: el.dataset.name || '', until: Date.now() + 30000 };
  setMtPendingDelete(pending);
  el.hidden = true;
  el.closest('.mt-actions')?.insertAdjacentHTML('afterend', mtDeleteConfirmHtml(pending));
  const panel = document.querySelector(`[data-mt-delete-confirm="${CSS.escape(String(pending.id))}"]`);
  // Kolom aksi bisa di luar pandangan (tabel lebar): bawa panel ke layar.
  panel?.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'nearest' });
  // Fokus ke Batal (pilihan aman), bukan ke Yakin hapus.
  panel?.querySelector('[data-action="mt-delete-cancel"]')?.focus({ preventScroll: true });
  if (mtDeleteTimer) clearTimeout(mtDeleteTimer);
  mtDeleteTimer = setTimeout(() => closeMtDeleteConfirm(pending.id), 30000);
}

export const mikrotikActions = {
  'mt-add': async () => openForm(null),
  'mt-edit': async (el) => {
    const router = (getMtData()?.routers || []).find((r) => String(r.id) === String(el.dataset.id));
    if (router) openForm(router);
  },
  'mt-form-cancel': async () => { const p = $('#mtFormPanel'); if (p) p.hidden = true; },
  'mt-test': async () => {
    setResult(t('Menghubungi MikroTik…'));
    const payload = formPayload();
    const r = await api('/api/mikrotiks/test', { method: 'POST', body: JSON.stringify(payload) });
    if (!r.ok) {
      setResult(r.error || t('Tes koneksi MikroTik gagal'), true);
      toast(r.error || t('Tes koneksi MikroTik gagal'), 'error');
      return;
    }
    const keep = selectedInterfaces();
    $('#mtFormInterfaces').innerHTML = mtInterfaceCheckboxes(r.interfaces, keep);
    setResult(`${t('Terhubung')}: ${r.identity || '-'} · ${r.board || '-'} · RouterOS ${r.version || '-'} · uptime ${r.uptime || '-'} · CPU ${r.cpu_load == null ? '-' : formatNumber(r.cpu_load)}% · PPPoE aktif ${r.ppp_active == null ? t('belum diketahui') : formatNumber(r.ppp_active)} · voucher aktif ${r.hotspot_active == null ? t('belum diketahui') : formatNumber(r.hotspot_active)}. ${t('Centang interface WAN/uplink, lalu Simpan.')}`);
    toast(t('MikroTik terhubung'));
  },
  'mt-save': async () => {
    const payload = formPayload();
    const duplicate = mtDuplicateMessage(payload, getMtData()?.routers || []);
    if (duplicate) { setResult(duplicate, true); toast(duplicate, 'error'); return; }
    if (!payload.selected_interfaces.length
      && !await confirmDialog({ title: t('Tetap simpan?'), message: t('Interface uplink belum dicentang. Grafik dan total trafik belum bisa dihitung.'), confirmLabel: t('Ya, tetap simpan') })) return;
    const isEdit = Boolean(payload.id);
    const r = await api(isEdit ? `/api/mikrotiks/${payload.id}` : '/api/mikrotiks', {
      method: isEdit ? 'PUT' : 'POST',
      body: JSON.stringify(payload),
    });
    if (!r.ok) {
      setResult(r.error || t('Simpan MikroTik gagal'), true);
      toast(r.error || t('Simpan MikroTik gagal'), 'error');
      return;
    }
    toast(isEdit ? t('MikroTik diperbarui') : t('MikroTik ditambah'));
    if (r.router?.id && String(state.mtRouter) !== String(r.router.id)) {
      state.mtRouter = r.router.id;
      state.mtInterface = '';
    }
    await refresh();
  },
  'mt-delete': async (el) => {
    // Konfirmasi dua langkah di halaman (bukan confirm bawaan browser
    // yang bisa terhalang di HP/PWA): klik Hapus membuka panel dekat
    // tombol berisi penjelasan + Yakin hapus + Batal; hanya Yakin
    // hapus dalam 30 detik yang benar-benar menghapus.
    if (el.dataset.confirm !== '1') { armMtDelete(el); return; }
    const pending = getMtPendingDelete();
    if (!pending || String(pending.id) !== String(el.dataset.id)) {
      closeMtDeleteConfirm(el.dataset.id, { focus: true });
      toast(t('Konfirmasi hapus sudah lewat 30 detik, tidak ada yang dihapus. Klik Hapus lagi bila masih ingin menghapus.'), 'error');
      return;
    }
    const panel = el.closest('[data-mt-delete-confirm]');
    panel?.querySelectorAll('button').forEach((b) => { b.disabled = true; });
    el.textContent = t('Menghapus…');
    if (mtDeleteTimer) { clearTimeout(mtDeleteTimer); mtDeleteTimer = null; }
    const r = await api(`/api/mikrotiks/${encodeURIComponent(el.dataset.id)}/delete`, { method: 'POST' });
    if (!r.ok) {
      closeMtDeleteConfirm(el.dataset.id, { focus: true });
      toast(r.error || t('Hapus MikroTik gagal'), 'error');
      return;
    }
    clearMtPendingDelete(el.dataset.id);
    if (String(state.mtRouter) === String(el.dataset.id)) {
      state.mtRouter = null;
      state.mtInterface = '';
    }
    toast(t('MikroTik {name} dihapus', { name: el.dataset.name || '' }));
    await refresh();
  },
  'mt-delete-cancel': async (el) => {
    closeMtDeleteConfirm(el.dataset.id, { focus: true });
  },
  'mt-toggle': async (el) => {
    const router = (getMtData()?.routers || []).find((r) => String(r.id) === String(el.dataset.id));
    if (!router) { toast(t('MikroTik tidak ditemukan, muat ulang halaman'), 'error'); return; }
    el.disabled = true;
    const r = await api(`/api/mikrotiks/${encodeURIComponent(router.id)}`, {
      method: 'PUT',
      body: JSON.stringify({ ...router, password: '', enabled: !router.enabled }),
    });
    el.disabled = false;
    if (!r.ok) { toast(r.error || t('Ubah status MikroTik gagal'), 'error'); return; }
    toast(router.enabled ? t('MikroTik {name} dinonaktifkan', { name: router.name }) : t('MikroTik {name} diaktifkan', { name: router.name }));
    await refresh();
  },
  'mt-poll': async (el) => {
    el.disabled = true;
    try {
      const r = await api(`/api/mikrotiks/${encodeURIComponent(el.dataset.id)}/poll`, { method: 'POST' });
      if (!r.ok) toast(r.error || t('Cek MikroTik gagal'), 'error');
      else if (r.warning) toast(r.warning);
      else toast(t('MikroTik terbaca'));
      await refreshMtLive();
    } finally { el.disabled = false; }
  },
  'mt-backup': async (el) => {
    if (!await confirmDialog({ title: t('Buat cadangan config?'), message: t('Backup config .rsc dibuat sekarang. Berkas tersimpan di server ACS, hanya admin yang bisa mengunduh.'), confirmLabel: t('Ya, buat cadangan') })) return;
    el.disabled = true;
    try {
      const r = await api(`/api/mikrotiks/${encodeURIComponent(el.dataset.id)}/backup`, { method: 'POST' });
      if (!r.ok) toast(r.error || t('Backup config gagal'), 'error');
      else toast(`${t('Backup config tersimpan')}: ${r.filename}`);
      await refreshMtLive();
    } finally { el.disabled = false; }
  },
  'mt-select': async (el) => {
    state.mtRouter = Number(el.dataset.id);
    state.mtInterface = '';
    await refreshMtLive();
    document.querySelector('#mtLive')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  },
  'mt-router': async (el) => {
    state.mtRouter = Number(el.value);
    state.mtInterface = '';
    await refreshMtLive();
  },
  'mt-interface': async (el) => {
    state.mtInterface = el.value;
    await refreshMtLive();
  },
  'mt-interface-pick': async (el) => {
    state.mtInterface = el.dataset.interface || '';
    await refreshMtLive();
    document.querySelector('#mtLive')?.scrollIntoView({ behavior: 'smooth', block: 'start' });
  },
  'mt-range': async (el) => {
    const prevRange = state.mtRange;
    const nextRange = Number(el.dataset.range) || 3600;
    state.mtRange = nextRange;
    // aria-pressed berubah seketika saat diklik, tidak menunggu fetch
    // selesai; refreshMtLive memasang aria-busy + pointer guard.
    const markPressed = (range) => document.querySelectorAll('[data-action="mt-range"]')
      .forEach((btn) => btn.setAttribute('aria-pressed', String(Number(btn.dataset.range) === range)));
    markPressed(nextRange);
    try {
      await refreshMtLive();
    } catch (error) {
      // Gagal muat: kembalikan pilihan + aria ke rentang yang masih
      // tampil, supaya tombol tidak mengaku rentang lain.
      if (state.mtRange === nextRange) { state.mtRange = prevRange; markPressed(prevRange); }
      throw error;
    }
  },
  'mt-odp-location': async () => {
    const lat = formValue('mtOdpLat').trim();
    const lng = formValue('mtOdpLng').trim();
    const r = await api('/api/mikrotiks/odp-location', {
      method: 'PUT',
      body: JSON.stringify({
        name: formValue('mtOdpName'),
        location: formValue('mtOdpLocation').trim(),
        latitude: lat === '' ? null : Number(lat),
        longitude: lng === '' ? null : Number(lng),
      }),
    });
    const box = $('#mtOdpRes');
    if (!r.ok) {
      if (box) box.textContent = r.error || t('Simpan lokasi ODP gagal');
      toast(r.error || t('Simpan lokasi ODP gagal'), 'error');
      return;
    }
    toast(t('Lokasi ODP tersimpan'));
    await refreshMtLive();
  },
  'mt-print': async () => {
    const d = getMtData();
    const routers = d?.routers || [];
    const rows = routers.map((r) => `<tr>
      <td>${esc(r.name)}</td><td>${esc(r.data_stale ? `${r.last_status} (data terakhir basi, umur ${r.data_age_secs ?? 0} detik)` : r.last_status)}</td>
      <td>${esc(fmtMbps(r.rx_bps))}</td><td>${esc(fmtMbps(r.tx_bps))}</td>
      <td>${t('Download')} ${esc(fmtBytes(r.usage?.today?.rx_bytes))} · ${t('Upload')} ${esc(fmtBytes(r.usage?.today?.tx_bytes))} · Total ${esc(fmtTotalBytes(r.usage?.today?.rx_bytes, r.usage?.today?.tx_bytes))}</td>
      <td>${t('Download')} ${esc(fmtBytes(r.usage?.month?.rx_bytes))} · ${t('Upload')} ${esc(fmtBytes(r.usage?.month?.tx_bytes))} · Total ${esc(fmtTotalBytes(r.usage?.month?.rx_bytes, r.usage?.month?.tx_bytes))}</td>
      <td>${r.ppp_active == null ? t('belum diketahui') : esc(formatNumber(r.ppp_active))}</td><td>${r.hotspot_active == null ? t('belum diketahui') : esc(formatNumber(r.hotspot_active))}</td>
      <td>${r.cpu_load == null ? '-' : esc(formatNumber(r.cpu_load))}%</td><td>${r.ram_pct == null ? '-' : esc(formatNumber(r.ram_pct))}%</td></tr>`).join('');
    const w = window.open('', '_blank');
    if (!w) { window.print(); return; }
    w.document.write(`<!doctype html><title>${t('Laporan MikroTik Gobes Net')}</title>
      <style>body{font-family:Arial,sans-serif;padding:24px;color:#111}table{border-collapse:collapse;width:100%;font-size:12px}
      th,td{border:1px solid #999;padding:6px;text-align:left}h1{font-size:20px}.muted{color:#555}</style>
      <h1>${t('Laporan MikroTik Gobes Net')}</h1>
      <p class="muted">${new Date().toLocaleString('id-ID', { timeZone: 'Asia/Jakarta' })} WIB · Gobes Net ACS · <em>Created by Cyber004</em></p>
      <table><thead><tr><th>MikroTik</th><th>Status</th><th>Download</th><th>Upload</th>
      <th>${t('Pemakaian hari ini')}</th><th>${t('Pemakaian bulan ini')}</th><th>PPPoE</th><th>Voucher</th><th>CPU</th><th>RAM</th></tr></thead>
      <tbody>${rows || `<tr><td colspan="10">${t('Belum ada MikroTik')}</td></tr>`}</tbody></table>
      <script>window.print()<\/script>`);
    w.document.close();
  },
};
