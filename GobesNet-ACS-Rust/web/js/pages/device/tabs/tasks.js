import { cleanDisplayText, esc, taskStatusLabel, taskStatusTagClass } from '../../../core/utils.js?v=0.3.14';
import { formatDateTime, t } from '../../../core/i18n.js?v=0.3.14';

export function renderTasksTab({ tasks }) {
  const queue = tasks.filter((task) => ['pending', 'running'].includes(task.status)).length;
  return `
    <p class="muted fs-115 gap-bottom">${t('Antrean perangkat ini (menunggu + berjalan): {queue} · Riwayat terbaca: {total}', { queue, total: tasks.length })}</p>
    <div class="table-wrap">
      <table class="fit-table">
        <thead>
          <tr>
            <th>${t('Waktu')}</th>
            <th>${t('Tugas')}</th>
            <th>${t('Status')}</th>
            <th>${t('Hasil')}</th><th>${t('Aksi')}</th>
          </tr>
        </thead>
        <tbody>
          ${tasks.length === 0
            ? `<tr><td colspan="5" class="empty-state">${t('Belum ada riwayat tugas untuk perangkat ini.')}</td></tr>`
            : tasks.map((task) => `
                <tr>
                  <td class="mono">${esc(formatDateTime(task.created_at))}</td>
                  <td><strong>${esc(task.task_type)}</strong></td>
                  <td><span class="tag ${taskStatusTagClass(task.status)}">${esc(taskStatusLabel(task.status))}</span></td>
                  <td>${esc(cleanDisplayText(task.result || '-'))}</td>
                    <td>${task.status === 'pending' ? `<button type="button" class="btn btn-ghost btn-sm" data-action="cancel-task" data-id="${esc(task.id)}">${t('Batalkan')}</button>` : ['failed','cancelled'].includes(task.status) ? `<button type="button" class="btn btn-ghost btn-sm" data-action="retry-task" data-id="${esc(task.id)}">${t('Coba lagi')}</button>` : '-'}</td>
                </tr>`).join('')}
        </tbody>
      </table>
    </div>`;
}
