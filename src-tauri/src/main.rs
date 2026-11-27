#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

fn main() {
    // WebKitGTK's DMA-BUF renderer breaks on a number of Wayland setups
    // (blank window, explicit-sync errors). Opt back in with KNOCK_DMABUF=1.
    #[cfg(target_os = "linux")]
    if std::env::var_os("KNOCK_DMABUF").is_none()
        && std::env::var_os("WEBKIT_DISABLE_DMABUF_RENDERER").is_none()
    {
        std::env::set_var("WEBKIT_DISABLE_DMABUF_RENDERER", "1");
    }
    knock_app_lib::run()
}
