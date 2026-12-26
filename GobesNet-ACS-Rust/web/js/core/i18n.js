import { en as commonEn } from './locales/common.js?v=0.3.37';
import { en as pagesEn } from './locales/pages.js?v=0.3.37';
import { en as deviceEn } from './locales/device.js?v=0.3.37';
import { en as settingsEn } from './locales/settings.js?v=0.3.37';
import { en as actionsEn } from './locales/actions.js?v=0.3.37';
import { en as serverEn, patterns as serverPatterns } from './locales/server.js?v=0.3.37';

export const SUPPORTED_LANGUAGES = ['id', 'en'];
export const LANGUAGE_STORAGE_KEY = 'rust_acs_lang';

const EN = {
  ...commonEn,
  ...pagesEn,
  ...deviceEn,
  ...settingsEn,
  ...actionsEn,
  ...serverEn,
};

function readSavedLanguage() {
  try {
    const saved = localStorage.getItem(LANGUAGE_STORAGE_KEY);
    if (SUPPORTED_LANGUAGES.includes(saved)) return saved;
  } catch (_) {}
  return 'id';
}

let currentLanguage = readSavedLanguage();

export function getLanguage() {
  return currentLanguage;
}

// Satu-satunya pemformat angka tampilan: Indonesia memakai titik
// ribuan + koma desimal (1.234,56), Inggris sebaliknya. Nilai yang
// dikirim ke server / isi input TIDAK lewat sini, jadi format data
// tidak berubah. digits terisi = desimal tetap sebanyak itu.
export function formatNumber(value, digits) {
  const n = Number(value);
  if (!Number.isFinite(n)) return '-';
  const fixed = Number.isInteger(digits) && digits >= 0;
  return n.toLocaleString(localeCode(), fixed
    ? { minimumFractionDigits: digits, maximumFractionDigits: digits }
    : { maximumFractionDigits: Number.isInteger(n) ? 0 : 3 });
}

function interpolate(template, vars) {
  if (!vars) return template;
  return String(template).replace(/\{(\w+)\}/g, (match, name) => {
    if (!Object.prototype.hasOwnProperty.call(vars, name)) return match;
    const value = vars[name];
    if (value === null || value === undefined) return '-';
    if (value === true) return t('Aktif');
    if (value === false) return t('Nonaktif');
    // Angka tampilan selalu format lokal; string (versi, IP, ID,
    // angka yang sudah diformat pemanggil) tampil apa adanya.
    if (typeof value === 'number' && Number.isFinite(value)) return formatNumber(value);
    return String(value);
  });
}

export function t(key, vars) {
  const source = String(key ?? '');
  const template = currentLanguage === 'en' ? (EN[source] ?? source) : source;
  return interpolate(template, vars);
}

export function translateServerText(text) {
  if (!text || currentLanguage !== 'en') return text;
  const source = String(text);
  if (Object.prototype.hasOwnProperty.call(EN, source)) {
    return EN[source];
  }
  for (const [pattern, replacement] of serverPatterns) {
    if (pattern.test(source)) {
      pattern.lastIndex = 0;
      return source.replace(pattern, replacement);
    }
  }
  return source;
}

export function setLanguage(language) {
  if (!SUPPORTED_LANGUAGES.includes(language)) return;
  currentLanguage = language;
  try {
    localStorage.setItem(LANGUAGE_STORAGE_KEY, language);
  } catch (_) {}
  document.documentElement.lang = language;
  applyStaticTranslations();
  updateLanguageLabels();
}

export function toggleLanguage() {
  return currentLanguage === 'id' ? 'en' : 'id';
}

export function applyStaticTranslations(root = document) {
  document.documentElement.lang = currentLanguage;

  root.querySelectorAll('[data-i18n]').forEach((el) => {
    el.textContent = t(el.dataset.i18n);
  });
  root.querySelectorAll('[data-i18n-html]').forEach((el) => {
    el.innerHTML = t(el.dataset.i18nHtml);
  });
  root.querySelectorAll('[data-i18n-placeholder]').forEach((el) => {
    el.setAttribute('placeholder', t(el.dataset.i18nPlaceholder));
  });
  root.querySelectorAll('[data-i18n-title]').forEach((el) => {
    el.setAttribute('title', t(el.dataset.i18nTitle));
  });
  root.querySelectorAll('[data-i18n-aria-label]').forEach((el) => {
    el.setAttribute('aria-label', t(el.dataset.i18nAriaLabel));
  });
  updateLanguageLabels(root);
}

export function updateLanguageLabels(root = document) {
  const label = currentLanguage === 'en' ? 'EN' : 'ID';
  root.querySelectorAll('[data-lang-label]').forEach((el) => {
    el.textContent = label;
  });
}

export function localeCode() {
  return currentLanguage === 'en' ? 'en-US' : 'id-ID';
}

// Timestamp backend ada dua bentuk:
// 1. RFC3339 berzona, mis. "2026-12-19T08:24:47.123Z" / "+07:00" — pakai apa adanya.
// 2. Tanpa zona dari SQLite datetime('now'), mis. "2026-12-19 08:24:47" — itu UTC.
//    new Date() mentah memparsing bentuk 2 sebagai waktu lokal browser,
//    sehingga tampil selisih 7 jam dari WIB. Bentuk 2 wajib ditandai UTC dulu.
export function parseServerDate(value) {
  if (value === null || value === undefined || value === '') return null;
  if (typeof value === 'number') {
    const date = new Date(value);
    return Number.isNaN(date.getTime()) ? null : date;
  }
  const text = String(value).trim();
  const naive = /^(\d{4}-\d{2}-\d{2})[ T](\d{2}:\d{2}(?::\d{2}(?:\.\d+)?)?)$/.exec(text);
  const normalized = naive ? `${naive[1]}T${naive[2]}Z` : text;
  const date = new Date(normalized);
  return Number.isNaN(date.getTime()) ? null : date;
}

export function formatDateTime(value) {
  if (!value) return '-';
  const date = parseServerDate(value);
  if (!date) return String(value);
  // Selalu WIB (Asia/Jakarta), bukan timezone browser/audit yang bisa UTC.
  return date.toLocaleString(localeCode(), {
    timeZone: 'Asia/Jakarta',
    day: '2-digit', month: 'short', year: 'numeric',
    hour: '2-digit', minute: '2-digit', second: '2-digit', hour12: false,
  }) + ' WIB';
}

export function initI18n() {
  document.documentElement.lang = currentLanguage;
  applyStaticTranslations();
}
