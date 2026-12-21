use eframe::egui::{self, Color32, RichText, Vec2};
use keyring::Entry;
use skybive_core::{
    Action, AgentLoop, AgentRun, AppConfig, HttpProvider, ModelRole, Provider, ProviderEvent, ProviderKind,
};
#[cfg(windows)]
use skybive_input::WindowsInput;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread;

const SERVICE: &str = "com.skybive.desktop";

pub struct SettingsApp {
    config: AppConfig,
    active_role: ModelRole,
    api_key_input: String,
    custom_url: String,
    saved_key: bool,
    status: String,
    test_rx: Option<Receiver<Result<(), String>>>,
    testing: bool,
    show_agent: bool,
    overlay_enabled: bool,
    real_input_enabled: bool,
    prompt: String,
    agent_status: String,
    agent_text: String,
    agent_rx: Option<Receiver<AgentUiMessage>>,
    agent_running: bool,
    agent_cancel: Option<Arc<AtomicBool>>,
    agent_actions: Vec<Action>,
}

enum AgentUiMessage {
    Text(String),
    Finished(Result<AgentRun, String>),
}

impl SettingsApp {
    pub fn load() -> Self {
        let config = read_config().unwrap_or_default();
        let active_role = ModelRole::Planner;
        let key = get_key(active_role).unwrap_or_default();
        let custom_url = config.profile(active_role).base_url.clone();
        let saved_key = !key.is_empty();
        Self {
            config,
            active_role,
            api_key_input: key,
            custom_url,
            saved_key,
            status: "Ready. Add a provider key to test the connection.".into(),
            test_rx: None,
            testing: false,
            show_agent: true,
            overlay_enabled: true,
            real_input_enabled: false,
            prompt: String::new(),
            agent_status: "Ready. Enter a desktop task to inspect the screen.".into(),
            agent_text: String::new(),
            agent_rx: None,
            agent_running: false,
            agent_cancel: None,
            agent_actions: Vec::new(),
        }
    }

    fn persist(&mut self) {
        self.config.profile_mut(self.active_role).base_url = self.custom_url.trim().to_owned();
        match write_config(&self.config) {
            Ok(()) => self.status = "Settings saved (credential remains in the OS vault).".into(),
            Err(error) => self.status = format!("Could not save settings: {error}"),
        }
    }

    fn save_key(&mut self) {
        let trimmed = self.api_key_input.trim();
        if trimmed.is_empty() {
            self.status = "Enter a key before saving it.".into();
            return;
        }
        match set_key(self.active_role, trimmed) {
            Ok(()) => {
                self.saved_key = true;
                self.status = "API key saved to the operating system credential vault.".into();
            }
            Err(_) => self.status = "Could not access the operating system credential vault.".into(),
        }
    }

    fn remove_key(&mut self) {
        match delete_key(self.active_role) {
            Ok(()) => {
                self.api_key_input.clear();
                self.saved_key = false;
                self.status = "Saved API key removed from the operating system vault.".into();
            }
            Err(_) => self.status = "Could not remove the credential from the operating system vault.".into(),
        }
    }

    fn begin_test(&mut self) {
        let profile = self.config.profile(self.active_role).clone();
        let key = self.api_key_input.trim().to_owned();
        if key.is_empty() {
            self.status = "Add an API key before testing the connection.".into();
            return;
        }
        if profile.model.trim().is_empty() {
            self.status = "Enter a model name before testing the connection.".into();
            return;
        }
        let kind = profile.provider;
        let url = if kind == ProviderKind::Custom {
            self.custom_url.trim().to_owned()
        } else {
            kind.default_base_url().to_owned()
        };
        let model = profile.model;
        let (tx, rx) = mpsc::channel();
        self.test_rx = Some(rx);
        self.testing = true;
        self.status = "Testing provider connection…".into();
        thread::spawn(move || {
            let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
                .map_err(|_| "Could not start the network runtime".to_owned())
                .and_then(|runtime| {
                    runtime.block_on(async move {
                        let provider = HttpProvider::new(kind, url, model, key)
                            .map_err(|_| "Check the provider URL, model, and key".to_owned())?;
                        provider.test_connection().await
                            .map_err(|error| error.to_string())
                    })
                });
            let _ = tx.send(result);
        });
    }

    fn begin_agent(&mut self) {
        let prompt = self.prompt.trim().to_owned();
        if prompt.is_empty() {
            self.agent_status = "Enter a task prompt first.".into();
            return;
        }
        #[cfg(windows)]
        if !self.real_input_enabled {
            self.agent_status = "Enable real input for this task only if you are ready for SkyBive to control the mouse and keyboard.".into();
            return;
        }
        let profile = self.config.planner.clone();
        let key = match get_key(ModelRole::Planner) {
            Ok(key) if !key.is_empty() => key,
            _ => {
                self.agent_status = "Save a Planner API key in Settings before running a task.".into();
                return;
            }
        };
        let kind = profile.provider;
        let url = if kind == ProviderKind::Custom { profile.base_url.trim().to_owned() } else { kind.default_base_url().to_owned() };
        let model = profile.model;
        #[cfg(windows)]
        {
            let cancellation = Arc::new(AtomicBool::new(false));
            self.agent_cancel = Some(cancellation.clone());
            let (tx, rx) = mpsc::channel();
            self.agent_rx = Some(rx);
            self.agent_running = true;
            self.agent_status = "Capturing screen and asking the planner…".into();
            self.agent_text.clear();
            self.agent_actions.clear();
            thread::spawn(move || {
                let event_sender = tx.clone();
                let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
                    .map_err(|_| "Could not start the task runtime".to_owned())
                    .and_then(|runtime| runtime.block_on(async move {
                        let provider = HttpProvider::new(kind, url, model, key)
                            .map_err(|_| "Check your provider, model, and saved key".to_owned())?;
                        let capture = skybive_capture::CapturePump::spawn(
                            skybive_capture::WindowsCapture::primary,
                            std::time::Duration::from_millis(100),
                        );
                        let input = WindowsInput;
                        let mut agent = AgentLoop::new(capture, input).with_cancellation(cancellation);
                        let (event_tx, mut event_rx) = tokio::sync::mpsc::unbounded_channel();
                        let text_tx = event_sender.clone();
                        let event_task = tokio::spawn(async move {
                            while let Some(event) = event_rx.recv().await {
                                let ProviderEvent::TextDelta(text) = event;
                                let _ = text_tx.send(AgentUiMessage::Text(text));
                            }
                        });
                        let run = agent.run(&provider, &prompt, event_tx).await;
                        drop(agent);
                        let _ = event_task.await;
                        run.map_err(|error| error.to_string())
                    }));
                let _ = tx.send(AgentUiMessage::Finished(result));
            });
        }
        #[cfg(not(windows))]
        {
            let _ = (kind, url, model, key);
            self.agent_status = "Screen capture is currently available only on Windows.".into();
        }
    }

    fn poll_agent(&mut self) {
        let messages: Vec<AgentUiMessage> = self.agent_rx.as_ref()
            .map(|receiver| receiver.try_iter().collect())
            .unwrap_or_default();
        let mut finished = false;
        for message in messages {
            match message {
                AgentUiMessage::Text(text) => self.agent_text.push_str(&text),
                AgentUiMessage::Finished(result) => {
                    self.agent_running = false;
                    self.agent_cancel = None;
                    self.real_input_enabled = false;
                    match result {
                        Ok(run) => {
                            self.agent_actions = run.executed;
                            self.agent_status = if run.cancelled {
                                format!("Stopped after {} planner step(s); already-sent input may have completed.", run.steps)
                            } else {
                                format!("Finished after {} planner step(s). Real-input consent has been reset.", run.steps)
                            };
                        }
                        Err(error) => self.agent_status = format!("Task failed: {error}"),
                    }
                    finished = true;
                }
            }
        }
        let disconnected = self.agent_rx.as_ref()
            .is_some_and(|receiver| matches!(receiver.try_recv(), Err(TryRecvError::Disconnected)));
        if finished || disconnected {
            self.agent_rx = None;
            if disconnected && !finished {
                self.agent_running = false;
                self.real_input_enabled = false;
                self.agent_status = "Task worker stopped unexpectedly.".into();
            }
        }
    }

    fn poll_test(&mut self) {
        let result = match self.test_rx.as_ref().map(Receiver::try_recv) {
            Some(Ok(result)) => Some(result),
            Some(Err(TryRecvError::Disconnected)) => Some(Err("Connection test stopped unexpectedly".into())),
            _ => None,
        };
        if let Some(result) = result {
            self.testing = false;
            self.test_rx = None;
            self.status = match result {
                Ok(()) => "Connection successful. Provider credentials were accepted.".into(),
                Err(error) => format!("Connection test failed: {error}"),
            };
        }
    }
}

impl eframe::App for SettingsApp {
    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_test();
        self.poll_agent();
        if self.show_agent {
            context.request_repaint_after(std::time::Duration::from_millis(33));
        } else if self.testing || self.agent_running {
            context.request_repaint_after(std::time::Duration::from_millis(120));
        }
        let mut save_key_requested = false;
        let mut remove_key_requested = false;
        let mut test_requested = false;
        let mut save_settings_requested = false;
        let mut run_agent_requested = false;
        egui::CentralPanel::default().frame(egui::Frame::default().fill(Color32::from_rgb(239, 249, 255))).show(context, |ui| {
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                ui.label(RichText::new("✿").size(35.0).color(Color32::from_rgb(44, 153, 232)));
                ui.vertical(|ui| {
                    ui.heading(RichText::new("SkyBive").color(Color32::from_rgb(24, 61, 93)));
                    ui.label(RichText::new("Bring your own keys · Screen-aware desktop assistant").color(Color32::from_rgb(92, 126, 151)));
                });
            });
            ui.add_space(8.0);
            ui.horizontal(|ui| {
                if ui.selectable_label(self.show_agent, "Task").clicked() { self.show_agent = true; }
                if ui.selectable_label(!self.show_agent, "Provider settings").clicked() { self.show_agent = false; }
            });
            ui.separator();
            ui.add_space(8.0);
            if self.show_agent {
                let time = context.input(|input| input.time);
                ui.vertical_centered(|ui| draw_bloom(ui, time));
                egui::Frame::default().fill(Color32::from_white_alpha(210)).rounding(egui::Rounding::same(18.0)).inner_margin(egui::Margin::symmetric(16.0, 8.0)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("●").color(if self.agent_running { Color32::from_rgb(35, 177, 209) } else { Color32::from_rgb(101, 171, 216) }));
                        ui.label(RichText::new(if self.agent_running { "Thinking" } else { "Ready when you are" }).color(Color32::from_rgb(36, 70, 101)));
                        if self.agent_running && ui.small_button("Stop").clicked() {
                            if let Some(cancel) = &self.agent_cancel { cancel.store(true, Ordering::Relaxed); }
                        }
                    });
                });
                ui.add_space(12.0);
                ui.label(RichText::new("Describe what you want to do").strong().color(Color32::from_rgb(24, 61, 93)));
                ui.add(egui::TextEdit::multiline(&mut self.prompt)
                    .hint_text("For example: Find the document window and tell me its title")
                    .desired_rows(4).desired_width(f32::INFINITY));
                ui.add_space(8.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.agent_running, egui::Button::new(if self.agent_running { "Working…" } else { "Observe and plan" }).min_size(Vec2::new(150.0, 34.0))).clicked() {
                        run_agent_requested = true;
                    }
                    ui.checkbox(&mut self.overlay_enabled, "Floating Bloom");
                });
                ui.horizontal(|ui| {
                    ui.add_enabled(!self.agent_running, egui::Checkbox::new(&mut self.real_input_enabled, "Allow real mouse and keyboard input for the next task"));
                    ui.label(RichText::new("Off by default").small().color(Color32::from_rgb(92, 126, 151)));
                });
                ui.add_space(8.0);
                egui::Frame::default().fill(Color32::from_white_alpha(190)).rounding(egui::Rounding::same(12.0)).inner_margin(12.0).show(ui, |ui| {
                    ui.label(RichText::new(&self.agent_status).color(Color32::from_rgb(45, 76, 101)));
                    if !self.agent_text.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new(&self.agent_text).color(Color32::from_rgb(45, 76, 101)));
                    }
                    for action in &self.agent_actions {
                        ui.label(RichText::new(format!("Executed action: {}", action_summary(action))).small().color(Color32::from_rgb(92, 126, 151)));
                    }
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Safety: screen frames are sent to your selected planner. Real input is opt-in for each task and resets when it ends; enabled model actions control the mouse and keyboard immediately. Stop prevents later actions but cannot undo input already sent. Avoid sensitive screens.").small().color(Color32::from_rgb(103, 125, 142)));
            } else {
                ui.label(RichText::new("MODEL ROLE").size(11.0).strong().color(Color32::from_rgb(92, 126, 151)));
                egui::ComboBox::from_id_salt("role_select")
                    .selected_text(self.active_role.label())
                    .show_ui(ui, |ui| {
                        for role in ModelRole::ALL {
                            if ui.selectable_value(&mut self.active_role, role, role.label()).clicked() {
                                self.api_key_input = get_key(role).unwrap_or_default();
                                self.saved_key = !self.api_key_input.is_empty();
                                self.custom_url = self.config.profile(role).base_url.clone();
                            }
                        }
                    });
                ui.add_space(12.0);
                let profile = self.config.profile_mut(self.active_role);
                ui.label(RichText::new("PROVIDER").size(11.0).strong().color(Color32::from_rgb(92, 126, 151)));
                egui::ComboBox::from_id_salt("provider_select")
                    .selected_text(profile.provider.label())
                    .show_ui(ui, |ui| {
                        for provider in ProviderKind::ALL {
                            ui.selectable_value(&mut profile.provider, provider, provider.label());
                        }
                    });
                ui.add_space(10.0);
                ui.label(RichText::new("MODEL NAME").size(11.0).strong().color(Color32::from_rgb(92, 126, 151)));
                ui.add(egui::TextEdit::singleline(&mut profile.model).hint_text("e.g. gpt-4o-mini").desired_width(f32::INFINITY));
                if profile.provider == ProviderKind::Custom {
                    ui.add_space(10.0);
                    ui.label(RichText::new("OPENAI-COMPATIBLE BASE URL").size(11.0).strong().color(Color32::from_rgb(92, 126, 151)));
                    ui.add(egui::TextEdit::singleline(&mut self.custom_url).hint_text("https://your-provider.example/v1").desired_width(f32::INFINITY));
                } else {
                    self.custom_url = profile.base_url.clone();
                }
                ui.add_space(10.0);
                ui.label(RichText::new("API KEY").size(11.0).strong().color(Color32::from_rgb(92, 126, 151)));
                ui.add(egui::TextEdit::singleline(&mut self.api_key_input).password(true).hint_text("Paste key — it is not written to settings.toml").desired_width(f32::INFINITY));
                ui.horizontal(|ui| {
                    if ui.button("Save key to OS vault").clicked() { save_key_requested = true; }
                    if ui.button("Remove saved key").clicked() { remove_key_requested = true; }
                    ui.label(if self.saved_key { RichText::new("● Key saved in OS vault").color(Color32::from_rgb(38, 139, 91)) } else { RichText::new("○ No saved key").color(Color32::from_rgb(114, 130, 142)) });
                });
                ui.add_space(14.0);
                ui.horizontal(|ui| {
                    if ui.add_enabled(!self.testing, egui::Button::new(if self.testing { "Testing…" } else { "Test connection" }).min_size(Vec2::new(145.0, 34.0))).clicked() { test_requested = true; }
                    if ui.button("Save settings").clicked() { save_settings_requested = true; }
                });
                ui.add_space(12.0);
                egui::Frame::default().fill(Color32::from_white_alpha(190)).rounding(egui::Rounding::same(12.0)).inner_margin(12.0).show(ui, |ui| {
                    ui.label(RichText::new(&self.status).color(Color32::from_rgb(45, 76, 101)));
                });
                ui.add_space(8.0);
                ui.label(RichText::new("Secrets are kept in your OS credential store. Provider response bodies and keys are never logged.").small().color(Color32::from_rgb(103, 125, 142)));
            }
        });
        if self.overlay_enabled {
            show_bloom_overlay(context, self.agent_running);
        }
        if remove_key_requested { self.remove_key(); }
        else if save_key_requested { self.save_key(); }
        if save_settings_requested { self.persist(); }
        if test_requested { self.begin_test(); }
        if run_agent_requested { self.begin_agent(); }
    }
}

fn action_summary(action: &Action) -> String {
    match action {
        Action::MoveCursor { .. } => "moved pointer".into(),
        Action::Click { button, count, .. } => format!("{button:?} click × {count}"),
        Action::Drag { .. } => "dragged pointer".into(),
        Action::Scroll { dx, dy } => format!("scrolled ({dx:.0}, {dy:.0})"),
        Action::TypeText { text } => format!("typed {} character(s)", text.chars().count()),
        Action::Key { combo } => format!("pressed {combo}"),
        Action::OpenApp { name } => format!("opened {name}"),
        Action::FocusWindow { .. } => "focused matching window".into(),
        Action::Wait { ms } => format!("waited {ms} ms"),
        Action::Done { summary } => format!("completed: {summary}"),
        Action::OpenApp { .. } | Action::ScreenshotCrop { .. } | Action::AskUser { .. } => "unsupported action".into(),
    }
}

fn show_bloom_overlay(context: &egui::Context, acting: bool) {
    let id = egui::ViewportId::from_hash_of("skybive_bloom_overlay");
    let viewport = egui::ViewportBuilder::default()
        .with_title("SkyBive Bloom")
        .with_inner_size([164.0, 194.0])
        .with_position([878.0, 18.0])
        .with_always_on_top()
        .with_decorations(false)
        .with_transparent(true)
        .with_mouse_passthrough(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_active(false);
    context.show_viewport_immediate(id, viewport, |overlay_context, _class| {
        overlay_context.request_repaint_after(std::time::Duration::from_millis(33));
        let time = overlay_context.input(|input| input.time);
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(Color32::TRANSPARENT))
            .show(overlay_context, |ui| {
                ui.vertical_centered(|ui| {
                    draw_bloom(ui, time);
                    ui.label(RichText::new("SkyBive").strong().color(Color32::from_rgb(20, 54, 86)));
                    egui::Frame::default()
                        .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 226))
                        .rounding(egui::Rounding::same(16.0))
                        .inner_margin(egui::Margin::symmetric(12.0, 5.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(RichText::new("●").color(if acting { Color32::from_rgb(23, 172, 215) } else { Color32::from_rgb(112, 188, 222) }));
                                ui.label(RichText::new(if acting { "Working" } else { "Ready" }).color(Color32::from_rgb(35, 69, 98)));
                            });
                        });
                });
            });
    });
}

fn draw_bloom(ui: &mut egui::Ui, time: f64) {
    let pulse = 1.0 + (time * 1.8).sin() as f32 * 0.035;
    let side = 104.0 * pulse;
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    let center = rect.center();
    let painter = ui.painter();
    painter.circle_filled(center, side * 0.46, Color32::from_rgba_unmultiplied(75, 197, 255, 34));
    painter.circle_filled(center, side * 0.40, Color32::from_rgb(42, 177, 245));
    let petal_colors = [
        Color32::from_rgb(205, 250, 255),
        Color32::from_rgb(160, 237, 255),
        Color32::from_rgb(119, 217, 255),
        Color32::from_rgb(177, 240, 255),
        Color32::from_rgb(212, 251, 255),
        Color32::from_rgb(146, 228, 255),
    ];
    for (index, color) in petal_colors.into_iter().enumerate() {
        let angle = std::f32::consts::TAU * index as f32 / 6.0 - std::f32::consts::FRAC_PI_2;
        let radius = side * 0.16;
        let petal_center = center + Vec2::new(angle.cos(), angle.sin()) * radius;
        painter.circle_filled(petal_center, side * 0.205, color);
    }
    painter.circle_filled(center, side * 0.16, Color32::from_rgb(127, 224, 255));
    let triangle = vec![
        center + Vec2::new(-side * 0.055, -side * 0.14),
        center + Vec2::new(side * 0.16, -side * 0.04),
        center + Vec2::new(-side * 0.005, side * 0.16),
    ];
    painter.add(egui::Shape::convex_polygon(
        triangle,
        Color32::from_rgb(13, 39, 73),
        egui::Stroke::new(1.5_f32, Color32::from_rgb(242, 252, 255)),
    ));
}

fn config_path() -> anyhow::Result<PathBuf> {
    let root = dirs::config_dir().ok_or_else(|| anyhow::anyhow!("No per-user config directory"))?;
    Ok(root.join("SkyBive").join("settings.toml"))
}

fn read_config() -> anyhow::Result<AppConfig> {
    let path = config_path()?;
    match std::fs::read_to_string(path) {
        Ok(contents) => toml::from_str(&contents).map_err(Into::into),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(AppConfig::default()),
        Err(error) => Err(error.into()),
    }
}

fn write_config(config: &AppConfig) -> anyhow::Result<()> {
    let path = config_path()?;
    let parent = path.parent().ok_or_else(|| anyhow::anyhow!("Invalid config path"))?;
    std::fs::create_dir_all(parent)?;
    let encoded = toml::to_string_pretty(config)?;
    // This file contains model/provider metadata only; the API key never reaches disk.
    std::fs::write(path, encoded)?;
    Ok(())
}

fn key_entry(role: ModelRole) -> anyhow::Result<Entry> {
    Entry::new(SERVICE, role.keyring_account()).map_err(Into::into)
}

fn get_key(role: ModelRole) -> anyhow::Result<String> {
    match key_entry(role)?.get_password() {
        Ok(value) => Ok(value),
        Err(keyring::Error::NoEntry) => Ok(String::new()),
        Err(error) => Err(error.into()),
    }
}

fn set_key(role: ModelRole, key: &str) -> anyhow::Result<()> {
    key_entry(role)?.set_password(key)?;
    Ok(())
}

fn delete_key(role: ModelRole) -> anyhow::Result<()> {
    match key_entry(role)?.delete_credential() {
        Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
        Err(error) => Err(error.into()),
    }
}
