//! Input backend boundary. Real SendInput implementation is planned for the input deliverable.

use anyhow::Result;
use async_trait::async_trait;
use skybive_core::{Action, ActionExecutor};
use std::sync::{Arc, Mutex};

/// Deterministic test backend which records actions without touching the host computer.
#[derive(Clone, Default)]
pub struct StubInput {
    actions: Arc<Mutex<Vec<Action>>>,
}

impl StubInput {
    pub fn actions(&self) -> Vec<Action> {
        self.actions.lock().map(|actions| actions.clone()).unwrap_or_default()
    }
}

#[async_trait]
impl ActionExecutor for StubInput {
    async fn execute(&mut self, action: Action) -> Result<()> {
        self.actions.lock().map_err(|_| anyhow::anyhow!("Stub input action log was poisoned"))?.push(action);
        Ok(())
    }
}
