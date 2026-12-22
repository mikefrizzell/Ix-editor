use jiff::Timestamp;
use jiff::civil::Date;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::fmt;
use std::path::PathBuf;
use std::str::FromStr;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct NoteId(pub String);

impl NoteId {
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for NoteId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl From<&str> for NoteId {
    fn from(value: &str) -> Self {
        Self(value.to_string())
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, Default,
)]
#[serde(rename_all = "lowercase")]
pub enum NoteState {
    #[default]
    Sandtrout,
    Sandworm,
    Maker,
}

impl NoteState {
    pub fn label(self) -> &'static str {
        match self {
            Self::Sandtrout => "sandtrout",
            Self::Sandworm => "sandworm",
            Self::Maker => "maker",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Sandtrout => "Sandtrout",
            Self::Sandworm => "Sandworm",
            Self::Maker => "Maker",
        }
    }

    pub fn glyph(self) -> &'static str {
        match self {
            Self::Sandtrout => "◌",
            Self::Sandworm => "◐",
            Self::Maker => "●",
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Sandtrout => Self::Sandworm,
            Self::Sandworm => Self::Maker,
            Self::Maker => Self::Sandtrout,
        }
    }
}

impl fmt::Display for NoteState {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.label())
    }
}

impl FromStr for NoteState {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "sandtrout" | "seed" | "idea" => Ok(Self::Sandtrout),
            "sandworm" | "budding" | "draft" => Ok(Self::Sandworm),
            "maker" | "evergreen" | "mature" => Ok(Self::Maker),
            other => Err(format!("unknown note state: {other}")),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum NoteFormat {
    #[default]
    Markdown,
    Org,
}

impl NoteFormat {
    pub fn extension(self) -> &'static str {
        match self {
            Self::Markdown => "md",
            Self::Org => "org",
        }
    }

    pub fn short_label(self) -> &'static str {
        match self {
            Self::Markdown => "MD",
            Self::Org => "ORG",
        }
    }

    pub fn from_path(path: &std::path::Path) -> Option<Self> {
        match path
            .extension()
            .and_then(|e| e.to_str())
            .map(|s| s.to_ascii_lowercase())
            .as_deref()
        {
            Some("md" | "markdown") => Some(Self::Markdown),
            Some("org") => Some(Self::Org),
            _ => None,
        }
    }
}

impl fmt::Display for NoteFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.extension())
    }
}

impl FromStr for NoteFormat {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s.trim().to_ascii_lowercase().as_str() {
            "md" | "markdown" => Ok(Self::Markdown),
            "org" => Ok(Self::Org),
            other => Err(format!("unknown note format: {other}")),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NoteMetadata {
    pub id: NoteId,
    pub name: String,
    pub date: Timestamp,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updated: Option<Timestamp>,
    #[serde(default)]
    pub projects: Vec<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub related: Vec<NoteId>,
    #[serde(default)]
    pub state: NoteState,
    /// Preserves unrecognized frontmatter/property keys across round-trip saves.
    #[serde(default, flatten)]
    pub extra: BTreeMap<String, serde_json::Value>,
}

impl NoteMetadata {
    pub fn new(id: NoteId, name: impl Into<String>, date: Timestamp, state: NoteState) -> Self {
        Self {
            id,
            name: name.into(),
            date,
            updated: None,
            projects: Vec::new(),
            tags: Vec::new(),
            related: Vec::new(),
            state,
            extra: BTreeMap::new(),
        }
    }

    pub fn formatted_date(&self) -> String {
        let dt = self
            .date
            .to_zoned_datetime(jiff::tz::TimeZone::UTC)
            .datetime();
        format!("{:04}-{:02}-{:02}", dt.year(), dt.month(), dt.day())
    }

    pub fn formatted_org_date(&self) -> String {
        let zoned = self.date.to_zoned_datetime(jiff::tz::TimeZone::UTC);
        let dt = zoned.datetime();
        let weekday = match zoned.weekday() {
            jiff::civil::Weekday::Monday => "Mon",
            jiff::civil::Weekday::Tuesday => "Tue",
            jiff::civil::Weekday::Wednesday => "Wed",
            jiff::civil::Weekday::Thursday => "Thu",
            jiff::civil::Weekday::Friday => "Fri",
            jiff::civil::Weekday::Saturday => "Sat",
            jiff::civil::Weekday::Sunday => "Sun",
        };
        format!(
            "[{:04}-{:02}-{:02} {weekday} {:02}:{:02}]",
            dt.year(),
            dt.month(),
            dt.day(),
            dt.hour(),
            dt.minute()
        )
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    pub path: Option<PathBuf>,
    pub format: NoteFormat,
    pub metadata: NoteMetadata,
    pub body: String,
}

pub fn now_timestamp() -> Timestamp {
    Timestamp::now()
}

pub fn format_note_id(ts: Timestamp) -> NoteId {
    let dt = ts.to_zoned_datetime(jiff::tz::TimeZone::UTC).datetime();
    NoteId(format!(
        "{:04}{:02}{:02}T{:02}{:02}{:02}",
        dt.year(),
        dt.month(),
        dt.day(),
        dt.hour(),
        dt.minute(),
        dt.second()
    ))
}

/// Parses RFC 3339 timestamps, `YYYY-MM-DD`, or Org active/inactive dates like
/// `[2026-12-21 Mon 21:55]` / `<2026-12-21 Mon>`.
pub fn parse_flexible_timestamp(raw: &str) -> Option<Timestamp> {
    let s = raw.trim();
    if let Ok(ts) = s.parse::<Timestamp>() {
        return Some(ts);
    }

    let stripped = s.trim_matches(|c| c == '[' || c == ']' || c == '<' || c == '>');
    let mut parts = stripped.split_whitespace();
    let date_part = parts.next()?;
    let date: Date = date_part.parse().ok()?;

    let mut hour = 0i8;
    let mut minute = 0i8;
    let mut second = 0i8;
    for token in parts {
        if token.contains(':') {
            let mut hms = token.split(':');
            if let Some(h) = hms.next().and_then(|v| v.parse::<i8>().ok()) {
                hour = h;
            }
            if let Some(m) = hms.next().and_then(|v| v.parse::<i8>().ok()) {
                minute = m;
            }
            if let Some(sec) = hms.next().and_then(|v| v.parse::<i8>().ok()) {
                second = sec;
            }
            break;
        }
    }

    date.at(hour, minute, second, 0)
        .to_zoned_datetime(jiff::tz::TimeZone::UTC)
        .ok()
        .map(|z| z.timestamp())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn note_state_round_trip() {
        for state in [NoteState::Sandtrout, NoteState::Sandworm, NoteState::Maker] {
            let parsed: NoteState = state.to_string().parse().unwrap();
            assert_eq!(parsed, state);
        }
        assert_eq!("seed".parse::<NoteState>().unwrap(), NoteState::Sandtrout);
        assert_eq!("evergreen".parse::<NoteState>().unwrap(), NoteState::Maker);
    }

    #[test]
    fn parse_flexible_dates() {
        let ts1 = parse_flexible_timestamp("2026-12-21T21:55:32Z").unwrap();
        assert_eq!(format_note_id(ts1), NoteId("20261221T215532".into()));

        let ts2 = parse_flexible_timestamp("2026-12-21").unwrap();
        assert_eq!(format_note_id(ts2), NoteId("20261221T000000".into()));

        let ts3 = parse_flexible_timestamp("[2026-12-21 Mon 09:30]").unwrap();
        assert_eq!(format_note_id(ts3), NoteId("20261221T093000".into()));
    }
}
