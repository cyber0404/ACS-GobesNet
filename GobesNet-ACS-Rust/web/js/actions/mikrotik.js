import { $, api, toast } from '../core/api.js?v=0.3.9';
import { refresh } from '../core/actions.js?v=0.3.9';
import { t } from '../core/i18n.js?v=0.3.9';
import { esc } from '../core/utils.js?v=0.3.9';
import { state } from '../core/state.js?v=0.3.9';
import { fmtBytes, fmtMbps, getMtData, mtInterfaceCheckboxes, refreshMtLive } from '../pages/mikrotik.js?v=0.3.9';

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
    setResult(`${t('Terhubung')}: ${r.identity || '-'} · ${r.board || '-'} · RouterOS ${r.version || '-'} · uptime ${r.uptime || '-'} · CPU ${r.cpu_load ?? '-'}% · PPPoE aktif ${r.ppp_active ?? t('belum diketahui')} · voucher aktif ${r.hotspot_active ?? t('belum diketahui')}. ${t('Centang interface WAN/uplink, lalu Simpan.')}`);
    toast(t('MikroTik terhubung'));
  },
  'mt-save': async () => {
    const payload = formPayload();
    const duplicate = mtDuplicateMessage(payload, getMtData()?.routers || []);
    if (duplicate) { setResult(duplicate, true); toast(duplicate, 'error'); return; }
    if (!payload.selected_interfaces.length
      && !confirm(t('Interface uplink belum dicentang. Grafik dan total trafik belum bisa dihitung. Tetap simpan?'))) return;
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
    // yang bisa terhalang di HP/PWA): klik pertama meminta kepastian
    // dengan nama router, klik kedua benar-benar menghapus.
    if (el.dataset.confirm !== '1') {
      el.dataset.confirm = '1';
      el.dataset.confirmUntil = String(Date.now() + 10000);
      // Teks pendek agar muat di kolom aksi; nama lengkap ada di toast.
      el.textContent = t('Yakin hapus? Klik lagi');
      el.classList.add('btn-danger');
      toast(t('Hapus MikroTik {name}? Data trafik, riwayat, dan backup config router ini ikut terhapus dari ACS. Routernya sendiri tidak diubah. Klik tombol yang sama sekali lagi untuk menghapus.', { name: el.dataset.name || '' }));
      // Kolom aksi bisa di luar pandangan (tabel lebar): bawa tombol
      // konfirmasi ke layar, jangan biarkan klik pertama "tidak tampil".
      el.scrollIntoView({ behavior: 'smooth', block: 'nearest', inline: 'nearest' });
      el.focus({ preventScroll: true });
      const until = el.dataset.confirmUntil;
      setTimeout(() => {
        if (el.isConnected && el.dataset.confirmUntil === until) {
          el.dataset.confirm = ''; el.dataset.confirmUntil = '';
          el.textContent = t('Hapus'); el.classList.remove('btn-danger');
        }
      }, 10000);
      return;
    }
    el.disabled = true;
    el.textContent = t('Menghapus…');
    const r = await api(`/api/mikrotiks/${encodeURIComponent(el.dataset.id)}/delete`, { method: 'POST' });
    if (!r.ok) { el.disabled = false; el.dataset.confirm = ''; el.dataset.confirmUntil = ''; el.textContent = t('Hapus'); el.classList.remove('btn-danger'); toast(r.error || t('Hapus MikroTik gagal'), 'error'); return; }
    if (String(state.mtRouter) === String(el.dataset.id)) {
      state.mtRouter = null;
      state.mtInterface = '';
    }
    toast(t('MikroTik {name} dihapus', { name: el.dataset.name || '' }));
    await refresh();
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
      else toast(t('MikroTik terbaca'));
      await refreshMtLive();
    } finally { el.disabled = false; }
  },
  'mt-backup': async (el) => {
    if (!confirm(t('Buat backup config .rsc sekarang? Berkas tersimpan di server ACS, hanya admin yang bisa mengunduh.'))) return;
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
    state.mtRange = Number(el.dataset.range) || 3600;
    await refreshMtLive();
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
      <td>${esc(r.name)}</td><td>${esc(r.last_status)}</td>
      <td>${esc(fmtMbps(r.rx_bps))}</td><td>${esc(fmtMbps(r.tx_bps))}</td>
      <td>${esc(fmtBytes(r.usage?.today?.rx_bytes))} / ${esc(fmtBytes(r.usage?.today?.tx_bytes))}</td>
      <td>${esc(fmtBytes(r.usage?.month?.rx_bytes))} / ${esc(fmtBytes(r.usage?.month?.tx_bytes))}</td>
      <td>${r.ppp_active ?? t('belum diketahui')}</td><td>${r.hotspot_active ?? t('belum diketahui')}</td>
      <td>${r.cpu_load ?? '-'}%</td><td>${r.ram_pct ?? '-'}%</td></tr>`).join('');
    const w = window.open('', '_blank');
    if (!w) { window.print(); return; }
    w.document.write(`<!doctype html><title>${t('Laporan MikroTik Gobes Net')}</title>
      <style>body{font-family:Arial,sans-serif;padding:24px;color:#111}table{border-collapse:collapse;width:100%;font-size:12px}
      th,td{border:1px solid #999;padding:6px;text-align:left}h1{font-size:20px}.muted{color:#555}</style>
      <h1>${t('Laporan MikroTik Gobes Net')}</h1>
      <p class="muted">${new Date().toLocaleString('id-ID', { timeZone: 'Asia/Jakarta' })} WIB · Gobes Net ACS · <em>Created by Cyber004</em></p>
      <table><thead><tr><th>MikroTik</th><th>Status</th><th>Download</th><th>Upload</th>
      <th>${t('Hari ini ↓/↑')}</th><th>${t('Bulan ini ↓/↑')}</th><th>PPPoE</th><th>Voucher</th><th>CPU</th><th>RAM</th></tr></thead>
      <tbody>${rows || `<tr><td colspan="10">${t('Belum ada MikroTik')}</td></tr>`}</tbody></table>
      <script>window.print()<\/script>`);
    w.document.close();
  },
};
