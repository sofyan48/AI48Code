//! Project panel for the active workspace (right side by default, resizable
//! by dragging its border).
//!
//! Top: a lazy file tree. Folder listings are cached; a folder is read when
//! first opened, and the open folders are re-read on a background thread at
//! most every [`REFRESH_INTERVAL`] (see [`tree_listing`]). `.gitignore`d
//! entries can be shown on demand, and single-child folder chains are merged
//! into one row. Rows carry git status badges, and files the agent edited
//! this run are marked with ✦ and revealed automatically. In keyboard mode
//! (`ctrl+x p`) the tree is walked with `j/k`, folders open with `h/l`,
//! `Enter` mentions the row, and `/` fuzzy-finds any path.
//!
//! Bottom (git repos only): a Changes section in the spirit of Zed's git
//! panel — per-file stage checkboxes, diffs, discard, a commit message box,
//! and Commit / Push buttons; the title shows the branch with fetch and pull.
//! All git work runs on background threads (see [`git_changes`]).
//!
//! [`git_changes`]: super::git_changes
//! [`tree_listing`]: super::tree_listing

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use ratatui::{
    crossterm::event::{KeyCode, KeyEvent, KeyModifiers, MouseEvent},
    layout::{Position, Rect},
    style::{Color, Modifier, Style},
    text::{Line, Span},
    widgets::{Block, Borders, Clear, Paragraph},
    Frame,
};
use unicode_width::UnicodeWidthStr;

use super::git_changes::{self, ChangeKind, ChangeRow, GitOp, GitSnapshot, StageState};
use super::tree_listing::{self, insert_ancestors, DirListing, IndexEntry, ListOptions};
use crate::theme::ThemeColors;
use crate::toast::{Toast, ToastLevel};

/// Default panel width, including its border.
pub const PANEL_WIDTH: u16 = 40;
/// Narrowest the panel gets (by dragging, config, or a small terminal).
pub const MIN_PANEL_WIDTH: u16 = 20;
pub const MAX_PANEL_WIDTH: u16 = 100;
/// The main view keeps at least this many columns; the panel shrinks (and
/// below [`MIN_PANEL_WIDTH`] hides) to make room.
pub const MIN_MAIN_WIDTH: u16 = 60;
const REFRESH_INTERVAL: Duration = Duration::from_secs(2);
/// Largest diff shown in the diff view.
const MAX_DIFF_BYTES: usize = 256 * 1024;
const SCROLL_STEP: usize = 3;
/// Header + at least one row + message box + hint + buttons.
const MIN_CHANGES_HEIGHT: u16 = 5;
const COMMIT_PLACEHOLDER: &str = "Commit message";
const GENERATING_PLACEHOLDER: &str = "Writing message…";
/// Icon of the "write commit message with AI" button.
pub const AI_ICON: &str = "✦";
const TOAST_SECS: u64 = 4;
/// The filter index is rebuilt when opened after this long.
const INDEX_TTL: Duration = Duration::from_secs(10);
const MAX_FILTER_RESULTS: usize = 200;
/// Marks files (and folders containing files) the agent edited this run.
pub const AGENT_ICON: &str = "✦";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TreeRow {
    /// For a merged folder chain (`a/b/c`), the deepest folder.
    pub path: PathBuf,
    pub name: String,
    pub depth: usize,
    pub is_dir: bool,
    /// Hidden by `.gitignore` (listed only while ignored files are shown).
    pub ignored: bool,
    /// Non-zero for the "… N more" row closing a capped folder.
    pub omitted: usize,
}

impl TreeRow {
    fn entry(path: PathBuf, name: String, depth: usize, is_dir: bool) -> Self {
        Self {
            path,
            name,
            depth,
            is_dir,
            ignored: false,
            omitted: 0,
        }
    }
}

/// Which side of the screen the panel sits on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelPosition {
    Left,
    #[default]
    Right,
}

impl PanelPosition {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Right => "right",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "left" => Some(Self::Left),
            "right" => Some(Self::Right),
            _ => None,
        }
    }
}

/// A panel setting the user changed; the app stores it in the prefs DB.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelPrefChange {
    /// Width after dragging the border.
    Width(u16),
    ShowIgnored(bool),
    /// Open folders of a workspace, relative to its root.
    Expanded {
        root: PathBuf,
        dirs: Vec<String>,
    },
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
    /// Keyboard input should go to this section (for example a diff opened
    /// by right-clicking a change).
    FocusPanel(PanelSection),
}

/// Which part of the panel keyboard mode drives. `Tab` switches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PanelSection {
    /// The file tree (`ctrl+x p`).
    #[default]
    Tree,
    /// The git Changes section (`ctrl+x v`).
    Changes,
}

/// Result of a key press while the panel has keyboard focus.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PanelKeyAction {
    Continue,
    /// Leave keyboard mode (Esc / q).
    Exit,
    /// Insert this workspace-relative path (folders end in `/`) as a
    /// mention; `close` leaves keyboard mode afterwards.
    InsertMention {
        path: String,
        close: bool,
    },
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
type IndexJob = mpsc::Receiver<(PathBuf, bool, Vec<IndexEntry>)>;
type DiffJob = mpsc::Receiver<(String, Result<String, String>)>;

/// Folder listings re-read in the background.
struct TreeRefresh {
    root: PathBuf,
    opts: ListOptions,
    listings: Vec<(PathBuf, Option<DirListing>)>,
}
type TreeJob = mpsc::Receiver<TreeRefresh>;

/// Diff of one changed file, drawn over the main view.
#[derive(Debug)]
struct DiffView {
    rel: String,
    /// `None` while loading.
    lines: Option<Vec<String>>,
    scroll: usize,
}

/// The `/` fuzzy filter. While open, its matches replace the tree rows.
#[derive(Debug, Default)]
struct Filter {
    query: String,
    rows: Vec<TreeRow>,
}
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

/// Clickable parts of the title row.
#[derive(Debug, Default, Clone, Copy)]
struct TitleLayout {
    pull: Option<Rect>,
    fetch: Option<Rect>,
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
    /// Keyboard mode (`ctrl+x p` / `ctrl+x v`).
    panel_focused: bool,
    section: PanelSection,
    /// Selected change in the Changes section.
    selected: usize,
    /// Selected row of the tree (or of the filter results).
    cursor: usize,
    filter: Option<Filter>,
    index: Vec<IndexEntry>,
    index_built: Option<(PathBuf, Instant)>,
    index_job: Option<IndexJob>,
    /// Git status keyed by root-relative path, and the folders containing
    /// those changes.
    git_files: HashMap<String, ChangeKind>,
    git_dirs: HashSet<String>,
    /// Files the agent wrote or edited this run, and their parent folders.
    agent_files: HashSet<String>,
    agent_dirs: HashSet<String>,
    /// Agent edits reported before the root was known.
    pending_agent_paths: Vec<PathBuf>,
    /// Cached folder listings, keyed by folder path.
    listings: HashMap<PathBuf, DirListing>,
    list_opts: ListOptions,
    tree_job: Option<TreeJob>,
    width: u16,
    position: PanelPosition,
    /// Dragging the panel border.
    resizing: bool,
    pref_changes: Vec<PanelPrefChange>,
    title_layout: TitleLayout,
    diff: Option<DiffView>,
    diff_job: Option<DiffJob>,
    diff_area: Option<Rect>,
    /// Change waiting for `y` to be discarded.
    confirm_discard: Option<ChangeRow>,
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
            section: PanelSection::default(),
            selected: 0,
            cursor: 0,
            filter: None,
            index: Vec::new(),
            index_built: None,
            index_job: None,
            git_files: HashMap::new(),
            git_dirs: HashSet::new(),
            agent_files: HashSet::new(),
            agent_dirs: HashSet::new(),
            pending_agent_paths: Vec::new(),
            listings: HashMap::new(),
            list_opts: ListOptions::default(),
            tree_job: None,
            width: PANEL_WIDTH,
            position: PanelPosition::default(),
            resizing: false,
            pref_changes: Vec::new(),
            title_layout: TitleLayout::default(),
            diff: None,
            diff_job: None,
            diff_area: None,
            confirm_discard: None,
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
            self.filter = None;
            self.close_diff();
            self.resizing = false;
        }
        self.visible
    }

    /// Splits `area` into `(main, panel)`. The panel shrinks to leave the
    /// main view [`MIN_MAIN_WIDTH`] columns, and is `None` when hidden or
    /// when even [`MIN_PANEL_WIDTH`] does not fit.
    pub fn split(&self, area: Rect) -> (Rect, Option<Rect>) {
        let width = self.width.min(area.width.saturating_sub(MIN_MAIN_WIDTH));
        if !self.visible || width < MIN_PANEL_WIDTH {
            return (area, None);
        }
        let rest = area.width - width;
        match self.position {
            PanelPosition::Right => (
                Rect {
                    width: rest,
                    ..area
                },
                Some(Rect {
                    x: area.x + rest,
                    width,
                    ..area
                }),
            ),
            PanelPosition::Left => (
                Rect {
                    x: area.x + width,
                    width: rest,
                    ..area
                },
                Some(Rect { width, ..area }),
            ),
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }

    pub fn set_width(&mut self, width: u16) {
        self.width = width.clamp(MIN_PANEL_WIDTH, MAX_PANEL_WIDTH);
    }

    pub fn position(&self) -> PanelPosition {
        self.position
    }

    pub fn set_position(&mut self, position: PanelPosition) {
        self.position = position;
    }

    pub fn show_ignored(&self) -> bool {
        self.list_opts.show_ignored
    }

    /// Shows or hides `.gitignore`d entries; re-lists the open folders.
    pub fn set_show_ignored(&mut self, show: bool) {
        if self.list_opts.show_ignored == show {
            return;
        }
        self.list_opts.show_ignored = show;
        self.relist();
    }

    /// Merges single-child folder chains into one row (on by default).
    pub fn set_compact_folders(&mut self, compact: bool) {
        if self.list_opts.compact == compact {
            return;
        }
        self.list_opts.compact = compact;
        self.relist();
    }

    fn relist(&mut self) {
        self.listings.clear();
        self.tree_job = None;
        self.index.clear();
        self.index_built = None;
        self.index_job = None;
        if self.root.is_some() {
            self.rebuild_rows();
        }
        self.update_filter();
    }

    fn toggle_show_ignored(&mut self) {
        let show = !self.list_opts.show_ignored;
        self.set_show_ignored(show);
        self.pref_changes.push(PanelPrefChange::ShowIgnored(show));
        notify(
            if show {
                "Showing ignored files"
            } else {
                "Hiding ignored files"
            },
            ToastLevel::Info,
        );
    }

    /// Settings changed from inside the panel since the last call.
    pub fn take_pref_changes(&mut self) -> Vec<PanelPrefChange> {
        std::mem::take(&mut self.pref_changes)
    }

    /// Re-opens folders saved for this workspace (root-relative paths).
    pub fn restore_expanded<I: IntoIterator<Item = String>>(&mut self, dirs: I) {
        let Some(root) = self.root.clone() else {
            return;
        };
        for dir in dirs {
            if !dir.is_empty() && !dir.contains("..") {
                self.expanded.insert(root.join(dir));
            }
        }
        self.last_refresh = None;
    }

    fn note_expanded_changed(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut dirs: Vec<String> = self
            .expanded
            .iter()
            .filter_map(|dir| self.rel_of(dir))
            .filter(|rel| !rel.is_empty())
            .collect();
        dirs.sort();
        self.pref_changes
            .retain(|change| !matches!(change, PanelPrefChange::Expanded { .. }));
        self.pref_changes
            .push(PanelPrefChange::Expanded { root, dirs });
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
        if !focused {
            self.filter = None;
            self.confirm_discard = None;
            self.close_diff();
            self.clamp_scroll();
        }
        self.clamp_selection();
        self.clamp_cursor();
    }

    /// Enters keyboard mode on `section`.
    pub fn focus_section(&mut self, section: PanelSection) {
        self.section = section;
        self.set_panel_focus(true);
    }

    pub fn section(&self) -> PanelSection {
        self.section
    }

    /// Keyboard mode is driving the Changes section.
    fn changes_keyboard(&self) -> bool {
        self.panel_focused && self.section == PanelSection::Changes
    }

    /// Keyboard mode is driving the tree.
    fn tree_keyboard(&self) -> bool {
        self.panel_focused && self.section == PanelSection::Tree
    }

    pub fn filter_open(&self) -> bool {
        self.filter.is_some()
    }

    /// Paste into the `/` filter.
    pub fn insert_filter_text(&mut self, text: &str) {
        if let Some(filter) = &mut self.filter {
            filter.query.push_str(&text.replace(['\r', '\n'], ""));
            self.update_filter();
        }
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
        if self.diff.is_some() {
            self.handle_diff_key(key);
            return PanelKeyAction::Continue;
        }
        if let Some(change) = self.confirm_discard.take() {
            if key.code == KeyCode::Char('y') && key.modifiers.is_empty() {
                self.start_op(GitOp::Discard(change));
            }
            return PanelKeyAction::Continue;
        }
        if self.filter.is_some() {
            return self.handle_filter_key(key);
        }
        if key
            .modifiers
            .intersects(KeyModifiers::CONTROL | KeyModifiers::ALT)
        {
            return PanelKeyAction::Continue;
        }
        if matches!(key.code, KeyCode::Tab | KeyCode::BackTab) {
            self.switch_section();
            return PanelKeyAction::Continue;
        }
        match self.section {
            PanelSection::Tree => self.handle_tree_key(key),
            PanelSection::Changes => self.handle_changes_key(key),
        }
    }

    fn switch_section(&mut self) {
        self.section = match self.section {
            PanelSection::Tree if self.git.is_some() => PanelSection::Changes,
            PanelSection::Tree => {
                notify("Not a git repository", ToastLevel::Info);
                PanelSection::Tree
            }
            PanelSection::Changes => PanelSection::Tree,
        };
        self.clamp_selection();
        self.clamp_cursor();
    }

    fn handle_changes_key(&mut self, key: KeyEvent) -> PanelKeyAction {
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
            KeyCode::Char('f') => self.fetch(),
            KeyCode::Char('u') => self.pull(),
            KeyCode::Char('d') => self.open_diff(self.selected),
            KeyCode::Char('x') => {
                self.confirm_discard = self
                    .git
                    .as_ref()
                    .and_then(|g| g.changes.get(self.selected))
                    .cloned();
            }
            _ => {}
        }
        self.clamp_selection();
        PanelKeyAction::Continue
    }

    // ---- diff view -----------------------------------------------------------

    pub fn diff_open(&self) -> bool {
        self.diff.is_some()
    }

    /// Opens the diff of change `index` (loaded on a background thread).
    fn open_diff(&mut self, index: usize) {
        let Some(change) = self
            .git
            .as_ref()
            .and_then(|g| g.changes.get(index))
            .cloned()
        else {
            return;
        };
        let Some(root) = self.root.clone() else {
            return;
        };
        self.diff = Some(DiffView {
            rel: change.rel.clone(),
            lines: None,
            scroll: 0,
        });
        let (tx, rx) = mpsc::channel();
        self.diff_job = Some(rx);
        std::thread::spawn(move || {
            let diff = git_changes::file_diff(&root, &change, MAX_DIFF_BYTES);
            let _ = tx.send((change.rel, diff));
        });
    }

    fn close_diff(&mut self) {
        self.diff = None;
        self.diff_job = None;
        self.diff_area = None;
    }

    fn apply_diff(&mut self, rel: String, result: Result<String, String>) {
        let Some(diff) = self.diff.as_mut().filter(|d| d.rel == rel) else {
            return;
        };
        let lines = match result {
            Ok(text) if text.trim().is_empty() => vec!["(no textual changes)".to_string()],
            Ok(text) => text.lines().map(|l| l.replace('\t', "    ")).collect(),
            Err(err) => vec![format!("Could not load diff: {err}")],
        };
        diff.lines = Some(lines);
    }

    fn diff_page(&self) -> usize {
        self.diff_area
            .map_or(10, |a| a.height.saturating_sub(2).max(1) as usize)
    }

    fn scroll_diff(&mut self, delta: isize) {
        let page = self.diff_page();
        let Some(diff) = self.diff.as_mut() else {
            return;
        };
        let len = diff.lines.as_ref().map_or(0, Vec::len);
        let max = len.saturating_sub(page);
        diff.scroll = diff.scroll.saturating_add_signed(delta).min(max);
    }

    fn handle_diff_key(&mut self, key: KeyEvent) {
        let page = self.diff_page() as isize;
        match key.code {
            KeyCode::Esc | KeyCode::Char('q' | 'd') => self.close_diff(),
            KeyCode::Down | KeyCode::Char('j') => self.scroll_diff(1),
            KeyCode::Up | KeyCode::Char('k') => self.scroll_diff(-1),
            KeyCode::PageDown | KeyCode::Char(' ') => self.scroll_diff(page),
            KeyCode::PageUp => self.scroll_diff(-page),
            KeyCode::Home | KeyCode::Char('g') => self.scroll_diff(isize::MIN / 2),
            KeyCode::End | KeyCode::Char('G') => self.scroll_diff(isize::MAX / 2),
            _ => {}
        }
    }

    /// What to do next, shown above the buttons. Keyboard mode names keys;
    /// otherwise it names what to click.
    fn next_step_hint(&self) -> String {
        let Some(git) = &self.git else {
            return String::new();
        };
        let keys = self.changes_keyboard() || self.commit_focused;
        if let Some(change) = &self.confirm_discard {
            let name = change.rel.rsplit('/').next().unwrap_or(&change.rel);
            return format!("Discard {name}? y: yes · any key: no");
        }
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
        if git.changes.is_empty() && git.upstream.is_some() && git.behind > 0 {
            return if keys {
                format!("Next: u: pull ↓{}", git.behind)
            } else {
                format!("Next: click ↓{} to pull", git.behind)
            };
        }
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
        self.status_job.is_some()
            || self.op_job.is_some()
            || self.ai_job.is_some()
            || self.index_job.is_some()
            || self.tree_job.is_some()
            || self.diff_job.is_some()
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

    /// Points the panel at `root`, resetting state when the workspace
    /// changes. Returns whether it changed (the caller may restore the
    /// folders saved for it with [`Self::restore_expanded`]).
    pub fn set_root(&mut self, root: &Path) -> bool {
        if self.root.as_deref() == Some(root) {
            return false;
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
        self.cursor = 0;
        self.filter = None;
        self.index.clear();
        self.index_built = None;
        self.index_job = None;
        self.git_files.clear();
        self.git_dirs.clear();
        self.agent_files.clear();
        self.agent_dirs.clear();
        self.listings.clear();
        self.tree_job = None;
        self.close_diff();
        self.confirm_discard = None;
        for path in std::mem::take(&mut self.pending_agent_paths) {
            self.mark_agent_edit(&path);
        }
        true
    }

    fn refresh_if_stale(&mut self) {
        let stale = self
            .last_refresh
            .is_none_or(|at| at.elapsed() >= REFRESH_INTERVAL);
        if stale {
            self.refresh();
        }
    }

    /// Rebuilds the rows from cached listings and starts a background
    /// re-read of the open folders plus a fresh `git status`.
    pub fn refresh(&mut self) {
        self.last_refresh = Some(Instant::now());
        if self.root.is_none() {
            self.rows.clear();
            return;
        }
        self.rebuild_rows();
        self.spawn_tree_job();
        self.spawn_status_job();
    }

    /// Rows from the cached listings. A folder without a listing yet (just
    /// opened) is read here, so opening shows its contents immediately.
    fn rebuild_rows(&mut self) {
        let Some(root) = self.root.clone() else {
            self.rows.clear();
            return;
        };
        let mut rows = Vec::new();
        self.push_children(&root, 0, &mut rows);
        self.rows = rows;
        self.clamp_cursor();
        self.clamp_scroll();
    }

    fn push_children(&mut self, dir: &Path, depth: usize, rows: &mut Vec<TreeRow>) {
        if !self.listings.contains_key(dir) {
            match tree_listing::list_dir(dir, self.list_opts) {
                Some(listing) => {
                    self.listings.insert(dir.to_path_buf(), listing);
                }
                None => {
                    // Deleted or renamed: forget that it was open.
                    if self.expanded.remove(dir) {
                        self.note_expanded_changed();
                    }
                    return;
                }
            }
        }
        let listing = self.listings[dir].clone();
        for entry in listing.entries {
            let open = entry.is_dir && self.expanded.contains(&entry.path);
            let path = entry.path.clone();
            rows.push(TreeRow {
                path: entry.path,
                name: entry.name,
                depth,
                is_dir: entry.is_dir,
                ignored: entry.ignored,
                omitted: 0,
            });
            if open {
                self.push_children(&path, depth + 1, rows);
            }
        }
        if listing.omitted > 0 {
            rows.push(TreeRow {
                omitted: listing.omitted,
                ..TreeRow::entry(dir.to_path_buf(), String::new(), depth, false)
            });
        }
    }

    /// Re-reads the root and the open folders on a background thread.
    fn spawn_tree_job(&mut self) {
        if self.tree_job.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut dirs = vec![root.clone()];
        dirs.extend(
            self.rows
                .iter()
                .filter(|row| row.is_dir && self.expanded.contains(&row.path))
                .map(|row| row.path.clone()),
        );
        let opts = self.list_opts;
        let (tx, rx) = mpsc::channel();
        self.tree_job = Some(rx);
        std::thread::spawn(move || {
            let listings = dirs
                .into_iter()
                .map(|dir| {
                    let listing = tree_listing::list_dir(&dir, opts);
                    (dir, listing)
                })
                .collect();
            let _ = tx.send(TreeRefresh {
                root,
                opts,
                listings,
            });
        });
    }

    fn apply_tree_refresh(&mut self, refresh: TreeRefresh) -> bool {
        if self.root.as_deref() != Some(refresh.root.as_path()) || refresh.opts != self.list_opts {
            return false;
        }
        let mut forgot = false;
        for (dir, listing) in refresh.listings {
            match listing {
                Some(listing) => {
                    self.listings.insert(dir, listing);
                }
                None => {
                    self.listings.remove(&dir);
                    forgot |= self.expanded.remove(&dir);
                }
            }
        }
        if forgot {
            self.note_expanded_changed();
        }
        let before = std::mem::take(&mut self.rows);
        self.rebuild_rows();
        self.rows != before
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
            self.git_files.clear();
            self.git_dirs.clear();
            for change in self.git.iter().flat_map(|g| &g.changes) {
                self.git_files.insert(change.rel.clone(), change.kind);
                insert_ancestors(&mut self.git_dirs, &change.rel);
            }
            if self.git.is_none() && self.section == PanelSection::Changes {
                self.section = PanelSection::Tree;
            }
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
                notify(format!("{} failed: {err}", op.name()), ToastLevel::Error);
            }
        }
        if matches!(op, GitOp::Discard(_) | GitOp::Pull) {
            // Files changed on disk.
            self.listings.clear();
            self.rebuild_rows();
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
        if let Some(rx) = &self.index_job {
            match rx.try_recv() {
                Ok((root, show_ignored, entries)) => {
                    self.index_job = None;
                    self.apply_index(root, show_ignored, entries);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.index_job = None,
            }
        }
        if let Some(rx) = &self.tree_job {
            match rx.try_recv() {
                Ok(refresh) => {
                    self.tree_job = None;
                    changed |= self.apply_tree_refresh(refresh);
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.tree_job = None,
            }
        }
        if let Some(rx) = &self.diff_job {
            match rx.try_recv() {
                Ok((rel, result)) => {
                    self.diff_job = None;
                    self.apply_diff(rel, result);
                    changed = true;
                }
                Err(mpsc::TryRecvError::Empty) => {}
                Err(mpsc::TryRecvError::Disconnected) => self.diff_job = None,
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
        if let Some(rx) = self.index_job.take() {
            if let Ok((root, show_ignored, entries)) = rx.recv() {
                self.apply_index(root, show_ignored, entries);
            }
        }
        if let Some(rx) = self.tree_job.take() {
            if let Ok(refresh) = rx.recv() {
                self.apply_tree_refresh(refresh);
            }
        }
        if let Some(rx) = self.diff_job.take() {
            if let Ok((rel, result)) = rx.recv() {
                self.apply_diff(rel, result);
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

    pub fn fetch(&mut self) {
        if self.git.is_some() {
            self.start_op(GitOp::Fetch);
        }
    }

    pub fn pull(&mut self) {
        let Some(git) = &self.git else {
            return;
        };
        if git.upstream.is_none() {
            notify(
                "This branch has no upstream to pull from",
                ToastLevel::Warning,
            );
            return;
        }
        self.start_op(GitOp::Pull);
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
        let max = self
            .view_rows()
            .len()
            .saturating_sub(self.visible_height().max(1));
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
        (index < self.view_rows().len()).then_some(index)
    }

    fn change_at(&self, position: Position) -> Option<usize> {
        let area = self.changes_layout.list?;
        if !area.contains(position) {
            return None;
        }
        let index = self.changes_scroll + (position.y - area.y) as usize;
        (index < self.git.as_ref().map_or(0, |g| g.changes.len())).then_some(index)
    }

    /// The panel, or the diff view drawn over the main area.
    pub fn contains(&self, position: Position) -> bool {
        self.panel_area.is_some_and(|area| area.contains(position))
            || self.diff_area.is_some_and(|area| area.contains(position))
    }

    /// The column of the border, which can be dragged to resize.
    fn resize_handle(&self) -> Option<u16> {
        let area = self.panel_area?;
        Some(match self.position {
            PanelPosition::Right => area.x,
            PanelPosition::Left => area.right().saturating_sub(1),
        })
    }

    pub fn handle_mouse(&mut self, mouse: MouseEvent) -> FileTreeAction {
        use ratatui::crossterm::event::{MouseButton, MouseEventKind};
        let position = Position::new(mouse.column, mouse.row);
        if self.resizing {
            match mouse.kind {
                MouseEventKind::Drag(_) => {
                    if let Some(area) = self.panel_area {
                        let width = match self.position {
                            PanelPosition::Right => area.right().saturating_sub(mouse.column),
                            PanelPosition::Left => (mouse.column + 1).saturating_sub(area.x),
                        };
                        self.set_width(width);
                    }
                }
                MouseEventKind::Up(_) => {
                    self.resizing = false;
                    self.pref_changes
                        .retain(|change| !matches!(change, PanelPrefChange::Width(_)));
                    self.pref_changes.push(PanelPrefChange::Width(self.width));
                }
                _ => {}
            }
            return FileTreeAction::Handled;
        }
        if !self.contains(position) {
            self.hover = None;
            self.changes_hover = None;
            return FileTreeAction::NotHandled;
        }
        if self.diff_area.is_some_and(|area| area.contains(position)) {
            match mouse.kind {
                MouseEventKind::ScrollDown => self.scroll_diff(SCROLL_STEP as isize),
                MouseEventKind::ScrollUp => self.scroll_diff(-(SCROLL_STEP as isize)),
                _ => {}
            }
            return FileTreeAction::Handled;
        }
        if mouse.kind == MouseEventKind::Down(MouseButton::Left)
            && self.resize_handle() == Some(mouse.column)
        {
            self.resizing = true;
            return FileTreeAction::Handled;
        }
        let layout = self.changes_layout;
        let hit = |area: Option<Rect>| area.is_some_and(|a| a.contains(position));
        let in_changes = hit(layout.list);
        match mouse.kind {
            // Right-click on a change opens its diff.
            MouseEventKind::Down(MouseButton::Right) if in_changes => {
                if let Some(index) = self.change_at(position) {
                    self.selected = index;
                    self.open_diff(index);
                    return FileTreeAction::FocusPanel(PanelSection::Changes);
                }
            }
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
            // Right-click, shift+click, or alt+click mentions any row,
            // folders included (a plain click on a folder opens it).
            MouseEventKind::Down(MouseButton::Right) => {
                if let Some(index) = self.row_at(position) {
                    self.cursor = index;
                    return self.mention_action(index);
                }
            }
            MouseEventKind::Down(MouseButton::Left)
                if mouse
                    .modifiers
                    .intersects(KeyModifiers::SHIFT | KeyModifiers::ALT)
                    && self.row_at(position).is_some() =>
            {
                let index = self.row_at(position).expect("row under the click");
                self.cursor = index;
                return self.mention_action(index);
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
                if hit(self.title_layout.fetch) {
                    self.fetch();
                } else if hit(self.title_layout.pull) {
                    self.pull();
                } else if hit(layout.commit_button) {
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

    /// Plain click: folders open/close (or, in filter results, are revealed
    /// in the tree); files are mentioned.
    fn activate(&mut self, index: usize) -> FileTreeAction {
        let Some(row) = self.view_rows().get(index).cloned() else {
            return FileTreeAction::Handled;
        };
        self.cursor = index;
        if row.omitted > 0 {
            return FileTreeAction::Handled;
        }
        if row.is_dir {
            if self.filter.is_some() {
                self.reveal_filter_row(index);
            } else {
                self.toggle_dir(&row.path);
            }
            return FileTreeAction::Handled;
        }
        self.mention_action(index)
    }

    fn mention_action(&self, index: usize) -> FileTreeAction {
        match self.mention_path(index) {
            Some(path) => FileTreeAction::InsertMention(path),
            None => FileTreeAction::Handled,
        }
    }

    /// Workspace-relative mention text for a visible row; folders end in `/`.
    fn mention_path(&self, index: usize) -> Option<String> {
        let row = self.view_rows().get(index).filter(|row| row.omitted == 0)?;
        let mut rel = self.rel_of(&row.path)?;
        if rel.is_empty() {
            return None;
        }
        if row.is_dir {
            rel.push('/');
        }
        Some(rel)
    }

    fn toggle_dir(&mut self, path: &Path) {
        if !self.expanded.remove(path) {
            self.expanded.insert(path.to_path_buf());
        }
        self.note_expanded_changed();
        self.rebuild_rows();
    }

    // ---- tree keyboard navigation ----------------------------------------

    fn handle_tree_key(&mut self, key: KeyEvent) -> PanelKeyAction {
        let page = self.visible_height().max(1);
        match key.code {
            KeyCode::Esc | KeyCode::Char('q') => return PanelKeyAction::Exit,
            KeyCode::Up | KeyCode::Char('k') => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down | KeyCode::Char('j') => self.cursor = self.cursor.saturating_add(1),
            KeyCode::PageUp => self.cursor = self.cursor.saturating_sub(page),
            KeyCode::PageDown => self.cursor = self.cursor.saturating_add(page),
            KeyCode::Home => self.cursor = 0,
            KeyCode::End => self.cursor = usize::MAX,
            KeyCode::Right | KeyCode::Char('l') => self.expand_or_descend(),
            KeyCode::Left | KeyCode::Char('h') => self.collapse_or_ascend(),
            KeyCode::Enter | KeyCode::Char(' ') => {
                if let Some(path) = self.mention_path(self.cursor) {
                    return PanelKeyAction::InsertMention {
                        path,
                        close: key.code == KeyCode::Enter,
                    };
                }
            }
            KeyCode::Char('/') => self.open_filter(),
            KeyCode::Char('i') => self.toggle_show_ignored(),
            _ => {}
        }
        self.clamp_cursor();
        PanelKeyAction::Continue
    }

    /// `l`: open a closed folder, or step into an open one.
    fn expand_or_descend(&mut self) {
        let Some(row) = self.rows.get(self.cursor).cloned() else {
            return;
        };
        if !row.is_dir {
            return;
        }
        if !self.expanded.contains(&row.path) {
            self.toggle_dir(&row.path);
        } else if self
            .rows
            .get(self.cursor + 1)
            .is_some_and(|next| next.depth > row.depth)
        {
            self.cursor += 1;
        }
    }

    /// `h`: close an open folder, or jump to the parent folder.
    fn collapse_or_ascend(&mut self) {
        let Some(row) = self.rows.get(self.cursor).cloned() else {
            return;
        };
        if row.is_dir && self.expanded.contains(&row.path) {
            self.toggle_dir(&row.path);
            return;
        }
        if row.depth == 0 {
            return;
        }
        if let Some(parent) = self.rows[..self.cursor]
            .iter()
            .rposition(|r| r.depth + 1 == row.depth)
        {
            self.cursor = parent;
        }
    }

    /// Rows on screen: the filter matches while filtering, else the tree.
    fn view_rows(&self) -> &[TreeRow] {
        match &self.filter {
            Some(filter) => &filter.rows,
            None => &self.rows,
        }
    }

    fn clamp_cursor(&mut self) {
        self.cursor = self.cursor.min(self.view_rows().len().saturating_sub(1));
        if self.tree_keyboard() {
            self.scroll_to(self.cursor);
        }
    }

    /// Scrolls the least amount that puts view row `index` on screen.
    fn scroll_to(&mut self, index: usize) {
        let height = self.visible_height().max(1);
        if index < self.scroll {
            self.scroll = index;
        } else if index >= self.scroll + height {
            self.scroll = index + 1 - height;
        }
        self.clamp_scroll();
    }

    /// Root-relative `/`-separated path of `path` (empty for the root).
    fn rel_of(&self, path: &Path) -> Option<String> {
        let rel = path.strip_prefix(self.root.as_deref()?).ok()?;
        Some(rel.to_string_lossy().replace('\\', "/"))
    }

    /// Opens every folder above root-relative `rel`, so its row is listed.
    fn expand_to(&mut self, rel: &str) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let mut dir = root;
        let parts: Vec<&str> = rel.split('/').filter(|p| !p.is_empty()).collect();
        let mut added = false;
        for part in parts.iter().take(parts.len().saturating_sub(1)) {
            dir.push(part);
            added |= self.expanded.insert(dir.clone());
        }
        if added {
            self.note_expanded_changed();
        }
    }

    /// Row of root-relative `rel`; a folder inside a merged chain
    /// (`a/b/c`) resolves to the chain's row.
    fn tree_index_of(&self, rel: &str) -> Option<usize> {
        let path = self.root.as_deref()?.join(rel);
        self.rows
            .iter()
            .position(|row| row.omitted == 0 && row.path == path)
            .or_else(|| {
                self.rows.iter().position(|row| {
                    row.is_dir && row.name.contains('/') && row.path.starts_with(&path)
                })
            })
    }

    // ---- `/` filter --------------------------------------------------------

    /// Opens the `/` filter (no-op when already open).
    pub fn open_find(&mut self) {
        if self.filter.is_none() {
            self.open_filter();
        }
    }

    fn open_filter(&mut self) {
        self.filter = Some(Filter::default());
        self.cursor = 0;
        self.scroll = 0;
        let fresh = self.index_built.as_ref().is_some_and(|(root, at)| {
            // (`relist` clears `index_built` when ignored files are toggled.)
            Some(root.as_path()) == self.root.as_deref() && at.elapsed() < INDEX_TTL
        });
        if !fresh {
            self.spawn_index_job();
        }
    }

    fn close_filter(&mut self) {
        self.filter = None;
        self.cursor = 0;
        self.clamp_cursor();
        self.clamp_scroll();
    }

    fn spawn_index_job(&mut self) {
        if self.index_job.is_some() {
            return;
        }
        let Some(root) = self.root.clone() else {
            return;
        };
        let show_ignored = self.list_opts.show_ignored;
        let (tx, rx) = mpsc::channel();
        self.index_job = Some(rx);
        std::thread::spawn(move || {
            let entries = tree_listing::build_index(&root, show_ignored);
            let _ = tx.send((root, show_ignored, entries));
        });
    }

    fn apply_index(&mut self, root: PathBuf, show_ignored: bool, entries: Vec<IndexEntry>) {
        if self.root.as_deref() != Some(root.as_path())
            || show_ignored != self.list_opts.show_ignored
        {
            return;
        }
        self.index = entries;
        self.index_built = Some((root, Instant::now()));
        self.update_filter();
    }

    /// Re-ranks the filter matches after the query or the index changed.
    fn update_filter(&mut self) {
        let Some(root) = self.root.clone() else {
            return;
        };
        let Some(filter) = &mut self.filter else {
            return;
        };
        if self.index_built.is_none() && self.index_job.is_none() {
            // The index was dropped (ignored files toggled): rebuild it.
            filter.rows.clear();
            self.spawn_index_job();
            return;
        }
        filter.rows = tree_listing::fuzzy_match(&self.index, &filter.query, MAX_FILTER_RESULTS)
            .into_iter()
            .map(|entry| TreeRow::entry(root.join(&entry.rel), entry.rel.clone(), 0, entry.is_dir))
            .collect();
        self.cursor = 0;
        self.scroll = 0;
    }

    fn handle_filter_key(&mut self, key: KeyEvent) -> PanelKeyAction {
        let ctrl = key.modifiers.contains(KeyModifiers::CONTROL);
        let alt = key.modifiers.contains(KeyModifiers::ALT);
        match key.code {
            KeyCode::Esc => self.close_filter(),
            KeyCode::Enter => {
                if let Some(path) = self.mention_path(self.cursor) {
                    self.close_filter();
                    return PanelKeyAction::InsertMention { path, close: true };
                }
            }
            KeyCode::Right | KeyCode::Tab => self.reveal_filter_row(self.cursor),
            KeyCode::Up => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Down => self.cursor = self.cursor.saturating_add(1),
            KeyCode::Char('p' | 'k') if ctrl => self.cursor = self.cursor.saturating_sub(1),
            KeyCode::Char('n' | 'j') if ctrl => self.cursor = self.cursor.saturating_add(1),
            KeyCode::Char('u') if ctrl => {
                if let Some(filter) = &mut self.filter {
                    filter.query.clear();
                }
                self.update_filter();
            }
            KeyCode::Backspace => {
                let emptied = self
                    .filter
                    .as_mut()
                    .is_some_and(|f| f.query.pop().is_none());
                if emptied {
                    self.close_filter();
                } else {
                    self.update_filter();
                }
            }
            KeyCode::Char(c) if !ctrl && !alt => {
                if let Some(filter) = &mut self.filter {
                    filter.query.push(c);
                }
                self.update_filter();
            }
            _ => {}
        }
        self.clamp_cursor();
        PanelKeyAction::Continue
    }

    /// Leaves the filter and selects the match in the tree, opening the
    /// folders above it (and the match itself when it is a folder).
    fn reveal_filter_row(&mut self, index: usize) {
        let Some(row) = self.view_rows().get(index).cloned() else {
            return;
        };
        let Some(rel) = self.rel_of(&row.path) else {
            return;
        };
        self.filter = None;
        self.expand_to(&rel);
        if row.is_dir && self.expanded.insert(row.path.clone()) {
            self.note_expanded_changed();
        }
        self.rebuild_rows();
        if let Some(index) = self.tree_index_of(&rel) {
            self.cursor = index;
            self.scroll_to(index);
        }
    }

    // ---- agent edits ---------------------------------------------------------

    /// Marks a file the agent wrote or edited and reveals it in the tree.
    /// Relative paths are taken from the workspace root.
    pub fn mark_agent_edit(&mut self, path: &Path) {
        let Some(root) = self.root.clone() else {
            self.pending_agent_paths.push(path.to_path_buf());
            return;
        };
        let Some(rel) = tree_listing::relative_to(&root, path) else {
            return;
        };
        if rel.is_empty() {
            return;
        }
        insert_ancestors(&mut self.agent_dirs, &rel);
        self.agent_files.insert(rel.clone());
        self.expand_to(&rel);
        if !self.visible {
            // Re-listed when the panel is shown again.
            self.last_refresh = None;
            return;
        }
        // The file changed on disk: re-read its folder now (a new file must
        // show up to be revealed) and re-run `git status`.
        if let Some(parent) = root.join(&rel).parent() {
            self.listings.remove(parent);
        }
        self.rebuild_rows();
        self.spawn_status_job();
        // Follow the edit unless the user is navigating or filtering.
        if self.filter.is_none() && !self.tree_keyboard() {
            if let Some(index) = self.tree_index_of(&rel) {
                self.scroll_to(index);
            }
        }
    }

    /// Whether `rel` (root-relative) was edited by the agent this run.
    pub fn agent_edited(&self, rel: &str) -> bool {
        self.agent_files.contains(rel)
    }

    // ---- rendering --------------------------------------------------------

    pub fn render(&mut self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        self.panel_area = Some(area);
        self.poll_jobs();
        self.refresh_if_stale();

        let border = match self.position {
            PanelPosition::Right => Borders::LEFT,
            PanelPosition::Left => Borders::RIGHT,
        };
        let block = Block::default()
            .borders(border)
            .border_style(Style::default().fg(if self.resizing {
                colors.border_focus
            } else {
                colors.border
            }))
            .style(Style::default().bg(colors.background));
        let inner = block.inner(area);
        f.render_widget(block, area);
        if inner.width < 4 || inner.height < 2 {
            self.rows_area = None;
            self.changes_layout = ChangesLayout::default();
            return;
        }

        let title_area = Rect { height: 1, ..inner };
        self.title_layout = TitleLayout::default();
        self.render_title(f, title_area, colors);

        let body = Rect {
            y: inner.y + 1,
            height: inner.height - 1,
            ..inner
        };
        let (mut rows_area, changes_section) = self.split_body(body);
        // Keyboard mode on the tree: the last tree line lists the keys.
        let hint_area = (self.tree_keyboard() && rows_area.height >= 3).then(|| {
            rows_area.height -= 1;
            Rect {
                y: rows_area.bottom(),
                height: 1,
                ..rows_area
            }
        });
        self.rows_area = Some(rows_area);
        self.clamp_scroll();
        self.render_tree(f, rows_area, colors);
        if let Some(hint_area) = hint_area {
            let hint = match &self.filter {
                Some(_) => " ↵ mention · → reveal · esc",
                None if self.git.is_some() => " ↵ mention · / find · i ign · ⇥ git",
                None => " ↵ mention · / find · i ignored",
            };
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    truncate(hint, hint_area.width as usize),
                    Style::default()
                        .fg(colors.info)
                        .add_modifier(Modifier::ITALIC),
                ))),
                hint_area,
            );
        }
        match changes_section {
            Some(section) => self.render_changes(f, section, colors),
            None => self.changes_layout = ChangesLayout::default(),
        }
    }

    /// Project name with the git branch (`⎇ main ↑1 ↓2 ⟳`), or the `/`
    /// query (with match count) while filtering. `↓n` pulls, `⟳` fetches.
    fn render_title(&mut self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        let width = area.width as usize;
        let Some(filter) = &self.filter else {
            let title = self
                .root
                .as_deref()
                .and_then(|root| root.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_else(|| "Project".to_string());
            let mut style = Style::default()
                .fg(colors.primary)
                .add_modifier(Modifier::BOLD);
            if self.tree_keyboard() {
                style = style.add_modifier(Modifier::UNDERLINED);
            }
            // Right side: "⎇ branch ↑a ↓b ⟳ " (branch shortened first).
            let mut right: Vec<Span> = Vec::new();
            let mut pull_at = None;
            if let Some(git) = &self.git {
                let weak = Style::default().fg(colors.text_weak);
                let ahead = (git.ahead > 0).then(|| format!(" ↑{}", git.ahead));
                let behind = (git.behind > 0).then(|| format!(" ↓{}", git.behind));
                let fixed = 2
                    + ahead.as_deref().map_or(0, UnicodeWidthStr::width)
                    + behind.as_deref().map_or(0, UnicodeWidthStr::width)
                    + 3;
                // Keep at least 8 cells for the project name.
                let branch_room = width.saturating_sub(fixed + 8).min(16);
                let branch = git.branch.as_deref().unwrap_or("detached");
                if branch_room >= 3 {
                    right.push(Span::styled(
                        format!("⎇ {}", truncate(branch, branch_room)),
                        weak,
                    ));
                }
                if let Some(ahead) = ahead {
                    right.push(Span::styled(ahead, Style::default().fg(colors.info)));
                }
                if let Some(behind) = behind {
                    pull_at = Some(right.len());
                    right.push(Span::styled(
                        behind,
                        Style::default()
                            .fg(colors.warning)
                            .add_modifier(Modifier::BOLD),
                    ));
                }
                let fetch_style = if self.op_job.is_some() {
                    weak
                } else {
                    Style::default().fg(colors.info)
                };
                right.push(Span::styled(" ⟳ ", fetch_style));
            }
            let right_w: usize = right.iter().map(|s| s.width()).sum();
            let left_w = width.saturating_sub(right_w);
            if right_w > 0 && left_w >= 4 {
                // Record click targets.
                let mut x = area.x + left_w as u16;
                for (i, span) in right.iter().enumerate() {
                    let w = span.width() as u16;
                    if Some(i) == pull_at {
                        // Skip the leading space.
                        self.title_layout.pull = Some(Rect {
                            x: x + 1,
                            width: w - 1,
                            ..area
                        });
                    }
                    if i == right.len() - 1 {
                        self.title_layout.fetch = Some(Rect {
                            x,
                            width: w,
                            ..area
                        });
                    }
                    x += w;
                }
                let mut spans = vec![Span::styled(
                    pad(&truncate(&format!(" {title}"), left_w), left_w),
                    style,
                )];
                spans.extend(right);
                f.render_widget(Paragraph::new(Line::from(spans)), area);
            } else {
                f.render_widget(
                    Paragraph::new(Line::from(Span::styled(
                        truncate(&format!(" {title}"), width),
                        style,
                    ))),
                    area,
                );
            }
            return;
        };
        let count = if self.index_job.is_some() && self.index.is_empty() {
            "…".to_string()
        } else if filter.query.trim().is_empty() {
            String::new()
        } else {
            format!("{}", filter.rows.len())
        };
        let count_w = UnicodeWidthStr::width(count.as_str());
        let field_w = width.saturating_sub(count_w + 1);
        let text = truncate_left(&filter.query, field_w.saturating_sub(3));
        let field_bg = blend_bg(colors.background_element, colors);
        f.render_widget(
            Paragraph::new(Line::from(vec![
                Span::styled(
                    " / ",
                    Style::default()
                        .fg(colors.primary)
                        .add_modifier(Modifier::BOLD)
                        .bg(field_bg),
                ),
                Span::styled(
                    pad(&text, field_w.saturating_sub(3)),
                    Style::default().fg(colors.text).bg(field_bg),
                ),
                Span::styled(format!("{count} "), Style::default().fg(colors.text_weak)),
            ])),
            area,
        );
        if self.panel_focused {
            let x = area.x + 3 + UnicodeWidthStr::width(text.as_str()) as u16;
            f.set_cursor_position(Position::new(x.min(area.right().saturating_sub(1)), area.y));
        }
    }

    fn render_tree(&self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        if area.height == 0 {
            return;
        }
        let rows = self.view_rows();
        if rows.is_empty() {
            let message = match &self.filter {
                Some(_) if self.index_job.is_some() && self.index.is_empty() => " indexing…",
                Some(filter) if filter.query.trim().is_empty() => " type to find a path",
                Some(_) => " no matches",
                None => " (empty)",
            };
            f.render_widget(
                Paragraph::new(Line::from(Span::styled(
                    message,
                    Style::default().fg(colors.text_weak),
                ))),
                area,
            );
            return;
        }
        let width = area.width as usize;
        let filtering = self.filter.is_some();
        // " " lead + name + 2-cell badge + " "
        let badges = width >= 10;
        let body_w = width.saturating_sub(if badges { 4 } else { 1 });
        let lines: Vec<Line> = rows
            .iter()
            .enumerate()
            .skip(self.scroll)
            .take(area.height as usize)
            .map(|(index, row)| {
                let selected = self.tree_keyboard() && self.cursor == index;
                if row.omitted > 0 {
                    let text = format!(
                        "{}{}  … {} more",
                        if selected { "▌" } else { " " },
                        "  ".repeat(row.depth),
                        row.omitted
                    );
                    return Line::from(Span::styled(
                        truncate(&text, width),
                        Style::default()
                            .fg(colors.text_weak)
                            .add_modifier(Modifier::ITALIC),
                    ));
                }
                let rel = self.rel_of(&row.path).unwrap_or_default();
                let git_kind = (!row.is_dir)
                    .then(|| self.git_files.get(&rel).copied())
                    .flatten();
                let git_dir = row.is_dir && self.git_dirs.contains(&rel);
                let agent = if row.is_dir {
                    self.agent_dirs.contains(&rel)
                } else {
                    self.agent_files.contains(&rel)
                };
                let suffix = if row.is_dir { "/" } else { "" };
                let body = if filtering {
                    truncate_left(&format!("{}{suffix}", row.name), body_w)
                } else {
                    let marker = if !row.is_dir {
                        "  "
                    } else if self.expanded.contains(&row.path) {
                        "▾ "
                    } else {
                        "▸ "
                    };
                    let prefix = format!("{}{marker}", "  ".repeat(row.depth));
                    let room = body_w.saturating_sub(UnicodeWidthStr::width(prefix.as_str()));
                    if room >= 4 {
                        // Shorten the middle so the extension stays visible.
                        format!(
                            "{prefix}{}",
                            truncate_middle(&format!("{}{suffix}", row.name), room)
                        )
                    } else {
                        truncate(&format!("{prefix}{}{suffix}", row.name), body_w)
                    }
                };

                let mut style = match git_kind {
                    Some(kind) => Style::default().fg(kind_color(kind, colors)),
                    None if row.is_dir => Style::default().fg(colors.primary),
                    None => Style::default().fg(colors.text),
                };
                if agent && !row.is_dir {
                    style = style.add_modifier(Modifier::BOLD);
                }
                if row.ignored {
                    style = style.fg(colors.text_weak).add_modifier(Modifier::ITALIC);
                }
                let highlighted = selected || self.hover == Some(index);
                let bg = |style: Style| {
                    if highlighted {
                        style.bg(colors.background_element)
                    } else {
                        style
                    }
                };
                let lead = if selected {
                    Span::styled("▌", bg(Style::default().fg(colors.primary)))
                } else {
                    Span::styled(" ", bg(Style::default()))
                };
                let mut spans = vec![lead, Span::styled(pad(&body, body_w), bg(style))];
                if badges {
                    let agent_badge = if agent { AGENT_ICON } else { " " };
                    let (git_badge, git_style) = match git_kind {
                        Some(kind) => (
                            kind.badge(),
                            Style::default()
                                .fg(kind_color(kind, colors))
                                .add_modifier(Modifier::BOLD),
                        ),
                        None if git_dir => ("•", Style::default().fg(colors.warning)),
                        None => (" ", Style::default()),
                    };
                    spans.push(Span::styled(
                        agent_badge,
                        bg(Style::default()
                            .fg(colors.primary)
                            .add_modifier(Modifier::BOLD)),
                    ));
                    spans.push(Span::styled(git_badge, bg(git_style)));
                    spans.push(Span::styled(" ", bg(Style::default())));
                }
                Line::from(spans)
            })
            .collect();
        f.render_widget(Paragraph::new(lines), area);
    }

    /// Draws the open diff over `area` (the main view).
    pub fn render_diff(&mut self, f: &mut Frame, area: Rect, colors: &ThemeColors) {
        let Some(diff) = &self.diff else {
            self.diff_area = None;
            return;
        };
        self.diff_area = Some(area);
        f.render_widget(Clear, area);
        let title = format!(" {} ", diff.rel);
        let block = Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(colors.border_focus))
            .title(Span::styled(
                title,
                Style::default()
                    .fg(colors.primary)
                    .add_modifier(Modifier::BOLD),
            ))
            .title_bottom(Span::styled(
                " j/k scroll · space page · esc close ",
                Style::default().fg(colors.text_weak),
            ))
            .style(Style::default().bg(colors.background));
        let inner = block.inner(area);
        f.render_widget(block, area);
        let width = inner.width as usize;
        let lines: Vec<Line> = match &diff.lines {
            None => vec![Line::from(Span::styled(
                " Loading diff…",
                Style::default().fg(colors.text_weak),
            ))],
            Some(lines) => lines
                .iter()
                .skip(diff.scroll)
                .take(inner.height as usize)
                .map(|line| {
                    let style = if line.starts_with("+++") || line.starts_with("---") {
                        Style::default()
                            .fg(colors.text_weak)
                            .add_modifier(Modifier::BOLD)
                    } else if line.starts_with('+') {
                        Style::default().fg(colors.success)
                    } else if line.starts_with('-') {
                        Style::default().fg(colors.error)
                    } else if line.starts_with("@@") {
                        Style::default().fg(colors.info)
                    } else if line.starts_with("diff ")
                        || line.starts_with("index ")
                        || line.starts_with("new file")
                        || line.starts_with("deleted file")
                        || line.starts_with("similarity")
                        || line.starts_with("rename ")
                    {
                        Style::default().fg(colors.text_weak)
                    } else {
                        Style::default().fg(colors.text)
                    };
                    Line::from(Span::styled(truncate(line, width), style))
                })
                .collect(),
        };
        f.render_widget(Paragraph::new(lines), inner);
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
                    if self.changes_keyboard() {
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
                        || (self.changes_keyboard() && self.selected == index);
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

/// Shortens the middle of `text` to fit `width`, keeping the start and the
/// end (file extension): `very_long_…ent.rs`.
fn truncate_middle(text: &str, width: usize) -> String {
    use unicode_width::UnicodeWidthChar;
    if UnicodeWidthStr::width(text) <= width {
        return text.to_string();
    }
    if width < 4 {
        return truncate(text, width);
    }
    let ext_w = text
        .rfind('.')
        .filter(|&i| i > 0)
        .map_or(0, |i| UnicodeWidthStr::width(&text[i..]));
    let right_w = ext_w.max((width - 1) / 3).min(width - 2);
    let left_w = width - 1 - right_w;
    let mut left = String::new();
    let mut used = 0;
    for ch in text.chars() {
        let w = ch.width().unwrap_or(0);
        if used + w > left_w {
            break;
        }
        left.push(ch);
        used += w;
    }
    let mut right: Vec<char> = Vec::new();
    let mut used = 0;
    for ch in text.chars().rev() {
        let w = ch.width().unwrap_or(0);
        if used + w > right_w {
            break;
        }
        right.push(ch);
        used += w;
    }
    right.reverse();
    format!("{left}…{}", right.into_iter().collect::<String>())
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
        // Short of room, the panel shrinks before it disappears.
        let (main, panel) = tree.split(Rect::new(0, 0, PANEL_WIDTH + MIN_MAIN_WIDTH - 1, 40));
        assert_eq!(main.width, MIN_MAIN_WIDTH);
        assert_eq!(panel.unwrap().width, PANEL_WIDTH - 1);
        assert_eq!(
            tree.split(Rect::new(0, 0, MIN_PANEL_WIDTH + MIN_MAIN_WIDTH - 1, 40))
                .1,
            None
        );
        tree.toggle();
        assert_eq!(tree.split(Rect::new(0, 0, 120, 40)).1, None);
    }

    #[test]
    fn left_position_and_width_move_the_split() {
        let mut tree = FileTree::new(true);
        tree.set_width(40);
        tree.set_position(PanelPosition::Left);
        let (main, panel) = tree.split(Rect::new(0, 0, 120, 40));
        assert_eq!(panel.unwrap(), Rect::new(0, 0, 40, 40));
        assert_eq!(main, Rect::new(40, 0, 80, 40));
        tree.set_width(5);
        assert_eq!(tree.width(), MIN_PANEL_WIDTH);
        tree.set_width(500);
        assert_eq!(tree.width(), MAX_PANEL_WIDTH);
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
        tree.focus_section(PanelSection::Changes);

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

    fn press(tree: &mut FileTree, code: KeyCode) -> PanelKeyAction {
        tree.handle_panel_key(key(code))
    }

    fn selected_name(tree: &FileTree) -> String {
        tree.view_rows()[tree.cursor].name.clone()
    }

    #[test]
    fn tree_keyboard_walks_folds_and_mentions() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        tree.focus_section(PanelSection::Tree);
        let screen = render(&mut tree, 32, 12);
        assert!(screen.contains("▌▸ src/"), "{screen}");
        assert!(screen.contains("/ find"), "{screen}");

        // l opens src, l again steps into it, j walks down.
        press(&mut tree, KeyCode::Char('l'));
        assert_eq!(names(&tree)[1], "  nested");
        press(&mut tree, KeyCode::Char('l'));
        assert_eq!(selected_name(&tree), "nested");
        press(&mut tree, KeyCode::Char('j'));
        assert_eq!(selected_name(&tree), "main.rs");

        // Space mentions and stays; Enter mentions and closes.
        assert_eq!(
            press(&mut tree, KeyCode::Char(' ')),
            PanelKeyAction::InsertMention {
                path: "src/main.rs".to_string(),
                close: false
            }
        );
        // h on a file jumps to its folder; Enter on a folder mentions it.
        press(&mut tree, KeyCode::Char('h'));
        assert_eq!(selected_name(&tree), "src");
        assert_eq!(
            press(&mut tree, KeyCode::Enter),
            PanelKeyAction::InsertMention {
                path: "src/".to_string(),
                close: true
            }
        );
        // h on an open folder closes it.
        press(&mut tree, KeyCode::Char('h'));
        assert_eq!(names(&tree).len(), 4);
        press(&mut tree, KeyCode::End);
        assert_eq!(selected_name(&tree), "README.md");
        assert_eq!(press(&mut tree, KeyCode::Esc), PanelKeyAction::Exit);
    }

    #[test]
    fn folders_are_mentioned_with_right_or_shift_click() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        let right = MouseEvent {
            kind: MouseEventKind::Down(MouseButton::Right),
            ..click(3, 1)
        };
        assert_eq!(
            tree.handle_mouse(right),
            FileTreeAction::InsertMention("src/".to_string())
        );
        let shift = MouseEvent {
            modifiers: KeyModifiers::SHIFT,
            ..click(3, 1)
        };
        assert_eq!(
            tree.handle_mouse(shift),
            FileTreeAction::InsertMention("src/".to_string())
        );
        // Neither opened the folder.
        assert_eq!(names(&tree).len(), 4);
    }

    #[test]
    fn filter_fuzzy_finds_mentions_and_reveals() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        tree.focus_section(PanelSection::Tree);
        press(&mut tree, KeyCode::Char('/'));
        assert!(tree.filter_open());
        tree.wait_for_git();
        for c in "deep".chars() {
            press(&mut tree, KeyCode::Char(c));
        }
        let screen = render(&mut tree, 32, 12);
        assert!(screen.contains("/ deep"), "{screen}");
        assert!(screen.contains("src/nested/deep.rs"), "{screen}");
        // Ignored paths are not indexed.
        tree.insert_filter_text("\n");
        assert!(tree.view_rows().iter().all(|r| !r.name.contains("target")));

        // → leaves the filter and selects the match in the tree.
        press(&mut tree, KeyCode::Right);
        assert!(!tree.filter_open());
        assert_eq!(selected_name(&tree), "deep.rs");
        assert_eq!(
            names(&tree)[..3],
            ["src".to_string(), "  nested".into(), "    deep.rs".into()]
        );

        // Enter mentions the top match and closes the filter.
        press(&mut tree, KeyCode::Char('/'));
        tree.insert_filter_text("readme");
        assert_eq!(
            press(&mut tree, KeyCode::Enter),
            PanelKeyAction::InsertMention {
                path: "README.md".to_string(),
                close: true
            }
        );
        assert!(!tree.filter_open());

        // Backspace on an empty query closes the filter; Esc does too.
        press(&mut tree, KeyCode::Char('/'));
        press(&mut tree, KeyCode::Backspace);
        assert!(!tree.filter_open());
        press(&mut tree, KeyCode::Char('/'));
        press(&mut tree, KeyCode::Esc);
        assert!(!tree.filter_open());
    }

    #[test]
    fn tree_rows_show_git_status_and_dirty_folders() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        settle(&mut tree, 32, 30);
        tree.handle_mouse(click(3, 1)); // open src/
        let screen = settle(&mut tree, 32, 30);
        let lines: Vec<&str> = screen.lines().collect();
        let row = |name: &str| lines[1..].iter().find(|l| l.contains(name)).copied();
        assert!(row("src/").unwrap().trim_end().ends_with('•'), "{screen}");
        assert!(
            row("main.rs").unwrap().trim_end().ends_with('M'),
            "{screen}"
        );
        assert!(
            row("new file.rs").unwrap().trim_end().ends_with('U'),
            "{screen}"
        );
        assert!(
            row("renamed.txt").unwrap().trim_end().ends_with('R'),
            "{screen}"
        );
    }

    #[test]
    fn agent_edits_are_marked_and_revealed() {
        let dir = project();
        let mut tree = FileTree::new(true);
        // Reported before the root is known: applied once it is.
        tree.mark_agent_edit(Path::new("./src/nested/deep.rs"));
        tree.set_root(dir.path());
        tree.refresh();
        assert!(tree.agent_edited("src/nested/deep.rs"));
        assert!(names(&tree).contains(&"    deep.rs".to_string()));

        tree.mark_agent_edit(&dir.path().join("b.txt"));
        tree.mark_agent_edit(Path::new("/elsewhere/x.rs"));
        assert!(tree.agent_edited("b.txt"));
        assert!(!tree.agent_edited("/elsewhere/x.rs"));

        let screen = render(&mut tree, 32, 12);
        let lines: Vec<&str> = screen.lines().collect();
        let row = |name: &str| lines.iter().find(|l| l.contains(name)).copied().unwrap();
        assert!(row("deep.rs").contains(AGENT_ICON), "{screen}");
        assert!(row("nested/").contains(AGENT_ICON), "{screen}");
        assert!(row("b.txt").contains(AGENT_ICON), "{screen}");
        assert!(!row("README.md").contains(AGENT_ICON), "{screen}");
    }

    #[test]
    fn agent_edit_scrolls_the_tree_to_the_file() {
        let dir = project();
        for i in 0..30 {
            fs::write(dir.path().join(format!("f{i:02}.txt")), "").unwrap();
        }
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 8);
        tree.mark_agent_edit(Path::new("f29.txt"));
        let screen = render(&mut tree, 32, 8);
        assert!(screen.contains("f29.txt"), "{screen}");
    }

    #[test]
    fn tab_switches_between_tree_and_changes() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        settle(&mut tree, 32, 26);
        tree.focus_section(PanelSection::Tree);
        press(&mut tree, KeyCode::Tab);
        assert_eq!(tree.section(), PanelSection::Changes);
        let screen = render(&mut tree, 32, 26);
        assert!(
            screen.contains("space: stage") || screen.contains("c: write msg"),
            "{screen}"
        );
        press(&mut tree, KeyCode::Tab);
        assert_eq!(tree.section(), PanelSection::Tree);

        // Outside git, Tab stays on the tree.
        let plain = project();
        let mut tree = FileTree::new(true);
        tree.set_root(plain.path());
        settle(&mut tree, 32, 26);
        tree.focus_section(PanelSection::Tree);
        press(&mut tree, KeyCode::Tab);
        assert_eq!(tree.section(), PanelSection::Tree);
    }

    #[test]
    fn open_folders_are_reread_in_the_background() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        tree.refresh();
        tree.wait_for_git();
        fs::write(dir.path().join("late.txt"), "").unwrap();
        // Rebuilding from the cache does no I/O: the new file is not there yet.
        tree.rebuild_rows();
        assert!(!names(&tree).contains(&"late.txt".to_string()));
        // The periodic refresh re-reads folders off the UI thread.
        tree.refresh();
        assert!(tree.has_pending_work());
        tree.wait_for_git();
        assert!(names(&tree).contains(&"late.txt".to_string()));

        // A deleted open folder is forgotten.
        tree.handle_mouse(click(3, 1)); // needs a render first
        render(&mut tree, 32, 12);
        tree.handle_mouse(click(3, 1)); // open src/
        assert!(names(&tree).contains(&"  main.rs".to_string()));
        fs::remove_dir_all(dir.path().join("src")).unwrap();
        tree.refresh();
        tree.wait_for_git();
        assert!(!names(&tree).iter().any(|n| n.contains("main.rs")));
        assert!(tree.expanded.is_empty());
    }

    #[test]
    fn capped_folders_end_with_a_more_row() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir(dir.path().join("big")).unwrap();
        for i in 0..tree_listing::MAX_ENTRIES_PER_DIR + 3 {
            fs::write(dir.path().join(format!("big/f{i:05}.txt")), "").unwrap();
        }
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        tree.handle_mouse(click(3, 1)); // open big/
        let last = tree.rows().last().unwrap().clone();
        assert_eq!(last.omitted, 3);
        tree.scroll = usize::MAX;
        let screen = render(&mut tree, 32, 12);
        assert!(screen.contains("… 3 more"), "{screen}");
        // Not a mention target.
        let index = tree.rows().len() - 1;
        assert_eq!(tree.mention_path(index), None);
        tree.focus_section(PanelSection::Tree);
        press(&mut tree, KeyCode::End);
        assert_eq!(press(&mut tree, KeyCode::Enter), PanelKeyAction::Continue);
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_folders_open_like_folders() {
        let dir = project();
        std::os::unix::fs::symlink(dir.path().join("src"), dir.path().join("alias")).unwrap();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        let screen = render(&mut tree, 32, 12);
        assert!(screen.contains("▸ alias/"), "{screen}");
        tree.focus_section(PanelSection::Tree);
        press(&mut tree, KeyCode::Char('l')); // alias sorts first
        assert!(
            names(&tree).contains(&"  main.rs".to_string()),
            "{:?}",
            names(&tree)
        );
    }

    #[test]
    fn long_names_keep_their_extension() {
        assert_eq!(
            truncate_middle("very_long_filename_component.rs", 15),
            "very_long_…t.rs"
        );
        assert_eq!(truncate_middle("short.rs", 15), "short.rs");
        assert_eq!(truncate_middle("abcdefghij", 3), "ab…");
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("an_extremely_long_module_name_here.rs"), "").unwrap();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = render(&mut tree, 32, 6);
        let row = screen.lines().nth(1).unwrap();
        assert!(row.contains('…') && row.contains(".rs"), "{screen}");
    }

    #[test]
    fn single_child_folder_chains_share_a_row() {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("src/ui/components")).unwrap();
        fs::write(dir.path().join("src/ui/components/tree.rs"), "").unwrap();
        fs::write(dir.path().join("src/ui/components/git.rs"), "").unwrap();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        assert_eq!(names(&tree), ["src/ui/components"]);
        assert_eq!(
            tree.handle_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Right),
                ..click(3, 1)
            }),
            FileTreeAction::InsertMention("src/ui/components/".to_string())
        );
        tree.handle_mouse(click(3, 1));
        assert_eq!(names(&tree), ["src/ui/components", "  git.rs", "  tree.rs"]);

        // An agent edit inside the chain is revealed under the chain row.
        tree.handle_mouse(click(3, 1));
        tree.mark_agent_edit(Path::new("src/ui/components/new.rs"));
        // The folder opens; the file itself is not on disk yet.
        assert_eq!(names(&tree), ["src/ui/components", "  git.rs", "  tree.rs"]);
        fs::write(dir.path().join("src/ui/components/new.rs"), "").unwrap();
        tree.mark_agent_edit(Path::new("src/ui/components/new.rs"));
        assert!(names(&tree).contains(&"  new.rs".to_string()));
        let screen = render(&mut tree, 32, 12);
        assert!(
            screen.lines().nth(1).unwrap().contains(AGENT_ICON),
            "{screen}"
        );
    }

    #[test]
    fn dragging_the_border_resizes_and_reports_the_width() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        // Panel at x=80..120 of a 120-wide screen.
        let mut terminal = Terminal::new(TestBackend::new(120, 20)).unwrap();
        let colors = crate::theme::Theme::load_builtin_default().get_colors(true);
        let draw = |tree: &mut FileTree, terminal: &mut Terminal<TestBackend>| {
            terminal
                .draw(|f| {
                    let panel = tree.split(f.area()).1.unwrap();
                    tree.render(f, panel, &colors)
                })
                .unwrap();
        };
        draw(&mut tree, &mut terminal);
        let at = |kind, x| MouseEvent {
            kind,
            column: x,
            row: 5,
            modifiers: KeyModifiers::NONE,
        };
        tree.handle_mouse(at(MouseEventKind::Down(MouseButton::Left), 80));
        tree.handle_mouse(at(MouseEventKind::Drag(MouseButton::Left), 70));
        assert_eq!(tree.width(), 50);
        draw(&mut tree, &mut terminal);
        // Dragging past the screen keeps the main view's minimum width.
        tree.handle_mouse(at(MouseEventKind::Drag(MouseButton::Left), 2));
        tree.handle_mouse(at(MouseEventKind::Up(MouseButton::Left), 2));
        assert_eq!(tree.width(), MAX_PANEL_WIDTH);
        assert_eq!(tree.split(Rect::new(0, 0, 120, 20)).0.width, MIN_MAIN_WIDTH);
        assert_eq!(
            tree.take_pref_changes(),
            [PanelPrefChange::Width(MAX_PANEL_WIDTH)]
        );

        // On the left, the border is the last column.
        tree.set_width(30);
        tree.set_position(PanelPosition::Left);
        draw(&mut tree, &mut terminal);
        tree.handle_mouse(at(MouseEventKind::Down(MouseButton::Left), 29));
        tree.handle_mouse(at(MouseEventKind::Drag(MouseButton::Left), 35));
        tree.handle_mouse(at(MouseEventKind::Up(MouseButton::Left), 35));
        assert_eq!(tree.width(), 36);
    }

    #[test]
    fn open_folders_are_reported_and_restored() {
        let dir = project();
        let mut tree = FileTree::new(true);
        assert!(tree.set_root(dir.path()));
        assert!(!tree.set_root(dir.path()));
        render(&mut tree, 32, 12);
        tree.handle_mouse(click(3, 1)); // open src/
        assert_eq!(
            tree.take_pref_changes(),
            [PanelPrefChange::Expanded {
                root: dir.path().to_path_buf(),
                dirs: vec!["src".to_string()],
            }]
        );

        let mut fresh = FileTree::new(true);
        fresh.set_root(dir.path());
        fresh.restore_expanded(["src".to_string(), "src/nested".to_string(), "../x".into()]);
        render(&mut fresh, 32, 12);
        assert!(
            names(&fresh).contains(&"    deep.rs".to_string()),
            "{:?}",
            names(&fresh)
        );
    }

    #[test]
    fn ignored_files_can_be_shown_dimmed() {
        let dir = project();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        render(&mut tree, 32, 12);
        assert!(!names(&tree).contains(&"target".to_string()));
        tree.focus_section(PanelSection::Tree);
        press(&mut tree, KeyCode::Char('i'));
        assert!(tree.show_ignored());
        assert!(
            names(&tree).contains(&"target/debug".to_string()),
            "{:?}",
            names(&tree)
        );
        let row = tree
            .rows()
            .iter()
            .find(|r| r.name == "target/debug")
            .unwrap();
        assert!(row.ignored);
        assert_eq!(
            tree.take_pref_changes(),
            [PanelPrefChange::ShowIgnored(true)]
        );
        // The filter searches ignored paths too.
        press(&mut tree, KeyCode::Char('/'));
        tree.wait_for_git();
        tree.insert_filter_text("debug");
        assert!(tree.view_rows().iter().any(|r| r.name == "target/debug"));
        press(&mut tree, KeyCode::Esc);
        press(&mut tree, KeyCode::Char('i'));
        assert!(!names(&tree).iter().any(|n| n.starts_with("target")));
    }

    #[test]
    fn diff_view_shows_the_change_and_closes() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        settle(&mut tree, 32, 26);
        tree.focus_section(PanelSection::Changes);
        let changes = &tree.git().unwrap().changes;
        let main = changes.iter().position(|c| c.rel == "src/main.rs").unwrap();
        let untracked = changes
            .iter()
            .position(|c| c.rel == "src/new file.rs")
            .unwrap();
        tree.selected = main;
        press(&mut tree, KeyCode::Char('d'));
        assert!(tree.diff_open());
        tree.wait_for_git();
        let lines = tree.diff.as_ref().unwrap().lines.clone().unwrap();
        assert!(lines.iter().any(|l| l == "-a"), "{lines:?}");
        assert!(lines.iter().any(|l| l == "+b"), "{lines:?}");

        let mut terminal = Terminal::new(TestBackend::new(60, 12)).unwrap();
        let colors = crate::theme::Theme::load_builtin_default().get_colors(true);
        terminal
            .draw(|f| tree.render_diff(f, f.area(), &colors))
            .unwrap();
        let buffer = terminal.backend().buffer().clone();
        let screen: String = (0..12)
            .map(|y| {
                (0..60)
                    .map(|x| buffer[(x, y)].symbol().to_string())
                    .collect::<String>()
            })
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            screen.contains("src/main.rs") && screen.contains("+b"),
            "{screen}"
        );
        assert!(tree.contains(Position::new(10, 5)));

        // Keys go to the diff until it closes.
        press(&mut tree, KeyCode::Char('j'));
        press(&mut tree, KeyCode::Esc);
        assert!(!tree.diff_open());
        assert!(tree.panel_focused());

        tree.selected = untracked;
        press(&mut tree, KeyCode::Char('d'));
        tree.wait_for_git();
        let lines = tree.diff.as_ref().unwrap().lines.clone().unwrap();
        assert!(lines.iter().any(|l| l == "+n"), "{lines:?}");
        tree.set_panel_focus(false);
        assert!(!tree.diff_open());
    }

    #[test]
    fn right_click_on_a_change_opens_its_diff() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 32, 24);
        let y = line_with(&screen, "src/main.rs") as u16;
        assert_eq!(
            tree.handle_mouse(MouseEvent {
                kind: MouseEventKind::Down(MouseButton::Right),
                ..click(12, y)
            }),
            FileTreeAction::FocusPanel(PanelSection::Changes)
        );
        assert!(tree.diff_open());
    }

    #[test]
    fn discard_asks_first_then_restores_the_file() {
        let dir = repo();
        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        settle(&mut tree, 32, 26);
        tree.focus_section(PanelSection::Changes);
        let index_of = |tree: &FileTree, rel: &str| {
            tree.git()
                .unwrap()
                .changes
                .iter()
                .position(|c| c.rel == rel)
        };
        tree.selected = index_of(&tree, "src/main.rs").unwrap();
        press(&mut tree, KeyCode::Char('x'));
        let screen = render(&mut tree, 32, 26);
        assert!(screen.contains("Discard main.rs? y"), "{screen}");
        // Anything but `y` cancels.
        press(&mut tree, KeyCode::Char('n'));
        settle(&mut tree, 32, 26);
        assert!(index_of(&tree, "src/main.rs").is_some());
        assert_eq!(
            fs::read_to_string(dir.path().join("src/main.rs")).unwrap(),
            "b"
        );

        press(&mut tree, KeyCode::Char('x'));
        press(&mut tree, KeyCode::Char('y'));
        settle(&mut tree, 32, 26);
        assert_eq!(
            fs::read_to_string(dir.path().join("src/main.rs")).unwrap(),
            "a"
        );
        assert!(index_of(&tree, "src/main.rs").is_none());

        // Untracked files are deleted; the staged rename is undone.
        tree.selected = index_of(&tree, "src/new file.rs").unwrap();
        press(&mut tree, KeyCode::Char('x'));
        press(&mut tree, KeyCode::Char('y'));
        settle(&mut tree, 32, 26);
        assert!(!dir.path().join("src/new file.rs").exists());
        tree.selected = index_of(&tree, "renamed.txt").unwrap();
        press(&mut tree, KeyCode::Char('x'));
        press(&mut tree, KeyCode::Char('y'));
        settle(&mut tree, 32, 26);
        assert!(dir.path().join("old.txt").exists());
        assert!(!dir.path().join("renamed.txt").exists());
    }

    #[test]
    fn title_shows_branch_and_fetches_and_pulls() {
        // origin <- dir (ours); `other` pushes a commit we are behind on.
        let remote = tempfile::tempdir().unwrap();
        git(remote.path(), &["init", "-q", "--bare"]);
        let dir = repo();
        git(
            dir.path(),
            &["remote", "add", "origin", remote.path().to_str().unwrap()],
        );
        git(dir.path(), &["push", "-q", "-u", "origin", "main"]);
        let other = tempfile::tempdir().unwrap();
        git(
            other.path(),
            &["clone", "-q", remote.path().to_str().unwrap(), "."],
        );
        fs::write(other.path().join("upstream.txt"), "u").unwrap();
        git(other.path(), &["add", "."]);
        git(other.path(), &["commit", "-qm", "upstream"]);
        git(other.path(), &["push", "-q"]);
        // Pulling needs a clean tree for the touched paths only; ours is fine.

        let mut tree = FileTree::new(true);
        tree.set_root(dir.path());
        let screen = settle(&mut tree, 40, 26);
        let title = screen.lines().next().unwrap().to_string();
        assert!(title.contains("⎇ main") && title.contains('⟳'), "{title}");
        assert!(!title.contains('↓'), "{title}");

        // ⟳ fetches; the title then shows how far behind we are.
        let fetch = tree.title_layout.fetch.unwrap();
        tree.handle_mouse(click(fetch.x + 1, 0));
        let screen = settle(&mut tree, 40, 26);
        let title = screen.lines().next().unwrap().to_string();
        assert!(title.contains("↓1"), "{title}");

        // ↓1 pulls (fast-forward only).
        let pull = tree.title_layout.pull.unwrap();
        tree.handle_mouse(click(pull.x, 0));
        let screen = settle(&mut tree, 40, 26);
        assert!(!screen.lines().next().unwrap().contains('↓'), "{screen}");
        assert!(dir.path().join("upstream.txt").exists());

        // Keys do the same from the Changes section.
        tree.focus_section(PanelSection::Changes);
        press(&mut tree, KeyCode::Char('f'));
        assert!(tree.has_pending_work());
        settle(&mut tree, 40, 26);
        press(&mut tree, KeyCode::Char('u'));
        settle(&mut tree, 40, 26);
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
