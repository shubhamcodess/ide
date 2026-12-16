//! Plugin host v1 (northstar §16): built-in modules with lazy activation,
//! declared permissions and crash isolation. WASM and out-of-process hosts
//! plug in behind the same [`plugin_sdk::Module`] trait later (ADR-0007).
//!
//! * Registering a module never runs its code (rule L1).
//! * The first command it contributes, or a matching trigger, activates it.
//! * A module that fails to activate or panics is disabled and reported;
//!   the daemon and other modules carry on (rule M4).
//! * Every command runs inside a call frame ([`plugin_sdk::calls`]): a
//!   module running another module's command (API 1.5) passes on the
//!   agent it runs for, and chains are cut at [`plugin_sdk::calls::MAX_DEPTH`].

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use core_events::{Emitted, EventSink};
use plugin_sdk::calls::{self, Frame};
use plugin_sdk::{
    Attribution, HostServices, Manifest, Module, ModuleContext, PluginError, glob_match,
};
use serde::Serialize;
use serde_json::{Value, json};

/// Lifecycle of a hosted module.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "state", content = "reason", rename_all = "snake_case")]
pub enum ModuleState {
    /// Known, not yet activated.
    Registered,
    /// Activated.
    Active,
    /// Disabled after a failure.
    Disabled(String),
}

/// Public view of a hosted module.
#[derive(Debug, Clone, Serialize)]
pub struct ModuleInfo {
    /// Id.
    pub id: String,
    /// Version.
    pub version: String,
    /// State.
    pub state: ModuleState,
    /// Contributed commands.
    pub commands: Vec<String>,
    /// Ledger event types the module owns (glob patterns).
    pub ledger_events: Vec<String>,
}

struct Slot {
    module: Arc<dyn Module>,
    manifest: Arc<Manifest>,
    ctx: ModuleContext,
    state: tokio::sync::Mutex<ModuleState>,
}

/// Hosts modules.
pub struct PluginHost {
    services: Arc<dyn HostServices>,
    sink: Arc<dyn EventSink>,
    slots: Mutex<HashMap<String, Arc<Slot>>>,
    commands: Mutex<HashMap<String, String>>,
}

impl std::fmt::Debug for PluginHost {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PluginHost").finish_non_exhaustive()
    }
}

impl PluginHost {
    /// Creates an empty host.
    #[must_use]
    pub fn new(services: Arc<dyn HostServices>, sink: Arc<dyn EventSink>) -> Self {
        Self {
            services,
            sink,
            slots: Mutex::new(HashMap::new()),
            commands: Mutex::new(HashMap::new()),
        }
    }

    /// Registers a built-in module without activating it.
    ///
    /// # Errors
    /// Invalid/incompatible manifest, duplicate id or command conflict.
    pub fn register(&self, module: Arc<dyn Module>) -> Result<(), PluginError> {
        let manifest = module.manifest();
        manifest.validate()?;
        let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
        let mut commands = self.commands.lock().unwrap_or_else(PoisonError::into_inner);
        if slots.contains_key(&manifest.id) {
            return Err(PluginError::InvalidManifest(format!(
                "module `{}` registered twice",
                manifest.id
            )));
        }
        if let Some(cmd) = manifest
            .contributes
            .commands
            .iter()
            .find(|c| commands.contains_key(*c))
        {
            return Err(PluginError::InvalidManifest(format!(
                "command `{cmd}` is already contributed"
            )));
        }
        for cmd in &manifest.contributes.commands {
            commands.insert(cmd.clone(), manifest.id.clone());
        }
        let manifest = Arc::new(manifest);
        let ctx = ModuleContext::new(Arc::clone(&manifest), Arc::clone(&self.services));
        slots.insert(
            manifest.id.clone(),
            Arc::new(Slot {
                module,
                manifest,
                ctx,
                state: tokio::sync::Mutex::new(ModuleState::Registered),
            }),
        );
        Ok(())
    }

    /// Runs a contributed command for a client, activating its module
    /// first if needed.
    ///
    /// # Errors
    /// Unknown command, disabled module, or the module's own error.
    pub async fn invoke(&self, command: &str, params: Value) -> Result<Value, PluginError> {
        self.run(command, params, Frame::default()).await
    }

    /// Runs a command for another module (`caller`), which must declare it
    /// in `permissions.commands` unless it is its own. The call runs for
    /// `attribution` if given, else for the agent the caller runs for.
    /// Since API 1.5.
    ///
    /// # Errors
    /// Permission denied, a chain deeper than [`calls::MAX_DEPTH`], unknown
    /// command, disabled module, or the module's own error.
    pub async fn invoke_from(
        &self,
        caller: &str,
        command: &str,
        params: Value,
        attribution: Option<Attribution>,
    ) -> Result<Value, PluginError> {
        let manifest = Arc::clone(&self.slot(caller)?.manifest);
        let allowed = manifest.contributes.commands.iter().any(|c| c == command)
            || manifest
                .permissions
                .commands
                .iter()
                .any(|p| glob_match(p, command));
        if !allowed {
            return Err(PluginError::PermissionDenied {
                id: caller.to_owned(),
                capability: format!("run `{command}`"),
            });
        }
        if let Some(a) = &attribution
            && !a.is_valid()
        {
            return Err(PluginError::Failed(format!(
                "invalid agent id `{}`",
                a.agent
            )));
        }
        let parent = calls::current().unwrap_or_default();
        let depth = parent.depth + 1;
        if depth > calls::MAX_DEPTH {
            return Err(PluginError::Failed(format!(
                "`{command}` was called {depth} modules deep; the limit is {}",
                calls::MAX_DEPTH
            )));
        }
        let frame = Frame {
            attribution: attribution.or(parent.attribution),
            depth,
        };
        tracing::debug!(%caller, %command, depth, "module-to-module call");
        self.run(command, params, frame).await
    }

    async fn run(&self, command: &str, params: Value, frame: Frame) -> Result<Value, PluginError> {
        let id = self
            .commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(command)
            .cloned()
            .ok_or_else(|| PluginError::UnknownCommand(command.to_owned()))?;
        let slot = self.slot(&id)?;
        self.ensure_active(&slot).await?;

        let module = Arc::clone(&slot.module);
        let ctx = slot.ctx.clone();
        let cmd = command.to_owned();
        let task = tokio::spawn(calls::scope(frame, async move {
            module.invoke(&ctx, &cmd, params).await
        }));
        match task.await {
            Ok(result) => result,
            Err(join) => {
                let reason = if join.is_panic() {
                    "panicked while handling a command"
                } else {
                    "was cancelled"
                };
                self.disable(&slot, reason).await;
                Err(PluginError::Disabled {
                    id,
                    reason: reason.to_owned(),
                })
            }
        }
    }

    /// Fires an activation trigger (`panel:db`, `file:src/a.sql`, ...);
    /// returns the ids of modules activated by it.
    pub async fn fire(&self, trigger: &str) -> Vec<String> {
        let candidates: Vec<Arc<Slot>> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .filter(|s| {
                s.manifest
                    .activation
                    .on
                    .iter()
                    .any(|p| glob_match(p, trigger))
            })
            .cloned()
            .collect();
        let mut activated = Vec::new();
        for slot in candidates {
            if self.ensure_active(&slot).await.is_ok() {
                activated.push(slot.manifest.id.clone());
            }
        }
        activated
    }

    async fn ensure_active(&self, slot: &Arc<Slot>) -> Result<(), PluginError> {
        let mut state = slot.state.lock().await;
        match &*state {
            ModuleState::Active => return Ok(()),
            ModuleState::Disabled(reason) => {
                return Err(PluginError::Disabled {
                    id: slot.manifest.id.clone(),
                    reason: reason.clone(),
                });
            }
            ModuleState::Registered => {}
        }
        let module = Arc::clone(&slot.module);
        let ctx = slot.ctx.clone();
        let outcome = tokio::spawn(async move { module.activate(&ctx).await }).await;
        let id = slot.manifest.id.clone();
        match outcome {
            Ok(Ok(())) => {
                *state = ModuleState::Active;
                tracing::info!(module = %id, "module activated");
                self.sink.emit(Emitted::durable(
                    "plugin",
                    "plugin.activated",
                    json!({ "id": id }),
                ));
                Ok(())
            }
            Ok(Err(e)) => {
                let reason = format!("activation failed: {e}");
                *state = ModuleState::Disabled(reason.clone());
                self.report_disabled(&id, &reason);
                Err(PluginError::Disabled { id, reason })
            }
            Err(_) => {
                let reason = "panicked during activation".to_owned();
                *state = ModuleState::Disabled(reason.clone());
                self.report_disabled(&id, &reason);
                Err(PluginError::Disabled { id, reason })
            }
        }
    }

    async fn disable(&self, slot: &Slot, reason: &str) {
        *slot.state.lock().await = ModuleState::Disabled(reason.to_owned());
        self.report_disabled(&slot.manifest.id, reason);
    }

    fn report_disabled(&self, id: &str, reason: &str) {
        tracing::error!(module = %id, %reason, "module disabled");
        self.sink.emit(Emitted::durable(
            "plugin",
            "plugin.disabled",
            json!({ "id": id, "reason": reason }),
        ));
    }

    fn slot(&self, id: &str) -> Result<Arc<Slot>, PluginError> {
        self.slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(id)
            .cloned()
            .ok_or_else(|| PluginError::Failed(format!("module `{id}` vanished")))
    }

    /// All hosted modules.
    pub async fn list(&self) -> Vec<ModuleInfo> {
        let slots: Vec<Arc<Slot>> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        let mut out = Vec::with_capacity(slots.len());
        for s in slots {
            out.push(ModuleInfo {
                id: s.manifest.id.clone(),
                version: s.manifest.version.to_string(),
                state: s.state.lock().await.clone(),
                commands: s.manifest.contributes.commands.clone(),
                ledger_events: s.manifest.contributes.ledger_events.clone(),
            });
        }
        out.sort_by(|a, b| a.id.cmp(&b.id));
        out
    }

    /// Deactivates every active module (shutdown).
    pub async fn shutdown(&self) {
        let slots: Vec<Arc<Slot>> = self
            .slots
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .values()
            .cloned()
            .collect();
        for slot in slots {
            let mut state = slot.state.lock().await;
            if *state == ModuleState::Active {
                slot.module.deactivate().await;
                *state = ModuleState::Registered;
            }
        }
    }
}
