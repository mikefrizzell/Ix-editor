use crate::mode::Mode;
use crate::model::{NoteFormat, NoteId, NoteState};
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    SwitchMode(Mode),
    Save,
    Quit,
    ForceQuit,
    NewNote {
        name: String,
        format: Option<NoteFormat>,
    },
    OpenNote(NoteId),
    RenameNote(String),
    SetState(NoteState),
    ToggleInspector,
    ShowHomescreen,
    ShowFinder,
    FollowLinkUnderCursor,
    RunPluginCommand {
        id: String,
        args: String,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandInfo {
    pub name: String,
    pub description: String,
    pub source: String,
}

#[derive(Debug, Default, Clone)]
pub struct CommandRegistry {
    commands: BTreeMap<String, CommandInfo>,
}

impl CommandRegistry {
    pub fn with_builtins() -> Self {
        let mut reg = Self::default();
        for (name, description) in [
            ("w", "Save current note"),
            ("bn", "Switch to next open buffer (gn)"),
            ("bp", "Switch to previous open buffer (gp)"),
            ("bd", "Close current buffer (guards unsaved edits)"),
            ("bd!", "Force close current buffer"),
            ("q", "Quit (guards unsaved edits)"),
            ("q!", "Force quit without saving"),
            ("wq", "Save current note and quit"),
            ("new", "Create a new note: :new [title]"),
            ("state", "Set note state: :state sandtrout|sandworm|maker"),
            ("meta", "Open interactive metadata editor"),
            ("tag", "Add tag(s): :tag <name> [...]"),
            ("untag", "Remove tag(s): :untag <name> [...]"),
            ("project", "Add project(s): :project <name> [...]"),
            ("unproject", "Remove project(s): :unproject <name> [...]"),
            ("relate", "Link related note: :relate <id-or-title>"),
            ("unrelate", "Unlink related note: :unrelate <id-or-title>"),
            ("home", "Open the garden Homescreen"),
            (
                "tend",
                "Open Tending view (stale Sandtrout, orphans, promotions, tags, projects)",
            ),
            ("find", "Open fuzzy note finder"),
            (
                "e!",
                "Reload current note from disk, discarding unsaved edits",
            ),
            ("inspector", "Toggle metadata & backlinks inspector"),
            ("rename", "Rename current note: :rename <new title>"),
            ("plugins", "List loaded plugins"),
        ] {
            reg.register(CommandInfo {
                name: name.to_string(),
                description: description.to_string(),
                source: "builtin".to_string(),
            });
        }
        reg
    }

    pub fn register(&mut self, info: CommandInfo) {
        self.commands.insert(info.name.clone(), info);
    }

    pub fn get(&self, name: &str) -> Option<&CommandInfo> {
        self.commands.get(name)
    }

    pub fn all(&self) -> impl Iterator<Item = &CommandInfo> {
        self.commands.values()
    }
}
