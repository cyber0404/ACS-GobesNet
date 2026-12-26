import { $, api, confirmDialog, toast } from '../core/api.js?v=0.3.36';
import { checkAuth } from '../core/auth.js?v=0.3.36';
import { applyLogo, resetLogoVisual, syncBranding } from '../core/branding.js?v=0.3.36';
import { refresh } from '../core/actions.js?v=0.3.36';
import { t } from '../core/i18n.js?v=0.3.36';
import { esc, updateVerificationHtml } from '../core/utils.js?v=0.3.36';
import {
  findVendorProfile,
  populateVendorDialog,
  readVendorDialog,
} from '../core/vendor-ui.js?v=0.3.36';

function fieldValue(selector, fallback = '') {
  const el = $(selector);
  return el ? el.value : fallback;
}

function isChecked(selector) {
  const el = $(selector);
  return el ? Boolean(el.checked) : false;
}

// Jeda laporan berkala harus bilangan bulat 30-86400 detik; nilai lain
// ditolak jujur, tidak diam-diam diubah/dibulatkan.
function normalizeInterval(rawValue) {
  const raw = String(rawValue ?? '').trim();
  if (!/^\d+$/.test(raw)) return null;
  const parsed = Number(raw);
  return parsed >= 30 && parsed <= 86400 ? parsed : null;
}

const LOGO_MAX_DIMENSION = 256;

function canvasToBlob(canvas, type, quality) {
  return new Promise((resolve) => canvas.toBlob(resolve, type, quality));
}

async function optimizeLogoFile(file) {
  const objectUrl = URL.createObjectURL(file);
  try {
    const image = await new Promise((resolve, reject) => {
      const img = new Image();
      img.onload = () => resolve(img);
      img.onerror = () => reject(new Error(t('Gagal membaca gambar logo')));
      img.src = objectUrl;
    });

    const width = image.naturalWidth || image.width;
    const height = image.naturalHeight || image.height;
    if (!width || !height) throw new Error(t('Dimensi logo tidak valid'));

    const scale = Math.min(1, LOGO_MAX_DIMENSION / Math.max(width, height));
    const targetWidth = Math.max(1, Math.round(width * scale));
    const targetHeight = Math.max(1, Math.round(height * scale));

    const canvas = document.createElement('canvas');
    canvas.width = targetWidth;
    canvas.height = targetHeight;
    const ctx = canvas.getContext('2d');
    if (!ctx) throw new Error(t('Browser tidak mendukung pemrosesan logo'));
    ctx.imageSmoothingEnabled = true;
    ctx.imageSmoothingQuality = 'high';
    if (file.type === 'image/jpeg') {
      ctx.fillStyle = '#ffffff';
      ctx.fillRect(0, 0, targetWidth, targetHeight);
    }
    ctx.drawImage(image, 0, 0, targetWidth, targetHeight);

    let blob = await canvasToBlob(canvas, 'image/webp', 0.9);
    if (!blob || blob.type !== 'image/webp') {
      blob = await canvasToBlob(canvas, 'image/png');
    }
    if (!blob) throw new Error(t('Gagal mengompres logo'));
    return blob;
  } finally {
    URL.revokeObjectURL(objectUrl);
  }
}

export async function saveSettings() {
  const interval = normalizeInterval(fieldValue('#s_inform_int', '60'));
  if (interval === null) {
    toast(t('Jeda laporan berkala modem harus bilangan bulat 30-86400 detik'), 'error');
    return { ok: false, error: t('Jeda laporan berkala tidak valid') };
  }
  const rxOptimal = Number(fieldValue('#s_rx_optimal', '-20').trim() || '-20');
  const rxGood = Number(fieldValue('#s_rx_good', '-24').trim() || '-24');
  const rxAlarm = Number(fieldValue('#s_rx_alarm', '-27').trim() || '-27');

  if (![rxOptimal, rxGood, rxAlarm].every(Number.isFinite)
    || !(rxOptimal > rxGood && rxGood > rxAlarm)) {
    toast(t('Ambang redaman harus berurutan: Optimal > Baik > Kritis (contoh -20 > -24 > -27)'), 'error');
    return { ok: false, error: t('Ambang redaman tidak valid') };
  }

  const nbiAuthEnabled = fieldValue('#s_nbi_auth_enabled', 'false');
  const nbiAuthUser = fieldValue('#s_nbi_auth_user', 'acs').trim();
  const nbiAuthPass = fieldValue('#s_nbi_auth_pass', '').trim();
  const cwmpAuthEnabled = fieldValue('#s_cwmp_auth_enabled', 'false');
  const cwmpAuthUser = fieldValue('#s_cwmp_auth_user', 'acs').trim();
  const cwmpAuthPass = fieldValue('#s_cwmp_auth_pass', '').trim();
  if (nbiAuthEnabled === 'true' && !nbiAuthUser) {
    toast(t('Kata sandi jalur aplikasi lain aktif: username dan password wajib diisi'), 'error');
    return { ok: false, error: t('Kredensial jalur aplikasi lain wajib diisi') };
  }
  if (cwmpAuthEnabled === 'true' && !cwmpAuthUser) {
    toast(t('Kata sandi jalur modem melapor aktif: username dan password wajib diisi'), 'error');
    return { ok: false, error: t('Kredensial jalur modem melapor wajib diisi') };
  }

  const body = {
    brand_name: fieldValue('#s_brand_name', 'Gobes Net ACS'),
    brand_subtitle: fieldValue('#s_brand_subtitle', 'Panel pengelola modem pelanggan'),
    auth_enabled: fieldValue('#s_auth_enabled', 'false'),
    admin_user: fieldValue('#s_admin_user', 'admin'),
    admin_pass: fieldValue('#s_admin_pass', ''),
    bulk_superuser_enabled: fieldValue('#s_su_enabled', 'false'),
    bulk_superuser_auto: isChecked('#s_su_auto') ? 'true' : 'false',
    bulk_superuser_target: fieldValue('#s_su_target', 'online'),
    bulk_superuser_user: fieldValue('#s_su_user', ''),
    bulk_superuser_pass: fieldValue('#s_su_pass', ''),
    bulk_user_enabled: fieldValue('#s_ru_enabled', 'false'),
    bulk_user_auto: isChecked('#s_ru_auto') ? 'true' : 'false',
    bulk_user_target: fieldValue('#s_ru_target', 'online'),
    bulk_user_user: fieldValue('#s_ru_user', ''),
    bulk_user_pass: fieldValue('#s_ru_pass', ''),
    bulk_wan_user_enabled: fieldValue('#s_wu_enabled', 'false'),
    bulk_wan_user_auto: isChecked('#s_wu_auto') ? 'true' : 'false',
    bulk_wan_user_target: fieldValue('#s_wu_target', 'online'),
    bulk_wan_user_user: fieldValue('#s_wu_user', ''),
    bulk_wan_user_pass: fieldValue('#s_wu_pass', ''),
    bulk_acs_url_enabled: fieldValue('#s_acs_enabled', 'false'),
    bulk_acs_url_auto: isChecked('#s_acs_auto') ? 'true' : 'false',
    bulk_acs_url_target: fieldValue('#s_acs_target', 'online'),
    bulk_acs_url: fieldValue('#s_acs_url', '').trim(),
    bulk_acs_user: fieldValue('#s_acs_user', '').trim(),
    bulk_acs_pass: fieldValue('#s_acs_pass', '').trim(),
    auto_cr_sync_enabled: isChecked('#s_cr_sync') ? 'true' : 'false',
    cr_username: fieldValue('#s_cr_user', 'acs').trim() || 'acs',
    cr_password: fieldValue('#s_cr_pass', '').trim(),
    auto_ntp_enabled: isChecked('#s_ntp_enabled') ? 'true' : 'false',
    auto_ntp_server: fieldValue('#s_ntp_srv', 'id.pool.ntp.org').trim(),
    auto_refresh_enabled: fieldValue('#s_ar_enabled', 'true'),
    periodic_inform_interval: String(interval),
    auto_refresh_modules: [...document.querySelectorAll('.ar-mod:checked')]
      .map((checkbox) => checkbox.value)
      .join(','),
    rx_optimal_threshold: String(rxOptimal),
    rx_good_threshold: String(rxGood),
    rx_alarm_threshold: String(rxAlarm),
    nbi_auth_enabled: nbiAuthEnabled,
    nbi_auth_user: nbiAuthUser,
    nbi_auth_pass: nbiAuthPass,
    cwmp_auth_enabled: cwmpAuthEnabled,
    cwmp_auth_user: cwmpAuthUser,
    cwmp_auth_pass: cwmpAuthPass,
    alarm_webhook_enabled: fieldValue('#s_alarm_enabled', 'false'),
    alarm_webhook_url: fieldValue('#s_alarm_url', '').trim(),
    alarm_webhook_secret: fieldValue('#s_alarm_secret', ''),
    alarm_webhook_cooldown_secs: fieldValue('#s_alarm_cooldown', '3600'),
    backup_auto_enabled: fieldValue('#s_tg_backup_enabled', 'true'),
    backup_retention_days: '2',
    telegram_backup_enabled: fieldValue('#s_tg_backup_enabled', 'true'),
    telegram_backup_time: fieldValue('#s_tg_backup_time', '00:00'),
    telegram_backup_token: fieldValue('#s_tg_backup_token', '').trim(),
    telegram_backup_chat_id: fieldValue('#s_tg_backup_chat', '').trim(),
    refresh_jitter_secs: fieldValue('#s_refresh_jitter', '120'),
    report_auto_enabled: fieldValue('#s_report_auto', 'false'),
    report_retention_days: fieldValue('#s_report_retention', '30'),
  };

  const result = await api('/api/settings', {
    method: 'POST',
    body: JSON.stringify(body),
  });

  if (result.ok) toast(t('Semua konfigurasi tersimpan'));
  else toast(result.error || t('Gagal menyimpan pengaturan'), 'error');

  await syncBranding();
  await checkAuth();
  return result;
}

function setBulkButtonState({ enabled, buttonSelector, tagSelector }) {
  const button = $(buttonSelector);
  const tag = $(tagSelector);

  if (button) button.disabled = !enabled;
  if (tag) {
    tag.className = 'tag ' + (enabled ? 'tag-on' : 'tag-warn');
    tag.textContent = enabled ? t('Aktif') : t('Nonaktif');
  }
}

function setBulkResult(selector, text, kind = 'info') {
  const el = $(selector);
  if (!el) return;
  el.textContent = text;
  el.className = 'result-text' + (kind === 'error' ? ' text-danger' : '');
}

function closeVendorDialog() {
  const dialog = $('#vendorDialog');
  if (!dialog) return;
  if (typeof dialog.close === 'function') dialog.close();
  else dialog.removeAttribute('open');
}

function openVendorDialog(profileId = '') {
  const dialog = $('#vendorDialog');
  if (!dialog) return;

  const profile = profileId ? findVendorProfile(profileId) : null;
  if (profileId && !profile) {
    toast(t('Profil vendor tidak ditemukan'), 'error');
    return;
  }

  dialog.dataset.editingId = profile?.id || '';
  populateVendorDialog(profile);
  dialog.onclick = (event) => {
    if (event.target === dialog) closeVendorDialog();
  };

  if (typeof dialog.showModal === 'function') dialog.showModal();
  else dialog.setAttribute('open', '');

  setTimeout(() => {
    const target = profile ? $('#vf_name') : $('#vf_id');
    if (target) {
      target.focus();
      if (typeof target.select === 'function') target.select();
    }
  }, 30);
}

function setVendorDialogError(message) {
  const errorEl = $('#vendorDialogError');
  if (errorEl) errorEl.textContent = message || '';
}

export const settingsActions = {
  'set-inform-interval': (el) => {
    const input = $('#s_inform_int');
    if (input) input.value = el.dataset.seconds || '60';
  },

  'restore-deleted-device': async (el) => {
    if (!await confirmDialog({ title: t('Pulihkan perangkat ini?'), message: t('Pendaftaran perangkat {id} dipulihkan. Modem akan terdaftar lagi pada Inform berikutnya.', { id: el.dataset.id }), confirmLabel: t('Ya, pulihkan') })) return;
    const result = await api(`/api/devices/deleted/${encodeURIComponent(el.dataset.id)}/restore`, { method: 'POST' });
    toast(result.ok ? t('Pendaftaran perangkat dipulihkan') : (result.error || t('Gagal memulihkan')), result.ok ? 'info' : 'error');
    if (result.ok) await refresh();
  },

  'save-settings': async () => {
    await saveSettings();
  },

  'set-settings-tab': (el) => {
    const root = el.closest('.settings-shell');
    const tab = el.dataset.settingsTab;
    if (!root || !tab) return;

    root.querySelectorAll('.settings-nav-item').forEach((button) => {
      const active = button.dataset.settingsTab === tab;
      button.classList.toggle('active', active);
      button.setAttribute('aria-selected', String(active));
    });

    root.querySelectorAll('[data-settings-panel]').forEach((panel) => {
      const active = panel.dataset.settingsPanel === tab;
      panel.classList.toggle('active', active);
      panel.hidden = !active;
    });

    try {
      sessionStorage.setItem('rustacs.settings.tab', tab);
    } catch (_) {}
  },

  'save-panel-user': async () => {
    try {
      const r = await api('/api/users', { method: 'POST', body: JSON.stringify({
        username: fieldValue('#u_username', '').trim(),
        display_name: fieldValue('#u_display_name', '').trim(),
        title: fieldValue('#u_title', '').trim(),
        role: fieldValue('#u_role', 'viewer'),
        password: fieldValue('#u_password', ''),
        enabled: fieldValue('#u_enabled', 'true') === 'true',
      }) });
      toast(r.ok ? t('Pengguna tersimpan') : (r.error || t('Gagal menyimpan pengguna')), r.ok ? 'info' : 'error');
      if (r.ok) { await checkAuth(); await refresh(); }
    } catch (error) {
      toast(t('Gagal menyimpan pengguna: {error}', { error: error?.message || error }), 'error');
    }
  },
  'edit-panel-user': (el) => {
    const set = (sel, v) => { const n = $(sel); if (n) n.value = v; };
    set('#u_username', el.dataset.username || '');
    set('#u_display_name', el.dataset.displayName || '');
    set('#u_title', el.dataset.title || '');
    set('#u_role', el.dataset.role || 'viewer');
    set('#u_enabled', el.dataset.enabled === '0' ? 'false' : 'true');
    set('#u_password', '');
    toast(t('Mengedit {username}. Password dikosongkan = password lama dipertahankan.', { username: el.dataset.username || '' }));
    $('#u_display_name')?.focus();
    $('#u_display_name')?.scrollIntoView({ behavior: 'smooth', block: 'center' });
  },
  'delete-panel-user': async (el) => {
    const username = el.dataset.username || '';
    const displayName = el.dataset.displayName || '';
    const title = el.dataset.title || '';
    const who = displayName
      ? t('username {username} ({name}{title})', { username, name: displayName, title: title ? `, ${title}` : '' })
      : t('username {username}', { username });
    if (!await confirmDialog({ title: t('Hapus pengguna ini?'), message: t('Pengguna {who} akan dihapus. Akun ini langsung tidak bisa login lagi.', { who }), confirmLabel: t('Yakin hapus') })) return;
    try {
      // Query parameter, bukan segmen path: username lama berkarakter
      // khusus (spasi, @, /, #, %) tetap terkirim utuh ke backend.
      const r = await api('/api/users?username=' + encodeURIComponent(username), { method: 'DELETE' });
      toast(r.ok
        ? t('Pengguna {who} dihapus', { who })
        : (r.error || t('Gagal menghapus pengguna {who}', { who })), r.ok ? 'info' : 'error');
      if (r.ok) await refresh();
    } catch (error) {
      toast(t('Gagal menghapus pengguna {who}: {error}', { who, error: error?.message || error }), 'error');
    }
  },

  'check-update': async () => {
    const box = $('#updateRes');
    const btn = $('#applyUpdateBtn');
    if (box) box.textContent = t('Mengecek GitHub…');
    if (btn) btn.disabled = true;
    const st = await api('/api/update/status', { timeoutMs: 8000 }).catch(() => null);
    // Laporan verifikasi update terakhir selalu tampil, juga saat
    // ada versi baru (dulu hilang tepat pada keadaan itu).
    const verifyBox = $('#updateVerify');
    if (verifyBox) verifyBox.innerHTML = updateVerificationHtml(st);
    const logHtml = '';
    const r = await api('/api/update/check', { timeoutMs: 20000 }).catch((e) => ({ ok: false, error: e?.message || String(e) }));
    if (!r.ok) {
      if (box) box.innerHTML = esc(r.error || t('Cek versi gagal')) + logHtml;
      return;
    }
    if (r.update_available) {
      if (box) box.innerHTML = `<strong>${esc(t('Ada versi baru'))}: v${esc(r.latest_version)}</strong> (${esc(t('sekarang'))} v${esc(r.current_version)})`
        + (r.asset_ready
          ? `<br>${esc(t('Binary siap'))}: ${esc(r.asset_name)}. ${esc(t('Klik Pasang pembaruan sekarang untuk memasang.'))}`
          : `<br>${esc(t('Paket rilis untuk perangkat ini belum tersedia; tunggu rilis lengkap.'))}`)
        + (r.notes ? `<br><span class="muted">${esc(String(r.notes).slice(0, 600))}</span>` : '');
      if (btn) btn.disabled = !r.asset_ready;
    } else if (box) {
      box.innerHTML = esc(t('Sudah versi terbaru (v{version}).', { version: r.current_version })) + logHtml;
    }
  },

  'apply-update': async () => {
    if (!await confirmDialog({ title: t('Pasang pembaruan sekarang?'), message: t('Program lama dan data panel dicadangkan dulu, lalu ACS restart sendiri sekitar 1 menit. Data tidak hilang. Bila gagal sehat, ACS kembali ke versi lama.'), confirmLabel: t('Ya, pasang pembaruan') })) return;
    const box = $('#updateRes');
    const btn = $('#applyUpdateBtn');
    const verifyBox = $('#updateVerify');
    if (btn) btn.disabled = true;
    if (box) box.textContent = t('Mengunduh, memeriksa sidik berkas, mencadangkan data, memasang… jangan tutup halaman ini.');
    // Progres tahap update tampil saat berjalan: poll status server
    // berkala (tahap terakhir dari log + laporan verifikasi), bukan
    // hanya menunggu health hidup tanpa kabar.
    let polling = true;
    const pollStatus = async () => {
      while (polling) {
        const st = await api('/api/update/status', { timeoutMs: 5000 }).catch(() => null);
        if (!polling) break;
        if (st) {
          if (verifyBox) verifyBox.innerHTML = updateVerificationHtml(st);
          const lastStage = Array.isArray(st.log) && st.log.length
            ? String(st.log[st.log.length - 1]) : '';
          if (box && (st.updating || lastStage)) {
            box.textContent = `${t('Update sedang berjalan…')}${lastStage ? ` ${t('Tahap terakhir')}: ${lastStage}` : ''} ${t('Jangan tutup halaman ini.')}`;
          }
        }
        await new Promise((resolve) => setTimeout(resolve, 2000));
      }
    };
    const pollPromise = pollStatus();
    const r = await api('/api/update/apply', { method: 'POST' })
      .catch((e) => ({ ok: false, error: e?.message || String(e) }));
    if (!r.ok && /524|timeout|timed out|network|fetch/i.test(String(r.error || ''))) {
      // Proxy timeout bukan bukti update gagal: lanjut pantau.
      if (box) box.textContent = t('Koneksi panel terputus sesaat (server mungkin sedang restart); memantau tahap update…');
    } else if (!r.ok) {
      polling = false;
      await pollPromise.catch(() => {});
      if (box) box.textContent = r.error || t('Update gagal; versi lama tetap jalan.');
      toast(r.error || t('Update gagal'), 'error');
      if (btn) btn.disabled = false;
      return;
    }
    if (box) box.textContent = r.message + ' ' + t('Menunggu ACS hidup lagi…');
    toast(t('Update terpasang, ACS restart'), 'info');
    // Tunggu health hidup (poll status tetap jalan menampilkan
    // tahap), lalu muat ulang panel agar versi baru tampil.
    for (let i = 0; i < 45; i += 1) {
      await new Promise((resolve) => setTimeout(resolve, 2000));
      try {
        const h = await fetch('/api/health', { cache: 'no-store' }).then((x) => x.json());
        if (h?.status === 'ok') { polling = false; window.location.reload(); return; }
      } catch (_) { /* masih restart */ }
    }
    polling = false;
    if (box) box.textContent = t('ACS belum menjawab. Tunggu sebentar lalu muat ulang halaman; bila tetap gagal, rollback otomatis berjalan.');
  },

  'test-alarm-webhook': async () => {
    const box = $('#alarmTestRes');
    if (box) box.textContent = t('Mengirim tes…');
    const r = await api('/api/alarm-webhook/test', { method: 'POST' });
    if (box) box.textContent = r.ok ? t('Tes webhook berhasil terkirim.') : (r.error || t('Tes webhook gagal'));
    toast(r.ok ? t('Tes webhook berhasil') : (r.error || t('Tes webhook gagal')), r.ok ? 'info' : 'error');
  },

  // Token/chat baru diketik (atau sudah tersimpan) langsung menentukan
  // tombol Tes kirim + label status, tanpa menunggu muat ulang halaman.
  'telegram-backup-fields': () => {
    const token = $('#s_tg_backup_token');
    const chat = $('#s_tg_backup_chat');
    const enabled = fieldValue('#s_tg_backup_enabled', 'true') !== 'false';
    const ready = Boolean((token?.dataset.stored === 'true' || token?.value.trim())
      && (chat?.dataset.stored === 'true' || chat?.value.trim()));
    const btn = $('#tgBackupTestBtn');
    if (btn) {
      btn.disabled = !(enabled && ready);
      btn.title = enabled && ready ? '' : t('Isi token bot + chat ID dulu, lalu simpan');
    }
    const status = $('#tgBackupStatus');
    if (status && enabled && !ready) status.textContent = t('Menunggu token bot + chat ID');
    else if (status && enabled && ready) status.textContent = t('Token bot + chat ID terisi — simpan untuk mengaktifkan');
  },

  'test-telegram-backup': async () => {
    const box = $('#telegramBackupRes');
    if ($('#tgBackupTestBtn')?.disabled) {
      if (box) box.textContent = t('Menunggu token bot + chat ID');
      toast(t('Menunggu token bot + chat ID'), 'error');
      return;
    }
    if (box) box.textContent = t('Menyimpan pengaturan lalu membuat dan mengirim backup ke Telegram…');
    const saved = await saveSettings();
    if (!saved?.ok) { if (box) box.textContent = saved?.error || t('Pengaturan belum tersimpan'); return; }
    const r = await api('/api/telegram-backup/test', { method: 'POST', timeoutMs: 600000 });
    if (box) box.textContent = r.ok
      ? t('Backup terkirim ke Telegram: {file} ({parts} bagian).', { file: r.file || '-', parts: r.parts || 1 })
      : (r.error || t('Tes backup Telegram gagal'));
    toast(r.ok ? t('Backup Telegram terkirim') : (r.error || t('Tes backup Telegram gagal')), r.ok ? 'info' : 'error');
    if (r.ok) await refresh();
  },

  'bulk-preview': async () => {
    const target = fieldValue('#bulkPreviewTarget', 'online');
    const box = $('#bulkPreviewRes');
    if (box) box.textContent = t('Memuat pratinjau…');
    const r = await api('/api/devices/bulk-preview', { method: 'POST', body: JSON.stringify({ target }) });
    if (box) box.innerHTML = r.ok
      ? `<strong>${esc(r.count)} modem</strong> akan terkena aksi (total ${esc(r.total)}, online ${esc(r.online)}).<br>${(r.sample || []).map((d) => `${esc(d.pppoe || '-')} · ${esc(d.model || '-')} · ${esc(d.serial || '-')}`).join('<br>')}`
      : esc(r.error || t('Pratinjau gagal'));
  },

  'set-bulk-role': (el) => {
    const section = el.closest('[data-bulk-account]');
    const role = ['super', 'user', 'wan'].includes(el.dataset.bulkRoleBtn) ? el.dataset.bulkRoleBtn : 'super';
    if (!section) return;

    section.querySelectorAll('[data-bulk-role-btn]').forEach((button) => {
      const active = button.dataset.bulkRoleBtn === role;
      button.classList.toggle('active', active);
      button.setAttribute('aria-selected', String(active));
    });

    section.querySelectorAll('[data-bulk-panel]').forEach((panel) => {
      const active = panel.dataset.bulkPanel === role;
      panel.hidden = !active;
    });
  },

  'open-vendor-dialog': (el) => {
    openVendorDialog(el.dataset.id || '');
  },

  'close-vendor-dialog': () => {
    closeVendorDialog();
  },

  'save-vendor-profile': async () => {
    const dialog = $('#vendorDialog');
    const editingId = dialog?.dataset.editingId || '';
    const payload = readVendorDialog();

    if (!editingId && !payload.id) {
      setVendorDialogError(t('ID profil vendor wajib diisi'));
      $('#vf_id')?.focus();
      return;
    }
    if (!payload.name) {
      setVendorDialogError(t('Nama profil vendor wajib diisi'));
      $('#vf_name')?.focus();
      return;
    }
    if (editingId) payload.id = editingId;

    setVendorDialogError('');
    const result = await api(
      editingId ? `/api/profiles/${encodeURIComponent(editingId)}` : '/api/profiles',
      {
        method: editingId ? 'PUT' : 'POST',
        body: JSON.stringify(payload),
      }
    );

    if (result.ok) {
      closeVendorDialog();
      const profileName = result.profile?.name || payload.name;
      toast(editingId
        ? t('Profil vendor "{name}" diperbarui', { name: profileName })
        : t('Profil vendor "{name}" ditambahkan', { name: profileName }));
      await refresh();
    } else {
      setVendorDialogError(result.error || t('Gagal menyimpan profil vendor'));
    }
  },

  'delete-vendor-profile': async (el) => {
    const id = el.dataset.id || '';
    const name = el.dataset.name || id;
    if (!id) return;
    if (!await confirmDialog({ title: t('Hapus profil vendor ini?'), message: t('Profil vendor "{name}" ({id}) akan dihapus.\n\nPerangkat yang memakai profil ini akan kembali memakai pencocokan otomatis / profil modem umum.', { name, id }), confirmLabel: t('Yakin hapus') })) {
      return;
    }

    const result = await api(`/api/profiles/${encodeURIComponent(id)}`, {
      method: 'DELETE',
    });
    if (result.ok) {
      toast(t('Profil vendor "{name}" dihapus', { name }));
      await refresh();
    } else {
      toast(result.error || t('Gagal menghapus profil vendor'), 'error');
    }
  },

  'logo-file-picked': (el) => {
    const name = el.files?.[0]?.name;
    const label = $('#logoFileName');
    if (label) label.textContent = name || t('Belum ada berkas dipilih');
  },
  'upload-logo': async () => {
    const file = $('#logoFile')?.files?.[0];
    if (!file) {
      toast(t('Pilih file gambar logo terlebih dahulu'));
      return;
    }
    if (!['image/png', 'image/jpeg', 'image/webp'].includes(file.type)) {
      toast(t('Format logo harus PNG, JPG, atau WebP (SVG tidak diizinkan)'), 'error');
      return;
    }

    let optimized;
    try {
      optimized = await optimizeLogoFile(file);
    } catch (error) {
      toast(error.message || t('Gagal memproses gambar logo'), 'error');
      return;
    }

    const result = await fetch('/api/upload-logo', {
      method: 'POST',
      headers: { 'Content-Type': optimized.type || 'image/webp' },
      body: optimized,
    }).then((response) => response.json());

    if (result.ok) {
      const sizeKb = Math.max(1, Math.round((optimized.size || result.size || 0) / 1024));
      toast(t('Logo diperbarui ({size} KB)', { size: sizeKb }));
      applyLogo(true);
    } else {
      toast(result.error || t('Gagal mengunggah logo'), 'error');
    }
  },

  'reset-logo': async () => {
    const result = await api('/api/logo', { method: 'DELETE' });
    if (result.ok) {
      resetLogoVisual();
      toast(t('Logo direset ke default'));
    } else {
      toast(result.error || t('Gagal mereset logo'), 'error');
    }
  },

  'toggle-bulk-acs-state': (el) => {
    const enabled = el.value === 'true';
    setBulkButtonState({
      enabled,
      buttonSelector: '#btnRunBulkAcs',
      tagSelector: '#acsUrlStatusTag',
    });
  },

  'run-bulk-acs': async () => {
    if ($('#s_acs_enabled')?.value !== 'true') {
      toast(t('Aktifkan status fitur ubah URL TR-069 terlebih dahulu'));
      return;
    }

    const url = ($('#s_acs_url')?.value || '').trim();
    const username = ($('#s_acs_user')?.value || '').trim();
    const password = ($('#s_acs_pass')?.value || '').trim();
    const target = $('#s_acs_target')?.value || 'online';
    const summon = Boolean($('#s_acs_summon')?.checked);

    if (!url.startsWith('http://') && !url.startsWith('https://')) {
      toast(t('URL TR-069 harus diawali http:// atau https://'), 'error');
      return;
    }

    const targetLabel = $('#s_acs_target')?.selectedOptions?.[0]?.textContent || target;
    const confirmed = await confirmDialog({ title: t('Ubah alamat ACS massal?'), message: t('PERHATIAN: ubah URL TR-069 / ACS massal.\n\nURL baru: {url}\nTarget: {target}\n\nPastikan URL baru dapat diakses semua ONT target agar perangkat tidak terputus dari ACS.', { url, target: targetLabel }), confirmLabel: t('Ya, lanjutkan') });
    if (!confirmed) return;

    { const saved = await saveSettings(); if (!saved?.ok) return; }
    setBulkResult('#bulkAcsResult', t('Mengantrekan perubahan URL TR-069 ke ONT target...'));

    const result = await api('/api/devices/bulk-acs-url', {
      method: 'POST',
      body: JSON.stringify({ url, username, password, target, summon }),
    });

    if (result.ok) {
      toast(result.message || t('Perubahan URL TR-069 diantrekan'));
      setBulkResult('#bulkAcsResult', result.message || t('Perubahan URL TR-069 diantrekan'));
    } else {
      const message = result.error || t('Gagal menjalankan perubahan URL massal');
      toast(message, 'error');
      setBulkResult('#bulkAcsResult', message, 'error');
    }
  },

  'apply-inform-interval-all': async (el) => {
    const target = el.dataset.target || 'online';
    const seconds = normalizeInterval($('#s_inform_int')?.value);
    if (seconds === null) {
      toast(t('Jeda laporan berkala modem harus bilangan bulat 30-86400 detik'), 'error');
      return;
    }
    const targetLabel = target === 'online' ? t('semua modem online') : t('semua modem terdaftar');
    if (!await confirmDialog({ title: t('Terapkan jeda laporan?'), message: t('Jeda laporan berkala {seconds} detik diterapkan ke {target} sekarang.', { seconds, target: targetLabel }), confirmLabel: t('Ya, terapkan') })) return;

    { const saved = await saveSettings(); if (!saved?.ok) return; }
    setBulkResult('#informBulkRes', t('Mengirim jeda laporan berkala ke modem...'));

    const result = await api('/api/devices/bulk-inform-interval', {
      method: 'POST',
      body: JSON.stringify({ interval: seconds, target, summon: true }),
    });

    if (result.ok) {
      toast(result.message || t('Jeda laporan berkala diantrekan'));
      setBulkResult('#informBulkRes', result.message || t('Jeda laporan berkala diantrekan'));
    } else {
      const message = result.error || t('Gagal mengirim jeda laporan berkala');
      toast(message, 'error');
      setBulkResult('#informBulkRes', message, 'error');
    }
  },

  'toggle-bulk-su-state': (el) => {
    const enabled = el.value === 'true';
    setBulkButtonState({
      enabled,
      buttonSelector: '#btnRunBulkSu',
      tagSelector: '#suStatusTag',
    });
  },

  'run-bulk-su': async () => {
    if ($('#s_su_enabled')?.value !== 'true') {
      toast(t('Aktifkan status fitur massal terlebih dahulu'));
      return;
    }

    const username = ($('#s_su_user')?.value || '').trim();
    const password = ($('#s_su_pass')?.value || '').trim();
    const target = $('#s_su_target')?.value || 'online';
    const summon = Boolean($('#s_su_summon')?.checked);

    if (!username && !password) {
      toast(t('Isi minimal username atau password SuperAdmin baru'));
      return;
    }

    const targetLabel = $('#s_su_target')?.selectedOptions?.[0]?.textContent || target;
    const unchanged = t('(tidak diubah)');
    const confirmed = await confirmDialog({ title: t('Ganti akun admin modem massal?'), message: t('Yakin jalankan ganti SuperUser login ONU secara massal?\n\nTarget: {target}\nUsername baru: {username}\nPassword baru: {password}\nAuto summon: {summon}', {
      target: targetLabel,
      username: username || unchanged,
      password: password ? '••••••••' : unchanged,
      summon: summon ? t('Ya') : t('Tidak'),
    }), confirmLabel: t('Ya, jalankan') });
    if (!confirmed) return;

    { const saved = await saveSettings(); if (!saved?.ok) return; }
    setBulkResult('#bulkSuResult', t('Mengantrekan task SuperUser ke ONT target...'));

    const result = await api('/api/devices/bulk-superuser', {
      method: 'POST',
      body: JSON.stringify({ username, password, target, summon }),
    });

    if (result.ok) {
      toast(result.message || t('Task SuperUser diantrekan'));
      setBulkResult(
        '#bulkSuResult',
        t('{message} (total perangkat tersimpan: {total})', {
          message: result.message || t('Task SuperUser diantrekan'),
          total: result.total_devices ?? '-',
        })
      );
    } else {
      const message = result.error || t('Gagal menjalankan ganti SuperUser massal');
      toast(message, 'error');
      setBulkResult('#bulkSuResult', message, 'error');
    }
  },

  'toggle-bulk-ru-state': (el) => {
    const enabled = el.value === 'true';
    setBulkButtonState({
      enabled,
      buttonSelector: '#btnRunBulkRu',
      tagSelector: '#ruStatusTag',
    });
  },

  'run-bulk-ru': async () => {
    if ($('#s_ru_enabled')?.value !== 'true') {
      toast(t('Aktifkan status fitur massal terlebih dahulu'));
      return;
    }

    const username = ($('#s_ru_user')?.value || '').trim();
    const password = ($('#s_ru_pass')?.value || '').trim();
    const target = $('#s_ru_target')?.value || 'online';
    const summon = Boolean($('#s_ru_summon')?.checked);

    if (!username && !password) {
      toast(t('Isi minimal username atau password User Biasa baru'));
      return;
    }

    const targetLabel = $('#s_ru_target')?.selectedOptions?.[0]?.textContent || target;
    const unchanged = t('(tidak diubah)');
    const confirmed = await confirmDialog({ title: t('Ganti akun biasa modem massal?'), message: t('Yakin jalankan ganti User Biasa login ONU secara massal?\n\nTarget: {target}\nUsername baru: {username}\nPassword baru: {password}\nAuto summon: {summon}', {
      target: targetLabel,
      username: username || unchanged,
      password: password ? '••••••••' : unchanged,
      summon: summon ? t('Ya') : t('Tidak'),
    }), confirmLabel: t('Ya, jalankan') });
    if (!confirmed) return;

    { const saved = await saveSettings(); if (!saved?.ok) return; }
    setBulkResult('#bulkRuResult', t('Mengantrekan task User Biasa ke ONT target...'));

    const result = await api('/api/devices/bulk-user', {
      method: 'POST',
      body: JSON.stringify({ username, password, target, summon }),
    });

    if (result.ok) {
      toast(result.message || t('Task User Biasa diantrekan'));
      setBulkResult(
        '#bulkRuResult',
        t('{message} (total perangkat tersimpan: {total})', {
          message: result.message || t('Task User Biasa diantrekan'),
          total: result.total_devices ?? '-',
        })
      );
    } else {
      const message = result.error || t('Gagal menjalankan ganti User Biasa massal');
      toast(message, 'error');
      setBulkResult('#bulkRuResult', message, 'error');
    }
  },

  'toggle-bulk-wu-state': (el) => {
    const enabled = el.value === 'true';
    setBulkButtonState({
      enabled,
      buttonSelector: '#btnRunBulkWu',
      tagSelector: '#wuStatusTag',
    });
  },

  'run-bulk-wu': async () => {
    if ($('#s_wu_enabled')?.value !== 'true') {
      toast(t('Aktifkan status fitur massal terlebih dahulu'));
      return;
    }

    const username = ($('#s_wu_user')?.value || '').trim();
    const password = ($('#s_wu_pass')?.value || '').trim();
    const target = $('#s_wu_target')?.value || 'online';
    const summon = Boolean($('#s_wu_summon')?.checked);

    if (!username && !password) {
      toast(t('Isi minimal username atau password WAN Remote User baru'));
      return;
    }

    const targetLabel = $('#s_wu_target')?.selectedOptions?.[0]?.textContent || target;
    const unchanged = t('(tidak diubah)');
    const confirmed = await confirmDialog({ title: t('Ganti akun jarak jauh modem massal?'), message: t('Yakin jalankan ganti WAN Remote User login ONU secara massal?\n\nTarget: {target}\nUsername baru: {username}\nPassword baru: {password}\nAuto summon: {summon}', {
      target: targetLabel,
      username: username || unchanged,
      password: password ? '••••••••' : unchanged,
      summon: summon ? t('Ya') : t('Tidak'),
    }), confirmLabel: t('Ya, jalankan') });
    if (!confirmed) return;

    { const saved = await saveSettings(); if (!saved?.ok) return; }
    setBulkResult('#bulkWuResult', t('Mengantrekan task WAN Remote User ke ONT target...'));

    const result = await api('/api/devices/bulk-wan-user', {
      method: 'POST',
      body: JSON.stringify({ username, password, target, summon }),
    });

    if (result.ok) {
      toast(result.message || t('Task WAN Remote User diantrekan'));
      setBulkResult(
        '#bulkWuResult',
        t('{message} (total perangkat tersimpan: {total})', {
          message: result.message || t('Task WAN Remote User diantrekan'),
          total: result.total_devices ?? '-',
        })
      );
    } else {
      const message = result.error || t('Gagal menjalankan ganti WAN Remote User massal');
      toast(message, 'error');
      setBulkResult('#bulkWuResult', message, 'error');
    }
  },
};
