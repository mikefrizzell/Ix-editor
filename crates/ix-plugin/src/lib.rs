pub mod registry;

use anyhow::Result;
use ix_core::{CommandInfo, Mode, NoteId, NoteMetadata, NoteState, StateCounts};
pub use registry::{GardenStatsPlugin, GraphExportPlugin, PluginHost};
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PluginManifest {
    pub id: String,
    pub name: String,
    pub version: String,
    pub description: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GardenEvent {
    GardenLoaded {
        note_count: usize,
        edge_count: usize,
    },
    NoteOpened(NoteId),
    NoteSaved(NoteId),
    NoteCreated(NoteId),
    StateChanged {
        id: NoteId,
        from: NoteState,
        to: NoteState,
    },
    ModeChanged {
        from: Mode,
        to: Mode,
    },
}

/// Side-effect requests returned by plugins so `ix-plugin` stays decoupled from `ratatui` and I/O.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PluginAction {
    Notify(String),
    InsertText(String),
    RegisterCommand(CommandInfo),
    WriteFile { filename: PathBuf, content: String },
}

/// Lightweight graph snapshot exposed to plugins (e.g. exporters) without exposing store internals.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExportNote {
    pub id: NoteId,
    pub name: String,
    pub state: NoteState,
    pub date: String,
    pub tags: Vec<String>,
    pub projects: Vec<String>,
    pub outgoing: Vec<NoteId>,
    pub backlinks: Vec<NoteId>,
}

/// Read-only view of editor & garden state passed to plugins, plus an action queue.
#[derive(Debug)]
pub struct PluginContext {
    pub active_note: Option<NoteMetadata>,
    pub state_counts: StateCounts,
    pub total_edges: usize,
    pub orphan_count: usize,
    pub promotion_candidate_count: usize,
    pub notes: Vec<ExportNote>,
    actions: Vec<PluginAction>,
}

impl PluginContext {
    pub fn new(
        active_note: Option<NoteMetadata>,
        state_counts: StateCounts,
        total_edges: usize,
        orphan_count: usize,
        promotion_candidate_count: usize,
    ) -> Self {
        Self {
            active_note,
            state_counts,
            total_edges,
            orphan_count,
            promotion_candidate_count,
            notes: Vec::new(),
            actions: Vec::new(),
        }
    }

    pub fn with_notes(mut self, notes: Vec<ExportNote>) -> Self {
        self.notes = notes;
        self
    }

    pub fn write_file(&mut self, filename: impl Into<PathBuf>, content: impl Into<String>) {
        self.actions.push(PluginAction::WriteFile {
            filename: filename.into(),
            content: content.into(),
        });
    }

    pub fn notify(&mut self, message: impl Into<String>) {
        self.actions.push(PluginAction::Notify(message.into()));
    }

    pub fn insert_text(&mut self, text: impl Into<String>) {
        self.actions.push(PluginAction::InsertText(text.into()));
    }

    pub fn register_command(
        &mut self,
        name: impl Into<String>,
        description: impl Into<String>,
        source: impl Into<String>,
    ) {
        self.actions
            .push(PluginAction::RegisterCommand(CommandInfo {
                name: name.into(),
                description: description.into(),
                source: source.into(),
            }));
    }

    pub fn take_actions(&mut self) -> Vec<PluginAction> {
        std::mem::take(&mut self.actions)
    }
}

/// Core Rust trait plugin contract.
/// Future dynamic runtimes (e.g., `mlua` or WebAssembly) can implement this exact trait.
pub trait Plugin: Send {
    fn manifest(&self) -> PluginManifest;

    fn on_load(&mut self, _ctx: &mut PluginContext) -> Result<()> {
        Ok(())
    }

    fn on_event(&mut self, _event: &GardenEvent, _ctx: &mut PluginContext) -> Result<()> {
        Ok(())
    }

    fn on_command(&mut self, _cmd: &str, _args: &str, _ctx: &mut PluginContext) -> Result<bool> {
        Ok(false)
    }

    fn status_segment(&self) -> Option<String> {
        None
    }
}
