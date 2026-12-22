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
}
