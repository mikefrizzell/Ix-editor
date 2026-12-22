use crate::{GardenEvent, Plugin, PluginAction, PluginContext, PluginManifest};
use anyhow::Result;
use ix_core::{CommandInfo, StateCounts};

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
}
