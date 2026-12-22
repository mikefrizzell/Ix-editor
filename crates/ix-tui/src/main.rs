mod app;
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
use std::time::Duration;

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

    while !app.should_quit {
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
}
