import { esc } from '../../../core/utils.js?v=0.1.13';
import { formatDateTime, t } from '../../../core/i18n.js?v=0.1.13';

export function renderTasksTab({ tasks }) {
  return `
    <div class="table-wrap">
      <table>
        <thead>
          <tr>
            <th>${t('Waktu')}</th>
            <th>${t('Task')}</th>
            <th>${t('Status')}</th>
            <th>${t('Hasil')}</th>
          </tr>
        </thead>
        <tbody>
          ${tasks.length === 0
            ? `<tr><td colspan="4" class="empty-state">${t('Belum ada task untuk perangkat ini.')}</td></tr>`
            : tasks.map((task) => `
                <tr>
                  <td class="mono">${esc(formatDateTime(task.created_at))}</td>
                  <td><strong>${esc(task.task_type)}</strong></td>
                  <td><span class="tag tag-info">${esc(task.status)}</span></td>
                  <td>${esc(task.result || '-')}</td>
                </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}
