mod settings;

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    skybive_input::enable_per_monitor_dpi_awareness();
    let options = eframe::NativeOptions {
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([680.0, 650.0])
            .with_min_inner_size([600.0, 560.0]),
        ..Default::default()
    };
    eframe::run_native(
        "SkyBive",
        options,
        Box::new(|_creation_context| Ok(Box::new(settings::SettingsApp::load()))),
    )
}
