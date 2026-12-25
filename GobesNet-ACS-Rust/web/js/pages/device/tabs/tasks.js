import { cleanDisplayText, esc, queueLabelText, snapshotStampHtml, taskStatusLabel, taskStatusTagClass, taskStuckInfo } from '../../../core/utils.js?v=0.3.27';
import { state } from '../../../core/state.js?v=0.3.27';
import { plainServerText, taskTypeLabel } from '../../../core/api.js?v=0.3.27';
import { formatDateTime, t } from '../../../core/i18n.js?v=0.3.27';

const TASK_ROW_LIMIT = 50;

export function renderTasksTab({ tasks, snapshotAt = null, loadedAt = null }) {
  const queue = tasks.filter((task) => ['pending', 'running'].includes(task.status)).length;
  const queueLabel = queueLabelText({
    pending: tasks.filter((task) => task.status === 'pending').length,
    running: tasks.filter((task) => task.status === 'running').length,
    failed: tasks.filter((task) => task.status === 'failed').length,
  });
  // Ringkas tabel besar: 50 riwayat pertama saja, tetapi tugas yang
  // masih antre/berjalan di luar itu tetap tampil (tombol Batalkan
  // tidak boleh ikut tersembunyi).
  const shownTasks = tasks.length <= TASK_ROW_LIMIT ? tasks
    : [...tasks.slice(0, TASK_ROW_LIMIT),
      ...tasks.slice(TASK_ROW_LIMIT).filter((task) => ['pending', 'running'].includes(task.status))];
  const hiddenCount = tasks.length - shownTasks.length;
  return `
    <p class="snapshot-stamp-line">${snapshotAt
      ? snapshotStampHtml(snapshotAt, { manual: state.autoPollOn === false })
      : snapshotStampHtml(loadedAt || Date.now(), { manual: state.autoPollOn === false })
        + ` <span class="muted">${esc(t('(jam halaman dimuat; server belum mengirim jam snapshot antrean)'))}</span>`}</p>
    <p class="muted fs-115 gap-bottom">${t('Antrean perangkat ini: {queue} ({label}) · Riwayat terbaca: {total}', { queue, label: queueLabel, total: tasks.length })}</p>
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
            : shownTasks.map((task) => `
                <tr>
                  <td class="mono">${esc(formatDateTime(task.created_at))}</td>
                  <td><strong>${esc(taskTypeLabel(task.task_type))}</strong></td>
                  <td><span class="tag ${taskStatusTagClass(task.status)}">${esc(taskStatusLabel(task.status))}</span>${(() => { const stuck = taskStuckInfo(task); return stuck ? `<br><span class="tag tag-warn" title="${esc(plainServerText(stuck.reason || ''))}">${esc(stuck.label)}</span>` : ''; })()}</td>
                  <td>${esc(plainServerText(cleanDisplayText(task.result || '-')))}</td>
                    <td>${task.status === 'pending' ? `<button type="button" class="btn btn-ghost btn-sm" data-action="cancel-task" data-id="${esc(task.id)}">${t('Batalkan')}</button>` : ['failed','cancelled'].includes(task.status) ? `<button type="button" class="btn btn-ghost btn-sm" data-action="retry-task" data-id="${esc(task.id)}">${t('Coba lagi')}</button>` : '-'}</td>
                </tr>`).join('')}
        </tbody>
      </table>
    </div>
    ${hiddenCount > 0 ? `<p class="muted fs-115">${t('Menampilkan {shown} riwayat pertama; {hidden} riwayat lama tidak ditampilkan di sini (antrean aktif tetap tampil semua).', { shown: shownTasks.length, hidden: hiddenCount })}</p>` : ''}`;
}
