import { esc } from '../../../core/utils.js?v=0.1.16';
import { t } from '../../../core/i18n.js?v=0.1.16';

export function renderParamsTab({ params, editButton }) {
  const rows = params.map((param) => `
    <tr>
      <td>${editButton(param.path, param.value)}</td>
      <td class="mono">${esc(param.path)}</td>
      <td class="mono">${esc(param.value)}</td>
      <td class="mono muted">${esc(param.param_type)}</td>
    </tr>`).join('');

  return `
    <input
      id="paramFilterInput"
      class="input-search gap-bottom"
      type="search"
      placeholder="${t('Filter nama parameter TR-069...')}"
      data-input="filter-params">
    <div class="table-wrap tall">
      <table id="pTable">
        <thead>
          <tr>
            <th>${t('Edit')}</th>
            <th>${t('Parameter Path')}</th>
            <th>${t('Value')}</th>
            <th>${t('Type')}</th>
          </tr>
        </thead>
        <tbody>${rows}</tbody>
      </table>
    </div>`;
}
