import { esc } from '../../../core/utils.js?v=0.3.21';
import { t } from '../../../core/i18n.js?v=0.3.21';
import { state } from '../../../core/state.js?v=0.3.21';
import { isSensitivePath } from '../context.js?v=0.3.21';

export const PARAM_PAGE_SIZE = 100;

// Konteks render terakhir disimpan di modul agar aksi filter/pager bisa
// menggambar ulang hanya tbody + pager tanpa memuat ulang halaman dan
// tanpa menaruh ribuan baris di DOM (100 baris per halaman).
let lastRender = null;

function filteredParams() {
  const query = (state.paramFilter || '').trim().toLowerCase();
  const params = lastRender?.params || [];
  if (!query) return params;
  return params.filter((param) => {
    if (String(param.path || '').toLowerCase().includes(query)) return true;
    // Nilai sensitif tidak ikut dicari: pencarian tidak boleh jadi
    // oracle untuk menebak password WLAN/akun.
    if (isSensitivePath(param.path)) return false;
    return String(param.value ?? '').toLowerCase().includes(query)
      || String(param.param_type || '').toLowerCase().includes(query);
  });
}

function paramRow(param) {
  const { editButton, secretRevealHtml } = lastRender;
  const sensitive = isSensitivePath(param.path);
  // Nilai true/false mentah tidak pernah tampil, apa pun tipe yang
  // dilaporkan modem (tipe boolean kadang tidak dikirim).
  const rawBool = String(param.value ?? '').trim().toLowerCase();
  const boolValue = ['true', 'false'].includes(rawBool)
    ? (rawBool === 'true' ? t('Aktif') : t('Nonaktif'))
    : /boolean/i.test(param.param_type || '')
      ? (rawBool === '1' ? t('Aktif') : rawBool === '0' ? t('Nonaktif') : null)
      : null;
  const valueHtml = sensitive
    ? secretRevealHtml(param.path, param.value)
    : `<span class="mono">${esc(param.value === '' || param.value == null ? '-' : boolValue ?? param.value)}</span>`;
  return `
    <tr>
      <td>${editButton(param.path, param.value)}</td>
      <td class="mono">${esc(param.path)}</td>
      <td>${valueHtml}</td>
      <td class="mono muted">${esc(param.param_type || '-')}</td>
    </tr>`;
}

export function renderParamPageHtml() {
  const all = lastRender?.params || [];
  const filtered = filteredParams();
  const totalPages = Math.max(1, Math.ceil(filtered.length / PARAM_PAGE_SIZE));
  if (state.paramPage > totalPages) state.paramPage = totalPages;
  if (state.paramPage < 1) state.paramPage = 1;
  const start = (state.paramPage - 1) * PARAM_PAGE_SIZE;
  const pageRows = filtered.slice(start, start + PARAM_PAGE_SIZE);
  const rows = pageRows.map(paramRow).join('');
  const from = filtered.length ? start + 1 : 0;
  const to = start + pageRows.length;
  const info = state.paramFilter
    ? t('Menampilkan {from}–{to} dari {filtered} hasil filter ({total} parameter total)', {
      from, to, filtered: filtered.length, total: all.length,
    })
    : t('Menampilkan {from}–{to} dari {total} parameter', { from, to, total: all.length });
  return {
    rows: filtered.length
      ? rows
      : `<tr><td colspan="4" class="empty-state">${all.length ? t('Tidak ada parameter yang cocok dengan filter ini.') : t('Belum ada parameter terbaca. Refresh perangkat untuk menarik parameter.')}</td></tr>`,
    pager: `
      <div class="param-pager row-between gap-top">
        <span class="muted fs-115">${info}</span>
        <span class="row-wrap">
          <button type="button" class="btn btn-ghost btn-sm" data-action="param-page" data-dir="-1" ${state.paramPage <= 1 ? 'disabled title="' + t('Sudah di halaman pertama') + '"' : ''}>${t('Sebelumnya')}</button>
          <span class="muted fs-115">${t('Halaman {page} dari {totalPages}', { page: state.paramPage, totalPages })}</span>
          <button type="button" class="btn btn-ghost btn-sm" data-action="param-page" data-dir="1" ${state.paramPage >= totalPages ? 'disabled title="' + t('Sudah di halaman terakhir') + '"' : ''}>${t('Berikutnya')}</button>
        </span>
      </div>`,
  };
}

export function refreshParamPageDom() {
  const tbody = document.querySelector('#pTable tbody');
  const pager = document.querySelector('#paramPager');
  if (!tbody || !lastRender) return;
  const { rows, pager: pagerHtml } = renderParamPageHtml();
  tbody.innerHTML = rows;
  if (pager) pager.innerHTML = pagerHtml;
}

export function renderParamsTab({ device, params, editButton, secretRevealHtml }) {
  if (state.paramDeviceId !== device?.id) {
    state.paramDeviceId = device?.id || null;
    state.paramFilter = '';
    state.paramPage = 1;
  }
  lastRender = { params: params || [], editButton, secretRevealHtml };
  const { rows, pager } = renderParamPageHtml();
  return `
    <input
      id="paramFilterInput"
      class="input-search gap-bottom"
      type="search"
      placeholder="${t('Filter parameter…')}"
      title="${t('Filter nama parameter TR-069...')}"
      aria-label="${t('Filter parameter')}"
      value="${esc(state.paramFilter || '')}"
      data-input="filter-params">
    <div class="table-wrap tall">
      <table id="pTable" class="fit-table param-table">
        <thead>
          <tr>
            <th>${t('Edit')}</th>
            <th>${t('Jalur parameter')}</th>
            <th>${t('Nilai')}</th>
            <th>${t('Tipe')}</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    </div>
    <div id="paramPager">${pager}</div>`;
}
