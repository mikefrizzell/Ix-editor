use crate::model::{NoteFormat, NoteId, NoteMetadata, NoteState};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};
use std::path::PathBuf;

#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum LinkTarget {
    Id(NoteId),
    Title(String),
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkRef {
    pub target: LinkTarget,
    pub display: Option<String>,
    pub is_explicit_related: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NoteSummary {
    pub path: PathBuf,
    pub format: NoteFormat,
    pub metadata: NoteMetadata,
    pub inline_links: Vec<LinkRef>,
    /// Lowercased note body used for fast unlinked-mention queries without re-reading disk.
    pub body_lower: String,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct StateCounts {
    pub sandtrout: usize,
    pub sandworm: usize,
    pub maker: usize,
}

impl StateCounts {
    pub fn total(self) -> usize {
        self.sandtrout + self.sandworm + self.maker
    }
}

/// Derived in-memory link graph and inverted metadata indexes.
/// Flat Markdown/Org files remain the single source of truth.
#[derive(Debug, Clone, Default)]
pub struct GardenGraph {
    notes: BTreeMap<NoteId, NoteSummary>,
    by_title: BTreeMap<String, NoteId>,
    by_stem: BTreeMap<String, NoteId>,
    outgoing: BTreeMap<NoteId, BTreeSet<NoteId>>,
    backlinks: BTreeMap<NoteId, BTreeSet<NoteId>>,
    by_tag: BTreeMap<String, BTreeSet<NoteId>>,
    by_project: BTreeMap<String, BTreeSet<NoteId>>,
    by_state: BTreeMap<NoteState, BTreeSet<NoteId>>,
    pub maker_link_threshold: usize,
}

impl GardenGraph {
    pub fn build(summaries: Vec<NoteSummary>, maker_link_threshold: usize) -> Self {
        let mut graph = Self {
            maker_link_threshold: maker_link_threshold.max(1),
            ..Self::default()
        };

        for summary in summaries {
            let id = summary.metadata.id.clone();
            graph
                .by_title
                .insert(summary.metadata.name.to_ascii_lowercase(), id.clone());
            if let Some(stem) = summary.path.file_stem().and_then(|s| s.to_str()) {
                graph.by_stem.insert(stem.to_ascii_lowercase(), id.clone());
            }
            for tag in &summary.metadata.tags {
                graph
                    .by_tag
                    .entry(tag.to_ascii_lowercase())
                    .or_default()
                    .insert(id.clone());
            }
            for project in &summary.metadata.projects {
                graph
                    .by_project
                    .entry(project.to_ascii_lowercase())
                    .or_default()
                    .insert(id.clone());
            }
            graph
                .by_state
                .entry(summary.metadata.state)
                .or_default()
                .insert(id.clone());
            graph.notes.insert(id, summary);
        }

        let ids: Vec<NoteId> = graph.notes.keys().cloned().collect();
        for id in ids {
            let Some(summary) = graph.notes.get(&id) else {
                continue;
            };
            let mut targets = Vec::new();
            for rel in &summary.metadata.related {
                targets.push(rel.clone());
            }
            for link in &summary.inline_links {
                if let Some(resolved) = graph.resolve_target(&link.target) {
                    targets.push(resolved);
                }
            }
            for target in targets {
                if target != id && graph.notes.contains_key(&target) {
                    graph
                        .outgoing
                        .entry(id.clone())
                        .or_default()
                        .insert(target.clone());
                    graph
                        .backlinks
                        .entry(target)
                        .or_default()
                        .insert(id.clone());
                }
            }
        }

        graph
    }

    pub fn resolve_target(&self, target: &LinkTarget) -> Option<NoteId> {
        match target {
            LinkTarget::Id(id) => {
                if self.notes.contains_key(id) {
                    Some(id.clone())
                } else {
                    self.by_stem.get(&id.as_str().to_ascii_lowercase()).cloned()
                }
            }
            LinkTarget::Title(title) => {
                let key = title.trim().to_ascii_lowercase();
                self.by_title
                    .get(&key)
                    .or_else(|| self.by_stem.get(&key))
                    .cloned()
                    .or_else(|| {
                        let maybe_id = NoteId(title.trim().to_string());
                        self.notes.contains_key(&maybe_id).then_some(maybe_id)
                    })
            }
        }
    }

    pub fn get(&self, id: &NoteId) -> Option<&NoteSummary> {
        self.notes.get(id)
    }

    pub fn notes(&self) -> impl Iterator<Item = &NoteSummary> {
        self.notes.values()
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }

    pub fn outgoing(&self, id: &NoteId) -> Vec<NoteId> {
        self.outgoing
            .get(id)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    }

    pub fn backlinks(&self, id: &NoteId) -> Vec<NoteId> {
        self.backlinks
            .get(id)
            .map(|s| s.iter().cloned().collect())
            .unwrap_or_default()
    }

    /// Unique connected notes (outgoing union backlinks).
    pub fn connection_count(&self, id: &NoteId) -> usize {
        let mut set: BTreeSet<&NoteId> = BTreeSet::new();
        if let Some(out) = self.outgoing.get(id) {
            set.extend(out.iter());
        }
        if let Some(inc) = self.backlinks.get(id) {
            set.extend(inc.iter());
        }
        set.len()
    }

    pub fn total_edges(&self) -> usize {
        self.outgoing.values().map(BTreeSet::len).sum()
    }

    pub fn counts_by_state(&self) -> StateCounts {
        StateCounts {
            sandtrout: self
                .by_state
                .get(&NoteState::Sandtrout)
                .map_or(0, BTreeSet::len),
            sandworm: self
                .by_state
                .get(&NoteState::Sandworm)
                .map_or(0, BTreeSet::len),
            maker: self
                .by_state
                .get(&NoteState::Maker)
                .map_or(0, BTreeSet::len),
        }
    }

    /// Notes with zero incoming and zero outgoing links.
    pub fn orphans(&self) -> Vec<&NoteSummary> {
        let mut out: Vec<&NoteSummary> = self
            .notes
            .values()
            .filter(|s| self.connection_count(&s.metadata.id) == 0)
            .collect();
        out.sort_by(|a, b| a.metadata.name.cmp(&b.metadata.name));
        out
    }

    /// `Sandworm` notes that have enough links to suggest manual promotion to `Maker`.
    pub fn promotion_suggestions(&self) -> Vec<(&NoteSummary, usize)> {
        let mut out: Vec<(&NoteSummary, usize)> = self
            .notes
            .values()
            .filter(|s| s.metadata.state == NoteState::Sandworm)
            .filter_map(|s| {
                let count = self.connection_count(&s.metadata.id);
                (count >= self.maker_link_threshold).then_some((s, count))
            })
            .collect();
        out.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.metadata.name.cmp(&b.0.metadata.name))
        });
        out
    }

    pub fn recent(&self, limit: usize) -> Vec<&NoteSummary> {
        let mut out: Vec<&NoteSummary> = self.notes.values().collect();
        out.sort_by(|a, b| {
            let ta = a.metadata.updated.unwrap_or(a.metadata.date);
            let tb = b.metadata.updated.unwrap_or(b.metadata.date);
            tb.cmp(&ta)
        });
        out.truncate(limit);
        out
    }

    pub fn all_tags(&self) -> Vec<(&str, usize)> {
        self.by_tag
            .iter()
            .map(|(k, v)| (k.as_str(), v.len()))
            .collect()
    }

    pub fn all_projects(&self) -> Vec<(&str, usize)> {
        self.by_project
            .iter()
            .map(|(k, v)| (k.as_str(), v.len()))
            .collect()
    }

    /// Returns `Sandtrout` notes untouched for at least `min_age_days` days, oldest first.
    pub fn stale_sandtrout(
        &self,
        min_age_days: i64,
        now: jiff::Timestamp,
    ) -> Vec<(&NoteSummary, i64)> {
        let now_secs = now.as_second();
        let mut out: Vec<(&NoteSummary, i64)> = self
            .notes
            .values()
            .filter(|s| s.metadata.state == NoteState::Sandtrout)
            .filter_map(|s| {
                let last = s.metadata.updated.unwrap_or(s.metadata.date);
                let age_days = (now_secs - last.as_second()).max(0) / 86_400;
                (age_days >= min_age_days).then_some((s, age_days))
            })
            .collect();
        out.sort_by(|a, b| {
            b.1.cmp(&a.1)
                .then_with(|| a.0.metadata.name.cmp(&b.0.metadata.name))
        });
        out
    }

    /// Returns IDs of other notes whose body mentions `target_id`'s title on word boundaries,
    /// excluding notes already connected via outgoing links or backlinks.
    pub fn unlinked_mentions(&self, target_id: &NoteId) -> Vec<NoteId> {
        let Some(target) = self.notes.get(target_id) else {
            return Vec::new();
        };
        let needle = target.metadata.name.trim().to_ascii_lowercase();
        if needle.chars().count() < 3 {
            return Vec::new();
        }

        let mut connected: BTreeSet<&NoteId> = BTreeSet::new();
        connected.insert(target_id);
        if let Some(out) = self.outgoing.get(target_id) {
            connected.extend(out.iter());
        }
        if let Some(inc) = self.backlinks.get(target_id) {
            connected.extend(inc.iter());
        }

        let mut mentions: Vec<NoteId> = self
            .notes
            .iter()
            .filter(|(id, _)| !connected.contains(id))
            .filter(|(_, summary)| contains_whole_phrase(&summary.body_lower, &needle))
            .map(|(id, _)| id.clone())
            .collect();
        mentions.sort();
        mentions
    }
}

fn contains_whole_phrase(haystack: &str, needle: &str) -> bool {
    let mut start = 0usize;
    while let Some(rel) = haystack[start..].find(needle) {
        let pos = start + rel;
        let end = pos + needle.len();
        let before_ok = haystack[..pos]
            .chars()
            .next_back()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        let after_ok = haystack[end..]
            .chars()
            .next()
            .is_none_or(|c| !c.is_alphanumeric() && c != '_');
        if before_ok && after_ok {
            return true;
        }
        start = pos + needle.chars().next().map_or(1, char::len_utf8);
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::now_timestamp;

    fn make_summary(
        id: &str,
        name: &str,
        state: NoteState,
        related: &[&str],
        inline: &[&str],
    ) -> NoteSummary {
        make_summary_with_body(id, name, state, related, inline, "")
    }

    fn make_summary_with_body(
        id: &str,
        name: &str,
        state: NoteState,
        related: &[&str],
        inline: &[&str],
        body: &str,
    ) -> NoteSummary {
        let mut meta = NoteMetadata::new(NoteId(id.into()), name, now_timestamp(), state);
        meta.related = related.iter().map(|s| NoteId((*s).into())).collect();
        let inline_links = inline
            .iter()
            .map(|t| LinkRef {
                target: LinkTarget::Title((*t).into()),
                display: None,
                is_explicit_related: false,
            })
            .collect();
        NoteSummary {
            path: PathBuf::from(format!("{id}.md")),
            format: NoteFormat::Markdown,
            metadata: meta,
            inline_links,
            body_lower: body.to_ascii_lowercase(),
        }
    }

    #[test]
    fn computes_backlinks_orphans_and_promotion_suggestions() {
        let summaries = vec![
            make_summary("1", "Alpha", NoteState::Sandworm, &["2"], &["Gamma"]),
            make_summary("2", "Beta", NoteState::Sandtrout, &[], &["Alpha"]),
            make_summary("3", "Gamma", NoteState::Sandtrout, &[], &[]),
            make_summary("4", "Lonely", NoteState::Sandtrout, &[], &[]),
        ];
        let graph = GardenGraph::build(summaries, 2);

        assert_eq!(graph.counts_by_state().sandtrout, 3);
        assert_eq!(graph.counts_by_state().sandworm, 1);
        assert_eq!(
            graph.backlinks(&NoteId("3".into())),
            vec![NoteId("1".into())]
        );
        assert_eq!(graph.orphans().len(), 1);
        assert_eq!(graph.orphans()[0].metadata.name, "Lonely");

        let promo = graph.promotion_suggestions();
        assert_eq!(promo.len(), 1);
        assert_eq!(promo[0].0.metadata.name, "Alpha");
        assert_eq!(promo[0].1, 2);
    }

    #[test]
    fn finds_unlinked_mentions_on_word_boundaries() {
        let summaries = vec![
            make_summary_with_body("1", "Arrakis", NoteState::Maker, &[], &[], "Home of spice."),
            make_summary_with_body(
                "2",
                "Ecology",
                NoteState::Sandworm,
                &[],
                &[],
                "The desert of arrakis shapes life.",
            ),
            make_summary_with_body(
                "3",
                "Already Linked",
                NoteState::Sandtrout,
                &["1"],
                &[],
                "Arrakis is linked via related.",
            ),
            make_summary_with_body(
                "4",
                "Substring Only",
                NoteState::Sandtrout,
                &[],
                &[],
                "Not arrakisan or pseudoarrakis.",
            ),
        ];
        let graph = GardenGraph::build(summaries, 2);
        assert_eq!(
            graph.unlinked_mentions(&NoteId("1".into())),
            vec![NoteId("2".into())]
        );
    }
}
