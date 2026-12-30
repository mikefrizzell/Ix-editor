use ix_core::NoteFormat;
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Default garden directory when no CLI argument is provided.
    pub garden_dir: Option<PathBuf>,
    /// Default format for new notes (`"md"` or `"org"`).
    pub default_format: NoteFormat,
    /// Minimum combined links (outgoing + backlinks) before Homescreen suggests promoting Sandworm -> Maker.
    pub maker_link_threshold: usize,
    /// Maximum number of open note buffers kept in the bufferline/tabline.
    pub max_buffers: usize,
    pub show_line_numbers: bool,
    pub show_inspector: bool,
    pub soft_wrap: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            garden_dir: None,
            default_format: NoteFormat::Markdown,
            maker_link_threshold: 3,
            max_buffers: 4,
            show_line_numbers: true,
            show_inspector: true,
            soft_wrap: true,
        }
    }
}

impl Config {
    pub fn default_config_path() -> Option<PathBuf> {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".config")))
            .map(|dir| dir.join("ix").join("config.toml"))
    }

    pub fn load() -> Self {
        let Some(path) = Self::default_config_path() else {
            return Self::default();
        };
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Self {
        let Ok(raw) = fs::read_to_string(path) else {
            return Self::default();
        };
        toml::from_str(&raw).unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_toml_config_with_defaults() {
        let cfg: Config = toml::from_str(
            r#"
            default_format = "org"
            maker_link_threshold = 4
            "#,
        )
        .unwrap();
        assert_eq!(cfg.default_format, NoteFormat::Org);
        assert_eq!(cfg.maker_link_threshold, 4);
        assert!(cfg.show_line_numbers);
        assert!(cfg.soft_wrap);
    }
}
