use eframe::egui::{self, Color32, RichText, Vec2};
use keyring::Entry;
use skybive_core::{
    Action, AgentLoop, AgentRun, AppConfig, ChannelApprover, HttpProvider, ModelRole, PendingApproval,
    Provider, ProviderEvent, ProviderKind,
};
#[cfg(windows)]
use skybive_input::WindowsInput;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::thread;
use std::time::{Duration, Instant};

const SERVICE: &str = "com.skybive.desktop";
const SAVE_DEBOUNCE: Duration = Duration::from_millis(450);

const BG: Color32 = Color32::from_rgb(242, 248, 253);
const CARD: Color32 = Color32::from_rgb(255, 255, 255);
const CARD_SOFT: Color32 = Color32::from_rgb(246, 250, 254);
const INK: Color32 = Color32::from_rgb(22, 42, 62);
const MUTED: Color32 = Color32::from_rgb(93, 116, 137);
const ACCENT: Color32 = Color32::from_rgb(38, 148, 222);
const ACCENT_SOFT: Color32 = Color32::from_rgb(224, 241, 253);
const ACCENT_DEEP: Color32 = Color32::from_rgb(18, 95, 158);
const BORDER: Color32 = Color32::from_rgb(214, 229, 242);
const OK: Color32 = Color32::from_rgb(31, 138, 88);
const OK_SOFT: Color32 = Color32::from_rgb(230, 247, 238);
const WARN: Color32 = Color32::from_rgb(178, 108, 22);
const WARN_BG: Color32 = Color32::from_rgb(255, 247, 228);

#[derive(Default)]
struct UiActions {
    switch_tab: Option<bool>,
    switch_role: Option<ModelRole>,
    save_key: bool,
    commit_key: bool,
    remove_key: bool,
    save_settings: bool,
    test: bool,
    run_agent: bool,
    approve: bool,
    deny: bool,
    start_recording: bool,
    stop_recording: bool,
}

pub struct SettingsApp {
    config: AppConfig,
    active_role: ModelRole,
    api_key_input: String,
    saved_key_value: String,
    saved_roles: [bool; 4],
    custom_url: String,
    dirty_since: Option<Instant>,
    last_saved_at: Option<Instant>,
    save_error: Option<String>,
    load_error: Option<String>,
    styled: bool,
    status: String,
    test_rx: Option<Receiver<Result<(), String>>>,
    testing: bool,
    show_agent: bool,
    overlay_enabled: bool,
    real_input_enabled: bool,
    confirm_actions: bool,
    prompt: String,
    agent_status: String,
    agent_text: String,
    agent_rx: Option<Receiver<AgentUiMessage>>,
    agent_running: bool,
    agent_cancel: Option<Arc<AtomicBool>>,
    agent_actions: Vec<Action>,
    agent_rejected: Vec<Action>,
    approval_rx: Option<Receiver<PendingApproval>>,
    pending_approval: Option<PendingApproval>,
    scroll_to_approval: bool,
    speak_replies: bool,
    recording: Option<skybive_audio::Recorder>,
    voice_busy: bool,
    voice_status: String,
    voice_rx: Option<Receiver<VoiceUiMessage>>,
}

enum AgentUiMessage {
    Text(String),
    Finished(Result<AgentRun, String>),
}

enum VoiceUiMessage {
    Transcript(Result<String, String>),
    Status(String),
}

impl SettingsApp {
    pub fn load() -> Self {
        let (config, config_error) = match read_config() {
            Ok(config) => (config, None),
            Err(error) => (
                AppConfig::default(),
                Some(format!("Could not read settings.toml ({error}). Defaults are shown and will overwrite the unreadable file on the next save.")),
            ),
        };
        let active_role = ModelRole::Planner;
        let mut keys: [String; 4] = Default::default();
        let mut vault_error = None;
        for role in ModelRole::ALL {
            match get_key(role) {
                Ok(key) => keys[role_index(role)] = key,
                Err(error) => {
                    if vault_error.is_none() {
                        vault_error = Some(format!(
                            "Could not read the OS credential vault ({error}). API keys cannot be loaded or saved until this is fixed."
                        ));
                    }
                }
            }
        }
        let saved_roles = [
            !keys[0].is_empty(),
            !keys[1].is_empty(),
            !keys[2].is_empty(),
            !keys[3].is_empty(),
        ];
        let key = keys[role_index(active_role)].clone();
        let load_error = match (config_error, vault_error) {
            (Some(config_error), Some(vault_error)) => Some(format!("{config_error}\n{vault_error}")),
            (Some(error), None) | (None, Some(error)) => Some(error),
            (None, None) => None,
        };
        let custom_url = config.profile(active_role).base_url.clone();
        Self {
            config,
            active_role,
            saved_key_value: key.clone(),
            api_key_input: key,
            saved_roles,
            custom_url,
            dirty_since: None,
            last_saved_at: None,
            save_error: None,
            load_error,
            styled: false,
            status: "Ready. Pick a provider, enter a model and API key, then test the connection.".into(),
            test_rx: None,
            testing: false,
            show_agent: true,
            overlay_enabled: true,
            real_input_enabled: false,
            confirm_actions: true,
            prompt: String::new(),
            agent_status: "Ready. Enter a desktop task to inspect the screen.".into(),
            agent_text: String::new(),
            agent_rx: None,
            agent_running: false,
            agent_cancel: None,
            agent_actions: Vec::new(),
            agent_rejected: Vec::new(),
            approval_rx: None,
            pending_approval: None,
            scroll_to_approval: false,
            speak_replies: false,
            recording: None,
            voice_busy: false,
            voice_status: "Voice: optional. Save a Speech to text key in Provider settings to dictate.".into(),
            voice_rx: None,
        }
    }

    fn has_saved_key(&self) -> bool {
        self.saved_roles[role_index(self.active_role)]
    }

    fn mark_dirty(&mut self) {
        self.dirty_since = Some(Instant::now());
    }

    /// Persist provider/model/base-URL changes to settings.toml. Credentials stay in the OS vault.
    fn persist(&mut self, announce: bool) -> bool {
        match write_config(&self.config) {
            Ok(()) => {
                self.dirty_since = None;
                self.last_saved_at = Some(Instant::now());
                self.save_error = None;
                if announce {
                    self.status = "Settings saved to settings.toml.".into();
                }
                true
            }
            Err(error) => {
                self.dirty_since = None;
                self.save_error = Some(error.to_string());
                self.status = format!("Could not save settings: {error}");
                false
            }
        }
    }

    fn flush_now(&mut self) {
        if self.dirty_since.is_some() {
            self.persist(false);
        }
    }

    fn flush_due_save(&mut self) {
        if matches!(self.dirty_since, Some(since) if since.elapsed() >= SAVE_DEBOUNCE) {
            self.persist(false);
        }
    }

    fn switch_role(&mut self, role: ModelRole) {
        if role == self.active_role {
            return;
        }
        if !self.commit_key_silent() {
            // Keep the role open so a key that failed to save is not discarded.
            return;
        }
        self.flush_now();
        self.active_role = role;
        let key = match get_key(role) {
            Ok(key) => key,
            Err(error) => {
                self.status = format!("Could not read the {} API key from the OS vault: {error}", role.label());
                String::new()
            }
        };
        self.api_key_input = key.clone();
        self.saved_key_value = key;
        self.custom_url = self.config.profile(role).base_url.clone();
        self.test_rx = None;
        self.testing = false;
    }

    /// Write the active role's changed API key to the vault.
    /// `Ok(true)` means a new value was stored, `Ok(false)` means nothing needed saving.
    fn persist_active_key(&mut self) -> Result<bool, String> {
        let trimmed = self.api_key_input.trim().to_owned();
        if trimmed.is_empty() || trimmed == self.saved_key_value.trim() {
            return Ok(false);
        }
        match set_key(self.active_role, &trimmed) {
            Ok(()) => {
                self.saved_key_value = trimmed;
                self.saved_roles[role_index(self.active_role)] = true;
                Ok(true)
            }
            Err(error) => Err(format!(
                "Could not save the {} API key to the OS vault: {error}",
                self.active_role.label()
            )),
        }
    }

    /// Save a changed API key automatically when the field loses focus, a role/tab switches, or the app closes.
    fn commit_key_silent(&mut self) -> bool {
        match self.persist_active_key() {
            Ok(saved) => {
                if saved {
                    self.status = format!(
                        "{} API key saved to the OS credential vault.",
                        self.active_role.label()
                    );
                }
                true
            }
            Err(error) => {
                self.status = error;
                false
            }
        }
    }

    fn save_key(&mut self) {
        if self.api_key_input.trim().is_empty() {
            self.status = "Enter a key before saving it.".into();
            return;
        }
        match self.persist_active_key() {
            Ok(_) => {
                self.status = format!(
                    "{} API key saved to the OS credential vault.",
                    self.active_role.label()
                );
            }
            Err(error) => self.status = error,
        }
    }

    fn remove_key(&mut self) {
        match delete_key(self.active_role) {
            Ok(()) => {
                self.api_key_input.clear();
                self.saved_key_value.clear();
                self.saved_roles[role_index(self.active_role)] = false;
                self.status = "Saved API key removed from the OS credential vault.".into();
            }
            Err(error) => self.status = format!("Could not remove the credential from the OS vault: {error}"),
        }
    }

    fn begin_test(&mut self) {
        self.flush_now();
        if let Err(error) = self.persist_active_key() {
            self.status = error;
            return;
        }
        let role = self.active_role;
        let profile = self.config.profile(role).clone();
        // Test exactly what the vault holds, so a passing test also means the key
        // was actually persisted and will still be there after a restart.
        let key = match get_key(role) {
            Ok(key) => key,
            Err(error) => {
                self.status = format!("Could not read the {} API key from the OS vault: {error}", role.label());
                return;
            }
        };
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
            if profile.base_url.trim().is_empty() {
                self.status = "Enter a base URL for the custom provider before testing.".into();
                return;
            }
            profile.base_url.trim().to_owned()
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
        self.flush_now();
        let planner_key_edited = self.active_role == ModelRole::Planner
            && !self.api_key_input.trim().is_empty()
            && self.api_key_input.trim() != self.saved_key_value.trim();
        if !self.commit_key_silent() && planner_key_edited {
            self.agent_status = self.status.clone();
            return;
        }
        let prompt = self.prompt.trim().to_owned();
        if prompt.is_empty() {
            self.agent_status = "Enter a task prompt first.".into();
            return;
        }
        #[cfg(windows)]
        if !self.real_input_enabled {
            self.agent_status = "Nothing ran yet: tick 'Allow SkyBive to control mouse & keyboard for this task' under your prompt, then click Start task again.".into();
            return;
        }
        let profile = self.config.planner.clone();
        let key = match get_key(ModelRole::Planner) {
            Ok(key) if !key.is_empty() => key,
            Ok(_) => {
                self.agent_status = "No Planner API key is saved in the OS vault. Open Provider settings, select the Planner role, paste the key, and click Save key.".into();
                return;
            }
            Err(error) => {
                self.agent_status = format!("Could not read the Planner API key from the OS vault: {error}");
                return;
            }
        };
        if profile.model.trim().is_empty() {
            self.agent_status = "No Planner model is set. Open Provider settings, select the Planner role, and enter a model name.".into();
            return;
        }
        if profile.provider == ProviderKind::Custom && profile.base_url.trim().is_empty() {
            self.agent_status = "The Planner custom provider has no base URL. Open Provider settings and add one.".into();
            return;
        }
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
            self.agent_status = if self.confirm_actions {
                "Capturing screen and asking the planner… You will approve each action.".into()
            } else {
                "Capturing screen and asking the planner…".into()
            };
            self.agent_text.clear();
            self.agent_actions.clear();
            self.agent_rejected.clear();
            self.pending_approval = None;
            self.scroll_to_approval = false;
            let approval_tx = if self.confirm_actions {
                let (approval_tx, approval_rx) = mpsc::channel();
                self.approval_rx = Some(approval_rx);
                Some(approval_tx)
            } else {
                self.approval_rx = None;
                None
            };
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
                        if let Some(approval_tx) = approval_tx {
                            agent = agent.with_approver(Box::new(ChannelApprover::new(approval_tx)));
                        }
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
                    self.approval_rx = None;
                    self.pending_approval = None;
                    self.scroll_to_approval = false;
                    match result {
                        Ok(run) => {
                            self.agent_actions = run.executed;
                            self.agent_rejected = run.rejected;
                            self.agent_status = if run.cancelled {
                                format!("Stopped after {} planner step(s); already-sent input may have completed.", run.steps)
                            } else if !self.agent_rejected.is_empty() {
                                format!("Finished after {} planner step(s); {} proposed action(s) denied. Real-input consent has been reset.", run.steps, self.agent_rejected.len())
                            } else {
                                format!("Finished after {} planner step(s). Real-input consent has been reset.", run.steps)
                            };
                            if self.speak_replies && !run.cancelled && !run.final_text.trim().is_empty() {
                                self.begin_speak(run.final_text);
                            }
                        }
                        Err(error) => self.agent_status = format!("Task failed: {error}"),
                    }
                    finished = true;
                }
            }
        }
        if self.pending_approval.is_none() && !finished {
            if let Some(receiver) = &self.approval_rx {
                if let Ok(pending) = receiver.try_recv() {
                    self.pending_approval = Some(pending);
                    self.scroll_to_approval = true;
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
                self.approval_rx = None;
                self.pending_approval = None;
                self.scroll_to_approval = false;
                self.agent_status = "Task worker stopped unexpectedly.".into();
            }
        }
    }

    fn poll_voice(&mut self) {
        let messages: Vec<VoiceUiMessage> = self.voice_rx.as_ref()
            .map(|receiver| receiver.try_iter().collect())
            .unwrap_or_default();
        for message in messages {
            match message {
                VoiceUiMessage::Transcript(result) => {
                    self.voice_busy = false;
                    match result {
                        Ok(text) => {
                            if !self.prompt.is_empty() && !self.prompt.ends_with(char::is_whitespace) {
                                self.prompt.push(' ');
                            }
                            self.prompt.push_str(&text);
                            self.voice_status = format!("Voice: transcribed {} character(s) into the prompt.", text.chars().count());
                        }
                        Err(error) => self.voice_status = format!("Voice: transcription failed: {error}"),
                    }
                }
                VoiceUiMessage::Status(status) => self.voice_status = status,
            }
        }
        let disconnected = self.voice_rx.as_ref()
            .is_some_and(|receiver| matches!(receiver.try_recv(), Err(TryRecvError::Disconnected)));
        if disconnected {
            self.voice_rx = None;
            self.voice_busy = false;
        }
    }

    fn start_voice_job<F>(&mut self, busy: bool, status: String, job: F)
    where
        F: FnOnce() -> VoiceUiMessage + Send + 'static,
    {
        let (tx, rx) = mpsc::channel();
        self.voice_rx = Some(rx);
        self.voice_busy = busy;
        self.voice_status = status;
        thread::spawn(move || {
            let _ = tx.send(job());
        });
    }

    fn begin_recording(&mut self) {
        match skybive_audio::Recorder::start() {
            Ok(recorder) => {
                self.recording = Some(recorder);
                self.voice_status = "Voice: recording… click Stop & transcribe when finished.".into();
            }
            Err(error) => self.voice_status = format!("Voice: {error}"),
        }
    }

    fn finish_recording(&mut self) {
        let Some(recorder) = self.recording.take() else { return; };
        let wav = match recorder.stop() {
            Ok(wav) => wav,
            Err(error) => {
                self.voice_status = format!("Voice: {error}");
                return;
            }
        };
        self.flush_now();
        if let Err(error) = self.persist_active_key() {
            self.voice_status = format!("Voice: {error}");
            return;
        }
        let profile = self.config.speech_to_text.clone();
        let key = match get_key(ModelRole::SpeechToText) {
            Ok(key) if !key.is_empty() => key,
            Ok(_) => {
                self.voice_status = "Voice: save a Speech to text API key in Provider settings first.".into();
                return;
            }
            Err(error) => {
                self.voice_status = format!("Voice: could not read the Speech to text key from the OS vault: {error}");
                return;
            }
        };
        self.start_voice_job(true, "Voice: transcribing recording…".into(), move || {
            let kind = profile.provider;
            let url = if kind == ProviderKind::Custom { profile.base_url.trim().to_owned() } else { kind.default_base_url().to_owned() };
            let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
                .map_err(|_| "Could not start the voice runtime".to_owned())
                .and_then(|runtime| runtime.block_on(async move {
                    let provider = HttpProvider::new(kind, url, profile.model, key).map_err(|error| error.to_string())?;
                    provider.transcribe_wav(wav).await.map_err(|error| error.to_string())
                }));
            VoiceUiMessage::Transcript(result)
        });
    }

    fn begin_speak(&mut self, text: String) {
        self.flush_now();
        if let Err(error) = self.persist_active_key() {
            self.voice_status = format!("Voice: {error}");
            return;
        }
        let profile = self.config.text_to_speech.clone();
        let key = match get_key(ModelRole::TextToSpeech) {
            Ok(key) if !key.is_empty() => key,
            Ok(_) => {
                self.voice_status = "Voice: save a Text to speech API key in Provider settings to hear replies.".into();
                return;
            }
            Err(error) => {
                self.voice_status = format!("Voice: could not read the Text to speech key from the OS vault: {error}");
                return;
            }
        };
        self.start_voice_job(false, "Voice: synthesizing speech…".into(), move || {
            let kind = profile.provider;
            let url = if kind == ProviderKind::Custom { profile.base_url.trim().to_owned() } else { kind.default_base_url().to_owned() };
            let result = tokio::runtime::Builder::new_current_thread().enable_all().build()
                .map_err(|_| "Could not start the voice runtime".to_owned())
                .and_then(|runtime| runtime.block_on(async move {
                    let provider = HttpProvider::new(kind, url, profile.model, key).map_err(|error| error.to_string())?;
                    let wav = provider.speak_wav(&text).await.map_err(|error| error.to_string())?;
                    skybive_audio::play_wav(wav).map_err(|error| error.to_string())
                }));
            match result {
                Ok(()) => VoiceUiMessage::Status("Voice: playing spoken reply.".into()),
                Err(error) => VoiceUiMessage::Status(format!("Voice: could not speak reply: {error}")),
            }
        });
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
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        // Every viewport is cleared to full transparency. The main window paints its own
        // opaque background, while the floating Bloom viewport stays truly transparent.
        [0.0, 0.0, 0.0, 0.0]
    }

    fn update(&mut self, context: &egui::Context, _frame: &mut eframe::Frame) {
        if !self.styled {
            apply_style(context);
            self.styled = true;
        }
        self.poll_test();
        self.poll_agent();
        self.poll_voice();
        self.flush_due_save();
        if context.input(|input| input.viewport().close_requested()) {
            self.commit_key_silent();
            self.flush_now();
        }
        if let Some(since) = self.dirty_since {
            let remaining = SAVE_DEBOUNCE.saturating_sub(since.elapsed());
            context.request_repaint_after(remaining.max(Duration::from_millis(16)));
        }
        if self.show_agent {
            context.request_repaint_after(Duration::from_millis(33));
        } else if self.testing || self.agent_running || self.voice_busy {
            context.request_repaint_after(Duration::from_millis(120));
        }

        let mut actions = UiActions::default();
        draw_header(context, self, &mut actions);
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(BG))
            .show(context, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::default()
                        .inner_margin(egui::Margin::symmetric(20.0, 0.0))
                        .show(ui, |ui| {
                            ui.set_width(ui.available_width());
                            ui.add_space(14.0);
                            if self.show_agent {
                                self.draw_task_tab(ui, &mut actions);
                            } else {
                                self.draw_settings_tab(ui, &mut actions);
                            }
                            ui.add_space(18.0);
                        });
                });
            });

        if self.overlay_enabled {
            show_bloom_overlay(context, self.agent_running);
        }

        if let Some(show_agent) = actions.switch_tab {
            if self.show_agent != show_agent {
                self.commit_key_silent();
                self.flush_now();
                self.show_agent = show_agent;
            }
        }
        if let Some(role) = actions.switch_role {
            self.switch_role(role);
        }
        if actions.remove_key {
            self.remove_key();
        } else if actions.save_key {
            self.save_key();
        } else if actions.commit_key {
            self.commit_key_silent();
        }
        if actions.save_settings {
            self.commit_key_silent();
            self.persist(true);
        }
        if actions.test {
            self.begin_test();
        }
        if actions.run_agent {
            self.begin_agent();
        }
        if actions.approve || actions.deny {
            if let Some(pending) = self.pending_approval.take() {
                if actions.approve {
                    pending.approve();
                    self.agent_status = "Approved action; continuing…".into();
                } else {
                    pending.deny();
                    self.agent_status = "Denied action; telling the planner…".into();
                }
            }
        }
        if actions.stop_recording {
            self.finish_recording();
        } else if actions.start_recording {
            self.begin_recording();
        }
    }
}

impl SettingsApp {
    fn draw_task_tab(&mut self, ui: &mut egui::Ui, actions: &mut UiActions) {
        let waiting_approval = self.pending_approval.is_some();
        let headline = if waiting_approval {
            ("Waiting for your approval", WARN)
        } else if self.agent_running {
            ("Working on your task", ACCENT)
        } else {
            ("Ready when you are", OK)
        };
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("●").size(11.0).color(headline.1));
                ui.label(RichText::new(headline.0).size(16.0).strong().color(INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let stop_clicked = self.agent_running
                        && ui.add(egui::Button::new(RichText::new("Stop task").color(WARN)).rounding(egui::Rounding::same(9.0))).clicked();
                    if stop_clicked {
                        if let Some(cancel) = &self.agent_cancel {
                            cancel.store(true, Ordering::Relaxed);
                        }
                    }
                });
            });
            ui.add_space(2.0);
            ui.label(RichText::new("SkyBive reads your screen, asks the planner for one step at a time, and acts only when you allow it.").size(12.0).color(MUTED));
        });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new("What should SkyBive do?").size(15.0).strong().color(INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("{} chars", self.prompt.chars().count())).size(11.0).color(MUTED));
                });
            });
            ui.add_space(6.0);
            ui.add(
                egui::TextEdit::multiline(&mut self.prompt)
                    .hint_text("For example: Find the document window and tell me its title")
                    .desired_rows(3)
                    .desired_width(f32::INFINITY),
            );
            ui.add_space(10.0);
            ui.add_enabled_ui(!self.agent_running, |ui| {
                let control_label = if self.real_input_enabled {
                    RichText::new("Allow SkyBive to control mouse & keyboard for this task").strong().color(OK)
                } else {
                    RichText::new("Allow SkyBive to control mouse & keyboard for this task (required to run)").strong().color(WARN)
                };
                ui.checkbox(&mut self.real_input_enabled, control_label);
                ui.checkbox(&mut self.confirm_actions, "Ask me to approve every action before it runs");
            });
            ui.label(RichText::new("Mouse/keyboard control is off by default and resets when the task ends.").size(11.0).color(MUTED));
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let run_button = if self.agent_running {
                    egui::Button::new(RichText::new("Working…").strong())
                        .rounding(egui::Rounding::same(10.0))
                        .min_size(Vec2::new(150.0, 36.0))
                } else {
                    egui::Button::new(RichText::new("Start task").strong().color(Color32::WHITE))
                        .fill(ACCENT)
                        .stroke(egui::Stroke::NONE)
                        .rounding(egui::Rounding::same(10.0))
                        .min_size(Vec2::new(150.0, 36.0))
                };
                if ui.add_enabled(!self.agent_running, run_button).clicked() {
                    actions.run_agent = true;
                }
                ui.checkbox(&mut self.overlay_enabled, "Floating Bloom overlay");
            });
            ui.add_space(8.0);
            let needs_attention = status_needs_attention(&self.agent_status);
            let active = self.agent_running || waiting_approval;
            let (fill, border, text_color, dot) = if needs_attention {
                (WARN_BG, Color32::from_rgb(242, 214, 158), WARN, WARN)
            } else if active {
                (ACCENT_SOFT, Color32::from_rgb(183, 220, 246), INK, ACCENT)
            } else {
                (CARD_SOFT, BORDER, INK, OK)
            };
            egui::Frame::default()
                .fill(fill)
                .stroke(egui::Stroke::new(1.0_f32, border))
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::symmetric(10.0, 8.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new("●").size(10.0).color(dot));
                        ui.label(RichText::new(&self.agent_status).size(12.5).color(text_color));
                        if self.agent_running {
                            ui.spinner();
                        }
                    });
                });
        });

        if let Some(pending) = &self.pending_approval {
            ui.add_space(12.0);
            let should_scroll = self.scroll_to_approval;
            let response = egui::Frame::default()
                .fill(WARN_BG)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(242, 214, 158)))
                .rounding(egui::Rounding::same(14.0))
                .inner_margin(egui::Margin::same(16.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new("Approve this action?").size(15.0).strong().color(Color32::from_rgb(120, 73, 10)));
                    ui.add_space(2.0);
                    ui.label(RichText::new(action_summary(&pending.action)).size(13.0).color(Color32::from_rgb(80, 56, 20)));
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        if ui.add(egui::Button::new(RichText::new("Approve").strong().color(Color32::WHITE)).fill(ACCENT).stroke(egui::Stroke::NONE).rounding(egui::Rounding::same(9.0)).min_size(Vec2::new(92.0, 32.0))).clicked() {
                            actions.approve = true;
                        }
                        if ui.add(egui::Button::new("Deny").rounding(egui::Rounding::same(9.0)).min_size(Vec2::new(92.0, 32.0))).clicked() {
                            actions.deny = true;
                        }
                    });
                });
            if should_scroll {
                response.response.scroll_to_me(Some(egui::Align::Center));
            }
            if self.scroll_to_approval {
                self.scroll_to_approval = false;
            }
        }

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(RichText::new("Activity").size(15.0).strong().color(INK));
            ui.add_space(4.0);
            if self.agent_text.is_empty() && self.agent_actions.is_empty() && self.agent_rejected.is_empty() {
                ui.label(RichText::new("Planner replies and executed actions will appear here.").size(12.0).color(MUTED));
            }
            if !self.agent_text.is_empty() {
                egui::Frame::default()
                    .fill(CARD_SOFT)
                    .rounding(egui::Rounding::same(10.0))
                    .inner_margin(egui::Margin::same(10.0))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.label(RichText::new(&self.agent_text).size(12.5).color(INK));
                    });
            }
            if !self.agent_actions.is_empty() || !self.agent_rejected.is_empty() {
                if !self.agent_text.is_empty() {
                    ui.add_space(8.0);
                }
                for action in &self.agent_actions {
                    ui.label(RichText::new(format!("● Executed: {}", action_summary(action))).size(12.0).color(OK));
                }
                for action in &self.agent_rejected {
                    ui.label(RichText::new(format!("× Denied: {}", action_summary(action))).size(12.0).color(WARN));
                }
            }
        });

        ui.add_space(12.0);
        card(ui, |ui| {
            ui.label(RichText::new("Voice").size(15.0).strong().color(INK));
            ui.add_space(4.0);
            let recording = self.recording.is_some();
            let can_toggle = !self.agent_running && !self.voice_busy;
            ui.horizontal(|ui| {
                let label = if recording { "Stop & transcribe" } else { "Record voice" };
                if ui.add_enabled(can_toggle, egui::Button::new(label).rounding(egui::Rounding::same(9.0)).min_size(Vec2::new(132.0, 32.0))).clicked() {
                    if recording {
                        actions.stop_recording = true;
                    } else {
                        actions.start_recording = true;
                    }
                }
                if self.voice_busy {
                    ui.spinner();
                }
                ui.add_enabled(!self.agent_running, egui::Checkbox::new(&mut self.speak_replies, "Speak final replies aloud"));
            });
            ui.add_space(2.0);
            ui.label(RichText::new(&self.voice_status).size(11.5).color(MUTED));
        });

        ui.add_space(10.0);
        ui.label(RichText::new("Safety: screen frames and requested screenshot crops are sent to your selected planner. Mouse/keyboard control is opt-in for each task and resets when it ends. With per-action approval on, every proposed action waits for your Approve or Deny before it runs. Stop prevents later actions but cannot undo input already sent. Avoid sensitive screens.").size(11.0).color(MUTED));
    }

    fn draw_settings_tab(&mut self, ui: &mut egui::Ui, actions: &mut UiActions) {
        ui.label(RichText::new("Connect your providers").size(19.0).strong().color(INK));
        ui.add_space(2.0);
        ui.label(RichText::new("Each role can use its own provider, model, and key. Provider and model changes save automatically after a short pause, and a new API key is saved as soon as you leave the field.").size(12.0).color(MUTED));
        if let Some(error) = self.load_error.clone() {
            ui.add_space(10.0);
            egui::Frame::default()
                .fill(WARN_BG)
                .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgb(242, 214, 158)))
                .rounding(egui::Rounding::same(12.0))
                .inner_margin(egui::Margin::symmetric(14.0, 10.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(error).size(12.0).color(WARN));
                });
        }
        ui.add_space(12.0);

        ui.horizontal_wrapped(|ui| {
            for role in ModelRole::ALL {
                let selected = role == self.active_role;
                let has_key = self.saved_roles[role_index(role)];
                let text = RichText::new(format!("{}  {}", if has_key { "●" } else { "○" }, role.label()))
                    .size(12.5)
                    .strong()
                    .color(if selected { ACCENT_DEEP } else { INK });
                let button = egui::Button::new(text)
                    .fill(if selected { ACCENT_SOFT } else { CARD })
                    .stroke(egui::Stroke::new(1.0_f32, if selected { ACCENT } else { BORDER }))
                    .rounding(egui::Rounding::same(10.0))
                    .min_size(Vec2::new(126.0, 36.0));
                if ui.add(button).clicked() && !selected {
                    actions.switch_role = Some(role);
                }
            }
        });
        ui.add_space(12.0);

        let has_key = self.has_saved_key();
        let profile = self.config.profile(self.active_role).clone();
        let mut provider = profile.provider;
        let mut model = profile.model.clone();
        let mut base_url = self.custom_url.clone();
        card(ui, |ui| {
            ui.horizontal(|ui| {
                ui.label(RichText::new(format!("{} configuration", self.active_role.label())).size(15.0).strong().color(INK));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if has_key {
                        status_pill(ui, "Key saved in OS vault", OK_SOFT, OK, OK);
                    } else {
                        status_pill(ui, "No saved key", CARD_SOFT, MUTED, Color32::from_rgb(160, 178, 192));
                    }
                });
            });
            ui.add_space(10.0);
            field_label(ui, "PROVIDER");
            egui::ComboBox::from_id_salt("provider_select")
                .selected_text(provider.label())
                .width(ui.available_width())
                .show_ui(ui, |ui| {
                    for kind in ProviderKind::ALL {
                        ui.selectable_value(&mut provider, kind, kind.label());
                    }
                });
            ui.add_space(8.0);
            field_label(ui, "MODEL");
            ui.add(egui::TextEdit::singleline(&mut model).hint_text("e.g. gpt-4o-mini").desired_width(f32::INFINITY));
            if provider == ProviderKind::Custom {
                ui.add_space(8.0);
                field_label(ui, "BASE URL (OPENAI-COMPATIBLE)");
                ui.add(egui::TextEdit::singleline(&mut base_url).hint_text("https://your-provider.example/v1").desired_width(f32::INFINITY));
            } else {
                ui.add_space(4.0);
                ui.label(RichText::new(format!("Endpoint: {}", provider.default_base_url())).size(11.0).color(MUTED));
            }
            ui.add_space(10.0);
            field_label(ui, "API KEY");
            let key_response = ui.add(
                egui::TextEdit::singleline(&mut self.api_key_input)
                    .password(true)
                    .hint_text("Paste key — stored in the OS vault, never in settings.toml")
                    .desired_width(f32::INFINITY),
            );
            if key_response.lost_focus() {
                if ui.input(|input| input.key_pressed(egui::Key::Enter)) {
                    actions.save_key = true;
                } else {
                    actions.commit_key = true;
                }
            }
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                let save_label = if has_key { "Update key in OS vault" } else { "Save key to OS vault" };
                if ui.add(egui::Button::new(save_label).rounding(egui::Rounding::same(9.0))).clicked() {
                    actions.save_key = true;
                }
                if has_key && ui.add(egui::Button::new(RichText::new("Remove saved key").color(WARN)).rounding(egui::Rounding::same(9.0))).clicked() {
                    actions.remove_key = true;
                }
            });
            ui.add_space(2.0);
            ui.label(RichText::new("Leaving the key field with a new value saves it automatically. Keys are kept in Windows Credential Manager and never written to settings.toml.").size(11.0).color(MUTED));
        });

        let changed = {
            let stored = self.config.profile_mut(self.active_role);
            let changed = stored.provider != provider || stored.model != model || stored.base_url != base_url;
            if changed {
                stored.provider = provider;
                stored.model = model;
                stored.base_url = base_url.clone();
            }
            changed
        };
        if changed {
            self.custom_url = base_url;
            self.mark_dirty();
        }

        ui.add_space(12.0);
        let failed = self.status.starts_with("Connection test failed")
            || self.status.starts_with("Connection failed")
            || self.status.starts_with("Could not")
            || self.status.starts_with("Enter a ")
            || self.status.starts_with("Add an ");
        let status_text = self.status.clone();
        let save_error = self.save_error.clone();
        let testing = self.testing;
        card(ui, |ui| {
            ui.horizontal(|ui| {
                let test_label = if testing { "Testing…" } else { "Test connection" };
                let test_button = egui::Button::new(RichText::new(test_label).strong().color(Color32::WHITE))
                    .fill(ACCENT)
                    .stroke(egui::Stroke::NONE)
                    .rounding(egui::Rounding::same(10.0))
                    .min_size(Vec2::new(158.0, 36.0));
                if ui.add_enabled(!testing, test_button).clicked() {
                    actions.test = true;
                }
                if ui.add(egui::Button::new("Save now").rounding(egui::Rounding::same(10.0)).min_size(Vec2::new(96.0, 36.0))).clicked() {
                    actions.save_settings = true;
                }
                if testing {
                    ui.spinner();
                }
            });
            ui.add_space(8.0);
            egui::Frame::default()
                .fill(if failed { WARN_BG } else { CARD_SOFT })
                .rounding(egui::Rounding::same(10.0))
                .inner_margin(egui::Margin::same(10.0))
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.label(RichText::new(&status_text).size(12.5).color(if failed { WARN } else { INK }));
                    if let Some(error) = &save_error {
                        ui.label(RichText::new(format!("Last save error: {error}")).size(11.5).color(WARN));
                    }
                });
        });
        ui.add_space(8.0);
        ui.label(RichText::new("Settings are stored per user in %APPDATA%\\SkyBive\\settings.toml. Provider response bodies and API keys are never logged.").size(11.0).color(MUTED));
    }
}

fn status_needs_attention(status: &str) -> bool {
    ["Enter a task", "Nothing ran", "No Planner", "The Planner", "Could not", "Task failed", "Task worker"]
        .into_iter()
        .any(|prefix| status.starts_with(prefix))
}

fn role_index(role: ModelRole) -> usize {
    match role {
        ModelRole::Planner => 0,
        ModelRole::Vision => 1,
        ModelRole::SpeechToText => 2,
        ModelRole::TextToSpeech => 3,
    }
}

fn apply_style(context: &egui::Context) {
    let mut style = (*context.style()).clone();
    style.visuals = egui::Visuals::light();
    style.visuals.panel_fill = BG;
    style.visuals.window_fill = CARD;
    style.visuals.extreme_bg_color = Color32::from_rgb(238, 245, 252);
    style.visuals.faint_bg_color = Color32::from_rgb(246, 250, 254);
    style.visuals.override_text_color = Some(INK);
    style.visuals.selection.bg_fill = ACCENT;
    style.visuals.selection.stroke = egui::Stroke::new(1.0_f32, Color32::WHITE);
    style.visuals.widgets.noninteractive.fg_stroke = egui::Stroke::new(1.0_f32, INK);
    style.visuals.widgets.noninteractive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.inactive.bg_fill = Color32::from_rgb(235, 243, 250);
    style.visuals.widgets.inactive.weak_bg_fill = Color32::from_rgb(235, 243, 250);
    style.visuals.widgets.inactive.bg_stroke = egui::Stroke::new(1.0_f32, BORDER);
    style.visuals.widgets.inactive.fg_stroke = egui::Stroke::new(1.0_f32, INK);
    style.visuals.widgets.inactive.rounding = egui::Rounding::same(9.0);
    style.visuals.widgets.hovered.bg_fill = Color32::from_rgb(224, 239, 251);
    style.visuals.widgets.hovered.weak_bg_fill = Color32::from_rgb(224, 239, 251);
    style.visuals.widgets.hovered.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.hovered.fg_stroke = egui::Stroke::new(1.0_f32, INK);
    style.visuals.widgets.hovered.rounding = egui::Rounding::same(9.0);
    style.visuals.widgets.active.bg_fill = Color32::from_rgb(206, 231, 249);
    style.visuals.widgets.active.weak_bg_fill = Color32::from_rgb(206, 231, 249);
    style.visuals.widgets.active.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.active.fg_stroke = egui::Stroke::new(1.0_f32, INK);
    style.visuals.widgets.active.rounding = egui::Rounding::same(9.0);
    style.visuals.widgets.open.bg_fill = Color32::from_rgb(224, 239, 251);
    style.visuals.widgets.open.weak_bg_fill = Color32::from_rgb(224, 239, 251);
    style.visuals.widgets.open.bg_stroke = egui::Stroke::new(1.0_f32, ACCENT);
    style.visuals.widgets.open.fg_stroke = egui::Stroke::new(1.0_f32, INK);
    style.visuals.widgets.open.rounding = egui::Rounding::same(9.0);
    style.spacing.item_spacing = Vec2::new(8.0, 8.0);
    style.spacing.button_padding = Vec2::new(14.0, 7.0);
    style.spacing.interact_size.y = 30.0;
    context.set_style(style);
}

fn draw_header(context: &egui::Context, app: &SettingsApp, actions: &mut UiActions) {
    egui::TopBottomPanel::top("skybive_header")
        .frame(
            egui::Frame::default()
                .fill(CARD)
                .inner_margin(egui::Margin::symmetric(20.0, 12.0))
                .stroke(egui::Stroke::new(1.0_f32, BORDER)),
        )
        .show(context, |ui| {
            let time = context.input(|input| input.time);
            ui.horizontal(|ui| {
                draw_bloom_mark(ui, 40.0, time);
                ui.add_space(6.0);
                let brand_width = (ui.available_width() - 190.0).max(260.0);
                ui.allocate_ui_with_layout(Vec2::new(brand_width, 42.0), egui::Layout::top_down(egui::Align::Min), |ui| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("SkyBive").size(22.0).strong().color(INK));
                        pill(ui, &format!("v{}", env!("CARGO_PKG_VERSION")), ACCENT_SOFT, ACCENT_DEEP);
                    });
                    ui.label(RichText::new("Screen-aware desktop assistant · bring your own keys").size(12.0).color(MUTED));
                });
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if app.save_error.is_some() {
                        status_pill(ui, "Save failed", WARN_BG, WARN, WARN);
                    } else if app.dirty_since.is_some() {
                        status_pill(ui, "Saving…", ACCENT_SOFT, ACCENT_DEEP, ACCENT);
                    } else if app.last_saved_at.is_some() {
                        status_pill(ui, "All changes saved", OK_SOFT, OK, OK);
                    } else {
                        status_pill(ui, "Auto-save on", CARD_SOFT, MUTED, Color32::from_rgb(150, 175, 195));
                    }
                });
            });
            ui.add_space(10.0);
            ui.horizontal(|ui| {
                let task_text = RichText::new("Assistant").size(13.5).strong().color(if app.show_agent { Color32::WHITE } else { INK });
                let task_button = egui::Button::new(task_text)
                    .fill(if app.show_agent { ACCENT } else { CARD_SOFT })
                    .stroke(if app.show_agent { egui::Stroke::NONE } else { egui::Stroke::new(1.0_f32, BORDER) })
                    .rounding(egui::Rounding::same(10.0))
                    .min_size(Vec2::new(132.0, 34.0));
                if ui.add(task_button).clicked() && !app.show_agent {
                    actions.switch_tab = Some(true);
                }
                let providers_text = RichText::new("Provider settings").size(13.5).strong().color(if app.show_agent { INK } else { Color32::WHITE });
                let providers_button = egui::Button::new(providers_text)
                    .fill(if app.show_agent { CARD_SOFT } else { ACCENT })
                    .stroke(if app.show_agent { egui::Stroke::new(1.0_f32, BORDER) } else { egui::Stroke::NONE })
                    .rounding(egui::Rounding::same(10.0))
                    .min_size(Vec2::new(152.0, 34.0));
                if ui.add(providers_button).clicked() && app.show_agent {
                    actions.switch_tab = Some(false);
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.label(RichText::new(format!("Floating Bloom: {}", if app.overlay_enabled { "on" } else { "off" })).size(11.5).color(MUTED));
                });
            });
        });
}

fn card<R>(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui) -> R) -> R {
    egui::Frame::default()
        .fill(CARD)
        .stroke(egui::Stroke::new(1.0_f32, BORDER))
        .rounding(egui::Rounding::same(14.0))
        .inner_margin(egui::Margin::same(16.0))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            add_contents(ui)
        })
        .inner
}

fn field_label(ui: &mut egui::Ui, text: &str) {
    ui.label(RichText::new(text).size(11.0).strong().color(MUTED));
}

fn pill(ui: &mut egui::Ui, text: &str, fill: Color32, color: Color32) {
    egui::Frame::default()
        .fill(fill)
        .rounding(egui::Rounding::same(999.0))
        .inner_margin(egui::Margin::symmetric(9.0, 3.0))
        .show(ui, |ui| {
            ui.label(RichText::new(text).size(10.5).strong().color(color));
        });
}

fn status_pill(ui: &mut egui::Ui, text: &str, fill: Color32, color: Color32, dot: Color32) {
    egui::Frame::default()
        .fill(fill)
        .rounding(egui::Rounding::same(999.0))
        .inner_margin(egui::Margin::symmetric(10.0, 4.0))
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 5.0;
                ui.label(RichText::new("●").size(9.0).color(dot));
                ui.label(RichText::new(text).size(11.0).strong().color(color));
            });
        });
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
        Action::ScreenshotCrop { x, y, width, height } => format!("cropped screenshot at ({x:.2}, {y:.2}) sized {width:.2} × {height:.2}"),
        Action::AskUser { question } => format!("asked: {question}"),
    }
}

fn show_bloom_overlay(context: &egui::Context, acting: bool) {
    let id = egui::ViewportId::from_hash_of("skybive_bloom_overlay");
    let viewport = egui::ViewportBuilder::default()
        .with_title("SkyBive Bloom")
        .with_inner_size([172.0, 200.0])
        .with_position([878.0, 18.0])
        .with_always_on_top()
        .with_decorations(false)
        .with_transparent(true)
        .with_mouse_passthrough(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_active(false);
    context.show_viewport_immediate(id, viewport, |overlay_context, _class| {
        overlay_context.request_repaint_after(Duration::from_millis(33));
        let time = overlay_context.input(|input| input.time);
        egui::CentralPanel::default()
            .frame(egui::Frame::default().fill(Color32::TRANSPARENT).inner_margin(0.0))
            .show(overlay_context, |ui| {
                ui.add_space(6.0);
                ui.vertical_centered(|ui| {
                    draw_bloom(ui, time);
                    egui::Frame::default()
                        .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 214))
                        .rounding(egui::Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(11.0, 3.0))
                        .show(ui, |ui| {
                            ui.label(RichText::new("SkyBive").size(12.0).strong().color(Color32::from_rgb(20, 54, 86)));
                        });
                    ui.add_space(4.0);
                    egui::Frame::default()
                        .fill(Color32::from_rgba_unmultiplied(255, 255, 255, 214))
                        .rounding(egui::Rounding::same(999.0))
                        .inner_margin(egui::Margin::symmetric(11.0, 5.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 5.0;
                                ui.label(RichText::new("●").size(10.0).color(if acting { Color32::from_rgb(23, 172, 215) } else { Color32::from_rgb(112, 188, 222) }));
                                ui.label(RichText::new(if acting { "Working" } else { "Ready" }).size(11.5).strong().color(Color32::from_rgb(35, 69, 98)));
                            });
                        });
                });
            });
    });
}

fn draw_bloom_mark(ui: &mut egui::Ui, side: f32, time: f64) {
    let (rect, _) = ui.allocate_exact_size(Vec2::splat(side), egui::Sense::hover());
    paint_bloom(ui.painter(), rect.center(), side, time);
}

fn draw_bloom(ui: &mut egui::Ui, time: f64) {
    let pulse = 1.0 + (time * 1.8).sin() as f32 * 0.035;
    draw_bloom_mark(ui, 104.0 * pulse, time);
}

fn paint_bloom(painter: &egui::Painter, center: egui::Pos2, side: f32, _time: f64) {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(target_os = "windows")]
    #[test]
    fn windows_native_vault_backend_is_active() {
        let builder = keyring::windows::default_credential_builder();
        assert!(
            builder.as_any().is::<keyring::windows::WinCredentialBuilder>(),
            "keyring must use Windows Credential Manager, not the in-memory mock store"
        );
    }

    #[test]
    fn credential_vault_round_trip() {
        // Uses a throwaway service/account so real role keys are never touched.
        let account = format!("selftest-{}", std::process::id());
        let entry = Entry::new("com.skybive.desktop.selftest", &account).expect("build vault entry");
        let _ = entry.delete_credential();
        entry
            .set_password("skybive-selftest-key")
            .expect("store key in the OS vault");
        assert_eq!(
            entry.get_password().expect("read key back from the OS vault"),
            "skybive-selftest-key"
        );
        entry.delete_credential().expect("remove the test key");
        assert!(matches!(entry.get_password(), Err(keyring::Error::NoEntry)));
    }
}
