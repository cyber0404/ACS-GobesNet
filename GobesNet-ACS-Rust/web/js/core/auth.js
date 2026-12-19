import { $, api, hideLoginOverlay, showLoginOverlay } from './api.js?v=0.2.9';
import { state } from './state.js?v=0.2.9';

export async function checkAuth() {
  const result = await api('/api/auth/me');
  const logoutButton = $('#logoutBtn');
  const shouldShowLogin = result.auth_enabled && !result.authenticated;

  state.user = result.user || '';
  state.role = result.role || (result.auth_enabled ? '' : 'admin');
  document.querySelectorAll('#nav [data-page="settings"], #nav [data-page="import"], #nav [data-page="acs"], #nav [data-page="briefing"], .bottom-nav [data-page="briefing"]')
    .forEach((el) => { el.hidden = state.role !== 'admin'; });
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
