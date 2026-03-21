#![allow(unused_must_use)]

use scraper::{Html, Selector};
use slt::*;
use std::collections::HashMap;
use std::sync::mpsc;

// ─── Data Types ───

struct PageImage {
    rgba: Vec<u8>,
    pixel_width: u32,
    pixel_height: u32,
    halfblock: HalfBlockImage,
}

struct InfoboxEntry {
    label: String,
    value: String,
}

struct WikiTable {
    caption: String,
    headers: Vec<String>,
    rows: Vec<Vec<String>>,
}

struct ContentImage {
    rgba: Vec<u8>,
    pixel_width: u32,
    pixel_height: u32,
    halfblock: HalfBlockImage,
}

struct Page {
    title: String,
    content: String,
    toc: Vec<TocEntry>,
    infobox: Vec<InfoboxEntry>,
    tables: Vec<WikiTable>,
    lang: String,
    image: Option<PageImage>,
    content_images: HashMap<String, ContentImage>,
}

struct TocEntry {
    level: usize,
    title: String,
}

struct SearchResult {
    title: String,
    description: String,
}

enum View {
    Welcome,
    SearchResults(Vec<SearchResult>),
    Article(Page),
}

enum Msg {
    PageLoaded(Page),
    SearchResults(Vec<SearchResult>, String),
    Error(String),
}

// ─── Colors ───

// Wikipedia-inspired dark theme
const BLUE: Color = Color::Rgb(102, 153, 255);      // softer link blue
const BG_DARK: Color = Color::Rgb(24, 26, 30);      // deep bg
const BG_SURFACE: Color = Color::Rgb(32, 35, 40);   // card/panel bg
const BG_HOVER: Color = Color::Rgb(40, 44, 52);     // header/hover bg
const DIM: Color = Color::Rgb(140, 145, 155);        // muted text
const BORDER_COLOR: Color = Color::Rgb(55, 60, 70);  // subtle borders

// ─── Helpers ───

fn parse_query(query: &str) -> (&str, &str) {
    if let Some((prefix, rest)) = query.split_once(':') {
        if prefix.len() == 2 && prefix.chars().all(|c| c.is_ascii_lowercase()) {
            return (prefix, rest);
        }
    }
    ("en", query)
}

fn make_client() -> reqwest::blocking::Client {
    reqwest::blocking::Client::builder()
        .user_agent("webcli/0.1 (terminal wikipedia browser)")
        .build()
        .expect("failed to build HTTP client")
}

fn extract_toc(content: &str) -> Vec<TocEntry> {
    content
        .lines()
        .filter_map(|line| {
            let trimmed = line.trim();
            if let Some(title) = trimmed.strip_prefix("### ") {
                Some(TocEntry { level: 3, title: title.trim().to_string() })
            } else if let Some(title) = trimmed.strip_prefix("## ") {
                Some(TocEntry { level: 2, title: title.trim().to_string() })
            } else {
                None
            }
        })
        .filter(|e| {
            let t = e.title.to_lowercase();
            !t.contains("references") && !t.contains("external links")
                && !t.contains("notes") && !t.contains("citations")
                && !t.contains("further reading") && !t.contains("bibliography")
        })
        .collect()
}


/// Render section body with inline image support
fn render_body(ui: &mut Context, body: &str, content_images: &HashMap<String, ContentImage>) {
    let img_re = regex_lite::Regex::new(r"^!\[([^\]]*)\]\(([^)]+)\)$").unwrap();
    let mut text_buf = String::new();

    for line in body.lines() {
        let trimmed = line.trim();
        if let Some(cap) = img_re.captures(trimmed) {
            // Flush text before image
            if !text_buf.is_empty() {
                ui.markdown(text_buf.trim());
                text_buf.clear();
            }
            let url = cap[2].trim();
            if let Some(img) = content_images.get(url) {
                let use_kitty = std::env::var("WIKI_IMAGE")
                    .map(|v| v != "halfblock")
                    .unwrap_or(true);
                if use_kitty {
                    ui.kitty_image_fit(&img.rgba, img.pixel_width, img.pixel_height, 40);
                } else {
                    ui.image(&img.halfblock);
                }
            } else {
                // Image not downloaded — show alt text
                let alt = &cap[1];
                if !alt.is_empty() {
                    ui.text(alt).fg(DIM);
                }
            }
        } else {
            text_buf.push_str(line);
            text_buf.push('\n');
        }
    }
    if !text_buf.is_empty() {
        ui.markdown(text_buf.trim());
    }
}

/// Find and remove the infobox pipe table block from content.
/// Identifies it by CSS noise (`.mw-parser-output`) or wiki image refs within the block.
fn strip_infobox_from_content(content: &str) -> String {
    let lines: Vec<&str> = content.lines().collect();
    let mut result = String::new();
    let mut i = 0;
    let mut removed = false;

    while i < lines.len() {
        let t = lines[i].trim();

        // Only try to remove the first infobox-like pipe block
        if !removed && t.starts_with('|') {
            // Scan ahead to find the extent of this pipe block
            let start = i;
            let mut end = i;
            let mut looks_like_infobox = false;

            let mut j = i;
            while j < lines.len() {
                let lt = lines[j].trim();
                if lt.starts_with('|') || lt.is_empty()
                    || lt.starts_with(".mw-") || lt.starts_with("[![")
                    || lt.starts_with("![](//") || lt.starts_with("class=")
                {
                    // Check for infobox markers
                    if lt.contains(".mw-parser-output")
                        || lt.contains("upload.wikimedia.org")
                        || lt.contains("Musical career")
                        || lt.contains("Official website")
                    {
                        looks_like_infobox = true;
                    }
                    end = j;
                    j += 1;
                } else {
                    break;
                }
            }

            if looks_like_infobox && (end - start) > 3 {
                // Skip entire infobox block
                removed = true;
                i = end + 1;
                continue;
            }
        }

        result.push_str(lines[i]);
        result.push('\n');
        i += 1;
    }

    result
}

/// Join lines that break inside markdown links: [text\n...](url\n...)
fn join_broken_links(content: &str) -> String {
    let mut lines: Vec<String> = Vec::new();

    for line in content.lines() {
        if let Some(last) = lines.last_mut() {
            // Count unclosed [ and ( in previous line
            let mut brackets = 0i32;
            let mut parens = 0i32;
            let mut after_close_bracket = false;
            for ch in last.chars() {
                match ch {
                    '[' => { brackets += 1; after_close_bracket = false; }
                    ']' => { brackets -= 1; after_close_bracket = true; }
                    '(' if after_close_bracket => { parens += 1; after_close_bracket = false; }
                    ')' if parens > 0 => { parens -= 1; }
                    _ => {}
                }
            }

            if brackets > 0 || parens > 0 {
                // Previous line has unclosed link — join
                last.push(' ');
                last.push_str(line.trim());
                continue;
            }
        }
        lines.push(line.to_string());
    }

    lines.join("\n")
}

/// Join short paragraph lines into single long lines.
/// htmd wraps at ~80 chars; we undo that so SLT wraps at actual container width.
fn join_paragraph_lines(content: &str) -> String {
    let mut result = String::new();
    let mut paragraph = String::new();

    for line in content.lines() {
        let trimmed = line.trim();

        let is_break = trimmed.is_empty()
            || trimmed.starts_with('#')
            || trimmed.starts_with('|')
            || trimmed.starts_with("```")
            || trimmed.starts_with("- ")
            || trimmed.starts_with("* ")
            || trimmed.starts_with("> ")
            || trimmed.starts_with("---")
            || trimmed.starts_with("![")
            || (trimmed.len() > 2 && trimmed.chars().next().map_or(false, |c| c.is_ascii_digit()) && trimmed.contains(". "));

        if is_break {
            // Flush paragraph
            if !paragraph.is_empty() {
                result.push_str(paragraph.trim());
                result.push('\n');
                paragraph.clear();
            }
            result.push_str(line);
            result.push('\n');
        } else {
            if !paragraph.is_empty() {
                paragraph.push(' ');
            }
            paragraph.push_str(trimmed);
        }
    }
    if !paragraph.is_empty() {
        result.push_str(paragraph.trim());
        result.push('\n');
    }
    result
}

/// Minimal cleanup: only remove CSS noise, keep everything else
fn clean_wiki_markdown(md: &str) -> String {
    let mut lines: Vec<String> = Vec::new();
    let mut in_css = false;
    let mut prev_blank = false;
    let mut skip_section = false;

    for line in md.lines() {
        let trimmed = line.trim();

        // Skip meta sections (References, External links, etc.)
        if trimmed.starts_with("## References")
            || trimmed.starts_with("## External links")
            || trimmed.starts_with("## Notes")
            || trimmed.starts_with("## Citations")
            || trimmed.starts_with("## Further reading")
        {
            skip_section = true; continue;
        }
        if skip_section {
            if trimmed.starts_with("## ") { skip_section = false; } else { continue; }
        }

        // Skip infobox single-pipe lines (extracted via scraper separately)
        // Only skip lines with exactly 1 pipe (bare infobox: `| text`)
        // Keep 2+ pipes — SLT 0.15.2 renders pipe tables natively
        if trimmed.starts_with('|') && trimmed.matches('|').count() == 1 {
            continue;
        }

        // Skip CSS blocks
        if trimmed.starts_with(".mw-parser-output") || trimmed.starts_with(".mw-") {
            in_css = true; continue;
        }
        if in_css {
            if trimmed.is_empty() || (!trimmed.contains('{') && !trimmed.contains('}') && !trimmed.starts_with('.')) {
                in_css = false;
            } else { continue; }
        }

        // Skip HTML noise
        if trimmed.starts_with("<style") || trimmed.starts_with("<script")
            || trimmed.starts_with("<!--") || trimmed.starts_with("class=")
            || trimmed.starts_with("style=")
        { continue; }

        // Convert protocol-relative image URLs to absolute so markdown renderer can use them
        if trimmed.starts_with("[![](//") || trimmed.starts_with("![](//") {
            let fixed = line.replace("![](//", "![](https://").replace("[![](//", "[![](https://");
            lines.push(clean_inline_refs(&fixed));
            prev_blank = false;
            continue;
        }

        // Collapse blank lines
        if trimmed.is_empty() {
            if prev_blank { continue; }
            prev_blank = true;
        } else {
            prev_blank = false;
        }

        lines.push(clean_inline_refs(line));
    }
    lines.join("\n")
}

fn clean_inline_refs(line: &str) -> String {
    let mut result = String::with_capacity(line.len());
    let mut chars = line.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '[' {
            let mut buf = String::from("[");
            let mut depth = 1;
            for c in chars.by_ref() {
                buf.push(c);
                if c == '[' { depth += 1; }
                if c == ']' { depth -= 1; if depth == 0 { break; } }
            }
            if chars.peek() == Some(&'(') {
                let mut url_buf = String::new();
                chars.next();
                let mut pd = 1;
                for c in chars.by_ref() {
                    if c == '(' { pd += 1; }
                    if c == ')' { pd -= 1; if pd == 0 { break; } }
                    url_buf.push(c);
                }
                if url_buf.contains("cite_note") || url_buf.contains("cite_ref") {
                    // skip citation refs entirely
                } else {
                    // Convert relative wiki URLs to absolute
                    let url_only = url_buf.split('"').next().unwrap_or(&url_buf).trim();
                    let abs_url = if url_only.starts_with("/wiki/") {
                        format!("https://en.wikipedia.org{}", url_only)
                    } else {
                        url_only.to_string()
                    };
                    result.push_str(&buf);
                    result.push('(');
                    result.push_str(&abs_url);
                    result.push(')');
                }
            } else {
                result.push_str(&buf);
            }
        } else {
            result.push(ch);
        }
    }
    result
}


// ─── Network ───

fn search(query: &str, tx: mpsc::Sender<Msg>) {
    let (lang, term) = parse_query(query);
    let lang = lang.to_string();
    let term = term.to_string();
    std::thread::spawn(move || {
        let client = make_client();
        let url = format!(
            "https://{}.wikipedia.org/w/api.php?action=query&list=search&srsearch={}&srlimit=15&format=json",
            lang, urlencoding::encode(&term)
        );
        match client.get(&url).send().and_then(|r| r.text()) {
            Ok(body) => match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(json) => {
                    let results: Vec<SearchResult> = json["query"]["search"]
                        .as_array()
                        .map(|arr| arr.iter().map(|item| {
                            let title = item["title"].as_str().unwrap_or("").to_string();
                            let snippet = item["snippet"].as_str().unwrap_or("");
                            let description = html2text::from_read(snippet.as_bytes(), 200)
                                .unwrap_or_default().trim().to_string();
                            SearchResult { title, description }
                        }).collect())
                        .unwrap_or_default();
                    if results.is_empty() {
                        let _ = tx.send(Msg::Error(format!("No results for '{term}'")));
                    } else {
                        let _ = tx.send(Msg::SearchResults(results, lang));
                    }
                }
                Err(e) => { let _ = tx.send(Msg::Error(format!("Parse error: {e}"))); }
            },
            Err(e) => { let _ = tx.send(Msg::Error(format!("Network error: {e}"))); }
        }
    });
}

/// Extract label-value pairs from Wikipedia infobox HTML table
fn extract_infobox(html: &str) -> Vec<InfoboxEntry> {
    let doc = Html::parse_fragment(html);
    let mut entries = Vec::new();

    // Try table.infobox first, fallback to any .infobox
    let selectors = ["table.infobox", ".infobox"];
    let tr_sel = Selector::parse("tr").unwrap();
    let th_sel = Selector::parse("th").unwrap();
    let td_sel = Selector::parse("td").unwrap();

    for sel_str in &selectors {
        if let Ok(sel) = Selector::parse(sel_str) {
            if let Some(infobox) = doc.select(&sel).next() {
                for tr in infobox.select(&tr_sel) {
                    // Use inner_html to preserve formatting, then convert to text
                    let th_el = tr.select(&th_sel).next();
                    let td_el = tr.select(&td_sel).next();

                    let label = th_el
                        .map(|el| el.text().collect::<String>().trim().to_string())
                        .unwrap_or_default();

                    // For values: preserve HTML → convert to readable text
                    let value = td_el
                        .map(|el| {
                            // Get clean text, joining with separators for list items
                            let texts: Vec<String> = el.text()
                                .map(|t| t.trim().to_string())
                                .filter(|t| !t.is_empty())
                                .collect();
                            texts.join(" · ")
                        })
                        .unwrap_or_default();

                    if !label.is_empty() && !value.is_empty() {
                        entries.push(InfoboxEntry { label, value });
                    } else if !label.is_empty() && value.is_empty() {
                        entries.push(InfoboxEntry { label, value: String::new() });
                    }
                }
                if !entries.is_empty() {
                    break;
                }
            }
        }
    }

    entries
}

/// Extract all wikitables from HTML (not infobox)
fn extract_wikitables(html: &str) -> Vec<WikiTable> {
    let doc = Html::parse_fragment(html);
    let table_sel = Selector::parse("table.wikitable").unwrap();
    let tr_sel = Selector::parse("tr").unwrap();
    let th_sel = Selector::parse("th").unwrap();
    let td_sel = Selector::parse("td").unwrap();
    let caption_sel = Selector::parse("caption").unwrap();

    let mut tables = Vec::new();
    for table_el in doc.select(&table_sel) {
        let caption = table_el.select(&caption_sel).next()
            .map(|c| c.text().collect::<String>().trim().to_string())
            .unwrap_or_default();

        let mut headers = Vec::new();
        let mut rows = Vec::new();
        let mut header_done = false;

        for tr in table_el.select(&tr_sel) {
            let ths: Vec<String> = tr.select(&th_sel)
                .map(|el| el.text().collect::<String>().trim().to_string())
                .filter(|s| !s.is_empty())
                .collect();
            let tds: Vec<String> = tr.select(&td_sel)
                .map(|el| el.text().collect::<String>().trim().to_string())
                .collect();

            if !header_done && !ths.is_empty() && tds.is_empty() {
                headers = ths;
                header_done = true;
            } else if !tds.is_empty() {
                rows.push(tds);
                header_done = true;
            }
        }

        if !headers.is_empty() || !rows.is_empty() {
            tables.push(WikiTable { caption, headers, rows });
        }
    }
    tables
}

fn fetch_page(title: &str, lang: &str, tx: mpsc::Sender<Msg>) {
    let lang = lang.to_string();
    let title = title.to_string();
    std::thread::spawn(move || {
        let client = make_client();
        let url = format!(
            "https://{}.wikipedia.org/w/api.php?action=parse&page={}&format=json&prop=text&redirects=1&disableeditsection=1",
            lang, urlencoding::encode(&title)
        );
        match client.get(&url).send().and_then(|r| r.text()) {
            Ok(body) => match serde_json::from_str::<serde_json::Value>(&body) {
                Ok(json) => {
                    if let Some(html) = json["parse"]["text"]["*"].as_str() {
                        // Extract structured data from HTML
                        let infobox = extract_infobox(html);
                        let tables = extract_wikitables(html);

                        let raw_md = htmd::convert(html).unwrap_or_else(|_| {
                            html2text::from_read(html.as_bytes(), 100)
                                .unwrap_or_else(|_| html.to_string())
                        });
                        let joined = join_broken_links(&raw_md);
                        let paragraphed = join_paragraph_lines(&joined);
                        let cleaned = clean_wiki_markdown(&paragraphed);
                        let content = strip_infobox_from_content(&cleaned);
                        let toc = extract_toc(&content);
                        let page_title = json["parse"]["title"]
                            .as_str().unwrap_or(&title).to_string();
                        let thumb_image = fetch_thumbnail(&client, &lang, &page_title);
                        let content_images = fetch_content_images(&client, &content);
                        let _ = tx.send(Msg::PageLoaded(Page {
                            title: page_title, content, toc, infobox, tables, lang,
                            image: thumb_image, content_images,
                        }));
                    } else {
                        let info = json["error"]["info"].as_str().unwrap_or("Page not found");
                        let _ = tx.send(Msg::Error(info.to_string()));
                    }
                }
                Err(e) => { let _ = tx.send(Msg::Error(format!("Parse error: {e}"))); }
            },
            Err(e) => { let _ = tx.send(Msg::Error(format!("Network error: {e}"))); }
        }
    });
}

fn fetch_thumbnail(
    client: &reqwest::blocking::Client, lang: &str, title: &str,
) -> Option<PageImage> {
    let url = format!(
        "https://{}.wikipedia.org/w/api.php?action=query&titles={}&prop=pageimages&pithumbsize=800&format=json",
        lang, urlencoding::encode(title)
    );
    let body = client.get(&url).send().ok()?.text().ok()?;
    let json: serde_json::Value = serde_json::from_str(&body).ok()?;
    let pages = json["query"]["pages"].as_object()?;
    let page = pages.values().next()?;
    let thumb_url = page["thumbnail"]["source"].as_str()?;
    let img_bytes = client.get(thumb_url).send().ok()?.bytes().ok()?;
    let dynamic_img = image::load_from_memory(&img_bytes).ok()?;
    let rgba_img = dynamic_img.to_rgba8();
    let pixel_w = rgba_img.width();
    let pixel_h = rgba_img.height();
    let cols = 32u32;
    let rows = if pixel_w > 0 {
        ((cols as f64) * (pixel_h as f64) / (pixel_w as f64) / 2.0).max(6.0) as u32
    } else { 15 };
    let halfblock = HalfBlockImage::from_dynamic(&dynamic_img, cols, rows);
    Some(PageImage {
        rgba: rgba_img.into_raw(),
        pixel_width: pixel_w,
        pixel_height: pixel_h,
        halfblock,
    })
}

/// Extract image URLs from markdown content and download them
fn fetch_content_images(
    client: &reqwest::blocking::Client,
    content: &str,
) -> HashMap<String, ContentImage> {
    let mut images = HashMap::new();
    let re_pattern = regex_lite::Regex::new(r"!\[([^\]]*)\]\(([^)]+)\)").unwrap();

    for cap in re_pattern.captures_iter(content) {
        let url = cap[2].trim().to_string();
        if images.contains_key(&url) {
            continue;
        }
        if let Some(img) = download_content_image(client, &url) {
            images.insert(url, img);
        }
    }
    images
}

fn download_content_image(
    client: &reqwest::blocking::Client,
    url: &str,
) -> Option<ContentImage> {
    let img_bytes = client.get(url).send().ok()?.bytes().ok()?;
    let dynamic_img = image::load_from_memory(&img_bytes).ok()?;
    let rgba_img = dynamic_img.to_rgba8();
    let pixel_w = rgba_img.width();
    let pixel_h = rgba_img.height();
    let cols = 40u32;
    let rows = if pixel_w > 0 {
        ((cols as f64) * (pixel_h as f64) / (pixel_w as f64) / 2.0).max(4.0) as u32
    } else { 10 };
    let halfblock = HalfBlockImage::from_dynamic(&dynamic_img, cols, rows);
    Some(ContentImage {
        rgba: rgba_img.into_raw(),
        pixel_width: pixel_w,
        pixel_height: pixel_h,
        halfblock,
    })
}

// ─── UI Components ───

fn render_welcome(ui: &mut Context, error_msg: &Option<String>) {
    if let Some(e) = error_msg {
        ui.container().px(4).py(1).col(|ui| {
            ui.alert(e, AlertLevel::Error);
        });
    }

    ui.container().grow(1).center().col(|ui| {
        ui.container().w(50).center().col(|ui| {
            ui.text("");
            ui.text("WIKI-CLI").bold().fg(Color::White).align(Align::Center);
            ui.text("Wikipedia in your terminal").fg(DIM).align(Align::Center);
            ui.text("");
            ui.text("");

            ui.container().bg(BG_SURFACE).px(2).py(1).gap(1).col(|ui| {
                ui.line(|ui| {
                    ui.key_hint("Rust");
                    ui.text("  English (default)").fg(DIM);
                });
                ui.line(|ui| {
                    ui.key_hint("ko:서울");
                    ui.text("  Korean").fg(DIM);
                });
                ui.line(|ui| {
                    ui.key_hint("ja:東京");
                    ui.text("  Japanese").fg(DIM);
                });
            });
        });
    });
}

fn render_search_results(
    ui: &mut Context,
    results: &[SearchResult],
    result_list: &mut ListState,
    error_msg: &Option<String>,
    nav_title: &mut Option<String>,
) {
    if let Some(e) = error_msg {
        ui.container().px(3).py(1).col(|ui| {
            ui.alert(e, AlertLevel::Error);
        });
    }

    // Header
    ui.container().bg(BG_SURFACE).px(3).py(1).col(|ui| {
        ui.line(|ui| {
            ui.text("Search Results").bold().fg(BLUE);
            ui.spacer();
            ui.text(format!("{} found", results.len())).fg(DIM);
        });
    });

    // List
    ui.container().grow(1).px(3).py(1).col(|ui| {
        let resp = ui.list(result_list);
        if resp.clicked {
            let idx = result_list.selected;
            if idx < results.len() {
                *nav_title = Some(results[idx].title.clone());
            }
        }
    });
}

/// Estimate scroll offset for a TOC heading by counting lines
fn toc_line_offset(content: &str, toc: &[TocEntry], toc_idx: usize) -> usize {
    if toc_idx >= toc.len() { return 0; }
    let target = &toc[toc_idx].title;
    let prefix = if toc[toc_idx].level == 3 { "### " } else { "## " };
    let mut line_num = 0;
    for line in content.lines() {
        if let Some(heading) = line.trim().strip_prefix(prefix) {
            if heading.trim() == target { return line_num; }
        }
        line_num += 1;
    }
    0
}

/// Split content by ## headings into (heading, body) pairs
fn split_sections(content: &str) -> Vec<(Option<String>, String)> {
    let mut sections = Vec::new();
    let mut current_heading: Option<String> = None;
    let mut current_body = String::new();

    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("## ") || trimmed.starts_with("### ") {
            // Flush previous section
            let body = current_body.trim().to_string();
            if !body.is_empty() || current_heading.is_some() {
                sections.push((current_heading.take(), body));
            }
            current_heading = Some(trimmed.to_string());
            current_body.clear();
        } else {
            current_body.push_str(line);
            current_body.push('\n');
        }
    }
    // Flush last section
    let body = current_body.trim().to_string();
    if !body.is_empty() || current_heading.is_some() {
        sections.push((current_heading, body));
    }
    sections
}

fn render_article(
    ui: &mut Context,
    page: &Page,
    scroll: &mut ScrollState,
    toc_list: &mut ListState,
    prev_toc_selected: &mut usize,
) {
    // Title bar
    ui.container().bg(BG_SURFACE).px(3).py(1).col(|ui| {
        ui.line(|ui| {
            ui.text(&page.title).bold().fg(Color::White);
            ui.spacer();
            ui.text(page.lang.to_uppercase()).bold().fg(BLUE);
        });
        ui.text(format!(
            "{}.wikipedia.org/wiki/{}", page.lang, urlencoding::encode(&page.title)
        )).fg(DIM);
    });

    // TOC scroll
    if toc_list.selected != *prev_toc_selected {
        *prev_toc_selected = toc_list.selected;
        scroll.offset = toc_line_offset(&page.content, &page.toc, toc_list.selected);
    }

    // Layout: [TOC | Content | Infobox]
    ui.row(|ui| {
        // ── Left: TOC sidebar ──
        if !page.toc.is_empty() {
            ui.container()
                .bg(BG_DARK)
                .w(30)
                .px(2)
                .py(2)
                .gap(1)
                .col(|ui| {
                    ui.text("Contents").bold().fg(DIM);
                    ui.separator_colored(BORDER_COLOR);
                    ui.list(toc_list);
                });
        }

        // ── Center: Scrollable content ──
        ui.scrollable(scroll).grow(1).py(1).col(|ui| {
            let sections = split_sections(&page.content);

            // All sections
            for (heading, body) in &sections {
                match heading {
                    Some(h) if h.starts_with("## ") => {
                        ui.text("");
                        ui.separator_colored(BORDER_COLOR);
                        ui.container().bg(BG_SURFACE).px(2).py(1).col(|ui| {
                            ui.text(h.trim_start_matches('#').trim())
                                .bold().fg(BLUE);
                        });
                        if !body.is_empty() {
                            ui.container().px(2).py(1).col(|ui| {
                                render_body(ui, body, &page.content_images);
                            });
                        }
                    }
                    Some(h) if h.starts_with("### ") => {
                        ui.text("");
                        ui.container().px(3).col(|ui| {
                            ui.text(h.trim_start_matches('#').trim())
                                .bold().fg(Color::Rgb(180, 200, 255));
                        });
                        if !body.is_empty() {
                            ui.container().px(3).py(1).col(|ui| {
                                render_body(ui, body, &page.content_images);
                            });
                        }
                    }
                    _ => {
                        if !body.is_empty() {
                            ui.container().px(2).py(1).col(|ui| {
                                render_body(ui, body, &page.content_images);
                            });
                        }
                    }
                }
            }

            // ── Wikitables (extracted from HTML → pipe markdown → SLT renders) ──
            for table in &page.tables {
                ui.text("");
                if !table.caption.is_empty() {
                    ui.container().px(2).col(|ui| {
                        ui.text(&table.caption).bold().fg(BLUE);
                    });
                }
                // Convert to pipe markdown for SLT's native table renderer
                let mut md = String::new();
                if !table.headers.is_empty() {
                    md.push_str("| ");
                    md.push_str(&table.headers.join(" | "));
                    md.push_str(" |\n| ");
                    md.push_str(&table.headers.iter().map(|_| "---").collect::<Vec<_>>().join(" | "));
                    md.push_str(" |\n");
                }
                for row in &table.rows {
                    md.push_str("| ");
                    md.push_str(&row.join(" | "));
                    md.push_str(" |\n");
                }
                if !md.is_empty() {
                    ui.container().px(2).col(|ui| {
                        ui.markdown(&md);
                    });
                }
            }

            ui.container().h(3).col(|_| {});
        });

        ui.scrollbar(scroll);

        // ── Right: Infobox sidebar ──
        if page.image.is_some() || !page.infobox.is_empty() {
            ui.container()
                .bg(BG_SURFACE)
                .w(36)
                .px(1)
                .py(2)
                .col(|ui| {
                    // Image — Kitty (pixel-perfect) or halfblock
                    if let Some(img) = &page.image {
                        let use_kitty = std::env::var("WIKI_IMAGE")
                            .map(|v| v != "halfblock")
                            .unwrap_or(true);
                        if use_kitty {
                            ui.kitty_image_fit(
                                &img.rgba, img.pixel_width, img.pixel_height, 34,
                            );
                        } else {
                            ui.image(&img.halfblock);
                        }
                        ui.text(&page.title).fg(DIM).align(Align::Center);
                    }
                    // Structured info
                    if !page.infobox.is_empty() {
                        ui.separator_colored(BORDER_COLOR);
                        for entry in &page.infobox {
                            if entry.value.is_empty() {
                                ui.container().bg(BG_HOVER).px(1).col(|ui| {
                                    ui.text(&entry.label).bold().align(Align::Center);
                                });
                            } else {
                                ui.container().px(1).row(|ui| {
                                    ui.text(&entry.label).bold().fg(DIM).w(14);
                                    ui.text(&entry.value).grow(1);
                                });
                            }
                        }
                    }
                });
        }
    });
}

// ─── Main ───

fn main() -> std::io::Result<()> {
    let mut input = TextInputState::with_placeholder("Search Wikipedia...");
    let mut scroll = ScrollState::new();
    let mut view = View::Welcome;
    let mut loading = false;
    let mut error_msg: Option<String> = None;
    let mut history: Vec<String> = Vec::new();
    let mut current_lang = String::from("en");
    let spinner = SpinnerState::dots();
    let mut result_list = ListState::new(Vec::<String>::new());
    let mut result_count: usize = 0;
    let mut toc_list = ListState::new(Vec::<String>::new());
    let mut prev_toc_selected: usize = 0;

    let (tx, rx) = mpsc::channel();
    let mut config = RunConfig::default();
    config.mouse = true;

    slt::run_with(config, move |ui: &mut Context| {
        // ─── Messages ───
        if let Ok(msg) = rx.try_recv() {
            loading = false;
            match msg {
                Msg::PageLoaded(p) => {
                    current_lang = p.lang.clone();
                    let toc_items: Vec<String> = {
                        let mut h2_idx = 0;
                        p.toc.iter().map(|e| {
                            if e.level == 2 {
                                h2_idx += 1;
                                format!("{}. {}", h2_idx, e.title)
                            } else {
                                format!("   {}", e.title)
                            }
                        }).collect()
                    };
                    toc_list = ListState::new(toc_items);
                    prev_toc_selected = 0;
                    view = View::Article(p);
                    error_msg = None;
                    scroll = ScrollState::new();
                }
                Msg::SearchResults(results, lang) => {
                    current_lang = lang;
                    result_count = results.len();
                    let titles: Vec<String> = results.iter().map(|r| {
                        if r.description.is_empty() { r.title.clone() }
                        else { format!("{} — {}", r.title, r.description) }
                    }).collect();
                    result_list = ListState::new(titles);
                    view = View::SearchResults(results);
                    error_msg = None;
                }
                Msg::Error(e) => { error_msg = Some(e); }
            }
        }

        // ─── Input ───
        let enter = ui.key_code(KeyCode::Enter);
        if matches!(view, View::SearchResults(_)) {
            if ui.key_code(KeyCode::Up) && result_list.selected > 0 {
                result_list.selected -= 1;
            }
            if ui.key_code(KeyCode::Down) && result_list.selected + 1 < result_count {
                result_list.selected += 1;
            }
        }

        let mut nav_title: Option<String> = None;

        // ─── Layout: navbar (fixed) + content (fill) + footer (fixed) ───
        ui.container().h_pct(100).col(|ui| {
            // ── Navbar ──
            ui.container().bg(BG_SURFACE).px(2).py(1).gap(1).row(|ui| {
                ui.container().w(9).col(|ui| {
                    ui.line(|ui| {
                        ui.text("WIKI").bold().fg(BLUE);
                        ui.text("-").fg(DIM);
                        ui.text("CLI").bold().fg(Color::White);
                    });
                });
                ui.container().grow(1).col(|ui| {
                    ui.text_input(&mut input);
                });
                ui.container().w(3).col(|ui| {
                    if loading { ui.spinner(&spinner); }
                });
            });

            // ── Content (fills all remaining space) ──
            ui.container().grow(1).col(|ui| {
                if loading && !matches!(view, View::Article(_)) {
                    ui.container().grow(1).center().col(|ui| {
                        ui.line(|ui| {
                            ui.spinner(&spinner);
                            ui.text(" Searching...").fg(DIM);
                        });
                    });
                } else {
                    match &view {
                        View::Welcome => render_welcome(ui, &error_msg),
                        View::SearchResults(results) => {
                            render_search_results(
                                ui, results, &mut result_list, &error_msg, &mut nav_title,
                            );
                        }
                        View::Article(page) => {
                            render_article(
                                ui, page, &mut scroll, &mut toc_list, &mut prev_toc_selected,
                            );
                        }
                    }
                }
            });

            // ── Footer (pinned to bottom) ──
            ui.container().bg(BG_SURFACE).px(2).py(0).row(|ui| {
                match &view {
                    View::SearchResults(_) => {
                        ui.help(&[("Enter", "open"), ("↑↓", "select"), ("Esc", "back"), ("Ctrl+C", "quit")]);
                    }
                    View::Article(_) => {
                        ui.help(&[("Enter", "search"), ("Scroll", "navigate"), ("Esc", "back"), ("Ctrl+C", "quit")]);
                    }
                    _ => {
                        ui.help(&[("Enter", "search"), ("Ctrl+C", "quit")]);
                    }
                }
            });
        });

        // ─── Actions ───
        if let Some(title) = nav_title {
            loading = true;
            history.push(format!("{}:{}", current_lang, title));
            fetch_page(&title, &current_lang, tx.clone());
            return;
        }

        if enter && !loading {
            if !input.value.trim().is_empty() {
                let query = input.value.trim().to_string();
                loading = true;
                history.push(query.clone());
                search(&query, tx.clone());
                input.value.clear();
            } else if let View::SearchResults(ref results) = view {
                let idx = result_list.selected;
                if idx < results.len() {
                    let title = results[idx].title.clone();
                    loading = true;
                    history.push(format!("{}:{}", current_lang, title));
                    fetch_page(&title, &current_lang, tx.clone());
                }
            }
        }

        if ui.key_code(KeyCode::Esc) {
            match &view {
                View::Article(_) => { history.pop(); view = View::Welcome; error_msg = None; }
                View::SearchResults(_) => { view = View::Welcome; history.clear(); error_msg = None; }
                View::Welcome => { error_msg = None; }
            }
        }
    })
}
