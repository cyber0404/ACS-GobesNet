import { $, api } from './api.js?v=0.3.11';
import { icon } from './icons.js?v=0.3.11';
import { esc } from './utils.js?v=0.3.11';
import { t } from './i18n.js?v=0.3.11';

function tokenize(value) {
  return String(value || '')
    .toLowerCase()
    .replace(/rust[-_\s]?acs/g, 'rust acs')
    .replace(/[^a-z0-9]+/g, ' ')
    .trim()
    .split(/\s+/)
    .filter(Boolean);
}

// Subjudul identitas sidebar/login: tampil apa adanya dari Pengaturan,
// kecuali kosong atau hanya mengulang nama brand (semua katanya sudah
// ada di nama, mis. "ACS" di bawah "Gobes Net ACS") — yang begitu
// diganti subjudul bawaan agar tidak dobel. Subjudul yang menyebut
// satu kata brand tetapi menambah info tetap tampil.
function cleanSubtitle(brandName, subtitle) {
  const cleanName = String(brandName || '').trim();
  const cleanSubtitle = String(subtitle || '').replace(/\s+/g, ' ').trim();
  if (!cleanSubtitle) return '';

  const nameTokens = new Set(tokenize(cleanName));
  const subtitleTokens = tokenize(cleanSubtitle);
  const onlyRepeatsName = subtitleTokens.length > 0
    && subtitleTokens.every((token) => nameTokens.has(token));
  return onlyRepeatsName ? '' : cleanSubtitle;
}

export async function syncBranding() {
  const settings = await api('/api/settings');
  const brandName = String(settings.brand_name || 'Gobes Net ACS').replace(/\s+/g, ' ').trim() || 'Gobes Net ACS';
  const brandSubtitle = cleanSubtitle(brandName, settings.brand_subtitle);

  const title = $('#brandTitle');
  const subtitle = $('#brandSubtitle');
  const loginTitle = $('#loginTitle');
  const loginSub = $('#loginSub');

  if (title) title.textContent = brandName;
  if (subtitle) subtitle.textContent = brandSubtitle || t('Panel pengelola modem pelanggan');
  if (loginTitle) loginTitle.textContent = t('Masuk {brand}', { brand: brandName });
  if (loginSub) loginSub.textContent = brandSubtitle || t('Panel pengelola modem pelanggan');

  document.title = brandName;
}

function setOrbContent(selector, html) {
  const el = $(selector);
  if (el) el.innerHTML = html;
}

export function applyLogo(forceRefresh = false) {
  const url = forceRefresh ? `/api/logo?v=${Date.now()}` : '/api/logo';
  const probe = new Image();
  probe.onload = () => {
    const image = `<img src="${esc(url)}" alt="" class="logo-img">`;
    setOrbContent('#brandOrb', image);
    setOrbContent('#loginOrb', image);

    let link = document.querySelector("link[rel~='icon']");
    if (!link) {
      link = document.createElement('link');
      link.rel = 'icon';
      document.head.appendChild(link);
    }
    link.href = url;
  };
  probe.src = url;
}

export function resetLogoVisual() {
  const bolt = icon('zap', 'icon-lg');
  setOrbContent('#brandOrb', bolt);
  setOrbContent('#loginOrb', bolt);

  const link = document.querySelector("link[rel~='icon']");
  if (link) link.remove();
}
