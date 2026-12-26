import { $, api, confirmDialog, plainServerText, toast } from '../core/api.js?v=0.3.34';
import { state } from '../core/state.js?v=0.3.34';
import { refresh } from '../core/actions.js?v=0.3.34';
import { t } from '../core/i18n.js?v=0.3.34';
import { getSecret } from '../pages/device/context.js?v=0.3.34';
import { refreshParamPageDom } from '../pages/device/tabs/params.js?v=0.3.34';

function refreshIfDetail(delay) {
  setTimeout(() => {
    if (state.page === 'detail') refresh();
  }, delay);
}

function watchPingDiagnostics(id) {
  let attempts = 0;

  const poll = async () => {
    if (state.page !== 'detail' || state.deviceId !== id) return;

    attempts += 1;
    try {
      const response = await api(`/api/devices/${encodeURIComponent(id)}`);
      const device = response.device;
      const params = response.parameters || [];
      const prefix = device?.data_model === 'TR-181'
        ? 'Device.IP.Diagnostics.IPPing'
        : 'InternetGatewayDevice.IPPingDiagnostics';
      const diagnosticsState = params.find((p) => p.path === `${prefix}.DiagnosticsState`)?.value || '';

      if (diagnosticsState && diagnosticsState.toLowerCase() !== 'requested') {
        await refresh();
        if (diagnosticsState.toLowerCase() === 'complete') {
          const success = params.find((p) => p.path === `${prefix}.SuccessCount`)?.value || '0';
          const failure = params.find((p) => p.path === `${prefix}.FailureCount`)?.value || '0';
          toast(t('Diagnostik selesai: {success} OK / {failure} gagal', { success, failure }), failure === '0' ? 'info' : 'error');
        } else {
          toast(t('Diagnostik berstatus {status}', { status: diagnosticsState }), 'error');
        }
        return;
      }
    } catch (error) {
      console.error(error);
    }

    if (attempts < 15) {
      setTimeout(poll, 2000);
    } else {
      refreshIfDetail(0);
    }
  };

  setTimeout(poll, 3000);
}

async function refreshDevice(id) {
  const result = await api(`/api/devices/${encodeURIComponent(id)}/refresh`, { method: 'POST' });
  toast(result.ok
    ? t('Refresh diantrekan: {summon}', { summon: result.summon || 'OK' })
    : (result.error || t('Refresh gagal')), result.ok ? 'info' : 'error');
}

// Form WiFi/hotspot dipakai bersama untuk Edit slot dan preset hotspot.
// Password asli tidak pernah ditulis ke DOM: kolom kosong + placeholder
// ••••••, flag keepExisting/inheritSsid1 menentukan arti kosong saat kirim.
function openQuickWlanForm({ title, slot, enabled, ssid, sec, keepExisting, inheritSsid1, passHint, hotspotHints }) {
  const panel = $('#quickWlanBox');
  if (!panel) return false;
  const setValue = (selector, value) => {
    const input = $(selector);
    if (input) input.value = value;
  };
  const titleEl = $('#qw_title');
  if (titleEl) titleEl.textContent = title;
  if (slot) setValue('#qw_slot', String(slot));
  setValue('#qw_en', enabled ? 'true' : 'false');
  setValue('#qw_ssid', ssid || '');
  if (sec) setValue('#qw_sec', sec);
  const pass = $('#qw_pass');
  if (pass) {
    pass.value = '';
    pass.dataset.keepExisting = keepExisting ? '1' : '0';
    pass.dataset.inheritSsid1 = inheritSsid1 ? '1' : '0';
    pass.placeholder = keepExisting || inheritSsid1 ? '••••••' : t('Minimal 8 karakter');
  }
  const hint = $('#qw_pass_hint');
  if (hint) hint.textContent = passHint || '';
  // Hint usulan hotspot hanya untuk mode preset; mode Edit WLAN tampil
  // hint netral agar tidak membingungkan.
  const ssidHint = $('#qw_ssid_hint');
  if (ssidHint) ssidHint.hidden = !hotspotHints;
  const secHint = $('#qw_sec_hint');
  if (secHint) secHint.hidden = !hotspotHints;
  panel.hidden = false;
  panel.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  $('#qw_ssid')?.focus();
  return true;
}

async function addTag(id) {
  const input = $('#newTagInp');
  const tag = (input?.value || '').trim();
  if (!tag) return;

  const result = await api(`/api/devices/${encodeURIComponent(id)}/tags`, {
    method: 'POST',
    body: JSON.stringify({ tag }),
  });

  if (result.ok) {
    toast(t('Tag ditambahkan'));
    await refresh();
  } else {
    toast(result.error || t('Gagal menambah tag'), 'error');
  }
}

export const deviceDetailActions = {
  // Simpan dari panel INFO satu layar: konfirmasi ringkas dulu,
  // lalu ODP + catatan disimpan berurutan dan hasil tiap bagian
  // dilaporkan jujur (tidak mengklaim semua tersimpan bila satu gagal).
  'save-device-info': async (el) => {
    const odpName = document.querySelector('#infoOdpName')?.value.trim() || '';
    const raw = document.querySelector('#infoOdpDistance')?.value || '';
    const note = document.querySelector('#infoDeviceNote')?.value || '';
    const summary = [
      t('ODP: {value}', { value: odpName || t('belum diisi (dikosongkan)') }),
      t('Jarak: {value}', { value: raw === '' ? t('belum diisi') : `${raw} meter` }),
      t('Catatan: {value}', { value: note.trim() ? note.trim().slice(0, 120) : t('(kosong)') }),
    ].join('\n');
    if (!await confirmDialog({
      title: t('Simpan ODP & catatan?'),
      message: summary,
      confirmLabel: t('Ya, simpan'),
    })) return;
    const id = encodeURIComponent(el.dataset.id);
    const odpResult = await api(`/api/devices/${id}/odp`, { method: 'POST', body: JSON.stringify({
      odp_name: odpName,
      odp_distance_m: raw === '' ? null : Number(raw),
    }) });
    const noteResult = await api(`/api/devices/${id}/note`, { method: 'POST', body: JSON.stringify({ note }) });
    if (odpResult.ok && noteResult.ok) {
      toast(t('ODP & catatan tersimpan'));
      await refresh();
    } else {
      toast(t('Belum semua tersimpan: ODP {odp}, catatan {note}.', {
        odp: odpResult.ok ? t('tersimpan') : (odpResult.error || t('gagal')),
        note: noteResult.ok ? t('tersimpan') : (noteResult.error || t('gagal')),
      }), 'error');
      if (odpResult.ok || noteResult.ok) await refresh();
    }
  },
  'save-device-note': async (el) => {
    const note = document.querySelector('#deviceNote')?.value || '';
    if (!note.trim() && !await confirmDialog({
      title: t('Kosongkan catatan teknisi?'),
      message: t('Catatan yang tersimpan akan dihapus.'),
      confirmLabel: t('Ya, kosongkan'),
    })) return;
    const r = await api(`/api/devices/${encodeURIComponent(el.dataset.id)}/note`, { method: 'POST', body: JSON.stringify({ note }) });
    toast(r.ok ? t('Catatan teknisi tersimpan') : (r.error || t('Gagal menyimpan catatan')), r.ok ? 'info' : 'error');
  },
  'save-device-odp': async (el) => {
    const odpName = document.querySelector('#odpName')?.value.trim() || '';
    if (!odpName && !await confirmDialog({
      title: t('Kosongkan data ODP?'),
      message: t('Nama ODP yang tersimpan akan dihapus.'),
      confirmLabel: t('Ya, kosongkan'),
    })) return;
    const raw = document.querySelector('#odpDistance')?.value || '';
    const r = await api(`/api/devices/${encodeURIComponent(el.dataset.id)}/odp`, { method: 'POST', body: JSON.stringify({
      odp_name: odpName,
      odp_distance_m: raw === '' ? null : Number(raw),
    }) });
    toast(r.ok ? t('Data ODP tersimpan') : (r.error || t('Gagal menyimpan ODP')), r.ok ? 'info' : 'error');
    if (r.ok) await refresh();
  },
  'print-device-label': async (el) => {
    const r = await api('/api/devices/' + encodeURIComponent(el.dataset.id));
    const d = r.device || {};
    const ssids = [...new Set((d.wlan_ssids && d.wlan_ssids.length ? d.wlan_ssids : [d.wlan_ssid]).filter(Boolean))];
    const w = window.open('', '_blank', 'width=420,height=520');
    if (!w) { toast(t('Popup cetak diblokir browser'), 'error'); return; }
    const escHtml = (v) => String(v ?? '').replace(/[&<>"']/g, (c) => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[c]));
    w.document.write(`<!doctype html><title>Label modem</title><style>body{font-family:Arial,sans-serif;padding:24px}.label{border:2px solid #111;border-radius:12px;padding:18px}h1{font-size:22px;margin:0 0 12px}.row{margin:7px 0}.k{color:#555;font-size:12px;text-transform:uppercase}.v{font-size:17px;font-weight:700;word-break:break-all}</style><div class="label"><h1>Gobes Net</h1><div class="row"><div class="k">PPPoE</div><div class="v">${escHtml(d.pppoe_username || '-')}</div></div><div class="row"><div class="k">Model / Serial</div><div class="v">${escHtml(d.model_name || '-')} · ${escHtml(d.serial_number || '-')}</div></div><div class="row"><div class="k">SSID</div><div class="v">${escHtml(ssids.join(' · ') || '-')}</div></div><div style="text-align:center;margin-top:14px"><img alt="QR label modem" width="220" height="220" src="/api/devices/${encodeURIComponent(el.dataset.id)}/label-qr.svg"></div><div class="row">${escHtml(d.id || '')}</div></div><script>window.print()<\/script>`);
    w.document.close();
  },

  'set-detail-tab': async (el) => {
    state.tab = el.dataset.tab || 'summary';
    await refresh({ skeleton: true });
  },

  'toggle-detail-section': (el) => {
    const section = el.dataset.section;
    if (!section) return;

    const currentlyExpanded = state.detailSections[section] === true;
    const expanded = !currentlyExpanded;
    state.detailSections[section] = expanded;

    el.setAttribute('aria-expanded', String(expanded));
    const body = document.getElementById(`detail-section-${section}`);
    if (body) body.hidden = !expanded;
    const chevron = el.querySelector('.detail-section-chevron');
    if (chevron) chevron.classList.toggle('open', expanded);
  },

  'edit-param': async (el) => {
    const id = el.dataset.id;
    const path = el.dataset.path;
    const currentValue = el.dataset.value || '';
    const sensitive = /pass(word|phrase)?/i.test(path);
    // Label manusiawi dulu; path teknis hanya di baris kecil sesudahnya.
    const leaf = path.split('.').pop() || path;
    const humanLeaf = plainServerText(leaf);
    const newValue = prompt(
      sensitive
        ? t('Masukkan nilai baru untuk {label} (kosong = batal):', { label: humanLeaf })
        : t('Edit {label}:\n({path})', { label: humanLeaf, path }),
      sensitive ? '' : currentValue,
    );
    if (newValue === null || newValue === currentValue) return;
    if (sensitive && (!newValue || /^•+$/.test(newValue))) return;

    const result = await api(`/api/devices/${encodeURIComponent(id)}/params`, {
      method: 'POST',
      body: JSON.stringify({
        params: [{ name: path, value: newValue }],
        summon: true,
      }),
    });

    if (result.ok) {
      toast(t('Parameter dikirim: {summon}', { summon: result.summon || 'OK' }));
      refreshIfDetail(3500);
    } else {
      toast(result.error || t('Gagal mengirim parameter'), 'error');
    }
  },

  'save-device-cr': async (el) => {
    const id = el.dataset.id;
    const result = await api(`/api/devices/${encodeURIComponent(id)}/cr-creds`, {
      method: 'POST',
      body: JSON.stringify({
        username: ($('#d_cr_user')?.value || '').trim(),
        password: ($('#d_cr_pass')?.value || '').trim(),
        push_to_modem: Boolean($('#d_cr_push')?.checked),
      }),
    });

    toast(result.ok ? (result.message || t('Kredensial disimpan')) : (result.error || t('Gagal menyimpan')), result.ok ? 'info' : 'error');
    if (result.ok) await refresh();
  },

  'toggle-panel': (el) => {
    const panel = document.getElementById(el.dataset.target);
    if (panel) panel.hidden = !panel.hidden;
  },

  'apply-wan-preset': (el) => {
    const preset = el.dataset.preset;
    const bindBoxes = document.querySelectorAll('.aw-bind');
    bindBoxes.forEach((checkbox) => { checkbox.checked = false; });

    const setValue = (selector, value) => {
      const input = $(selector);
      if (input) input.value = value;
    };

    if (preset === 'pppoe') {
      setValue('#aw_slot_type', 'WANPPPConnection');
      setValue('#aw_mode', 'IP_Routed');
      setValue('#aw_svc', 'INTERNET');
      setValue('#aw_dhcp', 'true');
      bindBoxes.forEach((checkbox) => {
        if (checkbox.value.includes('LANEthernetInterfaceConfig.') || checkbox.value.endsWith('WLANConfiguration.1')) {
          checkbox.checked = true;
        }
      });
    } else if (preset === 'fh') {
      setValue('#aw_slot_type', 'WANPPPConnection');
      setValue('#aw_mode', 'PPPoE_Routed');
      setValue('#aw_svc', 'TR069,INTERNET');
      setValue('#aw_dhcp', 'true');
      bindBoxes.forEach((checkbox) => {
        if (
          checkbox.value.endsWith('LANEthernetInterfaceConfig.1')
          || checkbox.value.endsWith('WLANConfiguration.1')
          || checkbox.value.endsWith('WLANConfiguration.5')
        ) {
          checkbox.checked = true;
        }
      });
    } else if (preset === 'bridge_ppp') {
      setValue('#aw_slot_type', 'WANPPPConnection');
      setValue('#aw_mode', 'PPPoE_Bridged');
      setValue('#aw_svc', 'INTERNET');
      setValue('#aw_dhcp', 'false');
    } else if (preset === 'bridge_ip') {
      setValue('#aw_slot_type', 'WANIPConnection');
      setValue('#aw_mode', 'IP_Bridged');
      setValue('#aw_svc', 'INTERNET');
      setValue('#aw_dhcp', 'false');
    }

    toast(t('Form WAN terisi dari template. Periksa, lalu klik Kirim Add WAN & Summon untuk mengirim ke modem.'));
  },

  'submit-add-wan': async (el) => {
    const id = el.dataset.id;
    const binds = [...document.querySelectorAll('.aw-bind:checked')]
      .map((checkbox) => checkbox.value)
      .join(',');
    const dhcpValue = $('#aw_dhcp')?.value || '';

    const result = await api(`/api/devices/${encodeURIComponent(id)}/add-wan`, {
      method: 'POST',
      body: JSON.stringify({
        slot_type: $('#aw_slot_type').value,
        wan_conn_dev: parseInt($('#aw_wcd').value || '1', 10),
        slot_index: parseInt($('#aw_idx').value || '1', 10),
        create_new_object: $('#aw_create').checked,
        conn_mode: $('#aw_mode').value,
        service_list: $('#aw_svc').value,
        vlan_id: $('#aw_vlan').value,
        pppoe_user: $('#aw_user').value,
        pppoe_pass: $('#aw_pass').value,
        bind_interfaces: binds,
        is_f670l: $('#aw_f670l').checked,
        dhcp_enable: dhcpValue === '' ? null : dhcpValue === 'true',
      }),
    });

    toast(result.ok
      ? t('Add WAN diantrekan ({count} parameter): {summon}', { count: result.params_count, summon: result.summon || 'OK' })
      : (result.error || t('Gagal menambah WAN')), result.ok ? 'info' : 'error');
  },

  'open-add-port-mapping': () => {
    const panel = $('#addPortForwardBox');
    if (!panel) return;
    const setValue = (selector, value) => {
      const field = $(selector);
      if (field) field.value = value;
    };
    setValue('#pf_edit_object', '');
    setValue('#pf_name', '');
    setValue('#pf_proto', 'TCP');
    setValue('#pf_client', '');
    setValue('#pf_ext', '');
    setValue('#pf_ext_end', '');
    setValue('#pf_int', '');
    setValue('#pf_int_end', '');
    setValue('#pf_remote', '');
    const enabledBox = $('#pf_enabled');
    if (enabledBox) enabledBox.checked = true;
    const title = $('#pf_panel_title');
    if (title) title.textContent = t('Tambah aturan port forwarding');
    const btn = $('#pf_submit_btn');
    if (btn) btn.textContent = t('Kirim Add Port Forwarding & Summon');
    panel.hidden = false;
    panel.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  },

  'edit-port-mapping': (el) => {
    const panel = $('#addPortForwardBox');
    if (!panel) return;
    const setValue = (selector, value) => {
      const field = $(selector);
      if (field) field.value = value;
    };
    const data = el.dataset;
    setValue('#pf_edit_object', data.object || '');
    setValue('#pf_wan', data.wan || '');
    setValue('#pf_name', data.name || '');
    setValue('#pf_proto', data.proto || 'TCP');
    setValue('#pf_client', data.client || '');
    setValue('#pf_ext', data.ext || '');
    setValue('#pf_ext_end', data.extEnd || '');
    setValue('#pf_int', data.int || '');
    setValue('#pf_int_end', data.intEnd || '');
    setValue('#pf_remote', data.remote || '');
    const enabledBox = $('#pf_enabled');
    if (enabledBox) enabledBox.checked = data.enabled !== '0';
    const title = $('#pf_panel_title');
    if (title) title.textContent = t('Edit aturan port forwarding: {name}', { name: data.name || data.object || '' });
    const btn = $('#pf_submit_btn');
    if (btn) btn.textContent = t('Simpan Perubahan & Summon');
    panel.hidden = false;
    panel.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
  },

  'delete-port-mapping': async (el) => {
    const id = el.dataset.id;
    const objectName = el.dataset.object || '';
    const label = el.dataset.label || objectName;
    if (!await confirmDialog({ title: t('Hapus aturan port forwarding?'), message: t('Aturan "{label}" akan dihapus dari modem.', { label }), confirmLabel: t('Yakin hapus') })) return;

    const result = await api(`/api/devices/${encodeURIComponent(id)}/delete-object`, {
      method: 'POST',
      body: JSON.stringify({ object_name: objectName }),
    });

    if (result.ok) {
      toast(t('Hapus Port Forwarding dikirim: {summon}', { summon: result.summon || 'OK' }));
      refreshIfDetail(6000);
      refreshIfDetail(14000);
    } else {
      toast(result.error || t('Gagal menghapus port forwarding'), 'error');
    }
  },

  'submit-add-port-mapping': async (el) => {
    const id = el.dataset.id;
    const editObject = ($('#pf_edit_object')?.value || '').trim();
    const extPort = parseInt($('#pf_ext')?.value || '', 10);
    const intPort = parseInt($('#pf_int')?.value || '', 10);
    const client = ($('#pf_client')?.value || '').trim();
    const extEndRaw = ($('#pf_ext_end')?.value || '').trim();
    const intEndRaw = ($('#pf_int_end')?.value || '').trim();

    if (!client) {
      toast(t('Isi IP tujuan internal terlebih dahulu'), 'error');
      $('#pf_client')?.focus();
      return;
    }
    if (!Number.isFinite(extPort) || extPort < 1 || extPort > 65535
      || !Number.isFinite(intPort) || intPort < 1 || intPort > 65535) {
      toast(t('Port eksternal dan internal harus 1–65535'), 'error');
      return;
    }

    const payload = {
      wan_base: $('#pf_wan')?.value || '',
      object_path: editObject || null,
      description: ($('#pf_name')?.value || '').trim(),
      protocol: $('#pf_proto')?.value || 'TCP',
      external_port: extPort,
      internal_port: intPort,
      internal_client: client,
      external_port_end: extEndRaw ? parseInt(extEndRaw, 10) : null,
      internal_port_end: intEndRaw ? parseInt(intEndRaw, 10) : null,
      remote_host: ($('#pf_remote')?.value || '').trim(),
      enabled: Boolean($('#pf_enabled')?.checked),
    };

    const endpoint = editObject ? 'update-port-mapping' : 'add-port-mapping';
    const result = await api(`/api/devices/${encodeURIComponent(id)}/${endpoint}`, {
      method: 'POST',
      body: JSON.stringify(payload),
    });

    if (result.ok) {
      toast(t('{action} Port Forwarding diantrekan ({count} parameter): {summon}', { action: editObject ? t('Update') : t('Add'), count: result.params_count, summon: result.summon || 'OK' }));
      const panel = $('#addPortForwardBox');
      if (panel) panel.hidden = true;
      refreshIfDetail(6000);
      refreshIfDetail(14000);
    } else {
      toast(result.error || (editObject ? t('Gagal mengubah port forwarding') : t('Gagal menambah port forwarding')), 'error');
    }
  },

  'delete-wan': async (el) => {
    const id = el.dataset.id;
    const objectName = el.dataset.object;
    if (!await confirmDialog({ title: t('Hapus slot WAN ini?'), message: objectName, confirmLabel: t('Yakin hapus') })) return;

    const result = await api(`/api/devices/${encodeURIComponent(id)}/delete-object`, {
      method: 'POST',
      body: JSON.stringify({ object_name: objectName }),
    });

    if (result.ok) {
      toast(t('DeleteObject dikirim: {summon}', { summon: result.summon || 'OK' }));
      refreshIfDetail(3500);
    } else {
      toast(result.error || t('Gagal menghapus WAN'), 'error');
    }
  },

  'edit-wlan': (el) => {
    const slot = el.dataset.slot || '';
    const secured = el.dataset.sec && el.dataset.sec !== 'None' && el.dataset.sec !== 'Basic';
    const keepExisting = secured || el.dataset.hasPass === '1';
    openQuickWlanForm({
      title: t('Edit WiFi WLAN {slot}', { slot }),
      slot,
      enabled: el.dataset.enabled === '1',
      ssid: el.dataset.ssid || '',
      sec: el.dataset.sec || $('#qw_sec')?.dataset.defaultSec || 'WPAand11i',
      keepExisting,
      inheritSsid1: false,
      passHint: keepExisting
        ? t('Password sekarang ••••••. Kosongkan bila tetap, isi 8-63 karakter bila ingin ganti.')
        : t('SSID ini terbuka/tanpa password. Isi password bila ingin mengunci.'),
    });
  },

  'fill-hotspot-preset': (el) => {
    const slotSel = $('#qw_slot');
    if (slotSel && ![...slotSel.options].some((o) => o.value === '2')) {
      toast(t('Slot WLAN 2 tidak terbaca di modem ini; pilih slot yang tersedia'), 'error');
      return;
    }
    const inheritSsid1 = el.dataset.inheritSsid1 === '1';
    openQuickWlanForm({
      title: t('Pengaturan cepat SSID / hotspot'),
      slot: '2',
      enabled: true,
      // Nama awal dari usulan SSID 1 (mis. Nama-HOTSPOT), bukan kosong.
      ssid: el.dataset.suggestedSsid || $('#qw_ssid')?.dataset.suggestedSsid || 'HOTSPOT',
      // Ikut keamanan SSID 1 (data-default-sec), bukan terbuka/None.
      sec: $('#qw_sec')?.dataset.defaultSec || 'WPAand11i',
      keepExisting: false,
      inheritSsid1,
      hotspotHints: true,
      passHint: inheritSsid1
        ? t('Password •••••• sama dengan SSID 1. Kosongkan bila tetap, isi hanya bila ingin password berbeda.')
        : t('Isi password hotspot 8-63 karakter.'),
    });
    toast(t('Form preset hotspot terisi. Periksa, lalu klik Terapkan & Summon untuk mengirim ke modem.'));
  },

  'qw-take-ssid1': (el) => {
    const sec = $('#qw_sec');
    if (sec && el.dataset.sec) sec.value = el.dataset.sec;
    const pass = $('#qw_pass');
    if (pass) { pass.value = ''; pass.dataset.inheritSsid1 = '1'; pass.dataset.keepExisting = '0'; pass.placeholder = '••••••'; }
    const hint = $('#qw_pass_hint');
    if (hint) hint.textContent = t('Password •••••• sama dengan SSID 1. Kosongkan bila tetap, isi hanya bila ingin password berbeda.');
    toast(t('Form terisi keamanan dan password SSID 1. Belum terkirim; klik Terapkan & Summon untuk mengirim.'));
  },

  'qw-forward-ssid1': (el) => {
    const slotSel = $('#qw_slot');
    if (slotSel?.value === '1') {
      const other = [...slotSel.options].find((o) => o.value !== '1');
      if (!other) { toast(t('Hanya ada satu slot WLAN terbaca, tidak ada slot tujuan untuk meneruskan SSID 1'), 'error'); return; }
      slotSel.value = other.value;
    }
    const sec = $('#qw_sec');
    if (sec && el.dataset.sec) sec.value = el.dataset.sec;
    const ssid = $('#qw_ssid');
    if (ssid && el.dataset.ssid) ssid.value = el.dataset.ssid;
    const pass = $('#qw_pass');
    if (pass) { pass.value = ''; pass.dataset.inheritSsid1 = '1'; pass.dataset.keepExisting = '0'; pass.placeholder = '••••••'; }
    const hint = $('#qw_pass_hint');
    if (hint) hint.textContent = t('Password •••••• sama dengan SSID 1. Kosongkan bila tetap, isi hanya bila ingin password berbeda.');
    const en = $('#qw_en');
    if (en) en.value = 'true';
    toast(t('Form slot {slot} terisi dari SSID 1. Belum terkirim; klik Terapkan & Summon untuk mengirim.', { slot: slotSel?.value || '-' }));
  },

  'submit-quick-wlan': async (el) => {
    const id = el.dataset.id;
    const slot = parseInt($('#qw_slot')?.value || '2', 10);
    const enable = $('#qw_en')?.value || 'true';
    const ssid = ($('#qw_ssid')?.value || '').trim();
    const security = $('#qw_sec')?.value || 'WPAand11i';
    const rawTypedPass = $('#qw_pass')?.value || '';
    // •••••• adalah tampilan tersamar, tidak pernah dikirim ke modem.
    const typedPass = /^•+$/.test(rawTypedPass) ? '' : rawTypedPass;
    const keepExisting = $('#qw_pass')?.dataset.keepExisting === '1';
    const password = typedPass || ($('#qw_pass')?.dataset.inheritSsid1 === '1' ? getSecret('__qw_ssid1_pass') : '');
    const slotOption = $('#qw_slot')?.selectedOptions?.[0];
    if (!slotOption) { toast(t('Slot WLAN belum terbaca; refresh perangkat dulu'), 'error'); return; }
    if (!ssid || new TextEncoder().encode(ssid).length > 32) { toast(t('SSID wajib 1-32 byte'), 'error'); return; }
    // Edit slot berpassword + kolom kosong = password lama tetap
    // (password '' ke backend berarti tidak mengubah password).
    if (security !== 'None' && security !== 'Basic' && !keepExisting
      && (password.length < 8 || password.length > 63)) {
      toast(t('Password WPA wajib 8-63 karakter'), 'error'); return;
    }
    if (typedPass && security !== 'None' && security !== 'Basic'
      && (typedPass.length < 8 || typedPass.length > 63)) {
      toast(t('Password WPA wajib 8-63 karakter'), 'error'); return;
    }
    if (!keepExisting && slotOption.dataset.enabled === '1'
      && (slotOption.dataset.currentSsid || '') !== ssid
      && !await confirmDialog({ title: t('Ganti nama WiFi aktif?'), message: t('WLAN {slot} sekarang SSID "{current}" dan Aktif. Ganti menjadi "{next}"?', {
        slot, current: slotOption.dataset.currentSsid || '-', next: ssid,
      }), confirmLabel: t('Ya, ganti') })) return;
    const result = await api(`/api/devices/${encodeURIComponent(id)}/wifi`, {
      method: 'POST',
      body: JSON.stringify({
        wlan_index: slot,
        enable: enable === 'true',
        ssid,
        security_mode: security,
        password: security !== 'None' && security !== 'Basic' ? password : '',
      }),
    });

    if (result.ok) {
      toast(t('WLAN {slot} diantrekan: {summon}', { slot, summon: result.summon || 'OK' }));
      const panel = $('#quickWlanBox');
      if (panel) panel.hidden = true;
      setTimeout(() => refreshDevice(id), 3500);
    } else {
      toast(result.error || t('Gagal mengubah WLAN'), 'error');
    }
  },

  'submit-quick-user': async (el) => {
    const id = el.dataset.id;
    const vendor = el.dataset.vendor;
    const role = $('#u_role').value;
    const username = ($('#u_name').value || '').trim();
    const password = $('#u_pass').value || '';

    if (!username && !password) {
      toast(t('Isi username atau password baru terlebih dahulu'));
      return;
    }

    const detected = state.detectedUserPaths || [];
    const pickPath = (candidates) => candidates.find((candidate) => detected.includes(candidate));
    const updates = [];

    if (role === 'wan') {
      const userCandidates = [
        'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserName',
      ];
      const passCandidates = [
        'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.WanUserPassword',
      ];
      if (username) updates.push({ name: pickPath(userCandidates), value: username });
      if (password) updates.push({ name: pickPath(passCandidates), value: password });
    } else if (role === 'super') {
      const userCandidates = vendor === 'huawei'
        ? ['InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName']
        : vendor === 'fiberhome'
          ? ['InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperUsername']
          : [
              'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminName',
              'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.UserName',
              'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.UserName',
              'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Username',
              'InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Username',
              'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName',
              'InternetGatewayDevice.X_CU_Function.Web.AdminName',
              'InternetGatewayDevice.User.1.Username',
            ];
      const passCandidates = vendor === 'huawei'
        ? ['InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password']
        : vendor === 'fiberhome'
          ? ['InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebSuperPassword']
          : [
              'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.AdminPassword',
              'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.2.Password',
              'InternetGatewayDevice.DeviceInfo.X_CT-COM_TeleComAccount.Password',
              'InternetGatewayDevice.DeviceInfo.X_CMCC_TeleComAccount.Password',
              'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword',
              'InternetGatewayDevice.X_CU_Function.Web.AdminPassword',
              'InternetGatewayDevice.User.1.Password',
            ];

      if (username) updates.push({ name: pickPath(userCandidates), value: username });
      if (password) updates.push({ name: pickPath(passCandidates), value: password });
    } else {
      const userCandidates = vendor === 'huawei'
        ? ['InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName']
        : vendor === 'fiberhome'
          ? ['InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebUsername']
          : [
              'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserName',
              'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.UserName',
              'InternetGatewayDevice.X_CT-COM_UserInfo.UserName',
              'InternetGatewayDevice.X_CU_Function.Web.UserName',
              'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserName',
              'InternetGatewayDevice.User.2.Username',
            ];
      const passCandidates = vendor === 'huawei'
        ? ['InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password']
        : vendor === 'fiberhome'
          ? ['InternetGatewayDevice.DeviceInfo.X_FH_Account.X_FH_WebUserInfo.WebPassword']
          : [
              'InternetGatewayDevice.X_TDTC_UserInterface.X_TDTC_WebUserInfo.UserPassword',
              'InternetGatewayDevice.UserInterface.X_HW_WebUserInfo.1.Password',
              'InternetGatewayDevice.X_CU_Function.Web.UserPassword',
              'InternetGatewayDevice.UserInterface.X_ZTE-COM_WebUserInfo.UserPassword',
              'InternetGatewayDevice.User.2.Password',
            ];

      if (username) updates.push({ name: pickPath(userCandidates), value: username });
      if (password) updates.push({ name: pickPath(passCandidates), value: password });
    }

    if (updates.length === 0 || updates.some((u) => !u.name)) {
      toast(t('Path akun untuk role ini belum terbaca; refresh perangkat dulu'), 'error');
      return;
    }
    const result = await api(`/api/devices/${encodeURIComponent(id)}/params`, {
      method: 'POST',
      body: JSON.stringify({ params: updates, summon: true }),
    });

    if (result.ok) {
      toast(t('Login web GUI ONT dikirim ({count} parameter): {summon}', { count: updates.length, summon: result.summon || 'OK' }));
      refreshIfDetail(3500);
    } else {
      toast(result.error || t('Gagal mengubah akun'), 'error');
    }
  },

  'run-ping': async (el) => {
    const id = el.dataset.id;
    const host = ($('#pg_host').value || '8.8.8.8').trim();
    const count = parseInt($('#pg_cnt').value || '4', 10);
    toast(t('Menjalankan ping ke {host} dari ONT...', { host }));

    const result = await api(`/api/devices/${encodeURIComponent(id)}/ping`, {
      method: 'POST',
      body: JSON.stringify({ host, count }),
    });

    if (result.ok) {
      toast(t('Ping dikirim ({summon}). Menunggu hasil diagnostik...', { summon: result.summon || 'OK' }));
      watchPingDiagnostics(id);
    } else {
      toast(result.error || t('Ping gagal'), 'error');
    }
  },

  'add-tag': (el) => addTag(el.dataset.id),

  'remove-tag': async (el) => {
    const id = el.dataset.id;
    const tag = el.dataset.tag;
    const result = await api(`/api/devices/${encodeURIComponent(id)}/tags/${encodeURIComponent(tag)}`, {
      method: 'DELETE',
    });
    toast(result.ok ? t('Tag dihapus') : (result.error || t('Gagal menghapus tag')), result.ok ? 'info' : 'error');
    if (result.ok) await refresh();
  },

  'refresh-device': async (el) => {
    await refreshDevice(el.dataset.id);
  },

  'full-scan-device': async (el) => {
    const id = el.dataset.id;
    toast(t('Memulai full scan root parameter ONU...'));
    const result = await api(`/api/devices/${encodeURIComponent(id)}/full-scan`, { method: 'POST' });
    if (result.ok) {
      toast(t('Full scan ({root}) diantrekan: {summon}', { root: result.root, summon: result.summon || 'OK' }));
      refreshIfDetail(5000);
    } else {
      toast(result.error || t('Full scan gagal'), 'error');
    }
  },

  'push-firmware': async (el) => {
    const id = el.dataset.id;
    const url = prompt(t('Masukkan URL HTTP file firmware (.bin / .img):'), 'http://192.168.8.8:7557/files/');
    if (!url) return;

    const result = await api(`/api/devices/${encodeURIComponent(id)}/download`, {
      method: 'POST',
      body: JSON.stringify({ url }),
    });

    toast(result.ok
      ? t('Push firmware dikirim: {summon}', { summon: result.summon || 'OK' })
      : (result.error || t('Push firmware gagal')), result.ok ? 'info' : 'error');
  },

  'reboot-device': async (el) => {
    const id = el.dataset.id;
    if (!await confirmDialog({ title: t('Reboot modem ini?'), message: t('Modem akan mati sebentar lalu menyala lagi; internet pelanggan terputus sesaat.'), confirmLabel: t('Ya, reboot') })) return;

    const result = await api(`/api/devices/${encodeURIComponent(id)}/reboot`, { method: 'POST' });
    toast(result.ok
      ? t('Reboot diantrekan: {summon}', { summon: result.summon || 'OK' })
      : (result.error || t('Reboot gagal')), result.ok ? 'info' : 'error');
  },

  'factory-reset-device': async (el) => {
    const id = el.dataset.id;
    if (!await confirmDialog({ title: t('Reset pabrik modem?'), message: t('PERINGATAN: factory reset akan menghapus semua pengaturan modem. Lanjutkan?'), confirmLabel: t('Ya, reset pabrik') })) return;

    const result = await api(`/api/devices/${encodeURIComponent(id)}/factory-reset`, { method: 'POST' });
    toast(result.ok
      ? t('Factory reset dikirim: {summon}', { summon: result.summon || 'OK' })
      : (result.error || t('Factory reset gagal')), result.ok ? 'info' : 'error');
  },

  'toggle-secret': (el) => {
    if (state.role !== 'admin') { toast(t('Hanya admin yang dapat melihat nilai ini'), 'error'); return; }
    const path = el.dataset.path || '';
    const span = document.querySelector(`[data-secret-for="${CSS.escape(path)}"]`);
    if (!span) return;
    const shown = el.getAttribute('aria-pressed') === 'true';
    const secret = getSecret(path);
    if (!shown && !secret) {
      toast(t('Password belum terbaca dari modem; refresh perangkat dulu'), 'error');
      return;
    }
    span.textContent = shown ? '••••••' : secret;
    el.setAttribute('aria-pressed', String(!shown));
    el.textContent = shown ? t('Lihat') : t('Sembunyikan');
  },

  'filter-params': (el) => {
    state.paramFilter = el.value;
    state.paramPage = 1;
    refreshParamPageDom();
  },

  'param-page': (el) => {
    const dir = parseInt(el.dataset.dir || '0', 10);
    if (!dir) return;
    state.paramPage = Math.max(1, state.paramPage + dir);
    refreshParamPageDom();
  },
};
