import { esc } from '../../../core/utils.js?v=0.3.22';
import { icon } from '../../../core/icons.js?v=0.3.22';
import { t } from '../../../core/i18n.js?v=0.3.22';

function targetOptions(profiles, selected) {
  const target = selected || 'online';
  return `
    <option value="online" ${target === 'online' ? 'selected' : ''}>${t('Hanya ONT online (< 10 menit)')}</option>
    <option value="all" ${target === 'all' ? 'selected' : ''}>${t('Semua ONT terdaftar (online + offline)')}</option>
    ${profiles.map((profile) => `
      <option value="${esc(profile.id)}" ${target === profile.id ? 'selected' : ''}>${t('Khusus vendor: {name}', { name: esc(profile.name) })}</option>`).join('')}`;
}

const ROLE_CONFIG = {
  super: {
    key: 'superuser',
    prefix: 'su',
    title: () => t('SuperAdmin'),
    desc: () => t('Akun admin penuh web GUI ONT'),
    action: 'run-bulk-su',
    buttonId: 'btnRunBulkSu',
    resultId: 'bulkSuResult',
    statusId: 'suStatusTag',
    toggleAction: 'toggle-bulk-su-state',
    icon: 'key',
  },
  user: {
    key: 'user',
    prefix: 'ru',
    title: () => t('User Biasa'),
    desc: () => t('Akun pengguna biasa web GUI ONT'),
    action: 'run-bulk-ru',
    buttonId: 'btnRunBulkRu',
    resultId: 'bulkRuResult',
    statusId: 'ruStatusTag',
    toggleAction: 'toggle-bulk-ru-state',
    icon: 'user',
  },
  wan: {
    key: 'wan_user',
    prefix: 'wu',
    title: () => t('WAN Remote User'),
    desc: () => t('Akun remote access modem via WAN (Tenda)'),
    action: 'run-bulk-wu',
    buttonId: 'btnRunBulkWu',
    resultId: 'bulkWuResult',
    statusId: 'wuStatusTag',
    toggleAction: 'toggle-bulk-wu-state',
    icon: 'globe',
  },
};

function renderRolePanel(role, settings, profiles) {
  const cfg = ROLE_CONFIG[role];
  const { key, prefix } = cfg;
  const enabled = settings[`bulk_${key}_enabled`] === 'true';
  const target = settings[`bulk_${key}_target`];
  const username = settings[`bulk_${key}_user`];
  const password = settings[`bulk_${key}_pass`];
  const auto = settings[`bulk_${key}_auto`];
  const roleTitle = cfg.title();
  const roleDesc = cfg.desc();

  return `
    <div class="bulk-role-panel" data-bulk-panel="${role}" ${role === 'super' ? '' : 'hidden'}>
      <div class="bulk-role-head">
        <div>
          <strong>${roleTitle}</strong>
          <small>${roleDesc}</small>
        </div>
        <span class="tag ${enabled ? 'tag-on' : 'tag-warn'}" id="${cfg.statusId}">
          ${enabled ? t('Aktif') : t('Nonaktif')}
        </span>
      </div>

      <div class="form-grid mb-12">
        <div class="field">
          <label for="s_${prefix}_enabled">${t('Status fitur')}</label>
          <select id="s_${prefix}_enabled" data-change="${cfg.toggleAction}">
            <option value="false" ${!enabled ? 'selected' : ''}>${t('Nonaktif (terkunci aman)')}</option>
            <option value="true" ${enabled ? 'selected' : ''}>${t('Aktif - siap dijalankan')}</option>
          </select>
        </div>
        <div class="field">
          <label for="s_${prefix}_target">${t('Target perangkat ONU')}</label>
          <select id="s_${prefix}_target">${targetOptions(profiles, target)}</select>
        </div>
        <div class="field">
          <label for="s_${prefix}_user">${t('Username {role} baru (opsional)', { role: roleTitle })}</label>
          <input
            id="s_${prefix}_user"
            class="mono"
            placeholder="${t('Kosongkan jika hanya ubah password')}"
            value="${esc(username || '')}">
        </div>
        <div class="field">
          <label for="s_${prefix}_pass">${t('Password {role} baru', { role: roleTitle })}</label>
          <input
            id="s_${prefix}_pass"
            type="password"
            class="mono"
            placeholder="${t('Masukkan password {role} baru', { role: roleTitle })}"
            value="">
        </div>
      </div>

      <div class="settings-actions-row">
        <div class="settings-options">
          <label class="checkbox-row">
            <input type="checkbox" id="s_${prefix}_auto" ${auto === 'true' ? 'checked' : ''}>
            <span>${t('<strong>Auto-terapkan saat ONT baru / reboot</strong> (BOOTSTRAP/BOOT)')}</span>
          </label>
          <label class="checkbox-row">
            <input type="checkbox" id="s_${prefix}_summon" checked>
            <span>${t('Langsung <strong>Summon</strong> ONT online di background')}</span>
          </label>
        </div>
        <div class="row-wrap">
          <button type="button" class="btn btn-ghost btn-sm" data-action="save-settings">
            ${icon('save', 'icon-sm')} ${t('Simpan')}
          </button>
          <button
            type="button"
            class="btn btn-sm"
            id="${cfg.buttonId}"
            data-action="${cfg.action}"
            ${enabled ? '' : 'disabled'}>
            ${icon('zap', 'icon-sm')} ${t('Jalankan massal')}
          </button>
        </div>
      </div>
      <div id="${cfg.resultId}" class="result-text"></div>
    </div>`;
}

function roleButton(role, label, desc, active = false) {
  const cfg = ROLE_CONFIG[role];
  return `
    <button
      type="button"
      class="bulk-role-btn ${active ? 'active' : ''}"
      data-action="set-bulk-role"
      data-bulk-role-btn="${role}"
      role="tab"
      aria-selected="${active ? 'true' : 'false'}">
      <span class="bulk-role-icon">${icon(cfg.icon, 'icon-sm')}</span>
      <span><strong>${t(label)}</strong><small>${t(desc)}</small></span>
    </button>`;
}

export function renderBulkAccountSection(settings, profiles) {
  return `
    <section class="panel settings-span-6" data-bulk-account>
      <div class="panel-head">
        <div>
          <h2>${t('Ganti akun login ONT massal')}</h2>
          <p>${t('Pilih SuperAdmin, User Biasa, atau WAN Remote User, lalu ubah username/password massal. Path TR-069 dideteksi otomatis untuk ZTE, Huawei, FiberHome, CIOT/ZICG, Tenda/TDTC, dan Nokia.')}</p>
        </div>
        <span class="tag tag-info">${t('3 role')}</span>
      </div>

      <div class="panel-body">
        <div class="bulk-role-switch" role="tablist" aria-label="${t('Jenis akun yang diubah')}">
          ${roleButton('super', 'SuperAdmin', 'Admin penuh ONT', true)}
          ${roleButton('user', 'User Biasa', 'Akun pengguna ONT')}
          ${roleButton('wan', 'WAN Remote User', 'Remote access modem via WAN (Tenda)')}
        </div>

        ${renderRolePanel('super', settings, profiles)}
        ${renderRolePanel('user', settings, profiles)}
        ${renderRolePanel('wan', settings, profiles)}
      </div>
    </section>`;
}
