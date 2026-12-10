//! Filesystem side of the project tree: listing one folder, the `/` filter
//! index, and path helpers. Everything here does I/O and is meant to run on
//! background threads (or for a single folder the user just opened).
//!
//! A listing hides `.git/` always and `.gitignore`d entries unless
//! `show_ignored` is set (then they are flagged as ignored). Symlinks to
//! folders are folders. Folders whose only child is a folder are compacted
//! into one entry (`src/ui/components`), and huge folders are capped at
//! [`MAX_ENTRIES_PER_DIR`] with the remainder counted in `omitted`.

use std::collections::HashSet;
use std::path::{Component, Path, PathBuf};

use nucleo_matcher::pattern::{AtomKind, CaseMatching, Normalization, Pattern};
use nucleo_matcher::{Config, Matcher, Utf32Str};

pub const MAX_ENTRIES_PER_DIR: usize = 1000;
/// Paths indexed for the `/` filter; bigger workspaces are searched partially.
pub const MAX_INDEX_ENTRIES: usize = 50_000;
/// Longest compacted chain (`a/b/c/…`).
const MAX_COMPACT_DEPTH: usize = 8;
/// Folders with more subfolders than this skip compaction (it peeks into
/// every subfolder).
const MAX_COMPACT_PEEKS: usize = 200;

/// How folders are listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ListOptions {
    /// Also list `.gitignore`d entries (flagged as ignored).
    pub show_ignored: bool,
    /// Merge chains of single-child folders into one entry.
    pub compact: bool,
}

impl Default for ListOptions {
    fn default() -> Self {
        Self {
            show_ignored: false,
            compact: true,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DirEntry {
    /// Full path; for a compacted chain, the deepest folder.
    pub path: PathBuf,
    /// File name, or `a/b/c` for a compacted chain.
    pub name: String,
    pub is_dir: bool,
    /// Hidden by `.gitignore` (only listed with `show_ignored`).
    pub ignored: bool,
    pub symlink: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct DirListing {
    pub entries: Vec<DirEntry>,
    /// Entries left out past [`MAX_ENTRIES_PER_DIR`].
    pub omitted: usize,
}

/// Lists `dir`: folders first, then files, case-insensitive by name.
/// `None` when `dir` is not a folder (deleted, renamed, or a file).
pub fn list_dir(dir: &Path, opts: ListOptions) -> Option<DirListing> {
    if !dir.is_dir() {
        return None;
    }
    let visible = children(dir, true);
    let mut entries = if opts.show_ignored {
        let shown: HashSet<PathBuf> = visible.into_iter().map(|e| e.path).collect();
        children(dir, false)
            .into_iter()
            .map(|mut entry| {
                entry.ignored = !shown.contains(&entry.path);
                entry
            })
            .collect()
    } else {
        visible
    };
    entries.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
            .then_with(|| a.name.cmp(&b.name))
    });
    let omitted = entries.len().saturating_sub(MAX_ENTRIES_PER_DIR);
    entries.truncate(MAX_ENTRIES_PER_DIR);
    let dirs = entries.iter().filter(|e| e.is_dir && !e.symlink).count();
    if opts.compact && dirs <= MAX_COMPACT_PEEKS {
        for entry in entries.iter_mut().filter(|e| e.is_dir && !e.symlink) {
            compact(entry, opts);
        }
    }
    Some(DirListing { entries, omitted })
}

/// Follows a chain of folders that each hold exactly one folder.
fn compact(entry: &mut DirEntry, opts: ListOptions) {
    for _ in 0..MAX_COMPACT_DEPTH {
        let mut kids = walker(&entry.path, !opts.show_ignored)
            .filter_map(Result::ok)
            .filter(|e| e.depth() == 1)
            .take(2);
        let (Some(only), None) = (kids.next(), kids.next()) else {
            return;
        };
        let real_dir = only.file_type().is_some_and(|t| t.is_dir()) && !only.path_is_symlink();
        if !real_dir {
            return;
        }
        entry.name = format!("{}/{}", entry.name, only.file_name().to_string_lossy());
        entry.path = only.into_path();
    }
}

fn walker(dir: &Path, respect_ignore: bool) -> ignore::Walk {
    let mut builder = ignore::WalkBuilder::new(dir);
    builder
        .max_depth(Some(1))
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git");
    if !respect_ignore {
        builder
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false);
    }
    builder.build()
}

fn children(dir: &Path, respect_ignore: bool) -> Vec<DirEntry> {
    walker(dir, respect_ignore)
        .filter_map(Result::ok)
        .filter(|entry| entry.depth() == 1)
        .map(|entry| {
            let symlink = entry.path_is_symlink();
            let is_dir = entry.file_type().is_some_and(|t| t.is_dir())
                // `file_type` does not follow links; ask the target.
                || (symlink && entry.path().is_dir());
            DirEntry {
                name: entry.file_name().to_string_lossy().into_owned(),
                path: entry.into_path(),
                is_dir,
                ignored: false,
                symlink,
            }
        })
        .collect()
}

/// One path of the `/` filter index, relative to the root.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IndexEntry {
    pub rel: String,
    pub is_dir: bool,
}

/// Every path under `root` (same visibility rules as the tree), capped at
/// [`MAX_INDEX_ENTRIES`].
pub fn build_index(root: &Path, show_ignored: bool) -> Vec<IndexEntry> {
    let mut builder = ignore::WalkBuilder::new(root);
    builder
        .hidden(false)
        .require_git(false)
        .filter_entry(|entry| entry.file_name() != ".git");
    if show_ignored {
        builder
            .ignore(false)
            .git_ignore(false)
            .git_global(false)
            .git_exclude(false)
            .parents(false);
    }
    builder
        .build()
        .filter_map(Result::ok)
        .filter(|entry| entry.depth() > 0)
        .take(MAX_INDEX_ENTRIES)
        .filter_map(|entry| {
            let rel = entry.path().strip_prefix(root).ok()?;
            let is_dir = entry.file_type().is_some_and(|t| t.is_dir())
                || (entry.path_is_symlink() && entry.path().is_dir());
            Some(IndexEntry {
                rel: rel.to_string_lossy().replace('\\', "/"),
                is_dir,
            })
        })
        .collect()
}

/// Best fuzzy matches of `query` among `index`, best first.
pub fn fuzzy_match<'a>(index: &'a [IndexEntry], query: &str, limit: usize) -> Vec<&'a IndexEntry> {
    let query = query.trim();
    if query.is_empty() {
        return Vec::new();
    }
    let pattern = Pattern::new(
        query,
        CaseMatching::Ignore,
        Normalization::Smart,
        AtomKind::Fuzzy,
    );
    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());
    let mut buf = Vec::new();
    let mut scored: Vec<(&IndexEntry, u32)> = index
        .iter()
        .filter_map(|entry| {
            pattern
                .score(Utf32Str::new(&entry.rel, &mut buf), &mut matcher)
                .map(|score| (entry, score))
        })
        .collect();
    scored.sort_by(|(a, a_score), (b, b_score)| {
        b_score
            .cmp(a_score)
            .then_with(|| a.rel.len().cmp(&b.rel.len()))
            .then_with(|| a.rel.cmp(&b.rel))
    });
    scored
        .into_iter()
        .take(limit)
        .map(|(entry, _)| entry)
        .collect()
}

/// Adds every folder above root-relative `rel` (`a`, `a/b` for `a/b/c`).
pub fn insert_ancestors(set: &mut HashSet<String>, rel: &str) {
    for (i, ch) in rel.char_indices() {
        if ch == '/' && i > 0 {
            set.insert(rel[..i].to_string());
        }
    }
}

/// `path` relative to `root` with `/` separators, or `None` when outside.
/// Relative paths are taken from `root`; symlinked roots (e.g. `/tmp` on
/// macOS) match their canonical form.
pub fn relative_to(root: &Path, path: &Path) -> Option<String> {
    let joined = normalize(&root.join(path));
    let rel = match joined.strip_prefix(normalize(root)) {
        Ok(rel) => rel.to_path_buf(),
        Err(_) => {
            let canonical_root = root.canonicalize().ok()?;
            let canonical = canonicalize_lenient(&joined)?;
            canonical.strip_prefix(&canonical_root).ok()?.to_path_buf()
        }
    };
    Some(rel.to_string_lossy().replace('\\', "/"))
}

/// Resolves `.` and `..` without touching the filesystem.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other),
        }
    }
    out
}

/// Canonical path, also for a file that was just deleted (via its parent).
fn canonicalize_lenient(path: &Path) -> Option<PathBuf> {
    path.canonicalize().ok().or_else(|| {
        let parent = path.parent()?.canonicalize().ok()?;
        Some(parent.join(path.file_name()?))
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    fn names(listing: &DirListing) -> Vec<String> {
        listing.entries.iter().map(|e| e.name.clone()).collect()
    }

    #[test]
    fn compacts_single_child_folder_chains() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("src/ui/components")).unwrap();
        fs::write(root.join("src/ui/components/a.rs"), "").unwrap();
        fs::create_dir_all(root.join("docs/guide")).unwrap();
        fs::write(root.join("docs/readme.md"), "").unwrap();
        let listing = list_dir(root, ListOptions::default()).unwrap();
        assert_eq!(names(&listing), ["docs", "src/ui/components"]);
        assert_eq!(listing.entries[1].path, root.join("src/ui/components"));

        let flat = ListOptions {
            compact: false,
            ..ListOptions::default()
        };
        assert_eq!(names(&list_dir(root, flat).unwrap()), ["docs", "src"]);
    }

    #[test]
    fn ignored_entries_are_hidden_or_flagged() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("target/debug")).unwrap();
        fs::create_dir_all(root.join(".git")).unwrap();
        fs::write(root.join(".gitignore"), "target/\n.env\n").unwrap();
        fs::write(root.join(".env"), "").unwrap();
        fs::write(root.join("a.rs"), "").unwrap();
        let listing = list_dir(root, ListOptions::default()).unwrap();
        assert_eq!(names(&listing), [".gitignore", "a.rs"]);

        let all = ListOptions {
            show_ignored: true,
            compact: false,
        };
        let listing = list_dir(root, all).unwrap();
        let summary: Vec<(String, bool)> = listing
            .entries
            .iter()
            .map(|e| (e.name.clone(), e.ignored))
            .collect();
        assert_eq!(
            summary,
            [
                ("target".to_string(), true),
                (".env".to_string(), true),
                (".gitignore".to_string(), false),
                ("a.rs".to_string(), false),
            ]
        );
        assert!(build_index(root, false).iter().all(|e| e.rel != ".env"));
        assert!(build_index(root, true).iter().any(|e| e.rel == ".env"));
    }

    #[test]
    fn caps_huge_folders_and_counts_the_rest() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..MAX_ENTRIES_PER_DIR + 5 {
            fs::write(dir.path().join(format!("f{i:05}")), "").unwrap();
        }
        let listing = list_dir(dir.path(), ListOptions::default()).unwrap();
        assert_eq!(listing.entries.len(), MAX_ENTRIES_PER_DIR);
        assert_eq!(listing.omitted, 5);
        assert!(list_dir(&dir.path().join("f00000"), ListOptions::default()).is_none());
    }

    #[cfg(unix)]
    #[test]
    fn symlinked_folders_are_folders() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        fs::create_dir_all(root.join("real")).unwrap();
        fs::write(root.join("real/x.rs"), "").unwrap();
        std::os::unix::fs::symlink(root.join("real"), root.join("link")).unwrap();
        let listing = list_dir(root, ListOptions::default()).unwrap();
        let link = listing.entries.iter().find(|e| e.name == "link").unwrap();
        assert!(link.is_dir && link.symlink);
        // Its contents list through the link.
        let inside = list_dir(&root.join("link"), ListOptions::default()).unwrap();
        assert_eq!(names(&inside), ["x.rs"]);
    }

    #[test]
    fn fuzzy_match_ranks_and_limits() {
        let index: Vec<IndexEntry> = ["src/main.rs", "src/ui/main_view.rs", "README.md"]
            .iter()
            .map(|rel| IndexEntry {
                rel: rel.to_string(),
                is_dir: false,
            })
            .collect();
        let hits: Vec<&str> = fuzzy_match(&index, "main", 10)
            .iter()
            .map(|e| e.rel.as_str())
            .collect();
        assert_eq!(hits, ["src/main.rs", "src/ui/main_view.rs"]);
        assert_eq!(fuzzy_match(&index, "main", 1).len(), 1);
        assert!(fuzzy_match(&index, "  ", 10).is_empty());
    }
}
