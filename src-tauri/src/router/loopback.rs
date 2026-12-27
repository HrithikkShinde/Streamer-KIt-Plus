//! Windows 11 Native Per-Process WASAPI Loopback Capture (`VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK`)
//! Captures isolated 48 kHz Stereo IEEE Float PCM from any target process tree with zero virtual drivers.

use std::collections::VecDeque;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};
#[cfg(windows)]
use std::sync::atomic::AtomicU32;

pub struct ProcessAudioTap {
    pub stereo_ring: Arc<Mutex<VecDeque<(f32, f32)>>>,
    pub stop_flag: Arc<AtomicBool>,
    pub alive: Arc<AtomicBool>,
}

impl ProcessAudioTap {
    pub fn spawn(target_pid: u32) -> Self {
        let stereo_ring = Arc::new(Mutex::new(VecDeque::with_capacity(9600)));
        let stop_flag = Arc::new(AtomicBool::new(false));
        let alive = Arc::new(AtomicBool::new(true));

        let ring_worker = stereo_ring.clone();
        let stop_worker = stop_flag.clone();
        let alive_worker = alive.clone();

        std::thread::spawn(move || {
            run_process_loopback_thread(target_pid, ring_worker, stop_worker);
            alive_worker.store(false, Ordering::Relaxed);
        });

        Self {
            stereo_ring,
            stop_flag,
            alive,
        }
    }

    pub fn stop(&self) {
        self.stop_flag.store(true, Ordering::SeqCst);
    }
}

impl Drop for ProcessAudioTap {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(windows)]
fn run_process_loopback_thread(
    target_pid: u32,
    ring: Arc<Mutex<VecDeque<(f32, f32)>>>,
    stop: Arc<AtomicBool>,
) {
    use core::ffi::c_void;
    use windows::core::{GUID, HRESULT, Interface, IUnknown, IUnknown_Vtbl};
    use windows::Win32::Media::Audio::{
        ActivateAudioInterfaceAsync, IActivateAudioInterfaceAsyncOperation,
        IActivateAudioInterfaceCompletionHandler, IActivateAudioInterfaceCompletionHandler_Vtbl,
        IAudioCaptureClient, IAudioClient, AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED,
        AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, AUDCLNT_STREAMFLAGS_LOOPBACK,
        AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY, AUDIOCLIENT_ACTIVATION_PARAMS,
        AUDIOCLIENT_ACTIVATION_PARAMS_0, AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS, PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
        VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
    };
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};

    struct ComGuard(bool);
    impl Drop for ComGuard {
        fn drop(&mut self) {
            if self.0 {
                unsafe {
                    CoUninitialize();
                }
            }
        }
    }

    struct SendClient(Result<IAudioClient, HRESULT>);
    unsafe impl Send for SendClient {}

    const IID_IUNKNOWN: GUID = GUID::from_u128(0x00000000_0000_0000_c000_000000000046);
    const IID_IAGILEOBJECT: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);
    const E_NOINTERFACE_HR: HRESULT = HRESULT(0x80004002_u32 as i32);
    const E_POINTER_HR: HRESULT = HRESULT(0x80004003_u32 as i32);

    #[repr(C)]
    struct AgileCompletionHandler {
        vtbl: *const IActivateAudioInterfaceCompletionHandler_Vtbl,
        ref_count: AtomicU32,
        tx: Mutex<Option<std::sync::mpsc::SyncSender<SendClient>>>,
    }

    unsafe extern "system" fn qi(
        this: *mut c_void,
        iid: *const GUID,
        interface: *mut *mut c_void,
    ) -> HRESULT {
        if interface.is_null() || iid.is_null() {
            return E_POINTER_HR;
        }
        let wanted = &*iid;
        if *wanted == IID_IUNKNOWN
            || *wanted == IActivateAudioInterfaceCompletionHandler::IID
            || *wanted == IID_IAGILEOBJECT
        {
            add_ref(this);
            *interface = this;
            HRESULT(0)
        } else {
            *interface = std::ptr::null_mut();
            E_NOINTERFACE_HR
        }
    }

    unsafe extern "system" fn add_ref(this: *mut c_void) -> u32 {
        let me = &*(this as *const AgileCompletionHandler);
        me.ref_count.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn release(this: *mut c_void) -> u32 {
        let me = &*(this as *const AgileCompletionHandler);
        let prev = me.ref_count.fetch_sub(1, Ordering::Release);
        if prev == 1 {
            std::sync::atomic::fence(Ordering::Acquire);
            drop(Box::from_raw(this as *mut AgileCompletionHandler));
            0
        } else {
            prev - 1
        }
    }

    unsafe extern "system" fn activate_completed(
        this: *mut c_void,
        op_raw: *mut c_void,
    ) -> HRESULT {
        let me = &*(this as *const AgileCompletionHandler);
        let mut hr = HRESULT(-1);
        let mut unk_opt: Option<IUnknown> = None;

        if !op_raw.is_null() {
            if let Some(op) = IActivateAudioInterfaceAsyncOperation::from_raw_borrowed(&op_raw) {
                let _ = op.GetActivateResult(&mut hr, &mut unk_opt);
            }
        }

        let res = if hr.is_ok() {
            match unk_opt.and_then(|u| u.cast::<IAudioClient>().ok()) {
                Some(c) => Ok(c),
                None => Err(E_NOINTERFACE_HR),
            }
        } else {
            Err(hr)
        };

        if let Ok(mut guard) = me.tx.lock() {
            if let Some(tx) = guard.take() {
                let _ = tx.send(SendClient(res));
            }
        }
        HRESULT(0)
    }

    static HANDLER_VTBL: IActivateAudioInterfaceCompletionHandler_Vtbl =
        IActivateAudioInterfaceCompletionHandler_Vtbl {
            base__: IUnknown_Vtbl {
                QueryInterface: qi,
                AddRef: add_ref,
                Release: release,
            },
            ActivateCompleted: activate_completed,
        };

    #[repr(C)]
    struct RawPropVariantBlob {
        vt: u16,
        w_reserved1: u16,
        w_reserved2: u16,
        w_reserved3: u16,
        cb_size: u32,
        _pad: u32,
        p_blob_data: *mut u8,
    }

    unsafe {
        let _com = ComGuard(CoInitializeEx(None, COINIT_MULTITHREADED).is_ok());

        let mut activation_params = AUDIOCLIENT_ACTIVATION_PARAMS {
            ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
            Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
                ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                    TargetProcessId: target_pid,
                    ProcessLoopbackMode: PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE,
                },
            },
        };

        let prop_blob = RawPropVariantBlob {
            vt: 65, // VT_BLOB
            w_reserved1: 0,
            w_reserved2: 0,
            w_reserved3: 0,
            cb_size: std::mem::size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
            _pad: 0,
            p_blob_data: (&mut activation_params as *mut AUDIOCLIENT_ACTIVATION_PARAMS) as *mut u8,
        };

        let (tx, rx) = std::sync::mpsc::sync_channel::<SendClient>(1);
        let raw_handler = Box::into_raw(Box::new(AgileCompletionHandler {
            vtbl: &HANDLER_VTBL,
            ref_count: AtomicU32::new(1),
            tx: Mutex::new(Some(tx)),
        }));
        let handler: IActivateAudioInterfaceCompletionHandler =
            IActivateAudioInterfaceCompletionHandler::from_raw(raw_handler as *mut c_void);

        let prop_ptr =
            (&prop_blob as *const RawPropVariantBlob) as *const windows::core::PROPVARIANT;

        let op_res = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(prop_ptr),
            &handler,
        );
        let Ok(_async_op) = op_res else {
            return;
        };

        let Ok(SendClient(Ok(audio_client))) =
            rx.recv_timeout(std::time::Duration::from_millis(2500))
        else {
            return;
        };

        // Request 48,000 Hz 2-channel 32-bit IEEE Float (Windows auto-converts any app sample rate / 7.1 layout!)
        let wfx = WAVEFORMATEX {
            wFormatTag: 3, // WAVE_FORMAT_IEEE_FLOAT
            nChannels: 2,
            nSamplesPerSec: 48000,
            nAvgBytesPerSec: 48000 * 2 * 4,
            nBlockAlign: 8,
            wBitsPerSample: 32,
            cbSize: 0,
        };

        let flags = AUDCLNT_STREAMFLAGS_LOOPBACK
            | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
            | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;

        if audio_client
            .Initialize(AUDCLNT_SHAREMODE_SHARED, flags, 250_000, 0, &wfx, None)
            .is_err()
        {
            return;
        }

        let Ok(capture_client) = audio_client.GetService::<IAudioCaptureClient>() else {
            return;
        };

        if audio_client.Start().is_err() {
            return;
        }

        let mut empty_polls: u32 = 0;
        while !stop.load(Ordering::Relaxed) {
            let mut packet_len = match capture_client.GetNextPacketSize() {
                Ok(n) => n,
                Err(_) => break, // Target process exited or invalidated
            };

            if packet_len == 0 {
                empty_polls = empty_polls.saturating_add(1);
                let sleep_ms = if empty_polls > 25 {
                    12
                } else if empty_polls > 8 {
                    8
                } else {
                    4
                };
                std::thread::sleep(std::time::Duration::from_millis(sleep_ms));
                continue;
            }
            empty_polls = 0;

            while packet_len > 0 && !stop.load(Ordering::Relaxed) {
                let mut data_ptr: *mut u8 = std::ptr::null_mut();
                let mut num_frames: u32 = 0;
                let mut buf_flags: u32 = 0;

                if capture_client
                    .GetBuffer(&mut data_ptr, &mut num_frames, &mut buf_flags, None, None)
                    .is_err()
                {
                    break;
                }

                let silent = (buf_flags & (AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)) != 0;
                if num_frames > 0 && num_frames <= 48_000 {
                    if let Ok(mut q) = ring.lock() {
                        if silent || data_ptr.is_null() {
                            for _ in 0..num_frames {
                                q.push_back((0.0, 0.0));
                            }
                        } else {
                            let slice = std::slice::from_raw_parts(
                                data_ptr as *const f32,
                                (num_frames as usize) * 2,
                            );
                            for pair in slice.chunks_exact(2) {
                                let l = if pair[0].is_finite() {
                                    pair[0].clamp(-4.0, 4.0)
                                } else {
                                    0.0
                                };
                                let r = if pair[1].is_finite() {
                                    pair[1].clamp(-4.0, 4.0)
                                } else {
                                    0.0
                                };
                                q.push_back((l, r));
                            }
                        }
                        // Cap ring at ~50 ms (2400 frames) so lag never accumulates while leaving
                        // headroom for normal 20ms WASAPI loopback bursts + 10ms mixer ticks.
                        // Crossfade over 32 samples at the splice point so trims never pop.
                        if q.len() > 2400 {
                            let anchor = q.front().copied().unwrap_or((0.0, 0.0));
                            let drop_n = q.len().saturating_sub(960);
                            for _ in 0..drop_n {
                                q.pop_front();
                            }
                            let fade_len = 32.min(q.len());
                            for i in 0..fade_len {
                                let t = (i + 1) as f32 / (fade_len as f32 + 1.0);
                                let cur = q[i];
                                q[i] = (
                                    anchor.0 * (1.0 - t) + cur.0 * t,
                                    anchor.1 * (1.0 - t) + cur.1 * t,
                                );
                            }
                        }
                    }
                }

                let _ = capture_client.ReleaseBuffer(num_frames);
                packet_len = match capture_client.GetNextPacketSize() {
                    Ok(n) => n,
                    Err(_) => 0,
                };
            }
        }

        let _ = audio_client.Stop();
    }
}

#[cfg(not(windows))]
fn run_process_loopback_thread(
    _target_pid: u32,
    _ring: Arc<Mutex<VecDeque<(f32, f32)>>>,
    _stop: Arc<AtomicBool>,
) {
}
