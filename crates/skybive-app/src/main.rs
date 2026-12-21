mod settings;

fn main() -> eframe::Result<()> {
    #[cfg(windows)]
    skybive_input::enable_per_monitor_dpi_awareness();
    let options = eframe::NativeOptions {
        // A transparent-capable root viewport selects an alpha-capable GL config so the
        // floating Bloom viewport can be truly transparent. The root viewport still paints
        // its own opaque background in every panel (see SettingsApp::clear_color).
        viewport: eframe::egui::ViewportBuilder::default()
            .with_inner_size([760.0, 720.0])
            .with_min_inner_size([640.0, 580.0])
            .with_transparent(true),
        ..Default::default()
    };
    eframe::run_native(
        "SkyBive",
        options,
        Box::new(|_creation_context| Ok(Box::new(settings::SettingsApp::load()))),
    )
}
