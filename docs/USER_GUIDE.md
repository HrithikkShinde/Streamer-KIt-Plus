# Streamer Kit — Complete New User Guide

Welcome to **Streamer Kit**! This guide walks you step-by-step through installing the app on **Windows 10/11** or **Linux (PipeWire & PulseAudio)**, setting up virtual audio routing, configuring your mic and mixer, connecting OBS / Meld Studio and Discord, and troubleshooting common audio issues. Linux-specific notes are called out inline with a **Linux:** badge; everything else applies to both platforms.

---

## Table of Contents
1. [Installation & First Launch](#1-installation--first-launch)
2. [Virtual Audio Cable Setup](#2-virtual-audio-cable-setup)
3. [Tab 1: AI Mic Filter](#3-tab-1-ai-mic-filter)
4. [Tab 2: Audio Router (Dual-Mix & VOD Split)](#4-tab-2-audio-router-dual-mix--vod-split)
5. [Tab 3: Stream Chat & Smart Ghost HUD](#5-tab-3-stream-chat--smart-ghost-hud)
6. [Tab 4: Now Playing Overlay](#6-tab-4-now-playing-overlay)
7. [Streamer Mode & Discord Auto-Sync](#7-streamer-mode--discord-auto-sync)
8. [App Settings, Updates, Rollback & Cloud Backup](#8-app-settings-updates-rollback--cloud-backup)
9. [Global Hotkeys Reference](#9-global-hotkeys-reference)
10. [Troubleshooting](#10-troubleshooting)

---

## 1. Installation & First Launch

### Choosing the Right Download
Windows (`v0.1.*`) and Linux (`linux-v0.1.*`) ship as **separate releases**:
- **[Latest Windows Release](https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases/latest)**
- **[Latest Linux Release](https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases/tag/linux-latest)**
- **[All Releases (Windows & Linux)](https://github.com/HrithikkShinde/Streamer-KIt-Plus/releases)**

Your in-app updater automatically checks and installs the latest versioned release matching your OS.

**Windows — two `.exe` files:**
- **`StreamerKit-Setup-x.x.x.exe` (Recommended):** Standard Windows installer. Creates Start Menu/Desktop shortcuts, supports one-click in-app updates and rollback, and cleanly replaces previous versions.
- **`StreamerKit.exe` (Portable):** Runs directly without installation. Great for testing or USB drives, but you must install a virtual audio cable manually.

> **Windows SmartScreen notice:** Because Streamer Kit is an open-source indie app without a paid EV code-signing certificate, Windows may show *"Windows protected your PC"*. Click **More info** -> **Run anyway**.

**Linux — pick the package format for your distro:**
- **`.AppImage` (Recommended):** universal — works on every distro. Make it executable and run it; no root required. 1-click in-app updates replace it **atomically in-place with no password prompt** (`$APPIMAGE` swap + relaunch).
- **`.deb`:** Debian, Ubuntu, PikaOS, Pop!_OS, Linux Mint — `sudo apt install ./streamer-kit_*.deb`. In-app updates run `pkexec apt-get install -y --reinstall` (native GUI password prompt) and relaunch.
- **`.rpm`:** Fedora, Bazzite, Nobara, openSUSE — `sudo dnf install streamer-kit-*.rpm`. In-app updates run `pkexec dnf install -y` and relaunch.

All Linux updates verify the official **SHA-256 digest** before installing.

### Single-Instance & System Tray
- Streamer Kit enforces a **single running instance** — clicking your pinned taskbar icon or desktop shortcut while it is already running simply brings the existing window back to the front (never spawns duplicate tray icons). **Linux:** enforced with a `flock` lock at `$XDG_RUNTIME_DIR/streamer-kit-<uid>.lock`.
- Closing the window hides it to the **System Tray** by default so your AI Mic, Audio Router, and Ghost Chat HUD keep running seamlessly. Right-click the tray icon to toggle Streamer Mode, Ghost HUD, 80% Mic Lock, or **Quit**. **Linux:** tray via `libayatana-appindicator3`; the hide is Wayland-safe (with a minimize fallback if your compositor refuses to hide).
- **Linux desktop integration:** config lives in `~/.config/streamer-kit/`, and "Launch at startup" writes `~/.config/autostart/streamer-kit.desktop` (launches with `--autostart`).

### The Pre-Stream Flight Check Bar
At the top of the app you will see live status badges:
- **AI Mic** (`Live` / `Muted` / `Stopped` + live pipeline latency in ms)
- **HW Mic** (current Windows physical mic gain % and lock status)
- **Stream Mix** (whether your Audio Router stream output is active)
- **Ghost HUD** (capture-hidden protection indicator)
- **Chats** (number of connected live chat platforms)
- **Streamer Mode** button (one-click toggle + Discord sync)

---

## 2. Virtual Audio Cable Setup

### Windows — Install VB-Audio Virtual Cable
Windows apps cannot hear Streamer Kit's processed microphone audio unless you route the processed output into a **virtual audio cable**.

1. Download and install **VB-Audio Virtual Cable** (free):  
   **[https://vb-audio.com/Cable/](https://vb-audio.com/Cable/)**
2. Extract the zip, right-click **`VBCABLE_Setup_x64.exe`**, and choose **Run as administrator**.
3. Restart Windows after installation.
4. Keep your **Windows Default Output** set to your normal headphones/speakers — **do not** set VB-Cable as your default speakers.

### Linux — Nothing to Install (Zero Drivers)
**Linux:** there is **no VB-Audio step and no driver install on Linux**. Streamer Kit auto-creates its virtual devices natively in userspace via `pactl` on PipeWire (`pipewire-pulse`) or PulseAudio at startup — no root, no reboot:

- **Mic devices:** `Streamer_Kit_Mic_Sink` (choose as **Out** in Streamer Kit) → `Streamer_Kit_Mic` (choose as your **Microphone** in Discord, OBS, games).
- **Stream audio device:** `Streamer_Kit_Stream_Mix` — capture **`Monitor of Streamer_Kit_Stream_Mix`** in OBS to receive your Dual-Mix stream/VOD audio.
- A built-in **3-second hotplug & profile watcher** auto-refreshes the device dropdowns whenever you plug in a USB mic or switch Sound profiles.

### Golden Rule for Multiple Cables
- **Never** send both **AI Mic Filter** and **Audio Router** to the *exact same* virtual cable at the same time — Streamer Kit will automatically protect against collisions, so keep **AI Mic Filter** on `CABLE Input (VB-Audio Virtual Cable)` and connect **Audio Router** to OBS/Meld Studio using either a separate virtual cable (e.g., VB-Audio Hi-Fi Cable) or Streamer Kit's built-in **Browser Source Audio** URLs. On Linux this is automatic: mic goes to `Streamer_Kit_Mic`, stream mix goes to `Streamer_Kit_Stream_Mix`.

---

## 3. Tab 1: AI Mic Filter

This tab cleans and polishes your microphone in real time before Discord, OBS, Meld Studio, or games ever hear it.

### Step-by-Step Setup
1. **Input Device:** Choose your real physical microphone (e.g., Fifine, HyperX, Shure, Yeti, or headset mic).
2. **Output Device:** Choose **`CABLE Input (VB-Audio Virtual Cable)`** on Windows, or **`Streamer_Kit_Mic_Sink`** on Linux.
3. Turn on **Auto-Start** if you want the AI Mic to start automatically every time Streamer Kit opens.
4. Click **Start AI Mic**.
5. **Select your virtual mic in other apps:**
   - **Discord:** *User Settings -> Voice & Video -> Input Device* -> **`CABLE Output (VB-Audio Virtual Cable)`** on Windows or **`Streamer_Kit_Mic`** on Linux. Turn **OFF** Discord's Krisp / Noise Suppression and Echo Cancellation so you don't double-process your voice.
   - **OBS / Meld Studio:** Set your Mic/Aux input to **`CABLE Output (VB-Audio Virtual Cable)`** on Windows or **`Streamer_Kit_Mic`** on Linux.

> **Linux:** the audio engine is identical — the same **3 AI engines (`DeepFilterNet3`, `Hush Vani`, `RNNoise`)** and the same **9-stage broadcast DSP chain**, fed by direct 48 kHz F32 `libpulse-simple` capture over PipeWire/PulseAudio with a **+6 dB pre-DSP input trim**, giving **0 underruns and 0 speaker echo** without any driver or root access.

### Tuning Your Voice
- **Presets Bar:** Start with a built-in Sonar-style preset (**Broadcast Low Pitch**, **Clarity High Pitch**, **Deep Voice**, **Flat**, etc.). You can favorite presets or click **Save Custom** after customizing.
- **Live Monitor (`Hear Myself`):** Click **Hear Myself** to listen to your real-time processed AI Mic directly in your headphones/speakers while tweaking EQ, warmth, or gate settings (click **Stop Hearing** anytime when done).
- **Broadcast Studio Polish:**
  - **24 dB Sub-Rumble Low-Cut:** Removes desk thumps, AC rumble, and PC fan hum below ~85 Hz. Keep **ON**.
  - **SM7B Capsule & Warmth:** Adds warm podcast chest tone and tames harsh condenser brightness (`35%–55%` is a great starting range).
  - **dbx-902 De-Esser:** Softens sharp `"S"` and `"SH"` sounds (`45%–60%`).
  - **Gentle LUFS Auto-Leveler:** Keeps your volume steady whether you lean in or lean back, while freezing gain during silence so room noise is never boosted (`-18` to `-16 LUFS` recommended).
- **10-Band Parametric EQ:** Drag dots directly on the graph to shape your voice, or click **Reset Flat**.
- **Clearcast AI + Hush Speaker Isolation:**
  - **Studio (`DeepFilterNet3` 48 kHz):** Highest quality noise cancellation for fans, AC, and background chatter.
  - **Lite (`RNNoise` 10 ms):** Ultra-low-latency mode (~10 ms algorithmic latency) for competitive gaming or lower-end CPUs.
- **5 ms Lookahead Expander / Noise Gate:** Enable **Automatically compute threshold** and **Hush Primary-Speaker Lock** to reject keyboard clicks, breaths, and distant voices without chopping off the ends of your words.
- **80% Hardware Mic Volume Lock:** Prevents Windows, Discord, or games from randomly cranking your USB mic gain to 100% (which causes clipping). Adjust the target % anytime with the slider. On Linux the same guard is enforced via `pactl get/set-source-volume` on your source mic.

### Live Latency Bar
The telemetry bar displays your real-time pipeline latency (`In` + `DSP` + `Algo` + `Out`).
- **Healthy:** Low latency, zero buildup.
- **Resync button:** If your audio ever feels delayed after a Windows audio change, click **Resync** to cleanly reset buffers and resync the audio engines without restarting the app.

---

## 4. Tab 2: Audio Router (Dual-Mix & VOD Split)

Control what **you** hear in your headphones independently from what **your stream** and **VOD** hear.

### Routing Apps
1. Streamer Kit uses **strict manual opt-in** — it never hijacks apps you didn't choose.
2. Under **Game**, **Voice Chat**, **Music**, or **Browser**, click **`+ App`** and pick a running app (e.g., your game, Discord, Spotify, Chrome). **Linux:** running apps (including Flatpak apps) are discovered per-stream via `pactl list sink-inputs`.
3. Use the **You** fader to adjust headphone volume and the **Stream** fader to adjust audience volume independently.
4. Click the **VOD** pill at the bottom of a channel (for example, on **Music**) to switch it to **Excluded from VOD** so copyright music plays live on stream without being saved to your Twitch VOD track. **Linux:** the Dual-Mix VOD split physically moves the offending app's stream with `move-sink-input` into the VOD-excluded sink.
5. Toggle **Auto-Duck Music** on the Master Bus to automatically dip music by `-8 dB` whenever you speak into your AI Mic.
6. Use **Privacy Shield** to instantly mute all routed desktop audio on stream while still hearing everything in your headphones.

### Sending the Mix to OBS or Meld Studio
Click **Connect to OBS / Meld** at the top of the Audio Router tab and choose the method you prefer:

- **Option A — Browser Source Audio (Easiest, Zero Extra Drivers):**
  1. Add a **Browser Source** in OBS or Meld Studio.
  2. Paste **`http://127.0.0.1:17890/overlay/stream-audio`** (and optionally a second Browser Source with **`http://127.0.0.1:17890/overlay/vod-audio`** routed to your VOD audio track).
  3. Enable **"Control audio via OBS"** in the Browser Source properties so it shows up in your OBS Audio Mixer.
- **Option B — Dedicated Virtual Cable:**
  1. Select a separate virtual cable (not the one used by your AI Mic) in the **Out:** dropdown.
  2. Add that cable as an Audio Input Capture in OBS / Meld Studio.
- **Option C — OBS WebSocket Sync:**
  - Connect to your local OBS WebSocket (default port `4455`) to auto-create the browser audio sources in one click.
- **Linux (built-in virtual sink):** Add **`Monitor of Streamer_Kit_Stream_Mix`** as an Audio Input Capture in OBS — no Browser Source or extra cable needed.

### Discord Stream — IEM Headphone Pad (Fixing Quiet Discord Streams)
If you use sensitive **IEMs** or a high-gain motherboard headphone amp, turning your browser down to `10%–20%` makes it comfortable for your ears, **but makes your Discord Go Live stream whisper-quiet for friends** (because Discord captures audio *after* per-app volume).

1. Click **`Discord IEM Pad`** in the top Audio Router toolbar.
2. Choose which strips stay locked at **100%** for Discord (default: **Browser**, plus optional **Game** / **Music**).
3. Click **Enable Discord IEM Pad** and adjust the **IEM Ear Attenuation** slider (e.g., `-12 dB` to `-30 dB`) until your headphones feel comfortable.
4. Keep your YouTube / browser player at **100%** — Discord captures full, loud audio for your friends while Streamer Kit lowers your physical headphone DAC afterward (and automatically rebalances Voice Chat so friends stay clear). On Linux the attenuation is applied with `pactl set-sink-volume` on your hardware headphone sink.
5. When you turn **IEM Pad** off or exit Streamer Kit, your exact normal Windows headphone volume is automatically restored (on Linux, your saved sink volume is restored the same way).

---

## 5. Tab 3: Stream Chat & Smart Ghost HUD

Read **Twitch, YouTube Horizontal, YouTube Vertical (Shorts), and Kick** chat in one place — even on a single monitor!

### Connecting Platforms
1. Enter your **Twitch** channel name/URL, **YouTube Live** or **Shorts** stream URL, and/or **Kick** channel name.
2. Enter your **Streamer Name** so `@mentions` highlight properly.
3. Click **Connect Chat**.

### Using the Single-Monitor Smart Ghost HUD
- Press **`Alt + G`** to toggle the transparent Ghost HUD on top of your game.
- **Hidden from Stream:** Protected with Windows `WDA_EXCLUDEFROMCAPTURE`, so it stays **invisible** to OBS/Meld Display Capture and Game Capture. **Wayland note:** capture-exclusion and the cursor-hover auto-dodge are **Windows/X11-only** (Wayland's security model forbids them). On Wayland, keep chat off-stream by using **OBS Window/Game Capture** instead of Display Capture, or add the built-in OBS Browser Source `http://127.0.0.1:17890/overlay/chat`.
- **Move & Resize:** Press **`Alt + L`** to unlock the HUD, drag it to your favorite corner, then press **`Alt + L`** again to lock click-through mode so your mouse never accidentally clicks chat in-game. Global hotkeys require Windows or X11 — on Wayland use the on-screen Streamer Mode / HUD buttons.
- **Cursor-Hover Auto-Dodge:** If your crosshair/cursor moves over the HUD, it fades out of your way automatically.
- **Auto-Fade & History Peek:** Messages fade out after your chosen timer (`5s–60s`). Press **`Alt + C`** anytime to peek at recent chat for 10 seconds.

### Audio Cues, Whisper TTS & Spam Filters
- **Private Headphone Chimes:** Choose **Wake-Up** (chimes only after 20s+ of quiet chat or an `@mention`), **Mentions Only**, or **All Messages**.
- **Whisper TTS:** Optionally reads incoming chat or mentions aloud privately in your headphones.
- **Moderation Filters:** Hide common bots (`Nightbot`, `StreamElements`, etc.), hide `!commands`, block links, block ALL-CAPS spam, or add custom blocked words/users.
- **On-Stream Chat Overlay (OBS / Meld):** Add a Browser Source pointing to **`http://127.0.0.1:17890/overlay/chat`** to display merged multi-platform chat to your viewers.

---

## 6. Tab 4: Now Playing Overlay

Automatically detects the song playing in **Spotify**, **YouTube Music**, or any browser/app — via Windows Media Controls (GSMTC) on Windows and via native **Linux MPRIS2 D-Bus** on Linux (Spotify, Firefox, Chromium, VLC, YouTube Music). No API keys, logins, or extensions on either platform.

1. Play a song in Spotify or YouTube Music.
2. Choose a source filter (`Music Only`, `Spotify`, `YouTube Music`, or `All Media`).
3. Pick a visual style: **Glass Card**, **Compact Pill**, or **Spinning Vinyl**.
4. Toggle **Hide when paused**, **Show progress bar**, or **Show platform badge**.
5. Copy **`http://127.0.0.1:17890/overlay/now-playing`** and add it as a **Browser Source** in OBS or Meld Studio (recommended size: `460 x 140`).

---

## 7. Streamer Mode & Discord Auto-Sync

Streamer Mode lets you flip into live-ready privacy with one click (top bar **Streamer Mode** button) or **`Alt + S`**.

### One-Time Discord Setup (15 Seconds)
Discord does not expose a local API for toggling Streamer Mode from outside, so Streamer Kit triggers Discord's built-in **Toggle Streamer Mode** keybind automatically (on Linux, Discord/OBS processes are auto-detected via `/proc`, and the keybind auto-fill types the combo using `xdotool` — install it with `sudo apt install xdotool`):

1. Open **App Settings -> Streamer Mode & Discord Auto-Sync**.
2. Pick a conflict-free hotkey combo (default: **`Ctrl+Shift+Alt+F9`**).
3. Open **Discord -> User Settings -> Keybinds -> Add a Keybind**.
4. Set **Action** to **`Toggle Streamer Mode`**.
5. In Streamer Kit, click **Auto-Fill in 3s**, immediately click Discord's **"Record Keybind"** box, and wait 3 seconds — Streamer Kit types the exact combo into Discord for you.
6. Done! Clicking **Streamer Mode** or pressing **`Alt + S`** now toggles Discord Streamer Mode automatically.
7. *(Optional)* Enable **Auto-Detect OBS / Meld Studio** if you want Streamer Mode to engage automatically whenever OBS or Meld Studio is running.

---

## 8. App Settings, Updates, Rollback & Cloud Backup

Click **App Settings** at the **bottom-left** of the sidebar (it highlights green with an **Update** badge whenever a newer GitHub release is available):

- **Window & Tray:** Configure Close-to-Tray, Minimize-to-Tray, Always-Hide-from-Taskbar (Windows/X11 only), Start Minimized, and Launch at Startup (Windows Startup registration; on Linux an XDG `.desktop` entry in `~/.config/autostart/`).
- **Audio Engine Stability:**
  - **Ultra-Low Latency Mode:** Keeps WASAPI buffers tight for responsive monitoring and voice chat.
  - **USB Unplug Hardware Auto-Reconnect:** Disabled by default so Windows sleep/wake events never unexpectedly reset your mic. Turn on if you frequently unplug/replug a USB mic mid-session.
  - **Linux:** a built-in 3-second PipeWire/PulseAudio hotplug & profile watcher keeps the mic/router dropdowns in sync when you plug USB devices or switch Sound profiles.
- **Updates & Rollback:**
  - **Windows:** Click the refresh icon or **Update & Restart** — Streamer Kit streams the setup installer, verifies its official **SHA-256 checksum**, flushes your backup, cleanly shuts down audio/chat sessions, and runs the installer.
  - **Linux:** the 1-click updater checks the latest GitHub Release, verifies the **SHA-256 digest**, and auto-picks your package format: **`.AppImage`** is replaced atomically in-place and relaunched (**no password**); **`.deb` / `.rpm`** install via `pkexec apt-get install -y --reinstall` / `pkexec dnf install -y` (native GUI password prompt) and relaunch.
  - Need to revert a build? Expand **Rollback (2)** to roll back up to **2 recent versions** in one click, or click **Releases** to browse older archives on GitHub.
- **Backup & Cloud Folder Sync (`.json`):**
  - Click **Export .json** / **Restore .json** to back up or migrate your entire setup (AI Mic presets, Audio Router strips, Chat settings, Now Playing theme, and App Settings).
  - Or enter a synced local folder (such as `G:\My Drive\StreamerKit` or OneDrive) and click **Save** to automatically write `streamer-kit-backup.json` on every clean exit.

---

## 9. Global Hotkeys Reference

Global hotkeys are registered natively on Windows and X11; **Wayland's security model does not allow global hotkeys**, so on Wayland use the on-screen Streamer Mode / HUD buttons and the OBS Browser Source overlays instead.

| Hotkey | Function |
| --- | --- |
| **`Alt + M`** | Panic / Cough Mute AI Mic (plays private confirmation beep) |
| **`Alt + S`** | Toggle Streamer Mode & sync Discord Streamer Mode |
| **`Alt + G`** | Show / Hide Smart Ghost Chat HUD |
| **`Alt + L`** | Toggle Move / Lock mode on Ghost Chat HUD |
| **`Alt + C`** | Peek at recent chat history for 10 seconds |

---

## 10. Troubleshooting

### Discord or OBS cannot hear my microphone
- Confirm **AI Mic Filter** is **Running** (green indicator) and not muted (`Alt + M`).
- Confirm **AI Mic Output** is set to `CABLE Input (VB-Audio Virtual Cable)` (Windows) or `Streamer_Kit_Mic_Sink` (Linux).
- Confirm **Discord / OBS Input** is set to `CABLE Output (VB-Audio Virtual Cable)` (Windows) or `Streamer_Kit_Mic` (Linux).
- In Windows **Sound Settings -> Recording**, verify `CABLE Output` is enabled and not muted (Linux: verify `Streamer_Kit_Mic` is not muted in your sound settings).

### My audio sounds robotic, crackly, or pitched weirdly on a virtual cable
- Mismatched sample rates (e.g., 44.1 kHz vs 48 kHz) between Render and Capture endpoints cause distortion.
- In **Audio Router**, click **Repair 48 kHz Sync**, or open Windows Sound Control Panel (`mmsys.cpl`) and set both **CABLE Input** (Playback) and **CABLE Output** (Recording) to **2 channel, 16-bit or 24-bit, 48000 Hz (Studio Quality)**.

### Audio feels delayed (1–2 seconds behind)
- Click **Resync** on the Live Latency bar in **AI Mic Filter** (or in **App Settings**).
- Make sure **Ultra-Low Latency Mode** is enabled in **App Settings**.
- If your CPU is heavily loaded in-game, switch Clearcast AI from **Studio (DeepFilterNet3)** to **Lite (RNNoise 10 ms)** for ultra-low latency.

### I can't click or drag the Ghost Chat HUD
- By design, the HUD is click-through so it never steals focus from your game. Press **`Alt + L`** to unlock dragging, move it where you want, and press **`Alt + L`** again to lock it back.

### My USB mic keeps dropping to 100% or changing volume on its own
- Turn on **Lock Physical Mic Volume** in **AI Mic Filter** or **App Settings** (recommended target: **80%**). Note: Streamer Kit respects your manual mute — it adjusts gain without unmuting a muted mic unless you move the slider yourself. On Linux this is enforced via `pactl get/set-source-volume`.

### Linux: System/desktop volume is very low
- If your sound card is set to the **`Pro Audio`** profile, Streamer Kit's audio bypasses the hardware amplifier and desktop volume drops. Fix: switch the card from **`Pro Audio`** to **`Analog Stereo Duplex`** in **System Settings → Sound**, or raise **`Master`** / **`Headphone`** in **`alsamixer`**.

### Linux: Discord Streamer Mode Auto-Fill does nothing
- The keybind auto-fill on Linux types the combo with **`xdotool`** — install it first: **`sudo apt install xdotool`** (or your distro's equivalent).

### Linux: which release do I download?
- Windows (`v0.1.*`) and Linux (`linux-v0.1.*`) are published as separate releases on GitHub Releases (Linux ships `.AppImage`, `.deb`, and `.rpm`). The in-app updater automatically filters for your OS and package format.
