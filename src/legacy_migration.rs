//! One-time move of pre-rebrand (`crabcode`) directories to their AI48Code names.
//!
//! Runs at startup. A legacy directory is moved only when the new one does not
//! exist yet, so existing AI48Code data is never overwritten and the move happens
//! at most once. Project-level `.crabcode/` folders are left alone because they
//! may be tracked in someone else's repository.

use std::fs;
use std::path::{Path, PathBuf};

const LEGACY: &str = "crabcode";
const CURRENT: &str = "ai48code";

/// Base directories that may contain legacy `crabcode` entries.
#[derive(Debug, Clone, Default)]
pub struct MigrationRoots {
    /// `$XDG_CONFIG_HOME` or `~/.config`.
    pub config_home: Option<PathBuf>,
    /// `$XDG_STATE_HOME` or `~/.local/state`.
    pub state_home: Option<PathBuf>,
    /// Platform config dir from `dirs::config_dir()` (global `AGENTS.md`).
    pub platform_config_dir: Option<PathBuf>,
    /// User home (for `~/.crabcode`).
    pub home: Option<PathBuf>,
}

impl MigrationRoots {
    pub fn from_env() -> Self {
        Self {
            config_home: Some(crate::config::configuration::xdg_config_home()),
            state_home: Some(crate::persistence::state_home()),
            platform_config_dir: dirs::config_dir(),
            home: dirs::home_dir(),
        }
    }
}

/// Moves legacy directories and files. Returns one line per completed move.
pub fn migrate(roots: &MigrationRoots) -> Vec<String> {
    let mut moves: Vec<(PathBuf, PathBuf)> = Vec::new();
    let mut push = |from: PathBuf, to: PathBuf| {
        if !moves.iter().any(|(f, _)| f == &from) {
            moves.push((from, to));
        }
    };

    if let Some(config) = &roots.config_home {
        push(config.join(LEGACY), config.join(CURRENT));
        for ext in ["jsonc", "json"] {
            push(
                config.join(format!("{LEGACY}.{ext}")),
                config.join(format!("{CURRENT}.{ext}")),
            );
        }
    }
    if let Some(dir) = &roots.platform_config_dir {
        push(dir.join(LEGACY), dir.join(CURRENT));
    }
    if let Some(state) = &roots.state_home {
        push(state.join(LEGACY), state.join(CURRENT));
    }
    if let Some(home) = &roots.home {
        push(
            home.join(format!(".{LEGACY}")),
            home.join(format!(".{CURRENT}")),
        );
    }

    let mut done = Vec::new();
    for (from, to) in moves {
        if move_if_absent(&from, &to) {
            done.push(format!("{} -> {}", from.display(), to.display()));
            if to.is_dir() {
                rename_config_files_inside(&to, &mut done);
            }
        } else if to.is_dir() {
            // A previous run may have moved the directory but not the files.
            rename_config_files_inside(&to, &mut done);
        }
    }
    done
}

fn rename_config_files_inside(dir: &Path, done: &mut Vec<String>) {
    for ext in ["jsonc", "json"] {
        let from = dir.join(format!("{LEGACY}.{ext}"));
        let to = dir.join(format!("{CURRENT}.{ext}"));
        if move_if_absent(&from, &to) {
            done.push(format!("{} -> {}", from.display(), to.display()));
        }
    }
}

fn move_if_absent(from: &Path, to: &Path) -> bool {
    if fs::symlink_metadata(from).is_err() || fs::symlink_metadata(to).is_ok() {
        return false;
    }
    match fs::rename(from, to) {
        Ok(()) => true,
        Err(err) => {
            let _ = crate::logging::log(&format!(
                "legacy migration: could not move {} to {}: {err}",
                from.display(),
                to.display()
            ));
            false
        }
    }
}

/// Startup entry point. Skipped in test mode so tests never touch real dirs.
pub fn run_startup_migration() {
    if cfg!(test) || std::env::var_os("AI48CODE_TEST_MODE").is_some() {
        return;
    }
    for line in migrate(&MigrationRoots::from_env()) {
        let _ = crate::logging::log(&format!("legacy migration: moved {line}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn roots(base: &Path) -> MigrationRoots {
        MigrationRoots {
            config_home: Some(base.join("config")),
            state_home: Some(base.join("state")),
            platform_config_dir: Some(base.join("config")),
            home: Some(base.join("home")),
        }
    }

    #[test]
    fn moves_legacy_dirs_and_renames_config_files() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::create_dir_all(base.join("config/crabcode/agents")).unwrap();
        fs::write(
            base.join("config/crabcode/crabcode.jsonc"),
            "{ /* mine */ }",
        )
        .unwrap();
        fs::create_dir_all(base.join("state/crabcode")).unwrap();
        fs::write(base.join("state/crabcode/auth.json"), "{}").unwrap();
        fs::create_dir_all(base.join("home/.crabcode/commands")).unwrap();

        let done = migrate(&roots(base));

        assert!(!base.join("config/crabcode").exists());
        assert_eq!(
            fs::read_to_string(base.join("config/ai48code/ai48code.jsonc")).unwrap(),
            "{ /* mine */ }"
        );
        assert!(base.join("config/ai48code/agents").is_dir());
        assert!(base.join("state/ai48code/auth.json").is_file());
        assert!(base.join("home/.ai48code/commands").is_dir());
        assert_eq!(done.len(), 4, "{done:?}");
    }

    #[test]
    fn never_overwrites_existing_ai48code_data() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::create_dir_all(base.join("state/crabcode")).unwrap();
        fs::write(base.join("state/crabcode/auth.json"), "old").unwrap();
        fs::create_dir_all(base.join("state/ai48code")).unwrap();
        fs::write(base.join("state/ai48code/auth.json"), "new").unwrap();

        migrate(&roots(base));

        assert_eq!(
            fs::read_to_string(base.join("state/ai48code/auth.json")).unwrap(),
            "new"
        );
        assert!(base.join("state/crabcode/auth.json").exists());
    }

    #[test]
    fn second_run_is_a_no_op() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::create_dir_all(base.join("state/crabcode")).unwrap();
        assert_eq!(migrate(&roots(base)).len(), 1);
        assert!(migrate(&roots(base)).is_empty());
    }

    #[test]
    fn moves_top_level_legacy_config_file() {
        let tmp = tempfile::tempdir().unwrap();
        let base = tmp.path();
        fs::create_dir_all(base.join("config")).unwrap();
        fs::write(base.join("config/crabcode.json"), "{}").unwrap();
        migrate(&roots(base));
        assert!(base.join("config/ai48code.json").is_file());
        assert!(!base.join("config/crabcode.json").exists());
    }
}
