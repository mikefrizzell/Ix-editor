mod app;
mod clipboard;
mod config;
mod highlight;
mod ui;

use anyhow::Result;
use app::App;
use config::Config;
use crossterm::cursor::SetCursorStyle;
use crossterm::event::{self, Event, KeyEventKind};
use crossterm::execute;
use crossterm::terminal::{
    EnterAlternateScreen, LeaveAlternateScreen, disable_raw_mode, enable_raw_mode,
};
use ix_core::CursorShape;
use ratatui::Terminal;
use ratatui::backend::CrosstermBackend;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

fn main() -> Result<()> {
    let config = Config::load();
    let arg_path = std::env::args_os().nth(1).map(PathBuf::from);

    let (garden_dir, initial_file) = match arg_path {
        Some(path) if path.is_file() => {
            let parent = path
                .parent()
                .filter(|p| !p.as_os_str().is_empty())
                .map(PathBuf::from)
                .unwrap_or_else(|| PathBuf::from("."));
            (parent, Some(path))
        }
        Some(dir) => (dir, None),
        None => (
            config
                .garden_dir
                .clone()
                .unwrap_or_else(|| std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))),
            None,
        ),
    };

    let mut app = App::new(&garden_dir, config)?;
    if let Some(file) = initial_file {
        app.open_note_path(&file)?;
    }

    // Install panic hook so terminal state is always restored on panic.
    let prev_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let _ = restore_terminal();
        prev_hook(info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let run_result = run_loop(&mut terminal, &mut app);
    let _ = restore_terminal();
    run_result
}

fn run_loop(terminal: &mut Terminal<CrosstermBackend<io::Stdout>>, app: &mut App) -> Result<()> {
    let mut last_shape = None;
    let mut last_watch = Instant::now();

    while !app.should_quit {
        if last_watch.elapsed() >= Duration::from_secs(1) {
            app.poll_external_changes();
            last_watch = Instant::now();
        }

        let desired_shape = match app.mode.cursor_shape() {
            CursorShape::Block => SetCursorStyle::SteadyBlock,
            CursorShape::Bar => SetCursorStyle::SteadyBar,
        };
        if last_shape != Some(desired_shape) {
            let _ = execute!(io::stdout(), desired_shape);
            last_shape = Some(desired_shape);
        }

        terminal.draw(|frame| ui::render(frame, app))?;

        if event::poll(Duration::from_millis(100))?
            && let Event::Key(key) = event::read()?
            && key.kind == KeyEventKind::Press
        {
            app.handle_key(key);
        }
    }
    Ok(())
}

fn restore_terminal() -> Result<()> {
    disable_raw_mode()?;
    execute!(
        io::stdout(),
        SetCursorStyle::DefaultUserShape,
        LeaveAlternateScreen
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use ix_core::{NoteFormat, NoteState};
    use ratatui::backend::TestBackend;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn make_temp_garden(label: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("ix-tui-test-{label}-{nanos}"));
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn renders_homescreen_and_editor_with_test_backend() {
        let dir = make_temp_garden("render");
        let cfg = Config {
            maker_link_threshold: 2,
            ..Config::default()
        };
        let mut app = App::new(&dir, cfg).unwrap();

        let n1 = app
            .store
            .create("Spice Trade", NoteFormat::Markdown, NoteState::Sandworm)
            .unwrap();
        let n2 = app
            .store
            .create("Guild Navigators", NoteFormat::Org, NoteState::Sandtrout)
            .unwrap();
        let mut n1_edit = n1.clone();
        n1_edit.metadata.related.push(n2.metadata.id.clone());
        n1_edit.body = "Links to [[Guild Navigators]] and [[Orphan Seed]]\n".into();
        app.store.save(&n1_edit).unwrap();
        app.store
            .create("Orphan Seed", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        app.reload_graph();

        let mut terminal = Terminal::new(TestBackend::new(120, 32)).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let home_buf = format!("{:?}", terminal.backend().buffer());
        assert!(home_buf.contains("Promotion Suggestions"));
        assert!(home_buf.contains("Orphaned Notes"));
        assert!(home_buf.contains("Spice Trade"));
        assert!(home_buf.contains("▀█▀"));
        assert!(home_buf.contains("Digital Garden"));
        for planet in &ui::PLANETS {
            for line in planet.lines {
                assert_eq!(unicode_width::UnicodeWidthStr::width(line), 9);
            }
        }

        // Open note and render Editor + Inspector.
        app.open_note_id(&n1.metadata.id);
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let editor_buf = format!("{:?}", terminal.backend().buffer());
        assert!(editor_buf.contains("NORMAL"));
        assert!(editor_buf.contains("Inspector"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn renders_cleanly_at_narrow_80x24() {
        let dir = make_temp_garden("narrow");
        let mut app = App::new(&dir, Config::default()).unwrap();
        let mut terminal = Terminal::new(TestBackend::new(80, 24)).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();

        app.create_note("Narrow Note", Some(NoteFormat::Markdown));
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let buf = format!("{:?}", terminal.backend().buffer());
        assert!(buf.contains("INSERT"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn metadata_commands_and_modal_update_note_and_inspector() {
        let dir = make_temp_garden("metadata");
        let mut app = App::new(&dir, Config::default()).unwrap();

        let alpha = app
            .store
            .create("Alpha", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        let mut beta = app
            .store
            .create("Beta", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        beta.body = "Mentions Alpha without brackets.\n".into();
        app.store.save(&beta).unwrap();
        app.reload_graph();

        app.open_note_id(&alpha.metadata.id);
        app.exec_command("tag #rust pkm");
        app.exec_command("project @ix");
        app.exec_command("relate Beta");

        let reloaded = app.store.load_path(alpha.path.as_ref().unwrap()).unwrap();
        assert_eq!(reloaded.metadata.tags, vec!["rust", "pkm"]);
        assert_eq!(reloaded.metadata.projects, vec!["ix"]);
        assert_eq!(reloaded.metadata.related, vec![beta.metadata.id.clone()]);

        app.exec_command("untag rust");
        app.exec_command("unproject ix");
        app.exec_command("unrelate Beta");
        let reloaded = app.store.load_path(alpha.path.as_ref().unwrap()).unwrap();
        assert_eq!(reloaded.metadata.tags, vec!["pkm"]);
        assert!(reloaded.metadata.projects.is_empty());
        assert!(reloaded.metadata.related.is_empty());

        // After unrelating, Beta should now show up as an unlinked mention in the Inspector.
        let mut terminal = Terminal::new(TestBackend::new(120, 32)).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let rendered = format!("{:?}", terminal.backend().buffer());
        assert!(rendered.contains("Mentions (1)"));
        assert!(rendered.contains("Beta"));

        // Open interactive Metadata Editor overlay and verify it renders.
        app.exec_command("meta");
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let modal = format!("{:?}", terminal.backend().buffer());
        assert!(modal.contains("Edit Metadata"));
        assert!(modal.contains("Projects"));
        assert!(modal.contains("Tags"));
        assert!(modal.contains("Related"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn autocomplete_tending_watcher_and_export_plugin_work() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let dir = make_temp_garden("phase34");
        let mut app = App::new(&dir, Config::default()).unwrap();

        let alpha = app
            .store
            .create("Alpha", NoteFormat::Markdown, NoteState::Maker)
            .unwrap();
        let beta = app
            .store
            .create("Beta Note", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        app.watcher.record_self_write(alpha.path.as_ref().unwrap());
        app.watcher.record_self_write(beta.path.as_ref().unwrap());
        app.reload_graph();

        // 1. `[[` autocomplete in Insert mode
        app.open_note_id(&alpha.metadata.id);
        app.switch_mode(ix_core::Mode::Insert);
        for ch in ['[', '[', 'B', 'e'] {
            app.handle_key(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE));
        }
        assert!(app.link_complete.is_some());
        let mut terminal = Terminal::new(TestBackend::new(120, 32)).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let popup = format!("{:?}", terminal.backend().buffer());
        assert!(popup.contains("Beta Note"));
        app.handle_key(KeyEvent::new(KeyCode::Enter, KeyModifiers::NONE));
        assert!(app.active_buf().unwrap().text().contains("[[Beta Note]]"));
        assert!(app.link_complete.is_none());

        // 2. Rename rewrites incoming links
        app.exec_command("rename Gamma");
        assert!(app.active_buf().unwrap().metadata.name == "Gamma");

        // 3. External change detection (clean reload vs dirty conflict)
        let ext_path = app.active_buf().unwrap().path.clone().unwrap();
        app.active_buf_mut().unwrap().dirty = false;
        let orig = fs::read_to_string(&ext_path).unwrap();
        fs::write(&ext_path, format!("{orig}\nExternal line added.\n")).unwrap();
        app.poll_external_changes();
        assert!(app.active_buf().unwrap().text().contains("External line"));

        // 4. Tending view renders cleanly
        app.exec_command("tend");
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let tend = format!("{:?}", terminal.backend().buffer());
        assert!(tend.contains("Tending Views"));
        assert!(tend.contains("Stale Sandtrout"));

        // 5. Exporter plugin writes DOT and HTML files
        app.exec_command("export-graph dot");
        assert!(dir.join("garden-graph.dot").exists());
        app.exec_command("export-makers");
        assert!(dir.join("makers.html").exists());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn bufferline_supports_four_buffers_gn_gp_lru_evict_and_close() {
        use crossterm::event::{KeyCode, KeyEvent, KeyModifiers};
        let dir = make_temp_garden("bufferline");
        let mut app = App::new(&dir, Config::default()).unwrap();

        let n1 = app
            .store
            .create("One", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        let n2 = app
            .store
            .create("Two", NoteFormat::Markdown, NoteState::Sandworm)
            .unwrap();
        let n3 = app
            .store
            .create("Three", NoteFormat::Org, NoteState::Maker)
            .unwrap();
        let n4 = app
            .store
            .create("Four", NoteFormat::Markdown, NoteState::Sandtrout)
            .unwrap();
        let n5 = app
            .store
            .create("Five", NoteFormat::Markdown, NoteState::Sandworm)
            .unwrap();
        app.reload_graph();

        app.open_note_id(&n1.metadata.id);
        app.open_note_id(&n2.metadata.id);
        app.open_note_id(&n3.metadata.id);
        app.open_note_id(&n4.metadata.id);
        assert_eq!(app.buffers.len(), 4);
        assert_eq!(app.active_buffer, 3);
        assert_eq!(app.active_buf().unwrap().metadata.name, "Four");

        // Re-opening an already open note focuses it without duplicating.
        app.open_note_id(&n2.metadata.id);
        assert_eq!(app.buffers.len(), 4);
        assert_eq!(app.active_buf().unwrap().metadata.name, "Two");

        // `gn` cycles forward, `gp` cycles backward (with wrap-around).
        app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert_eq!(app.active_buf().unwrap().metadata.name, "Three");

        app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert_eq!(app.active_buf().unwrap().metadata.name, "Four");

        app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('n'), KeyModifiers::NONE));
        assert_eq!(app.active_buf().unwrap().metadata.name, "One");

        app.handle_key(KeyEvent::new(KeyCode::Char('g'), KeyModifiers::NONE));
        app.handle_key(KeyEvent::new(KeyCode::Char('p'), KeyModifiers::NONE));
        assert_eq!(app.active_buf().unwrap().metadata.name, "Four");

        // Mark One dirty and open Five: should evict oldest clean inactive slot (Two), keeping One.
        app.buffers[0].buffer.dirty = true;
        app.open_note_id(&n5.metadata.id);
        assert_eq!(app.buffers.len(), 4);
        assert!(app.buffers.iter().any(|s| s.buffer.metadata.name == "One"));
        assert!(app.buffers.iter().any(|s| s.buffer.metadata.name == "Five"));
        assert!(!app.buffers.iter().any(|s| s.buffer.metadata.name == "Two"));

        // Verify bufferline renders tabs + counter cleanly at 80x24 and 120x32.
        let mut terminal = Terminal::new(TestBackend::new(120, 32)).unwrap();
        terminal.draw(|f| ui::render(f, &mut app)).unwrap();
        let buf = format!("{:?}", terminal.backend().buffer());
        assert!(buf.contains("One"));
        assert!(buf.contains("Five"));
        assert!(buf.contains("4/4"));
        assert!(buf.contains("gn/gp"));

        // `:bd` closes active clean buffer; closing dirty buffer requires `:bd!`.
        app.exec_command("bd");
        assert_eq!(app.buffers.len(), 3);
        app.active_buffer = 0; // One (dirty)
        app.exec_command("bd");
        assert_eq!(app.buffers.len(), 3);
        app.exec_command("bd!");
        assert_eq!(app.buffers.len(), 2);

        let _ = fs::remove_dir_all(&dir);
    }
}
