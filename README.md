# wikipedia-cli

A terminal-based Wikipedia browser powered by [**SuperLightTUI (SLT)**](https://github.com/subinium/SuperLightTUI).

> Built with SLT's immediate-mode API — ~990 lines of Rust, no boilerplate. `ui.markdown()` handles headings, bold, italic, lists, tables, links, and blockquotes. Flexbox layout with `row()`, `col()`, `grow()` makes the three-column Wikipedia layout trivial.

![wikipedia-cli screenshot](assets/screenshot.png)

## Features

- **Search** — keyword search via Wikipedia API with result list
- **Multilingual** — prefix with language code: `ko:서울`, `ja:東京`, `en:Rust`
- **Three-column layout** — TOC sidebar | scrollable content | infobox panel
- **Markdown rendering** — headings, bold, italic, lists, code blocks, blockquotes, links
- **Inline images** — half-block rendering in any terminal
- **Infobox panel** — structured label-value data extracted directly from HTML
- **Table of Contents** — interactive sidebar with click-to-scroll
- **Tables** — GFM pipe tables + wikitables extracted from HTML
- **Hyperlinks** — OSC 8 links to full Wikipedia URLs

## Install

```bash
cargo install --path .
```

## Usage

```bash
wikipedia-cli
```

Type a search term and press Enter. Use language prefixes for other Wikipedias:

| Input | Wikipedia |
|-------|-----------|
| `Rust` | English (default) |
| `ko:서울` | Korean |
| `ja:東京` | Japanese |
| `fr:Paris` | French |

### Keybindings

| Key | Action |
|-----|--------|
| `Enter` | Search / Open article |
| `↑↓` | Navigate list / TOC |
| `Scroll` | Navigate article |
| `Esc` | Back |
| `Ctrl+C` | Quit |

## Architecture

~990 lines of Rust. Three layers:

### Data Pipeline

```
Wikipedia API (JSON)
  → htmd              (HTML → Markdown)
  → join_broken_links  (fix multi-line link syntax)
  → join_paragraph_lines (merge short lines for proper wrapping)
  → clean_wiki_markdown (remove CSS noise, citations)
  → strip_infobox       (deduplicate with sidebar)
```

### Structured Extraction (scraper)

| Source | Extraction | Rendering |
|--------|-----------|-----------|
| `<table class="infobox">` | `<th>`/`<td>` pairs | Right sidebar panel |
| `<table class="wikitable">` | Headers + rows | Pipe table markdown |
| Wikipedia pageimages API | Thumbnail URL | Half-block image |

### UI Layout (SLT)

```
┌─────────┬──────────────────────────┬────────────┐
│ TOC     │ Scrollable Content       │ Infobox    │
│ (w=30)  │ (grow=1)                 │ (w=36)     │
│         │                          │            │
│ 1. ...  │ Section headings with    │ [Image]    │
│ 2. ...  │ bg color + separator     │ Born: ...  │
│ 3. ...  │                          │ Genre: ... │
│         │ Full markdown rendering  │ Label: ... │
│         │ with auto text wrapping  │            │
└─────────┴──────────────────────────┴────────────┘
```

## Dependencies

| Crate | Purpose |
|-------|---------|
| [`superlighttui`](https://github.com/subinium/SuperLightTUI) | TUI framework |
| `reqwest` | HTTP client (blocking) |
| `htmd` | HTML → Markdown |
| `html2text` | HTML → plain text (snippets) |
| `scraper` | HTML parsing (infobox/tables) |
| `serde_json` | JSON parsing |
| `urlencoding` | URL encoding |
| `image` | Image decoding |

## Why SLT?

- **Immediate mode** — closure IS the app. No boilerplate.
- **Flexbox layout** — `row()`, `col()`, `grow()`, `px()` — CSS-like.
- **`ui.markdown()`** — renders headings, bold, italic, lists, tables, links, blockquotes in one call.
- **Auto text wrapping** — `line_wrap()` respects container width (0.15.4+).
- **Image rendering** — half-block, Kitty, Sixel support.
- **55+ widgets** — text_input, list, scrollable, table, spinner, etc.

## Known Limitations

- **Link clicking** — OSC 8 links inside `scrollable()` are not yet clickable
- **Infobox completeness** — complex nested infoboxes may lose some fields
- **Image aspect ratio** — hardcoded 1:2 cell ratio (varies by terminal/font)
- **No JavaScript** — JS-dependent Wikipedia content won't render

## License

MIT
