//! Right-hand project panel for the active workspace.
//!
//! Top: a lazy file tree. Only expanded directories are read, `.gitignore`d
//! entries and `.git/` are hidden, and expanded directories are re-read at
//! most every [`REFRESH_INTERVAL`].
//!
//! Bottom (git repos only): a Changes section in the spirit of Zed's git
//! panel — per-file stage checkboxes, a commit message box, and Commit / Push
//! buttons. All git work runs on background threads (see [`git_changes`]).
//!
//! [`git_changes`]: super::git_changes

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent},
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use super::git_changes::{self, ChangeKind, GitOp, GitSnapshot, StageState};
use crate::theme::ThemeColors;
use crate::toast::{Toast, ToastLevel};

/// Panel width including its left border.
pub const PANEL_WIDTH: u16 = 32;
/// The panel is hidden when the main view would be narrower than this.
pub const MIN_MAIN_WIDTH: u16 = 60;
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
const MAX_ENTRIES_PER_DIR: usize = 1000;
const SCROLL_STEP: usize = 3;
/// Header + at least one row + message box + hint + buttons.
const MIN_CHANGES_HEIGHT: u16 = 5;
const COMMIT_PLACEHOLDER: &str = "Commit message";
const GENERATING_PLACEHOLDER: &str = "Writing message…";
/// Icon of the "write commit message with AI" button.
pub const AI_ICON: &str = "✦";
const TOAST_SECS: u64 = 4;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
}

/// What a mouse event on the panel asks the app to do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FileTreeAction {
    /// The event was outside the panel; let the app handle it.
    NotHandled,
    /// Handled internally (scroll, hover, expand/collapse, staging, buttons).
    Handled,
    /// A file was clicked; insert this workspace-relative path as a mention.
    InsertMention(String),
    /// The commit message box was clicked; route keyboard input to it.
    FocusCommitInput,
    /// The ✦ button was clicked; ask a model to write the commit message.
    GenerateCommitMessage,
}

/// Result of a key press while the git panel has keyboard focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelKeyAction {
    Continue,
    /// Leave keyboard mode (Esc / q).
    Exit,
    /// Start typing the commit message.
    FocusCommitInput,
    /// ✦: ask a model to write the commit message.
    GenerateCommitMessage,
}

/// Result of a key press while the commit message box has focus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommitKeyAction {
    Continue,
    /// Give keyboard focus back to the app (Esc, or a commit was started).
    Blur,
}

type StatusJob = mpsc::Receiver<(PathBuf, Option<GitSnapshot>)>;
type OpJob = mpsc::Receiver<Result<String, String>>;
/// Receives an AI-written commit message (or an error to show).
pub type AiMessageJob = mpsc::Receiver<Result<String, String>>;

/// Hit areas recorded during the last render of the Changes section.
#[derive(Debug, Default, Clone, Copy)]
struct ChangesLayout {
    header_checkbox: Option<Rect>,
    list: Option<Rect>,
    input: Option<Rect>,
    ai_button: Option<Rect>,
    commit_button: Option<Rect>,
    push_button: Option<Rect>,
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
    /// Tree rows area from the last render (inside the border, below the title).
    rows_area: Option<Rect>,
    /// Whole panel area from the last render.
    panel_area: Option<Rect>,
    /// `None` until the first `git status` finishes, or when not a git repo.
    git: Option<GitSnapshot>,
    status_job: Option<StatusJob>,
    op_job: Option<(GitOp, OpJob)>,
    changes_scroll: usize,
    changes_hover: Option<usize>,
    changes_layout: ChangesLayout,
    commit_message: String,
    commit_focused: bool,
    ai_job: Option<AiMessageJob>,
    /// Keyboard mode (`ctrl+x v`): arrows select a change, keys act on it.
    panel_focused: bool,
    selected: usize,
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
            git: None,
            status_job: None,
            op_job: None,
            changes_scroll: 0,
            changes_hover: None,
            changes_layout: ChangesLayout::default(),
            commit_message: String::new(),
            commit_focused: false,
            ai_job: None,
            panel_focused: false,
            selected: 0,
        }
    }

    pub fn toggle(&mut self) -> bool {
        self.visible = !self.visible;
        self.last_refresh = None;
        if !self.visible {
            self.panel_area = None;
            self.rows_area = None;
            self.changes_layout = ChangesLayout::default();
            self.commit_focused = false;
            self.panel_focused = false;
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

    pub fn git(&self) -> Option<&GitSnapshot> {
        self.git.as_ref()
    }

    pub fn commit_message(&self) -> &str {
        &self.commit_message
    }

    pub fn set_panel_focus(&mut self, focused: bool) {
        self.panel_focused = focused;
        self.clamp_selection();
    }

    pub fn panel_focused(&self) -> bool {
        self.panel_focused
    }

    /// Whether the Changes section is on screen (git repo, panel tall enough).
    pub fn changes_visible(&self) -> bool {
        self.changes_layout.list.is_some()
    }

    fn clamp_selection(&mut self) {
        let len = self.git.as_ref().map_or(0, |g| g.changes.len());
        self.selected = self.selected.min(len.saturating_sub(1));
        // Keep the selection inside the visible window.
        let height = self
            .changes_layout
            .list
            .map_or(1, |a| a.height.max(1) as usize);
        if self.selected < self.changes_scroll {
            self.changes_scroll = self.selected;
        } else if self.selected >= self.changes_scroll + height {
            self.changes_scroll = self.selected + 1 - height;
        }
    }

    pub fn handle_panel_key(&mut self, key: KeyEvent) -> PanelKeyAction {
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return PanelKeyAction::Continue;
        }
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return PanelKeyAction::Exit,
            KeyCode::Up | KeyCode::Char('k') => {
                self.selected = self.selected.saturating_sub(1);
            }
            KeyCode::Down | KeyCode::Char('j') => {
                self.selected = self.selected.saturating_add(1);
            }
            KeyCode::Home => self.selected = 0,
            KeyCode::End => self.selected = usize::MAX,
            KeyCode::Char(' ') => self.toggle_stage(self.selected),
            KeyCode::Char('a') => self.toggle_stage_all(),
            KeyCode::Char('c') | KeyCode::Enter => return PanelKeyAction::FocusCommitInput,
            KeyCode::Char('g') => return PanelKeyAction::GenerateCommitMessage,
            KeyCode::Char('p') => self.push(),
            _ => {}
        }
        self.clamp_selection();
        PanelKeyAction::Continue
    }

    /// What to do next, shown above the buttons. Keyboard mode names keys;
    /// otherwise it names what to click.
    fn next_step_hint(&self) -> String {
        let Some(git) = &self.git else {
            return String::new();
        };
        let keys = self.panel_focused || self.commit_focused;
        if self.ai_job.is_some() {
            return "✦ writing message…".to_string();
        }
        if let Some((op, _)) = &self.op_job {
            return op.label().to_string();
        }
        let staged = git.staged_count();
        let has_message = !self.commit_message.trim().is_empty();
        let push_hint = |n: u32| {
            if keys {
                format!("p: push ↑{n}")
            } else {
                format!("click [Push ↑{n}]")
            }
        };
        if git.changes.is_empty() {
            return match (git.upstream.is_some(), git.ahead) {
                (true, 0) => "All clean".to_string(),
                (true, n) => format!("Next: {}", push_hint(n)),
                (false, _) if keys => "Next: p: publish branch".to_string(),
                (false, _) => "Next: click [Publish]".to_string(),
            };
        }
        match (staged, has_message, keys) {
            (0, _, true) => "1. space: stage file · a: all".to_string(),
            (0, _, false) => "1. tick [ ] to stage files".to_string(),
            (_, false, true) if self.commit_focused => "2. type message · Enter".to_string(),
            (_, false, true) => "2. c: write msg · g: ✦ AI".to_string(),
            (_, false, false) => "2. write message or click ✦".to_string(),
            (_, true, true) if self.commit_focused => "3. Enter: commit".to_string(),
            (_, true, true) => "3. c then Enter: commit".to_string(),
            (_, true, false) => "3. click [Commit]".to_string(),
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    pub fn ai_generating(&self) -> bool {
        self.ai_job.is_some()
    }

    /// Hands over a running AI commit-message request; its result fills the
    /// message box (replacing what was typed) or shows an error toast.
    pub fn start_ai_message(&mut self, job: AiMessageJob) {
        self.ai_job = Some(job);
    }

    /// Whether background work is in flight (the app polls faster meanwhile).
    pub fn has_pending_work(&self) -> bool {
        self.status_job.is_some() || self.op_job.is_some() || self.ai_job.is_some()
    }

    /// Applies finished background work and the periodic refresh outside of
    /// rendering, so results show up while the UI is otherwise idle. Returns
    /// whether anything visible changed (the caller should redraw).
    pub fn poll_background(&mut self) -> bool {
        if !self.visible || self.panel_area.is_none() {
            return false;
        }
        let mut changed = self.poll_jobs();
        let stale = self
            .last_refresh
            .is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL);
        if stale {
            let before = self.rows.clone();
            self.refresh();
            changed |= self.rows != before;
        }
        changed
    }

    /// Points the panel at `root`, resetting state when the workspace changes.
    pub fn set_root(&mut self, root: &Path) {
        if self.root.as_deref() == Some(root) {
            return;
        }
        self.root = Some(root.to_path_buf());
        self.expanded.clear();
        self.scroll = 0;
        self.hover = None;
        self.last_refresh = None;
        self.git = None;
        self.status_job = None;
        self.changes_scroll = 0;
        self.changes_hover = None;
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
        self.spawn_status_job();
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

    // ---- git status / operations -------------------------------------

    fn spawn_status_job(&mut self) {
        // Skip while an operation runs; its completion triggers a fresh status.
        if self.status_job.is_some() || self.op_job.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let (tx, rx) = mpsc::channel();
        self.status_job = Some(rx);
        std::thread::spawn(move || {
            let snapshot = git_changes::load_snapshot(&root);
            let _ = tx.send((root, snapshot));
        });
    }

    fn apply_status(&mut self, root: PathBuf, snapshot: Option<GitSnapshot>) {
        if self.root.as_deref() == Some(root.as_path()) {
            self.git = snapshot;
            self.clamp_changes_scroll();
            if self.panel_focused {
                self.clamp_selection();
            }
        }
    }

    fn start_op(&mut self, op: GitOp) {
        if self.op_job.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        // A status started before this op would be stale when it lands.
        self.status_job = None;
        let (tx, rx) = mpsc::channel();
        let job_op = op.clone();
        std::thread::spawn(move || {
            let _ = tx.send(git_changes::run_op(&root, &job_op));
        });
        self.op_job = Some((op, rx));
    }

    fn finish_op(&mut self, op: GitOp, result: Result<String, String>) {
        match (&op, result) {
            (GitOp::Commit(_), Ok(message)) => {
                self.commit_message.clear();
                notify(message, ToastLevel::Info);
            }
            (_, Ok(message)) if op.reports() => notify(message, ToastLevel::Info),
            (_, Ok(_)) => {}
            (_, Err(err)) => {
                let what = match op {
                    GitOp::Stage(_) => "Stage",
                    GitOp::Unstage(_) => "Unstage",
                    GitOp::Commit(_) => "Commit",
                    GitOp::Push => "Push",
                };
                notify(format!("{what} failed: {err}"), ToastLevel::Error);
            }
        }
        self.spawn_status_job();
    }

    /// Applies finished background work. Returns whether anything changed.
    fn poll_jobs(&mut self) -> bool {
        let mut changed = false;
        if let Some(rx) = &self.status_job {
            match rx.try_recv() {
                Ok((root, snapshot)) => {
                    self.status_job = None;
                    let before = self.git.clone();
                    self.apply_status(root, snapshot);
                    changed |= self.git != before;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.status_job = None,
            }
        }
        if let Some((_, rx)) = &self.op_job {
            match rx.try_recv() {
                Ok(result) => {
                    let (op, _) = self.op_job.take().expect("op job present");
                    self.finish_op(op, result);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.op_job = None;
                    changed = true;
                }
            }
        }
        if let Some(rx) = &self.ai_job {
            match rx.try_recv() {
                Ok(result) => {
                    self.ai_job = None;
                    self.finish_ai_message(result);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ai_job = None;
                    changed = true;
                }
            }
        }
        changed
    }

    fn finish_ai_message(&mut self, result: Result<String, String>) {
        match result {
            Ok(message) => self.commit_message = message,
            Err(err) => notify(
                format!("Could not write commit message: {err}"),
                ToastLevel::Error,
            ),
        }
    }

    /// Blocks until background git work finishes. Test helper.
    #[cfg(test)]
    pub(crate) fn wait_for_git(&mut self) {
        if let Some(rx) = self.ai_job.take() {
            if let Ok(result) = rx.recv() {
                self.finish_ai_message(result);
            }
        }
        if let Some((op, rx)) = self.op_job.take() {
            if let Ok(result) = rx.recv() {
                self.finish_op(op, result);
            }
        }
        if let Some(rx) = self.status_job.take() {
            if let Ok((root, snapshot)) = rx.recv() {
                self.apply_status(root, snapshot);
            }
        }
    }

    fn toggle_stage(&mut self, index: usize) {
        let Some(change) = self.git.as_ref().and_then(|g| g.changes.get(index)) else {
            return;
        };
        let mut paths = vec![change.rel.clone()];
        paths.extend(change.orig_rel.clone());
        let op = if change.stage == StageState::Staged {
            GitOp::Unstage(paths)
        } else {
            GitOp::Stage(paths)
        };
        self.start_op(op);
    }

    fn toggle_stage_all(&mut self) {
        let Some(git) = &self.git else {
            return;
        };
        if git.changes.is_empty() {
            return;
        }
        let all_staged = git.changes.iter().all(|c| c.stage == StageState::Staged);
        let paths = vec![".".to_string()];
        self.start_op(if all_staged {
            GitOp::Unstage(paths)
        } else {
            GitOp::Stage(paths)
        });
    }

    /// Starts a commit of the staged changes. Returns `false` (and explains
    /// why in a toast) when there is nothing to commit yet.
    pub fn commit(&mut self) -> bool {
        if self.op_job.is_some() {
            return false;
        }
        let message = self.commit_message.trim().to_string();
        if message.is_empty() {
            notify("Write a commit message first", ToastLevel::Warning);
            return false;
        }
        if self.git.as_ref().is_none_or(|g| g.staged_count() == 0) {
            notify(
                "Nothing staged. Tick files in Changes to stage them.",
                ToastLevel::Warning,
            );
            return false;
        }
        self.start_op(GitOp::Commit(message));
        true
    }

    pub fn push(&mut self) {
        if self.op_job.is_some() {
            return;
        }
        if let Some(git) = &self.git {
            if git.upstream.is_some() && git.ahead == 0 {
                notify("Nothing to push", ToastLevel::Info);
                return;
            }
        }
        self.start_op(GitOp::Push);
    }

    // ---- commit message input ------------------------------------------

    pub fn set_commit_focus(&mut self, focused: bool) {
        self.commit_focused = focused;
    }

    pub fn commit_input_contains(&self, position: Position) -> bool {
        self.changes_layout
            .input
            .is_some_and(|area| area.contains(position))
    }

    pub fn insert_commit_text(&mut self, text: &str) {
        let text = text.replace(['\r', '\n'], " ");
        self.commit_message.push_str(&text);
    }

    pub fn handle_commit_key(&mut self, key: KeyEvent) -> CommitKeyAction {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        match key.code {
            KeyCode::Esc => CommitKeyAction::Blur,
            KeyCode::Enter => {
                if self.commit() {
                    CommitKeyAction::Blur
                } else {
                    CommitKeyAction::Continue
                }
            }
            KeyCode::Backspace => {
                self.commit_message.pop();
                CommitKeyAction::Continue
            }
            KeyCode::Char('u') if ctrl => {
                self.commit_message.clear();
                CommitKeyAction::Continue
            }
            KeyCode::Char('w') if ctrl => {
                let trimmed = self.commit_message.trim_end();
                let cut = trimmed.rfind(' ').map_or(0, |i| i + 1);
                self.commit_message.truncate(cut);
                CommitKeyAction::Continue
            }
            KeyCode::Char(c) if !ctrl && !key.modifiers.contains(KeyModifiers::ALT) => {
                self.commit_message.push(c);
                CommitKeyAction::Continue
            }
            _ => CommitKeyAction::Continue,
        }
    }

    // ---- scrolling / hit testing ---------------------------------------

    fn visible_height(&self) -> usize {
        self.rows_area.map(|a| a.height as usize).unwrap_or(0)
    }

    fn clamp_scroll(&mut self) {
        let max = self.rows.len().saturating_sub(self.visible_height().max(1));
        self.scroll = self.scroll.min(max);
    }

    fn clamp_changes_scroll(&mut self) {
        let len = self.git.as_ref().map_or(0, |g| g.changes.len());
        let height = self
            .changes_layout
            .list
            .map_or(1, |a| a.height.max(1) as usize);
        self.changes_scroll = self.changes_scroll.min(len.saturating_sub(height));
    }

    fn row_at(&self, position: Position) -> Option<usize> {
        let area = self.rows_area?;
        if !area.contains(position) {
            return None;
        }
        let index = self.scroll + (position.y - area.y) as usize;
        (index < self.rows.len()).then_some(index)
    }

    fn change_at(&self, position: Position) -> Option<usize> {
        let area = self.changes_layout.list?;
        if !area.contains(position) {
            return None;
        }
        let index = self.changes_scroll + (position.y - area.y) as usize;
        (index < self.git.as_ref().map_or(0, |g| g.changes.len())).then_some(index)
    }

    pub fn contains(&self, position: Position) -> bool {
        self.panel_area.is_some_and(|area| area.contains(position))
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> FileTreeAction {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};
        let position = Position::new(mouse.column, mouse.row);
        if !self.contains(position) {
            self.hover = None;
            self.changes_hover = None;
            return FileTreeAction::NotHandled;
        }
        let layout = self.changes_layout;
        let hit = |area: Option<Rect>| area.is_some_and(|a| a.contains(position));
        let in_changes = hit(layout.list);
        match mouse.kind {
            MouseEventKind::ScrollDown if in_changes => {
                self.changes_scroll = self.changes_scroll.saturating_add(SCROLL_STEP);
                self.clamp_changes_scroll();
            }
            MouseEventKind::ScrollUp if in_changes => {
                self.changes_scroll = self.changes_scroll.saturating_sub(SCROLL_STEP);
            }
            MouseEventKind::ScrollDown => {
                self.scroll = self.scroll.saturating_add(SCROLL_STEP);
                self.clamp_scroll();
            }
            MouseEventKind::ScrollUp => {
                self.scroll = self.scroll.saturating_sub(SCROLL_STEP);
            }
            MouseEventKind::Moved => {
                self.hover = self.row_at(position);
                self.changes_hover = self.change_at(position);
            }
            MouseEventKind::Down(MouseButton::Left) => {
                if hit(layout.ai_button) {
                    return if self.ai_job.is_some() {
                        FileTreeAction::Handled
                    } else {
                        FileTreeAction::GenerateCommitMessage
                    };
                }
                if hit(layout.input) {
                    return FileTreeAction::FocusCommitInput;
                }
                if hit(layout.commit_button) {
                    self.commit();
                } else if hit(layout.push_button) {
                    self.push();
                } else if hit(layout.header_checkbox) {
                    self.toggle_stage_all();
                } else if in_changes {
                    return self.click_change(position);
                } else if let Some(index) = self.row_at(position) {
                    return self.activate(index);
                }
            }
            _ => {}
        }
        FileTreeAction::Handled
    }

    /// Checkbox column toggles staging; the rest of the row mentions the file.
    fn click_change(&mut self, position: Position) -> FileTreeAction {
        let Some(index) = self.change_at(position) else {
            return FileTreeAction::Handled;
        };
        let list = self.changes_layout.list.expect("list area while clicking");
        if position.x < list.x + 4 {
            self.toggle_stage(index);
            return FileTreeAction::Handled;
        }
        match self.git.as_ref().and_then(|g| g.changes.get(index)) {
            // Deleted files no longer exist, so there is nothing to mention.
            Some(change) if change.kind != ChangeKind::Deleted => {
                FileTreeAction::InsertMention(change.rel.clone())
            }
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

    // ---- rendering --------------------------------------------------------

    pub fn render(&mut self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        self.panel_area = Some(area);
        self.poll_jobs();
        self.refresh_if_stale();

        let block = Block::default()
            .borders(Borders::LEFT)
            .border_style(Style::default().fg(colors.border))
            .style(Style::default().bg(colors.background));
        let inner = block.inner(area);
        f.render_widget(block, area);
        if inner.width < 4 || inner.height < 2 {
            self.rows_area = None;
            self.changes_layout = ChangesLayout::default();
            return;
        }

        let title = self
            .root
            .as_deref()
            .and_then(|root| root.file_name())
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Project".to_string());
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate(&format!(" {title}"), inner.width as usize),
                Style::default()
                    .fg(colors.primary)
                    .add_modifier(Modifier::BOLD),
            ))),
            Rect { height: 1, ..inner },
        );

        let body = Rect {
            y: inner.y + 1,
            height: inner.height - 1,
            ..inner
        };
        let (rows_area, changes_section) = self.split_body(body);
        self.rows_area = Some(rows_area);
        self.clamp_scroll();
        self.render_tree(f, rows_area, colors);
        match changes_section {
            Some(section) => self.render_changes(f, section, colors),
            None => self.changes_layout = ChangesLayout::default(),
        }
    }

    fn render_tree(&self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        if area.height == 0 {
            return;
        }
        if self.rows.is_empty() {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    " (empty)",
                    Style::default().fg(colors.text_weak),
                ))),
                area,
            );
            return;
        }
        let width = area.width as usize;
        let lines: Vec<Line> = self
            .rows
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(area.height as usize)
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
        f.render_widget(Paragraph::new(lines), area);
    }

    /// Splits the body under the title into `(tree, changes section)`. The
    /// section takes what it needs up to half the body, and is omitted
    /// outside git repos or when the panel is too short.
    fn split_body(&self, body: Rect) -> (Rect, Option<Rect>) {
        let Some(git) = &self.git else {
            return (body, None);
        };
        if body.height < MIN_CHANGES_HEIGHT + 2 {
            return (body, None);
        }
        // header + rows + message box + hint + buttons
        let wanted = git.changes.len().max(1) as u16 + 4;
        let cap = (body.height / 2).max(MIN_CHANGES_HEIGHT);
        let height = wanted.min(cap);
        let tree = Rect {
            height: body.height - height,
            ..body
        };
        let section = Rect {
            y: body.y + tree.height,
            height,
            ..body
        };
        (tree, Some(section))
    }

    fn render_changes(&mut self, f: &mut Frame, section: Rect, colors: &ThemeColors) {
        let width = section.width as usize;
        let row = |offset: u16| Rect {
            y: section.y + offset,
            height: 1,
            ..section
        };
        let header_area = row(0);
        let list = Rect {
            y: section.y + 1,
            height: section.height - 4,
            ..section
        };
        let input_area = row(section.height - 3);
        let hint_area = row(section.height - 2);
        let buttons_area = row(section.height - 1);
        self.changes_layout = ChangesLayout {
            header_checkbox: Some(Rect {
                x: header_area.x + 2,
                width: 3,
                ..header_area
            }),
            list: Some(list),
            input: Some(input_area),
            ai_button: Some(Rect {
                x: input_area.right().saturating_sub(2),
                width: 2,
                ..input_area
            }),
            commit_button: None,
            push_button: None,
        };
        self.clamp_changes_scroll();
        let Some(git) = self.git.as_ref() else {
            return;
        };

        // Header: ─ [x] Changes (N) ─────
        let all = if git.changes.is_empty() {
            StageState::Unstaged
        } else if git.changes.iter().all(|c| c.stage == StageState::Staged) {
            StageState::Staged
        } else if git.staged_count() > 0 {
            StageState::Partial
        } else {
            StageState::Unstaged
        };
        let weak_bold = Style::default()
            .fg(colors.text_weak)
            .add_modifier(Modifier::BOLD);
        let label = format!(" Changes ({}) ", git.changes.len());
        let used = 2 + 3 + UnicodeWidthStr::width(label.as_str());
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled("─ ", weak_bold),
                Span::styled(all.checkbox(), checkbox_style(all, colors)),
                Span::styled(
                    label,
                    if self.panel_focused {
                        Style::default()
                            .fg(colors.primary)
                            .add_modifier(Modifier::BOLD)
                    } else {
                        weak_bold
                    },
                ),
                Span::styled("─".repeat(width.saturating_sub(used)), weak_bold),
            ])),
            header_area,
        );

        // File rows: " [x] M path"
        if git.changes.is_empty() {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    " No changes",
                    Style::default().fg(colors.text_weak),
                ))),
                list,
            );
        } else {
            let path_width = width.saturating_sub(7);
            let lines: Vec<Line> = git
                .changes
                .iter()
                .enumerate()
                .skip(self.changes_scroll)
                .take(list.height as usize)
                .map(|(index, change)| {
                    let hovered = self.changes_hover == Some(index)
                        || (self.panel_focused && self.selected == index);
                    let bg = |style: Style| {
                        if hovered {
                            style.bg(colors.background_element)
                        } else {
                            style
                        }
                    };
                    let mut path_style = Style::default().fg(colors.text);
                    if change.kind == ChangeKind::Deleted {
                        path_style = path_style
                            .fg(colors.text_weak)
                            .add_modifier(Modifier::CROSSED_OUT);
                    }
                    Line::from(vec![
                        Span::styled(" ", bg(Style::default())),
                        Span::styled(
                            change.stage.checkbox(),
                            bg(checkbox_style(change.stage, colors)),
                        ),
                        Span::styled(
                            format!(" {} ", change.kind.badge()),
                            bg(Style::default()
                                .fg(kind_color(change.kind, colors))
                                .add_modifier(Modifier::BOLD)),
                        ),
                        Span::styled(
                            pad(&truncate_left(&change.rel, path_width), path_width),
                            bg(path_style),
                        ),
                    ])
                })
                .collect();
            f.render_widget(Paragraph::new(lines), list);
        }

        // Commit message box with the ✦ (AI) button at its right edge.
        let field_width = width.saturating_sub(4);
        let (text, style) = if self.ai_job.is_some() {
            (
                GENERATING_PLACEHOLDER.to_string(),
                Style::default()
                    .fg(colors.text_weak)
                    .add_modifier(Modifier::ITALIC),
            )
        } else if self.commit_message.is_empty() && !self.commit_focused {
            (
                COMMIT_PLACEHOLDER.to_string(),
                Style::default().fg(colors.text_weak),
            )
        } else {
            // Keep the end (where typing happens) visible.
            (
                truncate_left(&self.commit_message, field_width.saturating_sub(1)),
                Style::default().fg(colors.text),
            )
        };
        let field_bg = if self.commit_focused {
            colors.border_focus
        } else {
            colors.background_element
        };
        let field_bg = blend_bg(field_bg, colors);
        let icon_style = if self.ai_job.is_some() {
            Style::default().fg(colors.warning)
        } else {
            Style::default()
                .fg(colors.primary)
                .add_modifier(Modifier::BOLD)
        };
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    pad(&format!(" {text}"), width.saturating_sub(2)),
                    style.bg(field_bg),
                ),
                Span::styled(format!("{AI_ICON} "), icon_style.bg(field_bg)),
            ])),
            input_area,
        );
        if self.commit_focused && self.ai_job.is_none() {
            let cursor_x = input_area.x + 1 + UnicodeWidthStr::width(text.as_str()) as u16;
            f.set_cursor_position(Position::new(
                cursor_x.min(input_area.right().saturating_sub(1)),
                input_area.y,
            ));
        }

        // Next-step hint.
        f.render_widget(
            Paragraph::new(Line::from(Span::styled(
                truncate(&format!(" {}", self.next_step_hint()), width),
                Style::default()
                    .fg(colors.info)
                    .add_modifier(Modifier::ITALIC),
            ))),
            hint_area,
        );

        // Buttons: [Commit] [Push ↑2↓1] branch   (or the running op label)
        if let Some((op, _)) = &self.op_job {
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    format!(" {}", op.label()),
                    Style::default().fg(colors.warning),
                ))),
                buttons_area,
            );
            return;
        }
        let can_commit = git.staged_count() > 0 && !self.commit_message.trim().is_empty();
        let commit_label = "[Commit]";
        let push_label = match (&git.upstream, git.ahead, git.behind) {
            (None, _, _) => "[Publish]".to_string(),
            (Some(_), ahead, behind) => {
                let mut label = "[Push".to_string();
                if ahead > 0 {
                    label.push_str(&format!(" ↑{ahead}"));
                }
                if behind > 0 {
                    label.push_str(&format!(" ↓{behind}"));
                }
                label.push(']');
                label
            }
        };
        let can_push = git.upstream.is_none() || git.ahead > 0;
        let button = |enabled: bool, color: Color| {
            if enabled {
                Style::default().fg(color).add_modifier(Modifier::BOLD)
            } else {
                Style::default().fg(colors.text_weak)
            }
        };
        let commit_w = UnicodeWidthStr::width(commit_label) as u16;
        let push_w = UnicodeWidthStr::width(push_label.as_str()) as u16;
        let x = buttons_area.x + 1;
        self.changes_layout.commit_button = Some(Rect {
            x,
            width: commit_w.min(buttons_area.width.saturating_sub(1)),
            ..buttons_area
        });
        let push_x = x + commit_w + 1;
        if push_x + push_w <= buttons_area.right() {
            self.changes_layout.push_button = Some(Rect {
                x: push_x,
                width: push_w,
                ..buttons_area
            });
        }
        let used = 1 + commit_w as usize + 1 + push_w as usize + 1;
        let branch = git.branch.as_deref().unwrap_or("detached");
        let branch = truncate(branch, width.saturating_sub(used));
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::raw(" "),
                Span::styled(commit_label, button(can_commit, colors.primary)),
                Span::raw(" "),
                Span::styled(push_label, button(can_push, colors.info)),
                Span::raw(" "),
                Span::styled(branch, Style::default().fg(colors.text_weak)),
            ])),
            buttons_area,
        );
    }
}

fn notify(message: impl Into<String>, level: ToastLevel) {
    crate::push_toast(Toast::new(
        message.into(),
        level,
        Some(Duration::from_secs(TOAST_SECS)),
    ));
}

fn kind_color(kind: ChangeKind, colors: &ThemeColors) -> Color {
    match kind {
        ChangeKind::Modified => colors.warning,
        ChangeKind::Added | ChangeKind::Untracked => colors.success,
        ChangeKind::Deleted | ChangeKind::Conflict => colors.error,
        ChangeKind::Renamed => colors.info,
    }
}

fn checkbox_style(state: StageState, colors: &ThemeColors) -> Style {
    match state {
        StageState::Staged => Style::default()
            .fg(colors.primary)
            .add_modifier(Modifier::BOLD),
        StageState::Partial => Style::default().fg(colors.primary),
        StageState::Unstaged => Style::default().fg(colors.text_weak),
    }
}

/// Transparent themes use `Color::Reset` backgrounds; keep the field visible.
fn blend_bg(color: Color, colors: &ThemeColors) -> Color {
    if color == Color::Reset {
        colors.border
    } else {
        color
    }
}

/// Keeps the end of a path (the file name) when it is too long: `…/b/c.rs`.
fn truncate_left(text: &str, width: usize) -> String {
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    if width == 0 {
        return String::new();
    }
    let mut kept: Vec<char> = Vec::new();
    let mut used = 1; // the ellipsis
    for ch in text.chars().rev() {
        let w = unicode_width::UnicodeWidthChar::width(ch).unwrap_or(0);
        if used + w > width {
            break;
        }
        kept.push(ch);
        used += w;
    }
    kept.reverse();
    format!("…{}", kept.into_iter().collect::<String>())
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
    if width == 0 {
        return String::new();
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
    use super::super::git_changes::test_support::{git, repo};
    use super::*;
    use ratatui::crossterm::event::{KeyEventKind, KeyEventState, MouseButton, MouseEventKind};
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

    /// Renders until background git work has landed.
    fn settle(tree: &mut FileTree, width: u16, height: u16) -> String {
        render(tree, width, height);
        tree.wait_for_git();
        render(tree, width, height)
    }

    fn click(x: u16, y: u16) -> MouseEvent {
        MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Left),
            column: x,
            row: y,
            modifiers: KeyModifiers::NONE,
        }
    }

    fn key(code: KeyCode) -> KeyEvent {
        KeyEvent {
            code,
            modifiers: KeyModifiers::NONE,
            kind: KeyEventKind::Press,
            state: KeyEventState::NONE,
        }
    }

    fn line_with(screen: &str, needle: &str) -> usize {
        screen
            .lines()
            .position(|l| l.contains(needle))
            .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{screen}"))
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

    #[test]
    fn non_git_workspace_has_no_changes_section() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 20);
        assert!(!screen.contains("Changes"), "{screen}");
        assert!(!screen.contains("[Commit]"), "{screen}");
    }

    #[test]
    fn changes_section_shows_checkboxes_message_box_and_buttons() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 24);
        let header = line_with(&screen, "Changes (4)");
        let lines: Vec<&str> = screen.lines().collect();
        assert!(lines[header].contains("[~]"), "{screen}");
        assert!(lines[header + 1].contains("[ ] D gone.txt"), "{screen}");
        assert!(lines[header + 2].contains("[x] R renamed.txt"), "{screen}");
        assert!(lines[header + 3].contains("[ ] M src/main.rs"), "{screen}");
        assert!(lines[header + 5].contains(COMMIT_PLACEHOLDER), "{screen}");
        assert!(lines[header + 6].contains("2. write message"), "{screen}");
        assert!(
            lines[header + 7].contains("[Commit] [Publish] main"),
            "{screen}"
        );
        // Tree entries sit above the section.
        assert!(
            lines[..header].iter().any(|l| l.contains("src/")),
            "{screen}"
        );
    }

    #[test]
    fn clicking_rows_stages_or_mentions_and_header_stages_all() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 24);
        let main_rs = line_with(&screen, "src/main.rs") as u16;

        // Path column mentions the file.
        assert_eq!(
            tree.handle_mouse(click(12, main_rs)),
            FileTreeAction::InsertMention("src/main.rs".to_string())
        );
        // Checkbox column stages it.
        assert_eq!(
            tree.handle_mouse(click(3, main_rs)),
            FileTreeAction::Handled
        );
        let screen = settle(&mut tree, 32, 24);
        assert!(screen.contains("[x] M src/main.rs"), "{screen}");

        // Header checkbox stages everything, then unstages everything.
        let header = line_with(&screen, "Changes (4)") as u16;
        tree.handle_mouse(click(4, header));
        settle(&mut tree, 32, 24);
        assert_eq!(tree.git().unwrap().staged_count(), 4);
        tree.handle_mouse(click(4, header));
        settle(&mut tree, 32, 24);
        assert_eq!(tree.git().unwrap().staged_count(), 0);
    }

    #[test]
    fn typing_a_message_and_pressing_enter_commits_staged_files() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 24);
        let input = line_with(&screen, COMMIT_PLACEHOLDER) as u16;
        assert_eq!(
            tree.handle_mouse(click(5, input)),
            FileTreeAction::FocusCommitInput
        );
        tree.set_commit_focus(true);

        // Enter with an empty message does not commit and keeps focus.
        assert_eq!(
            tree.handle_commit_key(key(KeyCode::Enter)),
            CommitKeyAction::Continue
        );
        for c in "rename filex".chars() {
            tree.handle_commit_key(key(KeyCode::Char(c)));
        }
        tree.handle_commit_key(key(KeyCode::Backspace));
        assert_eq!(tree.commit_message(), "rename file");
        assert_eq!(
            tree.handle_commit_key(key(KeyCode::Enter)),
            CommitKeyAction::Blur
        );
        tree.set_commit_focus(false);
        let screen = settle(&mut tree, 32, 24);

        // The staged rename was committed; the message box is cleared.
        assert_eq!(tree.commit_message(), "");
        assert!(screen.contains("Changes (3)"), "{screen}");
        // renamed.txt is now a normal tracked file: in the tree, not in Changes.
        assert!(tree
            .git()
            .unwrap()
            .changes
            .iter()
            .all(|c| c.rel != "renamed.txt"));
        let log = std::process::Command::new("git")
            .arg("-C")
            .arg(dir.path())
            .args(["log", "-1", "--format=%s"])
            .output()
            .unwrap();
        assert_eq!(String::from_utf8_lossy(&log.stdout).trim(), "rename file");
    }

    #[test]
    fn push_button_publishes_then_shows_ahead_count() {
        let remote = tempfile::tempdir().unwrap();
        git(remote.path(), &["init", "-q", "--bare"]);
        let dir = repo();
        git(
            dir.path(),
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 24);
        let buttons = line_with(&screen, "[Publish]") as u16;
        // "[Commit]" spans x=2..10 inside the border; "[Publish]" starts at 11.
        tree.handle_mouse(click(12, buttons));
        let screen = settle(&mut tree, 32, 24);
        assert!(screen.contains("[Push]"), "{screen}");
        assert_eq!(tree.git().unwrap().upstream.as_deref(), Some("origin/main"));

        tree.insert_commit_text("ship\nit");
        assert_eq!(tree.commit_message(), "ship it");
        assert!(tree.commit());
        let screen = settle(&mut tree, 32, 24);
        assert!(screen.contains("[Push ↑1]"), "{screen}");
    }

    #[test]
    fn ai_icon_requests_a_message_and_result_fills_the_box() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 24);
        let input = line_with(&screen, COMMIT_PLACEHOLDER);
        let line: Vec<char> = screen.lines().nth(input).unwrap().chars().collect();
        // The icon sits two cells from the right edge.
        assert_eq!(line[line.len() - 2].to_string(), AI_ICON, "{screen}");
        assert_eq!(
            tree.handle_mouse(click(30, input as u16)),
            FileTreeAction::GenerateCommitMessage
        );
        // Clicking the text part still focuses the box.
        assert_eq!(
            tree.handle_mouse(click(5, input as u16)),
            FileTreeAction::FocusCommitInput
        );

        // While a request runs, the box says so and the icon is inert.
        let (tx, rx) = mpsc::channel();
        tree.start_ai_message(rx);
        assert!(tree.has_pending_work());
        let screen = render(&mut tree, 32, 24);
        assert!(screen.contains(GENERATING_PLACEHOLDER), "{screen}");
        assert_eq!(
            tree.handle_mouse(click(30, input as u16)),
            FileTreeAction::Handled
        );

        tx.send(Ok("feat: rename old file".to_string())).unwrap();
        assert!(tree.poll_background());
        assert_eq!(tree.commit_message(), "feat: rename old file");
        assert!(!tree.ai_generating());

        // A failed request leaves the typed message alone.
        let (tx, rx) = mpsc::channel();
        tree.start_ai_message(rx);
        tx.send(Err("model offline".to_string())).unwrap();
        tree.wait_for_git();
        assert_eq!(tree.commit_message(), "feat: rename old file");
    }

    #[test]
    fn poll_background_reports_landed_status_while_idle() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        // Not rendered yet: nothing to poll.
        assert!(!tree.poll_background());
        render(&mut tree, 32, 24);
        // The first render started `git status`; wait for it to land via polling.
        let start = Instant::now();
        while !tree.poll_background() {
            assert!(
                start.elapsed() < Duration::from_secs(10),
                "status never landed"
            );
            std::thread::sleep(Duration::from_millis(20));
        }
        assert!(tree.git().is_some());
    }

    #[test]
    fn keyboard_mode_walks_through_stage_message_and_commit() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        settle(&mut tree, 32, 26);
        tree.set_panel_focus(true);
        let press = |tree: &mut FileTree, code| tree.handle_panel_key(key(code));

        // Unstage everything so the flow starts at step 1.
        assert_eq!(
            press(&mut tree, KeyCode::Char('a')),
            PanelKeyAction::Continue
        );
        settle(&mut tree, 32, 26);
        if tree.git().unwrap().staged_count() > 0 {
            press(&mut tree, KeyCode::Char('a'));
        }
        let screen = settle(&mut tree, 32, 26);
        assert_eq!(tree.git().unwrap().staged_count(), 0);
        assert!(screen.contains("1. space: stage file"), "{screen}");

        // Unstaging the rename splits it into `D old.txt` + `A renamed.txt`
        // (plain git behavior), so find src/main.rs instead of assuming a row.
        let target = tree
            .git()
            .unwrap()
            .changes
            .iter()
            .position(|c| c.rel == "src/main.rs")
            .unwrap();
        press(&mut tree, KeyCode::Down);
        for _ in 1..target {
            press(&mut tree, KeyCode::Char('j'));
        }
        assert_eq!(tree.selected, target);
        press(&mut tree, KeyCode::Char(' '));
        let screen = settle(&mut tree, 32, 26);
        assert!(screen.contains("[x] M src/main.rs"), "{screen}");
        assert!(screen.contains("2. c: write msg · g: ✦ AI"), "{screen}");

        // Moving past the end clamps to the last row.
        for _ in 0..10 {
            press(&mut tree, KeyCode::Down);
        }
        assert_eq!(tree.selected, tree.git().unwrap().changes.len() - 1);

        assert_eq!(
            press(&mut tree, KeyCode::Char('g')),
            PanelKeyAction::GenerateCommitMessage
        );
        assert_eq!(
            press(&mut tree, KeyCode::Char('c')),
            PanelKeyAction::FocusCommitInput
        );
        tree.set_commit_focus(true);
        let screen = render(&mut tree, 32, 26);
        assert!(screen.contains("2. type message · Enter"), "{screen}");
        for c in "fix main".chars() {
            tree.handle_commit_key(key(KeyCode::Char(c)));
        }
        let screen = render(&mut tree, 32, 26);
        assert!(screen.contains("3. Enter: commit"), "{screen}");
        assert_eq!(
            tree.handle_commit_key(key(KeyCode::Enter)),
            CommitKeyAction::Blur
        );
        tree.set_commit_focus(false);
        settle(&mut tree, 32, 26);
        assert!(tree
            .git()
            .unwrap()
            .changes
            .iter()
            .all(|c| c.rel != "src/main.rs"));

        assert_eq!(press(&mut tree, KeyCode::Esc), PanelKeyAction::Exit);
    }

    #[test]
    fn mouse_hints_name_what_to_click() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        // The rename is staged; no message yet.
        let screen = settle(&mut tree, 32, 26);
        assert!(screen.contains("2. write message or click ✦"), "{screen}");
        tree.insert_commit_text("msg");
        let screen = render(&mut tree, 32, 26);
        assert!(screen.contains("3. click [Commit]"), "{screen}");
    }

    #[test]
    fn long_change_paths_keep_the_file_name() {
        assert_eq!(
            // 13 cells: the ellipsis plus the 12-char file name.
            truncate_left("src/ui/components/file_tree.rs", 13),
            "…file_tree.rs"
        );
        assert_eq!(truncate_left("short.rs", 12), "short.rs");
        assert_eq!(truncate_left("abc", 0), "");
    }
}
