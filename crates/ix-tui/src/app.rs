use crate::clipboard::OsClipboard;
use crate::config::Config;
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ix_core::{
    Buffer, CommandRegistry, GardenGraph, LinkTarget, Mode, NoteFormat, NoteId, NoteState,
    PendingKey,
};
use ix_plugin::{
    ExportNote, GardenEvent, GardenStatsPlugin, GraphExportPlugin, PluginAction, PluginContext,
    PluginHost,
};
use ix_store::{DirWatcher, GardenStore, WatchEvent, link_at_char_col};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Homescreen,
    Editor,
    Tending,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TendTab {
    #[default]
    Stale,
    Orphans,
    Promotions,
    Tags,
    Projects,
}

impl TendTab {
    pub const ALL: [Self; 5] = [
        Self::Stale,
        Self::Orphans,
        Self::Promotions,
        Self::Tags,
        Self::Projects,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Stale => "Stale Sandtrout",
            Self::Orphans => "Orphans",
            Self::Promotions => "Ready for Maker",
            Self::Tags => "Tags",
            Self::Projects => "Projects",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Stale => Self::Orphans,
            Self::Orphans => Self::Promotions,
            Self::Promotions => Self::Tags,
            Self::Tags => Self::Projects,
            Self::Projects => Self::Stale,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Stale => Self::Projects,
            Self::Orphans => Self::Stale,
            Self::Promotions => Self::Orphans,
            Self::Tags => Self::Promotions,
            Self::Projects => Self::Tags,
        }
    }
}

#[derive(Debug, Clone)]
pub struct LinkCandidate {
    pub id: NoteId,
    pub name: String,
    pub state: NoteState,
}

#[derive(Debug, Clone)]
pub struct LinkCompleteState {
    /// Char offset of the opening `[[` in the buffer.
    pub open_char_idx: usize,
    pub query: String,
    pub items: Vec<LinkCandidate>,
    pub selected: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HomeSection {
    #[default]
    Promotions,
    Orphans,
    Recent,
}

impl HomeSection {
    pub fn next(self) -> Self {
        match self {
            Self::Promotions => Self::Orphans,
            Self::Orphans => Self::Recent,
            Self::Recent => Self::Promotions,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum MetaField {
    #[default]
    Name,
    State,
    Projects,
    Tags,
    Related,
}

impl MetaField {
    pub const ALL: [Self; 5] = [
        Self::Name,
        Self::State,
        Self::Projects,
        Self::Tags,
        Self::Related,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Name => "Name",
            Self::State => "State",
            Self::Projects => "Projects",
            Self::Tags => "Tags",
            Self::Related => "Related",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Name => Self::State,
            Self::State => Self::Projects,
            Self::Projects => Self::Tags,
            Self::Tags => Self::Related,
            Self::Related => Self::Name,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Name => Self::Related,
            Self::State => Self::Name,
            Self::Projects => Self::State,
            Self::Tags => Self::Projects,
            Self::Related => Self::Tags,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    LeaderMenu,
    CommandPrompt,
    SearchPrompt,
    NewNotePrompt,
    Finder,
    Plugins,
    MetadataEditor,
}

#[derive(Debug, Clone)]
pub struct FinderItem {
    pub id: NoteId,
    pub name: String,
    pub state: NoteState,
    pub format: NoteFormat,
    pub tags: Vec<String>,
    pub projects: Vec<String>,
    pub links: usize,
}

pub struct BufferSlot {
    pub buffer: Buffer,
    pub scroll_line: usize,
    pub external_conflict: bool,
    pub last_used: u64,
}

pub struct App {
    pub config: Config,
    pub store: GardenStore,
    pub watcher: DirWatcher,
    pub graph: GardenGraph,
    pub commands: CommandRegistry,
    pub plugins: PluginHost,
    pub view: View,
    pub mode: Mode,
    pub pending: PendingKey,
    pub overlay: Overlay,
    pub buffers: Vec<BufferSlot>,
    pub active_buffer: usize,
    use_counter: u64,
    pub last_editor_text_width: usize,
    pub show_inspector: bool,
    pub clipboard: OsClipboard,
    pub status_message: Option<String>,
    pub should_quit: bool,

    // Prompts & overlays
    pub input: String,
    pub last_search: String,
    pub finder_items: Vec<FinderItem>,
    pub finder_selected: usize,
    pub link_complete: Option<LinkCompleteState>,
    pub meta_field: MetaField,
    pub meta_editing: bool,

    // Homescreen & Tending state
    pub home_section: HomeSection,
    pub home_selected: usize,
    pub planet_index: usize,
    pub tend_tab: TendTab,
    pub tend_selected: usize,
    pub stale_days_threshold: i64,
}

impl App {
    pub fn new(garden_dir: impl AsRef<Path>, config: Config) -> Result<Self> {
        let store = GardenStore::open(garden_dir.as_ref())?;
        let watcher = DirWatcher::new(store.root());
        let mut commands = CommandRegistry::with_builtins();
        let plugins = PluginHost::new();

        let (summaries, warnings) = store.scan()?;
        let graph = GardenGraph::build(summaries, config.maker_link_threshold);

        let mut app = Self {
            show_inspector: config.show_inspector,
            clipboard: OsClipboard::default(),
            config,
            store,
            watcher,
            graph,
            commands: CommandRegistry::default(),
            plugins,
            view: View::Homescreen,
            mode: Mode::Normal,
            pending: PendingKey::None,
            overlay: Overlay::None,
            buffers: Vec::new(),
            active_buffer: 0,
            use_counter: 0,
            last_editor_text_width: 0,
            status_message: if warnings.is_empty() {
                None
            } else {
                Some(format!("{} note(s) failed to parse", warnings.len()))
            },
            should_quit: false,
            input: String::new(),
            last_search: String::new(),
            finder_items: Vec::new(),
            finder_selected: 0,
            link_complete: None,
            meta_field: MetaField::Name,
            meta_editing: false,
            home_section: HomeSection::Promotions,
            home_selected: 0,
            planet_index: crate::ui::random_planet_index(),
            tend_tab: TendTab::Stale,
            tend_selected: 0,
            stale_days_threshold: 7,
        };

        // Register built-in example plugins strictly via the public `Plugin` trait.
        let mut ctx = app.plugin_context();
        let mut actions = app
            .plugins
            .register(Box::new(GardenStatsPlugin::default()), &mut ctx)?;
        actions.extend(
            app.plugins
                .register(Box::new(GraphExportPlugin), &mut ctx)?,
        );
        for cmd in app.plugins.registered_commands() {
            commands.register(cmd.clone());
        }
        app.commands = commands;
        app.apply_plugin_actions(actions);
        app.emit_event(GardenEvent::GardenLoaded {
            note_count: app.graph.len(),
            edge_count: app.graph.total_edges(),
        });

        // Default Homescreen focus to the first non-empty section.
        if app.graph.promotion_suggestions().is_empty() {
            if !app.graph.orphans().is_empty() {
                app.home_section = HomeSection::Orphans;
            } else {
                app.home_section = HomeSection::Recent;
            }
        }

        Ok(app)
    }

    pub fn reload_graph(&mut self) {
        if let Ok((summaries, warnings)) = self.store.scan() {
            self.graph = GardenGraph::build(summaries, self.config.maker_link_threshold);
            if !warnings.is_empty() {
                self.status_message = Some(format!("{} parse warning(s)", warnings.len()));
            }
        }
    }

    fn plugin_context(&self) -> PluginContext {
        let notes: Vec<ExportNote> = self
            .graph
            .notes()
            .map(|s| ExportNote {
                id: s.metadata.id.clone(),
                name: s.metadata.name.clone(),
                state: s.metadata.state,
                date: s.metadata.formatted_date(),
                tags: s.metadata.tags.clone(),
                projects: s.metadata.projects.clone(),
                outgoing: self.graph.outgoing(&s.metadata.id),
                backlinks: self.graph.backlinks(&s.metadata.id),
            })
            .collect();
        PluginContext::new(
            self.active_buf().map(|b| b.metadata.clone()),
            self.graph.counts_by_state(),
            self.graph.total_edges(),
            self.graph.orphans().len(),
            self.graph.promotion_suggestions().len(),
        )
        .with_notes(notes)
    }

    fn emit_event(&mut self, event: GardenEvent) {
        let mut ctx = self.plugin_context();
        if let Ok(actions) = self.plugins.emit(&event, &mut ctx) {
            self.apply_plugin_actions(actions);
        }
    }

    fn apply_plugin_actions(&mut self, actions: Vec<PluginAction>) {
        for action in actions {
            match action {
                PluginAction::Notify(msg) => self.status_message = Some(msg),
                PluginAction::InsertText(text) => {
                    if let Some(buf) = self.active_buf_mut() {
                        buf.insert_str(&text);
                    }
                }
                PluginAction::RegisterCommand(info) => {
                    self.commands.register(info);
                }
                PluginAction::WriteFile { filename, content } => {
                    let target = if filename.is_absolute() {
                        filename
                    } else {
                        self.store.root().join(filename)
                    };
                    if let Err(err) = std::fs::write(&target, content) {
                        self.status_message =
                            Some(format!("Export failed ({}): {err}", target.display()));
                    }
                }
            }
        }
    }

    pub fn max_buffers(&self) -> usize {
        self.config.max_buffers.max(1)
    }

    pub fn active_slot(&self) -> Option<&BufferSlot> {
        self.buffers.get(self.active_buffer)
    }

    pub fn active_slot_mut(&mut self) -> Option<&mut BufferSlot> {
        self.buffers.get_mut(self.active_buffer)
    }

    pub fn active_buf(&self) -> Option<&Buffer> {
        self.active_slot().map(|s| &s.buffer)
    }

    pub fn active_buf_mut(&mut self) -> Option<&mut Buffer> {
        self.active_slot_mut().map(|s| &mut s.buffer)
    }

    fn touch_active(&mut self) {
        self.use_counter = self.use_counter.wrapping_add(1);
        let stamp = self.use_counter;
        if let Some(slot) = self.buffers.get_mut(self.active_buffer) {
            slot.last_used = stamp;
        }
    }

    /// Inserts a newly opened/created buffer into the tabline (capped at `max_buffers`).
    /// Replaces the least-recently-used clean inactive slot when full.
    fn insert_buffer_slot(&mut self, buffer: Buffer) -> bool {
        let max_b = self.max_buffers();
        self.use_counter = self.use_counter.wrapping_add(1);
        let slot = BufferSlot {
            buffer,
            scroll_line: 0,
            external_conflict: false,
            last_used: self.use_counter,
        };

        if self.buffers.len() < max_b {
            self.buffers.push(slot);
            self.active_buffer = self.buffers.len() - 1;
            return true;
        }

        // Find the least-recently-used clean inactive slot to recycle.
        let evict_idx = self
            .buffers
            .iter()
            .enumerate()
            .filter(|(i, s)| *i != self.active_buffer && !s.buffer.dirty)
            .min_by_key(|(_, s)| s.last_used)
            .map(|(i, _)| i)
            .or_else(|| {
                self.buffers
                    .iter()
                    .enumerate()
                    .find(|(_, s)| !s.buffer.dirty)
                    .map(|(i, _)| i)
            });

        let Some(idx) = evict_idx else {
            self.status_message = Some(format!(
                "All {max_b} buffers have unsaved edits! Save (:w) or close (:bd) one first"
            ));
            return false;
        };

        self.buffers[idx] = slot;
        self.active_buffer = idx;
        true
    }

    pub fn next_buffer(&mut self) {
        if self.buffers.len() <= 1 {
            return;
        }
        self.switch_mode(Mode::Normal);
        self.link_complete = None;
        self.pending = PendingKey::None;
        self.active_buffer = (self.active_buffer + 1) % self.buffers.len();
        self.touch_active();
        if let Some(id) = self.active_buf().map(|b| b.metadata.id.clone()) {
            self.emit_event(GardenEvent::NoteOpened(id));
        }
    }

    pub fn prev_buffer(&mut self) {
        if self.buffers.len() <= 1 {
            return;
        }
        self.switch_mode(Mode::Normal);
        self.link_complete = None;
        self.pending = PendingKey::None;
        self.active_buffer = if self.active_buffer == 0 {
            self.buffers.len() - 1
        } else {
            self.active_buffer - 1
        };
        self.touch_active();
        if let Some(id) = self.active_buf().map(|b| b.metadata.id.clone()) {
            self.emit_event(GardenEvent::NoteOpened(id));
        }
    }

    pub fn close_current_buffer(&mut self, force: bool) {
        if self.buffers.is_empty() {
            return;
        }
        if !force && self.active_buf().is_some_and(|b| b.dirty) {
            self.status_message = Some("Unsaved changes! Use :w to save or :bd! to discard".into());
            return;
        }
        self.buffers.remove(self.active_buffer);
        self.link_complete = None;
        self.pending = PendingKey::None;
        self.mode = Mode::Normal;
        if self.buffers.is_empty() {
            self.active_buffer = 0;
            self.view = View::Homescreen;
            self.status_message = Some("Closed last buffer".into());
        } else {
            if self.active_buffer >= self.buffers.len() {
                self.active_buffer = self.buffers.len() - 1;
            }
            self.touch_active();
        }
    }

    /// Checks for external edits in the flat garden directory across all open buffers.
    pub fn poll_external_changes(&mut self) {
        let events = self.watcher.poll();
        if events.is_empty() {
            return;
        }
        self.reload_graph();

        if self.buffers.is_empty() {
            self.status_message = Some(format!(
                "Garden updated externally ({} change(s))",
                events.len()
            ));
            return;
        }

        for event in events {
            match event {
                WatchEvent::Modified(p) => {
                    let Some(idx) = self
                        .buffers
                        .iter()
                        .position(|s| s.buffer.path.as_deref() == Some(p.as_path()))
                    else {
                        continue;
                    };
                    let is_dirty = self.buffers[idx].buffer.dirty;
                    let fname = p
                        .file_name()
                        .and_then(|n| n.to_str())
                        .unwrap_or("note")
                        .to_string();
                    if is_dirty {
                        self.buffers[idx].external_conflict = true;
                        self.status_message = Some(format!(
                            "Conflict: {fname} changed externally! (:e! reload, :w overwrite)"
                        ));
                    } else if self.reload_slot_from_disk(idx, &p).is_ok() {
                        self.status_message =
                            Some(format!("Reloaded {fname} (changed externally)"));
                    }
                }
                WatchEvent::Removed(p) => {
                    if let Some(slot) = self
                        .buffers
                        .iter_mut()
                        .find(|s| s.buffer.path.as_deref() == Some(p.as_path()))
                    {
                        slot.external_conflict = true;
                        slot.buffer.dirty = true;
                        self.status_message =
                            Some("An open note was removed externally! Use :w to restore".into());
                    }
                }
                _ => {}
            }
        }
    }

    fn reload_slot_from_disk(&mut self, idx: usize, path: &Path) -> Result<()> {
        let note = self.store.load_path(path)?;
        let slot = &mut self.buffers[idx];
        slot.buffer = Buffer::new(note.path, note.format, note.metadata, &note.body);
        slot.external_conflict = false;
        slot.scroll_line = 0;
        Ok(())
    }

    pub fn reload_current_from_disk(&mut self) {
        let Some(path) = self.active_buf().and_then(|b| b.path.clone()) else {
            self.status_message = Some("No file on disk for current note".into());
            return;
        };
        let idx = self.active_buffer;
        match self.reload_slot_from_disk(idx, &path) {
            Ok(()) => {
                self.reload_graph();
                self.status_message = Some("Reloaded note from disk".into());
            }
            Err(err) => {
                self.status_message = Some(format!("Reload failed: {err}"));
            }
        }
    }

    pub fn open_note_path(&mut self, path: &Path) -> Result<()> {
        // Focus existing tab if this file is already open.
        if let Some(existing_idx) = self
            .buffers
            .iter()
            .position(|s| s.buffer.path.as_deref() == Some(path))
        {
            self.active_buffer = existing_idx;
            self.touch_active();
            let id = self.buffers[existing_idx].buffer.metadata.id.clone();
            self.view = View::Editor;
            self.mode = Mode::Normal;
            self.pending = PendingKey::None;
            self.overlay = Overlay::None;
            self.link_complete = None;
            self.emit_event(GardenEvent::NoteOpened(id));
            return Ok(());
        }

        let note = self.store.load_path(path)?;
        let id = note.metadata.id.clone();
        // Also deduplicate by immutable note ID in case the path differed (e.g. symlink/relative).
        if let Some(existing_idx) = self.buffers.iter().position(|s| s.buffer.metadata.id == id) {
            self.active_buffer = existing_idx;
            self.touch_active();
            self.view = View::Editor;
            self.mode = Mode::Normal;
            self.pending = PendingKey::None;
            self.overlay = Overlay::None;
            self.link_complete = None;
            self.emit_event(GardenEvent::NoteOpened(id));
            return Ok(());
        }

        let buf = Buffer::new(note.path, note.format, note.metadata, &note.body);
        if !self.insert_buffer_slot(buf) {
            return Ok(());
        }
        self.view = View::Editor;
        self.mode = Mode::Normal;
        self.pending = PendingKey::None;
        self.overlay = Overlay::None;
        self.link_complete = None;
        self.emit_event(GardenEvent::NoteOpened(id));
        Ok(())
    }

    pub fn open_note_id(&mut self, id: &NoteId) {
        let path = self.graph.get(id).map(|s| s.path.clone());
        let Some(path) = path else {
            self.status_message = Some(format!("Note not found: {id}"));
            return;
        };
        if let Err(err) = self.open_note_path(&path) {
            self.status_message = Some(format!("Failed to open note: {err}"));
        }
    }

    pub fn create_note(&mut self, raw_name: &str, format: Option<NoteFormat>) {
        let name = raw_name.trim();
        let title = if name.is_empty() {
            "Untitled Seed"
        } else {
            name
        };
        let fmt = format.unwrap_or(self.config.default_format);
        match self.store.create(title, fmt, NoteState::Sandtrout) {
            Ok(note) => {
                if let Some(p) = note.path.as_deref() {
                    self.watcher.record_self_write(p);
                }
                let id = note.metadata.id.clone();
                let slug = note
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("note")
                    .to_string();
                let mut buf = Buffer::new(note.path, note.format, note.metadata, &note.body);
                buf.move_doc_end(Mode::Insert);
                buf.begin_insert_group();
                if self.insert_buffer_slot(buf) {
                    self.view = View::Editor;
                    self.mode = Mode::Insert;
                    self.overlay = Overlay::None;
                    self.reload_graph();
                    self.emit_event(GardenEvent::NoteCreated(id));
                    self.status_message = Some(format!("Created {slug} (Sandtrout)"));
                }
            }
            Err(err) => {
                self.status_message = Some(format!("Create failed: {err}"));
            }
        }
    }

    pub fn save_current(&mut self) -> bool {
        if self.buffers.is_empty() {
            self.status_message = Some("No open note".into());
            return false;
        }
        let idx = self.active_buffer;
        let note = {
            let buf = &mut self.buffers[idx].buffer;
            buf.end_insert_group();
            buf.metadata.updated = Some(ix_core::now_timestamp());
            ix_core::Note {
                path: buf.path.clone(),
                format: buf.format,
                metadata: buf.metadata.clone(),
                body: buf.text(),
            }
        };
        match self.store.save(&note) {
            Ok(saved_path) => {
                self.watcher.record_self_write(&saved_path);
                let slot = &mut self.buffers[idx];
                slot.external_conflict = false;
                let id = slot.buffer.metadata.id.clone();
                slot.buffer.path = Some(saved_path.clone());
                slot.buffer.dirty = false;
                let fname = saved_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("note");
                self.status_message = Some(format!("Saved {fname}"));
                self.reload_graph();
                self.emit_event(GardenEvent::NoteSaved(id));
                true
            }
            Err(err) => {
                self.status_message = Some(format!("Save failed: {err}"));
                false
            }
        }
    }

    pub fn set_current_state(&mut self, new_state: NoteState) {
        let Some(buf) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let from = buf.metadata.state;
        if from == new_state {
            return;
        }
        buf.metadata.state = new_state;
        buf.dirty = true;
        let id = buf.metadata.id.clone();
        self.save_current();
        self.emit_event(GardenEvent::StateChanged {
            id,
            from,
            to: new_state,
        });
        self.status_message = Some(format!(
            "State: {} → {}",
            from.display_name(),
            new_state.display_name()
        ));
    }

    pub fn rename_current(&mut self, new_name: &str) {
        let trimmed = new_name.trim();
        if trimmed.is_empty() {
            self.status_message = Some("Usage: :rename <new title>".into());
            return;
        }
        if self.buffers.is_empty() {
            self.status_message = Some("No open note".into());
            return;
        }
        let idx = self.active_buffer;
        let old_path = self.buffers[idx].buffer.path.clone();
        let mut note = {
            let buf = &self.buffers[idx].buffer;
            ix_core::Note {
                path: old_path.clone(),
                format: buf.format,
                metadata: buf.metadata.clone(),
                body: buf.text(),
            }
        };
        match self.store.rename_and_rewrite(&mut note, trimmed) {
            Ok((new_path, rewritten)) => {
                if let Some(old) = old_path.as_deref()
                    && old != new_path.as_path()
                {
                    self.watcher.record_self_remove(old);
                }
                self.watcher.record_self_write(&new_path);
                for p in &rewritten {
                    self.watcher.record_self_write(p);
                }
                let buf = &mut self.buffers[idx].buffer;
                buf.path = Some(new_path.clone());
                buf.metadata = note.metadata;
                buf.dirty = false;
                let fname = new_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("note");
                self.reload_graph();
                let msg = if rewritten.is_empty() {
                    format!("Renamed to {fname}")
                } else {
                    format!(
                        "Renamed to {fname} (updated links in {} note(s))",
                        rewritten.len()
                    )
                };
                self.status_message = Some(msg);
            }
            Err(err) => {
                self.status_message = Some(format!("Rename failed: {err}"));
            }
        }
    }

    pub fn switch_mode(&mut self, next: Mode) {
        if self.mode == next {
            return;
        }
        let from = self.mode;
        if from == Mode::Insert
            && let Some(buf) = self.active_buf_mut()
        {
            buf.end_insert_group();
        }
        if next == Mode::Insert
            && let Some(buf) = self.active_buf_mut()
        {
            buf.begin_insert_group();
        }
        self.mode = next;
        self.emit_event(GardenEvent::ModeChanged { from, to: next });
    }

    pub fn handle_key(&mut self, key: KeyEvent) {
        // Clear transient status on next interaction except while typing in prompts.
        if self.overlay == Overlay::None {
            self.status_message = None;
        }

        // Ctrl-c always escapes overlay or exits Insert/Select.
        if key.modifiers.contains(KeyModifiers::CONTROL) && key.code == KeyCode::Char('c') {
            if self.overlay != Overlay::None {
                self.overlay = Overlay::None;
                self.input.clear();
            } else if self.mode != Mode::Normal {
                self.switch_mode(Mode::Normal);
            } else {
                self.try_quit(false);
            }
            return;
        }

        match self.overlay {
            Overlay::None => {}
            Overlay::LeaderMenu => {
                self.handle_leader_key(key);
                return;
            }
            Overlay::CommandPrompt => {
                self.handle_prompt_key(key, PromptKind::Command);
                return;
            }
            Overlay::SearchPrompt => {
                self.handle_prompt_key(key, PromptKind::Search);
                return;
            }
            Overlay::NewNotePrompt => {
                self.handle_prompt_key(key, PromptKind::NewNote);
                return;
            }
            Overlay::Finder => {
                self.handle_finder_key(key);
                return;
            }
            Overlay::Plugins => {
                if matches!(key.code, KeyCode::Esc | KeyCode::Enter | KeyCode::Char('q')) {
                    self.overlay = Overlay::None;
                }
                return;
            }
            Overlay::MetadataEditor => {
                self.handle_metadata_key(key);
                return;
            }
        }

        match self.view {
            View::Homescreen => self.handle_home_key(key),
            View::Editor => self.handle_editor_key(key),
            View::Tending => self.handle_tend_key(key),
        }
    }

    fn handle_home_key(&mut self, key: KeyEvent) {
        let len = self.current_home_list_len();
        match key.code {
            KeyCode::Char('q') => self.try_quit(false),
            KeyCode::Char(':') => {
                self.input.clear();
                self.overlay = Overlay::CommandPrompt;
            }
            KeyCode::Char(' ') => {
                self.overlay = Overlay::LeaderMenu;
            }
            KeyCode::Char('n') => {
                self.input.clear();
                self.overlay = Overlay::NewNotePrompt;
            }
            KeyCode::Char('f') | KeyCode::Char('/') => self.open_finder(),
            KeyCode::Char('t') => self.open_tending_view(),
            KeyCode::Char('p') => self.overlay = Overlay::Plugins,
            KeyCode::Tab => {
                self.home_section = self.home_section.next();
                self.home_selected = 0;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if len > 0 {
                    self.home_selected = (self.home_selected + 1).min(len - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.home_selected = self.home_selected.saturating_sub(1);
            }
            KeyCode::Enter => {
                if let Some(id) = self.selected_home_note_id() {
                    self.open_note_id(&id);
                }
            }
            KeyCode::Char('P') => {
                // Quick manual promotion from Homescreen Suggestions list.
                if self.home_section == HomeSection::Promotions
                    && let Some(id) = self.selected_home_note_id()
                {
                    self.open_note_id(&id);
                    self.set_current_state(NoteState::Maker);
                    self.view = View::Homescreen;
                    self.home_selected = self
                        .home_selected
                        .min(self.current_home_list_len().saturating_sub(1));
                }
            }
            _ => {}
        }
    }

    pub fn current_home_list_len(&self) -> usize {
        match self.home_section {
            HomeSection::Promotions => self.graph.promotion_suggestions().len(),
            HomeSection::Orphans => self.graph.orphans().len(),
            HomeSection::Recent => self.graph.recent(12).len(),
        }
    }

    fn selected_home_note_id(&self) -> Option<NoteId> {
        match self.home_section {
            HomeSection::Promotions => self
                .graph
                .promotion_suggestions()
                .get(self.home_selected)
                .map(|(s, _)| s.metadata.id.clone()),
            HomeSection::Orphans => self
                .graph
                .orphans()
                .get(self.home_selected)
                .map(|s| s.metadata.id.clone()),
            HomeSection::Recent => self
                .graph
                .recent(12)
                .get(self.home_selected)
                .map(|s| s.metadata.id.clone()),
        }
    }

    fn handle_editor_key(&mut self, key: KeyEvent) {
        if self.mode == Mode::Insert {
            self.handle_insert_key(key);
            return;
        }

        // Handle pending multi-key sequences (`g` goto)
        if self.pending == PendingKey::Goto {
            self.pending = PendingKey::None;
            let mode = self.mode;
            match key.code {
                KeyCode::Char('g') => {
                    if let Some(b) = self.active_buf_mut() {
                        b.move_doc_start(mode);
                    }
                }
                KeyCode::Char('e') => {
                    if let Some(b) = self.active_buf_mut() {
                        b.move_doc_end(mode);
                    }
                }
                KeyCode::Char('h') => {
                    if let Some(b) = self.active_buf_mut() {
                        b.move_line_start(mode);
                    }
                }
                KeyCode::Char('l') => {
                    if let Some(b) = self.active_buf_mut() {
                        b.move_line_end(mode);
                    }
                }
                KeyCode::Char('d') => self.follow_link_under_cursor(),
                KeyCode::Char('n') => self.next_buffer(),
                KeyCode::Char('p') => self.prev_buffer(),
                _ => {}
            }
            return;
        }

        // Ctrl shortcuts
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('s') {
                self.save_current();
            }
            return;
        }

        let mode = self.mode;
        match key.code {
            KeyCode::Esc => {
                if self.mode == Mode::Select {
                    self.switch_mode(Mode::Normal);
                } else if let Some(b) = self.active_buf_mut() {
                    b.collapse_selection();
                }
            }
            KeyCode::Char(' ') => self.overlay = Overlay::LeaderMenu,
            KeyCode::Char(':') => {
                self.input.clear();
                self.overlay = Overlay::CommandPrompt;
            }
            KeyCode::Char('/') => {
                self.input.clear();
                self.overlay = Overlay::SearchPrompt;
            }
            KeyCode::Char('g') => self.pending = PendingKey::Goto,

            // Helix motions (Normal replaces selection; Select extends it)
            KeyCode::Char('h') | KeyCode::Left => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_left(mode);
                }
            }
            KeyCode::Char('j') | KeyCode::Down => {
                let wrap_w = self.last_editor_text_width;
                let soft_wrap = self.config.soft_wrap;
                if let Some(b) = self.active_buf_mut() {
                    if soft_wrap && wrap_w > 0 {
                        b.move_down_wrapped(mode, wrap_w);
                    } else {
                        b.move_down(mode);
                    }
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                let wrap_w = self.last_editor_text_width;
                let soft_wrap = self.config.soft_wrap;
                if let Some(b) = self.active_buf_mut() {
                    if soft_wrap && wrap_w > 0 {
                        b.move_up_wrapped(mode, wrap_w);
                    } else {
                        b.move_up(mode);
                    }
                }
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_right(mode);
                }
            }
            KeyCode::Char('w') => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_word_forward(mode);
                }
            }
            KeyCode::Char('b') => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_word_backward(mode);
                }
            }
            KeyCode::Char('e') => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_word_end(mode);
                }
            }
            KeyCode::Char('x') => {
                if let Some(b) = self.active_buf_mut() {
                    b.select_line_extend();
                }
            }
            KeyCode::Char('%') => {
                if let Some(b) = self.active_buf_mut() {
                    b.select_all();
                }
            }
            KeyCode::Char(';') => {
                if let Some(b) = self.active_buf_mut() {
                    b.collapse_selection();
                }
            }
            KeyCode::Char('v') => {
                let next = if self.mode == Mode::Select {
                    Mode::Normal
                } else {
                    Mode::Select
                };
                self.switch_mode(next);
            }

            // Helix selection-first actions
            KeyCode::Char('i') => {
                if let Some(b) = self.active_buf_mut() {
                    let min = b.selection.min();
                    b.selection = ix_core::Selection::point(min);
                }
                self.switch_mode(Mode::Insert);
            }
            KeyCode::Char('a') => {
                if let Some(b) = self.active_buf_mut() {
                    let max = b.selection.max();
                    b.selection = ix_core::Selection::point(max);
                    b.move_right(Mode::Insert);
                }
                self.switch_mode(Mode::Insert);
            }
            KeyCode::Char('o') => {
                if let Some(b) = self.active_buf_mut() {
                    b.open_line_below();
                }
                self.mode = Mode::Insert;
            }
            KeyCode::Char('O') => {
                if let Some(b) = self.active_buf_mut() {
                    b.open_line_above();
                }
                self.mode = Mode::Insert;
            }
            KeyCode::Char('d') => {
                if let Some(b) = self.active_buf_mut() {
                    let deleted = b.delete_selection();
                    if !deleted.is_empty() {
                        self.clipboard.set(&deleted);
                    }
                }
                if self.mode == Mode::Select {
                    self.switch_mode(Mode::Normal);
                }
            }
            KeyCode::Char('c') => {
                if let Some(b) = self.active_buf_mut() {
                    let deleted = b.delete_selection();
                    if !deleted.is_empty() {
                        self.clipboard.set(&deleted);
                    }
                }
                self.switch_mode(Mode::Insert);
            }
            KeyCode::Char('y') => {
                if let Some(b) = self.active_buf_mut() {
                    let yanked = b.yank_selection();
                    let synced = self.clipboard.set(&yanked);
                    let suffix = if synced { " (OS clipboard)" } else { "" };
                    self.status_message =
                        Some(format!("Yanked {} char(s){suffix}", yanked.chars().count()));
                }
                if self.mode == Mode::Select {
                    self.switch_mode(Mode::Normal);
                }
            }
            KeyCode::Char('p') => {
                let os_text = self.clipboard.get();
                if let Some(b) = self.active_buf_mut() {
                    if let Some(text) = os_text {
                        b.register = text;
                    }
                    b.paste_after();
                }
            }
            KeyCode::Char('P') => {
                let os_text = self.clipboard.get();
                if let Some(b) = self.active_buf_mut() {
                    if let Some(text) = os_text {
                        b.register = text;
                    }
                    b.paste_before();
                }
            }
            KeyCode::Char('u') => {
                if let Some(b) = self.active_buf_mut()
                    && !b.undo()
                {
                    self.status_message = Some("Already at oldest change".into());
                }
            }
            KeyCode::Char('U') => {
                if let Some(b) = self.active_buf_mut()
                    && !b.redo()
                {
                    self.status_message = Some("Already at newest change".into());
                }
            }
            KeyCode::Char('n') => {
                if !self.last_search.is_empty()
                    && let Some(slot) = self.buffers.get_mut(self.active_buffer)
                    && !slot.buffer.find_next(&self.last_search)
                {
                    self.status_message = Some(format!("Not found: {}", self.last_search));
                }
            }
            KeyCode::Enter => self.follow_link_under_cursor(),
            _ => {}
        }
    }

    fn handle_insert_key(&mut self, key: KeyEvent) {
        if key.modifiers.contains(KeyModifiers::CONTROL) {
            if key.code == KeyCode::Char('s') {
                self.save_current();
            }
            return;
        }

        // Handle active `[[` wiki-link autocomplete navigation before normal insert keys.
        if let Some(lc) = self.link_complete.as_mut() {
            match key.code {
                KeyCode::Esc => {
                    self.link_complete = None;
                    return;
                }
                KeyCode::Down | KeyCode::Tab => {
                    if !lc.items.is_empty() {
                        lc.selected = (lc.selected + 1) % lc.items.len();
                    }
                    return;
                }
                KeyCode::Up | KeyCode::BackTab => {
                    if !lc.items.is_empty() {
                        lc.selected = if lc.selected == 0 {
                            lc.items.len() - 1
                        } else {
                            lc.selected - 1
                        };
                    }
                    return;
                }
                KeyCode::Enter if !lc.items.is_empty() => {
                    self.accept_link_completion();
                    return;
                }
                _ => {}
            }
        }

        match key.code {
            KeyCode::Esc => {
                self.link_complete = None;
                self.switch_mode(Mode::Normal);
            }
            KeyCode::Enter => {
                self.link_complete = None;
                if let Some(b) = self.active_buf_mut() {
                    b.insert_newline();
                }
            }
            KeyCode::Backspace => {
                if let Some(b) = self.active_buf_mut() {
                    b.backspace();
                }
                self.refresh_link_completion();
            }
            KeyCode::Delete => {
                if let Some(b) = self.active_buf_mut() {
                    b.delete_forward();
                }
                self.refresh_link_completion();
            }
            KeyCode::Tab => {
                if let Some(b) = self.active_buf_mut() {
                    b.insert_str("  ");
                }
                self.refresh_link_completion();
            }
            KeyCode::Left => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_left(Mode::Insert);
                }
                self.refresh_link_completion();
            }
            KeyCode::Right => {
                if let Some(b) = self.active_buf_mut() {
                    b.move_right(Mode::Insert);
                }
                self.refresh_link_completion();
            }
            KeyCode::Up => {
                let wrap_w = self.last_editor_text_width;
                let soft_wrap = self.config.soft_wrap;
                if let Some(b) = self.active_buf_mut() {
                    if soft_wrap && wrap_w > 0 {
                        b.move_up_wrapped(Mode::Insert, wrap_w);
                    } else {
                        b.move_up(Mode::Insert);
                    }
                }
                self.refresh_link_completion();
            }
            KeyCode::Down => {
                let wrap_w = self.last_editor_text_width;
                let soft_wrap = self.config.soft_wrap;
                if let Some(b) = self.active_buf_mut() {
                    if soft_wrap && wrap_w > 0 {
                        b.move_down_wrapped(Mode::Insert, wrap_w);
                    } else {
                        b.move_down(Mode::Insert);
                    }
                }
                self.refresh_link_completion();
            }
            KeyCode::Char(ch) => {
                if let Some(b) = self.active_buf_mut() {
                    b.insert_char(ch);
                }
                self.refresh_link_completion();
            }
            _ => {}
        }
    }

    pub fn refresh_link_completion(&mut self) {
        let context = {
            let Some(b) = self.active_buf() else {
                self.link_complete = None;
                return;
            };
            let head = b.selection.head.min(b.len_chars());
            let line_idx = b.rope.char_to_line(head);
            let line_start = b.rope.line_to_char(line_idx);
            let prefix = b.rope.slice(line_start..head).to_string();
            prefix.rfind("[[").and_then(|byte_open| {
                let after = &prefix[byte_open + 2..];
                if after.contains("]]") || after.contains('|') {
                    return None;
                }
                let open_char = line_start + prefix[..byte_open].chars().count();
                Some((open_char, after.to_string()))
            })
        };

        let Some((open_char_idx, query)) = context else {
            self.link_complete = None;
            return;
        };

        let active_id = self.active_buf().map(|b| b.metadata.id.clone());
        let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
        let pattern = Pattern::parse(&query, CaseMatching::Ignore, Normalization::Smart);
        let mut scratch = Vec::new();
        let mut scored: Vec<(u32, LinkCandidate)> = self
            .graph
            .notes()
            .filter(|s| Some(&s.metadata.id) != active_id.as_ref())
            .filter_map(|s| {
                let score = if query.is_empty() {
                    1
                } else {
                    scratch.clear();
                    let hay = Utf32Str::new(&s.metadata.name, &mut scratch);
                    pattern.score(hay, &mut matcher)?
                };
                Some((
                    score,
                    LinkCandidate {
                        id: s.metadata.id.clone(),
                        name: s.metadata.name.clone(),
                        state: s.metadata.state,
                    },
                ))
            })
            .collect();
        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        let items: Vec<LinkCandidate> = scored.into_iter().take(8).map(|(_, c)| c).collect();
        let selected = self
            .link_complete
            .as_ref()
            .map_or(0, |lc| lc.selected.min(items.len().saturating_sub(1)));
        self.link_complete = Some(LinkCompleteState {
            open_char_idx,
            query,
            items,
            selected,
        });
    }

    pub fn accept_link_completion(&mut self) {
        let Some(lc) = self.link_complete.take() else {
            return;
        };
        let Some(choice) = lc.items.get(lc.selected) else {
            return;
        };
        let Some(b) = self.active_buf_mut() else {
            return;
        };
        let replacement = match b.format {
            NoteFormat::Markdown => format!("[[{}]]", choice.name),
            NoteFormat::Org => format!("[[id:{}][{}]]", choice.id, choice.name),
        };
        let end = b.selection.head.min(b.len_chars());
        b.selection = ix_core::Selection::new(lc.open_char_idx, end);
        b.insert_str(&replacement);
    }

    fn handle_leader_key(&mut self, key: KeyEvent) {
        self.overlay = Overlay::None;
        match key.code {
            KeyCode::Char('f') | KeyCode::Char('s') => self.open_finder(),
            KeyCode::Char('n') => {
                self.input.clear();
                self.overlay = Overlay::NewNotePrompt;
            }
            KeyCode::Char('h') => {
                self.reload_graph();
                self.view = View::Homescreen;
                self.mode = Mode::Normal;
            }
            KeyCode::Char('i') => self.show_inspector = !self.show_inspector,
            KeyCode::Char('e') => self.open_metadata_editor(),
            KeyCode::Char('t') => self.open_tending_view(),
            KeyCode::Char('w') => {
                self.save_current();
            }
            KeyCode::Char('p') => self.overlay = Overlay::Plugins,
            KeyCode::Char('m') => {
                if let Some(b) = self.active_buf() {
                    let next = b.metadata.state.next();
                    self.set_current_state(next);
                }
            }
            KeyCode::Char('q') => self.try_quit(false),
            _ => {}
        }
    }

    fn handle_prompt_key(&mut self, key: KeyEvent, kind: PromptKind) {
        match key.code {
            KeyCode::Esc => {
                self.overlay = Overlay::None;
                self.input.clear();
            }
            KeyCode::Backspace => {
                self.input.pop();
            }
            KeyCode::Char(ch) => self.input.push(ch),
            KeyCode::Enter => {
                let text = std::mem::take(&mut self.input);
                self.overlay = Overlay::None;
                match kind {
                    PromptKind::Command => self.exec_command(&text),
                    PromptKind::Search => {
                        self.last_search = text.clone();
                        if let Some(b) = self.active_buf_mut()
                            && !b.find_next(&text)
                        {
                            self.status_message = Some(format!("Not found: {text}"));
                        }
                    }
                    PromptKind::NewNote => {
                        let (title, fmt) = parse_new_note_args(&text);
                        self.create_note(title, fmt);
                    }
                }
            }
            _ => {}
        }
    }

    pub fn open_finder(&mut self) {
        self.input.clear();
        self.finder_selected = 0;
        self.refresh_finder();
        self.overlay = Overlay::Finder;
    }

    fn refresh_finder(&mut self) {
        let mut state_filter: Option<NoteState> = None;
        let mut tag_filter: Option<String> = None;
        let mut project_filter: Option<String> = None;
        let mut query_parts = Vec::new();

        for token in self.input.split_whitespace() {
            if let Some(st) = token.strip_prefix("state:") {
                state_filter = st.parse::<NoteState>().ok();
            } else if let Some(tag) = token.strip_prefix('#') {
                if !tag.is_empty() {
                    tag_filter = Some(tag.to_ascii_lowercase());
                }
            } else if let Some(proj) = token.strip_prefix('@') {
                if !proj.is_empty() {
                    project_filter = Some(proj.to_ascii_lowercase());
                }
            } else {
                query_parts.push(token);
            }
        }
        let query = query_parts.join(" ");

        let mut matcher = Matcher::new(MatcherConfig::DEFAULT);
        let pattern = Pattern::parse(&query, CaseMatching::Ignore, Normalization::Smart);
        let mut buf = Vec::new();

        let mut scored: Vec<(u32, FinderItem)> = self
            .graph
            .notes()
            .filter(|s| state_filter.is_none_or(|st| s.metadata.state == st))
            .filter(|s| {
                tag_filter
                    .as_ref()
                    .is_none_or(|t| s.metadata.tags.iter().any(|x| x.eq_ignore_ascii_case(t)))
            })
            .filter(|s| {
                project_filter.as_ref().is_none_or(|p| {
                    s.metadata
                        .projects
                        .iter()
                        .any(|x| x.eq_ignore_ascii_case(p))
                })
            })
            .filter_map(|s| {
                let score = if query.is_empty() {
                    1
                } else {
                    buf.clear();
                    let hay = Utf32Str::new(&s.metadata.name, &mut buf);
                    pattern.score(hay, &mut matcher)?
                };
                Some((
                    score,
                    FinderItem {
                        id: s.metadata.id.clone(),
                        name: s.metadata.name.clone(),
                        state: s.metadata.state,
                        format: s.format,
                        tags: s.metadata.tags.clone(),
                        projects: s.metadata.projects.clone(),
                        links: self.graph.connection_count(&s.metadata.id),
                    },
                ))
            })
            .collect();

        scored.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.name.cmp(&b.1.name)));
        self.finder_items = scored.into_iter().map(|(_, item)| item).collect();
        self.finder_selected = self
            .finder_selected
            .min(self.finder_items.len().saturating_sub(1));
    }

    fn handle_finder_key(&mut self, key: KeyEvent) {
        match key.code {
            KeyCode::Esc => {
                self.overlay = Overlay::None;
                self.input.clear();
            }
            KeyCode::Down => {
                if !self.finder_items.is_empty() {
                    self.finder_selected =
                        (self.finder_selected + 1).min(self.finder_items.len() - 1);
                }
            }
            KeyCode::Up => {
                self.finder_selected = self.finder_selected.saturating_sub(1);
            }
            KeyCode::Backspace => {
                self.input.pop();
                self.refresh_finder();
            }
            KeyCode::Enter => {
                if let Some(item) = self.finder_items.get(self.finder_selected) {
                    let id = item.id.clone();
                    self.open_note_id(&id);
                } else if !self.input.trim().is_empty() {
                    let name = self.input.trim().to_string();
                    self.create_note(&name, None);
                }
            }
            KeyCode::Char(ch) => {
                self.input.push(ch);
                self.refresh_finder();
            }
            _ => {}
        }
    }

    fn follow_link_under_cursor(&mut self) {
        let target = {
            let Some(buf) = self.active_buf() else {
                return;
            };
            let head = buf.selection.head.min(buf.len_chars());
            let line_idx = buf.rope.char_to_line(head);
            let line_start = buf.rope.line_to_char(line_idx);
            let line = buf
                .rope
                .line(line_idx)
                .to_string()
                .trim_end_matches(['\n', '\r'])
                .to_string();
            link_at_char_col(&line, head.saturating_sub(line_start))
        };

        let Some(target) = target else {
            self.status_message = Some("No [[link]] under cursor".into());
            return;
        };

        if let Some(id) = self.graph.resolve_target(&target) {
            self.open_note_id(&id);
        } else {
            self.status_message = Some(format!("Unresolved link: {target:?}"));
        }
    }

    pub fn exec_command(&mut self, raw: &str) {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            return;
        }
        let (cmd, args) = match trimmed.split_once(' ') {
            Some((c, a)) => (c, a.trim()),
            None => (trimmed, ""),
        };

        match cmd {
            "w" | "write" => {
                self.save_current();
            }
            "bn" | "bnext" => self.next_buffer(),
            "bp" | "bprev" => self.prev_buffer(),
            "bd" | "bclose" => self.close_current_buffer(false),
            "bd!" => self.close_current_buffer(true),
            "q" | "quit" => self.try_quit(false),
            "q!" => self.try_quit(true),
            "wq" => {
                if self.save_current() {
                    self.should_quit = true;
                }
            }
            "new" => {
                let (title, fmt) = parse_new_note_args(args);
                self.create_note(title, fmt);
            }
            "state" => match args.parse::<NoteState>() {
                Ok(state) => self.set_current_state(state),
                Err(_) => {
                    self.status_message = Some("Usage: :state sandtrout|sandworm|maker".into());
                }
            },
            "rename" => self.rename_current(args),
            "meta" => self.open_metadata_editor(),
            "tag" => self.add_tags(args),
            "untag" => self.remove_tags(args),
            "project" => self.add_projects(args),
            "unproject" => self.remove_projects(args),
            "relate" => self.add_related(args),
            "unrelate" => self.remove_related(args),
            "home" => {
                self.reload_graph();
                self.view = View::Homescreen;
                self.mode = Mode::Normal;
            }
            "tend" => self.open_tending_view(),
            "e!" => self.reload_current_from_disk(),
            "find" => self.open_finder(),
            "inspector" => self.show_inspector = !self.show_inspector,
            "plugins" => self.overlay = Overlay::Plugins,
            other => {
                let mut ctx = self.plugin_context();
                match self.plugins.dispatch_command(other, args, &mut ctx) {
                    Ok(Some(actions)) => self.apply_plugin_actions(actions),
                    Ok(None) => {
                        self.status_message = Some(format!("Unknown command: :{other}"));
                    }
                    Err(err) => {
                        self.status_message = Some(format!("Plugin error ({other}): {err}"));
                    }
                }
            }
        }
    }

    pub fn open_metadata_editor(&mut self) {
        if self.buffers.is_empty() {
            self.status_message = Some("Open a note first to edit metadata".into());
            return;
        }
        self.meta_field = MetaField::Name;
        self.meta_editing = false;
        self.input.clear();
        self.overlay = Overlay::MetadataEditor;
    }

    fn handle_metadata_key(&mut self, key: KeyEvent) {
        if self.meta_editing {
            match key.code {
                KeyCode::Esc => {
                    self.meta_editing = false;
                    self.input.clear();
                }
                KeyCode::Backspace => {
                    self.input.pop();
                }
                KeyCode::Char(ch) => self.input.push(ch),
                KeyCode::Enter => {
                    let value = std::mem::take(&mut self.input);
                    self.meta_editing = false;
                    self.apply_meta_field_edit(self.meta_field, &value);
                }
                _ => {}
            }
            return;
        }

        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.overlay = Overlay::None;
                self.input.clear();
            }
            KeyCode::Char('j') | KeyCode::Down | KeyCode::Tab => {
                self.meta_field = self.meta_field.next();
            }
            KeyCode::Char('k') | KeyCode::Up | KeyCode::BackTab => {
                self.meta_field = self.meta_field.prev();
            }
            KeyCode::Char('h') | KeyCode::Left if self.meta_field == MetaField::State => {
                if let Some(b) = self.active_buf() {
                    let prev = match b.metadata.state {
                        NoteState::Sandtrout => NoteState::Maker,
                        NoteState::Sandworm => NoteState::Sandtrout,
                        NoteState::Maker => NoteState::Sandworm,
                    };
                    self.set_current_state(prev);
                }
            }
            KeyCode::Char('l') | KeyCode::Right | KeyCode::Char(' ')
                if self.meta_field == MetaField::State =>
            {
                if let Some(b) = self.active_buf() {
                    let next = b.metadata.state.next();
                    self.set_current_state(next);
                }
            }
            KeyCode::Enter | KeyCode::Char('i') | KeyCode::Char('c') => {
                if self.meta_field == MetaField::State {
                    if let Some(b) = self.active_buf() {
                        let next = b.metadata.state.next();
                        self.set_current_state(next);
                    }
                    return;
                }
                let initial = self.current_meta_field_text(self.meta_field);
                self.input = initial;
                self.meta_editing = true;
            }
            KeyCode::Char('s') => {
                self.save_current();
            }
            _ => {}
        }
    }

    pub fn current_meta_field_text(&self, field: MetaField) -> String {
        let Some(buf) = self.active_buf() else {
            return String::new();
        };
        match field {
            MetaField::Name => buf.metadata.name.clone(),
            MetaField::State => buf.metadata.state.display_name().to_string(),
            MetaField::Projects => buf.metadata.projects.join(", "),
            MetaField::Tags => buf.metadata.tags.join(", "),
            MetaField::Related => buf
                .metadata
                .related
                .iter()
                .map(|id| {
                    self.graph
                        .get(id)
                        .map(|s| s.metadata.name.clone())
                        .unwrap_or_else(|| id.0.clone())
                })
                .collect::<Vec<_>>()
                .join(", "),
        }
    }

    fn apply_meta_field_edit(&mut self, field: MetaField, raw: &str) {
        match field {
            MetaField::Name => self.rename_current(raw),
            MetaField::State => {
                if let Ok(state) = raw.parse::<NoteState>() {
                    self.set_current_state(state);
                }
            }
            MetaField::Projects => {
                let items = parse_meta_list(raw, '@');
                if let Some(b) = self.active_buf_mut() {
                    b.metadata.projects = items;
                    b.dirty = true;
                }
                self.save_current();
            }
            MetaField::Tags => {
                let items = parse_meta_list(raw, '#');
                if let Some(b) = self.active_buf_mut() {
                    b.metadata.tags = items;
                    b.dirty = true;
                }
                self.save_current();
            }
            MetaField::Related => {
                let self_id = self.active_buf().map(|b| b.metadata.id.clone());
                let mut resolved = Vec::new();
                let mut unresolved = Vec::new();
                for token in raw.split(',').map(str::trim).filter(|s| !s.is_empty()) {
                    if let Some(id) = self.graph.resolve_target(&LinkTarget::Title(token.into())) {
                        if Some(&id) != self_id.as_ref() && !resolved.contains(&id) {
                            resolved.push(id);
                        }
                    } else {
                        unresolved.push(token.to_string());
                    }
                }
                if let Some(b) = self.active_buf_mut() {
                    b.metadata.related = resolved;
                    b.dirty = true;
                }
                self.save_current();
                if !unresolved.is_empty() {
                    self.status_message =
                        Some(format!("Unresolved note(s): {}", unresolved.join(", ")));
                }
            }
        }
    }

    pub fn add_tags(&mut self, raw: &str) {
        let additions = parse_meta_list(raw, '#');
        if additions.is_empty() {
            self.status_message = Some("Usage: :tag <name> [...]".into());
            return;
        }
        let Some(b) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let mut added = 0usize;
        for tag in additions {
            if !b.metadata.tags.iter().any(|t| t.eq_ignore_ascii_case(&tag)) {
                b.metadata.tags.push(tag);
                added += 1;
            }
        }
        if added > 0 {
            b.dirty = true;
            self.save_current();
            self.status_message = Some(format!("Added {added} tag(s)"));
        } else {
            self.status_message = Some("Tag(s) already present".into());
        }
    }

    pub fn remove_tags(&mut self, raw: &str) {
        let targets = parse_meta_list(raw, '#');
        if targets.is_empty() {
            self.status_message = Some("Usage: :untag <name> [...]".into());
            return;
        }
        let Some(b) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let before = b.metadata.tags.len();
        b.metadata
            .tags
            .retain(|t| !targets.iter().any(|r| t.eq_ignore_ascii_case(r)));
        let removed = before - b.metadata.tags.len();
        if removed > 0 {
            b.dirty = true;
            self.save_current();
            self.status_message = Some(format!("Removed {removed} tag(s)"));
        } else {
            self.status_message = Some("No matching tag(s)".into());
        }
    }

    pub fn add_projects(&mut self, raw: &str) {
        let additions = parse_meta_list(raw, '@');
        if additions.is_empty() {
            self.status_message = Some("Usage: :project <name> [...]".into());
            return;
        }
        let Some(b) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let mut added = 0usize;
        for proj in additions {
            if !b
                .metadata
                .projects
                .iter()
                .any(|p| p.eq_ignore_ascii_case(&proj))
            {
                b.metadata.projects.push(proj);
                added += 1;
            }
        }
        if added > 0 {
            b.dirty = true;
            self.save_current();
            self.status_message = Some(format!("Added {added} project(s)"));
        } else {
            self.status_message = Some("Project(s) already present".into());
        }
    }

    pub fn remove_projects(&mut self, raw: &str) {
        let targets = parse_meta_list(raw, '@');
        if targets.is_empty() {
            self.status_message = Some("Usage: :unproject <name> [...]".into());
            return;
        }
        let Some(b) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let before = b.metadata.projects.len();
        b.metadata
            .projects
            .retain(|p| !targets.iter().any(|r| p.eq_ignore_ascii_case(r)));
        let removed = before - b.metadata.projects.len();
        if removed > 0 {
            b.dirty = true;
            self.save_current();
            self.status_message = Some(format!("Removed {removed} project(s)"));
        } else {
            self.status_message = Some("No matching project(s)".into());
        }
    }

    pub fn add_related(&mut self, raw: &str) {
        let query = raw.trim();
        if query.is_empty() {
            self.status_message = Some("Usage: :relate <id-or-title>".into());
            return;
        }
        let Some(target_id) = self
            .graph
            .resolve_target(&LinkTarget::Title(query.to_string()))
        else {
            self.status_message = Some(format!("Note not found: {query}"));
            return;
        };
        let target_name = self
            .graph
            .get(&target_id)
            .map(|s| s.metadata.name.clone())
            .unwrap_or_else(|| target_id.0.clone());
        let Some(b) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        if b.metadata.id == target_id {
            self.status_message = Some("Cannot relate a note to itself".into());
            return;
        }
        if b.metadata.related.contains(&target_id) {
            self.status_message = Some(format!("Already related to {target_name}"));
            return;
        }
        b.metadata.related.push(target_id);
        b.dirty = true;
        self.save_current();
        self.status_message = Some(format!("Related to {target_name}"));
    }

    pub fn remove_related(&mut self, raw: &str) {
        let query = raw.trim();
        if query.is_empty() {
            self.status_message = Some("Usage: :unrelate <id-or-title>".into());
            return;
        }
        let resolved = self
            .graph
            .resolve_target(&LinkTarget::Title(query.to_string()))
            .unwrap_or_else(|| NoteId(query.to_string()));
        let Some(b) = self.active_buf_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let before = b.metadata.related.len();
        b.metadata.related.retain(|id| *id != resolved);
        if b.metadata.related.len() < before {
            b.dirty = true;
            self.save_current();
            self.status_message = Some(format!("Unlinked {query}"));
        } else {
            self.status_message = Some(format!("Not related to {query}"));
        }
    }

    pub fn open_tending_view(&mut self) {
        self.reload_graph();
        self.tend_selected = 0;
        self.view = View::Tending;
        self.mode = Mode::Normal;
        self.overlay = Overlay::None;
    }

    pub fn current_tend_list_len(&self) -> usize {
        match self.tend_tab {
            TendTab::Stale => self
                .graph
                .stale_sandtrout(self.stale_days_threshold, ix_core::now_timestamp())
                .len(),
            TendTab::Orphans => self.graph.orphans().len(),
            TendTab::Promotions => self.graph.promotion_suggestions().len(),
            TendTab::Tags => self.graph.all_tags().len(),
            TendTab::Projects => self.graph.all_projects().len(),
        }
    }

    fn handle_tend_key(&mut self, key: KeyEvent) {
        let len = self.current_tend_list_len();
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => {
                self.view = if !self.buffers.is_empty() {
                    View::Editor
                } else {
                    View::Homescreen
                };
            }
            KeyCode::Char(':') => {
                self.input.clear();
                self.overlay = Overlay::CommandPrompt;
            }
            KeyCode::Char(' ') => self.overlay = Overlay::LeaderMenu,
            KeyCode::Tab | KeyCode::Char('l') | KeyCode::Right => {
                self.tend_tab = self.tend_tab.next();
                self.tend_selected = 0;
            }
            KeyCode::BackTab | KeyCode::Char('h') | KeyCode::Left => {
                self.tend_tab = self.tend_tab.prev();
                self.tend_selected = 0;
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if len > 0 {
                    self.tend_selected = (self.tend_selected + 1).min(len - 1);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                self.tend_selected = self.tend_selected.saturating_sub(1);
            }
            KeyCode::Enter => match self.tend_tab {
                TendTab::Stale => {
                    let id = self
                        .graph
                        .stale_sandtrout(self.stale_days_threshold, ix_core::now_timestamp())
                        .get(self.tend_selected)
                        .map(|(s, _)| s.metadata.id.clone());
                    if let Some(id) = id {
                        self.open_note_id(&id);
                    }
                }
                TendTab::Orphans => {
                    let id = self
                        .graph
                        .orphans()
                        .get(self.tend_selected)
                        .map(|s| s.metadata.id.clone());
                    if let Some(id) = id {
                        self.open_note_id(&id);
                    }
                }
                TendTab::Promotions => {
                    let id = self
                        .graph
                        .promotion_suggestions()
                        .get(self.tend_selected)
                        .map(|(s, _)| s.metadata.id.clone());
                    if let Some(id) = id {
                        self.open_note_id(&id);
                    }
                }
                TendTab::Tags => {
                    if let Some((tag, _)) = self.graph.all_tags().get(self.tend_selected) {
                        let filter = format!("#{tag}");
                        self.open_finder();
                        self.input = filter;
                        self.refresh_finder();
                    }
                }
                TendTab::Projects => {
                    if let Some((proj, _)) = self.graph.all_projects().get(self.tend_selected) {
                        let filter = format!("@{proj}");
                        self.open_finder();
                        self.input = filter;
                        self.refresh_finder();
                    }
                }
            },
            _ => {}
        }
    }

    fn try_quit(&mut self, force: bool) {
        if !force && self.buffers.iter().any(|s| s.buffer.dirty) {
            self.status_message = Some("Unsaved changes! Use :w to save or :q! to discard".into());
            return;
        }
        self.should_quit = true;
    }

    /// Ensures the active buffer's cursor line stays visible within `viewport_height`.
    pub fn ensure_cursor_visible(&mut self, viewport_height: usize) {
        let Some(slot) = self.active_slot_mut() else {
            return;
        };
        let height = viewport_height.max(1);
        let cur_line = slot
            .buffer
            .rope
            .char_to_line(slot.buffer.selection.head.min(slot.buffer.len_chars()));
        if cur_line < slot.scroll_line {
            slot.scroll_line = cur_line;
        } else if cur_line >= slot.scroll_line + height {
            slot.scroll_line = cur_line + 1 - height;
        }
    }
}

enum PromptKind {
    Command,
    Search,
    NewNote,
}

fn parse_new_note_args(input: &str) -> (&str, Option<NoteFormat>) {
    let trimmed = input.trim();
    if let Some(stem) = trimmed.strip_suffix(".org") {
        (stem.trim(), Some(NoteFormat::Org))
    } else if let Some(stem) = trimmed.strip_suffix(".md") {
        (stem.trim(), Some(NoteFormat::Markdown))
    } else {
        (trimmed, None)
    }
}

fn parse_meta_list(raw: &str, prefix: char) -> Vec<String> {
    let mut out = Vec::new();
    for token in raw.split(|c: char| c == ',' || c.is_whitespace()) {
        let clean = token.trim().trim_start_matches(prefix);
        if !clean.is_empty() && !out.iter().any(|x: &String| x.eq_ignore_ascii_case(clean)) {
            out.push(clean.to_string());
        }
    }
    out
}
