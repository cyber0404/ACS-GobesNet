import { $, api, confirmDialog, plainServerText, setPageLoading, toast } from '../core/api.js?v=0.3.33';
import { state } from '../core/state.js?v=0.3.33';
import { refresh } from '../core/actions.js?v=0.3.33';
import { t } from '../core/i18n.js?v=0.3.33';

let searchTimer;

const SCRIPT_TEMPLATES = {
  vp_rx: [
    'RXPower',
    'let d = declare("InternetGatewayDevice.WANDevice.*.X_CMCC_EponInterfaceConfig.RXPower", {value: 1});\nreturn {writable: false, value: [d.value ? d.value[0] : "", "xsd:string"]};',
  ],
  vp_temp: [
    'temp',
    'let d = declare("InternetGatewayDevice.WANDevice.*.X_CMCC_EponInterfaceConfig.TransceiverTemperature", {value: 1});\nreturn {writable: false, value: [d.value ? d.value[0] : "", "xsd:string"]};',
  ],
  vp_ssid: [
    'WlanSSID',
    'let d = declare("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.SSID", {value: 1});\nreturn {writable: true, value: [d.value ? d.value[0] : "", "xsd:string"]};',
  ],
  vp_pppoe: [
    'pppoeUsername',
    'let d = declare("InternetGatewayDevice.WANDevice.1.WANConnectionDevice.*.WANPPPConnection.*.Username", {value: 1});\nreturn {writable: true, value: [d.value ? d.value[0] : "", "xsd:string"]};',
  ],
  // prov_inform dibuat dinamis dari jeda di Pengaturan (data-interval).
  prov_ref: [
    'auto-refresh',
    'const now = Date.now();\ndeclare("InternetGatewayDevice.WANDevice.1.*", {value: now});\ndeclare("InternetGatewayDevice.LANDevice.1.WLANConfiguration.1.*", {value: now});',
  ],
};

function syncPresetVisual() {
  const eventsInput = $('#pr_ev');
  if (!eventsInput) return;

  eventsInput.value = $('#pr_ev_sel').value;

  const actionType = $('#pr_act_type').value;
  const targetName = $('#pr_act_name').value;
  const targetValue = $('#pr_act_val').value;

  let configurations;
  if (actionType === 'value') {
    configurations = [{ type: 'value', name: targetName, value: targetValue }];
  } else if (actionType === 'provision') {
    configurations = [{ type: 'provision', name: targetName }];
  } else {
    configurations = [{ type: 'add_tag', tag: targetName }];
  }

  $('#pr_cfg').value = JSON.stringify(configurations);
}

function setFieldValue(selector, value) {
  const field = $(selector);
  if (field) field.value = value;
}

export const acsActions = {
  'set-acs-tab': async (el) => {
    state.acsTab = el.dataset.tab || 'vparams';
    await refresh({ skeleton: true });
  },

  'set-acs-task-page': async (el) => {
    const page = parseInt(el.dataset.page || '1', 10);
    if (!Number.isFinite(page) || page < 1 || page === state.acsTaskPage) return;
    state.acsTaskPage = page;
    await refresh({ skeleton: true });
  },

  'set-acs-task-limit': async (el) => {
    const limit = parseInt(el.value || '25', 10);
    if (![25, 50, 100].includes(limit)) return;
    state.acsTaskLimit = limit;
    state.acsTaskPage = 1;
    await refresh({ skeleton: true });
  },

  'cancel-task': async (el) => {
    const yakin = await confirmDialog({
      title: t('Batalkan perintah?'),
      message: t('Perintah yang masih menunggu ini dibatalkan dan tidak dikirim ke modem.'),
      confirmLabel: t('Ya, batalkan'),
    });
    if (!yakin) return;
    const r = await api(`/api/tasks/${encodeURIComponent(el.dataset.id)}/cancel`, { method: 'POST' });
    toast(r.ok ? t('Perintah dibatalkan') : plainServerText(r.error || t('Gagal membatalkan perintah')), r.ok ? 'info' : 'error');
    if (r.ok) await refresh();
  },
  'retry-task': async (el) => {
    const yakin = await confirmDialog({
      title: t('Antrekan ulang perintah?'),
      message: t('Perintah ini dimasukkan lagi ke antrean untuk dikirim ke modem.'),
      confirmLabel: t('Ya, antrekan ulang'),
    });
    if (!yakin) return;
    const r = await api(`/api/tasks/${encodeURIComponent(el.dataset.id)}/retry`, { method: 'POST' });
    toast(r.ok ? t('Perintah diantrekan ulang') : plainServerText(r.error || t('Gagal mengantrekan perintah')), r.ok ? 'info' : 'error');
    if (r.ok) await refresh();
  },

  'apply-acs-template': (el) => {
    let template = SCRIPT_TEMPLATES[el.dataset.template];
    if (el.dataset.template === 'prov_inform' || el.dataset.template === 'prov_60s') {
      const n = Number(el.dataset.interval);
      const seconds = Number.isInteger(n) && n >= 30 && n <= 86400 ? n : 60;
      template = [
        `inform-${seconds}s`,
        `declare("InternetGatewayDevice.ManagementServer.PeriodicInformEnable", null, {value: true});\ndeclare("InternetGatewayDevice.ManagementServer.PeriodicInformInterval", null, {value: ${seconds}});`,
      ];
    }
    if (!template) return;
    setFieldValue('#acs_s_id', template[0]);
    setFieldValue('#acs_s_code', template[1]);
    toast(t('Template diterapkan'));
  },

  'reset-acs-form': () => {
    // Nama ikut kosong (placeholder hanya contoh "mis. …", bukan nilai).
    setFieldValue('#acs_s_id', '');
    setFieldValue('#acs_s_code', '');
    $('#acs_s_id')?.focus();
    toast(t('Form dikosongkan'));
  },

  'edit-acs-script': (el) => {
    const kind = el.dataset.kind;
    const list = kind === 'vparams' ? state.acsVparams : state.acsProvisions;
    const item = list.find((entry) => entry._id === el.dataset.id);
    if (!item) return;

    setFieldValue('#acs_s_id', item._id);
    setFieldValue('#acs_s_code', item.script || '');
  },

  'save-acs-script': async (el) => {
    const kind = el.dataset.kind;
    const endpoint = kind === 'vparams' ? '/api/acs/virtual_parameters' : '/api/acs/provisions';

    const result = await api(endpoint, {
      method: 'POST',
      body: JSON.stringify({
        _id: $('#acs_s_id').value,
        script: $('#acs_s_code').value,
      }),
    });

    if (result.ok) {
      toast(t('Perintah tersimpan'));
      await refresh();
    } else {
      toast(plainServerText(result.error || t('Gagal menyimpan')), 'error');
    }
  },

  'delete-acs-item': async (el) => {
    const kind = el.dataset.kind;
    const id = el.dataset.id;
    // Dialog dalam aplikasi, bukan confirm() bawaan: sekali klik
    // Hapus wajib langsung memunculkan konfirmasi berisi Batal
    // (audit live 0.3.22: confirm() tidak muncul, preset tetap ada
    // tanpa penjelasan). Belum yakin = tidak ada yang dihapus.
    const kindLabel = {
      presets: t('aturan siap pakai (preset)'),
      provisions: t('perintah otomatis'),
      vparams: t('data buatan'),
      files: t('file pembaruan modem'),
    }[kind] || t('item');
    const yakin = await confirmDialog({
      title: t('Hapus {kind} ini?', { kind: kindLabel }),
      message: t('"{id}" akan dihapus dari ACS. Modem dan data lain tidak disentuh. Tindakan ini tidak bisa dibatalkan sesudah yakin.', { id }),
      confirmLabel: t('Yakin hapus'),
    });
    if (!yakin) return;

    const endpoints = {
      vparams: '/api/acs/virtual_parameters/',
      provisions: '/api/acs/provisions/',
      presets: '/api/acs/presets/',
      files: '/api/acs/files/',
    };
    const endpoint = endpoints[kind];
    if (!endpoint) return;

    const result = await api(endpoint + encodeURIComponent(id), { method: 'DELETE' });
    toast(result.ok ? t('Sudah dihapus') : plainServerText(result.error || t('Gagal menghapus')), result.ok ? 'info' : 'error');
    if (result.ok) await refresh();
  },

  'search-acs': (el) => {
    state.acsSearch = el.value;
    clearTimeout(searchTimer);
    searchTimer = setTimeout(async () => {
      await refresh();
      const input = $('#acsSearchInput');
      if (input) { input.focus(); input.setSelectionRange(input.value.length, input.value.length); }
    }, 250);
  },

  'apply-preset-template': (el) => {
    const template = el.dataset.template;
    // Template = preset baru: prasyarat/kanal/bobot sisa editan
    // sebelumnya tidak boleh ikut, kecuali prasyarat template itu
    // sendiri (Auto tag ZTE di bawah).
    setFieldValue('#pr_pre', '');
    setFieldValue('#pr_ch', '');
    setFieldValue('#pr_w', '0');

    if (template === 'inform' || template === 'inform60') {
      const n = Number(el.dataset.interval);
      const seconds = Number.isInteger(n) && n >= 30 && n <= 86400 ? n : 60;
      setFieldValue('#pr_id', `inform-${seconds}s`);
      setFieldValue('#pr_ev_sel', '{"2 PERIODIC":true}');
      setFieldValue('#pr_act_type', 'value');
      setFieldValue('#pr_act_name', 'InternetGatewayDevice.ManagementServer.PeriodicInformInterval');
      setFieldValue('#pr_act_val', String(seconds));
    } else if (template === 'bootstrap') {
      setFieldValue('#pr_id', 'bootstrap');
      setFieldValue('#pr_ev_sel', '{"0 BOOTSTRAP":true}');
      setFieldValue('#pr_act_type', 'provision');
      setFieldValue('#pr_act_name', 'bootstrap');
      setFieldValue('#pr_act_val', '');
    } else if (template === 'tag_zte') {
      setFieldValue('#pr_id', 'auto-tag-zte');
      setFieldValue('#pr_ev_sel', '{"0 BOOTSTRAP":true}');
      setFieldValue('#pr_act_type', 'add_tag');
      setFieldValue('#pr_act_name', 'ZTE');
      setFieldValue('#pr_act_val', '');
      // Wajib prasyarat pabrikan: tanpa ini SEMUA merek yang
      // bootstrap ikut kena tag ZTE. Backend mencocokkan objek
      // parameter->nilai ini ke parameter Inform modem.
      setFieldValue('#pr_pre', '{"InternetGatewayDevice.DeviceInfo.Manufacturer":"ZTE"}');
    }

    syncPresetVisual();
    toast(t('Contoh aturan siap pakai diterapkan'));
  },

  'sync-preset-visual': () => {
    syncPresetVisual();
  },

  'edit-acs-preset': (el) => {
    const index = parseInt(el.dataset.index || '0', 10);
    const preset = state.acsPresets[index];
    if (!preset) return;

    setFieldValue('#pr_id', preset._id);
    setFieldValue('#pr_ch', preset.channel || '');
    setFieldValue('#pr_w', preset.weight || 0);
    setFieldValue('#pr_pre', preset.precondition || '');
    setFieldValue('#pr_ev', JSON.stringify(preset.events || {}));
    setFieldValue('#pr_cfg', JSON.stringify(preset.configurations || []));
    // Sinkronkan form visual dengan preset yang diedit agar sentuhan
    // pertama tidak menimpa konfigurasi asli dengan default visual.
    setFieldValue('#pr_ev_sel', JSON.stringify(preset.events || {}));
    const cfg = Array.isArray(preset.configurations) ? preset.configurations[0] : null;
    if (cfg) {
      setFieldValue('#pr_act_type', cfg.type || 'value');
      setFieldValue('#pr_act_name', cfg.name || cfg.tag || '');
      setFieldValue('#pr_act_val', cfg.value ?? '');
    }
    if (Array.isArray(preset.configurations) && preset.configurations.length > 1) {
      toast(t('Aturan ini punya {count} aksi; form visual hanya menampilkan aksi pertama. Aksi lain tetap tersimpan dan tidak diubah dari form ini.', { count: preset.configurations.length }));
    }
  },

  'save-acs-preset': async () => {
    try {
      const result = await api('/api/acs/presets', {
        method: 'POST',
        body: JSON.stringify({
          _id: $('#pr_id').value,
          channel: $('#pr_ch').value,
          weight: parseInt($('#pr_w').value || '0', 10),
          precondition: $('#pr_pre').value,
          events: JSON.parse($('#pr_ev').value || '{}'),
          configurations: JSON.parse($('#pr_cfg').value || '[]'),
        }),
      });

      if (result.ok) {
        toast(t('Aturan siap pakai disimpan'));
        await refresh();
      } else {
        toast(plainServerText(result.error || t('Gagal menyimpan aturan siap pakai')), 'error');
      }
    } catch (_) {
      toast(t('Isi mode lanjut belum benar formatnya. Periksa lagi, atau kosongkan mode lanjut dan pakai form visual.'), 'error');
    }
  },
};
