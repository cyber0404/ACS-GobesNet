import { api, currentRenderSeq, plainServerText, renderStale, taskTypeLabel } from '../core/api.js?v=0.3.36';
import { icon } from '../core/icons.js?v=0.3.36';
import { formatDateTime, t } from '../core/i18n.js?v=0.3.36';
import { renderPagination } from '../core/pagination.js?v=0.3.36';
import { state } from '../core/state.js?v=0.3.36';
import { cleanDisplayText, esc, queueCountsOf, queueLabelText, searchMatches, snapshotStampHtml, taskStatusLabel, taskStatusTagClass, taskStuckInfo } from '../core/utils.js?v=0.3.36';

// Jeda laporan berkala dari Pengaturan; kosong/tidak valid = bawaan
// 60 detik dan ditandai jujur, bukan diklaim dari pengaturan.
function informIntervalOf(settings) {
  const raw = settings?.periodic_inform_interval;
  const n = Number(raw);
  const valid = raw !== undefined && raw !== null && String(raw).trim() !== ''
    && Number.isInteger(n) && n >= 30 && n <= 86400;
  return { seconds: valid ? n : 60, known: valid };
}

// Cuplikan daftar script hanya ringkasan: path TR-069 penuh dipendekkan
// jadi daunnya, writable true/false mentah dan nilai sensitif
// (password/secret/token/community) disensor. Script utuh tetap ada
// di editor saat tombol Edit diklik; data tersimpan tidak diubah.
const SENSITIVE_RE = /pass(word|phrase)?|presharedkey|wpa.?key|secret|community|token/i;

// Nilai kosong/null tidak pernah tampil mentah: selalu bahasa biasa.
export function acsDisplayValue(value) {
  if (value === null || value === undefined) return t('belum ada');
  const text = String(value).trim();
  if (!text || /^(null|undefined|nan)$/i.test(text)) return t('belum ada');
  if (value === true || text === 'true') return t('Aktif');
  if (value === false || text === 'false') return t('Nonaktif');
  return String(value);
}

// Label manusiawi parameter TR-069 untuk ringkasan; path penuh
// tetap bisa dilihat admin di Detail teknis, bukan di ringkasan.
const PARAM_LABELS = {
  PeriodicInformInterval: 'Jeda laporan berkala modem (detik)',
  PeriodicInformEnable: 'Laporan berkala modem',
  ConnectionRequestURL: 'Alamat permintaan koneksi modem',
  ConnectionRequestUsername: 'Username permintaan koneksi',
  Manufacturer: 'Merek modem',
  ModelName: 'Model modem',
  SerialNumber: 'Nomor seri modem',
  SoftwareVersion: 'Versi perangkat lunak modem',
  HardwareVersion: 'Versi perangkat keras modem',
  SSID: 'Nama WiFi (SSID)',
  Enable: 'Aktif/nonaktif',
  Username: 'Username',
  ExternalIPAddress: 'IP luar modem',
  RXPower: 'Sinyal masuk (RX)',
  TxPower: 'Sinyal keluar (TX)',
  Temperature: 'Suhu modem',
};
export function acsParamLabel(path) {
  const parts = String(path || '').split('.').filter(Boolean);
  const leaf = parts[parts.length - 1] || '';
  if (PARAM_LABELS[leaf]) return t(PARAM_LABELS[leaf]);
  if (!leaf) return t('parameter belum terbaca');
  // CamelCase -> kata terpisah, singkatan tetap kapital.
  return leaf.replace(/([a-z0-9])([A-Z])/g, '$1 $2')
    .replace(/([A-Z]+)([A-Z][a-z])/g, '$1 $2');
}

function scriptPreview(script) {
  const raw = String(script ?? '').trim();
  if (!raw || /^(null|undefined)$/i.test(raw)) return t('Kosong / belum ada isi');
  const masked = raw
    .replace(/declare\(\s*(["'])([^"']+)\1/g, (m, quote, path) => {
      const leaf = path.split('.').filter(Boolean).pop() || path;
      return `${t('ambil')} …/${leaf}`;
    })
    .replace(/\bwritable\s*:\s*(true|false)\b/gi, t('bisa diubah: ••••••'))
    .replace(/\b(null|undefined)\b/g, t('belum ada'))
    .replace(/((?:pass(?:word|phrase)?|presharedkey|wpa.?key|secret|community|token)\w*\s*[:=]\s*)(["'`])[^"'`]*\2/gi, '$1"••••••"')
    .replace(/\s+/g, ' ')
    .trim();
  return masked.length > 110 ? `${masked.slice(0, 110)}…` : masked;
}

function renderScriptManager(items, tab, inform = { seconds: 60, known: false }) {
  const isVp = tab === 'vparams';
  const label = isVp ? t('Data buatan') : t('Perintah otomatis');
  const filtered = items.filter((item) => {
    if (!state.acsSearch) return true;
    return searchMatches(state.acsSearch, [item._id, item.channel]);
  });

  const templates = isVp
    ? `
      <button type="button" class="template-chip" data-action="apply-acs-template" data-template="vp_rx">${t('RXPower universal')}</button>
      <button type="button" class="template-chip" data-action="apply-acs-template" data-template="vp_temp">${t('Suhu transceiver')}</button>
      <button type="button" class="template-chip" data-action="apply-acs-template" data-template="vp_ssid">${t('WiFi SSID 1')}</button>
      <button type="button" class="template-chip" data-action="apply-acs-template" data-template="vp_pppoe">${t('PPPoE username')}</button>`
    : `
      <button type="button" class="template-chip" data-action="apply-acs-template" data-template="prov_inform" data-interval="${inform.seconds}">${t('Atur laporan berkala {n} detik', { n: inform.seconds })}${inform.known ? '' : ` (${t('bawaan')})`}</button>
      <button type="button" class="template-chip" data-action="apply-acs-template" data-template="prov_ref">${t('Auto refresh RX &amp; SSID')}</button>`;

  return `
    <div class="acs-split">
      <section class="acs-editor">
        <div class="acs-pane-head">
          <div>
            <h2>${t('Editor {label}', { label })}</h2>
            <p>${t('Pilih contoh cepat atau tulis sendiri.')}</p>
          </div>
        </div>
        <div class="acs-pane-body">
          <div class="template-group">
            <span class="section-label">${t('Contoh cepat')}</span>
            <div class="template-list">${templates}</div>
          </div>

          <div class="field mb-10">
            <label for="acs_s_id">${t('Nama {label}', { label })}</label>
            <input id="acs_s_id" class="mono" placeholder="${isVp ? t('mis. RXPower') : t('mis. bootstrap')}">
          </div>
          <div class="field mb-12">
            <label for="acs_s_code">${t('Isi {label}', { label })}</label>
            <textarea
              id="acs_s_code"
              class="mono template-textarea"
              rows="8"
              placeholder="${t('Pilih contoh cepat atau tulis isinya...')}"></textarea>
          </div>
          <div class="row-wrap">
            <button type="button" class="btn btn-sm" data-action="save-acs-script" data-kind="${tab}">
              ${icon('save', 'icon-sm')} ${t('Simpan {label}', { label })}
            </button>
            <button type="button" class="btn btn-ghost btn-sm" data-action="reset-acs-form">${t('Kosongkan form')}</button>
          </div>
        </div>
      </section>

      <section class="acs-data" id="acsResults">
        <div class="acs-pane-head">
          <div>
            <h2>${t('Daftar {label}', { label })}</h2>
            <p>${t('{shown} dari {total} item ditampilkan', { shown: filtered.length, total: items.length })}</p>
          </div>
          <input
            id="acsSearchInput"
            class="input-search acs-search"
            type="search"
            placeholder="${t('Cari nama {label}...', { label })}"
            aria-label="${t('Cari {label}', { label })}"
            value="${esc(state.acsSearch)}"
            data-input="search-acs">
        </div>

        <div class="table-wrap">
          <table class="fit-table">
            <thead>
              <tr>
                <th>${t('Aksi')}</th>
                <th>${t('Nama')}</th>
                <th>${t('Cuplikan isi')}</th>
              </tr>
            </thead>
            <tbody>
              ${filtered.length === 0
                ? `<tr><td colspan="3" class="empty-state">${t('Tidak ada {label} yang cocok.', { label })}</td></tr>`
                : filtered.map((item) => `
                    <tr>
                      <td>
                        <div class="row row-actions">
                          <button
                            type="button"
                            class="btn btn-ghost btn-sm"
                            title="${t('Edit')}"
                            aria-label="${t('Edit {label}', { label: esc(item._id) })}"
                            data-action="edit-acs-script"
                            data-kind="${tab}"
                            data-id="${esc(item._id)}">
                            ${icon('edit', 'icon-sm')}
                          </button>
                          <button
                            type="button"
                            class="btn btn-ghost btn-sm btn-danger-ghost"
                            title="${t('Hapus')}"
                            aria-label="${t('Hapus {label}', { label: esc(item._id) })}"
                            data-action="delete-acs-item"
                            data-kind="${tab}"
                            data-id="${esc(item._id)}">
                            ${icon('trash', 'icon-sm')}
                          </button>
                        </div>
                      </td>
                      <td class="mono"><strong>${esc(item._id)}</strong></td>
                      <td><code class="script-preview">${esc(scriptPreview(item.script))}</code></td>
                    </tr>`).join('')}
            </tbody>
          </table>
        </div>
      </section>
    </div>`;
}


const PRESET_EVENT_LABELS = {
  '0 BOOTSTRAP': 'Modem baru konek (Bootstrap)',
  '1 BOOT': 'Modem reboot (Boot)',
  '2 PERIODIC': 'Inform berkala (Periodic)',
  '4 VALUE CHANGE': 'Parameter berubah (Value Change)',
  '6 CONNECTION REQUEST': 'Connection Request',
};
function presetEventsLabel(events) {
  const keys = events && typeof events === 'object'
    ? Object.keys(events).filter((k) => events[k] === true || events[k] === 'true')
    : [];
  if (!keys.length) return 'Semua event (selalu jalan)';
  return keys.map((k) => PRESET_EVENT_LABELS[k] || k).join(', ');
}
function presetActionsLabel(configurations) {
  const list = Array.isArray(configurations) ? configurations : [];
  if (!list.length) return 'Tidak ada aksi';
  return list.map((c) => {
    if (!c || typeof c !== 'object') return String(c);
    const type = String(c.type || '');
    if (type === 'value') {
      const target = c.name || c.path || c.parameter || '';
      const sensitive = SENSITIVE_RE.test(String(target));
      const shown = sensitive ? '••••••'
        : typeof c.value === 'object' && c.value !== null ? t('nilai terstruktur (lihat Detail teknis)')
        : acsDisplayValue(c.value);
      return `${t('Atur')} ${acsParamLabel(target)} = ${shown}`;
    }
    if (type === 'provision') return `${t('Jalankan perintah otomatis')} ${acsDisplayValue(c.name)}`;
    if (type === 'add_tag') return `${t('Tambah tag')} ${acsDisplayValue(c.tag || c.name)}`;
    if (type === 'delete_tag') return `${t('Hapus tag')} ${acsDisplayValue(c.tag || c.name)}`;
    const target = c.name || c.path || c.parameter || '';
    const shownValue = SENSITIVE_RE.test(String(target)) ? '••••••'
      : c.value === undefined ? '' : acsDisplayValue(c.value);
    return [type ? acsParamLabel(type) : '', target ? acsParamLabel(target) : '', shownValue]
      .filter((x) => x !== '').join(' ') || t('Aksi tidak dikenal');
  }).join('; ');
}

function redactSensitiveJson(value, keyHint = '') {
  if (Array.isArray(value)) return value.map((item) => redactSensitiveJson(item, keyHint));
  if (value && typeof value === 'object') {
    const sensitiveName = SENSITIVE_RE.test(String(value.name || value.path || value.parameter || ''));
    return Object.fromEntries(Object.entries(value).map(([key, item]) => [
      key,
      (key === 'value' && sensitiveName) || SENSITIVE_RE.test(key)
        ? '••••••'
        : redactSensitiveJson(item, key),
    ]));
  }
  // Boolean/null/kosong di detail teknis tampil bahasa biasa,
  // bukan true/false/null mentah. Path penuh tetap utuh di sini
  // (rincian teknis admin), hanya nilainya yang dirapikan.
  if (typeof value === 'boolean') return value ? t('Aktif') : t('Nonaktif');
  if (value === null || value === undefined
    || (typeof value === 'string' && /^(|null|undefined)$/i.test(value.trim()))) {
    return t('belum ada');
  }
  return value;
}

// Prasyarat preset ditampilkan ringkas (daun parameter = nilai) agar
// jelas preset hanya jalan untuk modem yang cocok, mis. Auto tag ZTE
// hanya untuk Manufacturer = ZTE, bukan semua merek.
function presetPreconditionLabel(precondition) {
  const raw = String(precondition || '').trim();
  if (!raw || raw === 'null' || raw === '{}') return '';
  try {
    const parsed = JSON.parse(raw);
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed)) return t('Prasyarat tidak dikenal');
    const parts = Object.entries(parsed).map(([key, value]) => {
      const shown = SENSITIVE_RE.test(key) ? '••••••' : acsDisplayValue(value);
      return `${acsParamLabel(key)} = ${shown}`;
    });
    return parts.length ? `${t('Prasyarat')}: ${parts.join(', ')}` : '';
  } catch (_) {
    return t('Prasyarat tidak dikenal');
  }
}

function renderPresetsManager(presets, inform = { seconds: 60, known: false }) {
  const rows = presets.map((preset, index) => `
    <tr>
      <td>
        <div class="row row-actions">
          <button
            type="button"
            class="btn btn-ghost btn-sm"
            title="${t('Edit')}"
            aria-label="${t('Edit {label}', { label: esc(preset._id) })}"
            data-action="edit-acs-preset"
            data-index="${index}">
            ${icon('edit', 'icon-sm')}
          </button>
          <button
            type="button"
            class="btn btn-ghost btn-sm btn-danger-ghost"
            title="${t('Hapus')}"
            aria-label="${t('Hapus {label}', { label: esc(preset._id) })}"
            data-action="delete-acs-item"
            data-kind="presets"
            data-id="${esc(preset._id)}">
            ${icon('trash', 'icon-sm')}
          </button>
        </div>
      </td>
      <td class="mono"><strong>${esc(preset._id)}</strong></td>
      <td class="mono">${esc(acsDisplayValue(preset.weight))}</td>
      <td>${esc(presetEventsLabel(preset.events))}</td>
      <td>${esc(presetActionsLabel(preset.configurations))}${presetPreconditionLabel(preset.precondition) ? `<br><small class="muted">${esc(presetPreconditionLabel(preset.precondition))}</small>` : ''}
        <details class="advanced-box"><summary>${t('Detail teknis')}</summary>
        <pre class="mono fs-11">${esc(JSON.stringify(redactSensitiveJson({ precondition: preset.precondition || '', events: preset.events, configurations: preset.configurations }), null, 2))}</pre></details></td>
    </tr>`).join('');

  return `
    <div class="acs-split acs-split-wide">
      <section class="acs-editor">
        <div class="acs-pane-head">
          <div>
            <h2>${t('Buat aturan siap pakai (preset)')}</h2>
            <p>${t('Pilih kapan aturan jalan dan apa yang dilakukan ke modem.')}</p>
          </div>
        </div>
        <div class="acs-pane-body">
          <div class="template-group">
            <span class="section-label">${t('Contoh cepat')}</span>
            <div class="template-list">
              <button type="button" class="template-chip" data-action="apply-preset-template" data-template="inform" data-interval="${inform.seconds}">${t('Laporan berkala {n} detik', { n: inform.seconds })}${inform.known ? '' : ` (${t('bawaan')})`}</button>
              <button type="button" class="template-chip" data-action="apply-preset-template" data-template="bootstrap">${t('Bootstrap awal')}</button>
              <button type="button" class="template-chip" data-action="apply-preset-template" data-template="tag_zte">${t('Auto tag ZTE')}</button>
            </div>
          </div>

          <div class="form-grid">
            <div class="field">
              <label for="pr_id">${t('Nama aturan siap pakai')}</label>
              <input id="pr_id" class="mono" placeholder="${t('mis.')} inform-${inform.seconds}s">
            </div>
            <div class="field">
              <label for="pr_ev_sel">${t('Event pemicu')}</label>
              <select id="pr_ev_sel" data-change="sync-preset-visual">
                <option value='{"2 PERIODIC":true}'>${t('2 PERIODIC (setiap Inform berkala)')}</option>
                <option value='{"0 BOOTSTRAP":true}'>${t('0 BOOTSTRAP (saat modem baru konek)')}</option>
                <option value='{"1 BOOT":true}'>${t('1 BOOT (saat modem reboot)')}</option>
                <option value='{"4 VALUE CHANGE":true}'>${t('4 VALUE CHANGE (saat parameter berubah)')}</option>
                <option value='{}'>${t('Semua event (selalu jalan)')}</option>
              </select>
            </div>
            <div class="field">
              <label for="pr_act_type">${t('Jenis aksi otomatis')}</label>
              <select id="pr_act_type" data-change="sync-preset-visual">
                <option value="value">${t('Atur nilai di modem')}</option>
                <option value="provision">${t('Jalankan perintah otomatis')}</option>
                <option value="add_tag">${t('Tambah tanda (tag) ke modem')}</option>
              </select>
            </div>
            <div class="field">
              <label for="pr_act_name">${t('Sasaran (pengaturan / perintah / tanda)')}</label>
              <input
                id="pr_act_name"
                class="mono"
                value="InternetGatewayDevice.ManagementServer.PeriodicInformInterval"
                data-input="sync-preset-visual">
            </div>
            <div class="field">
              <label for="pr_act_val">${t('Nilai (khusus atur nilai)')}</label>
              <input id="pr_act_val" class="mono" value="${inform.seconds}" data-input="sync-preset-visual">
            </div>
            <div class="field">
              <label for="pr_w">${t('Bobot / prioritas')}</label>
              <input id="pr_w" type="number" value="0">
            </div>
          </div>

          <details class="advanced-box">
            <summary>${t('Mode lanjut')}</summary>
            <div class="form-grid mt-8">
              <div class="field">
                <label for="pr_ch">${t('Kanal')}</label>
                <input id="pr_ch" class="mono">
              </div>
              <div class="field">
                <label for="pr_pre">${t('Prasyarat')}</label>
                <input id="pr_pre" class="mono">
              </div>
              <!-- JSON mentah tidak ditampilkan ke UI (true/false dll);
                   nilai tetap disinkronkan dari form visual di atas. -->
              <input id="pr_ev" type="hidden" value='{"2 PERIODIC":true}'>
              <input id="pr_cfg" type="hidden" value='[{"type":"value","name":"InternetGatewayDevice.ManagementServer.PeriodicInformInterval","value":"${inform.seconds}"}]'>
            </div>
          </details>

          <button type="button" class="btn btn-sm" data-action="save-acs-preset">
            ${icon('save', 'icon-sm')} ${t('Simpan aturan siap pakai')}
          </button>
        </div>
      </section>

      <section class="acs-data" id="acsResults">
        <div class="acs-pane-head">
          <div>
            <h2>${t('Aturan siap pakai tersimpan')}</h2>
            <p>${t('{count} aturan siap pakai terdaftar', { count: presets.length })}</p>
          </div>
        </div>
        <div class="table-wrap">
          <table class="fit-table">
            <thead>
              <tr>
                <th>${t('Aksi')}</th>
                <th>${t('Nama aturan')}</th>
                <th>${t('Bobot')}</th>
                <th>${t('Peristiwa')}</th>
                <th>${t('Yang dilakukan')}</th>
              </tr>
            </thead>
            <tbody>
              ${presets.length === 0
                ? `<tr><td colspan="5" class="empty-state">${t('Belum ada aturan siap pakai.')}</td></tr>`
                : rows}
            </tbody>
          </table>
        </div>
      </section>
    </div>`;
}

function renderFiles(files) {
  return `
    <div class="acs-view">
      <div class="acs-pane-head">
        <div>
          <h2>${t('File pembaruan modem (firmware)')}</h2>
          <p>${t('File pembaruan yang tersimpan dan siap dikirim ke modem.')}</p>
        </div>
        <span class="page-count">${t('{count} file', { count: files.length })}</span>
      </div>
      <div class="table-wrap">
        <table class="fit-table">
          <thead>
            <tr>
              <th>${t('Aksi')}</th>
              <th>${t('Nama berkas')}</th>
              <th>${t('Jenis')}</th>
              <th>${t('Merek / model modem')}</th>
              <th>${t('Versi')}</th>
              <th>${t('Ukuran')}</th>
            </tr>
          </thead>
          <tbody>
            ${files.length === 0
              ? `<tr><td colspan="6" class="empty-state">${t('Belum ada file pembaruan tersimpan. File pembaruan diunggah admin lewat jalur aplikasi lain, lalu muncul di sini dan siap dikirim ke modem.')}</td></tr>`
              : files.map((file) => `
                  <tr>
                    <td>
                      <button
                        type="button"
                        class="btn btn-ghost btn-sm btn-danger-ghost"
                        title="${t('Hapus')}"
                        aria-label="${t('Hapus {label}', { label: esc(file._id) })}"
                        data-action="delete-acs-item"
                        data-kind="files"
                        data-id="${esc(file._id)}">
                        ${icon('trash', 'icon-sm')}
                      </button>
                    </td>
                    <td class="mono"><strong>${esc(file._id)}</strong></td>
                    <td>${esc(acsDisplayValue(file.file_type))}</td>
                    <td class="mono">${esc(acsDisplayValue([file.oui, file.product_class].filter((v) => v && !/^(null|undefined)$/i.test(String(v).trim())).join(' ')))}</td>
                    <td class="mono">${esc(acsDisplayValue(file.version))}</td>
                    <td class="mono">${file.size == null || /^(null|undefined)$/i.test(String(file.size).trim()) ? esc(t('belum ada')) : t('{size} B', { size: esc(file.size) })}</td>
                  </tr>`).join('')}
          </tbody>
        </table>
      </div>
    </div>`;
}

function renderTasks(tasksPage) {
  const tasks = tasksPage.items || [];
  const total = tasksPage.total || 0;
  const pagination = renderPagination({
    page: state.acsTaskPage,
    totalPages: tasksPage.total_pages || 0,
    total,
    limit: state.acsTaskLimit,
    action: 'set-acs-task-page',
    limitChange: 'set-acs-task-limit',
  });

  return `
    <div class="acs-view">
      <div class="acs-pane-head">
        <div>
          <h2>${t('Riwayat perintah ke modem')}</h2>
          <p>${t('Semua tugas yang dijadwalkan/diproses ACS. Antrean aktif hanya yang menunggu + berjalan. Riwayat selesai/gagal disimpan 500 terbaru; tugas baru dapat menghapus yang paling lama, jadi total bisa berubah antar muat ulang.')}</p>
        </div>
        <p class="snapshot-stamp-line">${(tasksPage.generated_at ?? tasksPage.snapshot_at)
          ? snapshotStampHtml(tasksPage.generated_at ?? tasksPage.snapshot_at, { manual: state.autoPollOn === false })
          : snapshotStampHtml(tasksPage._loadedAt || Date.now(), { manual: state.autoPollOn === false })
            + ` <span class="muted">${esc(t('(jam halaman dimuat; server belum mengirim jam snapshot antrean)'))}</span>`}</p>
        <span class="page-count">${t('Antrean tugas: {queue} ({label}) · {done} selesai · {cancelled} dibatalkan · Riwayat total: {total}', { queue: queueCountsOf(tasksPage).queue ?? t('belum terbaca'), label: queueLabelText(tasksPage), done: tasksPage.done_tasks || 0, cancelled: tasksPage.cancelled_tasks || 0, total })}</span>
      </div>
      <div class="table-wrap tasks-table-wrap">
        <table class="tasks-table">
          <thead>
            <tr>
              <th>${t('Waktu')}</th>
              <th>${t('Perangkat')}</th>
              <th>${t('Tugas')}</th>
              <th>${t('Status')}</th>
              <th>${t('Hasil')}</th><th>${t('Aksi')}</th>
            </tr>
          </thead>
          <tbody>
            ${tasks.length === 0
              ? `<tr><td colspan="6" class="empty-state">${t('Belum ada riwayat tugas.')}</td></tr>`
              : tasks.map((task) => `
                  <tr>
                    <td class="mono">${esc(formatDateTime(task.created_at))}</td>
                    <td class="mono">${esc(acsDisplayValue(task.device_id))}</td>
                    <td><strong>${esc(taskTypeLabel(task.task_type))}</strong></td>
                    <td><span class="tag ${taskStatusTagClass(task.status)}">${esc(taskStatusLabel(task.status))}</span>${(() => { const stuck = taskStuckInfo(task); return stuck ? `<br><span class="tag tag-warn" title="${esc(plainServerText(stuck.reason || ''))}">${esc(stuck.label)}</span>` : ''; })()}</td>
                    <td class="task-result">${esc(plainServerText(cleanDisplayText(acsDisplayValue(task.result))))}</td>
                    <td class="task-action">${task.status === 'pending' ? `<button type="button" class="btn btn-ghost btn-sm" data-action="cancel-task" data-id="${esc(task.id)}">${t('Batalkan')}</button>` : ['failed','cancelled'].includes(task.status) ? `<button type="button" class="btn btn-ghost btn-sm" data-action="retry-task" data-id="${esc(task.id)}">${t('Coba lagi')}</button>` : '-'}</td>
                  </tr>`).join('')}
          </tbody>
        </table>
      </div>
      ${pagination}
    </div>`;
}

export async function renderAcs(view, { force = false } = {}) {
  const seq = currentRenderSeq();
  const loadedAt = Date.now();
  const fetchOpts = { timeoutMs: 15000, ...(force ? { cache: 'no-store' } : {}) };
  const [presets, provisions, vparams, files, tasksPage, settings] = await Promise.all([
    api('/api/acs/presets', fetchOpts),
    api('/api/acs/provisions', fetchOpts),
    api('/api/acs/virtual_parameters', fetchOpts),
    api('/api/acs/files', fetchOpts),
    api(`/api/tasks?page=${state.acsTaskPage}&limit=${state.acsTaskLimit}`, fetchOpts),
    api('/api/settings', fetchOpts).catch(() => null),
  ]);
  if (tasksPage && typeof tasksPage === 'object') tasksPage._loadedAt = loadedAt;
  if (renderStale(seq)) return;
  const inform = informIntervalOf(settings);

  state.acsPresets = presets;
  state.acsProvisions = provisions;
  state.acsVparams = vparams;
  state.acsTaskPage = tasksPage.page || 1;

  const tabs = [
    ['vparams', t('Data buatan (parameter virtual)'), vparams.length],
    ['provisions', t('Perintah otomatis (provision)'), provisions.length],
    ['presets', t('Aturan siap pakai (preset)'), presets.length],
    ['files', t('File pembaruan (firmware)'), files.length],
    ['tasks', t('Riwayat perintah'), tasksPage.total || 0],
  ];

  let body = '';
  if (state.acsTab === 'vparams') body = renderScriptManager(vparams, 'vparams', inform);
  else if (state.acsTab === 'provisions') body = renderScriptManager(provisions, 'provisions', inform);
  else if (state.acsTab === 'presets') body = renderPresetsManager(presets, inform);
  else if (state.acsTab === 'files') body = renderFiles(files);
  else body = renderTasks(tasksPage);

  view.innerHTML = `
    <div class="page acs-page">
      <header class="page-header">
        <div class="page-header-copy">
          <h1>${t('Aturan otomatis (ACS)')}</h1>
          <p>${t('Aturan yang berjalan sendiri ke modem. Jarang perlu diubah; untuk cek perintah yang sudah jalan, buka Riwayat perintah.')}</p>
        </div>
        <div class="page-header-actions">
          <span class="tag tag-on">${t('Jalur aplikasi lain aktif')}</span>
        </div>
      </header>
      <p class="snapshot-stamp-line">${snapshotStampHtml(tasksPage.generated_at ?? tasksPage.snapshot_at ?? loadedAt, { manual: state.autoPollOn === false })}${tasksPage.generated_at == null && tasksPage.snapshot_at == null ? ` <span class="muted">${t('(jam halaman dimuat; server belum mengirim jam snapshot ACS)')}</span>` : ''}</p>
      <p class="page-help">${t('Menu ini untuk aturan otomatis dan jarang perlu diubah. Preset adalah aturan siap pakai, provision adalah perintah otomatis, parameter virtual adalah data buatan dari data modem, firmware adalah file pembaruan modem. Kalau ragu, jangan ubah apa pun — cukup lihat Riwayat perintah.')}</p>

      <section class="panel acs-panel">
        <div class="acs-tabs-wrap">
          <nav class="acs-tabs" aria-label="${t('Bagian ACS')}">
            ${tabs.map(([key, label, count]) => `
              <button
                type="button"
                class="acs-tab ${state.acsTab === key ? 'active' : ''}"
                data-action="set-acs-tab"
                ${key === 'tasks' ? `title="${t('Angka = riwayat total tugas, bukan antrean aktif')}"` : ''}
                data-tab="${key}">
                ${label}
                <span class="acs-tab-count">${count}</span>
              </button>`).join('')}
          </nav>
        </div>
        <div id="acsBody" class="acs-body">${body}</div>
      </section>
    </div>`;
}

export { renderTasks };
