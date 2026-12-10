//! Right-hand project tree panel for the active workspace.
//!
//! Lists the workspace directory lazily: only expanded directories are read,
//! `.gitignore`d entries and `.git/` are hidden, and expanded directories are
//! re-read at most every [`REFRESH_INTERVAL`] so new files show up without
//! filesystem work on every frame.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use ratatui::{
    layout::{Position, Rect},
    style::{Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use crate::theme::ThemeColors;

/// Panel width including its left border.
pub const PANEL_WIDTH: u16 = 32;
/// The panel is hidden when the main view would be narrower than this.
pub const MIN_MAIN_WIDTH: u16 = 60;
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
const MAX_ENTRIES_PER_DIR: usize = 1000;
const SCROLL_STEP: usize = 3;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
}

/// What a click on the panel asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTreeAction {
    /// The event was outside the panel; let the app handle it.
    NotHandled,
    /// Handled internally (scroll, hover, expand/collapse).
    Handled,
    /// A file was clicked; insert this workspace-relative path as a mention.
    InsertMention(String),
}

#[derive(Debug)]
pub struct FileTree {
    pub visible: bool,
    root: Option<PathBuf>,
    expanded: HashSet<PathBuf>,
    rows: Vec<TreeRow>,
    scroll: usize,
    hover: Option<usize>,
    last_refresh: Option<Instant>,
    /// Rows area from the last render (inside the border, below the title).
    rows_area: Option<Rect>,
    /// Whole panel area from the last render.
    panel_area: Option<Rect>,
}

impl Default for FileTree {
    fn default() -> Self {
        Self::new(true)
    }
}

impl FileTree {
    pub fn new(visible: bool) -> Self {
        Self {
            visible,
            root: None,
            expanded: HashSet::new(),
            rows: Vec::new(),
            scroll: 0,
            hover: None,
            last_refresh: None,
            rows_area: None,
            panel_area: None,
        }
    }

    pub fn toggle(&mut self) -> bool {
        self.visible = !self.visible;
        self.last_refresh = None;
        if !self.visible {
            self.panel_area = None;
            self.rows_area = None;
        }
        self.visible
    }

    /// Splits `area` into `(main, panel)`. `panel` is `None` when hidden or
    /// when the terminal is too narrow to fit both.
    pub fn split(&self, area: Rect) -> (Rect, Option<Rect>) {
        if !self.visible || area.width < PANEL_WIDTH + MIN_MAIN_WIDTH {
            return (area, None);
        }
        let main = Rect {
            width: area.width - PANEL_WIDTH,
            ..area
        };
        let panel = Rect {
            x: area.x + main.width,
            width: PANEL_WIDTH,
            ..area
        };
        (main, Some(panel))
    }

    pub fn rows(&self) -> &[TreeRow] {
        &self.rows
    }

    /// Points the tree at `root`, resetting state when the workspace changes.
    pub fn set_root(&mut self, root: &Path) {
        if self.root.as_deref() == Some(root) {
            return;
        }
        self.root = Some(root.to_path_buf());
        self.expanded.clear();
        self.scroll = 0;
        self.hover = None;
        self.last_refresh = None;
    }

    fn refresh_if_stale(&mut self) {
        let stale = self
            .last_refresh
            .is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL);
        if stale {
            self.refresh();
        }
    }

    pub fn refresh(&mut self) {
        self.last_refresh = Some(Instant::now());
        let Some(root) = self.root.clone() else {
            self.rows.clear();
            return;
        };
        // Forget expanded dirs that were deleted or renamed.
        self.expanded.retain(|dir| dir.is_dir());
        let mut rows = Vec::new();
        self.push_children(&root, 0, &mut rows);
        self.rows = rows;
        self.clamp_scroll();
    }

    fn push_children(&self, dir: &Path, depth: usize, rows: &mut Vec<TreeRow>) {
        for row in list_dir(dir, depth) {
            let expand = row.is_dir && self.expanded.contains(&row.path);
            let path = row.path.clone();
            rows.push(row);
            if expand {
                self.push_children(&path, depth + 1, rows);
            }
        }
    }

    fn visible_height(&self) -> usize {
        self.rows_area.map(|a| a.height as usize).unwrap_or(0)
    }

    fn clamp_scroll(&mut self) {
        let max = self.rows.len().saturating_sub(self.visible_height().max(1));
        self.scroll = self.scroll.min(max);
    }

    fn row_at(&self, position: Position) -> Option<usize> {
        let area = self.rows_area?;
        if !area.contains(position) {
            return None;
        }
        let index = self.scroll + (position.y - area.y) as usize;
        (index < self.rows.len()).then_some(index)
    }

    pub fn contains(&self, position: Position) -> bool {
        self.panel_area.is_some_and(|area| area.contains(position))
    }

    pub fn handle_mouse(&mut self, mouse: ratatui::crossterm::event::MouseEvent) -> FileTreeAction {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};
        let position = Position::new(mouse.column, mouse.row);
        if !self.contains(position) {
            self.hover = None;
            return FileTreeAction::NotHandled;
        }
        match mouse.kind {
            MouseEventKind::ScrollDown => {
                self.scroll = self.scroll.saturating_add(SCROLL_STEP);
                self.clamp_scroll();
                FileTreeAction::Handled
            }
            MouseEventKind::ScrollUp => {
                self.scroll = self.scroll.saturating_sub(SCROLL_STEP);
                FileTreeAction::Handled
            }
            MouseEventKind::Moved => {
                self.hover = self.row_at(position);
                FileTreeAction::Handled
            }
            MouseEventKind::Down(MouseButton::Left) => match self.row_at(position) {
                Some(index) => self.activate(index),
                None => FileTreeAction::Handled,
            },
            _ => FileTreeAction::Handled,
        }
    }

    fn activate(&mut self, index: usize) -> FileTreeAction {
        let Some(row) = self.rows.get(index).cloned() else {
            return FileTreeAction::Handled;
        };
        if row.is_dir {
            if !self.expanded.remove(&row.path) {
                self.expanded.insert(row.path);
            }
            self.refresh();
            return FileTreeAction::Handled;
        }
        let relative = self
            .root
            .as_deref()
            .and_then(|root| row.path.strip_prefix(root).ok())
            .unwrap_or(&row.path)
            .to_string_lossy()
            .replace('\\', "/");
        FileTreeAction::InsertMention(relative)
    }

    pub fn render(&mut self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        self.panel_area = Some(area);
        self.refresh_if_stale();

        let block = Block::default()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(colors.border))
            .style(Style::default().bg(colors.background));
        let inner = block.inner(area);
        f.render_widget(block, area);
        if inner.width < 4 || inner.height < 2 {
            self.rows_area = None;
            return;
        }

        let title = self
            .root
            .as_deref()
            .and_then(|root| root.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Project".to_string());
        let title_area = Rect { height: 1, ..inner };
        let title_line = Line::from(Span::styled(
            truncate(&format!(" {title}"), inner.width as usize),
            Style::default()
                .fg(colors.primary)
                .add_modifier(Modifier::BOLD),
        ));
        f.render_widget(Paragraph::new(title_line), title_area);

        let rows_area = Rect {
            y: inner.y + 1,
            height: inner.height - 1,
            ..inner
        };
        self.rows_area = Some(rows_area);
        self.clamp_scroll();

        if self.rows.is_empty() {
            let empty = Line::from(Span::styled(
                " (empty)",
                Style::default().fg(colors.text_weak),
            ));
            f.render_widget(Paragraph::new(empty), rows_area);
            return;
        }

        let width = rows_area.width as usize;
        let lines: Vec<Line> = self
            .rows
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(rows_area.height as usize)
            .map(|(index, row)| {
                let marker = if !row.is_dir {
                    "  "
                } else if self.expanded.contains(&row.path) {
                    "▾ "
                } else {
                    "▸ "
                };
                let suffix = if row.is_dir { "/" } else { "" };
                let text = format!(" {}{marker}{}{suffix}", "  ".repeat(row.depth), row.name);
                let mut style = if row.is_dir {
                    Style::default().fg(colors.primary)
                } else {
                    Style::default().fg(colors.text)
                };
                if self.hover == Some(index) {
                    style = style.bg(colors.background_element);
                }
                Line::from(Span::styled(pad(&truncate(&text, width), width), style))
            })
            .collect();
        f.render_widget(Paragraph::new(lines), rows_area);
    }
}

/// Lists one directory: dirs first, then files, case-insensitive by name.
fn list_dir(dir: &Path, depth: usize) -> Vec<TreeRow> {
    let walker = ignore::WalkBuilder::new(dir)
        .max_depth(Some(1))
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git")
        .build();
    let mut rows: Vec<TreeRow> = walker
        .filter_map(Result::ok)
        .filter(|entry| entry.depth() == 1)
        .take(MAX_ENTRIES_PER_DIR)
        .map(|entry| TreeRow {
            name: entry.file_name().to_string_lossy().into_owned(),
            is_dir: entry.file_type().is_some_and(|t| t.is_dir()),
            path: entry.into_path(),
            depth,
        })
        .collect();
    rows.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    rows
}

fn truncate(text: &str, width: usize) -> String {
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    let mut out = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w + 1 > width {
            break;
        }
        out.push(ch);
        used += w;
    }
    out.push('…');
    out
}

fn pad(text: &str, width: usize) -> String {
    let used = UnicodeWidthStr::width(text);
    format!("{text}{}", " ".repeat(width.saturating_sub(used)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ratatui::crossterm::event::{KeyModifiers, MouseButton, MouseEvent, MouseEventKind};
    use ratatui::{backend::TestBackend, Terminal};
    use std::fs;

    fn project() -> tempfile::TempDir {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/nested")).unwrap();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join("src/main.rs"), "").unwrap();
        fs::write(root.join("src/nested/deep.rs"), "").unwrap();
        fs::write(root.join("README.md"), "").unwrap();
        fs::write(root.join("b.txt"), "").unwrap();
        fs::write(root.join(".gitignore"), "target/\n").unwrap();
        dir
    }

    fn names(tree: &FileTree) -> Vec<String> {
        tree.rows()
            .iter()
            .map(|r| format!("{}{}", "  ".repeat(r.depth), r.name))
            .collect()
    }

    fn render(tree: &mut FileTree, width: u16, height: u16) -> String {
        let mut terminal = Terminal::new(TestBackend::new(width, height)).unwrap();
        let colors = crate::theme::Theme::load_builtin_default().get_colors(true);
        terminal
            .draw(|f| tree.render(f, f.area(), &colors))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        (0..height)
            .map(|y| {
                (0..width)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n")
    }

    fn click(x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }

    #[test]
    fn lists_dirs_first_and_hides_git_and_ignored_entries() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        tree.refresh();
        assert_eq!(names(&tree), ["src", ".gitignore", "b.txt", "README.md"]);
    }

    #[test]
    fn clicking_a_dir_expands_it_and_clicking_a_file_returns_its_path() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        // Row 0 is the title; rows start at y=1, x=1 is inside the border.
        assert_eq!(tree.handle_mouse(click(3, 1)), FileTreeAction::Handled);
        assert_eq!(
            names(&tree),
            [
                "src",
                "  nested",
                "  main.rs",
                ".gitignore",
                "b.txt",
                "README.md"
            ]
        );
        assert_eq!(
            tree.handle_mouse(click(3, 3)),
            FileTreeAction::InsertMention("src/main.rs".to_string())
        );
        // Collapse again.
        tree.handle_mouse(click(3, 1));
        assert_eq!(names(&tree).len(), 4);
    }

    #[test]
    fn renders_title_markers_and_survives_tiny_areas() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = render(&mut tree, 32, 8);
        let title = dir
            .path()
            .file_name()
            .unwrap()
            .to_string_lossy()
            .to_string();
        assert!(screen.contains(&title[..title.len().min(20)]), "{screen}");
        assert!(screen.contains("▸ src/"), "{screen}");
        assert!(screen.contains("README.md"), "{screen}");
        for (w, h) in [(1, 1), (3, 10), (32, 1), (32, 2)] {
            render(&mut tree, w, h);
        }
    }

    #[test]
    fn split_hides_panel_when_hidden_or_too_narrow() {
        let mut tree = FileTree::new(true);
        let (main, panel) = tree.split(Rect::new(0, 0, 120, 40));
        assert_eq!(main.width, 120 - PANEL_WIDTH);
        assert_eq!(panel.unwrap().x, 120 - PANEL_WIDTH);
        assert_eq!(
            tree.split(Rect::new(0, 0, PANEL_WIDTH + MIN_MAIN_WIDTH - 1, 40))
                .1,
            None
        );
        tree.toggle();
        assert_eq!(tree.split(Rect::new(0, 0, 120, 40)).1, None);
    }

    #[test]
    fn scroll_is_clamped_to_content() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 4);
        let scroll = |kind| MouseEvent {
            kind,
            column: 3,
            row: 2,
            modifiers: KeyModifiers::NONE,
        };
        for _ in 0..10 {
            tree.handle_mouse(scroll(MouseEventKind::ScrollDown));
        }
        // 4 rows, 3 visible -> max scroll 1.
        assert_eq!(tree.scroll, 1);
        tree.handle_mouse(scroll(MouseEventKind::ScrollUp));
        assert_eq!(tree.scroll, 0);
    }
}
