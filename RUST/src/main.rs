#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod input;
mod layout;
mod model;
mod native;
mod obs;
mod pacing;
mod render;
mod storage;
mod trails;
mod tray;

fn main() -> eframe::Result {
    let Some(_instance) = input::SingleInstance::acquire() else {
        return Ok(());
    };
    let icon = image::load_from_memory(include_bytes!("../assets/keyloom.png"))
        .expect("embedded icon")
        .into_rgba8();
    let options = eframe::NativeOptions {
        // HWND-based DXGI/Vulkan surfaces can discard alpha on Windows.
        // Explicit per-HWND DWM alpha composition is installed in native.rs.
        renderer: eframe::Renderer::Glow,
        viewport: egui::ViewportBuilder::default()
            .with_title("Keyloom 键流")
            // All viewports share the GL config, so request alpha at the root.
            .with_transparent(true)
            .with_inner_size([1240.0, 820.0])
            .with_min_inner_size([1020.0, 700.0])
            .with_icon(egui::IconData {
                width: icon.width(),
                height: icon.height(),
                rgba: icon.into_raw(),
            }),
        // Pace all outputs together. Serial vsync waits on three HWNDs can divide
        // the desktop frame rate; uncapped mode must also avoid swap-interval waits.
        vsync: false,
        ..Default::default()
    };
    eframe::run_native(
        "Keyloom",
        options,
        Box::new(|cc| Ok(Box::new(app::Host::new(cc)))),
    )
}
