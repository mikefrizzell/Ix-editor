use crate::{ExportNote, GardenEvent, Plugin, PluginAction, PluginContext, PluginManifest};
use anyhow::Result;
use ix_core::{CommandInfo, NoteState, StateCounts};
use std::collections::BTreeMap;

/// Manages registered Rust trait plugins and routes lifecycle events, commands, and status segments.
#[derive(Default)]
pub struct PluginHost {
    plugins: Vec<Box<dyn Plugin>>,
    commands: Vec<CommandInfo>,
}

impl PluginHost {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(
        &mut self,
        mut plugin: Box<dyn Plugin>,
        ctx: &mut PluginContext,
    ) -> Result<Vec<PluginAction>> {
        plugin.on_load(ctx)?;
        let actions = ctx.take_actions();
        for action in &actions {
            if let PluginAction::RegisterCommand(cmd) = action {
                self.commands.push(cmd.clone());
            }
        }
        self.plugins.push(plugin);
        Ok(actions)
    }

    pub fn emit(
        &mut self,
        event: &GardenEvent,
        ctx: &mut PluginContext,
    ) -> Result<Vec<PluginAction>> {
        let mut all_actions = Vec::new();
        for plugin in &mut self.plugins {
            plugin.on_event(event, ctx)?;
            all_actions.extend(ctx.take_actions());
        }
        Ok(all_actions)
    }

    pub fn dispatch_command(
        &mut self,
        cmd: &str,
        args: &str,
        ctx: &mut PluginContext,
    ) -> Result<Option<Vec<PluginAction>>> {
        for plugin in &mut self.plugins {
            if plugin.on_command(cmd, args, ctx)? {
                return Ok(Some(ctx.take_actions()));
            }
        }
        Ok(None)
    }

    pub fn status_segments(&self) -> Vec<String> {
        self.plugins
            .iter()
            .filter_map(|p| p.status_segment())
            .collect()
    }

    pub fn manifests(&self) -> Vec<PluginManifest> {
        self.plugins.iter().map(|p| p.manifest()).collect()
    }

    pub fn registered_commands(&self) -> &[CommandInfo] {
        &self.commands
    }
}

/// Built-in example plugin implemented strictly against the public `Plugin` trait.
/// Adds `:stats` command and a compact statusline summary of the garden.
#[derive(Debug, Default)]
pub struct GardenStatsPlugin {
    counts: StateCounts,
    edges: usize,
}

impl Plugin for GardenStatsPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "ix.garden-stats".to_string(),
            name: "Garden Stats".to_string(),
            version: "0.1.0".to_string(),
            description: "Shows Sandtrout/Sandworm/Maker counts and registers :stats".to_string(),
        }
    }

    fn on_load(&mut self, ctx: &mut PluginContext) -> Result<()> {
        self.counts = ctx.state_counts;
        self.edges = ctx.total_edges;
        ctx.register_command(
            "stats",
            "Show garden note/link statistics",
            "ix.garden-stats",
        );
        Ok(())
    }

    fn on_event(&mut self, event: &GardenEvent, ctx: &mut PluginContext) -> Result<()> {
        match event {
            GardenEvent::GardenLoaded { .. }
            | GardenEvent::NoteSaved(_)
            | GardenEvent::NoteCreated(_)
            | GardenEvent::StateChanged { .. } => {
                self.counts = ctx.state_counts;
                self.edges = ctx.total_edges;
            }
            _ => {}
        }
        Ok(())
    }

    fn on_command(&mut self, cmd: &str, _args: &str, ctx: &mut PluginContext) -> Result<bool> {
        if cmd == "stats" {
            ctx.notify(format!(
                "Garden: {} notes ({}◌ {}◐ {}●), {} links, {} orphans, {} ready for Maker",
                ctx.state_counts.total(),
                ctx.state_counts.sandtrout,
                ctx.state_counts.sandworm,
                ctx.state_counts.maker,
                ctx.total_edges,
                ctx.orphan_count,
                ctx.promotion_candidate_count,
            ));
            return Ok(true);
        }
        Ok(false)
    }

    fn status_segment(&self) -> Option<String> {
        if self.counts.total() == 0 {
            return None;
        }
        Some(format!(
            "{}◌/{}◐/{}●",
            self.counts.sandtrout, self.counts.sandworm, self.counts.maker
        ))
    }
}

/// Second showcase plugin built strictly against the public `Plugin` trait.
/// Exports the garden link graph (`.dot` / `.md`) or a standalone HTML index of `Maker` notes.
#[derive(Debug, Default)]
pub struct GraphExportPlugin;

impl Plugin for GraphExportPlugin {
    fn manifest(&self) -> PluginManifest {
        PluginManifest {
            id: "ix.graph-export".to_string(),
            name: "Graph Exporter".to_string(),
            version: "0.1.0".to_string(),
            description: "Exports :export-graph [dot|md] and :export-makers (HTML)".to_string(),
        }
    }

    fn on_load(&mut self, ctx: &mut PluginContext) -> Result<()> {
        ctx.register_command(
            "export-graph",
            "Export link graph: :export-graph [dot|md]",
            "ix.graph-export",
        );
        ctx.register_command(
            "export-makers",
            "Export Maker notes as standalone makers.html",
            "ix.graph-export",
        );
        Ok(())
    }

    fn on_command(&mut self, cmd: &str, args: &str, ctx: &mut PluginContext) -> Result<bool> {
        match cmd {
            "export-graph" => {
                let fmt = args.trim().to_ascii_lowercase();
                if fmt == "md" || fmt == "markdown" {
                    let content = render_graph_markdown(&ctx.notes);
                    ctx.write_file("garden-index.md", content);
                    ctx.notify("Exported garden-index.md");
                } else {
                    let content = render_graph_dot(&ctx.notes);
                    ctx.write_file("garden-graph.dot", content);
                    ctx.notify("Exported garden-graph.dot");
                }
                Ok(true)
            }
            "export-makers" => {
                let content = render_makers_html(&ctx.notes);
                let count = ctx
                    .notes
                    .iter()
                    .filter(|n| n.state == NoteState::Maker)
                    .count();
                ctx.write_file("makers.html", content);
                ctx.notify(format!("Exported {count} Maker note(s) to makers.html"));
                Ok(true)
            }
            _ => Ok(false),
        }
    }
}

fn render_graph_dot(notes: &[ExportNote]) -> String {
    let mut out = String::from("digraph IxGarden {\n  node [shape=box];\n");
    for n in notes {
        let label = n.name.replace('"', "\\\"");
        let color = match n.state {
            NoteState::Sandtrout => "#dab982",
            NoteState::Sandworm => "#d67a4a",
            NoteState::Maker => "#56b2d6",
        };
        out.push_str(&format!(
            "  \"{}\" [label=\"{} {}\", color=\"{color}\"];\n",
            n.id,
            n.state.glyph(),
            label
        ));
    }
    for n in notes {
        for target in &n.outgoing {
            out.push_str(&format!("  \"{}\" -> \"{target}\";\n", n.id));
        }
    }
    out.push_str("}\n");
    out
}

fn render_graph_markdown(notes: &[ExportNote]) -> String {
    let mut out = String::from("# Ix Garden Index\n\n");
    let by_id: BTreeMap<&str, &str> = notes
        .iter()
        .map(|n| (n.id.as_str(), n.name.as_str()))
        .collect();
    for n in notes {
        out.push_str(&format!(
            "- {} **{}** ({}) — ↗{} ↙{}\n",
            n.state.glyph(),
            n.name,
            n.state.display_name(),
            n.outgoing.len(),
            n.backlinks.len(),
        ));
        if !n.outgoing.is_empty() {
            let links: Vec<&str> = n
                .outgoing
                .iter()
                .filter_map(|id| by_id.get(id.as_str()).copied())
                .collect();
            if !links.is_empty() {
                out.push_str(&format!("  - Links: {}\n", links.join(", ")));
            }
        }
    }
    out
}

fn render_makers_html(notes: &[ExportNote]) -> String {
    let by_id: BTreeMap<&str, &str> = notes
        .iter()
        .map(|n| (n.id.as_str(), n.name.as_str()))
        .collect();
    let mut out = String::from(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\">\
         <title>Ix — Maker Notes</title>\
         <style>body{font-family:system-ui,sans-serif;max-width:46rem;margin:2rem auto;padding:0 1rem;background:#16181f;color:#e6e8ef}\
         article{border:1px solid #35394a;border-radius:8px;padding:1rem;margin:1rem 0}\
         h1{color:#56b2d6}h2{margin:0 0 .4rem;color:#ecc884}.meta{color:#8e92a4;font-size:.9rem}</style>\
         </head><body><h1>● Ix — Maker Notes</h1>\n",
    );
    let makers: Vec<&ExportNote> = notes
        .iter()
        .filter(|n| n.state == NoteState::Maker)
        .collect();
    if makers.is_empty() {
        out.push_str("<p>No Maker notes yet.</p>\n");
    } else {
        for n in makers {
            let tags = if n.tags.is_empty() {
                String::new()
            } else {
                format!(
                    " · {}",
                    n.tags
                        .iter()
                        .map(|t| format!("#{}", html_escape(t)))
                        .collect::<Vec<_>>()
                        .join(" ")
                )
            };
            let links: Vec<String> = n
                .outgoing
                .iter()
                .chain(n.backlinks.iter())
                .filter_map(|id| by_id.get(id.as_str()).map(|s| html_escape(s)))
                .collect();
            let linked_line = if links.is_empty() {
                String::new()
            } else {
                format!("<p class=\"meta\">Linked: {}</p>", links.join(", "))
            };
            out.push_str(&format!(
                "<article><h2>{}</h2><p class=\"meta\">{}{}</p>{}</article>\n",
                html_escape(&n.name),
                html_escape(&n.date),
                tags,
                linked_line,
            ));
        }
    }
    out.push_str("</body></html>\n");
    out
}

fn html_escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_core::{NoteId, NoteState};

    struct MockInsertPlugin;

    impl Plugin for MockInsertPlugin {
        fn manifest(&self) -> PluginManifest {
            PluginManifest {
                id: "test.insert".into(),
                name: "Mock Insert".into(),
                version: "0.1.0".into(),
                description: "Inserts a template snippet".into(),
            }
        }

        fn on_load(&mut self, ctx: &mut PluginContext) -> Result<()> {
            ctx.register_command("seed", "Insert a seed marker", "test.insert");
            Ok(())
        }

        fn on_command(&mut self, cmd: &str, _args: &str, ctx: &mut PluginContext) -> Result<bool> {
            if cmd == "seed" {
                ctx.insert_text("[seed] ");
                return Ok(true);
            }
            Ok(false)
        }
    }

    #[test]
    fn plugin_host_registers_dispatches_and_reports_status() {
        let mut host = PluginHost::new();
        let mut ctx = PluginContext::new(
            None,
            StateCounts {
                sandtrout: 2,
                sandworm: 1,
                maker: 1,
            },
            3,
            1,
            1,
        );

        host.register(Box::new(GardenStatsPlugin::default()), &mut ctx)
            .unwrap();
        host.register(Box::new(MockInsertPlugin), &mut ctx).unwrap();

        assert_eq!(host.manifests().len(), 2);
        assert_eq!(host.registered_commands().len(), 2);
        assert_eq!(host.status_segments(), vec!["2◌/1◐/1●".to_string()]);

        let res = host
            .dispatch_command("stats", "", &mut ctx)
            .unwrap()
            .unwrap();
        assert!(matches!(&res[0], PluginAction::Notify(msg) if msg.contains("4 notes")));

        let res = host
            .dispatch_command("seed", "", &mut ctx)
            .unwrap()
            .unwrap();
        assert_eq!(res, vec![PluginAction::InsertText("[seed] ".into())]);

        host.emit(
            &GardenEvent::StateChanged {
                id: NoteId("1".into()),
                from: NoteState::Sandtrout,
                to: NoteState::Sandworm,
            },
            &mut ctx,
        )
        .unwrap();
    }

    #[test]
    fn graph_export_plugin_emits_dot_md_and_makers_html() {
        let mut host = PluginHost::new();
        let notes = vec![
            ExportNote {
                id: NoteId("1".into()),
                name: "Spice <Core>".into(),
                state: NoteState::Maker,
                date: "2026-12-21".into(),
                tags: vec!["dune".into()],
                projects: vec!["ix".into()],
                outgoing: vec![NoteId("2".into())],
                backlinks: vec![],
            },
            ExportNote {
                id: NoteId("2".into()),
                name: "Water Discipline".into(),
                state: NoteState::Sandtrout,
                date: "2026-12-22".into(),
                tags: vec![],
                projects: vec![],
                outgoing: vec![],
                backlinks: vec![NoteId("1".into())],
            },
        ];
        let mut ctx = PluginContext::new(
            None,
            StateCounts {
                sandtrout: 1,
                sandworm: 0,
                maker: 1,
            },
            1,
            0,
            0,
        )
        .with_notes(notes);

        host.register(Box::new(GraphExportPlugin), &mut ctx)
            .unwrap();

        let dot = host
            .dispatch_command("export-graph", "dot", &mut ctx)
            .unwrap()
            .unwrap();
        assert!(matches!(
            &dot[0],
            PluginAction::WriteFile { filename, content }
                if filename.ends_with("garden-graph.dot") && content.contains("\"1\" -> \"2\"")
        ));

        let md = host
            .dispatch_command("export-graph", "md", &mut ctx)
            .unwrap()
            .unwrap();
        assert!(matches!(
            &md[0],
            PluginAction::WriteFile { filename, content }
                if filename.ends_with("garden-index.md") && content.contains("Water Discipline")
        ));

        let html = host
            .dispatch_command("export-makers", "", &mut ctx)
            .unwrap()
            .unwrap();
        assert!(matches!(
            &html[0],
            PluginAction::WriteFile { filename, content }
                if filename.ends_with("makers.html") && content.contains("Spice &lt;Core&gt;")
        ));
    }
}
