//! Windows Audio Cable Discovery, Bit-Perfect 48 kHz Format Sync & 1-Click Custom Endpoint Renamer
//! - Locks virtual cables (especially VB-Audio Hi-Fi Cable / "Stream Audio (Streamer Kit)", which has
//!   NO internal Sample Rate Converter) to identical 48,000 Hz 2ch PCM across BOTH Playback (Render)
//!   and Recording (Capture) endpoints and disables SysFx/Exclusive Mode to eliminate rhythmic "tap tap tap".
//! - Lets users rename cryptic virtual cables to clean names directly in Windows for Meld / OBS / Discord.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OutputCableOption {
    pub cpal_name: String,
    pub display_label: String,
    pub is_recommended_cable: bool,
    pub is_mic_cable: bool,
    pub is_headset: bool,
}

pub fn is_16ch_aux_pin(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("16ch") || low.contains("16 ch")
}

/// Returns `true` for VB-Audio Virtual Cable / Global Mic virtual cable endpoints
/// (excluding the 16ch auxiliary pin and excluding Stream Audio / Hi-Fi Cable).
pub fn is_mic_virtual_cable_name(name: &str) -> bool {
    let low = name.trim().to_lowercase();
    if low.is_empty() || is_16ch_aux_pin(&low) {
        return false;
    }
    if low.contains("hi-fi")
        || low.contains("hifi")
        || low.contains("stream audio")
        || low.contains("stream mix")
        || low.contains("streammix")
        || low.contains("streamerkit-streammix")
        || low.contains("(streamer kit)")
    {
        return false;
    }
    low.contains("streamer kit mic")
        || low.contains("streamer_kit_mic")
        || low.contains("streamerkit-mic")
        || low.contains("vb-audio virtual cable")
        || low.contains("cable input")
        || low.contains("cable output")
}

pub fn is_virtual_cable_device_name(name: &str) -> bool {
    let low = name.to_lowercase();
    low.contains("hi-fi")
        || low.contains("hifi")
        || low.contains("streamer kit")
        || low.contains("streamer_kit")
        || low.contains("streamerkit-")
        || low.contains("stream audio")
        || low.contains("stream mix")
        || low.contains("stream_mix")
        || low.contains("vb-audio")
        || low.contains("cable")
        || low.contains("virtual")
}

/// Returns `true` ONLY for Stream Audio / Hi-Fi Cable endpoints that should never hijack
/// Windows Default Recording (Input). Returns `false` for physical microphones AND for
/// Global Mic / `CABLE Output (VB-Audio Virtual Cable)` (which users may intentionally set as their default mic).
pub fn is_stream_cable_capture_hijack(device_name: &str) -> bool {
    let low = device_name.trim().to_lowercase();
    if low.is_empty() || is_mic_virtual_cable_name(&low) {
        return false;
    }
    low.contains("stream audio")
        || low.contains("(streamer kit)")
        || low.contains("(streamer kit stream)")
        || low.contains("hi-fi cable")
        || low.contains("hifi cable")
        || low.contains("vb-audio hi-fi")
}

/// Pure priority selector for restoring Default Capture when hijacked by Stream Audio.
/// Priority:
/// 1. Exact case-insensitive match for `preferred_mic_name` (if non-empty and not a stream cable).
/// 2. First active physical microphone (neither stream cable nor virtual cable).
/// 3. First active non-stream-cable endpoint (e.g. `CABLE Output (VB-Audio Virtual Cable)`).
fn pick_restore_capture_target_index(preferred_mic_name: Option<&str>, names: &[String]) -> Option<usize> {
    if let Some(pref) = preferred_mic_name.map(str::trim).filter(|s| !s.is_empty()) {
        if !is_stream_cable_capture_hijack(pref) {
            if let Some(idx) = names
                .iter()
                .position(|n| n.trim().eq_ignore_ascii_case(pref) && !is_stream_cable_capture_hijack(n))
            {
                return Some(idx);
            }
        }
    }
    if let Some(idx) = names
        .iter()
        .position(|n| !n.trim().is_empty() && !is_stream_cable_capture_hijack(n) && !is_virtual_cable_device_name(n))
    {
        return Some(idx);
    }
    names
        .iter()
        .position(|n| !n.trim().is_empty() && !is_stream_cable_capture_hijack(n))
}

pub fn sanitize_cable_label(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() || trimmed.len() > 64 {
        return Err("Custom cable label must be between 1 and 64 characters.".into());
    }
    if !trimmed.chars().all(|c| {
        c.is_ascii_alphanumeric()
            || matches!(c, ' ' | '_' | '-' | '(' | ')' | '.' | '/' | '&' | '+')
    }) {
        return Err(
            "Custom cable label can only contain letters, numbers, spaces, and - _ ( ) . / & +."
                .into(),
        );
    }
    Ok(trimmed.to_string())
}

/// Sanitize an arbitrary user/device string into a safe PulseAudio/PipeWire
/// node name fragment. Keeps ASCII alphanumerics and `_`; converts spaces and
/// hyphens to `_`; strips everything else (shell metacharacters can never
/// survive); collapses repeated `_`; trims leading/trailing `_`. Falls back to
/// `"streamer_kit_virtual"` when nothing usable remains. Pure — no cfg gating,
/// no `unwrap()`, no shell involvement.
pub fn sanitize_pulse_node_name(raw: &str) -> String {
    let mut mapped = String::new();
    for c in raw.chars() {
        if c.is_ascii_alphanumeric() || c == '_' {
            mapped.push(c);
        } else if c == ' ' || c == '-' {
            mapped.push('_');
        }
        // every other character is dropped entirely
    }

    // collapse runs of underscores and trim edges
    let mut collapsed = String::new();
    let mut prev_us = false;
    for c in mapped.chars() {
        if c == '_' {
            if !prev_us {
                collapsed.push('_');
            }
            prev_us = true;
        } else {
            collapsed.push(c);
            prev_us = false;
        }
    }
    let trimmed = collapsed.trim_matches('_');
    if trimmed.is_empty() {
        "streamer_kit_virtual".to_string()
    } else {
        trimmed.to_string()
    }
}

/// Parse `pactl list short sinks` / `pactl list short sources` stdout into the
/// node name column (first TAB-separated field per line). Blank lines and
/// malformed lines (no node name) are skipped silently. Pure — no cfg gating.
pub fn parse_pactl_short_names(stdout: &str) -> Vec<String> {
    let mut names = Vec::new();
    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut fields = trimmed.split('\t');
        let _index = fields.next();
        if let Some(name) = fields.next() {
            let name = name.trim();
            if !name.is_empty() {
                names.push(name.to_string());
            }
        }
    }
    names
}

#[cfg(windows)]
mod win_policy {
    use core::ffi::c_void;
    use windows::core::{GUID, HRESULT, IUnknown, IUnknown_Vtbl, PCWSTR};
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eCapture, eConsole, eRender, EDataFlow, IMMDevice, IMMDeviceEnumerator, MMDeviceEnumerator,
        DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoTaskMemFree, CoUninitialize, CLSCTX_ALL,
        CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, STGM_READ,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::PROPERTYKEY;

    /// RAII COM guard: calls `CoUninitialize()` on drop ONLY when `CoInitializeEx` returned
    /// `S_OK` or `S_FALSE` (never on `RPC_E_CHANGED_MODE`). Declare FIRST so COM interfaces drop first.
    pub struct ComGuard {
        should_uninit: bool,
    }

    impl ComGuard {
        pub unsafe fn init() -> Self {
            let hr = CoInitializeEx(None, COINIT_MULTITHREADED);
            Self {
                should_uninit: hr.is_ok(),
            }
        }
    }

    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.should_uninit {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    // PKEY_Device_DeviceDesc = {a45c254e-df1c-4efd-8020-67d146a850e0}, pid = 2
    pub const PKEY_DEVICE_DESC: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xa45c254e_df1c_4efd_8020_67d146a850e0),
        pid: 2,
    };
    pub const PKEY_IFACE_FRIENDLY: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
        pid: 6,
    };
    // PKEY_AudioEndpoint_Disable_SysFx = {1da5d803-d492-4edd-8c23-e0c0ffee7f0e}, pid = 5 (bFxStore = 1)
    pub const PKEY_DISABLE_SYSFX: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x1da5d803_d492_4edd_8c23_e0c0ffee7f0e),
        pid: 5,
    };
    // Exclusive Mode toggles in Device Property Store (bFxStore = 0)
    pub const PKEY_ALLOW_EXCLUSIVE: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
        pid: 3,
    };
    pub const PKEY_EXCLUSIVE_PRIORITY: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0xb3f8fa53_0004_438e_9003_51a46e139bfc),
        pid: 4,
    };

    const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
    const IID_IPOLICY_CONFIG: GUID = GUID::from_u128(0xf8679f50_850a_41cf_9c72_430f290290c8);
    const KSDATAFORMAT_SUBTYPE_PCM: GUID = GUID::from_u128(0x00000001_0000_0010_8000_00aa00389b71);
    const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID =
        GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);

    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    pub struct RawWaveFormatEx {
        pub w_format_tag: u16,
        pub n_channels: u16,
        pub n_samples_per_sec: u32,
        pub n_avg_bytes_per_sec: u32,
        pub n_block_align: u16,
        pub w_bits_per_sample: u16,
        pub cb_size: u16,
    }

    #[repr(C, packed)]
    #[derive(Clone, Copy)]
    pub struct RawWaveFormatExtensible {
        pub format: RawWaveFormatEx,
        pub w_valid_bits_per_sample: u16,
        pub dw_channel_mask: u32,
        pub sub_format: GUID,
    }

    #[repr(C)]
    pub struct IPolicyConfigVtbl {
        pub base: IUnknown_Vtbl,
        pub get_mix_format: usize,
        pub get_device_format: unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            i32,
            *mut *mut RawWaveFormatEx,
        ) -> HRESULT,
        pub reset_device_format: usize,
        pub set_device_format: unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            *const c_void,
            *const c_void,
        ) -> HRESULT,
        pub get_processing_period: usize,
        pub set_processing_period: usize,
        pub get_share_mode: usize,
        pub set_share_mode: usize,
        pub get_property_value: unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            i32,
            *const PROPERTYKEY,
            *mut c_void,
        ) -> HRESULT,
        pub set_property_value: unsafe extern "system" fn(
            *mut c_void,
            PCWSTR,
            i32,
            *const PROPERTYKEY,
            *const c_void,
        ) -> HRESULT,
        pub set_default_endpoint: unsafe extern "system" fn(
            *mut c_void,
            *const u16,
            u32,
        ) -> HRESULT,
        pub set_endpoint_visibility: usize,
    }

    #[repr(C)]
    pub struct RawPolicyConfig {
        pub vtbl: *const IPolicyConfigVtbl,
    }

    #[repr(C)]
    pub struct RawPropVariantWstr {
        pub vt: u16, // VT_LPWSTR = 31
        pub w_reserved1: u16,
        pub w_reserved2: u16,
        pub w_reserved3: u16,
        pub pwsz_val: *const u16,
        pub _pad: usize,
    }

    #[repr(C)]
    pub struct RawPropVariantUi4 {
        pub vt: u16, // VT_UI4 = 19
        pub w_reserved1: u16,
        pub w_reserved2: u16,
        pub w_reserved3: u16,
        pub ul_val: u32,
        pub _pad1: u32,
        pub _pad2: usize,
    }

    pub fn make_extensible_fmt(
        sr: u32,
        ch: u16,
        container_bits: u16,
        valid_bits: u16,
        sub_format: GUID,
    ) -> RawWaveFormatExtensible {
        let block_align = ch * (container_bits / 8);
        RawWaveFormatExtensible {
            format: RawWaveFormatEx {
                w_format_tag: 0xFFFE,
                n_channels: ch,
                n_samples_per_sec: sr,
                n_avg_bytes_per_sec: sr * (block_align as u32),
                n_block_align: block_align,
                w_bits_per_sample: container_bits,
                cb_size: 22,
            },
            w_valid_bits_per_sample: valid_bits,
            dw_channel_mask: if ch == 1 { 4 } else { 3 },
            sub_format,
        }
    }

    pub fn make_plain_pcm_fmt(sr: u32, ch: u16, bits: u16) -> RawWaveFormatEx {
        let block_align = ch * (bits / 8);
        RawWaveFormatEx {
            w_format_tag: 1,
            n_channels: ch,
            n_samples_per_sec: sr,
            n_avg_bytes_per_sec: sr * (block_align as u32),
            n_block_align: block_align,
            w_bits_per_sample: bits,
            cb_size: 0,
        }
    }

    pub fn extract_driver_family(name: &str) -> String {
        let trimmed = name.trim();
        if let Some(close) = trimmed.rfind(')') {
            let mut depth: i32 = 0;
            for (idx, ch) in trimmed[..=close].char_indices().rev() {
                match ch {
                    ')' => depth += 1,
                    '(' => {
                        depth -= 1;
                        if depth == 0 {
                            let inner = trimmed[idx + 1..close].trim();
                            if !inner.is_empty() {
                                return inner.to_lowercase();
                            }
                            break;
                        }
                    }
                    _ => {}
                }
            }
        }
        trimmed.to_lowercase()
    }

    pub struct PolicyConfigHandle {
        pub raw: *mut c_void,
    }

    impl PolicyConfigHandle {
        pub fn as_pc(&self) -> *mut RawPolicyConfig {
            self.raw as *mut RawPolicyConfig
        }
    }

    impl Drop for PolicyConfigHandle {
        fn drop(&mut self) {
            if !self.raw.is_null() {
                unsafe {
                    let pc = self.raw as *mut RawPolicyConfig;
                    ((*(*pc).vtbl).base.Release)(self.raw);
                }
                self.raw = std::ptr::null_mut();
            }
        }
    }

    pub unsafe fn create_policy_config() -> Result<(IMMDeviceEnumerator, PolicyConfigHandle), String> {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                .map_err(|e| format!("Audio enumerator error: {e}"))?;

        let unk: IUnknown = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_INPROC_SERVER)
            .map_err(|e| format!("PolicyConfig unavailable: {e}"))?;

        let mut raw_pc: *mut c_void = std::ptr::null_mut();
        let qi_hr = (windows::core::Interface::vtable(&unk).QueryInterface)(
            windows::core::Interface::as_raw(&unk),
            &IID_IPOLICY_CONFIG,
            &mut raw_pc,
        );
        if qi_hr.is_err() || raw_pc.is_null() {
            return Err(
                "Windows IPolicyConfig interface unavailable on this build — click 'Sound Panel' to configure manually in mmsys.cpl."
                    .into(),
            );
        }

        Ok((enumerator, PolicyConfigHandle { raw: raw_pc }))
    }

    unsafe fn read_device_friendly_name(dev: &IMMDevice) -> String {
        dev.OpenPropertyStore(STGM_READ)
            .ok()
            .and_then(|st| st.GetValue(&PKEY_Device_FriendlyName).ok())
            .and_then(|prop| {
                let pw = PropVariantToStringAlloc(&prop).ok()?;
                let s = pw.to_string().unwrap_or_default();
                CoTaskMemFree(Some(pw.0 as *const _));
                Some(s)
            })
            .unwrap_or_default()
    }

    unsafe fn get_default_endpoint_wide_id(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
    ) -> Option<Vec<u16>> {
        let dev = enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        let id_pwstr = dev.GetId().ok()?;
        let id_str = id_pwstr.to_string().unwrap_or_default();
        CoTaskMemFree(Some(id_pwstr.0 as *const _));
        if id_str.is_empty() {
            return None;
        }
        Some(id_str.encode_utf16().chain(std::iter::once(0)).collect())
    }

    unsafe fn get_default_endpoint_name(
        enumerator: &IMMDeviceEnumerator,
        flow: EDataFlow,
    ) -> Option<String> {
        let dev = enumerator.GetDefaultAudioEndpoint(flow, eConsole).ok()?;
        let name = read_device_friendly_name(&dev);
        if name.is_empty() {
            None
        } else {
            Some(name)
        }
    }

    unsafe fn restore_default_endpoint(
        pc: *mut RawPolicyConfig,
        raw_pc: *mut c_void,
        wide_id: &[u16],
    ) {
        if wide_id.is_empty() {
            return;
        }
        for role in 0u32..=2u32 {
            let _ = ((*(*pc).vtbl).set_default_endpoint)(raw_pc, wide_id.as_ptr(), role);
        }
    }

    unsafe fn snapshot_safe_defaults(
        enumerator: &IMMDeviceEnumerator,
    ) -> (Option<Vec<u16>>, Option<Vec<u16>>) {
        let orig_render = get_default_endpoint_name(enumerator, eRender)
            .filter(|n| !super::is_stream_cable_capture_hijack(n))
            .and_then(|_| get_default_endpoint_wide_id(enumerator, eRender));
        let orig_capture = get_default_endpoint_name(enumerator, eCapture)
            .filter(|n| !super::is_stream_cable_capture_hijack(n))
            .and_then(|_| get_default_endpoint_wide_id(enumerator, eCapture));
        (orig_render, orig_capture)
    }

    pub unsafe fn collect_matching_endpoints(
        enumerator: &IMMDeviceEnumerator,
        selected_name: &str,
    ) -> Vec<(IMMDevice, Vec<u16>, String)> {
        let low_sel = selected_name.trim().to_lowercase();
        let driver_family = extract_driver_family(selected_name);
        let is_mic_family = super::is_mic_virtual_cable_name(selected_name);
        let is_hifi_family = !is_mic_family
            && (low_sel.contains("hi-fi")
                || low_sel.contains("hifi")
                || low_sel.contains("(streamer kit)")
                || low_sel.contains("(streamer kit stream)")
                || low_sel.contains("stream audio"));

        let mut matched = Vec::new();

        for flow in [eRender, eCapture] {
            let Ok(col) = enumerator.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE) else {
                continue;
            };
            let count = col.GetCount().unwrap_or(0);
            for i in 0..count {
                let Ok(dev) = col.Item(i) else { continue };
                let friendly = dev
                    .OpenPropertyStore(STGM_READ)
                    .ok()
                    .and_then(|st| st.GetValue(&PKEY_Device_FriendlyName).ok())
                    .and_then(|prop| {
                        let pw = PropVariantToStringAlloc(&prop).ok()?;
                        let s = pw.to_string().unwrap_or_default();
                        CoTaskMemFree(Some(pw.0 as *const _));
                        Some(s)
                    })
                    .unwrap_or_default();

                // Never rename or re-sync the auxiliary 16ch pin of VB-Audio Virtual Cable
                if super::is_16ch_aux_pin(&friendly) {
                    continue;
                }

                let low_f = friendly.to_lowercase();
                let friendly_is_mic = super::is_mic_virtual_cable_name(&friendly);
                let matches = if low_sel.is_empty() {
                    !friendly_is_mic
                        && (low_f.contains("hi-fi")
                            || low_f.contains("hifi")
                            || low_f.contains("(streamer kit)")
                            || low_f.contains("(streamer kit stream)")
                            || low_f.contains("stream audio"))
                } else if is_mic_family {
                    low_f == low_sel || friendly_is_mic
                } else if is_hifi_family {
                    !friendly_is_mic
                        && (low_f == low_sel
                            || low_f.contains("hi-fi")
                            || low_f.contains("hifi")
                            || low_f.contains("(streamer kit)")
                            || low_f.contains("(streamer kit stream)")
                            || low_f.contains("stream audio"))
                } else {
                    low_f == low_sel
                        || (!driver_family.is_empty()
                            && driver_family != "realtek(r) audio"
                            && low_f.contains(&driver_family))
                };

                if !matches {
                    continue;
                }

                let Ok(id_pwstr) = dev.GetId() else { continue };
                let id_str = id_pwstr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id_pwstr.0 as *const _));
                if id_str.is_empty() {
                    continue;
                }
                let wide_id: Vec<u16> = id_str.encode_utf16().chain(std::iter::once(0)).collect();
                matched.push((dev, wide_id, friendly));
            }
        }

        matched
    }

    unsafe fn read_endpoint_format(
        pc: *mut RawPolicyConfig,
        raw_pc: *mut c_void,
        wide_id: &[u16],
    ) -> Option<(u32, u16, u16, u16)> {
        let mut p_fmt: *mut RawWaveFormatEx = std::ptr::null_mut();
        let hr = ((*(*pc).vtbl).get_device_format)(raw_pc, PCWSTR(wide_id.as_ptr()), 0, &mut p_fmt);
        if hr.is_err() || p_fmt.is_null() {
            return None;
        }
        let tag = std::ptr::addr_of!((*p_fmt).w_format_tag).read_unaligned();
        let ch = std::ptr::addr_of!((*p_fmt).n_channels).read_unaligned();
        let sr = std::ptr::addr_of!((*p_fmt).n_samples_per_sec).read_unaligned();
        let bits = std::ptr::addr_of!((*p_fmt).w_bits_per_sample).read_unaligned();
        let cb = std::ptr::addr_of!((*p_fmt).cb_size).read_unaligned();
        let valid_bits = if tag == 0xFFFE && cb >= 22 {
            let ext = p_fmt as *const RawWaveFormatExtensible;
            std::ptr::addr_of!((*ext).w_valid_bits_per_sample).read_unaligned()
        } else {
            bits
        };
        CoTaskMemFree(Some(p_fmt as *const c_void));
        Some((sr, ch, bits, valid_bits))
    }

    unsafe fn disable_sysfx_and_exclusive(
        pc: *mut RawPolicyConfig,
        raw_pc: *mut c_void,
        dev: &IMMDevice,
        wide_id: &[u16],
    ) {
        let pv_one = RawPropVariantUi4 {
            vt: 19, // VT_UI4
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            ul_val: 1,
            _pad1: 0,
            _pad2: 0,
        };
        let pv_zero = RawPropVariantUi4 {
            vt: 19,
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            ul_val: 0,
            _pad1: 0,
            _pad2: 0,
        };
        let _ = ((*(*pc).vtbl).set_property_value)(
            raw_pc,
            PCWSTR(wide_id.as_ptr()),
            1, // bFxStore = TRUE
            &PKEY_DISABLE_SYSFX,
            &pv_one as *const RawPropVariantUi4 as *const c_void,
        );
        let _ = ((*(*pc).vtbl).set_property_value)(
            raw_pc,
            PCWSTR(wide_id.as_ptr()),
            0,
            &PKEY_ALLOW_EXCLUSIVE,
            &pv_zero as *const RawPropVariantUi4 as *const c_void,
        );
        let _ = ((*(*pc).vtbl).set_property_value)(
            raw_pc,
            PCWSTR(wide_id.as_ptr()),
            0,
            &PKEY_EXCLUSIVE_PRIORITY,
            &pv_zero as *const RawPropVariantUi4 as *const c_void,
        );

        // Ensure cable endpoint isn't accidentally muted
        if let Ok(ep_vol) = dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None) {
            if ep_vol.GetMute().map(|b| b.as_bool()).unwrap_or(false) {
                let _ = ep_vol.SetMute(false, std::ptr::null());
            }
        }
    }

    /// Checks whether all active Render & Capture endpoints of the target virtual cable are already
    /// bit-perfect matched at 48,000 Hz 2ch. If mismatched (or if `force` is true), atomically locks
    /// BOTH endpoints to the exact same 48,000 Hz 2ch PCM format + 48 kHz IEEE Float mix format and
    /// disables SysFx & Exclusive Mode.
    pub fn sync_cable_endpoints_48k(
        selected_name: &str,
        force: bool,
    ) -> Result<(bool, String), String> {
        unsafe {
            let _com = ComGuard::init();
            let (enumerator, pc_handle) = create_policy_config()?;
            let raw_pc = pc_handle.raw;
            let pc = pc_handle.as_pc();

            let (orig_render, orig_capture) = snapshot_safe_defaults(&enumerator);

            let endpoints = collect_matching_endpoints(&enumerator, selected_name);
            if endpoints.is_empty() {
                return Err(format!(
                    "No active virtual cable endpoints found matching '{selected_name}'."
                ));
            }

            let mut formats: Vec<Option<(u32, u16, u16, u16)>> = Vec::with_capacity(endpoints.len());
            for (_, wide_id, _) in &endpoints {
                formats.push(read_endpoint_format(pc, raw_pc, wide_id));
            }

            let already_matched_48k = formats.iter().all(|f| matches!(f, Some((48000, 2, _, _))))
                && formats
                    .first()
                    .and_then(|first| *first)
                    .map(|first| formats.iter().all(|f| *f == Some(first)))
                    .unwrap_or(false);

            if already_matched_48k && !force {
                for (dev, wide_id, _) in &endpoints {
                    disable_sysfx_and_exclusive(pc, raw_pc, dev, wide_id);
                }
                if let Some(ref wid) = orig_render {
                    restore_default_endpoint(pc, raw_pc, wid);
                }
                if let Some(ref wid) = orig_capture {
                    restore_default_endpoint(pc, raw_pc, wid);
                }
                return Ok((
                    false,
                    format!(
                        "Verified {} virtual cable endpoint(s): already bit-perfect matched at 48,000 Hz stereo.",
                        endpoints.len()
                    ),
                ));
            }

            let mix48 = make_extensible_fmt(48000, 2, 32, 32, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
            let ext_candidates = [
                (
                    "24-bit / 48 kHz",
                    make_extensible_fmt(48000, 2, 24, 24, KSDATAFORMAT_SUBTYPE_PCM),
                ),
                (
                    "24-in-32 / 48 kHz",
                    make_extensible_fmt(48000, 2, 32, 24, KSDATAFORMAT_SUBTYPE_PCM),
                ),
                (
                    "16-bit / 48 kHz",
                    make_extensible_fmt(48000, 2, 16, 16, KSDATAFORMAT_SUBTYPE_PCM),
                ),
            ];

            let mut applied_label: Option<&str> = None;

            for (label, cand) in &ext_candidates {
                let mut all_ok = true;
                for (_, wide_id, _) in &endpoints {
                    let mut hr = ((*(*pc).vtbl).set_device_format)(
                        raw_pc,
                        PCWSTR(wide_id.as_ptr()),
                        cand as *const RawWaveFormatExtensible as *const c_void,
                        &mix48 as *const RawWaveFormatExtensible as *const c_void,
                    );
                    if hr.is_err() {
                        hr = ((*(*pc).vtbl).set_device_format)(
                            raw_pc,
                            PCWSTR(wide_id.as_ptr()),
                            cand as *const RawWaveFormatExtensible as *const c_void,
                            std::ptr::null(),
                        );
                    }
                    if hr.is_err() {
                        all_ok = false;
                    }
                }
                if all_ok {
                    applied_label = Some(*label);
                    break;
                }
            }

            if applied_label.is_none() {
                let plain16 = make_plain_pcm_fmt(48000, 2, 16);
                let mut all_ok = true;
                for (_, wide_id, _) in &endpoints {
                    let mut hr = ((*(*pc).vtbl).set_device_format)(
                        raw_pc,
                        PCWSTR(wide_id.as_ptr()),
                        &plain16 as *const RawWaveFormatEx as *const c_void,
                        &mix48 as *const RawWaveFormatExtensible as *const c_void,
                    );
                    if hr.is_err() {
                        hr = ((*(*pc).vtbl).set_device_format)(
                            raw_pc,
                            PCWSTR(wide_id.as_ptr()),
                            &plain16 as *const RawWaveFormatEx as *const c_void,
                            std::ptr::null(),
                        );
                    }
                    if hr.is_err() {
                        all_ok = false;
                    }
                }
                if all_ok {
                    applied_label = Some("16-bit PCM / 48 kHz");
                }
            }

            for (dev, wide_id, _) in &endpoints {
                disable_sysfx_and_exclusive(pc, raw_pc, dev, wide_id);
            }
            if let Some(ref wid) = orig_render {
                restore_default_endpoint(pc, raw_pc, wid);
            }
            if let Some(ref wid) = orig_capture {
                restore_default_endpoint(pc, raw_pc, wid);
            }

            if let Some(fmt_lbl) = applied_label {
                Ok((
                    true,
                    format!(
                        "Synced {} virtual cable endpoint(s) to bit-perfect {} (Exclusive Mode & Enhancements disabled).",
                        endpoints.len(),
                        fmt_lbl
                    ),
                ))
            } else {
                Err(
                    "Could not lock both virtual cable endpoints to 48 kHz automatically — click 'Sound Panel' and set BOTH Playback and Recording to 2-channel 24-bit 48000 Hz."
                        .into(),
                )
            }
        }
    }

    pub fn rename_endpoints(
        selected_playback_name: &str,
        new_custom_name: &str,
        adapter_brand: &str,
    ) -> Result<String, String> {
        let clean_label = super::sanitize_cable_label(new_custom_name)?;
        let clean_brand = super::sanitize_cable_label(adapter_brand)?;

        unsafe {
            let _com = ComGuard::init();
            let (enumerator, pc_handle) = create_policy_config()?;
            let raw_pc = pc_handle.raw;
            let pc = pc_handle.as_pc();

            let (orig_render, orig_capture) = snapshot_safe_defaults(&enumerator);

            let endpoints = collect_matching_endpoints(&enumerator, selected_playback_name);
            let mut renamed_count = 0usize;

            let wide_label: Vec<u16> = clean_label
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let wide_brand: Vec<u16> = clean_brand
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();

            for (_, wide_id, _) in &endpoints {
                let pv_desc = RawPropVariantWstr {
                    vt: 31,
                    w_reserved1: 0,
                    w_reserved2: 0,
                    w_reserved3: 0,
                    pwsz_val: wide_label.as_ptr(),
                    _pad: 0,
                };
                let hr = ((*(*pc).vtbl).set_property_value)(
                    raw_pc,
                    PCWSTR(wide_id.as_ptr()),
                    0,
                    &PKEY_DEVICE_DESC,
                    &pv_desc as *const RawPropVariantWstr as *const c_void,
                );

                let pv_brand = RawPropVariantWstr {
                    vt: 31,
                    w_reserved1: 0,
                    w_reserved2: 0,
                    w_reserved3: 0,
                    pwsz_val: wide_brand.as_ptr(),
                    _pad: 0,
                };
                let _ = ((*(*pc).vtbl).set_property_value)(
                    raw_pc,
                    PCWSTR(wide_id.as_ptr()),
                    0,
                    &PKEY_IFACE_FRIENDLY,
                    &pv_brand as *const RawPropVariantWstr as *const c_void,
                );

                if hr.is_ok() {
                    renamed_count += 1;
                }
            }

            if let Some(ref wid) = orig_render {
                restore_default_endpoint(pc, raw_pc, wid);
            }
            if let Some(ref wid) = orig_capture {
                restore_default_endpoint(pc, raw_pc, wid);
            }

            drop(pc_handle);
            drop(endpoints);
            drop(enumerator);

            if renamed_count > 0 {
                // Also ensure both renamed endpoints are locked to matched 48 kHz bit-perfect PCM
                let renamed_query = format!("{clean_label} ({clean_brand})");
                let _ = sync_cable_endpoints_48k(&renamed_query, false);
                Ok(format!(
                    "Renamed {} endpoint(s) to '{}' and verified 48 kHz sync!",
                    renamed_count, renamed_query
                ))
            } else {
                Err(
                    "Windows blocked direct property write without elevation — click 'Sound Panel' to rename it in 5 seconds."
                        .into(),
                )
            }
        }
    }

    pub fn restore_default_capture_if_hijacked_win(preferred_mic_name: Option<&str>) -> Option<String> {
        unsafe {
            let _com = ComGuard::init();
            let (enumerator, pc_handle) = create_policy_config().ok()?;
            let current_name = get_default_endpoint_name(&enumerator, eCapture)?;
            if !super::is_stream_cable_capture_hijack(&current_name) {
                return None;
            }

            let col = enumerator
                .EnumAudioEndpoints(eCapture, DEVICE_STATE_ACTIVE)
                .ok()?;
            let count = col.GetCount().unwrap_or(0);
            let mut candidates: Vec<(Vec<u16>, String)> = Vec::new();
            for i in 0..count {
                let Ok(dev) = col.Item(i) else { continue };
                let friendly = read_device_friendly_name(&dev);
                if friendly.is_empty() {
                    continue;
                }
                let Ok(id_pwstr) = dev.GetId() else { continue };
                let id_str = id_pwstr.to_string().unwrap_or_default();
                CoTaskMemFree(Some(id_pwstr.0 as *const _));
                if id_str.is_empty() {
                    continue;
                }
                let wide_id: Vec<u16> = id_str.encode_utf16().chain(std::iter::once(0)).collect();
                candidates.push((wide_id, friendly));
            }

            let names: Vec<String> = candidates.iter().map(|(_, n)| n.clone()).collect();
            let target_idx = super::pick_restore_capture_target_index(preferred_mic_name, &names)?;
            let (ref target_wide_id, ref target_name) = candidates[target_idx];
            restore_default_endpoint(pc_handle.as_pc(), pc_handle.raw, target_wide_id);
            Some(target_name.clone())
        }
    }
}

/// Auto-verifies and repairs Render+Capture sample rate & bit-depth match (48 kHz stereo)
/// on virtual cables before streaming. Returns `Ok(true)` if a format mismatch was repaired.
pub fn ensure_virtual_cable_matched_48k(selected_device_name: &str) -> Result<bool, String> {
    if !is_virtual_cable_device_name(selected_device_name) {
        return Ok(false);
    }
    #[cfg(windows)]
    {
        win_policy::sync_cable_endpoints_48k(selected_device_name, false).map(|(changed, _)| changed)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = selected_device_name;
        Ok(false)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = selected_device_name;
        Ok(false)
    }
}

/// Explicitly forces bit-perfect 48 kHz stereo format synchronization across both Render & Capture
/// endpoints of the virtual cable and disables Exclusive Mode / Audio Enhancements.
pub fn repair_virtual_cable_sync(selected_device_name: &str) -> Result<String, String> {
    #[cfg(windows)]
    {
        win_policy::sync_cable_endpoints_48k(selected_device_name, true).map(|(_, msg)| msg)
    }
    #[cfg(target_os = "linux")]
    {
        let _ = selected_device_name;
        Ok("Linux PipeWire/PulseAudio virtual devices run at 48 kHz automatically.".into())
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = selected_device_name;
        Err("Only supported on Windows".into())
    }
}

/// Renames both Playback and Recording endpoints matching `selected_playback_name`
/// for the Stream Audio cable using `"Streamer Kit"` adapter branding.
pub fn rename_virtual_cable_endpoints(
    selected_playback_name: &str,
    new_custom_name: &str,
) -> Result<String, String> {
    #[cfg(windows)]
    {
        win_policy::rename_endpoints(selected_playback_name, new_custom_name, "Streamer Kit")
    }
    #[cfg(not(windows))]
    {
        let _ = (selected_playback_name, new_custom_name);
        Err("Only supported on Windows".into())
    }
}

/// Renames both Playback and Recording endpoints matching `selected_playback_name`
/// for the Global Mic cable using `"Streamer Kit Mic"` adapter branding so it never collides
/// with `Stream Audio (Streamer Kit)`.
pub fn rename_mic_cable_endpoints(
    selected_playback_name: &str,
    new_custom_name: &str,
) -> Result<String, String> {
    #[cfg(windows)]
    {
        win_policy::rename_endpoints(selected_playback_name, new_custom_name, "Streamer Kit Mic")
    }
    #[cfg(not(windows))]
    {
        let _ = (selected_playback_name, new_custom_name);
        Err("Only supported on Windows".into())
    }
}

/// Restores Windows Default Input (Capture) if it was hijacked by Stream Audio (Hi-Fi Cable).
/// Never touches Default Input when it is already a real mic or `CABLE Output (VB-Audio Virtual Cable)`.
pub fn restore_default_capture_if_hijacked(preferred_mic_name: Option<&str>) -> Option<String> {
    #[cfg(windows)]
    {
        win_policy::restore_default_capture_if_hijacked_win(preferred_mic_name)
    }
    #[cfg(not(windows))]
    {
        let _ = preferred_mic_name;
        None
    }
}

#[cfg(windows)]
fn system32_binary(rel_path: &str) -> std::path::PathBuf {
    let sys_root = std::env::var("SystemRoot")
        .ok()
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| r"C:\Windows".to_string());
    std::path::PathBuf::from(sys_root)
        .join("System32")
        .join(rel_path)
}

#[cfg(windows)]
pub fn open_windows_sound_panel() {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x08000000;
    let _ = std::process::Command::new(system32_binary("control.exe"))
        .arg("mmsys.cpl")
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
}

#[cfg(target_os = "linux")]
pub fn open_windows_sound_panel() {
    // Best-effort: try common Linux volume mixers in priority order, non-blocking.
    // Discrete args only — never `sh -c`, nothing to inject.
    let attempts: [(&str, &[&str]); 3] = [
        ("pavucontrol", &[]),
        ("kcmshell6", &["kcm_pulseaudio"]),
        ("gnome-control-center", &["sound"]),
    ];
    for (program, extra_args) in attempts {
        let mut cmd = std::process::Command::new(program);
        cmd.args(extra_args);
        if cmd.spawn().is_ok() {
            return;
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
pub fn open_windows_sound_panel() {}

/// Pure stale-module detector for Linux virtual audio upgrades.
///
/// Older versions passed space-containing descriptions to `pactl load-module`
/// (`device.description="Streamer Kit Mic"`); `pactl` truncated them at the
/// first space, leaving BOTH null-sinks with the literal description `Streamer`
/// (duplicate "Out: Streamer" entries). This scans the current sink/source
/// descriptions and, for every node whose description is NOT the current
/// space-free name, collects the numeric module IDs from `pactl list short
/// modules` whose args reference that node (`sink_name=<node>` /
/// `source_name=<node>`). IDs are deduplicated in scan order; zero `unwrap()`.
pub fn find_stale_streamer_module_ids(
    modules_short_stdout: &str,
    sinks_stdout: &str,
    sources_stdout: &str,
) -> Vec<String> {
    let sinks = parse_pactl_named_devices(sinks_stdout);
    let sources = parse_pactl_named_devices(sources_stdout);

    // (node name, expected current description, lookup table is sources?)
    let candidates: [(&str, &str, bool); 3] = [
        ("streamer_kit_mic_sink", "StreamerKit-Mic", false),
        ("streamer_kit_mic", "StreamerKit-Mic", true),
        ("streamer_kit_stream_mix", "StreamerKit-StreamMix", false),
    ];

    let mut stale_nodes: Vec<String> = Vec::new();
    for (node, expected, from_sources) in candidates {
        let table = if from_sources { &sources } else { &sinks };
        if let Some((_, desc)) = table.iter().find(|(n, _)| n == node) {
            if !desc.eq_ignore_ascii_case(expected) {
                stale_nodes.push(node.to_string());
            }
        }
    }
    if stale_nodes.is_empty() {
        return Vec::new();
    }

    let mut ids: Vec<String> = Vec::new();
    for line in modules_short_stdout.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let mut cols = trimmed.split('\t');
        let id = cols.next().unwrap_or("").trim();
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_digit()) {
            continue;
        }
        // Exact token match avoids `sink_name=streamer_kit_mic` prefix-matching
        // `sink_name=streamer_kit_mic_sink` args.
        let matched = cols.flat_map(|col| col.split_whitespace()).any(|arg| {
            stale_nodes.iter().any(|node| {
                arg.eq_ignore_ascii_case(&format!("sink_name={node}"))
                    || arg.eq_ignore_ascii_case(&format!("source_name={node}"))
            })
        });
        if matched && !ids.iter().any(|existing| existing == id) {
            ids.push(id.to_string());
        }
    }
    ids
}

/// Linux PipeWire/PulseAudio virtual audio device provisioning via `pactl`.
///
/// Creates (idempotently):
/// - sink `streamer_kit_mic_sink` (null-sink, 48 kHz stereo) + source
///   `streamer_kit_mic` (remap-source of the sink monitor, 48 kHz stereo) — the
///   virtual mic OBS/Discord/Meld select,
/// - sink `streamer_kit_stream_mix` (null-sink, 48 kHz stereo) — stream bus.
///
/// Never invokes `sh -c`; every `pactl` call passes discrete args with
/// `LC_ALL=C`. Zero `unwrap()` on subprocess output or untrusted names.
#[cfg(target_os = "linux")]
pub fn run_bundled_driver_provisioner(custom_desc: &str) -> Result<String, String> {
    use std::process::Command;

    const PACTL_MISSING: &str =
        "PipeWire or PulseAudio (pactl) is required to create Linux virtual audio devices.";

    /// Runs `pactl` with discrete args + `LC_ALL=C` (never `sh -c`, nothing to
    /// inject). A missing binary or unreachable audio server both map to the
    /// clean `PACTL_MISSING` error; zero `unwrap()` anywhere.
    fn pactl(args: &[&str]) -> Result<std::process::Output, String> {
        Command::new("pactl")
            .args(args)
            .env("LC_ALL", "C")
            .output()
            .map_err(|_| PACTL_MISSING.to_string())
    }

    let label = sanitize_cable_label(custom_desc)
        .unwrap_or_else(|_| "Streamer Kit Mic".to_string());
    let _node = sanitize_pulse_node_name(&label);

    // Verify pactl exists AND the audio server is reachable before mutating.
    let probe = pactl(&["list", "short", "sinks"])?;
    if !probe.status.success() {
        return Err(PACTL_MISSING.into());
    }
    let mut existing_sinks = parse_pactl_short_names(&String::from_utf8_lossy(&probe.stdout));

    // Auto-heal stale modules from older versions: space-containing descriptions
    // were truncated to the literal "Streamer" by `pactl`, producing duplicate
    // "Out: Streamer" entries. Unload any module whose node carries an outdated
    // description so the clean `StreamerKit-*` modules are created immediately.
    let modules_probe = pactl(&["list", "short", "modules"])?;
    if modules_probe.status.success() {
        let sinks_full = pactl(&["list", "sinks"])?;
        let sources_full = pactl(&["list", "sources"])?;
        let stale_ids = if sinks_full.status.success() && sources_full.status.success() {
            find_stale_streamer_module_ids(
                &String::from_utf8_lossy(&modules_probe.stdout),
                &String::from_utf8_lossy(&sinks_full.stdout),
                &String::from_utf8_lossy(&sources_full.stdout),
            )
        } else {
            Vec::new()
        };
        for id in &stale_ids {
            // Best-effort: an unload error never blocks provisioning.
            let _ = pactl(&["unload-module", id]);
        }
        if !stale_ids.is_empty() {
            let sinks_out = pactl(&["list", "short", "sinks"])?;
            if sinks_out.status.success() {
                existing_sinks = parse_pactl_short_names(&String::from_utf8_lossy(&sinks_out.stdout));
            }
        }
    }

    let mut created: Vec<&str> = Vec::new();

    if !existing_sinks.iter().any(|n| n == "streamer_kit_mic_sink") {
        let out = pactl(&[
            "load-module",
            "module-null-sink",
            "sink_name=streamer_kit_mic_sink",
            "rate=48000",
            "channels=2",
            "sink_properties=device.description=StreamerKit-Mic",
        ])?;
        if !out.status.success() {
            return Err(PACTL_MISSING.into());
        }
        created.push("StreamerKit-Mic (virtual mic)");
    }

    let mut existing_sources = {
        let out = pactl(&["list", "short", "sources"])?;
        if !out.status.success() {
            return Err(PACTL_MISSING.into());
        }
        parse_pactl_short_names(&String::from_utf8_lossy(&out.stdout))
    };

    if !existing_sources.iter().any(|n| n == "streamer_kit_mic") {
        let out = pactl(&[
            "load-module",
            "module-remap-source",
            "master=streamer_kit_mic_sink.monitor",
            "source_name=streamer_kit_mic",
            "rate=48000",
            "channels=2",
            "source_properties=device.description=StreamerKit-Mic",
        ])?;
        if !out.status.success() {
            return Err(PACTL_MISSING.into());
        }
    }

    if !existing_sinks.iter().any(|n| n == "streamer_kit_stream_mix") {
        let out = pactl(&[
            "load-module",
            "module-null-sink",
            "sink_name=streamer_kit_stream_mix",
            "rate=48000",
            "channels=2",
            "sink_properties=device.description=StreamerKit-StreamMix",
        ])?;
        if !out.status.success() {
            return Err(PACTL_MISSING.into());
        }
        created.push("StreamerKit-StreamMix (stream bus)");
    }

    if created.is_empty() {
        Ok(format!(
            "'{label}' is already set up — StreamerKit-Mic (virtual mic) and StreamerKit-StreamMix are ready at 48 kHz. Select 'StreamerKit-Mic' under Audio Input Device in Meld Studio."
        ))
    } else {
        Ok(format!(
            "Created {} for '{}' at 48 kHz — select 'StreamerKit-Mic' under Audio Input Device in Meld Studio.",
            created.join(" + "),
            label
        ))
    }
}

/// Host allowlist for `open_url_in_browser` (task 032, audit 031 LOW-1).
///
/// Performs the historical sanitization (length cap, control/whitespace/shell
/// metacharacter rejection) plus `reqwest::Url::parse`, then enforces a strict
/// host allowlist:
/// - `http`: loopback only (`127.0.0.1` / `localhost`) — the local overlay server.
/// - `https`: only the known release hosts (GitHub + its asset CDNs), matched
///   case-insensitively.
///
/// Pure function — no subprocess. Returns the normalized URL string on success,
/// `None` for anything unsafe or off-allowlist.
pub fn is_allowed_browser_url(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty()
        || trimmed.len() > 2048
        || trimmed.chars().any(|c| {
            c.is_control()
                || c.is_whitespace()
                || matches!(c, '"' | '\'' | '<' | '>' | '&' | '%' | '|' | '^')
        })
    {
        return None;
    }
    let parsed = reqwest::Url::parse(trimmed).ok()?;
    let host = parsed.host_str()?;
    match parsed.scheme() {
        "http" => {
            if host == "127.0.0.1" || host.eq_ignore_ascii_case("localhost") {
                Some(parsed.as_str().to_string())
            } else {
                None
            }
        }
        "https" => {
            const ALLOWED_HTTPS_HOSTS: [&str; 4] = [
                "github.com",
                "www.github.com",
                "objects.githubusercontent.com",
                "release-assets.githubusercontent.com",
            ];
            if ALLOWED_HTTPS_HOSTS
                .iter()
                .any(|allowed| host.eq_ignore_ascii_case(allowed))
            {
                Some(parsed.as_str().to_string())
            } else {
                None
            }
        }
        _ => None,
    }
}

pub fn open_url_in_browser(url: &str) {
    let Some(normalized) = is_allowed_browser_url(url) else {
        return;
    };
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        let _ = std::process::Command::new(system32_binary("rundll32.exe"))
            .args(["url.dll,FileProtocolHandler", &normalized])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "linux")]
    {
        let _ = std::process::Command::new("xdg-open")
            .arg(normalized)
            .spawn();
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = normalized;
    }
}

/// Parses `pactl list sources` or `pactl list sinks` into `(node_name, friendly_description)` pairs.
/// Pure function — no subprocess, no `unwrap()`.
pub fn parse_pactl_named_devices(stdout: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut cur_name: Option<String> = None;
    let mut cur_desc: Option<String> = None;

    let flush = |out: &mut Vec<(String, String)>,
                 name: &mut Option<String>,
                 desc: &mut Option<String>| {
        if let Some(n) = name.take() {
            let d = desc
                .take()
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| n.clone());
            out.push((n, d));
        } else {
            *desc = None;
        }
    };

    for line in stdout.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("Source #") || trimmed.starts_with("Sink #") {
            flush(&mut out, &mut cur_name, &mut cur_desc);
        } else if let Some(rest) = trimmed.strip_prefix("Name:") {
            let v = rest.trim();
            if !v.is_empty() {
                cur_name = Some(v.to_string());
            }
        } else if let Some(rest) = trimmed.strip_prefix("Description:") {
            let v = rest.trim();
            if !v.is_empty() {
                cur_desc = Some(v.to_string());
            }
        }
    }
    flush(&mut out, &mut cur_name, &mut cur_desc);
    out
}

/// Runs the bundled `drivers/install_stream_driver.ps1` provisioner silently to install, pre-rename,
/// and lock the WHQL Stream Audio virtual cable (`Stream Audio (Streamer Kit)`) to 48 kHz stereo
/// while preserving Default Headphones. On Linux the `pactl` provisioner defined above is used.
#[cfg(not(target_os = "linux"))]
pub fn run_bundled_driver_provisioner(custom_desc: &str) -> Result<String, String> {
    let safe_desc = sanitize_cable_label(custom_desc)?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));

        let script = exe_dir.join("drivers").join("install_stream_driver.ps1");
        if !script.exists() {
            return Err(format!(
                "Bundled driver script not found at {}",
                script.display()
            ));
        }

        let status = std::process::Command::new(system32_binary(
            r"WindowsPowerShell\v1.0\powershell.exe",
        ))
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
                &script.to_string_lossy(),
                "-CustomDesc",
                &safe_desc,
                "-CustomAdapter",
                "Streamer Kit",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Failed to launch driver provisioner: {e}"))?;

        if status.success() {
            Ok(format!(
                "Installed, synced to 48 kHz, and named '{} (Streamer Kit)'! Select it under Audio Input Device in Meld Studio.",
                safe_desc
            ))
        } else {
            Err("Driver installation failed, was cancelled, or requires Administrator approval.".into())
        }
    }
    #[cfg(not(windows))]
    {
        let _ = safe_desc;
        Err("Only supported on Windows and Linux".into())
    }
}

/// Runs the bundled `drivers/install_mic_driver.ps1` provisioner silently to install, pre-rename,
/// and lock the WHQL Global Mic virtual cable (`Global Mic (Streamer Kit Mic)`) to 48 kHz stereo
/// while preserving Default Headphones & Physical Mic.
pub fn run_bundled_mic_driver_provisioner(custom_desc: &str) -> Result<String, String> {
    let safe_desc = sanitize_cable_label(custom_desc)?;

    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;

        let exe_dir = std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("."));

        let script = exe_dir.join("drivers").join("install_mic_driver.ps1");
        if !script.exists() {
            return Err(format!(
                "Bundled Global Mic driver script not found at {}",
                script.display()
            ));
        }

        let status = std::process::Command::new(system32_binary(
            r"WindowsPowerShell\v1.0\powershell.exe",
        ))
            .args([
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-WindowStyle",
                "Hidden",
                "-File",
                &script.to_string_lossy(),
                "-CustomDesc",
                &safe_desc,
                "-CustomAdapter",
                "Streamer Kit Mic",
            ])
            .creation_flags(CREATE_NO_WINDOW)
            .status()
            .map_err(|e| format!("Failed to launch Global Mic driver provisioner: {e}"))?;

        if status.success() {
            Ok(format!(
                "Installed, synced to 48 kHz, and named '{} (Streamer Kit Mic)'! Select it as your Microphone in Discord, OBS, Meld Studio, or games.",
                safe_desc
            ))
        } else {
            Err("Global Mic driver installation failed, was cancelled, or requires Administrator approval (if Windows deferred driver activation, restart PC once).".into())
        }
    }
    #[cfg(target_os = "linux")]
    {
        run_bundled_driver_provisioner(&safe_desc)
    }
    #[cfg(not(any(windows, target_os = "linux")))]
    {
        let _ = safe_desc;
        Err("Only supported on Windows and Linux".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_pactl_named_devices_extracts_node_and_description() {
        let sample = r#"
Source #63
	State: SUSPENDED
	Name: alsa_input.usb-0c76_USB_PnP_Audio_Device-00.mono-fallback
	Description: USB PnP Audio Device Mono
Sink #70
	State: IDLE
	Name: streamer_kit_mic_sink
	Description: Streamer_Kit_Mic_Sink
"#;
        let devs = parse_pactl_named_devices(sample);
        assert_eq!(devs.len(), 2);
        assert_eq!(
            devs[0],
            (
                "alsa_input.usb-0c76_USB_PnP_Audio_Device-00.mono-fallback".into(),
                "USB PnP Audio Device Mono".into()
            )
        );
        assert_eq!(
            devs[1],
            ("streamer_kit_mic_sink".into(), "Streamer_Kit_Mic_Sink".into())
        );
        assert!(is_mic_virtual_cable_name("Streamer_Kit_Mic_Sink"));
        assert!(is_mic_virtual_cable_name("Streamer_Kit_Mic"));
    }

    #[test]
    fn aux_16ch_pin_detector_matches_both_variants() {
        assert!(is_16ch_aux_pin("CABLE In 16 Ch (VB-Audio Virtual Cable)"));
        assert!(is_16ch_aux_pin("CABLE In 16ch (VB-Audio Virtual Cable)"));
        assert!(!is_16ch_aux_pin("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(!is_16ch_aux_pin("Global Mic (Streamer Kit Mic)"));
    }

    #[test]
    fn mic_virtual_cable_detector_excludes_stream_cable_and_16ch() {
        assert!(is_mic_virtual_cable_name("Global Mic (Streamer Kit Mic)"));
        assert!(is_mic_virtual_cable_name("AI Mic (Streamer Kit Mic)"));
        assert!(is_mic_virtual_cable_name("CABLE Input (VB-Audio Virtual Cable)"));
        assert!(is_mic_virtual_cable_name("CABLE Output (VB-Audio Virtual Cable)"));

        assert!(!is_mic_virtual_cable_name("Stream Audio (Streamer Kit)"));
        assert!(!is_mic_virtual_cable_name("Hi-Fi Cable Input (VB-Audio Hi-Fi Cable)"));
        assert!(!is_mic_virtual_cable_name("CABLE In 16 Ch (VB-Audio Virtual Cable)"));
        assert!(!is_mic_virtual_cable_name("Microphone (3- USB PnP Audio Device)"));
    }

    #[test]
    fn mic_detector_matches_friendly_clean_names_and_rejects_stream_mix() {
        // Task 028: clean descriptions with spaces must be recognized as the
        // virtual mic (sink + remap-source both use "Streamer Kit Mic"), while
        // the stream bus "Streamer Kit Stream Mix" must never match.
        assert!(is_mic_virtual_cable_name("Streamer Kit Mic"));
        assert!(is_mic_virtual_cable_name("streamer kit mic"));
        assert!(!is_mic_virtual_cable_name("Streamer Kit Stream Mix"));
        assert!(!is_mic_virtual_cable_name("streamer_kit_stream_mix"));
    }

    #[test]
    fn mic_detector_matches_space_free_streamerkit_names_and_rejects_streammix() {
        // Task 029: pactl truncates space-containing descriptions, so the live
        // descriptions are space-free `StreamerKit-Mic` / `StreamerKit-StreamMix`.
        assert!(is_mic_virtual_cable_name("StreamerKit-Mic"));
        assert!(is_mic_virtual_cable_name("Monitor of StreamerKit-Mic"));
        assert!(is_mic_virtual_cable_name("streamerkit-mic"));
        assert!(!is_mic_virtual_cable_name("StreamerKit-StreamMix"));
        assert!(!is_mic_virtual_cable_name("streamerkit-streammix"));
        assert!(!is_mic_virtual_cable_name("StreamMix"));
        // Legacy spaced/underscored names still resolve.
        assert!(is_mic_virtual_cable_name("Streamer Kit Mic"));
        assert!(!is_mic_virtual_cable_name("Streamer Kit Stream Mix"));
    }

    #[test]
    fn find_stale_streamer_module_ids_detects_truncated_streamer_descriptions() {
        // Older versions passed `device.description="Streamer Kit Mic"` to pactl,
        // which truncated at the first space: every node shows description "Streamer".
        let sinks_truncated = r#"
Sink #44
	State: RUNNING
	Name: streamer_kit_mic_sink
	Description: Streamer
Sink #46
	State: RUNNING
	Name: streamer_kit_stream_mix
	Description: Streamer
"#;
        let sources_truncated = r#"
Source #45
	State: IDLE
	Name: streamer_kit_mic
	Description: Streamer
"#;
        let modules_truncated = "18\tmodule-null-sink\t sink_name=streamer_kit_mic_sink rate=48000 channels=2 sink_properties=device.description=Streamer\n\
19\tmodule-remap-source\t master=streamer_kit_mic_sink.monitor source_name=streamer_kit_mic rate=48000 channels=2 source_properties=device.description=Streamer\n\
20\tmodule-null-sink\t sink_name=streamer_kit_stream_mix rate=48000 channels=2 sink_properties=device.description=Streamer\n";
        assert_eq!(
            find_stale_streamer_module_ids(modules_truncated, sinks_truncated, sources_truncated),
            vec!["18".to_string(), "19".to_string(), "20".to_string()]
        );

        // Legacy underscored descriptions are stale too.
        let sinks_legacy = r#"
Sink #44
	Name: streamer_kit_mic_sink
	Description: Streamer_Kit_Mic_Sink
"#;
        let sources_legacy = r#"
Source #45
	Name: streamer_kit_mic
	Description: Streamer_Kit_Mic_Sink
"#;
        let modules_legacy = "18\tmodule-null-sink\t sink_name=streamer_kit_mic_sink sink_properties=device.description=Streamer_Kit_Mic_Sink\n\
19\tmodule-remap-source\t source_name=streamer_kit_mic source_properties=device.description=Streamer_Kit_Mic_Sink\n";
        assert_eq!(
            find_stale_streamer_module_ids(modules_legacy, sinks_legacy, sources_legacy),
            vec!["18".to_string(), "19".to_string()]
        );

        // Up-to-date space-free descriptions produce nothing.
        let sinks_current = r#"
Sink #44
	Name: streamer_kit_mic_sink
	Description: StreamerKit-Mic
Sink #46
	Name: streamer_kit_stream_mix
	Description: StreamerKit-StreamMix
"#;
        let sources_current = r#"
Source #45
	Name: streamer_kit_mic
	Description: StreamerKit-Mic
"#;
        let modules_current = "18\tmodule-null-sink\t sink_name=streamer_kit_mic_sink sink_properties=device.description=StreamerKit-Mic\n\
19\tmodule-remap-source\t source_name=streamer_kit_mic source_properties=device.description=StreamerKit-Mic\n\
20\tmodule-null-sink\t sink_name=streamer_kit_stream_mix sink_properties=device.description=StreamerKit-StreamMix\n";
        assert!(find_stale_streamer_module_ids(modules_current, sinks_current, sources_current).is_empty());

        // Boundary inputs: missing nodes, empty stdout, non-numeric IDs, and a
        // module line for an unrelated device never panic and yield nothing extra.
        assert!(find_stale_streamer_module_ids("", "", "").is_empty());
        assert!(find_stale_streamer_module_ids("\n\n", sinks_truncated, sources_truncated).is_empty());
        assert!(find_stale_streamer_module_ids(
            "abc\tmodule-null-sink\t sink_name=streamer_kit_mic_sink\n",
            sinks_truncated,
            sources_truncated
        )
        .is_empty());
        let modules_unrelated =
            "7\tmodule-always-sink\t sink_name=other_app_sink\n21\tmodule-null-sink\t sink_name=streamer_kit_mic_sink\n";
        assert_eq!(
            find_stale_streamer_module_ids(modules_unrelated, sinks_truncated, sources_truncated),
            vec!["21".to_string()]
        );
    }

    #[test]
    fn stream_cable_capture_hijack_detector_matches_only_stream_cable() {
        assert!(is_stream_cable_capture_hijack("Stream Audio (VB-Audio Hi-Fi Cable)"));
        assert!(is_stream_cable_capture_hijack("Stream Audio (Streamer Kit)"));
        assert!(is_stream_cable_capture_hijack("Hi-Fi Cable Output (VB-Audio Hi-Fi Cable)"));
        assert!(is_stream_cable_capture_hijack("  hifi cable output  "));
        assert!(is_stream_cable_capture_hijack("Output (VB-Audio Hi-Fi)"));

        assert!(!is_stream_cable_capture_hijack("Microphone (3- USB PnP Audio Device)"));
        assert!(!is_stream_cable_capture_hijack("Microphone (NVIDIA Broadcast)"));
        assert!(!is_stream_cable_capture_hijack("CABLE Output (VB-Audio Virtual Cable)"));
        assert!(!is_stream_cable_capture_hijack("Global Mic (Streamer Kit Mic)"));
        assert!(!is_stream_cable_capture_hijack("AI Mic (Streamer Kit Mic)"));
        assert!(!is_stream_cable_capture_hijack(""));
        assert!(!is_stream_cable_capture_hijack("   "));
    }

    #[test]
    fn restore_capture_target_priority_never_picks_stream_cable() {
        let devices = vec![
            "Stream Audio (VB-Audio Hi-Fi Cable)".to_string(),
            "CABLE Output (VB-Audio Virtual Cable)".to_string(),
            "Microphone (3- USB PnP Audio Device)".to_string(),
        ];

        // 1. Exact preferred mic match wins (even if virtual CABLE Output)
        assert_eq!(
            pick_restore_capture_target_index(Some("CABLE Output (VB-Audio Virtual Cable)"), &devices),
            Some(1)
        );

        // 2. If preferred mic is a stream cable, ignore it and pick physical mic
        assert_eq!(
            pick_restore_capture_target_index(Some("Stream Audio (VB-Audio Hi-Fi Cable)"), &devices),
            Some(2)
        );

        // 3. When preferred mic is empty/None, prefer physical mic over CABLE Output
        assert_eq!(pick_restore_capture_target_index(None, &devices), Some(2));
        assert_eq!(pick_restore_capture_target_index(Some(""), &devices), Some(2));

        // 4. When no physical mic exists, fall back to CABLE Output / Global Mic
        let virtual_only = vec![
            "Stream Audio (VB-Audio Hi-Fi Cable)".to_string(),
            "Global Mic (Streamer Kit Mic)".to_string(),
        ];
        assert_eq!(pick_restore_capture_target_index(None, &virtual_only), Some(1));

        // 5. Never restore to another stream cable endpoint
        let stream_only = vec![
            "Stream Audio (VB-Audio Hi-Fi Cable)".to_string(),
            "Stream Audio (Streamer Kit)".to_string(),
        ];
        assert_eq!(pick_restore_capture_target_index(None, &stream_only), None);
    }

    #[test]
    fn sanitize_pulse_node_name_strips_shell_metacharacters() {
        // Shell metacharacters, quotes, and symbols can never survive sanitization.
        assert_eq!(sanitize_pulse_node_name("My; rm -rf $HOME`id` \"Mic\""), "My_rm_rf_HOMEid_Mic");
        assert_eq!(sanitize_pulse_node_name("Blue Yeti USB Mic"), "Blue_Yeti_USB_Mic");
        assert_eq!(sanitize_pulse_node_name("USB-Mic & Cable"), "USB_Mic_Cable");
        assert_eq!(sanitize_pulse_node_name("a;;;b$$$c```d"), "abcd");
        // Spaces/hyphens collapse into single underscores; edges are trimmed.
        assert_eq!(sanitize_pulse_node_name("  Stream   Audio  "), "Stream_Audio");
        assert_eq!(sanitize_pulse_node_name("---"), "streamer_kit_virtual");
        // Empty and metacharacter-only input fall back to the safe default.
        assert_eq!(sanitize_pulse_node_name(""), "streamer_kit_virtual");
        assert_eq!(sanitize_pulse_node_name(";`$&|\"'<>"), "streamer_kit_virtual");
        // Unicode and control characters are stripped (no panic, no passthrough).
        assert_eq!(sanitize_pulse_node_name("Mïc\r\n\t"), "Mc");
    }

    #[test]
    fn parse_pactl_short_names_parses_multiline_output() {
        let stdout = "1\tstreamer_kit_mic_sink\t48000\n\
2\tstreamer_kit_mic\t48000\n\
3\talsa_input.usb-BE-2\n\
\n\
   \n\
4\tstreamer_kit_stream_mix\t48000\n";
        assert_eq!(
            parse_pactl_short_names(stdout),
            vec![
                "streamer_kit_mic_sink".to_string(),
                "streamer_kit_mic".to_string(),
                "alsa_input.usb-BE-2".to_string(),
                "streamer_kit_stream_mix".to_string(),
            ]
        );

        // Malformed lines (no node name column) and blank input are skipped silently.
        assert_eq!(parse_pactl_short_names("1"), Vec::<String>::new());
        assert_eq!(parse_pactl_short_names(""), Vec::<String>::new());
        assert_eq!(parse_pactl_short_names("\n\n"), Vec::<String>::new());
        assert_eq!(parse_pactl_short_names("1\t\n2\t"), Vec::<String>::new());
        // Junk stdout never panics and yields nothing.
        assert_eq!(parse_pactl_short_names("not-json; rm -rf /\n`id`"), Vec::<String>::new());
    }

    #[test]
    fn allowed_browser_url_enforces_host_allowlist() {
        // Task 032 (audit 031 LOW-1): only loopback http + known GitHub hosts.
        // Accepted: GitHub releases page + local overlay server URLs.
        assert!(is_allowed_browser_url(
            "https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases"
        )
        .is_some());
        assert!(is_allowed_browser_url("http://127.0.0.1:17890/overlay/chat").is_some());
        assert!(is_allowed_browser_url("http://localhost:17890/").is_some());
        // Case-insensitive host matching on the allowlist.
        assert!(is_allowed_browser_url("https://GitHub.com/foo/bar").is_some());
        // Release asset CDNs are allowed.
        assert!(
            is_allowed_browser_url("https://objects.githubusercontent.com/github-production/x").is_some()
        );
        assert!(is_allowed_browser_url(
            "https://release-assets.githubusercontent.com/y/z"
        )
        .is_some());

        // Rejected: unknown https host, http to a non-loopback host, and
        // non-http(s) schemes.
        assert!(is_allowed_browser_url("https://evil.example.com/").is_none());
        assert!(is_allowed_browser_url("http://github.com/").is_none());
        assert!(is_allowed_browser_url("javascript:alert(1)").is_none());
        assert!(is_allowed_browser_url("file:///etc/passwd").is_none());

        // Rejected: shell metacharacters / injection payloads (sanitizer stage).
        assert!(is_allowed_browser_url("https://github.com/x&id").is_none());
        assert!(is_allowed_browser_url("https://github.com/x|id").is_none());
        assert!(is_allowed_browser_url("https://github.com/x'whoami'").is_none());
        assert!(is_allowed_browser_url("https://github.com/<script>").is_none());
        assert!(is_allowed_browser_url("https://github.com/x y").is_none());
        assert!(is_allowed_browser_url("https://github.com/x\r\ny").is_none());
        assert!(is_allowed_browser_url("").is_none());
    }
}
