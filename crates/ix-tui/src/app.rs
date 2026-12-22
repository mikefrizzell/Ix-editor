use crate::config::Config;
use anyhow::Result;
use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
use ix_core::{
    Buffer, CommandRegistry, GardenGraph, Mode, NoteFormat, NoteId, NoteState, PendingKey,
};
use ix_plugin::{GardenEvent, GardenStatsPlugin, PluginAction, PluginContext, PluginHost};
use ix_store::{GardenStore, link_at_char_col};
use nucleo_matcher::pattern::{CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config as MatcherConfig, Matcher, Utf32Str};
use std::path::Path;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum View {
    Homescreen,
    Editor,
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

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Overlay {
    None,
    LeaderMenu,
    CommandPrompt,
    SearchPrompt,
    NewNotePrompt,
    Finder,
    Plugins,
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

pub struct App {
    pub config: Config,
    pub store: GardenStore,
    pub graph: GardenGraph,
    pub commands: CommandRegistry,
    pub plugins: PluginHost,
    pub view: View,
    pub mode: Mode,
    pub pending: PendingKey,
    pub overlay: Overlay,
    pub buffer: Option<Buffer>,
    pub scroll_line: usize,
    pub show_inspector: bool,
    pub status_message: Option<String>,
    pub should_quit: bool,

    // Prompts & overlays
    pub input: String,
    pub last_search: String,
    pub finder_items: Vec<FinderItem>,
    pub finder_selected: usize,

    // Homescreen state
    pub home_section: HomeSection,
    pub home_selected: usize,
}

impl App {
    pub fn new(garden_dir: impl AsRef<Path>, config: Config) -> Result<Self> {
        let store = GardenStore::open(garden_dir.as_ref())?;
        let mut commands = CommandRegistry::with_builtins();
        let plugins = PluginHost::new();

        let (summaries, warnings) = store.scan()?;
        let graph = GardenGraph::build(summaries, config.maker_link_threshold);

        let mut app = Self {
            show_inspector: config.show_inspector,
            config,
            store,
            graph,
            commands: CommandRegistry::default(),
            plugins,
            view: View::Homescreen,
            mode: Mode::Normal,
            pending: PendingKey::None,
            overlay: Overlay::None,
            buffer: None,
            scroll_line: 0,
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
            home_section: HomeSection::Promotions,
            home_selected: 0,
        };

        // Register built-in example plugin strictly via the public `Plugin` trait.
        let mut ctx = app.plugin_context();
        let actions = app
            .plugins
            .register(Box::new(GardenStatsPlugin::default()), &mut ctx)?;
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
        PluginContext::new(
            self.buffer.as_ref().map(|b| b.metadata.clone()),
            self.graph.counts_by_state(),
            self.graph.total_edges(),
            self.graph.orphans().len(),
            self.graph.promotion_suggestions().len(),
        )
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
                    if let Some(buf) = self.buffer.as_mut() {
                        buf.insert_str(&text);
                    }
                }
                PluginAction::RegisterCommand(info) => {
                    self.commands.register(info);
                }
            }
        }
    }

    pub fn open_note_path(&mut self, path: &Path) -> Result<()> {
        let note = self.store.load_path(path)?;
        let id = note.metadata.id.clone();
        self.buffer = Some(Buffer::new(
            note.path,
            note.format,
            note.metadata,
            &note.body,
        ));
        self.view = View::Editor;
        self.mode = Mode::Normal;
        self.pending = PendingKey::None;
        self.overlay = Overlay::None;
        self.scroll_line = 0;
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
                let id = note.metadata.id.clone();
                let slug = note
                    .path
                    .as_ref()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("note")
                    .to_string();
                self.buffer = Some(Buffer::new(
                    note.path,
                    note.format,
                    note.metadata,
                    &note.body,
                ));
                self.view = View::Editor;
                self.mode = Mode::Insert;
                self.overlay = Overlay::None;
                if let Some(buf) = self.buffer.as_mut() {
                    buf.move_doc_end(Mode::Insert);
                    buf.begin_insert_group();
                }
                self.reload_graph();
                self.emit_event(GardenEvent::NoteCreated(id));
                self.status_message = Some(format!("Created {slug} (Sandtrout)"));
            }
            Err(err) => {
                self.status_message = Some(format!("Create failed: {err}"));
            }
        }
    }

    pub fn save_current(&mut self) -> bool {
        let Some(buf) = self.buffer.as_mut() else {
            self.status_message = Some("No open note".into());
            return false;
        };
        buf.end_insert_group();
        buf.metadata.updated = Some(ix_core::now_timestamp());
        let note = ix_core::Note {
            path: buf.path.clone(),
            format: buf.format,
            metadata: buf.metadata.clone(),
            body: buf.text(),
        };
        match self.store.save(&note) {
            Ok(saved_path) => {
                let id = buf.metadata.id.clone();
                buf.path = Some(saved_path.clone());
                buf.dirty = false;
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
        let Some(buf) = self.buffer.as_mut() else {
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
        let Some(buf) = self.buffer.as_mut() else {
            self.status_message = Some("No open note".into());
            return;
        };
        let mut note = ix_core::Note {
            path: buf.path.clone(),
            format: buf.format,
            metadata: buf.metadata.clone(),
            body: buf.text(),
        };
        match self.store.rename(&mut note, trimmed) {
            Ok(new_path) => {
                buf.path = Some(new_path.clone());
                buf.metadata = note.metadata;
                buf.dirty = false;
                let fname = new_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("note");
                self.reload_graph();
                self.status_message = Some(format!("Renamed to {fname}"));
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
            && let Some(buf) = self.buffer.as_mut()
        {
            buf.end_insert_group();
        }
        if next == Mode::Insert
            && let Some(buf) = self.buffer.as_mut()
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
        }

        match self.view {
            View::Homescreen => self.handle_home_key(key),
            View::Editor => self.handle_editor_key(key),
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
                    if let Some(b) = self.buffer.as_mut() {
                        b.move_doc_start(mode);
                    }
                }
                KeyCode::Char('e') => {
                    if let Some(b) = self.buffer.as_mut() {
                        b.move_doc_end(mode);
                    }
                }
                KeyCode::Char('h') => {
                    if let Some(b) = self.buffer.as_mut() {
                        b.move_line_start(mode);
                    }
                }
                KeyCode::Char('l') => {
                    if let Some(b) = self.buffer.as_mut() {
                        b.move_line_end(mode);
                    }
                }
                KeyCode::Char('d') => self.follow_link_under_cursor(),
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
                } else if let Some(b) = self.buffer.as_mut() {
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
                if let Some(b) = self.buffer.as_mut() {
                    b.move_left(mode);
                }
            }
            KeyCode::Char('j') | KeyCode::Down => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_down(mode);
                }
            }
            KeyCode::Char('k') | KeyCode::Up => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_up(mode);
                }
            }
            KeyCode::Char('l') | KeyCode::Right => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_right(mode);
                }
            }
            KeyCode::Char('w') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_word_forward(mode);
                }
            }
            KeyCode::Char('b') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_word_backward(mode);
                }
            }
            KeyCode::Char('e') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_word_end(mode);
                }
            }
            KeyCode::Char('x') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.select_line_extend();
                }
            }
            KeyCode::Char('%') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.select_all();
                }
            }
            KeyCode::Char(';') => {
                if let Some(b) = self.buffer.as_mut() {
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
                if let Some(b) = self.buffer.as_mut() {
                    let min = b.selection.min();
                    b.selection = ix_core::Selection::point(min);
                }
                self.switch_mode(Mode::Insert);
            }
            KeyCode::Char('a') => {
                if let Some(b) = self.buffer.as_mut() {
                    let max = b.selection.max();
                    b.selection = ix_core::Selection::point(max);
                    b.move_right(Mode::Insert);
                }
                self.switch_mode(Mode::Insert);
            }
            KeyCode::Char('o') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.open_line_below();
                }
                self.mode = Mode::Insert;
            }
            KeyCode::Char('O') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.open_line_above();
                }
                self.mode = Mode::Insert;
            }
            KeyCode::Char('d') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.delete_selection();
                }
                if self.mode == Mode::Select {
                    self.switch_mode(Mode::Normal);
                }
            }
            KeyCode::Char('c') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.delete_selection();
                }
                self.switch_mode(Mode::Insert);
            }
            KeyCode::Char('y') => {
                if let Some(b) = self.buffer.as_mut() {
                    let yanked = b.yank_selection();
                    self.status_message =
                        Some(format!("Yanked {} char(s)", yanked.chars().count()));
                }
                if self.mode == Mode::Select {
                    self.switch_mode(Mode::Normal);
                }
            }
            KeyCode::Char('p') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.paste_after();
                }
            }
            KeyCode::Char('P') => {
                if let Some(b) = self.buffer.as_mut() {
                    b.paste_before();
                }
            }
            KeyCode::Char('u') => {
                if let Some(b) = self.buffer.as_mut()
                    && !b.undo()
                {
                    self.status_message = Some("Already at oldest change".into());
                }
            }
            KeyCode::Char('U') => {
                if let Some(b) = self.buffer.as_mut()
                    && !b.redo()
                {
                    self.status_message = Some("Already at newest change".into());
                }
            }
            KeyCode::Char('n') => {
                if !self.last_search.is_empty()
                    && let Some(b) = self.buffer.as_mut()
                    && !b.find_next(&self.last_search)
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
        match key.code {
            KeyCode::Esc => self.switch_mode(Mode::Normal),
            KeyCode::Enter => {
                if let Some(b) = self.buffer.as_mut() {
                    b.insert_newline();
                }
            }
            KeyCode::Backspace => {
                if let Some(b) = self.buffer.as_mut() {
                    b.backspace();
                }
            }
            KeyCode::Delete => {
                if let Some(b) = self.buffer.as_mut() {
                    b.delete_forward();
                }
            }
            KeyCode::Tab => {
                if let Some(b) = self.buffer.as_mut() {
                    b.insert_str("  ");
                }
            }
            KeyCode::Left => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_left(Mode::Insert);
                }
            }
            KeyCode::Right => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_right(Mode::Insert);
                }
            }
            KeyCode::Up => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_up(Mode::Insert);
                }
            }
            KeyCode::Down => {
                if let Some(b) = self.buffer.as_mut() {
                    b.move_down(Mode::Insert);
                }
            }
            KeyCode::Char(ch) => {
                if let Some(b) = self.buffer.as_mut() {
                    b.insert_char(ch);
                }
            }
            _ => {}
        }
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
            KeyCode::Char('w') => {
                self.save_current();
            }
            KeyCode::Char('p') => self.overlay = Overlay::Plugins,
            KeyCode::Char('m') => {
                if let Some(b) = self.buffer.as_ref() {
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
                        if let Some(b) = self.buffer.as_mut()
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
            let Some(buf) = self.buffer.as_ref() else {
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
            "home" => {
                self.reload_graph();
                self.view = View::Homescreen;
                self.mode = Mode::Normal;
            }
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

    fn try_quit(&mut self, force: bool) {
        if !force && self.buffer.as_ref().is_some_and(|b| b.dirty) {
            self.status_message = Some("Unsaved changes! Use :w to save or :q! to discard".into());
            return;
        }
        self.should_quit = true;
    }

    /// Ensures the cursor's logical line stays visible within `viewport_height`.
    pub fn ensure_cursor_visible(&mut self, viewport_height: usize) {
        let Some(buf) = self.buffer.as_ref() else {
            return;
        };
        let height = viewport_height.max(1);
        let cur_line = buf
            .rope
            .char_to_line(buf.selection.head.min(buf.len_chars()));
        if cur_line < self.scroll_line {
            self.scroll_line = cur_line;
        } else if cur_line >= self.scroll_line + height {
            self.scroll_line = cur_line + 1 - height;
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
