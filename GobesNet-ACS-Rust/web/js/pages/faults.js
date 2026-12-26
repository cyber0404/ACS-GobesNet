import { api, currentRenderSeq, renderStale} from '../core/api.js?v=0.3.34';
import { icon } from '../core/icons.js?v=0.3.34';
import { formatDateTime, t } from '../core/i18n.js?v=0.3.34';
import { renderPagination } from '../core/pagination.js?v=0.3.34';
import { state } from '../core/state.js?v=0.3.34';
import { esc, snapshotStampHtml } from '../core/utils.js?v=0.3.34';

function decodeXmlEntities(value) {
  return String(value || '')
    .replace(/&lt;/g, '<')
    .replace(/&gt;/g, '>')
    .replace(/&quot;/g, '"')
    .replace(/&apos;/g, "'")
    .replace(/&amp;/g, '&');
}

function tagContent(xml, tag) {
  const match = new RegExp(`<${tag}\\b[^>]*>([\\s\\S]*?)<\\/${tag}>`, 'i').exec(xml || '');
  if (!match) return '';
  return decodeXmlEntities(match[1].replace(/<[^>]+>/g, '')).trim();
}

function parseFaultDetail(detail) {
  const xml = String(detail || '');
  const entries = [];
  const blockRe = /<SetParameterValuesFault\b[^>]*>([\s\S]*?)<\/SetParameterValuesFault>/gi;
  let match;
  while ((match = blockRe.exec(xml))) {
    const block = match[1];
    const name = tagContent(block, 'ParameterName');
    const code = tagContent(block, 'FaultCode');
    const message = tagContent(block, 'FaultString');
    if (name || code || message) entries.push({ name, code, message });
  }
  return entries;
}

function renderFaultParams(entries) {
  if (!entries.length) return '';
  const seen = new Set();
  const rows = [];
  for (const entry of entries) {
    const name = (entry.name || '').trim();
    const key = `${name}|${entry.code}|${entry.message}`;
    if (seen.has(key)) continue;
    seen.add(key);
    const label = name || t('ParameterName kosong (perangkat tidak menyebutkan nama parameter)');
    rows.push(`
      <div class="fault-param">
        <code>${esc(label)}</code>
        ${entry.code ? `<span class="tag tag-off">${esc(entry.code)}</span>` : ''}
        ${entry.message ? `<span class="muted fs-115">${esc(entry.message)}</span>` : ''}
      </div>`);
  }
  return `<div class="fault-param-list">${rows.join('')}</div>`;
}

function renderFaultDetail(detail, hasParams) {
  const raw = String(detail || '').trim();
  if (!raw) return '';
  const pretty = (raw.includes('<')
    ? raw.replace(/\r\n/g, '\n').replace(/>\s*</g, '>\n<')
    : raw).replace(/>\s*true\s*</gi, `>${t('Aktif')}<`).replace(/>\s*false\s*</gi, `>${t('Nonaktif')}<`);
  const summary = hasParams ? t('Lihat detail penyebab (XML)') : t('Lihat detail');
  return `<details class="fault-detail"><summary>${summary}</summary><pre>${esc(pretty)}</pre></details>`;
}

export async function renderFaults(view, { force = false } = {}) {
  const seq = currentRenderSeq();
  const loadedAt = Date.now();
  const pageData = await api(`/api/faults?page=${state.faultPage}&limit=${state.faultLimit}${state.faultSearch.trim() ? '&q='+encodeURIComponent(state.faultSearch.trim()) : ''}`,
    { timeoutMs: 15000, ...(force ? { cache: 'no-store' } : {}) });
  if (renderStale(seq)) return;
  // Error server jangan dirender seolah tidak ada gangguan.
  if (!pageData || pageData.ok === false) throw new Error(pageData?.error || t('Data gangguan gagal dimuat dari server.'));
  const list = pageData.items || [];
  const total = pageData.total || 0;
  state.faultPage = pageData.page || 1;

  const rows = list.map((fault) => {
    const entries = parseFaultDetail(fault.detail);
    return `
    <tr>
      <td class="mono">${esc(formatDateTime(fault.created_at))}</td>
      <td class="mono wrap-anywhere">${esc(fault.device_id || '-')}</td>
      <td><span class="tag tag-off">${esc(fault.code || '-')}</span></td>
      <td class="wrap">
        <div class="fault-message">
          <div>${esc(fault.message || t('Modem tidak memberi pesan penyebab'))}</div>
          ${renderFaultParams(entries)}
          ${renderFaultDetail(fault.detail, entries.length > 0)}
        </div>
      </td>
    </tr>`;
  }).join('');

  const pagination = renderPagination({
    page: state.faultPage,
    totalPages: pageData.total_pages || 0,
    total,
    limit: state.faultLimit,
    action: 'set-fault-page',
    limitChange: 'set-fault-limit',
  });

  view.innerHTML = `
    <div class="page faults-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Riwayat perintah gagal')}</h1>
          <p>${t('Catatan perintah dari ACS yang gagal atau ditolak modem, beserta penyebabnya.')}</p>
        </div>
        <div class="page-header-actions">
          <input id="faultSearchInput" class="input-search" type="search" aria-label="${t('Cari catatan gangguan')}" placeholder="${t('Cari modem / kode / pesan…')}" value="${esc(state.faultSearch)}" data-input="search-faults">
          <span class="page-count">${t('{count} catatan', { count: total })}</span>
          ${total > 0
            ? `<button type="button" class="btn btn-danger btn-sm" data-action="clear-faults">
                ${icon('trash', 'icon-sm')} ${t('Bersihkan riwayat')}
              </button>`
            : ''}
        </div>
      </header>
      <p class="page-help">${total === 0 && !state.faultSearch
        ? t('Isi halaman ini: catatan perintah yang gagal diterima modem. Saat ini tidak ada catatan, jadi tidak ada detail penyebab yang perlu dibuka.')
        : t('Isi halaman ini: catatan perintah yang gagal diterima modem. Klik Lihat detail pada catatan untuk tahu penyebabnya. Ini hanya catatan lama — menghapus catatan tidak memperbaiki modem.')}</p>
      <p class="snapshot-stamp-line">${snapshotStampHtml(pageData.generated_at ?? pageData.snapshot_at ?? loadedAt, { manual: state.autoPollOn === false })}${pageData.generated_at == null && pageData.snapshot_at == null ? ` <span class="muted">${t('(jam halaman dimuat; server belum mengirim jam snapshot gangguan)')}</span>` : ''}</p>

      <section class="panel panel-flush">
        ${total === 0
          ? `<p class="empty-state good">${state.faultSearch ? t('Tidak ada catatan yang cocok dengan pencarian.') : t('Bagus, tidak ada perintah yang gagal tercatat.')}</p>`
          : `<div class="table-wrap">
              <table class="fit-table">
                <thead>
                  <tr>
                    <th>${t('Waktu')}</th>
                    <th>${t('Modem')}</th>
                    <th>${t('Kode')}</th>
                    <th>${t('Pesan / data yang ditolak modem')}</th>
                  </tr>
                </thead>
                <tbody>${rows}</tbody>
              </table>
            </div>
            ${pagination}`}
      </section>
    </div>`;
}
