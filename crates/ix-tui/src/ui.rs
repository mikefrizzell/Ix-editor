use crate::app::{App, HomeSection, MetaField, Overlay, TendTab, View};
use crate::highlight::{Palette, style_line};
use ix_core::{Mode, NoteState};
use ratatui::Frame;
use ratatui::layout::{Alignment, Constraint, Direction, Layout, Rect};
use ratatui::style::{Color, Modifier, Style};
use ratatui::text::{Line, Span};
use ratatui::widgets::{Block, Borders, Clear, List, ListItem, Paragraph, Wrap};

pub fn render(frame: &mut Frame, app: &mut App) {
    let area = frame.area();
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Min(1), Constraint::Length(1)])
        .split(area);

    match app.view {
        View::Homescreen => render_homescreen(frame, app, chunks[0]),
        View::Editor => render_editor(frame, app, chunks[0]),
        View::Tending => render_tending_view(frame, app, chunks[0]),
    }

    render_statusline(frame, app, chunks[1]);

    if app.overlay == Overlay::None
        && app.view == View::Editor
        && app.mode == Mode::Insert
        && app.link_complete.is_some()
    {
        render_link_completion(frame, app, chunks[0]);
    }

    match app.overlay {
        Overlay::None => {}
        Overlay::LeaderMenu => render_leader_menu(frame, area),
        Overlay::CommandPrompt => render_prompt(frame, area, ":", &app.input),
        Overlay::SearchPrompt => render_prompt(frame, area, "/", &app.input),
        Overlay::NewNotePrompt => render_prompt(frame, area, "New note (.md/.org): ", &app.input),
        Overlay::Finder => render_finder(frame, app, area),
        Overlay::Plugins => render_plugins_modal(frame, app, area),
        Overlay::MetadataEditor => render_metadata_editor(frame, app, area),
    }
}

fn state_color(state: NoteState) -> Color {
    match state {
        NoteState::Sandtrout => Palette::SAND,
        NoteState::Sandworm => Palette::TERRACOTTA,
        NoteState::Maker => Palette::SPICE_BLUE,
    }
}

pub struct PlanetArt {
    pub lines: [&'static str; 3],
    pub color: Color,
    pub ring_color: Color,
}

/// Small 3-line planets rendered beside the `Ix` ASCII banner on the homescreen.
pub const PLANETS: [PlanetArt; 5] = [
    // Ringed desert world (Arrakis-style)
    PlanetArt {
        lines: ["  ╭───╮  ", "──┤▒▓▒├──", "  ╰───╯  "],
        color: Palette::SAND,
        ring_color: Palette::TERRACOTTA,
    },
    // Cratered moon
    PlanetArt {
        lines: ["  ╭───╮  ", "  │° ∘│  ", "  ╰─∘─╯  "],
        color: Palette::MUTED,
        ring_color: Palette::SAND,
    },
    // Banded spice giant
    PlanetArt {
        lines: ["  ╭───╮  ", "  │═══│  ", "  ╰───╯  "],
        color: Palette::TERRACOTTA,
        ring_color: Palette::SAND,
    },
    // Ocean world (Caladan-style)
    PlanetArt {
        lines: ["  ╭───╮  ", "  │≈~≈│  ", "  ╰───╯  "],
        color: Palette::SPICE_BLUE,
        ring_color: Palette::CHECKBOX,
    },
    // Tilted ring planet
    PlanetArt {
        lines: ["  ╭─╮ ╱  ", " ╱│▓│╱   ", "  ╰─╯    "],
        color: Palette::SPICE_BLUE,
        ring_color: Palette::SAND,
    },
];

pub fn random_planet_index() -> usize {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos() as u64);
    let seed = nanos ^ (std::process::id() as u64).rotate_left(17);
    // SplitMix64 finalizer for an even pick across PLANETS without extra dependencies.
    let mut z = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z as usize) % PLANETS.len()
}

const IX_LOGO: [&str; 3] = ["▀█▀    ", " █  ▀▄▀", "▄█▄ ▄▀▄"];

fn render_homescreen(frame: &mut Frame, app: &App, area: Rect) {
    let outer = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(7),
            Constraint::Min(6),
            Constraint::Length(1),
        ])
        .split(area);

    let counts = app.graph.counts_by_state();
    let planet = &PLANETS[app.planet_index % PLANETS.len()];
    let root_display = app.store.root().display().to_string();

    let header_lines = vec![
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                IX_LOGO[0],
                Style::default()
                    .fg(Palette::SAND)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(planet.lines[0], Style::default().fg(planet.ring_color)),
        ]),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                IX_LOGO[1],
                Style::default()
                    .fg(Palette::SAND)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(planet.lines[1], Style::default().fg(planet.color)),
            Span::styled(
                "   Digital Garden",
                Style::default().add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                IX_LOGO[2],
                Style::default()
                    .fg(Palette::TERRACOTTA)
                    .add_modifier(Modifier::BOLD),
            ),
            Span::raw("  "),
            Span::styled(planet.lines[2], Style::default().fg(planet.ring_color)),
            Span::styled(
                format!("   {root_display}"),
                Style::default().fg(Palette::MUTED),
            ),
        ]),
        Line::from(""),
        Line::from(vec![
            Span::raw("  "),
            Span::styled(
                format!(
                    "{} Sandtrout: {}  ",
                    NoteState::Sandtrout.glyph(),
                    counts.sandtrout
                ),
                Style::default().fg(Palette::SAND),
            ),
            Span::styled(
                format!(
                    "{} Sandworm: {}  ",
                    NoteState::Sandworm.glyph(),
                    counts.sandworm
                ),
                Style::default().fg(Palette::TERRACOTTA),
            ),
            Span::styled(
                format!("{} Maker: {}  ", NoteState::Maker.glyph(), counts.maker),
                Style::default().fg(Palette::SPICE_BLUE),
            ),
            Span::styled(
                format!(
                    "│  {} notes  {} links",
                    counts.total(),
                    app.graph.total_edges()
                ),
                Style::default().fg(Palette::MUTED),
            ),
        ]),
    ];

    let header = Paragraph::new(header_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::MUTED)),
    );
    frame.render_widget(header, outer[0]);

    let body_cols = if outer[1].width >= 96 {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([
                Constraint::Percentage(34),
                Constraint::Percentage(33),
                Constraint::Percentage(33),
            ])
            .split(outer[1])
    } else {
        Layout::default()
            .direction(Direction::Vertical)
            .constraints([
                Constraint::Percentage(34),
                Constraint::Percentage(33),
                Constraint::Percentage(33),
            ])
            .split(outer[1])
    };

    // Promotion suggestions (Sandworm -> Maker)
    let promo_data = app.graph.promotion_suggestions();
    let promo_items: Vec<ListItem> = if promo_data.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            format!(
                "No Sandworm notes with ≥{} links yet",
                app.graph.maker_link_threshold
            ),
            Style::default().fg(Palette::MUTED),
        )))]
    } else {
        promo_data
            .iter()
            .enumerate()
            .map(|(idx, (s, links))| {
                let selected =
                    app.home_section == HomeSection::Promotions && idx == app.home_selected;
                let style = if selected {
                    Style::default()
                        .bg(Palette::SELECTION_BG)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled("◐ ", Style::default().fg(Palette::TERRACOTTA)),
                    Span::styled(s.metadata.name.clone(), style),
                    Span::styled(
                        format!("  ({links} links → ●)"),
                        Style::default().fg(Palette::SPICE_BLUE),
                    ),
                ]))
            })
            .collect()
    };
    render_home_panel(
        frame,
        body_cols[0],
        " Promotion Suggestions ",
        promo_items,
        app.home_section == HomeSection::Promotions,
    );

    // Orphaned notes (0 links)
    let orphans = app.graph.orphans();
    let orphan_items: Vec<ListItem> = if orphans.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            "No orphaned notes — garden is connected",
            Style::default().fg(Palette::CHECKBOX),
        )))]
    } else {
        orphans
            .iter()
            .enumerate()
            .map(|(idx, s)| {
                let selected = app.home_section == HomeSection::Orphans && idx == app.home_selected;
                let style = if selected {
                    Style::default()
                        .bg(Palette::SELECTION_BG)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{} ", s.metadata.state.glyph()),
                        Style::default().fg(state_color(s.metadata.state)),
                    ),
                    Span::styled(s.metadata.name.clone(), style),
                ]))
            })
            .collect()
    };
    render_home_panel(
        frame,
        body_cols[1],
        " Orphaned Notes ",
        orphan_items,
        app.home_section == HomeSection::Orphans,
    );

    // Recent notes
    let recent = app.graph.recent(12);
    let recent_items: Vec<ListItem> = if recent.is_empty() {
        vec![ListItem::new(Line::from(Span::styled(
            "Press 'n' to plant your first Sandtrout note",
            Style::default().fg(Palette::SAND),
        )))]
    } else {
        recent
            .iter()
            .enumerate()
            .map(|(idx, s)| {
                let selected = app.home_section == HomeSection::Recent && idx == app.home_selected;
                let style = if selected {
                    Style::default()
                        .bg(Palette::SELECTION_BG)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{} ", s.metadata.state.glyph()),
                        Style::default().fg(state_color(s.metadata.state)),
                    ),
                    Span::styled(s.metadata.name.clone(), style),
                    Span::styled(
                        format!("  [{}]", s.format.short_label()),
                        Style::default().fg(Palette::MUTED),
                    ),
                ]))
            })
            .collect()
    };
    render_home_panel(
        frame,
        body_cols[2],
        " Recent Notes ",
        recent_items,
        app.home_section == HomeSection::Recent,
    );

    let hints = Paragraph::new(
        "  n: new  f: find  t: tend  Tab: section  j/k: move  Enter: open  P: promote  p: plugins  <Space>: menu  q: quit",
    )
    .style(Style::default().fg(Palette::MUTED));
    frame.render_widget(hints, outer[2]);
}

fn render_home_panel(
    frame: &mut Frame,
    area: Rect,
    title: &str,
    items: Vec<ListItem>,
    focused: bool,
) {
    let border_style = if focused {
        Style::default().fg(Palette::SPICE_BLUE)
    } else {
        Style::default().fg(Palette::MUTED)
    };
    let list = List::new(items).block(
        Block::default()
            .title(title)
            .borders(Borders::ALL)
            .border_style(border_style),
    );
    frame.render_widget(list, area);
}

fn render_editor(frame: &mut Frame, app: &mut App, area: Rect) {
    let body_area = if !app.buffers.is_empty() && area.height >= 4 {
        let rows = Layout::default()
            .direction(Direction::Vertical)
            .constraints([Constraint::Length(1), Constraint::Min(3)])
            .split(area);
        render_bufferline(frame, app, rows[0]);
        rows[1]
    } else {
        area
    };

    let show_inspector = app.show_inspector && body_area.width >= 96;
    let cols = if show_inspector {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(40), Constraint::Length(32)])
            .split(body_area)
    } else {
        Layout::default()
            .direction(Direction::Horizontal)
            .constraints([Constraint::Min(10)])
            .split(body_area)
    };

    let editor_area = cols[0];
    let inner_height = editor_area.height.saturating_sub(2) as usize;
    app.ensure_cursor_visible(inner_height);

    let Some(slot) = app.buffers.get(app.active_buffer) else {
        let empty = Paragraph::new("No note open. Press <Space>f to find or <Space>n to create.")
            .alignment(Alignment::Center)
            .block(Block::default().borders(Borders::ALL));
        frame.render_widget(empty, editor_area);
        return;
    };
    let buf = &slot.buffer;

    let state = buf.metadata.state;
    let dirty_mark = if buf.dirty { " ●" } else { "" };
    let title = format!(
        " {} {} [{}]{dirty_mark} ",
        state.glyph(),
        buf.metadata.name,
        buf.format.short_label(),
    );

    let block = Block::default()
        .title(Span::styled(title, Style::default().fg(state_color(state))))
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Palette::MUTED));
    let inner = block.inner(editor_area);
    frame.render_widget(block, editor_area);

    let gutter_w = if app.config.show_line_numbers {
        let digits = buf.rope.len_lines().max(1).to_string().len().max(2);
        (digits + 1) as u16
    } else {
        0
    };
    app.last_editor_text_width = inner.width.saturating_sub(gutter_w) as usize;
    let scroll_line = slot.scroll_line;

    let total_lines = buf.rope.len_lines().max(1);
    let sel = buf.selection.clamped(buf.len_chars());
    let (sel_start, sel_end) = sel.range();
    let head = sel.head;

    let mut lines = Vec::with_capacity(inner.height as usize);
    let end_line = (scroll_line + inner.height as usize).min(total_lines);

    for line_idx in scroll_line..end_line {
        let line_start = buf.rope.line_to_char(line_idx);
        let raw = buf.rope.line(line_idx).to_string();
        let text = raw.trim_end_matches(['\n', '\r']);
        let text_len = text.chars().count();
        let line_end = line_start + text_len;

        let local_sel = if !sel.is_empty() && sel_end > line_start && sel_start < line_end {
            Some((
                sel_start.saturating_sub(line_start),
                (sel_end - line_start).min(text_len),
            ))
        } else {
            None
        };

        let cursor_col =
            if head >= line_start && head <= line_end && buf.rope.char_to_line(head) == line_idx {
                Some(head - line_start)
            } else {
                None
            };

        let mut spans = Vec::new();
        if gutter_w > 0 {
            let num_style = if cursor_col.is_some() {
                Style::default().fg(Palette::SAND)
            } else {
                Style::default().fg(Palette::MUTED)
            };
            spans.push(Span::styled(
                format!("{:>width$} ", line_idx + 1, width = gutter_w as usize - 1),
                num_style,
            ));
        }
        spans.extend(style_line(text, buf.format, local_sel, cursor_col));
        lines.push(Line::from(spans));
    }

    let mut paragraph = Paragraph::new(lines);
    if app.config.soft_wrap {
        paragraph = paragraph.wrap(Wrap { trim: false });
    }
    frame.render_widget(paragraph, inner);

    if show_inspector {
        render_inspector(frame, app, cols[1]);
    }
}

fn render_inspector(frame: &mut Frame, app: &App, area: Rect) {
    let Some(buf) = app.active_buf() else {
        return;
    };
    let meta = &buf.metadata;
    let id = &meta.id;
    let outgoing = app.graph.outgoing(id);
    let backlinks = app.graph.backlinks(id);
    let mentions = app.graph.unlinked_mentions(id);

    let mut lines = vec![
        Line::from(vec![
            Span::styled("State: ", Style::default().fg(Palette::MUTED)),
            Span::styled(
                format!("{} {}", meta.state.glyph(), meta.state.display_name()),
                Style::default()
                    .fg(state_color(meta.state))
                    .add_modifier(Modifier::BOLD),
            ),
        ]),
        Line::from(vec![
            Span::styled("Date:  ", Style::default().fg(Palette::MUTED)),
            Span::raw(meta.formatted_date()),
        ]),
        Line::from(vec![
            Span::styled("ID:    ", Style::default().fg(Palette::MUTED)),
            Span::styled(meta.id.as_str(), Style::default().fg(Palette::MUTED)),
        ]),
        Line::from(""),
        Line::from(Span::styled(
            "Projects",
            Style::default()
                .fg(Palette::HEADING)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(if meta.projects.is_empty() {
            Span::styled("  (none)", Style::default().fg(Palette::MUTED))
        } else {
            Span::raw(format!("  {}", meta.projects.join(", ")))
        }),
        Line::from(""),
        Line::from(Span::styled(
            "Tags",
            Style::default()
                .fg(Palette::TAG)
                .add_modifier(Modifier::BOLD),
        )),
        Line::from(if meta.tags.is_empty() {
            Span::styled("  (none)", Style::default().fg(Palette::MUTED))
        } else {
            Span::styled(
                format!(
                    "  {}",
                    meta.tags
                        .iter()
                        .map(|t| format!("#{t}"))
                        .collect::<Vec<_>>()
                        .join(" ")
                ),
                Style::default().fg(Palette::TAG),
            )
        }),
        Line::from(""),
        Line::from(Span::styled(
            format!("Outgoing ({})", outgoing.len()),
            Style::default()
                .fg(Palette::SPICE_BLUE)
                .add_modifier(Modifier::BOLD),
        )),
    ];

    if outgoing.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (none)",
            Style::default().fg(Palette::MUTED),
        )));
    } else {
        for target_id in outgoing.iter().take(6) {
            let name = app
                .graph
                .get(target_id)
                .map(|s| s.metadata.name.as_str())
                .unwrap_or(target_id.as_str());
            lines.push(Line::from(format!("  ↗ {name}")));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("Backlinks ({})", backlinks.len()),
        Style::default()
            .fg(Palette::CHECKBOX)
            .add_modifier(Modifier::BOLD),
    )));
    if backlinks.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (none)",
            Style::default().fg(Palette::MUTED),
        )));
    } else {
        for src_id in backlinks.iter().take(6) {
            let name = app
                .graph
                .get(src_id)
                .map(|s| s.metadata.name.as_str())
                .unwrap_or(src_id.as_str());
            lines.push(Line::from(format!("  ↙ {name}")));
        }
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        format!("Mentions ({})", mentions.len()),
        Style::default()
            .fg(Palette::WARN)
            .add_modifier(Modifier::BOLD),
    )));
    if mentions.is_empty() {
        lines.push(Line::from(Span::styled(
            "  (none)",
            Style::default().fg(Palette::MUTED),
        )));
    } else {
        for src_id in mentions.iter().take(5) {
            let name = app
                .graph
                .get(src_id)
                .map(|s| s.metadata.name.as_str())
                .unwrap_or(src_id.as_str());
            lines.push(Line::from(format!("  ? {name}")));
        }
    }

    let total_links = app.graph.connection_count(id);
    if meta.state == NoteState::Sandworm && total_links >= app.graph.maker_link_threshold {
        lines.push(Line::from(""));
        lines.push(Line::from(Span::styled(
            "★ Ready for Maker",
            Style::default()
                .fg(Palette::SPICE_BLUE)
                .add_modifier(Modifier::BOLD),
        )));
        lines.push(Line::from(Span::styled(
            "  Use :state maker",
            Style::default().fg(Palette::MUTED),
        )));
    }

    lines.push(Line::from(""));
    lines.push(Line::from(Span::styled(
        "<Space>e to edit metadata",
        Style::default().fg(Palette::MUTED),
    )));

    let widget = Paragraph::new(lines).wrap(Wrap { trim: true }).block(
        Block::default()
            .title(" Inspector ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::MUTED)),
    );
    frame.render_widget(widget, area);
}

fn render_statusline(frame: &mut Frame, app: &App, area: Rect) {
    let mode_bg = match app.mode {
        Mode::Normal => Palette::NORMAL_BG,
        Mode::Insert => Palette::INSERT_BG,
        Mode::Select => Palette::SELECT_BG,
    };

    let mut spans = vec![Span::styled(
        format!(" {} ", app.mode.label()),
        Style::default()
            .fg(Palette::CURSOR_FG)
            .bg(mode_bg)
            .add_modifier(Modifier::BOLD),
    )];

    if let Some(msg) = &app.status_message {
        spans.push(Span::styled(
            format!(" {msg}"),
            Style::default().fg(Palette::WARN),
        ));
    } else if let Some(buf) = app.active_buf() {
        let dirty = if buf.dirty { " ●" } else { "" };
        let (line, col) = buf.cursor_line_col();
        let out_n = app.graph.outgoing(&buf.metadata.id).len();
        let in_n = app.graph.backlinks(&buf.metadata.id).len();
        spans.push(Span::raw(format!(" {}{} ", buf.metadata.name, dirty)));
        spans.push(Span::styled(
            format!(
                "{} {}  ",
                buf.metadata.state.glyph(),
                buf.metadata.state.display_name()
            ),
            Style::default().fg(state_color(buf.metadata.state)),
        ));
        spans.push(Span::styled(
            format!("↗{out_n} ↙{in_n}  {line}:{col} "),
            Style::default().fg(Palette::MUTED),
        ));
    } else {
        spans.push(Span::styled(
            " Homescreen ",
            Style::default().fg(Palette::MUTED),
        ));
    }

    let plugin_segs = app.plugins.status_segments();
    if !plugin_segs.is_empty() {
        spans.push(Span::styled(
            format!(" │ {}", plugin_segs.join(" │ ")),
            Style::default().fg(Palette::SAND),
        ));
    }

    let bar = Paragraph::new(Line::from(spans)).style(Style::default().bg(Palette::BAR_BG));
    frame.render_widget(bar, area);
}

fn render_prompt(frame: &mut Frame, area: Rect, prefix: &str, input: &str) {
    let rect = Rect::new(
        area.x,
        area.y + area.height.saturating_sub(1),
        area.width,
        1,
    );
    frame.render_widget(Clear, rect);
    let line = Line::from(vec![
        Span::styled(
            prefix,
            Style::default()
                .fg(Palette::SAND)
                .add_modifier(Modifier::BOLD),
        ),
        Span::raw(input),
        Span::styled(" ", Style::default().bg(Palette::CURSOR_BG)),
    ]);
    let widget = Paragraph::new(line).style(Style::default().bg(Palette::BAR_BG));
    frame.render_widget(widget, rect);
}

fn render_leader_menu(frame: &mut Frame, area: Rect) {
    let width = 34.min(area.width.saturating_sub(4));
    let height = 12.min(area.height.saturating_sub(2));
    let rect = Rect::new(
        area.right().saturating_sub(width + 1),
        area.bottom().saturating_sub(height + 2),
        width,
        height,
    );
    frame.render_widget(Clear, rect);
    let items = vec![
        "f / s  Find & filter notes",
        "n      New Sandtrout note",
        "h      Homescreen",
        "t      Tending / filter views",
        "i      Toggle inspector",
        "e      Edit metadata",
        "m      Cycle note state",
        "w      Save current note",
        "p      Plugins list",
        "q      Quit",
    ]
    .into_iter()
    .map(ListItem::new)
    .collect::<Vec<_>>();
    let widget = List::new(items).block(
        Block::default()
            .title(" <Space> ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::SAND)),
    );
    frame.render_widget(widget, rect);
}

fn render_finder(frame: &mut Frame, app: &App, area: Rect) {
    let rect = centered_rect(72, 65, area);
    frame.render_widget(Clear, rect);
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([Constraint::Length(3), Constraint::Min(3)])
        .split(rect);

    let input_box = Paragraph::new(app.input.as_str()).block(
        Block::default()
            .title(" Find Notes (filter: state:maker #tag @project) ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::SPICE_BLUE)),
    );
    frame.render_widget(input_box, chunks[0]);

    let items: Vec<ListItem> = app
        .finder_items
        .iter()
        .enumerate()
        .map(|(idx, item)| {
            let style = if idx == app.finder_selected {
                Style::default()
                    .bg(Palette::SELECTION_BG)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default()
            };
            let mut meta_parts = vec![format!("[{}]", item.format.short_label())];
            for p in &item.projects {
                meta_parts.push(format!("@{p}"));
            }
            for t in &item.tags {
                meta_parts.push(format!("#{t}"));
            }
            meta_parts.push(format!("({} links)", item.links));
            ListItem::new(Line::from(vec![
                Span::styled(
                    format!("{} ", item.state.glyph()),
                    Style::default().fg(state_color(item.state)),
                ),
                Span::styled(item.name.clone(), style),
                Span::styled(
                    format!("  {}", meta_parts.join(" ")),
                    Style::default().fg(Palette::MUTED),
                ),
            ]))
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .title(format!(" {} matches ", app.finder_items.len()))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::MUTED)),
    );
    frame.render_widget(list, chunks[1]);
}

fn render_plugins_modal(frame: &mut Frame, app: &App, area: Rect) {
    let rect = centered_rect(64, 45, area);
    frame.render_widget(Clear, rect);
    let manifests = app.plugins.manifests();
    let items: Vec<ListItem> = if manifests.is_empty() {
        vec![ListItem::new("No plugins loaded.")]
    } else {
        manifests
            .iter()
            .map(|m| {
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{} v{}  ", m.name, m.version),
                        Style::default()
                            .fg(Palette::SAND)
                            .add_modifier(Modifier::BOLD),
                    ),
                    Span::styled(m.description.clone(), Style::default().fg(Palette::MUTED)),
                ]))
            })
            .collect()
    };
    let list = List::new(items).block(
        Block::default()
            .title(" Loaded Plugins (Esc/Enter to close) ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::SAND)),
    );
    frame.render_widget(list, rect);
}

fn render_metadata_editor(frame: &mut Frame, app: &App, area: Rect) {
    let rect = centered_rect(68, 52, area);
    frame.render_widget(Clear, rect);

    let Some(buf) = app.active_buf() else {
        return;
    };
    let meta = &buf.metadata;

    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(7),
            Constraint::Length(1),
        ])
        .split(rect);

    let header = Paragraph::new(Line::from(vec![
        Span::styled("ID: ", Style::default().fg(Palette::MUTED)),
        Span::raw(meta.id.as_str()),
        Span::styled("   Date: ", Style::default().fg(Palette::MUTED)),
        Span::raw(meta.formatted_date()),
        Span::styled(
            format!("   [{}]", buf.format.short_label()),
            Style::default().fg(Palette::MUTED),
        ),
    ]))
    .block(
        Block::default()
            .title(" Edit Metadata ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::SAND)),
    );
    frame.render_widget(header, chunks[0]);

    let items: Vec<ListItem> = MetaField::ALL
        .iter()
        .map(|&field| {
            let selected = app.meta_field == field;
            let editing_this = selected && app.meta_editing;
            let value_text = if editing_this {
                app.input.clone()
            } else {
                let raw = app.current_meta_field_text(field);
                if raw.is_empty() {
                    "(none)".to_string()
                } else {
                    raw
                }
            };
            let label_style = if selected {
                Style::default()
                    .fg(Palette::SAND)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Palette::MUTED)
            };
            let val_style = if field == MetaField::State && !editing_this {
                Style::default()
                    .fg(state_color(meta.state))
                    .add_modifier(Modifier::BOLD)
            } else if selected {
                Style::default().bg(Palette::SELECTION_BG)
            } else {
                Style::default()
            };
            let mut spans = vec![
                Span::styled(format!("{:<10}", field.label()), label_style),
                Span::styled(value_text, val_style),
            ];
            if editing_this {
                spans.push(Span::styled(" ", Style::default().bg(Palette::CURSOR_BG)));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::LEFT | Borders::RIGHT | Borders::BOTTOM)
            .border_style(Style::default().fg(Palette::MUTED)),
    );
    frame.render_widget(list, chunks[1]);

    let hint_text = if app.meta_editing {
        " Enter: apply & save  Esc: cancel"
    } else {
        " j/k: field  Enter/i: edit  h/l: cycle state  s: save  Esc: close"
    };
    let hint = Paragraph::new(hint_text).style(Style::default().fg(Palette::MUTED));
    frame.render_widget(hint, chunks[2]);
}

fn render_tending_view(frame: &mut Frame, app: &App, area: Rect) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(area);

    let tab_spans: Vec<Span> = TendTab::ALL
        .iter()
        .flat_map(|&tab| {
            let active = app.tend_tab == tab;
            let style = if active {
                Style::default()
                    .fg(Palette::CURSOR_FG)
                    .bg(Palette::SPICE_BLUE)
                    .add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(Palette::MUTED)
            };
            vec![
                Span::styled(format!(" {} ", tab.label()), style),
                Span::raw(" "),
            ]
        })
        .collect();
    let tabs = Paragraph::new(Line::from(tab_spans)).block(
        Block::default()
            .title(" Tending Views ")
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::SPICE_BLUE)),
    );
    frame.render_widget(tabs, chunks[0]);

    let items: Vec<ListItem> = match app.tend_tab {
        TendTab::Stale => {
            let stale = app
                .graph
                .stale_sandtrout(app.stale_days_threshold, ix_core::now_timestamp());
            if stale.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    format!(
                        "No Sandtrout notes older than {} day(s)",
                        app.stale_days_threshold
                    ),
                    Style::default().fg(Palette::MUTED),
                )))]
            } else {
                stale
                    .iter()
                    .enumerate()
                    .map(|(idx, (s, days))| {
                        let st = if idx == app.tend_selected {
                            Style::default()
                                .bg(Palette::SELECTION_BG)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled("◌ ", Style::default().fg(Palette::SAND)),
                            Span::styled(s.metadata.name.clone(), st),
                            Span::styled(
                                format!("  ({days}d untouched)"),
                                Style::default().fg(Palette::MUTED),
                            ),
                        ]))
                    })
                    .collect()
            }
        }
        TendTab::Orphans => {
            let orphans = app.graph.orphans();
            if orphans.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    "No orphaned notes — everything is linked",
                    Style::default().fg(Palette::CHECKBOX),
                )))]
            } else {
                orphans
                    .iter()
                    .enumerate()
                    .map(|(idx, s)| {
                        let st = if idx == app.tend_selected {
                            Style::default()
                                .bg(Palette::SELECTION_BG)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled(
                                format!("{} ", s.metadata.state.glyph()),
                                Style::default().fg(state_color(s.metadata.state)),
                            ),
                            Span::styled(s.metadata.name.clone(), st),
                        ]))
                    })
                    .collect()
            }
        }
        TendTab::Promotions => {
            let promos = app.graph.promotion_suggestions();
            if promos.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    format!(
                        "No Sandworm notes with ≥{} links yet",
                        app.graph.maker_link_threshold
                    ),
                    Style::default().fg(Palette::MUTED),
                )))]
            } else {
                promos
                    .iter()
                    .enumerate()
                    .map(|(idx, (s, count))| {
                        let st = if idx == app.tend_selected {
                            Style::default()
                                .bg(Palette::SELECTION_BG)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled("◐ ", Style::default().fg(Palette::TERRACOTTA)),
                            Span::styled(s.metadata.name.clone(), st),
                            Span::styled(
                                format!("  ({count} links → Maker)"),
                                Style::default().fg(Palette::SPICE_BLUE),
                            ),
                        ]))
                    })
                    .collect()
            }
        }
        TendTab::Tags => {
            let tags = app.graph.all_tags();
            if tags.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    "No tags yet — add one with :tag or <Space>e",
                    Style::default().fg(Palette::MUTED),
                )))]
            } else {
                tags.iter()
                    .enumerate()
                    .map(|(idx, (tag, count))| {
                        let st = if idx == app.tend_selected {
                            Style::default()
                                .bg(Palette::SELECTION_BG)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled(format!("#{tag}"), st.fg(Palette::TAG)),
                            Span::styled(
                                format!("  ({count} note(s))"),
                                Style::default().fg(Palette::MUTED),
                            ),
                        ]))
                    })
                    .collect()
            }
        }
        TendTab::Projects => {
            let projs = app.graph.all_projects();
            if projs.is_empty() {
                vec![ListItem::new(Line::from(Span::styled(
                    "No projects yet — add one with :project or <Space>e",
                    Style::default().fg(Palette::MUTED),
                )))]
            } else {
                projs
                    .iter()
                    .enumerate()
                    .map(|(idx, (proj, count))| {
                        let st = if idx == app.tend_selected {
                            Style::default()
                                .bg(Palette::SELECTION_BG)
                                .add_modifier(Modifier::BOLD)
                        } else {
                            Style::default()
                        };
                        ListItem::new(Line::from(vec![
                            Span::styled(format!("@{proj}"), st.fg(Palette::HEADING)),
                            Span::styled(
                                format!("  ({count} note(s))"),
                                Style::default().fg(Palette::MUTED),
                            ),
                        ]))
                    })
                    .collect()
            }
        }
    };

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::MUTED)),
    );
    frame.render_widget(list, chunks[1]);

    let hint = Paragraph::new(
        "  Tab/h/l: switch view  j/k: move  Enter: open note or filter  Esc/q: back",
    )
    .style(Style::default().fg(Palette::MUTED));
    frame.render_widget(hint, chunks[2]);
}

fn render_link_completion(frame: &mut Frame, app: &App, editor_area: Rect) {
    let Some(lc) = app.link_complete.as_ref() else {
        return;
    };
    let width = 42.min(editor_area.width.saturating_sub(4));
    let height = (lc.items.len().max(1) + 2).min(10) as u16;
    let rect = Rect::new(
        editor_area.x + 2,
        editor_area.bottom().saturating_sub(height + 1),
        width,
        height,
    );
    frame.render_widget(Clear, rect);

    let items: Vec<ListItem> = if lc.items.is_empty() {
        vec![ListItem::new(Span::styled(
            "No matching notes",
            Style::default().fg(Palette::MUTED),
        ))]
    } else {
        lc.items
            .iter()
            .enumerate()
            .map(|(idx, c)| {
                let st = if idx == lc.selected {
                    Style::default()
                        .bg(Palette::SELECTION_BG)
                        .add_modifier(Modifier::BOLD)
                } else {
                    Style::default()
                };
                ListItem::new(Line::from(vec![
                    Span::styled(
                        format!("{} ", c.state.glyph()),
                        Style::default().fg(state_color(c.state)),
                    ),
                    Span::styled(c.name.clone(), st),
                ]))
            })
            .collect()
    };

    let list = List::new(items).block(
        Block::default()
            .title(format!(" Link [[{} ", lc.query))
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Palette::SPICE_BLUE)),
    );
    frame.render_widget(list, rect);
}

fn render_bufferline(frame: &mut Frame, app: &App, area: Rect) {
    let count = app.buffers.len();
    let max_b = app.max_buffers();
    let hint_text = format!(" {count}/{max_b}  gn/gp ");
    let hint_width = if area.width >= 60 {
        hint_text.chars().count() as u16
    } else {
        0
    };
    let tabs_width = area.width.saturating_sub(hint_width) as usize;
    let sep_budget = count.saturating_sub(1);
    let per_tab_max = tabs_width
        .saturating_sub(sep_budget)
        .checked_div(count)
        .unwrap_or(12)
        .max(8);
    let max_title_chars = per_tab_max.saturating_sub(6).max(4);

    let mut spans: Vec<Span<'static>> = Vec::new();
    for (idx, slot) in app.buffers.iter().enumerate() {
        if idx > 0 {
            spans.push(Span::styled("│", Style::default().fg(Palette::MUTED)));
        }
        let active = idx == app.active_buffer;
        let state = slot.buffer.metadata.state;
        let name = truncate_chars(&slot.buffer.metadata.name, max_title_chars);
        let tab_bg = if active {
            Palette::SELECTION_BG
        } else {
            Palette::BAR_BG
        };
        let name_style = if active {
            Style::default()
                .fg(Palette::SAND)
                .bg(tab_bg)
                .add_modifier(Modifier::BOLD)
        } else {
            Style::default().fg(Palette::MUTED).bg(tab_bg)
        };
        let glyph_style = Style::default().fg(state_color(state)).bg(tab_bg);

        spans.push(Span::styled(" ", Style::default().bg(tab_bg)));
        spans.push(Span::styled(format!("{} ", state.glyph()), glyph_style));
        spans.push(Span::styled(name, name_style));
        if slot.buffer.dirty {
            spans.push(Span::styled(
                " ●",
                Style::default()
                    .fg(Palette::WARN)
                    .bg(tab_bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        if slot.external_conflict {
            spans.push(Span::styled(
                " !",
                Style::default()
                    .fg(Palette::TERRACOTTA)
                    .bg(tab_bg)
                    .add_modifier(Modifier::BOLD),
            ));
        }
        spans.push(Span::styled(" ", Style::default().bg(tab_bg)));
    }

    let used: usize = spans.iter().map(|s| s.content.chars().count()).sum();
    if hint_width > 0 {
        let target_used = area.width.saturating_sub(hint_width) as usize;
        if target_used > used {
            spans.push(Span::styled(
                " ".repeat(target_used - used),
                Style::default().bg(Palette::BAR_BG),
            ));
        }
        spans.push(Span::styled(
            hint_text,
            Style::default().fg(Palette::MUTED).bg(Palette::BAR_BG),
        ));
    }

    let bar = Paragraph::new(Line::from(spans)).style(Style::default().bg(Palette::BAR_BG));
    frame.render_widget(bar, area);
}

fn truncate_chars(text: &str, max_chars: usize) -> String {
    let char_count = text.chars().count();
    if char_count <= max_chars {
        return text.to_string();
    }
    if max_chars <= 1 {
        return "…".to_string();
    }
    let mut out: String = text.chars().take(max_chars - 1).collect();
    out.push('…');
    out
}

fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let vert = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);
    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(vert[1])[1]
}
