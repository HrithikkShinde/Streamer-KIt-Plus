#![windows_subsystem = "windows"]

fn main() {
    #[cfg(target_os = "linux")]
    streamer_kit_lib::apply_linux_webkit_env_defaults();
    streamer_kit_lib::run()
}
