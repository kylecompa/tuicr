//! PROTOTYPE, THROWAWAY. Do not merge into main.
//!
//! Wayfinder ticket: .scratch/stack-review/issues/04-stack-pane-prototype.md
//! Question: what does the stack pane look like, and which keys drive it?
//!
//! Four structurally different variants of stack navigation in a fake tuicr
//! layout (file list on the left, diff on the right, status bar at the bottom).
//! All data is fake and in memory.
//!
//! Run: cargo run --example prototype_stack_pane
//!
//! Keys
//!   Left / Right  previous / next variant (the bar at the very bottom)
//!   t             switch stack source: GitHub PR stack <-> jj bookmark stack
//!   m             show / hide merged rows (PR stack only)
//!   o             entry order: base first <-> top first
//!   c             show / hide the inline commit pane
//!   Tab           move focus between the stack and the diff
//!   j / k         move inside the stack when it has focus (diff scroll otherwise)
//!   Enter         open the highlighted entry
//!   ] s / [ s     open the next / previous entry from anywhere
//!   S             open the stack picker popup (variant D, works in all)
//!   Esc           close the popup
//!   q             quit

use std::io;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Direction, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, List, ListItem, ListState, Paragraph},
};

#[derive(Clone)]
struct Entry {
    id: &'static str,
    title: &'static str,
    files_done: u32,
    files_total: u32,
    comments: u32,
    commits: u32,
    merged: bool,
    unbookmarked: bool,
    /// Fake CI status: 'p' pass, 'f' fail, 'r' running, ' ' none.
    checks: char,
}

fn pr_stack() -> Vec<Entry> {
    let mut v = vec![
        e("#99", "auth: scaffolding", 0, 5, 0, 2, true),
        e("#101", "auth: add token type", 12, 12, 3, 1, false),
        e("#102", "auth: refresh flow", 4, 9, 1, 3, false),
        e("#103", "auth: wire into api", 0, 6, 0, 2, false),
        e("#104", "auth: docs", 0, 2, 0, 1, false),
    ];
    for (ent, c) in v.iter_mut().zip(['p', 'p', 'f', 'r', 'p']) {
        ent.checks = c;
    }
    v
}

fn jj_stack() -> Vec<Entry> {
    let mut v = vec![
        e("kyle/parser-split", "split parser module", 7, 7, 0, 2, false),
        e("kyle/parser-errors", "typed parse errors", 2, 5, 2, 4, false),
        e("kyle/parser-docs", "parser docs", 0, 1, 0, 1, false),
        e("(no bookmark)", "above kyle/parser-docs", 0, 3, 0, 2, false),
    ];
    v[3].unbookmarked = true;
    v
}

fn e(
    id: &'static str,
    title: &'static str,
    files_done: u32,
    files_total: u32,
    comments: u32,
    commits: u32,
    merged: bool,
) -> Entry {
    Entry {
        id,
        title,
        files_done,
        files_total,
        comments,
        commits,
        merged,
        unbookmarked: false,
        checks: ' ',
    }
}

const VARIANTS: [(&str, &str); 5] = [
    ("E", "A's rows, under the file list, top first"),
    ("A", "Bordered pane above the diff"),
    ("B", "One-line breadcrumb strip"),
    ("C", "Stack section above the file list"),
    ("D", "Status chip + popup picker only"),
];

#[derive(PartialEq)]
enum Focus {
    Stack,
    Diff,
}

struct App {
    variant: usize,
    jj: bool,
    show_merged: bool,
    top_first: bool,
    show_commits: bool,
    focus: Focus,
    popup: bool,
    pending: Option<char>,
    /// Index into `visible()` of the open entry.
    open: usize,
    /// Index into `visible()` of the highlighted row.
    cursor: usize,
    last_action: String,
}

impl App {
    fn entries(&self) -> Vec<Entry> {
        let mut v: Vec<Entry> = if self.jj { jj_stack() } else { pr_stack() };
        if !self.show_merged {
            v.retain(|e| !e.merged);
        }
        if self.top_first {
            v.reverse();
        }
        v
    }

    /// Indices of entries the user can open (not merged).
    fn openable(&self) -> Vec<usize> {
        self.entries()
            .iter()
            .enumerate()
            .filter(|(_, e)| !e.merged)
            .map(|(i, _)| i)
            .collect()
    }

    fn reset_selection(&mut self) {
        let ents = self.entries();
        // Open the second open entry so there is something below and above.
        let open: Vec<usize> = self.openable();
        let target = if self.jj { "kyle/parser-errors" } else { "#102" };
        self.open = ents
            .iter()
            .position(|e| e.id == target)
            .unwrap_or(open[0]);
        self.cursor = self.open;
    }

    /// Next / previous in stack order, where "next" means up the stack
    /// (away from the base), whatever the display order is.
    fn step(&mut self, up_the_stack: bool) {
        let open = self.openable();
        let pos = open.iter().position(|&i| i == self.open).unwrap_or(0);
        let display_down = up_the_stack != self.top_first;
        let new = if display_down {
            open.get(pos + 1).copied()
        } else if pos > 0 {
            open.get(pos - 1).copied()
        } else {
            None
        };
        match new {
            Some(i) => {
                self.open = i;
                self.cursor = i;
                let ents = self.entries();
                self.last_action = format!(
                    "saved review, opened {} ({})",
                    ents[i].id,
                    if up_the_stack { "next" } else { "previous" }
                );
            }
            None => {
                self.last_action = format!(
                    "no {} entry: already at the {}",
                    if up_the_stack { "next" } else { "previous" },
                    if up_the_stack { "top" } else { "base" }
                )
            }
        }
    }

    fn move_cursor(&mut self, down: bool) {
        let n = self.entries().len();
        if down && self.cursor + 1 < n {
            self.cursor += 1;
        } else if !down && self.cursor > 0 {
            self.cursor -= 1;
        }
    }

    fn open_cursor(&mut self) {
        let ents = self.entries();
        let ent = &ents[self.cursor];
        if ent.merged {
            self.last_action = format!("{} is merged and read-only", ent.id);
        } else {
            self.open = self.cursor;
            self.last_action = format!("saved review, opened {}", ent.id);
        }
        self.popup = false;
    }
}

fn main() -> io::Result<()> {
    let mut terminal = ratatui::init();
    let mut app = App {
        variant: 0,
        jj: false,
        show_merged: true,
        top_first: true,
        show_commits: false,
        focus: Focus::Diff,
        popup: false,
        pending: None,
        open: 0,
        cursor: 0,
        last_action: "started".into(),
    };
    app.reset_selection();

    let result = loop {
        if let Err(err) = terminal.draw(|f| draw(f, &app)) {
            break Err(err);
        }
        let ev = match event::read() {
            Ok(ev) => ev,
            Err(err) => break Err(err),
        };
        let Event::Key(key) = ev else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if let Some(prefix) = app.pending.take() {
            match (prefix, key.code) {
                (']', KeyCode::Char('s')) => app.step(true),
                ('[', KeyCode::Char('s')) => app.step(false),
                _ => app.last_action = format!("{prefix} prefix cancelled"),
            }
            continue;
        }
        match key.code {
            KeyCode::Char('q') => break Ok(()),
            KeyCode::Left => app.variant = (app.variant + VARIANTS.len() - 1) % VARIANTS.len(),
            KeyCode::Right => app.variant = (app.variant + 1) % VARIANTS.len(),
            KeyCode::Char('t') => {
                app.jj = !app.jj;
                app.reset_selection();
                app.last_action = format!("source: {}", if app.jj { "jj" } else { "GitHub" });
            }
            KeyCode::Char('m') => {
                app.show_merged = !app.show_merged;
                app.reset_selection();
            }
            KeyCode::Char('o') => {
                app.top_first = !app.top_first;
                app.reset_selection();
            }
            KeyCode::Char('c') => app.show_commits = !app.show_commits,
            KeyCode::Char(']') | KeyCode::Char('[') => {
                if let KeyCode::Char(ch) = key.code {
                    app.pending = Some(ch);
                }
            }
            KeyCode::Char('S') if !app.popup => {
                app.popup = true;
                app.cursor = app.open;
            }
            KeyCode::Esc => app.popup = false,
            KeyCode::Char('S') if app.popup => app.popup = false,
            KeyCode::Tab => {
                app.focus = if app.focus == Focus::Stack {
                    Focus::Diff
                } else {
                    Focus::Stack
                };
                app.cursor = app.open;
            }
            KeyCode::Char('j') | KeyCode::Down if app.popup || app.focus == Focus::Stack => {
                app.move_cursor(true)
            }
            KeyCode::Char('k') | KeyCode::Up if app.popup || app.focus == Focus::Stack => {
                app.move_cursor(false)
            }
            KeyCode::Char('l') if app.variant == 2 && app.focus == Focus::Stack => {
                app.move_cursor(true)
            }
            KeyCode::Char('h') if app.variant == 2 && app.focus == Focus::Stack => {
                app.move_cursor(false)
            }
            KeyCode::Enter if app.popup || app.focus == Focus::Stack => app.open_cursor(),
            _ => {}
        }
    };
    ratatui::restore();
    result
}

// ---------- drawing ----------

fn progress(e: &Entry) -> String {
    if e.merged {
        return "merged, read-only".into();
    }
    let mark = if e.files_done == e.files_total && e.files_total > 0 {
        "✓"
    } else if e.files_done > 0 || e.comments > 0 {
        "●"
    } else {
        " "
    };
    let comments = match e.comments {
        0 => String::new(),
        1 => "1 comment".into(),
        n => format!("{n} comments"),
    };
    format!(
        "{mark} {:>2}/{:<2} files  {:<11}",
        e.files_done, e.files_total, comments
    )
}

fn row_style(app: &App, i: usize, e: &Entry, focused: bool) -> Style {
    let mut s = Style::default();
    if e.merged {
        s = s.fg(Color::DarkGray).add_modifier(Modifier::ITALIC);
    } else if e.unbookmarked {
        s = s.fg(Color::Yellow);
    }
    if i == app.open {
        s = s.add_modifier(Modifier::BOLD);
    }
    if focused && i == app.cursor {
        s = s.bg(Color::Rgb(40, 60, 90));
    }
    s
}

fn stack_title(app: &App) -> String {
    let ents = app.entries();
    let open = app.openable();
    let pos = open.iter().position(|&i| i == app.open).unwrap_or(0) + 1;
    let pos = if app.top_first { open.len() + 1 - pos } else { pos };
    if app.jj {
        format!(" Stack: trunk → @ · {} of {} ", pos, open.len())
    } else {
        let _ = ents;
        format!(" Stack: feat/auth · {} of {} ", pos, open.len())
    }
}

fn draw(f: &mut Frame, app: &App) {
    let area = f.area();
    let outer = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(1), // status bar
        Constraint::Length(1), // state line
        Constraint::Length(1), // variant switcher
    ])
    .split(area);

    let body = outer[0];
    match app.variant {
        0 => variant_e(f, app, body),
        1 => variant_a(f, app, body),
        2 => variant_b(f, app, body),
        3 => variant_c(f, app, body),
        _ => variant_d(f, app, body),
    }

    draw_status_bar(f, app, outer[1]);
    draw_state(f, app, outer[2]);
    draw_switcher(f, app, outer[3]);

    if app.popup {
        draw_popup(f, app, area);
    }
}

fn checks_span(e: &Entry) -> Span<'static> {
    match e.checks {
        'p' => Span::styled("✓", Style::default().fg(Color::Green)),
        'f' => Span::styled("✗", Style::default().fg(Color::Red)),
        'r' => Span::styled("◌", Style::default().fg(Color::Yellow)),
        _ => Span::raw(" "),
    }
}

/// E: A's rows in the left column, under the files box. Top of stack first,
/// base (closest to main) at the bottom. The diff gets the full height.
fn variant_e(f: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::horizontal([Constraint::Length(42), Constraint::Min(20)]).split(area);
    let ents = app.entries();
    let left = Layout::vertical([Constraint::Min(3), Constraint::Length(ents.len() as u16 + 2)])
        .split(cols[0]);
    draw_files(f, app, left[0]);
    let focused = app.focus == Focus::Stack;
    let items: Vec<ListItem> = ents
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let style = row_style(app, i, e, focused);
            let arrow = if i == app.open { ">" } else { " " };
            let mut spans = vec![Span::styled(format!("{arrow} {:<19}", e.id), style)];
            if e.merged {
                spans.push(Span::styled(" merged", style));
            } else {
                let mark = if e.files_done == e.files_total { "✓" } else if e.files_done > 0 || e.comments > 0 { "●" } else { " " };
                let c = if e.comments > 0 { format!("{}c", e.comments) } else { String::new() };
                spans.push(Span::styled(format!("{mark}{:>3}/{:<3}{:>4} ", e.files_done, e.files_total, c), style));
                spans.push(checks_span(e));
            }
            ListItem::new(Line::from(spans))
        })
        .collect();
    f.render_widget(
        List::new(items).block(pane_block(stack_title(app), focused)),
        left[1],
    );
    if app.show_commits {
        let r = Layout::vertical([Constraint::Length(open_commits(app) + 2), Constraint::Min(3)])
            .split(cols[1]);
        draw_commits(f, app, r[0]);
        draw_diff(f, app, r[1]);
    } else {
        draw_diff(f, app, cols[1]);
    }
}

/// A: bordered pane at the top of the diff column, above the commit pane.
fn variant_a(f: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::horizontal([Constraint::Length(30), Constraint::Min(20)]).split(area);
    draw_files(f, app, cols[0]);
    let ents = app.entries();
    let pane_h = ents.len() as u16 + 2;
    let mut cons = vec![Constraint::Length(pane_h)];
    if app.show_commits {
        cons.push(Constraint::Length(open_commits(app) + 2));
    }
    cons.push(Constraint::Min(3));
    let rows = Layout::vertical(cons).split(cols[1]);

    let focused = app.focus == Focus::Stack;
    let items: Vec<ListItem> = ents
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let arrow = if i == app.open { "> " } else { "  " };
            let label = format!("{arrow}{:<20} {:<24} {}", e.id, e.title, progress(e));
            ListItem::new(label).style(row_style(app, i, e, focused))
        })
        .collect();
    f.render_widget(
        List::new(items).block(pane_block(stack_title(app), focused)),
        rows[0],
    );
    let mut next = 1;
    if app.show_commits {
        draw_commits(f, app, rows[next]);
        next += 1;
    }
    draw_diff(f, app, rows[next]);
}

/// B: one line across the top, like a breadcrumb.
fn variant_b(f: &mut Frame, app: &App, area: Rect) {
    let rows = Layout::vertical([Constraint::Length(1), Constraint::Min(3)]).split(area);
    let ents = app.entries();
    let focused = app.focus == Focus::Stack;
    let mut spans = vec![Span::styled(
        stack_title(app),
        Style::default().fg(Color::Black).bg(Color::Cyan),
    )];
    spans.push(Span::raw(" "));
    for (i, e) in ents.iter().enumerate() {
        if i > 0 {
            spans.push(Span::styled(" › ", Style::default().fg(Color::DarkGray)));
        }
        let mark = if e.merged {
            "⊘"
        } else if e.files_done == e.files_total {
            "✓"
        } else if e.files_done > 0 || e.comments > 0 {
            "●"
        } else {
            "○"
        };
        let mut s = row_style(app, i, e, focused);
        if i == app.open {
            s = s.add_modifier(Modifier::UNDERLINED);
        }
        spans.push(Span::styled(format!("{mark} {}", e.id), s));
    }
    f.render_widget(Paragraph::new(Line::from(spans)), rows[0]);

    let cols = Layout::horizontal([Constraint::Length(30), Constraint::Min(20)]).split(rows[1]);
    draw_files(f, app, cols[0]);
    if app.show_commits {
        let r = Layout::vertical([Constraint::Length(open_commits(app) + 2), Constraint::Min(3)])
            .split(cols[1]);
        draw_commits(f, app, r[0]);
        draw_diff(f, app, r[1]);
    } else {
        draw_diff(f, app, cols[1]);
    }
}

/// C: the stack lives in the left column, above the file list.
fn variant_c(f: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::horizontal([Constraint::Length(36), Constraint::Min(20)]).split(area);
    let ents = app.entries();
    let left = Layout::vertical([Constraint::Length(ents.len() as u16 * 2 + 2), Constraint::Min(3)])
        .split(cols[0]);
    let focused = app.focus == Focus::Stack;
    let items: Vec<ListItem> = ents
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let arrow = if i == app.open { "▶ " } else { "  " };
            let lines = vec![
                Line::from(format!("{arrow}{}", e.id)),
                Line::from(format!("    {}", progress(e).trim_end())),
            ];
            ListItem::new(lines).style(row_style(app, i, e, focused))
        })
        .collect();
    f.render_widget(
        List::new(items).block(pane_block(stack_title(app), focused)),
        left[0],
    );
    draw_files(f, app, left[1]);
    if app.show_commits {
        let r = Layout::vertical([Constraint::Length(open_commits(app) + 2), Constraint::Min(3)])
            .split(cols[1]);
        draw_commits(f, app, r[0]);
        draw_diff(f, app, r[1]);
    } else {
        draw_diff(f, app, cols[1]);
    }
}

/// D: nothing on screen except a chip in the status bar. `S` opens a picker.
fn variant_d(f: &mut Frame, app: &App, area: Rect) {
    let cols = Layout::horizontal([Constraint::Length(30), Constraint::Min(20)]).split(area);
    draw_files(f, app, cols[0]);
    if app.show_commits {
        let r = Layout::vertical([Constraint::Length(open_commits(app) + 2), Constraint::Min(3)])
            .split(cols[1]);
        draw_commits(f, app, r[0]);
        draw_diff(f, app, r[1]);
    } else {
        draw_diff(f, app, cols[1]);
    }
}

fn draw_popup(f: &mut Frame, app: &App, area: Rect) {
    let ents = app.entries();
    let w = 78.min(area.width.saturating_sub(4));
    let h = (ents.len() as u16 + 4).min(area.height.saturating_sub(2));
    let r = Rect {
        x: area.x + (area.width.saturating_sub(w)) / 2,
        y: area.y + (area.height.saturating_sub(h)) / 3,
        width: w,
        height: h,
    };
    f.render_widget(Clear, r);
    let items: Vec<ListItem> = ents
        .iter()
        .enumerate()
        .map(|(i, e)| {
            let arrow = if i == app.open { "> " } else { "  " };
            ListItem::new(format!("{arrow}{:<20} {:<24} {}", e.id, e.title, progress(e)))
                .style(row_style(app, i, e, false))
        })
        .collect();
    let mut state = ListState::default();
    state.select(Some(app.cursor));
    f.render_stateful_widget(
        List::new(items)
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .title(format!("{}· j/k Enter Esc ", stack_title(app))),
            )
            .highlight_style(Style::default().bg(Color::Rgb(40, 60, 90))),
        r,
        &mut state,
    );
}

fn pane_block(title: String, focused: bool) -> Block<'static> {
    let border = if focused { Color::Cyan } else { Color::DarkGray };
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(border))
        .title(title)
}

fn open_entry(app: &App) -> Entry {
    app.entries()[app.open].clone()
}

fn open_commits(app: &App) -> u16 {
    open_entry(app).commits as u16
}

fn draw_files(f: &mut Frame, app: &App, area: Rect) {
    let ent = open_entry(app);
    let items: Vec<ListItem> = (0..ent.files_total)
        .map(|i| {
            let mark = if i < ent.files_done { "✓" } else { " " };
            let slug = ent.id.trim_start_matches('#').replace("kyle/", "");
            ListItem::new(format!("{mark} src/{slug}/file_{i}.rs"))
        })
        .collect();
    f.render_widget(
        List::new(items).block(pane_block(" Files ".into(), false)),
        area,
    );
}

fn draw_commits(f: &mut Frame, app: &App, area: Rect) {
    let ent = open_entry(app);
    let items: Vec<ListItem> = (0..ent.commits)
        .map(|i| ListItem::new(format!("[x] {:07x}  commit {} of {}", 0xa1b2c3 + i * 977, i + 1, ent.id)))
        .collect();
    f.render_widget(
        List::new(items).block(pane_block(format!(" Commits ({}) ", ent.commits), false)),
        area,
    );
}

fn draw_diff(f: &mut Frame, app: &App, area: Rect) {
    let ent = open_entry(app);
    let base = if app.jj {
        "lower bookmark".to_string()
    } else {
        "its base branch".to_string()
    };
    let lines = vec![
        Line::from(Span::styled(
            format!("{}  {}  (cumulative diff against {base})", ent.id, ent.title),
            Style::default().add_modifier(Modifier::BOLD),
        )),
        Line::from(""),
        Line::from(Span::styled("@@ -10,6 +10,9 @@", Style::default().fg(Color::Cyan))),
        Line::from("   fn refresh(token: &Token) -> Result<Token> {"),
        Line::from(Span::styled("-      todo!()", Style::default().fg(Color::Red))),
        Line::from(Span::styled("+      let claims = token.claims()?;", Style::default().fg(Color::Green))),
        Line::from(Span::styled("+      ensure_not_expired(&claims)?;", Style::default().fg(Color::Green))),
        Line::from(Span::styled("+      issue(claims.subject)", Style::default().fg(Color::Green))),
        Line::from("   }"),
    ];
    f.render_widget(
        Paragraph::new(lines).block(pane_block(" Diff ".into(), app.focus == Focus::Diff)),
        area,
    );
}

fn draw_status_bar(f: &mut Frame, app: &App, area: Rect) {
    let ent = open_entry(app);
    let mut spans = vec![Span::styled(" NORMAL ", Style::default().fg(Color::Black).bg(Color::Green))];
    if app.variant == 4 {
        spans.push(Span::raw(" "));
        spans.push(Span::styled(
            format!("{}· {} ", stack_title(app), ent.id),
            Style::default().fg(Color::Black).bg(Color::Cyan),
        ));
    }
    spans.push(Span::raw(
        "  ]s next  [s prev  Tab stack  S picker  y export  :q quit",
    ));
    f.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn draw_state(f: &mut Frame, app: &App, area: Rect) {
    let ent = open_entry(app);
    let state = format!(
        " state: source={} open={} cursor={} focus={} order={} merged_rows={} commits_pane={} pending={:?} | last: {}",
        if app.jj { "jj" } else { "github" },
        ent.id,
        app.entries()[app.cursor].id,
        if app.focus == Focus::Stack { "stack" } else { "diff" },
        if app.top_first { "top-first" } else { "base-first" },
        app.show_merged,
        app.show_commits,
        app.pending,
        app.last_action,
    );
    f.render_widget(
        Paragraph::new(state).style(Style::default().fg(Color::DarkGray)),
        area,
    );
}

fn draw_switcher(f: &mut Frame, app: &App, area: Rect) {
    let (k, name) = VARIANTS[app.variant];
    let text = format!(
        " ◀  {k} — {name}  ▶     PROTOTYPE   ←/→ variant · t source · m merged · o order · c commits · q quit "
    );
    let bar = Layout::default()
        .direction(Direction::Horizontal)
        .constraints([Constraint::Min(0)])
        .split(area)[0];
    f.render_widget(
        Paragraph::new(text).style(
            Style::default()
                .fg(Color::Black)
                .bg(Color::Magenta)
                .add_modifier(Modifier::BOLD),
        ),
        bar,
    );
}
