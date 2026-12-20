import { esc } from '../../../core/utils.js?v=0.3.17';
import { icon } from '../../../core/icons.js?v=0.3.17';
import { state } from '../../../core/state.js?v=0.3.17';
import { t } from '../../../core/i18n.js?v=0.3.17';

const KNOWN_USERS = [
  [t('SuperAdmin User (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminName'],
  [t('SuperAdmin Pass (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminPassword'],
  [t('Admin Enable (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminEnable'],
  [t('User Biasa (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserName'],
  [t('Pass Biasa (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserPassword'],
  [t('WAN Remote User (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserName'],
  [t('WAN Remote Pass (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserPassword'],
  [t('SuperAdmin User (ZTE)'), 'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName'],
  [t('SuperAdmin Pass (ZTE)'), 'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword'],
  [t('SuperAdmin User (CMCC)'), 'InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username'],
  [t('SuperAdmin Pass (CMCC)'), 'InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password'],
  [t('TeleCom Enable (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Enable'],
  [t('SuperAdmin User (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.UserName'],
  [t('SuperAdmin User (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Username'],
  [t('SuperAdmin Pass (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Password'],
  [t('User Biasa (CT-COM)'), 'InternetGatewayDevice.X_CT-COM_UserInfo.UserName'],
  [t('SuperAdmin User (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName'],
  [t('SuperAdmin Pass (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password'],
  [t('User Biasa (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName'],
  [t('Pass Biasa (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password'],
  [t('SuperAdmin User (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperUsername'],
  [t('SuperAdmin Pass (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword'],
  [t('User Biasa (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebUsername'],
  [t('Pass Biasa (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebPassword'],
  [t('Admin User (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.AdminName'],
  [t('Admin Pass (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.AdminPassword'],
  [t('User Biasa (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.UserName'],
  [t('Pass Biasa (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.UserPassword'],
  [t('SuperAdmin User (Nokia/Std)'), 'InternetGatewayDevice.User.1.Username'],
  [t('SuperAdmin Pass (Nokia/Std)'), 'InternetGatewayDevice.User.1.Password'],
  [t('User Biasa (Nokia/Std)'), 'InternetGatewayDevice.User.2.Username'],
  [t('Pass Biasa (Nokia/Std)'), 'InternetGatewayDevice.User.2.Password'],
];

export function renderUserTab({ device, params, pmap, editCell, webIp }) {
  const seenPaths = new Set();
  const detected = [];

  KNOWN_USERS.forEach(([label, path]) => {
    if (pmap[path] !== undefined && !seenPaths.has(path)) {
      seenPaths.add(path);
      detected.push([label, path]);
    }
  });

  params.forEach((param) => {
    const lowerPath = param.path.toLowerCase();
    const isAccountPath = lowerPath.includes('telecomaccount')
      || lowerPath.includes('webuserinfo')
      || lowerPath.includes('x_cu_function.web')
      || lowerPath.includes('x_ct-com_userinfo');

    if (!seenPaths.has(param.path) && isAccountPath) {
      seenPaths.add(param.path);
      detected.push([param.path.split('.').slice(-2).join('.'), param.path]);
    }
  });

  state.detectedUserPaths = detected.map((item) => item[1]);
  const rows = detected;
  const hasWanUser = detected.some(([, path]) => path.toLowerCase().includes('wanuser'));

  return `
    <div class="subpanel">
      <div class="row-between gap-bottom">
        <h4>${t('Ubah login web GUI ONT')}</h4>
        ${webIp
          ? `<a href="http://${esc(webIp)}" target="_blank" rel="noopener" class="btn btn-ghost btn-sm">
              ${icon('ext', 'icon-sm')} ${t('Buka web GUI ({ip})', { ip: esc(webIp) })}
            </a>`
          : ''}
      </div>
      <div class="form-grid gap-bottom">
        <div class="field">
          <label for="u_role">${t('Role akun')}</label>
          <select id="u_role">
            <option value="super">${t('SuperAdmin (admin penuh)')}</option>
            <option value="user">${t('User biasa')}</option>
            ${hasWanUser ? `<option value="wan">${t('WAN Remote User (Tenda)')}</option>` : ''}
          </select>
        </div>
        <div class="field">
          <label for="u_name">${t('Username baru (opsional)')}</label>
          <input id="u_name" class="mono" placeholder="${t('Kosongkan bila tetap')}" title="${t('Kosongkan jika hanya ubah password')}">
        </div>
        <div class="field">
          <label for="u_pass">${t('Password baru')}</label>
          <input id="u_pass" type="password" autocomplete="new-password" class="mono" placeholder="${t('Password baru')}" title="${t('Masukkan password login ONT baru')}">
        </div>
      </div>
      <button
        type="button"
        class="btn btn-sm"
        data-action="submit-quick-user"
        data-id="${esc(device.id)}"
        data-vendor="${esc(device.vendor_profile)}" ${detected.length === 0 ? 'disabled' : ''}>
        ${icon('save', 'icon-sm')} ${t('Terapkan ke ONT & Summon')}
      </button>
    </div>

    <h4 class="mb-10">${t('Parameter akun web GUI terdeteksi ({count})', { count: detected.length })}</h4>
    <div class="table-wrap">
      <table class="fit-table">
        <thead>
          <tr>
            <th>${t('Akun / Label')}</th>
            <th>${t('Nilai')}</th>
            <th>${t('TR-069 Path')}</th>
          </tr>
        </thead>
        <tbody>
          ${rows.length === 0 ? `<tr><td colspan="3" class="empty-state">${t('Parameter akun belum terbaca. Refresh perangkat dulu; form dinonaktifkan agar tidak mengirim ke path tebakan.')}</td></tr>` : rows.map(([label, path]) => `
            <tr>
              <td><strong>${esc(label)}</strong></td>
              <td>${editCell(path, pmap[path])}</td>
              <td class="mono muted fs-11">${esc(path)}</td>
            </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}
