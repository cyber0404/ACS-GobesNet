import { esc } from '../../../core/utils.js?v=0.3.32';
import { icon } from '../../../core/icons.js?v=0.3.32';
import { state } from '../../../core/state.js?v=0.3.32';
import { t } from '../../../core/i18n.js?v=0.3.32';

const KNOWN_USERS = [
  [t('Admin penuh (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminName'],
  [t('Kata sandi admin penuh (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminPassword'],
  [t('Admin aktif/nonaktif (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminEnable'],
  [t('Pengguna biasa (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserName'],
  [t('Kata sandi pengguna biasa (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserPassword'],
  [t('Akun jarak jauh (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserName'],
  [t('Kata sandi akun jarak jauh (Tenda)'), 'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserPassword'],
  [t('Admin penuh (ZTE)'), 'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName'],
  [t('Kata sandi admin penuh (ZTE)'), 'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword'],
  [t('Admin penuh (CMCC)'), 'InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username'],
  [t('Kata sandi admin penuh (CMCC)'), 'InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password'],
  [t('Akun operator aktif/nonaktif (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Enable'],
  [t('Admin penuh (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.UserName'],
  [t('Admin penuh (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Username'],
  [t('Kata sandi admin penuh (CT-COM)'), 'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Password'],
  [t('Pengguna biasa (CT-COM)'), 'InternetGatewayDevice.X_CT-COM_UserInfo.UserName'],
  [t('Admin penuh (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName'],
  [t('Kata sandi admin penuh (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password'],
  [t('Pengguna biasa (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName'],
  [t('Kata sandi pengguna biasa (Huawei)'), 'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password'],
  [t('Admin penuh (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperUsername'],
  [t('Kata sandi admin penuh (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword'],
  [t('Pengguna biasa (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebUsername'],
  [t('Kata sandi pengguna biasa (FiberHome)'), 'InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebPassword'],
  [t('Admin (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.AdminName'],
  [t('Kata sandi admin (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.AdminPassword'],
  [t('Pengguna biasa (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.UserName'],
  [t('Kata sandi pengguna biasa (CU/ZICG)'), 'InternetGatewayDevice.X_CU_Function.Web.UserPassword'],
  [t('Admin penuh (Nokia/Std)'), 'InternetGatewayDevice.User.1.Username'],
  [t('Kata sandi admin penuh (Nokia/Std)'), 'InternetGatewayDevice.User.1.Password'],
  [t('Pengguna biasa (Nokia/Std)'), 'InternetGatewayDevice.User.2.Username'],
  [t('Kata sandi pengguna biasa (Nokia/Std)'), 'InternetGatewayDevice.User.2.Password'],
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
      detected.push([t('Akun modem lain terdeteksi'), param.path]);
    }
  });

  state.detectedUserPaths = detected.map((item) => item[1]);
  const rows = detected;
  const hasWanUser = detected.some(([, path]) => path.toLowerCase().includes('wanuser'));

  return `
    <div class="subpanel">
      <div class="row-between gap-bottom">
        <h4>${t('Ubah login halaman modem')}</h4>
        ${webIp
          ? `<a href="http://${esc(webIp)}" target="_blank" rel="noopener" class="btn btn-ghost btn-sm">
              ${icon('ext', 'icon-sm')} ${t('Buka halaman modem ({ip})', { ip: esc(webIp) })}
            </a>`
          : ''}
      </div>
      <div class="form-grid gap-bottom">
        <div class="field">
          <label for="u_role">${t('Jenis akun')}</label>
          <select id="u_role">
            <option value="super">${t('Admin penuh modem')}</option>
            <option value="user">${t('User biasa')}</option>
            ${hasWanUser ? `<option value="wan">${t('Akun jarak jauh (Tenda)')}</option>` : ''}
          </select>
        </div>
        <div class="field">
          <label for="u_name">${t('Nama pengguna baru (boleh kosong)')}</label>
          <input id="u_name" class="mono" placeholder="${t('Kosongkan bila tetap')}" title="${t('Kosongkan jika hanya ubah password')}">
        </div>
        <div class="field">
          <label for="u_pass">${t('Kata sandi baru')}</label>
          <input id="u_pass" type="password" autocomplete="new-password" class="mono" placeholder="${t('Kata sandi baru')}" title="${t('Masukkan kata sandi login modem yang baru')}">
        </div>
      </div>
      <button
        type="button"
        class="btn btn-sm"
        data-action="submit-quick-user"
        data-id="${esc(device.id)}"
        data-vendor="${esc(device.vendor_profile)}" ${detected.length === 0 ? 'disabled' : ''}>
        ${icon('save', 'icon-sm')} ${t('Terapkan ke modem & panggil melapor')}
      </button>
    </div>

    <h4 class="mb-10">${t('Akun login modem terdeteksi ({count})', { count: detected.length })}</h4>
    <div class="table-wrap">
      <table class="fit-table">
        <thead>
          <tr>
            <th>${t('Akun / Label')}</th>
            <th>${t('Nilai')}</th>
            <th>${t('Rincian teknis')}</th>
          </tr>
        </thead>
        <tbody>
          ${rows.length === 0 ? `<tr><td colspan="3" class="empty-state">${t('Akun login belum terbaca. Muat ulang data modem dulu; form dimatikan agar tidak mengirim ke alamat tebakan.')}</td></tr>` : rows.map(([label, path]) => `
            <tr>
              <td><strong>${esc(label)}</strong></td>
              <td>${editCell(path, pmap[path])}</td>
              <td><details class="advanced-box"><summary>${t('Lihat alamat teknis')}</summary><span class="mono muted fs-11 wrap-anywhere">${esc(path)}</span></details></td>
            </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}
