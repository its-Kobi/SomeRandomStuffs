//! Provider interfaces and the shared agent-facing data model.

use anyhow::{anyhow, Context, Result};
use async_trait::async_trait;
use reqwest::{Client, Method, Url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::time::Duration;

/// Supported API families. OpenAI-compatible providers share the chat-completions protocol.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ProviderKind {
    #[default]
    OpenAi,
    Anthropic,
    Gemini,
    OpenRouter,
    DeepSeek,
    Custom,
}

impl ProviderKind {
    pub const ALL: [Self; 6] = [
        Self::OpenAi,
        Self::Anthropic,
        Self::Gemini,
        Self::OpenRouter,
        Self::DeepSeek,
        Self::Custom,
    ];

    pub fn label(&self) -> &'static str {
        match self {
            Self::OpenAi => "OpenAI",
            Self::Anthropic => "Anthropic",
            Self::Gemini => "Google Gemini",
            Self::OpenRouter => "OpenRouter",
            Self::DeepSeek => "DeepSeek",
            Self::Custom => "Custom OpenAI-compatible",
        }
    }

    pub fn default_base_url(&self) -> &'static str {
        match self {
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Anthropic => "https://api.anthropic.com",
            Self::Gemini => "https://generativelanguage.googleapis.com/v1beta",
            Self::OpenRouter => "https://openrouter.ai/api/v1",
            Self::DeepSeek => "https://api.deepseek.com",
            Self::Custom => "",
        }
    }

    pub fn uses_openai_chat(&self) -> bool {
        matches!(self, Self::OpenAi | Self::OpenRouter | Self::DeepSeek | Self::Custom)
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum ModelRole {
    Planner,
    Vision,
    SpeechToText,
    TextToSpeech,
}

impl ModelRole {
    pub const ALL: [Self; 4] = [Self::Planner, Self::Vision, Self::SpeechToText, Self::TextToSpeech];

    pub fn label(self) -> &'static str {
        match self {
            Self::Planner => "Planner",
            Self::Vision => "Vision",
            Self::SpeechToText => "Speech to text",
            Self::TextToSpeech => "Text to speech",
        }
    }

    pub fn keyring_account(self) -> &'static str {
        match self {
            Self::Planner => "planner",
            Self::Vision => "vision",
            Self::SpeechToText => "speech-to-text",
            Self::TextToSpeech => "text-to-speech",
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ProviderProfile {
    pub provider: ProviderKind,
    pub model: String,
    /// Used only for Custom; included for convenience in configuration metadata.
    #[serde(default)]
    pub base_url: String,
}

impl Default for ProviderProfile {
    fn default() -> Self {
        Self {
            provider: ProviderKind::OpenAi,
            model: String::new(),
            base_url: String::new(),
        }
    }
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(default)]
pub struct AppConfig {
    pub planner: ProviderProfile,
    pub vision: ProviderProfile,
    pub speech_to_text: ProviderProfile,
    pub text_to_speech: ProviderProfile,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            planner: ProviderProfile { model: "gpt-4o-mini".into(), ..Default::default() },
            vision: ProviderProfile { model: "gpt-4o-mini".into(), ..Default::default() },
            speech_to_text: ProviderProfile { model: "gpt-4o-mini-transcribe".into(), ..Default::default() },
            text_to_speech: ProviderProfile { model: "gpt-4o-mini-tts".into(), ..Default::default() },
        }
    }
}

impl AppConfig {
    pub fn profile(&self, role: ModelRole) -> &ProviderProfile {
        match role {
            ModelRole::Planner => &self.planner,
            ModelRole::Vision => &self.vision,
            ModelRole::SpeechToText => &self.speech_to_text,
            ModelRole::TextToSpeech => &self.text_to_speech,
        }
    }

    pub fn profile_mut(&mut self, role: ModelRole) -> &mut ProviderProfile {
        match role {
            ModelRole::Planner => &mut self.planner,
            ModelRole::Vision => &mut self.vision,
            ModelRole::SpeechToText => &mut self.speech_to_text,
            ModelRole::TextToSpeech => &mut self.text_to_speech,
        }
    }
}

#[derive(Clone, Debug, Serialize)]
pub struct ChatMessage {
    pub role: String,
    pub content: Value,
}

#[derive(Clone, Debug, Serialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

#[derive(Clone, Debug, Default, Serialize)]
pub struct ProviderRequest {
    pub messages: Vec<ChatMessage>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tools: Option<Vec<ToolDefinition>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub image_url: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ProviderReply {
    pub text: String,
    pub tool_calls: Vec<Value>,
}

#[async_trait]
pub trait Provider: Send + Sync {
    async fn test_connection(&self) -> Result<()>;
    async fn complete(&self, request: ProviderRequest) -> Result<ProviderReply>;
}

/// HTTP implementation for built-in providers. Secrets are held only for the request lifetime,
/// never included in errors, tracing fields, or serialized app settings.
pub struct HttpProvider {
    client: Client,
    kind: ProviderKind,
    base_url: String,
    model: String,
    api_key: String,
}

impl HttpProvider {
    pub fn new(kind: ProviderKind, base_url: String, model: String, api_key: String) -> Result<Self> {
        let base_url = if kind == ProviderKind::Custom {
            base_url.trim().trim_end_matches('/').to_owned()
        } else {
            kind.default_base_url().trim_end_matches('/').to_owned()
        };
        if base_url.is_empty() || model.trim().is_empty() || api_key.trim().is_empty() {
            return Err(anyhow!("Provider URL, model, and API key are required"));
        }
        Url::parse(&base_url).context("Invalid provider base URL")?;
        let client = Client::builder()
            .connect_timeout(Duration::from_secs(8))
            .timeout(Duration::from_secs(25))
            .user_agent(concat!("SkyBive/", env!("CARGO_PKG_VERSION")))
            .build()
            .context("Could not initialize secure HTTP client")?;
        Ok(Self { client, kind, base_url, model, api_key })
    }

    async fn checked(&self, request: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        let response = request.send().await.context("Connection failed; check network and provider settings")?;
        if !response.status().is_success() {
            let status = response.status();
            return Err(anyhow!("Provider returned HTTP {} ({})", status.as_u16(), status.canonical_reason().unwrap_or("request rejected")));
        }
        Ok(response)
    }

    fn openai_url(&self, suffix: &str) -> String {
        format!("{}/{}", self.base_url, suffix.trim_start_matches('/'))
    }

    fn with_auth(&self, method: Method, url: String) -> reqwest::RequestBuilder {
        let req = self.client.request(method, url);
        match self.kind {
            ProviderKind::Anthropic => req.header("x-api-key", &self.api_key).header("anthropic-version", "2023-06-01"),
            ProviderKind::Gemini => req,
            _ => req.bearer_auth(&self.api_key),
        }
    }

    async fn test_gemini(&self) -> Result<()> {
        let url = format!("{}/models", self.base_url);
        self.checked(self.client.get(url).header("x-goog-api-key", &self.api_key)).await?;
        Ok(())
    }
}

#[async_trait]
impl Provider for HttpProvider {
    async fn test_connection(&self) -> Result<()> {
        match self.kind {
            ProviderKind::Gemini => self.test_gemini().await,
            ProviderKind::Anthropic => {
                self.checked(self.with_auth(Method::GET, self.openai_url("v1/models"))).await?;
                Ok(())
            }
            _ => {
                self.checked(self.with_auth(Method::GET, self.openai_url("models"))).await?;
                Ok(())
            }
        }
    }

    async fn complete(&self, request: ProviderRequest) -> Result<ProviderReply> {
        if !self.kind.uses_openai_chat() {
            return Err(anyhow!("Chat completion is currently supported for OpenAI-compatible providers; connection checks work for all providers"));
        }
        let mut messages = request.messages;
        if let Some(image_url) = request.image_url {
            if let Some(last) = messages.last_mut() {
                let text = last.content.as_str().unwrap_or_default().to_owned();
                last.content = json!([
                    {"type":"text", "text":text},
                    {"type":"image_url", "image_url":{"url":image_url}}
                ]);
            }
        }
        let mut payload = json!({"model": self.model, "messages": messages, "stream": false});
        if let Some(tools) = request.tools {
            let tool_list: Vec<Value> = tools.into_iter().map(|tool| json!({
                "type": "function",
                "function": {"name": tool.name, "description": tool.description, "parameters": tool.parameters}
            })).collect();
            payload["tools"] = json!(tool_list);
        }
        let response = self.checked(
            self.with_auth(Method::POST, self.openai_url("chat/completions")).json(&payload)
        ).await?;
        let value: Value = response.json().await.context("Provider returned an invalid response")?;
        let choice = value.get("choices").and_then(Value::as_array).and_then(|v| v.first())
            .ok_or_else(|| anyhow!("Provider response did not contain a choice"))?;
        let message = choice.get("message").ok_or_else(|| anyhow!("Provider response did not contain a message"))?;
        Ok(ProviderReply {
            text: message.get("content").and_then(Value::as_str).unwrap_or_default().to_owned(),
            tool_calls: message.get("tool_calls").and_then(Value::as_array).cloned().unwrap_or_default(),
        })
    }
}
