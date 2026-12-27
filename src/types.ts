export interface EqFilterBand {
  index: number;
  enabled: boolean;
  filter_type: string;
  frequency: number;
  gain: number;
  q: number;
}

export interface NoiseGateConfig {
  enabled: boolean;
  threshold_db: number;
  auto_enabled: boolean;
  auto_offset_db: number;
  speech_only?: boolean;
}

export interface CompressorConfig {
  enabled: boolean;
  amount: number;
}

export interface NoiseReductionConfig {
  enabled: boolean;
  background: number;
  impact_enabled: boolean;
  impact: number;
}

export interface AiNoiseCancelingConfig {
  enabled: boolean;
  mix: number;
  engine?: "deepfilter" | "rnnoise" | string;
  post_filter?: boolean;
}

export interface BroadcastPolishConfig {
  low_cut_enabled: boolean;
  low_cut_hz: number;
  sm7b_warmth_enabled: boolean;
  warmth_amount: number;
  deesser_enabled: boolean;
  deesser_amount: number;
  agc_enabled: boolean;
  target_lufs: number;
}

export interface SonarMicPreset {
  id: string;
  name: string;
  parametric_eq_enabled: boolean;
  filters: EqFilterBand[];
  noise_gate: NoiseGateConfig;
  compressor: CompressorConfig;
  noise_reduction: NoiseReductionConfig;
  ai_noise_canceling: AiNoiseCancelingConfig;
  aec_enabled: boolean;
  is_custom?: boolean;
}

export interface MicDspSettings {
  bypass: boolean;
  input_gain_db: number;
  active_preset_id: string;
  parametric_eq_enabled: boolean;
  filters: EqFilterBand[];
  noise_gate: NoiseGateConfig;
  compressor: CompressorConfig;
  noise_reduction: NoiseReductionConfig;
  ai_noise_canceling: AiNoiseCancelingConfig;
  aec_enabled: boolean;
  broadcast: BroadcastPolishConfig;
}

export interface PersistedMicProfile {
  selected_input: string;
  selected_output: string;
  auto_start_mic: boolean;
  favorites: string[];
  custom_presets: SonarMicPreset[];
  settings: MicDspSettings;
}

export interface MicMeterSnapshot {
  running: boolean;
  muted?: boolean;
  input_db: number;
  output_db: number;
  noise_floor_db: number;
  gate_open: boolean;
  gain_reduction_db: number;
  deesser_gr_db: number;
  agc_gain_db: number;
  lufs_short: number;
  vad_prob: number;
  lsnr_db: number;
  primary_speaker_prob: number;
  monitoring: boolean;
  route_status: string;
  latency_total_ms?: number;
  latency_input_ms?: number;
  latency_dsp_ms?: number;
  latency_algo_ms?: number;
  latency_output_ms?: number;
  latency_health?: "healthy" | "warn" | "critical" | "recovering" | "stopped" | string;
  underrun_count?: number;
  backlog_trim_count?: number;
  recovering?: boolean;
  recovery_count?: number;
  last_recovery_reason?: string;
}

export interface AudioRecoveryEvent {
  kind: "recovering" | "recovered" | "failed" | string;
  message: string;
  timestamp: string;
  recovery_count: number;
}

export interface AudioDeviceInfo {
  name: string;
  is_default: boolean;
}

export interface StripConfig {
  id: "game" | "voice" | "music" | "browser" | string;
  label: string;
  monitor_volume: number;
  monitor_muted: boolean;
  stream_volume: number;
  stream_muted: boolean;
  vod_enabled: boolean;
  auto_duck: boolean;
}

export interface AvailableAppInfo {
  pid: number;
  app_key: string;
  display_name: string;
  process_name: string;
  assigned_strip?: string | null;
  has_audio_session?: boolean;
}

export interface OutputCableOption {
  cpal_name: string;
  display_label: string;
  is_recommended_cable: boolean;
  is_mic_cable: boolean;
  is_headset: boolean;
}

export interface IemEndpointInfo {
  device_name: string;
  hardware_volume_supported: boolean;
  min_db: number;
  max_db: number;
  current_db: number;
  current_scalar_pct: number;
  saved_normal_db?: number | null;
}

export interface RouterState {
  strips: StripConfig[];
  available_apps: AvailableAppInfo[];
  monitor_master_volume: number;
  stream_master_volume: number;
  monitor_master_muted: boolean;
  stream_privacy_shield: boolean;
  preview_stream_in_headphones: boolean;
  auto_duck_enabled: boolean;
  obs_ws_port: number;
  monitor_device_name: string;
  stream_output_device: string;
  custom_cable_label: string;
  cable_options: OutputCableOption[];
  stream_cable_active: boolean;
  discord_iem_mode?: boolean;
  discord_iem_pad_db?: number;
  discord_iem_boost_strips?: string[];
  iem_endpoint?: IemEndpointInfo;
}

export interface RouterMeterSnapshot {
  strip_db: Record<string, number>;
  stream_master_db: number;
  vod_master_db: number;
  ducking_active: boolean;
  obs_live_clients: number;
  obs_vod_clients: number;
  active_app_taps: number;
  stream_cable_active: boolean;
}

export interface ChatEmote {
  code: string;
  url: string;
  is_sticker?: boolean;
}

export type ChatEventType =
  | "superchat"
  | "supersticker"
  | "membership"
  | "gift_membership"
  | "sub"
  | "gift_sub"
  | "bits"
  | "raid"
  | "announcement";

export interface ChatMessage {
  id: string;
  platform: "twitch" | "yt-h" | "yt-v" | "kick" | string;
  author: string;
  color: string;
  text: string;
  badges: string[];
  timestamp: string;
  event_type?: ChatEventType | string | null;
  event_label?: string | null;
  event_amount?: string | null;
  emotes?: ChatEmote[];
}

export interface ChatConfig {
  twitch_channel: string;
  yt_horizontal_url: string;
  yt_vertical_url: string;
  kick_channel: string;
  kick_chatroom_id: string;
  streamer_name: string;

  // #1 Smart Ghost HUD
  hide_from_capture: boolean;
  auto_fade_secs: number;
  mouse_dodge_enabled: boolean;
  hud_theme: "glass" | "minimal" | string;
  opacity: number;
  font_size: number;
  max_messages: number;
  hotkeys_enabled: boolean;
  overlay_x?: number | null;
  overlay_y?: number | null;
  overlay_w?: number | null;
  overlay_h?: number | null;

  // #3 Private Headphone Audio Cues & Whisper TTS
  sound_enabled: boolean;
  sound_mode?: "wakeup" | "mentions" | "all" | string;
  sound_style: "soft_pop" | "crystal_tick" | "platform_tone" | string;
  sound_volume: number;
  sound_cooldown_ms: number;
  tts_enabled: boolean;
  tts_mode: "all" | "mentions_subs" | string;
  tts_volume: number;
  tts_rate: number;
  tts_read_author: boolean;
  tts_max_chars: number;

  // Moderation & Spam Blocking
  filter_hide_bots?: boolean;
  filter_hide_commands?: boolean;
  filter_block_links?: boolean;
  filter_block_caps?: boolean;
  filter_blocked_words?: string;
  filter_blocked_users?: string;
}

export interface ChatOverlayState {
  visible: boolean;
  clickthrough: boolean;
  hide_from_capture: boolean;
  cursor_hovering: boolean;
  peeking: boolean;
}

export interface ChatStatus {
  twitch_connected: boolean;
  yt_h_connected: boolean;
  yt_v_connected: boolean;
  kick_connected: boolean;
  blocked_count?: number;
  last_error?: string | null;
}

export interface FlightCheckStatus {
  mic_running: boolean;
  mic_muted: boolean;
  hw_mic_locked: boolean;
  hw_mic_pct: number;
  stream_cable_active: boolean;
  ghost_hud_capture_hidden: boolean;
  connected_chats: number;
  latency_total_ms?: number;
  latency_health?: "healthy" | "warn" | "critical" | "recovering" | "stopped" | string;
  mic_recovering?: boolean;
  recovery_count?: number;
  streamer_mode_active?: boolean;
  discord_running?: boolean;
  broadcast_app_running?: boolean;
}

export interface StreamerModeStatus {
  active: boolean;
  discord_running: boolean;
  broadcast_app_running: boolean;
  discord_sync_enabled: boolean;
  discord_synced: boolean;
  discord_hotkey: string;
  message: string;
}

export interface NowPlayingInfo {
  title: string;
  artist: string;
  album: string;
  source_app: string;
  platform: "spotify" | "ytmusic" | "other" | string;
  is_playing: boolean;
  position_secs: number;
  duration_secs: number;
  thumbnail_data_url?: string | null;
}

export interface MediaConfig {
  filter_mode: "all" | "music_only" | "spotify" | "ytmusic" | string;
  theme: "glass" | "pill" | "vinyl" | string;
  hide_when_paused: boolean;
  show_progress: boolean;
  show_platform_badge: boolean;
}

export interface AppGlobalSettings {
  close_to_tray: boolean;
  minimize_to_tray: boolean;
  always_hide_from_taskbar: boolean;
  start_minimized_to_tray: boolean;
  launch_at_startup: boolean;
  lock_hw_mic_volume: boolean;
  hw_mic_target_pct: number;
  ultra_low_latency: boolean;
  auto_recover_audio: boolean;
  streamer_mode_discord_sync?: boolean;
  streamer_mode_discord_hotkey?: string;
  streamer_mode_auto_detect_obs_meld?: boolean;
  streamer_mode_ensure_mic?: boolean;
  auto_backup_folder?: string;
  linux_output_boost_enabled?: boolean;
  linux_output_boost_pct?: number;
}

export interface HwMicStatus {
  device_name: string;
  volume_pct: number;
  is_windows_default: boolean;
  locked: boolean;
  target_pct: number;
}

export interface AppVersionInfo {
  current_version: string;
  current_build_tag: string;
  current_build_number: number | null;
  repo_slug: string;
}

export interface ReleaseEntry {
  tag_name: string;
  name: string;
  published_at: string;
  notes: string;
  asset_name: string;
  asset_url: string;
  asset_size_bytes: number;
  asset_sha256?: string | null;
  build_number: number | null;
  is_current: boolean;
  is_newer: boolean;
  is_older: boolean;
}

export interface UpdateCheckResult {
  current: AppVersionInfo;
  update_available: boolean;
  latest: ReleaseEntry | null;
  releases: ReleaseEntry[];
  checked_at: string;
}
