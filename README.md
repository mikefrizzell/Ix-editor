# Ix

Ix is a modal terminal editor and digital garden written in Rust. It keeps all your notes in a single flat folder as plain Markdown (`.md`) or Org (`.org`) files—no database, no nested folder trees to obsess over, and nothing locked into a proprietary format.

Editing uses Helix-style selection-first keybindings across **Normal**, **Insert**, and **Select** modes. Every note tracks a handful of metadata fields (`name`, `date`, `projects`, `tags`, `related`, and `state`), and its maturity follows a Dune lifecycle:

- **Sandtrout (`◌`)** — a rough idea or quick seed.
- **Sandworm (`◐`)** — a note you've spent time fleshing out.
- **Maker (`●`)** — a mature note tied into the rest of the garden with multiple links.

Promotion is manual, though the homescreen and tending views nudge you when a `Sandworm` note has gathered enough connections to graduate—or when a note is sitting orphaned with no links at all.

## Install

You'll need a recent Rust toolchain (`edition = "2024"`).

```bash
./install.sh
```

That builds a release binary and installs it to `~/.local/bin/ix` (override with `IX_INSTALL_DIR=/some/dir ./install.sh`). To remove it later, run `./install.sh --uninstall`.

If you prefer Cargo and already have `~/.cargo/bin` on your `PATH`:

```bash
cargo install --path crates/ix-tui --locked
```

Once installed, run `ix` from anywhere:

```bash
ix ./path-to-garden
```

You can also pass a single note file directly (`ix path/to/note.md`), or omit the path to open `garden_dir` from your config (or the current directory if unset).

To try it without installing:

```bash
cargo run -p ix-tui -- ./path-to-garden
```

## What It Does

- **Plain-text flat directory**: Clean slug filenames (`my-note.md`, with `-2`, `-3` suffixes on collisions) and an immutable timestamp `id` stored inside each file so renaming notes won't break links.
- **Markdown and Org support**: YAML frontmatter for `.md` files and Emacs-friendly `:PROPERTIES:` drawers plus `#+title:` / `#+date:` / `#+filetags:` keywords for `.org` files. Unknown frontmatter keys, drawer properties, and keywords are preserved on save.
- **Helix-inspired modal editing**: Selection-first motions (`w`, `b`, `e`, `x`, `%`, `gh`/`gl`, `gg`/`ge`), grapheme-safe Unicode movement, soft-wrap visual-line navigation (`j`/`k`), grouped undo/redo, `/` search, and OS clipboard sync (`pbcopy`/`pbpaste`, `wl-copy`/`xclip`/`xsel`, `clip`).
- **Homescreen & Tending views**: See state counts, recent notes, promotion candidates, and orphaned notes on launch. Open `<Space>t` / `:tend` to browse stale `Sandtrout` notes, orphans, promotion candidates, tags, and projects.
- **Links, backlinks, and unlinked mentions**: Follow `[[wikilinks]]` and `[[id:...][desc]]` links with `Enter` or `gd`. Typing `[[` in Insert mode opens a fuzzy note picker. The inspector sidebar shows outgoing links, backlinks, and unlinked mentions.
- **In-editor metadata editing**: Update tags, projects, related notes, name, and state without touching raw headers—either with `<Space>e` / `:meta` or via quick `:` commands.
- **Safe renames & external change watching**: `:rename` updates the title, slug filename, and incoming title/`file:` links across other notes (leaving `[[id:...]]` links untouched). A lightweight watcher reloads clean files changed outside Ix and warns on dirty conflicts.
- **Built-in plugins**: Extensions implement the `ix_plugin::Plugin` Rust trait. Out of the box, `GardenStatsPlugin` adds `:stats` and statusline counts, and `GraphExportPlugin` adds `:export-graph [dot|md]` and `:export-makers` (`makers.html`).

## Note Formats

### Markdown (`.md`)

```markdown
---
id: 20261221T215532
name: Hydraulic Despotism
date: 2026-12-21T21:55:32Z
projects:
  - ix
tags:
  - pkm
  - dune
related:
  - 20261220T183000
state: sandworm
---

Notes start as [[20261220T183000|Sandtrout]] and grow with links.
```

### Org (`.org`)

The v1 Org parser covers metadata, headings, checkboxes, and links. TODO states, scheduling, and folding are planned for later.

```org
:PROPERTIES:
:ID:       20261221T215532
:STATE:    sandworm
:PROJECTS: ix
:RELATED:  20261220T183000
:END:
#+title: Hydraulic Despotism
#+date: [2026-12-21 Mon 21:55]
#+filetags: :pkm:dune:

* Notes
- [ ] Flesh out links to [[id:20261220T183000][Sandtrout]]
```

## Keybindings

### Homescreen
| Key | Action |
| --- | --- |
| `n` | New `Sandtrout` note (append `.org` for Org format) |
| `f` / `/` | Fuzzy finder (supports `state:`, `#tag`, `@project`) |
| `t` | Open Tending views |
| `Tab` | Switch panel (Promotion Suggestions / Orphans / Recent) |
| `j` / `k` | Move selection |
| `Enter` | Open selected note |
| `P` | Promote selected suggestion to `Maker` |
| `p` | List loaded plugins |
| `q` | Quit |

### Editor (Helix-style)
| Key | Action |
| --- | --- |
| `h` `j` `k` `l` | Move (visual rows when `soft_wrap = true`) |
| `w` `b` `e` | Word motions (select in Normal, extend in Select) |
| `x` / `%` / `;` | Select line / select all / collapse selection |
| `gh` `gl` `gg` `ge` | Line start, line end, doc start, doc end |
| `v` | Toggle `Select` mode |
| `i` `a` `o` `O` | Enter `Insert` mode |
| `d` `c` `y` `p` `P` | Delete, change, yank, paste after/before |
| `u` / `U` | Undo / redo |
| `/` and `n` | Search forward and jump to next match |
| `Enter` / `gd` | Follow `[[link]]` under cursor |
| `[[` *(Insert mode)* | Open fuzzy link autocomplete |
| `<Space>` | Leader menu (`f` find, `n` new, `h` home, `t` tend, `i` inspector, `e` metadata, `m` cycle state, `w` save, `p` plugins, `q` quit) |

### Commands (`:`)
- **Files**: `:w`, `:e!` (reload from disk), `:q`, `:q!`, `:wq`, `:new [title[.md|.org]]`, `:rename <new title>`
- **Navigation**: `:home`, `:tend`, `:find`, `:inspector`, `:plugins`
- **Metadata**: `:meta`, `:state sandtrout|sandworm|maker`, `:tag <name...>`, `:untag <name...>`, `:project <name...>`, `:unproject <name...>`, `:relate <id-or-title>`, `:unrelate <id-or-title>`
- **Plugins**: `:stats`, `:export-graph [dot|md]`, `:export-makers`

## Configuration

Ix reads `~/.config/ix/config.toml` (or `$XDG_CONFIG_HOME/ix/config.toml`). Everything is optional:

```toml
# default_format accepts "markdown" or "org"
default_format = "markdown"
garden_dir = "/path/to/your/notes"
maker_link_threshold = 3
show_line_numbers = true
show_inspector = true
soft_wrap = true
```

## Workspace Layout

```text
crates/
  ix-core     # Note model, rope buffer, Helix modes, undo/redo, link graph
  ix-store    # Flat-directory I/O, MD/Org parsers, atomic writes, link rewriting, watcher
  ix-plugin   # Public Plugin trait, PluginHost, GardenStatsPlugin, GraphExportPlugin
  ix-tui      # ratatui + crossterm terminal UI (`ix` binary)
```

## Development

```bash
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
```

## What's Not Here Yet

- Dynamic scripting runtimes for plugins (e.g., Lua/Wasm implementing `ix_plugin::Plugin`)
- Deeper Org-mode features (TODO keywords, scheduling/agenda, folding)

## License

Dual-licensed under MIT or Apache-2.0.
