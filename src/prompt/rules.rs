use std::path::{Path, PathBuf};

const DEFAULT_MAX_RULE_BYTES: usize = 32 * 1024;

#[derive(Debug, Clone)]
struct RuleFile {
    path: PathBuf,
    contents: String,
    truncated: bool,
}

#[derive(Debug, Clone, Default)]
struct ResolvedRules {
    local: Option<RuleFile>,
    global: Option<RuleFile>,
}

#[derive(Debug, Clone)]
struct ResolveOptions {
    config_dir: Option<PathBuf>,
    max_bytes: usize,
}

impl Default for ResolveOptions {
    fn default() -> Self {
        Self {
            config_dir: dirs::config_dir(),
            max_bytes: DEFAULT_MAX_RULE_BYTES,
        }
    }
}

pub async fn get_custom_instructions(working_directory: &str) -> String {
    let rules = resolve_rules(Path::new(working_directory), ResolveOptions::default()).await;
    format_rules_for_prompt(&rules)
}

async fn resolve_rules(start_dir: &Path, opts: ResolveOptions) -> ResolvedRules {
    let local = resolve_local_rules(start_dir, &opts).await;
    let global = resolve_global_rules(&opts).await;
    ResolvedRules { local, global }
}

/// Nearest `AGENTS.md`, walking up from `start_dir`. Tool-specific rule files
/// such as `CLAUDE.md` are intentionally not read.
async fn resolve_local_rules(start_dir: &Path, opts: &ResolveOptions) -> Option<RuleFile> {
    let mut dir = start_dir.to_path_buf();
    if !dir.is_dir() {
        dir.pop();
    }

    loop {
        let agents = dir.join("AGENTS.md");
        if file_exists(&agents).await {
            if let Some(rule) = read_rule_file(&agents, opts.max_bytes).await {
                return Some(rule);
            }
        }

        if !dir.pop() {
            break;
        }
    }

    None
}

async fn resolve_global_rules(opts: &ResolveOptions) -> Option<RuleFile> {
    if let Some(config_dir) = &opts.config_dir {
        let global_agents = config_dir.join("ai48code").join("AGENTS.md");
        if file_exists(&global_agents).await {
            if let Some(rule) = read_rule_file(&global_agents, opts.max_bytes).await {
                return Some(rule);
            }
        }
    }

    None
}

fn format_rules_for_prompt(rules: &ResolvedRules) -> String {
    let mut out = String::new();

    if let Some(local) = &rules.local {
        push_rule_section(&mut out, local);
    }

    if let Some(global) = &rules.global {
        if !out.is_empty() {
            out.push_str("\n\n---\n\n");
        }
        push_rule_section(&mut out, global);
    }

    out
}

fn push_rule_section(out: &mut String, rule: &RuleFile) {
    let path_str = display_path_best_effort(&rule.path);
    out.push_str("Instructions from: ");
    out.push_str(&path_str);
    out.push('\n');
    out.push_str(&rule.contents);

    if rule.truncated {
        if !out.ends_with('\n') {
            out.push('\n');
        }
        out.push_str("\n[ai48code] Note: instructions truncated due to size limit.\n");
    } else if !out.ends_with('\n') {
        out.push('\n');
    }
}

fn display_path_best_effort(path: &Path) -> String {
    // Best-effort canonicalization; never fail prompt creation.
    std::fs::canonicalize(path)
        .unwrap_or_else(|_| path.to_path_buf())
        .display()
        .to_string()
}

async fn read_rule_file(path: &Path, max_bytes: usize) -> Option<RuleFile> {
    let bytes = tokio::fs::read(path).await.ok()?;

    let (slice, truncated) = if bytes.len() > max_bytes {
        (&bytes[..max_bytes], true)
    } else {
        (&bytes[..], false)
    };

    let contents = String::from_utf8_lossy(slice).to_string();
    Some(RuleFile {
        path: path.to_path_buf(),
        contents,
        truncated,
    })
}

async fn file_exists(path: &Path) -> bool {
    match tokio::fs::metadata(path).await {
        Ok(m) => m.is_file(),
        Err(_) => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn unique_temp_dir(prefix: &str) -> PathBuf {
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        std::env::temp_dir().join(format!("ai48code_{prefix}_{nanos}"))
    }

    fn write_file(path: &Path, contents: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(path, contents).unwrap();
    }

    #[tokio::test]
    async fn local_reads_agents_md_and_ignores_claude_md() {
        let root = unique_temp_dir("rules1");
        fs::create_dir_all(&root).unwrap();
        write_file(&root.join("AGENTS.md"), "agents");
        write_file(&root.join("CLAUDE.md"), "claude");

        let opts = ResolveOptions {
            config_dir: None,
            max_bytes: 1024,
        };
        let rules = resolve_rules(&root, opts).await;
        assert!(rules.local.is_some());
        assert_eq!(rules.local.unwrap().contents, "agents");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn prompt_includes_both_project_and_global_rules() {
        let root = tempfile::tempdir().unwrap();
        let project = root.path().join("project");
        let config_dir = root.path().join("config");
        let local_path = project.join("AGENTS.md");
        let global_path = config_dir.join("ai48code/AGENTS.md");
        write_file(&local_path, "local-rule-marker");
        write_file(&global_path, "global-rule-marker");

        let rules = resolve_rules(
            &project,
            ResolveOptions {
                config_dir: Some(config_dir),
                max_bytes: 1024,
            },
        )
        .await;
        let prompt = format_rules_for_prompt(&rules);

        assert!(prompt.contains(&format!(
            "Instructions from: {}",
            display_path_best_effort(&local_path)
        )));
        assert!(prompt.contains(&format!(
            "Instructions from: {}",
            display_path_best_effort(&global_path)
        )));
        assert_eq!(prompt.matches("local-rule-marker").count(), 1);
        assert_eq!(prompt.matches("global-rule-marker").count(), 1);
    }

    #[tokio::test]
    async fn upward_traversal_finds_parent_rules() {
        let root = unique_temp_dir("rules2");
        let child = root.join("a").join("b");
        fs::create_dir_all(&child).unwrap();
        write_file(&root.join("AGENTS.md"), "root agents");

        let opts = ResolveOptions {
            config_dir: None,
            max_bytes: 1024,
        };
        let rules = resolve_rules(&child, opts).await;
        assert!(rules.local.is_some());
        assert_eq!(rules.local.unwrap().contents, "root agents");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn claude_md_is_ignored_and_parent_agents_md_wins() {
        let root = unique_temp_dir("rules3");
        let child = root.join("child");
        fs::create_dir_all(&child).unwrap();
        write_file(&root.join("AGENTS.md"), "parent agents");
        write_file(&child.join("CLAUDE.md"), "child claude");

        let opts = ResolveOptions {
            config_dir: None,
            max_bytes: 1024,
        };
        let rules = resolve_rules(&child, opts).await;
        assert_eq!(rules.local.unwrap().contents, "parent agents");

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn claude_md_alone_provides_no_rules() {
        let root = unique_temp_dir("rules6");
        fs::create_dir_all(&root).unwrap();
        write_file(&root.join("CLAUDE.md"), "claude");
        let config_dir = root.join("config");
        write_file(
            &config_dir.join("claude").join("CLAUDE.md"),
            "claude global",
        );

        let opts = ResolveOptions {
            config_dir: Some(config_dir),
            max_bytes: 1024,
        };
        let rules = resolve_rules(&root, opts).await;
        assert!(rules.local.is_none());
        assert!(rules.global.is_none());

        let _ = fs::remove_dir_all(&root);
    }

    #[tokio::test]
    async fn truncates_large_files() {
        let root = unique_temp_dir("rules7");
        fs::create_dir_all(&root).unwrap();
        let big = "a".repeat(2048);
        write_file(&root.join("AGENTS.md"), &big);

        let opts = ResolveOptions {
            config_dir: None,
            max_bytes: 64,
        };
        let rules = resolve_rules(&root, opts).await;
        let rf = rules.local.unwrap();
        assert!(rf.truncated);
        assert_eq!(rf.contents.len(), 64);

        let _ = fs::remove_dir_all(&root);
    }
}
