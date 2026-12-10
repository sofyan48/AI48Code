//! Native bridge to the `graphify` knowledge-graph CLI.
//!
//! The tool exposes read-only knowledge-graph lookups (`query`, `path`,
//! `explain`, `affected`, `god_nodes`) over `graphify-out/graph.json`, and
//! [`schedule_graph_update`] keeps that graph fresh after file mutations by
//! running `graphify update .` (AST-only, no LLM cost) in the background.

use crate::tools::{
    get_integer_param, get_string_param, Tool, ToolContext, ToolError, ToolHandler, ToolResult,
};
use async_trait::async_trait;
use lazy_static::lazy_static;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Mutex;
use std::time::Duration;
use tokio::process::Command;

pub const GRAPHIFY_BIN: &str = "graphify";
pub const GRAPH_RELATIVE_PATH: &str = "graphify-out/graph.json";

const QUERY_TIMEOUT: Duration = Duration::from_secs(60);
const UPDATE_TIMEOUT: Duration = Duration::from_secs(300);
const UPDATE_DEBOUNCE: Duration = Duration::from_secs(2);
const OUTPUT_LIMIT_BYTES: usize = 40 * 1024;
const DEFAULT_BUDGET: i64 = 2000;
const MAX_BUDGET: i64 = 8000;
const MAX_DEPTH: i64 = 5;
const MAX_TOP: i64 = 50;

/// Locate the `graphify` executable on `PATH` without spawning a process.
pub fn find_graphify_binary() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    std::env::split_paths(&path_var).find_map(|dir| {
        let candidate = dir.join(GRAPHIFY_BIN);
        if candidate.is_file() {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            let exe = dir.join(format!("{GRAPHIFY_BIN}.exe"));
            if exe.is_file() {
                return Some(exe);
            }
        }
        None
    })
}

pub fn graph_path(workdir: &Path) -> PathBuf {
    workdir.join(GRAPH_RELATIVE_PATH)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    Query,
    Path,
    Explain,
    Affected,
    GodNodes,
}

impl Action {
    fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().replace('-', "_").as_str() {
            "query" => Some(Self::Query),
            "path" => Some(Self::Path),
            "explain" => Some(Self::Explain),
            "affected" => Some(Self::Affected),
            "god_nodes" => Some(Self::GodNodes),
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
        }
    }
}

pub struct GraphifyTool {
    binary: PathBuf,
}

impl GraphifyTool {
    pub fn new(binary: impl Into<PathBuf>) -> Self {
        Self {
            binary: binary.into(),
        }
    }

    /// Returns the tool when the `graphify` CLI is installed.
    pub fn detect() -> Option<Self> {
        find_graphify_binary().map(Self::new)
    }

    fn input_schema() -> Value {
        json!({
            "type": "object",
            "properties": {
                "action": {
                    "type": "string",
                    "enum": ["query", "path", "explain", "affected", "god_nodes"],
                    "description": "query: BFS over the graph for a natural-language question. path: shortest path between two nodes. explain: a node and its neighbors. affected: reverse traversal of what depends on a node. god_nodes: most connected architectural hubs."
                },
                "query": {
                    "type": "string",
                    "description": "Question (action=query) or node/symbol name (action=explain|affected)."
                },
                "from": {
                    "type": "string",
                    "description": "Source node name (action=path)."
                },
                "to": {
                    "type": "string",
                    "description": "Target node name (action=path)."
                },
                "budget": {
                    "type": "integer",
                    "description": "Token budget for action=query (default 2000, max 8000)."
                },
                "depth": {
                    "type": "integer",
                    "description": "Reverse traversal depth for action=affected (default 2, max 5)."
                },
                "top": {
                    "type": "integer",
                    "description": "Number of hubs for action=god_nodes (default 10, max 50)."
                }
            },
            "required": ["action"],
            "additionalProperties": false
        })
    }

    fn build_args(params: &Value) -> Result<(Action, Vec<String>), ToolError> {
        let action_raw = get_string_param(params, "action")
            .ok_or_else(|| ToolError::Validation("Missing required parameter: action".into()))?;
        let action = Action::parse(&action_raw).ok_or_else(|| {
            ToolError::Validation(format!(
                "Unknown graphify action '{action_raw}'. Use one of: query, path, explain, affected, god_nodes"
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

        let mut args = Vec::new();
        match action {
            Action::Query => {
                let budget = get_integer_param(params, "budget")
                    .unwrap_or(DEFAULT_BUDGET)
                    .clamp(100, MAX_BUDGET);
                args.extend([
                    "query".to_string(),
                    required("query")?,
                    "--budget".to_string(),
                    budget.to_string(),
                ]);
            }
            Action::Path => {
                args.extend(["path".to_string(), required("from")?, required("to")?]);
            }
            Action::Explain => {
                args.extend(["explain".to_string(), required("query")?]);
            }
            Action::Affected => {
                args.extend(["affected".to_string(), required("query")?]);
                if let Some(depth) = get_integer_param(params, "depth") {
                    args.extend(["--depth".to_string(), depth.clamp(1, MAX_DEPTH).to_string()]);
                }
            }
            Action::GodNodes => {
                args.push("god-nodes".to_string());
                if let Some(top) = get_integer_param(params, "top") {
                    args.extend(["--top".to_string(), top.clamp(1, MAX_TOP).to_string()]);
                }
            }
        }

        Ok((action, args))
    }
}

#[async_trait]
impl ToolHandler for GraphifyTool {
    fn definition(&self) -> Tool {
        Tool {
            id: "graphify".to_string(),
            description: String::from(
                "Query the project's graphify knowledge graph (graphify-out/graph.json): symbols, files, \
                 call/import relationships and architectural communities.\n\n\
                 Prefer this over broad grep/read sweeps for codebase questions such as \"how is X wired\", \
                 \"what depends on Y\", or \"how does A reach B\". Results are scoped subgraphs with \
                 file:line locations; follow up with read on the specific files it points to.\n\n\
                 The graph is refreshed automatically after edits, but it is structural: verify details \
                 in source before changing code. If the project has no graph, the tool says so; suggest \
                 the user run `graphify .` to build one.",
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
        Self::build_args(params).map(|_| ())
    }

    async fn execute(&self, params: Value, ctx: &ToolContext) -> Result<ToolResult, ToolError> {
        let (action, args) = Self::build_args(&params)?;
        let workdir = ctx.workdir().to_path_buf();
        let graph = graph_path(&workdir);
        if !graph.is_file() {
            return Err(ToolError::NotFound(format!(
                "No graphify graph at {}. Build one with `graphify .` (or `graphify update .` for code-only) in the project root.",
                graph.display()
            )));
        }

        let mut command = Command::new(&self.binary);
        command
            .args(&args)
            .arg("--graph")
            .arg(&graph)
            .current_dir(&workdir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .kill_on_drop(true);

        let child = command.spawn().map_err(|err| {
            ToolError::Execution(format!("Failed to start {}: {err}", self.binary.display()))
        })?;

        let output = tokio::select! {
            result = tokio::time::timeout(QUERY_TIMEOUT, child.wait_with_output()) => match result {
                Ok(Ok(output)) => output,
                Ok(Err(err)) => return Err(ToolError::Execution(format!("graphify failed: {err}"))),
                Err(_) => return Err(ToolError::Execution(format!(
                    "graphify {} timed out after {}s",
                    action.label(),
                    QUERY_TIMEOUT.as_secs()
                ))),
            },
            _ = ctx.cancel_token.cancelled() => {
                return Err(ToolError::Execution("graphify call cancelled".to_string()));
            }
        };

        let stdout = String::from_utf8_lossy(&output.stdout);
        let stderr = String::from_utf8_lossy(&output.stderr);
        if !output.status.success() {
            let detail = if stderr.trim().is_empty() {
                stdout.trim()
            } else {
                stderr.trim()
            };
            return Err(ToolError::Execution(format!(
                "graphify {} exited with {}: {}",
                action.label(),
                output.status,
                cap_output(detail)
            )));
        }

        let body = if stdout.trim().is_empty() {
            "(no results)".to_string()
        } else {
            cap_output(stdout.trim_end())
        };

        let subject = match action {
            Action::Path => format!(
                "{} -> {}",
                get_string_param(&params, "from").unwrap_or_default(),
                get_string_param(&params, "to").unwrap_or_default()
            ),
            Action::GodNodes => "hubs".to_string(),
            _ => get_string_param(&params, "query").unwrap_or_default(),
        };

        Ok(
            ToolResult::new(format!("graphify {}: {}", action.label(), subject), body)
                .with_metadata("action", Value::String(action.label().to_string()))
                .with_metadata("graph", Value::String(graph.to_string_lossy().to_string())),
        )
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

/// Tool ids whose successful execution changes files on disk.
pub fn is_file_mutating_tool(tool_id: &str) -> bool {
    matches!(tool_id, "write" | "write_files" | "edit" | "apply_patch")
}

#[derive(Default)]
struct UpdateState {
    running: bool,
    pending: bool,
}

lazy_static! {
    static ref UPDATE_STATES: Mutex<HashMap<PathBuf, UpdateState>> = Mutex::new(HashMap::new());
}

/// Debounced, coalesced background `graphify update .` for `workdir`.
///
/// No-op unless the project already has a graph and the CLI is installed, so
/// projects that never opted into graphify are untouched. Concurrent requests
/// while an update runs collapse into a single follow-up run.
pub fn schedule_graph_update(workdir: &Path) {
    if std::env::var_os("AI48CODE_GRAPHIFY_AUTO_UPDATE").is_some_and(|value| value == "0") {
        return;
    }
    if !graph_path(workdir).is_file() {
        return;
    }
    let Some(binary) = find_graphify_binary() else {
        return;
    };
    let Ok(handle) = tokio::runtime::Handle::try_current() else {
        return;
    };

    let workdir = workdir.to_path_buf();
    {
        let Ok(mut states) = UPDATE_STATES.lock() else {
            return;
        };
        let state = states.entry(workdir.clone()).or_default();
        if state.running {
            state.pending = true;
            return;
        }
        state.running = true;
        state.pending = false;
    }

    handle.spawn(async move {
        loop {
            tokio::time::sleep(UPDATE_DEBOUNCE).await;
            run_graph_update(&binary, &workdir).await;

            let Ok(mut states) = UPDATE_STATES.lock() else {
                return;
            };
            let state = states.entry(workdir.clone()).or_default();
            if state.pending {
                state.pending = false;
                continue;
            }
            state.running = false;
            return;
        }
    });
}

async fn run_graph_update(binary: &Path, workdir: &Path) {
    let mut command = Command::new(binary);
    command
        .args(["update", "."])
        .current_dir(workdir)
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
            "[graphify] graph updated workdir={} duration_ms={}",
            workdir.display(),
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

    fn args(params: Value) -> Vec<String> {
        GraphifyTool::build_args(&params).unwrap().1
    }

    #[test]
    fn builds_query_args_with_clamped_budget() {
        assert_eq!(
            args(json!({"action": "query", "query": "how are tools registered"})),
            vec!["query", "how are tools registered", "--budget", "2000"]
        );
        assert_eq!(
            args(json!({"action": "query", "query": "x", "budget": 999999})),
            vec!["query", "x", "--budget", "8000"]
        );
    }

    #[test]
    fn builds_path_affected_and_god_nodes_args() {
        assert_eq!(
            args(json!({"action": "path", "from": "App", "to": "ToolRegistry"})),
            vec!["path", "App", "ToolRegistry"]
        );
        assert_eq!(
            args(json!({"action": "affected", "query": "ToolRegistry", "depth": 9})),
            vec!["affected", "ToolRegistry", "--depth", "5"]
        );
        assert_eq!(
            args(json!({"action": "god-nodes", "top": 3})),
            vec!["god-nodes", "--top", "3"]
        );
    }

    #[test]
    fn rejects_missing_or_unknown_inputs() {
        let tool = GraphifyTool::new("graphify");
        assert!(tool.validate(&json!({})).is_err());
        assert!(tool.validate(&json!({"action": "drop"})).is_err());
        assert!(tool
            .validate(&json!({"action": "query", "query": "  "}))
            .is_err());
        assert!(tool
            .validate(&json!({"action": "path", "from": "A"}))
            .is_err());
        assert!(tool.validate(&json!({"action": "god_nodes"})).is_ok());
    }

    #[tokio::test]
    async fn reports_missing_graph() {
        let dir = tempfile::tempdir().unwrap();
        let tool = GraphifyTool::new("graphify");
        let ctx = ToolContext::from_cancel_token(
            "s",
            "m",
            "build",
            tokio_util::sync::CancellationToken::new(),
        )
        .with_workdir(dir.path());
        let err = tool
            .execute(json!({"action": "god_nodes"}), &ctx)
            .await
            .unwrap_err()
            .to_string();
        assert!(err.contains("graphify ."), "{err}");
    }

    #[test]
    fn caps_output_on_char_boundary() {
        let text = "é".repeat(OUTPUT_LIMIT_BYTES);
        let capped = cap_output(&text);
        assert!(capped.contains("truncated"));
        assert!(capped.len() < text.len());
    }

    #[test]
    fn mutating_tool_ids() {
        assert!(is_file_mutating_tool("apply_patch"));
        assert!(is_file_mutating_tool("write_files"));
        assert!(!is_file_mutating_tool("read"));
        assert!(!is_file_mutating_tool("graphify"));
    }
}
