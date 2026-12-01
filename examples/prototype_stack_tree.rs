//! PROTOTYPE, THROWAWAY. Do not merge into main.
//!
//! Wayfinder ticket: .scratch/stack-review/issues/10-stack-tree-prototype.md
//! Question: how does the stack box draw a tree of entries in the narrow
//! left column (variant E of prototype_stack_pane.rs)?
//!
//! Run: cargo run --example prototype_stack_tree
//!
//! Keys
//!   Left / Right  previous / next drawing variant
//!   t             switch source: GitHub PR tree <-> jj bookmark tree
//!   b             switch to a deep stack (tests scrolling) and back
//!   x             show the "stack holds a merge" error and back
//!   Tab           focus the stack box / the diff
//!   j / k         move inside the stack box (when focused)
//!   Enter         open the highlighted entry
//!   ] s / [ s     next / previous entry: the row below / above in display order
//!   q             quit

use std::io;

use crossterm::event::{self, Event, KeyCode, KeyEventKind};
use ratatui::{
    Frame,
    layout::{Constraint, Layout, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, List, ListItem, ListState, Paragraph, Wrap},
};

#[derive(Clone)]
struct Entry {
    id: String,
    title: String,
    parent: Option<usize>,
    done: u32,
    total: u32,
    comments: u32,
    checks: char,
}

fn ent(id: &str, title: &str, parent: Option<usize>, done: u32, total: u32, comments: u32, checks: char) -> Entry {
    Entry {
        id: id.into(),
        title: title.into(),
        parent,
        done,
        total,
        comments,
        checks,
    }
}

/// #101 <- #102 <- {#103 <- #104, #105}, and #101 <- #106.
fn pr_tree() -> Vec<Entry> {
    vec![
        ent("#101", "auth: add token type", None, 12, 12, 3, 'p'),
        ent("#102", "auth: refresh flow", Some(0), 4, 9, 1, 'f'),
        ent("#103", "auth: wire into api", Some(1), 0, 6, 0, 'r'),
        ent("#104", "auth: docs", Some(2), 0, 2, 0, 'p'),
        ent("#105", "auth: metrics", Some(1), 0, 3, 0, 'p'),
        ent("#106", "auth: cli login", Some(0), 1, 4, 2, 'p'),
    ]
}

fn jj_tree() -> Vec<Entry> {
    vec![
        ent("kyle/parser-split", "split parser module", None, 7, 7, 0, ' '),
        ent("kyle/parser-errors", "typed parse errors", Some(0), 2, 5, 2, ' '),
        ent("kyle/parser-docs", "parser docs", Some(1), 0, 1, 0, ' '),
        ent("(no bookmark)", "above kyle/parser-docs", Some(2), 0, 3, 0, ' '),
        ent("kyle/parser-bench", "parser benchmarks", Some(0), 0, 2, 0, ' '),
    ]
}

/// A 15-deep line with two forks, to test scrolling.
fn deep_tree() -> Vec<Entry> {
    let mut v = Vec::new();
    for i in 0..15u32 {
        let parent = if i == 0 { None } else { Some(i as usize - 1) };
        let done = if i < 4 { 3 } else { 0 };
        v.push(ent(&format!("#{}", 200 + i), "deep stack entry", parent, done, 3, i % 3, 'p'));
    }
    v.push(ent("#230", "side branch on #205", Some(5), 0, 2, 0, 'r'));
    v.push(ent("#231", "on #230", Some(15), 0, 1, 0, 'f'));
    v.push(ent("#240", "side branch on #210", Some(10), 0, 1, 0, 'p'));
    v
}

const VARIANTS: [(&str, &str); 3] = [
    ("A", "jj log graph, top first, base at bottom"),
    ("B", "Indented tree, root on top"),
    ("C", "Only the open entry's line, forks folded"),
];

struct Row {
    prefix: String,
    glyph_entry: Option<usize>,
    /// Text for rows that are not entries (connectors, trunk, fold notes).
    note: Option<String>,
}

struct App {
    variant: usize,
    source: u8, // 0 = github, 1 = jj, 2 = deep
    merge_error: bool,
    stack_focus: bool,
    open: usize,
    cursor: usize, // entry index
    last: String,
}

impl App {
    fn entries(&self) -> Vec<Entry> {
        match self.source {
            0 => pr_tree(),
            1 => jj_tree(),
            _ => deep_tree(),
        }
    }

    fn reset(&mut self) {
        self.open = match self.source {
            0 => 1,
            1 => 1,
            _ => 7,
        };
        self.cursor = self.open;
    }

    fn rows(&self) -> Vec<Row> {
        let ents = self.entries();
        match self.variant {
            0 => rows_graph(&ents, self.trunk()),
            1 => rows_indented(&ents),
            _ => rows_focused(&ents, self.open, self.trunk()),
        }
    }

    fn trunk(&self) -> &'static str {
        if self.source == 1 { "trunk()" } else { "main" }
    }

    /// Entry indices in display order.
    fn order(&self) -> Vec<usize> {
        self.rows().iter().filter_map(|r| r.glyph_entry).collect()
    }

    fn step(&mut self, down: bool) {
        let order = self.order();
        let pos = order.iter().position(|&i| i == self.open);
        let next = match pos {
            Some(p) if down => order.get(p + 1).copied(),
            Some(p) if p > 0 => order.get(p - 1).copied(),
            _ => None,
        };
        // Variant C folds forks: past the top visible row, go to the first folded child.
        let next = next.or_else(|| {
            if self.variant == 2 && !down {
                children(&self.entries(), order[0]).first().copied()
            } else {
                None
            }
        });
        match next {
            Some(i) => {
                self.open = i;
                self.cursor = i;
                self.last = format!(
                    "{} opened {}",
                    if down { "]s" } else { "[s" },
                    self.entries()[i].id
                );
            }
            None => self.last = format!("{}: no more rows", if down { "]s" } else { "[s" }),
        }
    }

    fn move_cursor(&mut self, down: bool) {
        let order = self.order();
        if let Some(p) = order.iter().position(|&i| i == self.cursor) {
            if down && p + 1 < order.len() {
                self.cursor = order[p + 1];
            } else if !down && p > 0 {
                self.cursor = order[p - 1];
            }
        } else {
            self.cursor = order[0];
        }
    }
}

fn children(ents: &[Entry], i: usize) -> Vec<usize> {
    ents.iter()
        .enumerate()
        .filter(|(_, e)| e.parent == Some(i))
        .map(|(j, _)| j)
        .collect()
}

fn root(ents: &[Entry]) -> usize {
    ents.iter().position(|e| e.parent.is_none()).unwrap()
}

/// A: like `jj log`. The first child continues the lane straight up. Each other
/// child gets a side lane, closed by a `├─╯` connector above the parent.
fn rows_graph(ents: &[Entry], trunk: &str) -> Vec<Row> {
    fn walk(ents: &[Entry], i: usize, prefix: &str, out: &mut Vec<Row>) {
        let kids = children(ents, i);
        if let Some(&first) = kids.first() {
            walk(ents, first, prefix, out);
        }
        for &side in kids.iter().skip(1) {
            walk(ents, side, &format!("{prefix}│ "), out);
            out.push(Row {
                prefix: format!("{prefix}├─╯"),
                glyph_entry: None,
                note: Some(String::new()),
            });
        }
        out.push(Row {
            prefix: prefix.to_string(),
            glyph_entry: Some(i),
            note: None,
        });
    }
    let mut out = Vec::new();
    walk(ents, root(ents), "", &mut out);
    out.push(Row {
        prefix: String::new(),
        glyph_entry: None,
        note: Some(format!("◆ {trunk}")),
    });
    out
}

/// B: a file-tree style list with the root on top.
fn rows_indented(ents: &[Entry]) -> Vec<Row> {
    fn walk(ents: &[Entry], i: usize, lead: &str, branch: &str, out: &mut Vec<Row>) {
        out.push(Row {
            prefix: format!("{lead}{branch}"),
            glyph_entry: Some(i),
            note: None,
        });
        let kids = children(ents, i);
        let child_lead = if branch.is_empty() {
            lead.to_string()
        } else if branch.starts_with('└') {
            format!("{lead}   ")
        } else {
            format!("{lead}│  ")
        };
        for (k, &c) in kids.iter().enumerate() {
            let b = if k + 1 == kids.len() { "└─ " } else { "├─ " };
            walk(ents, c, &child_lead, b, out);
        }
    }
    let mut out = Vec::new();
    walk(ents, root(ents), "", "", &mut out);
    out
}

/// C: only the open entry, its ancestors, and its descendants while they stay a
/// single line. Forks become one folded note row.
fn rows_focused(ents: &[Entry], open: usize, trunk: &str) -> Vec<Row> {
    let mut above = Vec::new();
    let mut cur = open;
    let mut fork_note = None;
    loop {
        let kids = children(ents, cur);
        match kids.len() {
            0 => break,
            1 => {
                cur = kids[0];
                above.push(cur);
            }
            _ => {
                let names: Vec<String> = kids.iter().map(|&k| ents[k].id.clone()).collect();
                fork_note = Some(format!("⑂ {} branches: {}", kids.len(), names.join(" · ")));
                break;
            }
        }
    }
    let mut out = Vec::new();
    if let Some(n) = fork_note {
        out.push(Row { prefix: String::new(), glyph_entry: None, note: Some(n) });
    }
    for &i in above.iter().rev() {
        out.push(Row { prefix: String::new(), glyph_entry: Some(i), note: None });
    }
    out.push(Row { prefix: String::new(), glyph_entry: Some(open), note: None });
    let mut p = ents[open].parent;
    while let Some(i) = p {
        out.push(Row { prefix: String::new(), glyph_entry: Some(i), note: None });
        p = ents[i].parent;
    }
    out.push(Row { prefix: String::new(), glyph_entry: None, note: Some(format!("◆ {trunk}")) });
    // Mark ancestors that have other branches.
    for r in out.iter_mut() {
        if let Some(i) = r.glyph_entry {
            let others = children(ents, i).len().saturating_sub(1);
            let on_line = r.glyph_entry != Some(open) && !above.contains(&i);
            if others > 0 && on_line {
                r.note = Some(format!(" +{others}"));
            }
        }
    }
    out
}

fn main() -> io::Result<()> {
    let mut terminal = ratatui::init();
    let mut app = App {
        variant: 0,
        source: 0,
        merge_error: false,
        stack_focus: false,
        open: 1,
        cursor: 1,
        last: "started".into(),
    };
    let mut pending: Option<char> = None;
    let result = loop {
        if let Err(e) = terminal.draw(|f| draw(f, &app)) {
            break Err(e);
        }
        let ev = match event::read() {
            Ok(ev) => ev,
            Err(e) => break Err(e),
        };
        let Event::Key(key) = ev else { continue };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        if let Some(p) = pending.take() {
            if key.code == KeyCode::Char('s') {
                app.step(p == ']');
            }
            continue;
        }
        match key.code {
            KeyCode::Char('q') => break Ok(()),
            KeyCode::Left => app.variant = (app.variant + VARIANTS.len() - 1) % VARIANTS.len(),
            KeyCode::Right => app.variant = (app.variant + 1) % VARIANTS.len(),
            KeyCode::Char('t') => {
                app.source = if app.source == 1 { 0 } else { 1 };
                app.reset();
            }
            KeyCode::Char('b') => {
                app.source = if app.source == 2 { 0 } else { 2 };
                app.reset();
            }
            KeyCode::Char('x') => app.merge_error = !app.merge_error,
            KeyCode::Char(c @ (']' | '[')) => pending = Some(c),
            KeyCode::Tab => {
                app.stack_focus = !app.stack_focus;
                app.cursor = app.open;
            }
            KeyCode::Char('j') if app.stack_focus => app.move_cursor(true),
            KeyCode::Char('k') if app.stack_focus => app.move_cursor(false),
            KeyCode::Enter if app.stack_focus => {
                app.open = app.cursor;
                app.last = format!("Enter opened {}", app.entries()[app.open].id);
            }
            _ => {}
        }
    };
    ratatui::restore();
    result
}

fn draw(f: &mut Frame, app: &App) {
    let outer = Layout::vertical([
        Constraint::Min(5),
        Constraint::Length(1),
        Constraint::Length(1),
        Constraint::Length(1),
    ])
    .split(f.area());
    let cols = Layout::horizontal([Constraint::Length(42), Constraint::Min(20)]).split(outer[0]);
    let rows = app.rows();
    let box_h = if app.merge_error { 8 } else { (rows.len() as u16 + 2).min(12) };
    let left = Layout::vertical([Constraint::Min(3), Constraint::Length(box_h)]).split(cols[0]);

    draw_files(f, app, left[0]);
    if app.merge_error {
        draw_merge_error(f, app, left[1]);
    } else {
        draw_stack(f, app, &rows, left[1]);
    }
    draw_diff(f, app, cols[1]);

    let ents = app.entries();
    f.render_widget(
        Paragraph::new(" NORMAL   ]s next  [s prev  Tab stack  S picker  y export  :q quit")
            .style(Style::default().fg(Color::Gray)),
        outer[1],
    );
    f.render_widget(
        Paragraph::new(format!(
            " state: source={} open={} cursor={} focus={} | last: {}",
            ["github", "jj", "deep"][app.source as usize],
            ents[app.open].id,
            ents[app.cursor].id,
            if app.stack_focus { "stack" } else { "diff" },
            app.last
        ))
        .style(Style::default().fg(Color::DarkGray)),
        outer[2],
    );
    let (k, name) = VARIANTS[app.variant];
    f.render_widget(
        Paragraph::new(format!(
            " ◀  {k} — {name}  ▶   PROTOTYPE  ←/→ variant · t source · b deep · x merge error · q quit"
        ))
        .style(Style::default().fg(Color::Black).bg(Color::Magenta).add_modifier(Modifier::BOLD)),
        outer[3],
    );
}

fn draw_stack(f: &mut Frame, app: &App, rows: &[Row], area: Rect) {
    let ents = app.entries();
    let inner_w = area.width.saturating_sub(2) as usize;
    let mut selected = 0;
    let items: Vec<ListItem> = rows
        .iter()
        .enumerate()
        .map(|(ri, r)| {
            let Some(i) = r.glyph_entry else {
                let text = format!("{}{}", r.prefix, r.note.clone().unwrap_or_default());
                return ListItem::new(Span::styled(text, Style::default().fg(Color::DarkGray)));
            };
            if i == app.cursor {
                selected = ri;
            }
            let e = &ents[i];
            let glyph = if i == app.open { "◉" } else { "○" };
            let mark = if e.done == e.total { "✓" } else if e.done > 0 || e.comments > 0 { "●" } else { " " };
            let c = if e.comments > 0 { format!("{}c", e.comments) } else { String::new() };
            let right = format!("{mark}{:>3}/{:<2}{:>3} ", e.done, e.total, c);
            let fold = r.note.clone().unwrap_or_default();
            let left_w = r.prefix.chars().count() + 2;
            let id_w = inner_w.saturating_sub(left_w + right.chars().count() + 2 + fold.chars().count());
            let mut id = e.id.clone();
            if id.chars().count() > id_w {
                id = id.chars().take(id_w.saturating_sub(1)).collect::<String>() + "…";
            }
            let mut style = Style::default();
            if i == app.open {
                style = style.add_modifier(Modifier::BOLD);
            }
            if e.id.starts_with('(') {
                style = style.fg(Color::Yellow);
            }
            let check = match e.checks {
                'p' => Span::styled("✓", Style::default().fg(Color::Green)),
                'f' => Span::styled("✗", Style::default().fg(Color::Red)),
                'r' => Span::styled("◌", Style::default().fg(Color::Yellow)),
                _ => Span::raw(" "),
            };
            ListItem::new(Line::from(vec![
                Span::styled(r.prefix.clone(), Style::default().fg(Color::Cyan)),
                Span::styled(format!("{glyph} "), Style::default().fg(if i == app.open { Color::Green } else { Color::Cyan })),
                Span::styled(format!("{id:<id_w$}"), style),
                Span::styled(fold, Style::default().fg(Color::DarkGray)),
                Span::raw(" "),
                Span::styled(right, style),
                check,
            ]))
        })
        .collect();
    let open_n = app.order().iter().position(|&i| i == app.open).map_or(0, |p| p + 1);
    let title = format!(" Stack · {} of {} ", open_n, app.order().len());
    let mut state = ListState::default();
    state.select(Some(selected));
    let hl = if app.stack_focus { Style::default().bg(Color::Rgb(40, 60, 90)) } else { Style::default() };
    f.render_stateful_widget(
        List::new(items).block(border(title, app.stack_focus)).highlight_style(hl),
        area,
        &mut state,
    );
}

fn draw_merge_error(f: &mut Frame, app: &App, area: Rect) {
    let at = if app.source == 1 { "kyle/parser-errors" } else { "#102" };
    let text = vec![
        Line::from(Span::styled("✗ This stack holds a merge", Style::default().fg(Color::Red).add_modifier(Modifier::BOLD))),
        Line::from(format!("  at {at} (two parents).")),
        Line::from("  The stack view cannot show it."),
        Line::from("  Review by bookmark or commit:"),
        Line::from(Span::styled("  :prs, or tuicr -r <revset>", Style::default().fg(Color::Cyan))),
    ];
    f.render_widget(
        Paragraph::new(text).wrap(Wrap { trim: false }).block(border(" Stack ".into(), false)),
        area,
    );
}

fn draw_files(f: &mut Frame, app: &App, area: Rect) {
    let e = &app.entries()[app.open];
    let items: Vec<ListItem> = (0..e.total)
        .map(|i| ListItem::new(format!("{} src/{}/file_{i}.rs", if i < e.done { "✓" } else { " " }, e.id.trim_start_matches('#').replace("kyle/", ""))))
        .collect();
    f.render_widget(List::new(items).block(border(" Files ".into(), false)), area);
}

fn draw_diff(f: &mut Frame, app: &App, area: Rect) {
    let e = &app.entries()[app.open];
    let lines = vec![
        Line::from(Span::styled(format!("{}  {}  (cumulative diff against its parent)", e.id, e.title), Style::default().add_modifier(Modifier::BOLD))),
        Line::from(""),
        Line::from(Span::styled("@@ -10,6 +10,9 @@", Style::default().fg(Color::Cyan))),
        Line::from(Span::styled("-      todo!()", Style::default().fg(Color::Red))),
        Line::from(Span::styled("+      let claims = token.claims()?;", Style::default().fg(Color::Green))),
    ];
    f.render_widget(Paragraph::new(lines).block(border(" Diff ".into(), !app.stack_focus)), area);
}

fn border(title: String, focused: bool) -> Block<'static> {
    Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(if focused { Color::Cyan } else { Color::DarkGray }))
        .title(title)
}
