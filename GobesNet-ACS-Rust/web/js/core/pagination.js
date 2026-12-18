import { t } from './i18n.js?v=0.1.13';

function pageWindow(page, totalPages) {
  if (totalPages <= 7) {
    return Array.from({ length: totalPages }, (_, index) => index + 1);
  }

  const pages = new Set([1, totalPages, page - 1, page, page + 1]);
  if (page <= 3) {
    [2, 3, 4].forEach((value) => pages.add(value));
  }
  if (page >= totalPages - 2) {
    [totalPages - 1, totalPages - 2, totalPages - 3].forEach((value) => pages.add(value));
  }

  const sorted = [...pages].filter((value) => value >= 1 && value <= totalPages).sort((a, b) => a - b);
  const out = [];
  sorted.forEach((value, index) => {
    if (index > 0 && value - sorted[index - 1] > 1) out.push('gap');
    out.push(value);
  });
  return out;
}

export function renderPagination({
  page,
  totalPages,
  total,
  limit,
  action,
  limitChange = '',
  limitOptions = [25, 50, 100],
}) {
  if (!total) return '';

  const safePage = Math.max(1, page || 1);
  const safeTotalPages = Math.max(1, totalPages || 1);
  const from = (safePage - 1) * limit + 1;
  const to = Math.min(total, safePage * limit);

  const pageButton = (target, label, disabled = false, extraClass = '', ariaLabel = '') => `
    <button
      type="button"
      class="pager-btn ${extraClass}"
      ${ariaLabel ? `aria-label="${ariaLabel}"` : ''}
      data-action="${action}"
      data-page="${target}"
      ${disabled ? 'disabled' : ''}>
      ${label}
    </button>`;

  return `
    <div class="pagination-bar">
      <div class="pagination-info">
        <span>${t('Menampilkan')} <strong class="mono">${from}–${to}</strong> ${t('dari')} <strong class="mono">${total}</strong></span>
        ${limitChange ? `
          <label class="page-size">
            <span>${t('Baris')}</span>
            <select class="input-compact" data-change="${limitChange}" aria-label="${t('Jumlah baris per halaman')}">
              ${limitOptions.map((option) => `
                <option value="${option}" ${option === limit ? 'selected' : ''}>${option}</option>`).join('')}
            </select>
          </label>` : ''}
      </div>

      <nav class="pager" aria-label="${t('Navigasi halaman')}">
        ${pageButton(safePage - 1, '‹', safePage <= 1, 'pager-edge', t('Halaman sebelumnya'))}
        ${pageWindow(safePage, safeTotalPages).map((item) => {
          if (item === 'gap') return '<span class="pager-gap" aria-hidden="true">…</span>';
          return `
            <button
              type="button"
              class="pager-btn ${item === safePage ? 'active' : ''}"
              data-action="${action}"
              data-page="${item}"
              aria-current="${item === safePage ? 'page' : 'false'}"
              aria-label="${t('Halaman {page}', { page: item })}">
              ${item}
            </button>`;
        }).join('')}
        ${pageButton(safePage + 1, '›', safePage >= safeTotalPages, 'pager-edge', t('Halaman berikutnya'))}
      </nav>
    </div>`;
}
