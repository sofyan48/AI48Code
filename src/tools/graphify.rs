//! Native bridge to the `graphify` knowledge-graph CLI.
//!
//! Mirrors graphify's documented agent workflow:
//! - `lessons`: `graphify reflect --if-stale`, then read `reflections/LESSONS.md`
//!   (preferred sources, dead ends, corrections) at the start of graph work.
//! - `query` (BFS, or DFS via `mode`), `path`, `explain`, `affected`, `god_nodes`:
//!   scoped subgraph lookups over `graph.json`.
//! - `save_result`: `graphify save-result` with an `--outcome` so the next
//!   `reflect` learns from this session.
//!
//! Agent file edits trigger a debounced background `graphify update`
//! (AST-only, no LLM cost) through [`ToolHandler::on_files_changed`].

use crate::config::configuration::GraphifyConfig;
use crate::tools::ToolHandler;
use crate::tools::{get_integer_param, get_string_param, Tool, ToolContext, ToolError, ToolResult};
use async_trait::async_trait;
use lazy_static::lazy_static;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tokio::process::Command;

const UPDATE_TIMEOUT: Duration = Duration::from_secs(300);
const UPDATE_DEBOUNCE: Duration = Duration::from_secs(2);
const OUTPUT_LIMIT_BYTES: usize = 40 * 1024;
const MIN_BUDGET: i64 = 100;
const MAX_BUDGET: i64 = 8000;
const MAX_DEPTH: i64 = 5;
const MAX_TOP: i64 = 50;
const LESSONS_RELATIVE: &str = "reflections/LESSONS.md";
const MEMORY_RELATIVE: &str = "memory";

/// Resolve the configured CLI: a bare name is looked up on `PATH`; anything
/// with a path separator (or `~/`) is used as a path.
pub fn resolve_command(command: &str) -> Option<PathBuf> {
    let command = command.trim();
    if command.is_empty() {
        return None;
    }

    if command.contains('/') || command.contains('\\') {
        let path = match command.strip_prefix("~/") {
            Some(rest) => dirs::home_dir()?.join(rest),
            None => PathBuf::from(command),
        };
        return path.is_file().then_some(path);
    }

    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var).find_map(|dir| {
        let candidate = dir.join(command);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{command}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
        None
    })
}

/// `graph.json` for `workdir`, honoring an absolute or project-relative config path.
pub fn graph_path(config: &GraphifyConfig, workdir: &Path) -> PathBuf {
    let configured = Path::new(config.graph());
    if configured.is_absolute() {
        configured.to_path_buf()
    } else {
        workdir.join(configured)
    }
}

/// Corpus root that `graphify update .` rebuilds into `<root>/graphify-out/graph.json`.
fn update_root(graph: &Path) -> Option<PathBuf> {
    let out_dir = graph.parent()?;
    let is_default_layout = graph.file_name().is_some_and(|name| name == "graph.json")
        && out_dir
            .file_name()
            .is_some_and(|name| name == "graphify-out");
    if !is_default_layout {
        return None;
    }
    out_dir.parent().map(Path::to_path_buf)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Query,
    Path,
    Explain,
    Affected,
    GodNodes,
    Lessons,
    SaveResult,
}

impl Action {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "query" => Some(Self::Query),
            "path" => Some(Self::Path),
            "explain" => Some(Self::Explain),
            "affected" => Some(Self::Affected),
            "god_nodes" => Some(Self::GodNodes),
            "lessons" => Some(Self::Lessons),
            "save_result" => Some(Self::SaveResult),
            _ => None,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Query => "query",
            Self::Path => "path",
            Self::Explain => "explain",
            Self::Affected => "affected",
            Self::GodNodes => "god_nodes",
            Self::Lessons => "lessons",
            Self::SaveResult => "save_result",
        }
    }
}

/// A fully-resolved CLI invocation.
#[derive(Debug, PartialEq, Eq)]
struct Invocation {
    action: Action,
    args: Vec<String>,
}

pub struct GraphifyTool {
    binary: PathBuf,
    config: GraphifyConfig,
}

impl GraphifyTool {
    pub fn new(binary: impl Into<PathBuf>, config: GraphifyConfig) -> Self {
        Self {
            binary: binary.into(),
            config,
        }
    }

    /// Returns the tool when graphify is enabled in config and its CLI is installed.
    pub fn detect(config: &GraphifyConfig) -> Option<Self> {
        if !config.is_enabled() {
            return None;
        }
        resolve_command(config.command()).map(|binary| Self::new(binary, config.clone()))
    }

    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["lessons", "query", "path", "explain", "affected", "god_nodes", "save_result"],
                    "description": "lessons: refresh and read LESSONS.md (preferred sources, dead ends, corrections); run once at the start of graph work. query: traverse the graph for a question. path: shortest path between two nodes. explain: a node and its neighbors. affected: what depends on a node (reverse traversal). god_nodes: most connected architectural hubs. save_result: record an answer and its outcome so future sessions learn from it."
                },
                "query": {
                    "type": "string",
                    "description": "action=query: space-separated terms taken from the graph's own vocabulary (node labels match by case-insensitive substring; no stemming or synonyms). action=explain|affected: node/symbol label."
                },
                "mode": {
                    "type": "string",
                    "enum": ["bfs", "dfs"],
                    "description": "action=query traversal. bfs (default): what is X connected to. dfs: how does X reach Y."
                },
                "budget": {
                    "type": "integer",
                    "description": "action=query token budget (100-8000). Defaults to the configured budget."
                },
                "from": { "type": "string", "description": "action=path: source node label." },
                "to": { "type": "string", "description": "action=path: target node label." },
                "depth": {
                    "type": "integer",
                    "description": "action=affected reverse traversal depth (1-5, default 2)."
                },
                "top": {
                    "type": "integer",
                    "description": "action=god_nodes count (1-50, default 10)."
                },
                "question": {
                    "type": "string",
                    "description": "action=save_result: the user's original question, verbatim."
                },
                "answer": {
                    "type": "string",
                    "description": "action=save_result: the answer you gave, including which graph terms you searched."
                },
                "result_type": {
                    "type": "string",
                    "enum": ["query", "path_query", "explain"],
                    "description": "action=save_result: which lookup produced the answer (default query)."
                },
                "nodes": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "action=save_result: node labels cited in the answer."
                },
                "outcome": {
                    "type": "string",
                    "enum": ["useful", "dead_end", "corrected"],
                    "description": "action=save_result: useful (cited nodes answered it), dead_end (led nowhere), corrected (the saved answer was wrong; set correction)."
                },
                "correction": {
                    "type": "string",
                    "description": "action=save_result with outcome=corrected: what the right answer was."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    fn build_invocation(&self, params: &Value, graph: &Path) -> Result<Invocation, ToolError> {
        let action_raw = get_string_param(params, "action")
            .ok_or_else(|| ToolError::Validation("Missing required parameter: action".into()))?;
        let action = Action::parse(&action_raw).ok_or_else(|| {
            ToolError::Validation(format!(
                "Unknown graphify action '{action_raw}'. Use one of: lessons, query, path, explain, affected, god_nodes, save_result"
            ))
        })?;

        let required = |name: &str| -> Result<String, ToolError> {
            get_string_param(params, name)
                .map(|value| value.trim().to_string())
                .filter(|value| !value.is_empty())
                .ok_or_else(|| {
                    ToolError::Validation(format!(
                        "graphify action '{}' requires a non-empty '{name}' parameter",
                        action.label()
                    ))
                })
        };
        let one_of = |name: &str, allowed: &[&str]| -> Result<Option<String>, ToolError> {
            match get_string_param(params, name) {
                None => Ok(None),
                Some(value) if allowed.contains(&value.as_str()) => Ok(Some(value)),
                Some(value) => Err(ToolError::Validation(format!(
                    "graphify '{name}' must be one of {}; got '{value}'",
                    allowed.join(", ")
                ))),
            }
        };

        let graph_arg = graph.to_string_lossy().to_string();
        let graph_dir = graph.parent().unwrap_or_else(|| Path::new("."));
        let memory_dir = graph_dir
            .join(MEMORY_RELATIVE)
            .to_string_lossy()
            .to_string();
        let mut args: Vec<String> = Vec::new();

        match action {
            Action::Query => {
                let budget = get_integer_param(params, "budget")
                    .unwrap_or(i64::from(self.config.budget()))
                    .clamp(MIN_BUDGET, MAX_BUDGET);
                args.extend(["query".into(), required("query")?]);
                if one_of("mode", &["bfs", "dfs"])?.as_deref() == Some("dfs") {
                    args.push("--dfs".into());
                }
                args.extend(["--budget".into(), budget.to_string()]);
                args.extend(["--graph".into(), graph_arg]);
            }
            Action::Path => {
                args.extend(["path".into(), required("from")?, required("to")?]);
                args.extend(["--graph".into(), graph_arg]);
            }
            Action::Explain => {
                args.extend(["explain".into(), required("query")?]);
                args.extend(["--graph".into(), graph_arg]);
            }
            Action::Affected => {
                args.extend(["affected".into(), required("query")?]);
                if let Some(depth) = get_integer_param(params, "depth") {
                    args.extend(["--depth".into(), depth.clamp(1, MAX_DEPTH).to_string()]);
                }
                args.extend(["--graph".into(), graph_arg]);
            }
            Action::GodNodes => {
                args.push("god-nodes".into());
                if let Some(top) = get_integer_param(params, "top") {
                    args.extend(["--top".into(), top.clamp(1, MAX_TOP).to_string()]);
                }
                args.extend(["--graph".into(), graph_arg]);
            }
            Action::Lessons => {
                args.extend([
                    "reflect".into(),
                    "--if-stale".into(),
                    "--memory-dir".into(),
                    memory_dir,
                    "--out".into(),
                    graph_dir
                        .join(LESSONS_RELATIVE)
                        .to_string_lossy()
                        .to_string(),
                    "--graph".into(),
                    graph_arg,
                ]);
            }
            Action::SaveResult => {
                let outcome = one_of("outcome", &["useful", "dead_end", "corrected"])?;
                let result_type = one_of("result_type", &["query", "path_query", "explain"])?
                    .unwrap_or_else(|| "query".to_string());
                args.extend([
                    "save-result".into(),
                    "--question".into(),
                    required("question")?,
                    "--answer".into(),
                    required("answer")?,
                    "--type".into(),
                    result_type,
                ]);
                let nodes: Vec<String> = params
                    .get("nodes")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_str)
                    .map(str::trim)
                    .filter(|node| !node.is_empty())
                    .map(str::to_string)
                    .collect();
                if !nodes.is_empty() {
                    args.push("--nodes".into());
                    args.extend(nodes);
                }
                if let Some(outcome) = &outcome {
                    args.extend(["--outcome".into(), outcome.clone()]);
                }
                if outcome.as_deref() == Some("corrected") {
                    args.extend(["--correction".into(), required("correction")?]);
                }
                args.extend(["--memory-dir".into(), memory_dir]);
            }
        }

        Ok(Invocation { action, args })
    }

    pub(crate) async fn ensure_index(&self, ctx: &ToolContext) -> Result<bool, ToolError> {
        let workdir = ctx.workdir();
        let graph = graph_path(&self.config, workdir);
        if graph.is_file() {
            return Ok(false);
        }
        if graph != workdir.join(GraphifyConfig::DEFAULT_GRAPH) {
            return Err(ToolError::NotFound(format!(
                "Graphify cannot create an index at the custom path {}. Automatic indexing uses {}.",
                graph.display(),
                GraphifyConfig::DEFAULT_GRAPH
            )));
        }
        if graph.symlink_metadata().is_ok() || graph.parent().is_some_and(Path::is_symlink) {
            return Err(ToolError::Execution(format!(
                "Graphify cannot create an index at {}: the destination is not a regular workspace output path.",
                graph.display()
            )));
        }

        let mut command = Command::new(&self.binary);
        command
            .args(["update", "."])
            .current_dir(workdir)
            .env_remove("GRAPHIFY_OUT")
            .env_remove("GRAPHIFY_FORCE");
        if graph
            .with_file_name("graph.html")
            .symlink_metadata()
            .is_err()
        {
            command.env("GRAPHIFY_VIZ_NODE_LIMIT", "0");
        }
        let output = self
            .run_command(command, "update", UPDATE_TIMEOUT, ctx)
            .await?;
        if !graph.is_file() {
            return Err(ToolError::Execution(format!(
                "Graphify did not produce an index at {}. {}",
                graph.display(),
                cap_output(&output)
            )));
        }
        Ok(true)
    }

    async fn run(
        &self,
        invocation: &Invocation,
        workdir: &Path,
        ctx: &ToolContext,
    ) -> Result<String, ToolError> {
        let mut command = Command::new(&self.binary);
        command.args(&invocation.args).current_dir(workdir);
        self.run_command(
            command,
            invocation.action.label(),
            Duration::from_secs(self.config.timeout_secs()),
            ctx,
        )
        .await
    }

    async fn run_command(
        &self,
        mut command: Command,
        label: &str,
        timeout: Duration,
        ctx: &ToolContext,
    ) -> Result<String, ToolError> {
        command
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = command.spawn().map_err(|err| {
            ToolError::Execution(format!("Failed to start {}: {err}", self.binary.display()))
        })?;

        let output = tokio::select! {
            result = tokio::time::timeout(timeout, child.wait_with_output()) => match result {
                Ok(Ok(output)) => output,
                Ok(Err(err)) => return Err(ToolError::Execution(format!("graphify {label} failed: {err}"))),
                Err(_) => return Err(ToolError::Execution(format!(
                    "graphify {label} timed out after {}s",
                    timeout.as_secs()
                ))),
            },
            _ = ctx.cancel_token.cancelled() => {
                return Err(ToolError::Execution(format!("graphify {label} cancelled")));
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout)
            .trim_end()
            .to_string();
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            let detail = if stderr.trim().is_empty() {
                stdout.as_str()
            } else {
                stderr.trim()
            };
            return Err(ToolError::Execution(format!(
                "graphify {label} exited with {}: {}",
                output.status,
                cap_output(detail)
            )));
        }
        Ok(stdout)
    }
}

#[async_trait]
impl ToolHandler for GraphifyTool {
    fn definition(&self) -> Tool {
        Tool {
            id: "graphify".to_string(),
            description: String::from(
                "Query the project's graphify knowledge graph: symbols, files, call/import relationships \
                 and architectural communities, with file:line locations.\n\n\
                 Prefer this over broad grep/read sweeps for codebase questions (\"how is X wired\", \
                 \"what depends on Y\", \"how does A reach B\"). Workflow:\n\
                 1. action=lessons once at the start of graph work; start from preferred sources and skip known dead ends.\n\
                 2. action=query with terms that appear in node labels (matching is literal substring: \
                 translate the question into the codebase's own identifiers). Use mode=dfs to trace a chain. \
                 Use path/explain/affected/god_nodes for focused lookups.\n\
                 3. Read the specific files it points to before changing code; edges marked INFERRED or \
                 AMBIGUOUS are hints, not facts. Answer only from what the graph and source show.\n\
                 4. After answering from the graph, action=save_result with outcome useful, dead_end, or \
                 corrected so future sessions learn.\n\n\
                 If the project has no graph, ask the user to run `/graphify` in AI48Code or \
                 `graphify update .` from the project root to create the local code index.",
            ),
            parameters: Vec::new(),
            input_schema: Some(Self::input_schema()),
        }
    }

    fn validate(&self, params: &Value) -> Result<(), ToolError> {
        if !params.is_object() {
            return Err(ToolError::Validation(
                "Parameters must be an object".to_string(),
            ));
        }
        self.build_invocation(params, Path::new(GraphifyConfig::DEFAULT_GRAPH))
            .map(|_| ())
    }

    async fn execute(&self, params: Value, ctx: &ToolContext) -> Result<ToolResult, ToolError> {
        let workdir = ctx.workdir().to_path_buf();
        let graph = graph_path(&self.config, &workdir);
        let invocation = self.build_invocation(&params, &graph)?;
        if !graph.is_file() {
            return Err(ToolError::NotFound(format!(
                "No Graphify index at {}. Run `/graphify` in AI48Code or `graphify update .` from the project root to create it.",
                graph.display()
            )));
        }

        let stdout = self.run(&invocation, &workdir, ctx).await?;
        let action = invocation.action;

        let body = if action == Action::Lessons {
            let lessons = graph
                .parent()
                .unwrap_or_else(|| Path::new("."))
                .join(LESSONS_RELATIVE);
            match tokio::fs::read_to_string(&lessons).await {
                Ok(text) if !text.trim().is_empty() => cap_output(text.trim_end()),
                _ => "No lessons recorded yet. Use action=save_result with an outcome after answering from the graph.".to_string(),
            }
        } else if stdout.trim().is_empty() {
            "(no results)".to_string()
        } else {
            cap_output(&stdout)
        };

        let subject = match action {
            Action::Path => format!(
                "{} -> {}",
                get_string_param(&params, "from").unwrap_or_default(),
                get_string_param(&params, "to").unwrap_or_default()
            ),
            Action::GodNodes => "hubs".to_string(),
            Action::Lessons => "LESSONS.md".to_string(),
            Action::SaveResult => {
                get_string_param(&params, "outcome").unwrap_or_else(|| "saved".to_string())
            }
            _ => get_string_param(&params, "query").unwrap_or_default(),
        };

        Ok(
            ToolResult::new(format!("graphify {}: {}", action.label(), subject), body)
                .with_metadata("action", Value::String(action.label().to_string()))
                .with_metadata("graph", Value::String(graph.to_string_lossy().to_string())),
        )
    }

    fn on_files_changed(&self, workdir: &Path) {
        if self.config.auto_update_enabled() {
            schedule_graph_update(&self.binary, &graph_path(&self.config, workdir));
        }
    }
}

fn cap_output(text: &str) -> String {
    if text.len() <= OUTPUT_LIMIT_BYTES {
        return text.to_string();
    }
    let mut end = OUTPUT_LIMIT_BYTES;
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    format!(
        "{}\n\n[graphify output truncated to {} bytes; narrow the query or lower the budget]",
        &text[..end],
        OUTPUT_LIMIT_BYTES
    )
}

#[derive(Default)]
struct UpdateState {
    running: bool,
    pending: bool,
}

lazy_static! {
    static ref UPDATE_STATES: Mutex<HashMap<PathBuf, UpdateState>> = Mutex::new(HashMap::new());
}

/// Debounced, coalesced background `graphify update .` for `graph`.
///
/// No-op unless the graph already exists (projects that never opted into
/// graphify stay untouched) and uses graphify's default `graphify-out/` layout.
/// Requests arriving while an update runs collapse into one follow-up run.
fn schedule_graph_update(binary: &Path, graph: &Path) {
    if !graph.is_file() {
        return;
    }
    let Some(root) = update_root(graph) else {
        crate::emit_log!(
            "[graphify] auto-update skipped: {} is not a graphify-out/graph.json layout",
            graph.display()
        );
        return;
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };

    {
        let Ok(mut states) = UPDATE_STATES.lock() else {
            return;
        };
        let state = states.entry(root.clone()).or_default();
        if state.running {
            state.pending = true;
            return;
        }
        state.running = true;
        state.pending = false;
    }

    let binary = binary.to_path_buf();
    handle.spawn(async move {
        loop {
            tokio::time::sleep(UPDATE_DEBOUNCE).await;
            run_graph_update(&binary, &root).await;

            let Ok(mut states) = UPDATE_STATES.lock() else {
                return;
            };
            let state = states.entry(root.clone()).or_default();
            if state.pending {
                state.pending = false;
                continue;
            }
            state.running = false;
            return;
        }
    });
}

async fn run_graph_update(binary: &Path, root: &Path) {
    let mut command = Command::new(binary);
    command
        .args(["update", "."])
        .current_dir(root)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);

    let started = std::time::Instant::now();
    let result = match command.spawn() {
        Ok(child) => tokio::time::timeout(UPDATE_TIMEOUT, child.wait_with_output()).await,
        Err(err) => {
            crate::emit_log!("[graphify] update spawn failed: {}", err);
            return;
        }
    };

    match result {
        Ok(Ok(output)) if output.status.success() => crate::emit_log!(
            "[graphify] graph updated root={} duration_ms={}",
            root.display(),
            started.elapsed().as_millis()
        ),
        Ok(Ok(output)) => crate::emit_log!(
            "[graphify] update failed status={} stderr={}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        ),
        Ok(Err(err)) => crate::emit_log!("[graphify] update failed: {}", err),
        Err(_) => crate::emit_log!(
            "[graphify] update timed out after {}s",
            UPDATE_TIMEOUT.as_secs()
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const GRAPH: &str = "/p/graphify-out/graph.json";

    fn tool() -> GraphifyTool {
        GraphifyTool::new("graphify", GraphifyConfig::default())
    }

    fn args(params: Value) -> Vec<String> {
        tool()
            .build_invocation(&params, Path::new(GRAPH))
            .unwrap()
            .args
    }

    #[test]
    fn builds_query_args_with_mode_and_clamped_budget() {
        assert_eq!(
            args(json!({"action": "query", "query": "tool registry"})),
            vec![
                "query",
                "tool registry",
                "--budget",
                "2000",
                "--graph",
                GRAPH
            ]
        );
        assert_eq!(
            args(json!({"action": "query", "query": "x", "mode": "dfs", "budget": 999999})),
            vec!["query", "x", "--dfs", "--budget", "8000", "--graph", GRAPH]
        );
        let custom = GraphifyTool::new(
            "graphify",
            GraphifyConfig {
                budget: Some(3000),
                ..Default::default()
            },
        );
        let invocation = custom
            .build_invocation(&json!({"action": "query", "query": "x"}), Path::new(GRAPH))
            .unwrap();
        assert!(invocation.args.contains(&"3000".to_string()));
    }

    #[test]
    fn builds_lookup_args() {
        assert_eq!(
            args(json!({"action": "path", "from": "App", "to": "ToolRegistry"})),
            vec!["path", "App", "ToolRegistry", "--graph", GRAPH]
        );
        assert_eq!(
            args(json!({"action": "affected", "query": "ToolRegistry", "depth": 9})),
            vec!["affected", "ToolRegistry", "--depth", "5", "--graph", GRAPH]
        );
        assert_eq!(
            args(json!({"action": "god-nodes", "top": 3})),
            vec!["god-nodes", "--top", "3", "--graph", GRAPH]
        );
    }

    #[test]
    fn builds_lessons_and_save_result_args_next_to_graph() {
        assert_eq!(
            args(json!({"action": "lessons"})),
            vec![
                "reflect",
                "--if-stale",
                "--memory-dir",
                "/p/graphify-out/memory",
                "--out",
                "/p/graphify-out/reflections/LESSONS.md",
                "--graph",
                GRAPH
            ]
        );
        assert_eq!(
            args(json!({
                "action": "save_result",
                "question": "how are tools registered?",
                "answer": "init.rs registers them",
                "result_type": "explain",
                "nodes": ["ToolRegistry", " ", "init.rs"],
                "outcome": "corrected",
                "correction": "dynamic tools too"
            })),
            vec![
                "save-result",
                "--question",
                "how are tools registered?",
                "--answer",
                "init.rs registers them",
                "--type",
                "explain",
                "--nodes",
                "ToolRegistry",
                "init.rs",
                "--outcome",
                "corrected",
                "--correction",
                "dynamic tools too",
                "--memory-dir",
                "/p/graphify-out/memory"
            ]
        );
    }

    #[test]
    fn rejects_missing_or_unknown_inputs() {
        let tool = tool();
        for bad in [
            json!({}),
            json!({"action": "drop"}),
            json!({"action": "query", "query": "  "}),
            json!({"action": "query", "query": "x", "mode": "random"}),
            json!({"action": "path", "from": "A"}),
            json!({"action": "save_result", "question": "q"}),
            json!({"action": "save_result", "question": "q", "answer": "a", "outcome": "great"}),
            json!({"action": "save_result", "question": "q", "answer": "a", "outcome": "corrected"}),
        ] {
            assert!(tool.validate(&bad).is_err(), "{bad}");
        }
        assert!(tool.validate(&json!({"action": "god_nodes"})).is_ok());
        assert!(tool.validate(&json!({"action": "lessons"})).is_ok());
    }

    #[tokio::test]
    async fn reports_missing_graph() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ToolContext::from_cancel_token(
            "s",
            "m",
            "build",
            tokio_util::sync::CancellationToken::new(),
        )
        .with_workdir(dir.path());
        let err = tool()
            .execute(json!({"action": "god_nodes"}), &ctx)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("/graphify"), "{err}");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn slash_index_creation_runs_once_before_querying() {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().unwrap();
        let binary = dir.path().join("graphify");
        std::fs::write(
            &binary,
            "#!/bin/sh\ncase \"$1\" in\n  update) test \"$2\" = . && mkdir graphify-out && printf '{}' > graphify-out/graph.json;;\n  god-nodes) test -f graphify-out/graph.json && echo 'KnownSymbol';;\n  *) exit 1;;\nesac\n",
        )
        .unwrap();
        std::fs::set_permissions(&binary, std::fs::Permissions::from_mode(0o700)).unwrap();
        let tool = GraphifyTool::new(binary, GraphifyConfig::default());
        let ctx = ToolContext::from_cancel_token(
            "s",
            "m",
            "plan",
            tokio_util::sync::CancellationToken::new(),
        )
        .with_workdir(dir.path());

        assert!(tool.ensure_index(&ctx).await.unwrap());
        assert!(!tool.ensure_index(&ctx).await.unwrap());
        let result = tool
            .execute(json!({"action": "god_nodes", "top": 5}), &ctx)
            .await
            .unwrap();
        assert_eq!(result.output, "KnownSymbol");
    }

    #[tokio::test]
    async fn slash_index_creation_does_not_build_at_a_custom_path() {
        let dir = tempfile::tempdir().unwrap();
        let tool = GraphifyTool::new(
            "unused",
            GraphifyConfig {
                graph: Some("elsewhere/kg.json".into()),
                ..Default::default()
            },
        );
        let ctx = ToolContext::from_cancel_token(
            "s",
            "m",
            "plan",
            tokio_util::sync::CancellationToken::new(),
        )
        .with_workdir(dir.path());

        let err = tool.ensure_index(&ctx).await.unwrap_err();
        assert!(err.to_string().contains("custom path"), "{err}");
        assert!(!dir.path().join("graphify-out").exists());
    }

    #[test]
    fn resolves_graph_and_update_root() {
        let workdir = Path::new("/repo");
        assert_eq!(
            graph_path(&GraphifyConfig::default(), workdir),
            PathBuf::from("/repo/graphify-out/graph.json")
        );
        let nested = GraphifyConfig {
            graph: Some("docs/graphify-out/graph.json".into()),
            ..Default::default()
        };
        let graph = graph_path(&nested, workdir);
        assert_eq!(update_root(&graph), Some(PathBuf::from("/repo/docs")));
        assert_eq!(update_root(Path::new("/repo/custom/kg.json")), None);
    }

    #[test]
    fn detect_respects_enabled_and_command() {
        let disabled = GraphifyConfig {
            enabled: Some(false),
            ..Default::default()
        };
        assert!(GraphifyTool::detect(&disabled).is_none());
        let missing = GraphifyConfig {
            command: Some("/definitely/not/graphify".into()),
            ..Default::default()
        };
        assert!(GraphifyTool::detect(&missing).is_none());
        assert!(resolve_command("").is_none());
    }

    #[test]
    fn caps_output_on_char_boundary() {
        let text = "é".repeat(OUTPUT_LIMIT_BYTES);
        let capped = cap_output(&text);
        assert!(capped.contains("truncated"));
        assert!(capped.len() < text.len());
    }
}
