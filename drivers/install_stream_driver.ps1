# Streamer Kit — Bundled WHQL Stream Audio Virtual Driver Silent Installer, Auto-Renamer & Bit-Perfect 48 kHz Syncer
# Safe to bundle and invoke from NSIS / InnoSetup / WiX installers or first-run provisioning.
param(
    [Alias("CustomName")]
    [string]$CustomDesc = "Stream Audio",
    [string]$CustomAdapter = "Streamer Kit"
)

$ErrorActionPreference = "Stop"

# Validate label inputs strictly before any elevation or Core Audio property writes
$CustomDesc = $CustomDesc.Trim()
$CustomAdapter = $CustomAdapter.Trim()
if ($CustomDesc -notmatch '^[A-Za-z0-9 _\-\(\)\./&\+]{1,64}$') {
    Write-Error "Invalid CustomDesc label: use 1-64 standard characters (letters, numbers, spaces, - _ . ( ) / & +)."
    exit 2
}
if ($CustomAdapter -notmatch '^[A-Za-z0-9 _\-\(\)\./&\+]{1,64}$') {
    Write-Error "Invalid CustomAdapter label."
    exit 2
}

# 1. Ensure Administrator privileges (standard Windows driver installation UAC prompt)
$isAdmin = ([Security.Principal.WindowsPrincipal] [Security.Principal.WindowsIdentity]::GetCurrent()).IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)
if (-not $isAdmin) {
    $psExe = Join-Path $env:SystemRoot "System32\WindowsPowerShell\v1.0\powershell.exe"
    $elevArgs = @(
        "-NoProfile",
        "-ExecutionPolicy", "Bypass",
        "-WindowStyle", "Hidden",
        "-File", ('"{0}"' -f $PSCommandPath),
        "-CustomDesc", ('"{0}"' -f $CustomDesc),
        "-CustomAdapter", ('"{0}"' -f $CustomAdapter)
    )
    $proc = Start-Process -FilePath $psExe -ArgumentList $elevArgs -Verb RunAs -Wait -PassThru
    exit $proc.ExitCode
}

# 2. Load C# Core Audio PolicyConfig helper (saves/restores defaults, renames cable, AND locks Render+Capture to identical 48 kHz PCM!)
Add-Type -TypeDefinition @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;

namespace StreamerKitAudio {
    [StructLayout(LayoutKind.Sequential)]
    public struct PROPERTYKEY {
        public Guid fmtid;
        public uint pid;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct PROPVARIANT_WSTR {
        public ushort vt;
        public ushort r1;
        public ushort r2;
        public ushort r3;
        public IntPtr pwszVal;
        public IntPtr pad;
    }

    [StructLayout(LayoutKind.Sequential)]
    public struct PROPVARIANT_UI4 {
        public ushort vt;
        public ushort r1;
        public ushort r2;
        public ushort r3;
        public uint ulVal;
        public uint pad1;
        public IntPtr pad2;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    public struct WAVEFORMATEX {
        public ushort wFormatTag;
        public ushort nChannels;
        public uint nSamplesPerSec;
        public uint nAvgBytesPerSec;
        public ushort nBlockAlign;
        public ushort wBitsPerSample;
        public ushort cbSize;
    }

    [StructLayout(LayoutKind.Sequential, Pack = 1)]
    public struct WAVEFORMATEXTENSIBLE {
        public WAVEFORMATEX Format;
        public ushort wValidBitsPerSample;
        public uint dwChannelMask;
        public Guid SubFormat;
    }

    [ComImport, Guid("870af99c-171d-4f9e-af0d-e63df40c2bc9")]
    internal class CPolicyConfigClient { }

    [ComImport, Guid("f8679f50-850a-41cf-9c72-430f290290c8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IPolicyConfig {
        int GetMixFormat([MarshalAs(UnmanagedType.LPWStr)] string dev, out IntPtr fmt);
        int GetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string dev, int def, out IntPtr fmt);
        int ResetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string dev);
        int SetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string dev, IntPtr pFmt, IntPtr mFmt);
        int GetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string dev, int def, out long defP, out long minP);
        int SetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string dev, ref long p);
        int GetShareMode([MarshalAs(UnmanagedType.LPWStr)] string dev, IntPtr mode);
        int SetShareMode([MarshalAs(UnmanagedType.LPWStr)] string dev, IntPtr mode);
        int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string dev, int bFx, ref PROPERTYKEY key, out PROPVARIANT_WSTR pv);
        int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string dev, int bFx, ref PROPERTYKEY key, ref PROPVARIANT_WSTR pv);
        int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string dev, int role);
        int SetEndpointVisibility([MarshalAs(UnmanagedType.LPWStr)] string dev, int vis);
    }

    [ComImport, Guid("f8679f50-850a-41cf-9c72-430f290290c8"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IPolicyConfigUi4 {
        int GetMixFormat([MarshalAs(UnmanagedType.LPWStr)] string dev, out IntPtr fmt);
        int GetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string dev, int def, out IntPtr fmt);
        int ResetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string dev);
        int SetDeviceFormat([MarshalAs(UnmanagedType.LPWStr)] string dev, IntPtr pFmt, IntPtr mFmt);
        int GetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string dev, int def, out long defP, out long minP);
        int SetProcessingPeriod([MarshalAs(UnmanagedType.LPWStr)] string dev, ref long p);
        int GetShareMode([MarshalAs(UnmanagedType.LPWStr)] string dev, IntPtr mode);
        int SetShareMode([MarshalAs(UnmanagedType.LPWStr)] string dev, IntPtr mode);
        int GetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string dev, int bFx, ref PROPERTYKEY key, out PROPVARIANT_UI4 pv);
        int SetPropertyValue([MarshalAs(UnmanagedType.LPWStr)] string dev, int bFx, ref PROPERTYKEY key, ref PROPVARIANT_UI4 pv);
        int SetDefaultEndpoint([MarshalAs(UnmanagedType.LPWStr)] string dev, int role);
        int SetEndpointVisibility([MarshalAs(UnmanagedType.LPWStr)] string dev, int vis);
    }

    [ComImport, Guid("BCDE0395-E52F-467C-8E3D-C4579291692E")]
    internal class MMDeviceEnumeratorComObject { }

    [ComImport, Guid("A95664D2-9614-4F35-A746-DE8DB63617E6"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IMMDeviceEnumerator {
        int EnumAudioEndpoints(int dataFlow, int dwStateMask, out IntPtr ppDevices);
        int GetDefaultAudioEndpoint(int dataFlow, int role, out IMMDevice ppEndpoint);
        int GetDevice([MarshalAs(UnmanagedType.LPWStr)] string pwstrId, out IMMDevice ppDevice);
    }

    [ComImport, Guid("D666063F-1587-4E43-81F1-B948E807363F"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IMMDevice {
        int Activate(ref Guid iid, int dwClsCtx, IntPtr pActivationParams, [MarshalAs(UnmanagedType.IUnknown)] out object ppInterface);
        int OpenPropertyStore(int stgmAccess, out IntPtr ppProperties);
        int GetId([MarshalAs(UnmanagedType.LPWStr)] out string ppstrId);
    }

    [ComImport, Guid("5CDF2C82-841E-4546-9722-0CF74078229A"), InterfaceType(ComInterfaceType.InterfaceIsIUnknown)]
    internal interface IAudioEndpointVolume {
        int RegisterControlChangeNotify(IntPtr pNotify);
        int UnregisterControlChangeNotify(IntPtr pNotify);
        int GetChannelCount(out uint pnChannelCount);
        int SetMasterVolumeLevel(float fLevelDB, ref Guid pguidEventContext);
        int SetMasterVolumeLevelScalar(float fLevel, ref Guid pguidEventContext);
        int GetMasterVolumeLevel(out float pfLevelDB);
        int GetMasterVolumeLevelScalar(out float pfLevel);
        int SetChannelVolumeLevel(uint nChannel, float fLevelDB, ref Guid pguidEventContext);
        int SetChannelVolumeLevelScalar(uint nChannel, float fLevel, ref Guid pguidEventContext);
        int GetChannelVolumeLevel(uint nChannel, out float pfLevelDB);
        int GetChannelVolumeLevelScalar(uint nChannel, out float pfLevel);
        int SetMute([MarshalAs(UnmanagedType.Bool)] bool bMute, ref Guid pguidEventContext);
        int GetMute([MarshalAs(UnmanagedType.Bool)] out bool pbMute);
    }

    public static class AudioProvisioner {
        private static readonly Guid KSDATAFORMAT_SUBTYPE_PCM = new Guid("00000001-0000-0010-8000-00aa00389b71");
        private static readonly Guid KSDATAFORMAT_SUBTYPE_IEEE_FLOAT = new Guid("00000003-0000-0010-8000-00aa00389b71");
        private static readonly Guid IID_IAudioEndpointVolume = new Guid("5CDF2C82-841E-4546-9722-0CF74078229A");

        public static string GetDefaultId(int flow, int role) {
            try {
                var en = (IMMDeviceEnumerator)(new MMDeviceEnumeratorComObject());
                IMMDevice dev;
                if (en.GetDefaultAudioEndpoint(flow, role, out dev) == 0 && dev != null) {
                    string id;
                    if (dev.GetId(out id) == 0) return id;
                }
            } catch { }
            return null;
        }

        public static void RestoreDefault(string id) {
            if (string.IsNullOrEmpty(id)) return;
            try {
                var pc = (IPolicyConfig)(new CPolicyConfigClient());
                pc.SetDefaultEndpoint(id, 0);
                pc.SetDefaultEndpoint(id, 1);
                pc.SetDefaultEndpoint(id, 2);
            } catch { }
        }

        public static bool RenameEndpoint(string endpointId, string desc, string adapter) {
            try {
                var pc = (IPolicyConfig)(new CPolicyConfigClient());
                var kDesc = new PROPERTYKEY { fmtid = new Guid("a45c254e-df1c-4efd-8020-67d146a850e0"), pid = 2 };
                var kIface = new PROPERTYKEY { fmtid = new Guid("b3f8fa53-0004-438e-9003-51a46e139bfc"), pid = 6 };

                IntPtr pDesc = Marshal.StringToCoTaskMemUni(desc);
                var pvDesc = new PROPVARIANT_WSTR { vt = 31, pwszVal = pDesc };
                int hr1 = pc.SetPropertyValue(endpointId, 0, ref kDesc, ref pvDesc);
                Marshal.FreeCoTaskMem(pDesc);

                if (!string.IsNullOrEmpty(adapter)) {
                    IntPtr pAdap = Marshal.StringToCoTaskMemUni(adapter);
                    var pvAdap = new PROPVARIANT_WSTR { vt = 31, pwszVal = pAdap };
                    pc.SetPropertyValue(endpointId, 0, ref kIface, ref pvAdap);
                    Marshal.FreeCoTaskMem(pAdap);
                }
                return hr1 == 0;
            } catch {
                return false;
            }
        }

        private static WAVEFORMATEXTENSIBLE MakeExtensibleFormat(uint sr, ushort ch, ushort containerBits, ushort validBits, Guid subFormat) {
            ushort blockAlign = (ushort)(ch * (containerBits / 8));
            return new WAVEFORMATEXTENSIBLE {
                Format = new WAVEFORMATEX {
                    wFormatTag = 0xFFFE,
                    nChannels = ch,
                    nSamplesPerSec = sr,
                    nAvgBytesPerSec = sr * blockAlign,
                    nBlockAlign = blockAlign,
                    wBitsPerSample = containerBits,
                    cbSize = 22
                },
                wValidBitsPerSample = validBits,
                dwChannelMask = (uint)(ch == 1 ? 4 : 3),
                SubFormat = subFormat
            };
        }

        private static WAVEFORMATEX MakePlainPcmFormat(uint sr, ushort ch, ushort bits) {
            ushort blockAlign = (ushort)(ch * (bits / 8));
            return new WAVEFORMATEX {
                wFormatTag = 1,
                nChannels = ch,
                nSamplesPerSec = sr,
                nAvgBytesPerSec = sr * blockAlign,
                nBlockAlign = blockAlign,
                wBitsPerSample = bits,
                cbSize = 0
            };
        }

        private static bool TryApplyFormatToAll(IPolicyConfig pc, string[] endpointIds, IntPtr pDevFmt, IntPtr pMixFmt) {
            bool allOk = true;
            foreach (var id in endpointIds) {
                int hr = pc.SetDeviceFormat(id, pDevFmt, pMixFmt);
                if (hr != 0) {
                    hr = pc.SetDeviceFormat(id, pDevFmt, IntPtr.Zero);
                }
                if (hr != 0) {
                    allOk = false;
                }
            }
            return allOk;
        }

        // VB-Audio Hi-Fi Cable has NO internal Sample Rate Converter (SRC).
        // If Playback (Render) and Recording (Capture) differ in sample rate or bit depth,
        // Hi-Fi Cable drops buffer frames periodically ("tap tap tap" clicking sound).
        // Locking BOTH endpoints to the exact same 48,000 Hz 2ch PCM + 48 kHz Float mix format
        // and disabling Exclusive Mode / SysFx completely eliminates clicking/tapping.
        public static bool ConfigureBitPerfect48k(string[] endpointIds) {
            if (endpointIds == null || endpointIds.Length == 0) return false;
            try {
                var pc = (IPolicyConfig)(new CPolicyConfigClient());
                var pcUi4 = (IPolicyConfigUi4)pc;

                var mix48 = MakeExtensibleFormat(48000, 2, 32, 32, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT);
                IntPtr pMix = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(WAVEFORMATEXTENSIBLE)));
                Marshal.StructureToPtr(mix48, pMix, false);

                bool synced = false;
                try {
                    // Try identical 48 kHz 2ch candidates in order: 24-bit packed -> 24-in-32 -> 16-bit ext -> 16-bit plain PCM
                    var extCandidates = new WAVEFORMATEXTENSIBLE[] {
                        MakeExtensibleFormat(48000, 2, 24, 24, KSDATAFORMAT_SUBTYPE_PCM),
                        MakeExtensibleFormat(48000, 2, 32, 24, KSDATAFORMAT_SUBTYPE_PCM),
                        MakeExtensibleFormat(48000, 2, 16, 16, KSDATAFORMAT_SUBTYPE_PCM)
                    };

                    IntPtr pDevExt = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(WAVEFORMATEXTENSIBLE)));
                    try {
                        foreach (var cand in extCandidates) {
                            Marshal.StructureToPtr(cand, pDevExt, false);
                            if (TryApplyFormatToAll(pc, endpointIds, pDevExt, pMix)) {
                                synced = true;
                                break;
                            }
                        }
                    } finally {
                        Marshal.FreeHGlobal(pDevExt);
                    }

                    if (!synced) {
                        var plain16 = MakePlainPcmFormat(48000, 2, 16);
                        IntPtr pDevPlain = Marshal.AllocHGlobal(Marshal.SizeOf(typeof(WAVEFORMATEX)));
                        try {
                            Marshal.StructureToPtr(plain16, pDevPlain, false);
                            synced = TryApplyFormatToAll(pc, endpointIds, pDevPlain, pMix);
                        } finally {
                            Marshal.FreeHGlobal(pDevPlain);
                        }
                    }
                } finally {
                    Marshal.FreeHGlobal(pMix);
                }

                // Disable Windows Audio Enhancements (SysFx) & Exclusive Mode so no app can alter sample rate mid-stream
                var kDisableSysFx = new PROPERTYKEY { fmtid = new Guid("1da5d803-d492-4edd-8c23-e0c0ffee7f0e"), pid = 5 };
                var kAllowExcl = new PROPERTYKEY { fmtid = new Guid("b3f8fa53-0004-438e-9003-51a46e139bfc"), pid = 3 };
                var kExclPrio = new PROPERTYKEY { fmtid = new Guid("b3f8fa53-0004-438e-9003-51a46e139bfc"), pid = 4 };

                var pvOne = new PROPVARIANT_UI4 { vt = 19, ulVal = 1 };
                var pvZero = new PROPVARIANT_UI4 { vt = 19, ulVal = 0 };

                var en = (IMMDeviceEnumerator)(new MMDeviceEnumeratorComObject());
                foreach (var id in endpointIds) {
                    try {
                        pcUi4.SetPropertyValue(id, 1, ref kDisableSysFx, ref pvOne);
                        pcUi4.SetPropertyValue(id, 0, ref kAllowExcl, ref pvZero);
                        pcUi4.SetPropertyValue(id, 0, ref kExclPrio, ref pvZero);
                    } catch { }

                    // Ensure 100% unity gain & unmuted on both cable ends
                    try {
                        IMMDevice dev;
                        if (en.GetDevice(id, out dev) == 0 && dev != null) {
                            object obj;
                            Guid iid = IID_IAudioEndpointVolume;
                            if (dev.Activate(ref iid, 23, IntPtr.Zero, out obj) == 0 && obj != null) {
                                var vol = (IAudioEndpointVolume)obj;
                                Guid ctx = Guid.Empty;
                                vol.SetMute(false, ref ctx);
                                vol.SetMasterVolumeLevelScalar(1.0f, ref ctx);
                            }
                        }
                    } catch { }
                }

                return synced;
            } catch {
                return false;
            }
        }
    }
}
"@

function Find-HiFiCableEndpoints {
    $found = New-Object System.Collections.Generic.List[string]
    foreach ($flowInfo in @(@{Flow="Render"; Prefix="0.0.0.00000000"}, @{Flow="Capture"; Prefix="0.0.1.00000000"})) {
        $flow = $flowInfo.Flow
        $prefix = $flowInfo.Prefix
        Get-ChildItem "HKLM:\SOFTWARE\Microsoft\Windows\CurrentVersion\MMDevices\Audio\$flow\*" -ErrorAction SilentlyContinue | ForEach-Object {
            $state = $_.GetValue("DeviceState")
            if ($state -ne 1) { return }
            $guidName = $_.PSChildName
            $propPath = Join-Path $_.PSPath "Properties"
            if (Test-Path $propPath) {
                $p = Get-ItemProperty $propPath -ErrorAction SilentlyContinue
                $drv = "$($p.'{b3f8fa53-0004-438e-9003-51a46e139bfc},6')"
                $dsc = "$($p.'{a45c254e-df1c-4efd-8020-67d146a850e0},2')"
                if ($drv -match "Virtual Cable|^Streamer Kit Mic$") { return }
                if ($dsc -match "^CABLE (Input|Output|In 16)") { return }
                if ($drv -match "VB-Audio Hi-Fi|Hi-Fi Cable|^Streamer Kit$|^Streamer Kit Stream$" -or $dsc -match "Hi-Fi Cable") {
                    $found.Add("{$prefix}.$guidName")
                }
            }
        }
    }
    return $found.ToArray()
}

# 3. Snapshot user's current Default Headphones & Default Physical Mic BEFORE installing virtual driver!
$origRenderConsole = [StreamerKitAudio.AudioProvisioner]::GetDefaultId(0, 0)
$origCaptureConsole = [StreamerKitAudio.AudioProvisioner]::GetDefaultId(1, 0)

# 4. Install WHQL-signed Hi-Fi Cable silently if not already present
$setupExe = Join-Path $PSScriptRoot "stream-cable\HiFiCableAsioBridgeSetup.exe"
$existingEndpoints = Find-HiFiCableEndpoints
$alreadyPresent = ($existingEndpoints.Length -ge 2)

$setupExitCode = 0
if (-not $alreadyPresent) {
    if (-not (Test-Path $setupExe)) {
        Write-Error "Bundled Hi-Fi Cable driver installer not found at $setupExe"
        exit 3
    }
    $setupProc = Start-Process -FilePath $setupExe -ArgumentList "-i -H -n" -WorkingDirectory (Split-Path $setupExe) -WindowStyle Hidden -Wait -PassThru
    $setupExitCode = $setupProc.ExitCode
    # Wait up to 10 seconds for Windows PnP to enumerate BOTH Render & Capture endpoints
    for ($attempt = 0; $attempt -lt 20; $attempt++) {
        Start-Sleep -Milliseconds 500
        $existingEndpoints = Find-HiFiCableEndpoints
        if ($existingEndpoints.Length -ge 2) { break }
    }
}

# 5. IMMEDIATELY restore original Default Headphones & Default Mic so sound NEVER cuts out!
[StreamerKitAudio.AudioProvisioner]::RestoreDefault($origRenderConsole)
[StreamerKitAudio.AudioProvisioner]::RestoreDefault($origCaptureConsole)

# 6. Pre-rename AND lock BOTH Render & Capture endpoints to bit-perfect 48,000 Hz 2ch PCM (eliminates Hi-Fi Cable "tap tap tap"!)
$targetEndpoints = Find-HiFiCableEndpoints
$syncOk = $false
if ($targetEndpoints.Length -gt 0) {
    foreach ($epId in $targetEndpoints) {
        [StreamerKitAudio.AudioProvisioner]::RenameEndpoint($epId, $CustomDesc, $CustomAdapter) | Out-Null
    }
    $syncOk = [StreamerKitAudio.AudioProvisioner]::ConfigureBitPerfect48k($targetEndpoints)
}

# Re-verify defaults one final time
[StreamerKitAudio.AudioProvisioner]::RestoreDefault($origRenderConsole)
[StreamerKitAudio.AudioProvisioner]::RestoreDefault($origCaptureConsole)

if ($targetEndpoints.Length -eq 0) {
    Write-Error "No Stream Audio / Hi-Fi Cable endpoints were detected after installation (setup exit code: $setupExitCode)."
    exit 4
}
if (-not $syncOk) {
    Write-Error "Virtual cable installed, but 48 kHz bit-perfect format sync failed."
    exit 5
}
exit 0
