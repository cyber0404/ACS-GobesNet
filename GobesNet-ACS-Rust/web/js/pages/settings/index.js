import { api, auditActionLabel, currentRenderSeq, plainServerText, renderStale } from '../../core/api.js?v=0.3.34';
import { icon } from '../../core/icons.js?v=0.3.34';
import { formatDateTime, t } from '../../core/i18n.js?v=0.3.34';
import { renderAutoRefreshSection } from './sections/auto-refresh.js?v=0.3.34';
import { renderOpticalThresholdsSection } from './sections/optical-thresholds.js?v=0.3.34';
import { renderBrandingSection } from './sections/branding.js?v=0.3.34';
import { renderSecurityAuthSection } from './sections/security-auth.js?v=0.3.34';
import { renderBulkAcsSection } from './sections/bulk-acs.js?v=0.3.34';
import { renderBulkAccountSection } from './sections/bulk-account.js?v=0.3.34';
import { renderHealthAlarmSection } from './sections/health-alarm.js?v=0.3.34';
import { renderVendorProfilesSection } from './sections/vendor-profiles.js?v=0.3.34';
import { cleanDisplayText, esc, snapshotStampHtml, updateVerificationHtml } from '../../core/utils.js?v=0.3.34';
import { state } from '../../core/state.js?v=0.3.34';

const SETTINGS_TABS = [
  ['umum', 'refresh', t('Umum'), t('Cek ulang otomatis & batas sinyal')],
  // Pengguna mudah dijangkau: tepat sesudah Umum, bukan paling bawah
  // yang di layar pendek harus menggulir jauh.
  ['user', 'users', t('Pengguna & peran'), t('Admin, teknisi, hanya lihat')],
  ['identitas', 'edit', t('Identitas'), t('Nama, logo & login admin')],
  ['keamanan', 'key', t('Keamanan'), t('Kata sandi jalur modem & aplikasi')],
  ['massal', 'zap', t('Aksi banyak modem'), t('Ubah banyak modem sekaligus')],
  ['vendor', 'list', t('Merek modem'), t('Profil tiap merek modem')],
  ['data', 'download', t('Data & riwayat aksi'), t('Cadangan data, unduh CSV & riwayat aksi')],
];

function activeTabFromSession() {
  try {
    const saved = sessionStorage.getItem('rustacs.settings.tab');
    if (SETTINGS_TABS.some(([id]) => id === saved)) return saved;
  } catch (_) {}
  return 'umum';
}

function renderTabPanel(id, activeTab, content) {
  const active = id === activeTab;
  return `
    <div
      class="settings-tab-panel ${active ? 'active' : ''}"
      data-settings-panel="${id}"
      role="tabpanel"
      ${active ? '' : 'hidden'}>
      <div class="settings-layout">${content}</div>
    </div>`;
}

// Label aksi audit + pembersih path/kode mentah: satu definisi di
// core/api.js supaya Pengaturan dan Pusat Kendali sama bahasanya.

export async function renderSettings(view) {
  const seq = currentRenderSeq();
  const loadedAt = Date.now();
  const [settings, profiles, audit, health, users, deleted, updateStatus] = await Promise.all([
    api('/api/settings', { timeoutMs: 15000 }),
    api('/api/profiles', { timeoutMs: 15000 }),
    api('/api/audit-log?page=1&limit=50', { timeoutMs: 15000 }).catch(() => ({ items: [] })),
    api('/api/system-health', { timeoutMs: 15000 }).catch(() => null),
    api('/api/users', { timeoutMs: 15000 }).catch(() => ({ items: [], main_admin: 'admin' })),
    api('/api/devices/deleted', { timeoutMs: 15000 }).catch(() => ({ items: [] })),
    // Laporan verifikasi update terakhir langsung tampil; gagal
    // ambil tidak boleh menjatuhkan halaman Pengaturan.
    api('/api/update/status', { timeoutMs: 8000 }).catch(() => null),
  ]);

  if (renderStale(seq)) return;
  const activeTab = activeTabFromSession();
  const autoRefreshOn = settings.auto_refresh_enabled !== 'false';
  const authOn = settings.auth_enabled === 'true';
  const nbiOn = settings.nbi_auth_enabled === 'true';
  const cwmpOn = settings.cwmp_auth_enabled === 'true';

  view.innerHTML = `
    <div class="page settings-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Pengaturan')}</h1>
          <p>${t('Pengaturan panel ini. Pilih bagian di daftar, ubah, lalu simpan.')}</p>
        </div>
        <div class="settings-header-tags">
          <span class="tag ${autoRefreshOn ? 'tag-on' : 'tag-warn'}">${autoRefreshOn ? t('Cek ulang otomatis aktif') : t('Cek ulang otomatis mati')}</span>
          <span class="tag ${authOn ? 'tag-on' : 'tag-warn'}">${authOn ? t('Login admin wajib') : t('Login admin mati')}</span>
          <span class="tag ${nbiOn ? 'tag-on' : 'tag-warn'}">${nbiOn ? t('Jalur aplikasi lain terkunci kata sandi') : t('Jalur aplikasi lain terbuka tanpa kata sandi')}</span>
          <span class="tag ${cwmpOn ? 'tag-on' : 'tag-warn'}">${cwmpOn ? t('Jalur modem melapor terkunci kata sandi') : t('Jalur modem melapor terbuka tanpa kata sandi')}</span>
        </div>
      </header>
      <p class="snapshot-stamp-line">${snapshotStampHtml(health?.generated_at ?? health?.health?.generated_at ?? loadedAt, { manual: state.autoPollOn === false })}${health?.generated_at == null && health?.health?.generated_at == null ? ` <span class="muted">${t('(jam halaman dimuat; server belum mengirim jam snapshot pengaturan)')}</span>` : ''}</p>
      <p class="page-help">${t('Cara pakai: pilih bagian di daftar, ubah yang perlu, lalu klik tombol Simpan di bagian itu. Perubahan belum berlaku sebelum disimpan.')}</p>

      <div class="settings-shell">
        <nav class="settings-nav" role="tablist" aria-label="${t('Bagian pengaturan')}">
          ${SETTINGS_TABS.map(([id, iconName, label, desc]) => {
            const active = id === activeTab;
            return `
              <button
                type="button"
                class="settings-nav-item ${active ? 'active' : ''}"
                data-action="set-settings-tab"
                data-settings-tab="${id}"
                role="tab"
                aria-selected="${active}">
                <span class="settings-nav-icon">${icon(iconName, 'icon-sm')}</span>
                <span class="settings-nav-copy">
                  <strong>${label}</strong>
                  <small>${desc}</small>
                </span>
              </button>`;
          }).join('')}
        </nav>

        <div class="settings-content">
          ${renderTabPanel('umum', activeTab, `
            ${renderAutoRefreshSection(settings)}
            ${renderOpticalThresholdsSection(settings)}
            ${renderHealthAlarmSection(settings, health)}
            <section class="panel settings-span-12"><div class="panel-head"><div>
              <h2>${t('Pembaruan ACS')}</h2>
              <p>${t('Versi sekarang')} <strong>v${esc(health?.version || '-')}</strong>. ${t('Cek versi terbaru di GitHub, lalu pasang langsung dari panel. Sebelum pasang, program lama dan data panel dicadangkan dulu; data tidak hilang. Bila versi baru gagal sehat, ACS kembali sendiri ke versi lama. Hanya admin utama yang bisa memasang.')}</p></div></div>
              <div class="panel-body">
              <div class="settings-actions"><div class="row-wrap">
                <button type="button" class="btn btn-ghost btn-sm" data-action="check-update">${t('Cek versi terbaru')}</button>
                <button type="button" class="btn btn-sm" data-action="apply-update" id="applyUpdateBtn" disabled>${t('Pasang pembaruan sekarang')}</button>
              </div></div>
              <div id="updateRes" class="result-text">${t('Klik Cek versi terbaru untuk memeriksa versi baru di GitHub.')}</div>
              <div id="updateVerify">${updateVerificationHtml(updateStatus)}</div>
              <p class="field-hint">${t('Versi baru diterbitkan berkala; nomor versi contohnya v0.3.34.')}</p>
              </div></section>
            <section class="panel settings-span-12"><div class="panel-head"><div>
              <h2>${t('SmartOLT (multi-OLT)')}</h2>
              <p>${t('OLT diatur di menu SmartOLT, bukan di sini. Klik tombol di bawah untuk membukanya; pengaturan lama sudah pindah otomatis, tidak ada yang hilang.')}</p></div></div>
              <div class="panel-body">
              <div class="settings-actions"><button type="button" class="btn btn-sm" data-action="go" data-page="olt">${t('Buka menu SmartOLT')}</button></div>
              </div></section>
          `)}
          ${renderTabPanel('identitas', activeTab, renderBrandingSection(settings))}
          ${renderTabPanel('keamanan', activeTab, renderSecurityAuthSection(settings))}
          ${renderTabPanel('massal', activeTab, `
            <section class="panel settings-span-12"><div class="panel-head"><div><h2>${t('Lihat modem yang kena aksi massal')}</h2><p>${t('Lihat jumlah dan contoh modem sebelum aksi massal dijalankan.')}</p></div></div>
            <div class="panel-body"><div class="row-wrap"><select id="bulkPreviewTarget" class="input-compact"><option value="online">${t('Online saja')}</option><option value="all">${t('Semua perangkat')}</option></select>
            <button type="button" class="btn btn-ghost btn-sm" data-action="bulk-preview">${t('Lihat dulu modemnya')}</button></div><div id="bulkPreviewRes" class="result-text"></div></div></section>

            ${renderBulkAcsSection(settings, profiles)}
            ${renderBulkAccountSection(settings, profiles)}
          `)}
          ${renderTabPanel('vendor', activeTab, renderVendorProfilesSection(profiles))}
          ${renderTabPanel('data', activeTab, `            <section class="panel settings-span-12 settings-data-audit">
              <h2>${t('Cadangan data & riwayat aksi')}</h2>
              <p>${t('Unduh cadangan seluruh data dan lihat riwayat aksi admin terakhir. Cadangan berisi data modem, simpan di tempat aman.')}</p>
              <div class="settings-data-actions"><a class="btn btn-ghost btn-sm" href="/api/backup.db" download>${t('Unduh cadangan data panel')}</a><a class="btn btn-ghost btn-sm" href="/api/devices/export.csv" download>${t('Unduh daftar semua modem (CSV)')}</a></div>
              ${(deleted.items || []).length ? `<h3>${t('Perangkat terhapus (tidak didaftarkan lagi)')}</h3><div class="table-wrap"><table class="fit-table"><thead><tr><th>${t('Modem')}</th><th>${t('Dihapus')}</th><th></th></tr></thead><tbody>${deleted.items.map((d) => `<tr><td>${esc(plainServerText(d.id))}</td><td class="mono">${esc(formatDateTime(d.deleted_at))}</td><td><button type="button" class="btn btn-ghost btn-sm" data-action="restore-deleted-device" data-id="${esc(d.id)}">${t('Pulihkan pendaftaran')}</button></td></tr>`).join('')}</tbody></table></div>` : ''}
              ${(audit.items || []).length ? `<div class="table-wrap settings-audit-table"><table class="fit-table"><thead><tr><th>${t('Waktu')}</th><th>${t('Aktor')}</th><th>${t('Peran')}</th><th>${t('Aksi')}</th><th>${t('Target')}</th><th>${t('Detail')}</th></tr></thead><tbody>${(() => {
                // Restart ACS & login gagal berurutan digabung ×N +
                // penjelasan, bukan baris berulang memenuhi tabel.
                const explain = (a) => /login_failed/i.test(String(a.action || ''))
                  ? t('Percobaan masuk panel ditolak (kata sandi salah/belum cocok); bukan gangguan modem. Bila berulang dari aktor/IP tidak dikenal, ganti kata sandi admin.')
                  : /restart|reboot/i.test(String(a.action || ''))
                    ? t('Program ACS/modem nyala ulang; modem belum melapor sesudahnya belum tentu offline.')
                    : '';
                const groups = [];
                for (const a of audit.items) {
                  const key = /restart|reboot|login_failed/i.test(String(a.action || ''))
                    ? `gabung|${String(a.action).toLowerCase()}` : null;
                  const last = groups[groups.length - 1];
                  if (key && last && last.key === key) last.rows.push(a);
                  else groups.push({ key, rows: [a] });
                }
                return groups.map(({ rows }) => {
                  const a = rows[0];
                  const note = explain(a);
                  const detail = [plainServerText(cleanDisplayText(a.detail || '-')),
                    rows.length > 1 ? t('digabung dari {n} kejadian serupa berurutan', { n: rows.length }) : '',
                    note].filter((x) => x && x !== '-').join(' · ') || '-';
                  return `<tr><td class="mono">${esc(formatDateTime(a.created_at))}${rows.length > 1 ? ` – ${esc(formatDateTime(rows[rows.length - 1].created_at))}` : ''}</td><td>${esc(a.actor || 'admin')}</td><td>${esc(a.role_label || a.role || 'Admin')}</td><td>${esc(auditActionLabel(a.action))}${rows.length > 1 ? ` <span class="tag tag-info">×${rows.length}</span>` : ''}</td><td>${esc(plainServerText(a.target || '-'))}</td><td>${esc(detail)}</td></tr>`;
                }).join('');
              })()}</tbody></table></div>` : `<p class="muted">${t('Belum ada log audit.')}</p>`}
            </section>
          `)}
          ${renderTabPanel('user', activeTab, (() => {
            const mainAdmin = users.main_admin || 'admin';
            const roleLabel = (role) => ({ admin: t('Admin'), teknisi: t('Teknisi'), viewer: t('Hanya lihat') }[role] || role || '-');
            // Baris lama bernama sama dengan admin utama adalah admin utama
            // itu sendiri (tertutup Identitas): jangan tampilkan dobel dan
            // jangan beri tombol hapus/edit pengguna tambahan.
            const extraUsers = (users.items || []).filter((u) => String(u.username || '').toLowerCase() !== String(mainAdmin).toLowerCase());
            const mainRow = `<tr>
              <td class="mono"><strong>${esc(mainAdmin)}</strong></td>
              <td>-</td><td>${t('Admin utama')}</td>
              <td><span class="tag tag-on">${t('Aktif')}</span></td>
              <td>${t('Admin')}</td><td class="mono">-</td>
              <td><span class="tag tag-warn">${t('Admin utama — tidak bisa dihapus')}</span></td></tr>`;
            const extraRows = extraUsers.map((u) => `<tr>
              <td class="mono">${esc(u.username)}</td>
              <td>${esc(u.display_name || '-')}</td>
              <td>${esc(u.title || '-')}</td>
              <td><span class="tag ${u.enabled ? 'tag-on' : 'tag-off'}">${u.enabled ? t('Aktif') : t('Nonaktif')}</span></td>
              <td>${esc(roleLabel(u.role))}</td>
              <td class="mono">${esc(formatDateTime(u.updated_at))}</td>
              <td><div class="row-wrap"><button type="button" class="btn btn-ghost btn-sm" data-action="edit-panel-user" data-username="${esc(u.username)}" data-display-name="${esc(u.display_name || '')}" data-title="${esc(u.title || '')}" data-role="${esc(u.role)}" data-enabled="${u.enabled ? '1' : '0'}">${t('Edit')}</button>
              <button type="button" class="btn btn-ghost btn-sm btn-danger-ghost" aria-label="${t('Hapus pengguna {label}', { label: esc(u.username) })}" data-action="delete-panel-user" data-username="${esc(u.username)}" data-display-name="${esc(u.display_name || '')}" data-title="${esc(u.title || '')}">${t('Hapus')}</button></div></td></tr>`).join('');
            return `
            <section class="panel settings-span-12"><div class="panel-head"><div>
              <h2>${t('Pengguna & peran panel')}</h2>
              <p>${t('Username dan password dipakai untuk login. Nama orang dan jabatan hanya keterangan siapa pemilik akun, tidak dipakai login. Admin utama dari Identitas selalu paling atas dan tidak bisa dihapus.')}</p></div></div>
              <div class="panel-body">
                <div class="form-grid mb-12">
                  <div class="field"><label for="u_username">${t('Username (untuk login)')}</label><input id="u_username" class="mono" autocomplete="off" placeholder="Contoh: budi"><p class="field-hint">${t('3-32 karakter: huruf, angka, titik, garis bawah, strip.')}</p></div>
                  <div class="field"><label for="u_password">${t('Password')}</label><input id="u_password" type="password" autocomplete="new-password"><p class="field-hint">${t('Pengguna baru minimal 8 karakter. Saat edit, kosongkan bila password tidak diganti.')}</p></div>
                  <div class="field"><label for="u_display_name">${t('Nama orang')}</label><input id="u_display_name" autocomplete="off" placeholder="Contoh: Budi Santoso"><p class="field-hint">${t('Nama asli pemilik akun, bukan untuk login.')}</p></div>
                  <div class="field"><label for="u_title">${t('Jabatan')}</label><input id="u_title" autocomplete="off" placeholder="Contoh: Owner / NOC / Teknisi"><p class="field-hint">${t('Tulis bebas, contoh: Owner, NOC, Teknisi Lapangan.')}</p></div>
                  <div class="field"><label for="u_enabled">${t('Status')}</label><select id="u_enabled"><option value="true">${t('Aktif')}</option><option value="false">${t('Nonaktif')}</option></select><p class="field-hint">${t('Nonaktif = akun tidak bisa login, data tetap tersimpan.')}</p></div>
                  <div class="field"><label for="u_role">${t('Hak akses')}</label><select id="u_role"><option value="teknisi">${t('Teknisi')}</option><option value="viewer">${t('Hanya lihat')}</option><option value="admin">${t('Admin')}</option></select><p class="field-hint">${t('Admin: semua pengaturan termasuk pengguna. Teknisi: lihat detail, ganti password WiFi, summon/refresh, reboot, catatan/ODP, polling OLT. Hanya lihat: hanya melihat, tidak mengubah apa pun.')}</p></div>
                </div>
                <div class="settings-actions mb-12"><button type="button" class="btn btn-sm" data-action="save-panel-user">${t('Simpan pengguna')}</button></div>
                <div class="table-wrap panel-users-wrap"><table class="fit-table panel-users-table"><thead><tr><th>${t('Username')}</th><th>${t('Nama orang')}</th><th>${t('Jabatan')}</th><th>${t('Status')}</th><th>${t('Hak akses')}</th><th>${t('Diperbarui')}</th><th>${t('Aksi')}</th></tr></thead><tbody>
                  ${mainRow}${extraRows}
                </tbody></table></div>
                ${extraUsers.length ? '' : `<p class="muted">${t('Belum ada pengguna tambahan. Isi form di atas lalu klik Simpan pengguna untuk menambah.')}</p>`}
              </div></section>`;
          })())}
        </div>
      </div>
    </div>`;

  // Update yang sedang berjalan saat halaman dibuka: progres tahap
  // diperiksa berkala sampai selesai/pindah halaman.
  if (updateStatus?.updating) {
    const timer = setInterval(async () => {
      const box = document.querySelector('#updateVerify');
      if (!box || !box.isConnected) { clearInterval(timer); return; }
      const st = await api('/api/update/status', { timeoutMs: 5000 }).catch(() => null);
      if (!st) return;
      box.innerHTML = updateVerificationHtml(st);
      if (!st.updating) clearInterval(timer);
    }, 2000);
  }
}
