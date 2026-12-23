import { $, api, hideLoginOverlay, showLoginOverlay } from './api.js?v=0.3.23';
import { state } from './state.js?v=0.3.23';

export async function checkAuth() {
  const result = await api('/api/auth/me');
  const logoutButton = $('#logoutBtn');
  const shouldShowLogin = result.auth_enabled && !result.authenticated;

  state.user = result.user || '';
  state.userName = result.display_name || '';
  state.userTitle = result.title || '';
  state.role = result.role || (result.auth_enabled ? '' : 'admin');
  const userChip = $('#currentUser');
  if (userChip) {
    const roleLabel = { admin: 'Admin', teknisi: 'Teknisi', viewer: 'Hanya lihat' }[state.role] || state.role;
    const name = state.userName || state.user;
    // Jabatan selalu tampil bila ada; hak akses tidak diulang bila sama
    // dengan jabatan (mis. "Admin utama" + "Admin").
    const title = (state.userTitle || '').trim();
    const showRole = roleLabel && roleLabel.toLowerCase() !== title.toLowerCase()
      && !(title.toLowerCase() === 'admin utama' && roleLabel === 'Admin');
    const detail = [state.userName && state.user && state.userName !== state.user ? state.user : '', title, showRole ? roleLabel : '']
      .filter(Boolean).join(' · ');
    userChip.textContent = name ? (detail ? `${name} (${detail})` : name) : '';
    userChip.title = userChip.textContent;
    userChip.hidden = !name || shouldShowLogin;
  }
  document.querySelectorAll('#nav [data-page="settings"], #nav [data-page="import"], #nav [data-page="acs"], #nav [data-page="briefing"], .bottom-nav [data-page="briefing"]')
    .forEach((el) => {
      el.hidden = state.role !== 'admin';
      // Baris menu (termasuk bintang favoritnya) ikut disembunyikan.
      const row = el.closest('.nav-row');
      if (row) row.hidden = state.role !== 'admin';
    });
  if (logoutButton) {
    logoutButton.hidden = !(result.auth_enabled && result.authenticated);
  }

  if (shouldShowLogin) showLoginOverlay();
  else hideLoginOverlay();

  return result;
}

export async function login(username, password) {
  const result = await api('/api/auth/login', {
    method: 'POST',
    body: JSON.stringify({ username, password }),
  });

  if (result.ok) {
    hideLoginOverlay();
    await checkAuth();
  }

  return result;
}

export async function logout() {
  await api('/api/auth/logout', { method: 'POST' });
  const view = $('#view');
  if (view) view.innerHTML = '';
  await checkAuth();
}
