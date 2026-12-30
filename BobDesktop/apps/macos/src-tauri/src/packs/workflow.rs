//! Canonical workflow IR and a durable, harness-independent executor.

use super::model::{compatibility, CompatibilityLevel, ComponentCompatibility};
use chrono::Utc;
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::fs;
use std::path::{Path, PathBuf};

pub const OPEN_WORKFLOW_DSL: &str = "1.0";
pub const VALIDATOR_VERSION: &str = "bob-work-ows-1.0.3-r1";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "kebab-case")]
pub enum WorkflowNodeKind {
    Skill,
    Agent,
    Team,
    Mcp,
    Http,
    Openapi,
    A2a,
    Shell,
    Script,
    Container,
    Subworkflow,
    Set,
    Sequence,
    Parallel,
    Condition,
    Switch,
    Loop,
    ForEach,
    TryCatch,
    Wait,
    Listen,
    Emit,
    Approval,
    HumanInput,
    Artifact,
    Raise,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowNode {
    pub id: String,
    pub kind: WorkflowNodeKind,
    pub config: Value,
    pub timeout_seconds: Option<u64>,
    pub max_attempts: u32,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowEdge {
    pub from: String,
    pub to: String,
    pub condition: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowGraph {
    pub id: String,
    pub pack_id: String,
    pub version: String,
    pub dsl_version: String,
    pub validator_version: String,
    pub input_schema: Option<Value>,
    pub output_schema: Option<Value>,
    pub nodes: Vec<WorkflowNode>,
    pub edges: Vec<WorkflowEdge>,
    pub triggers: Vec<Value>,
    pub compatibility: ComponentCompatibility,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum RunState {
    Pending,
    Running,
    Suspended,
    WaitingApproval,
    Completed,
    Failed,
    Cancelled,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepRun {
    pub node_id: String,
    pub attempt: u32,
    pub state: RunState,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub started_at: String,
    pub completed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct WorkflowRun {
    pub id: String,
    pub workflow_id: String,
    pub workflow_version: String,
    pub state: RunState,
    pub input: Value,
    pub context: Value,
    pub output: Option<Value>,
    pub error: Option<String>,
    pub next_node: usize,
    pub steps: Vec<StepRun>,
    pub created_at: String,
    pub updated_at: String,
}

pub trait WorkflowNodeExecutor {
    fn execute(&mut self, node: &WorkflowNode, context: &Value) -> Result<Value, String>;
}

pub struct RejectExternalNodes;
impl WorkflowNodeExecutor for RejectExternalNodes {
    fn execute(&mut self, node: &WorkflowNode, _: &Value) -> Result<Value, String> {
        Err(format!(
            "No executor configured for {:?} node `{}`",
            node.kind, node.id
        ))
    }
}

pub fn compile_open_workflow(pack_id: &str, raw: &str) -> Result<WorkflowGraph, Vec<String>> {
    let root: Value =
        serde_yaml::from_str(raw).map_err(|error| vec![format!("Invalid YAML/JSON: {error}")])?;
    let document = root
        .get("document")
        .and_then(Value::as_object)
        .ok_or_else(|| vec!["Missing document object".into()])?;
    let dsl = document
        .get("dsl")
        .and_then(Value::as_str)
        .ok_or_else(|| vec!["Missing document.dsl".into()])?;
    if !dsl.starts_with("1.") {
        return Err(vec![format!(
            "Unsupported Open Workflow DSL `{dsl}`; expected 1.x"
        )]);
    }
    let name = document
        .get("name")
        .and_then(Value::as_str)
        .ok_or_else(|| vec!["Missing document.name".into()])?;
    let version = document
        .get("version")
        .and_then(Value::as_str)
        .unwrap_or("0.0.0");
    let tasks = root
        .get("do")
        .and_then(Value::as_array)
        .ok_or_else(|| vec!["Missing do task list".into()])?;
    let mut nodes = Vec::new();
    let mut errors = Vec::new();
    for task in tasks {
        match compile_task(task) {
            Ok(node) => nodes.push(node),
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let edges = nodes
        .windows(2)
        .map(|pair| WorkflowEdge {
            from: pair[0].id.clone(),
            to: pair[1].id.clone(),
            condition: None,
        })
        .collect();
    let triggers = root.get("schedule").cloned().into_iter().collect();
    Ok(WorkflowGraph {
        id: format!("{pack_id}/{name}"),
        pack_id: pack_id.into(),
        version: version.into(),
        dsl_version: dsl.into(),
        validator_version: VALIDATOR_VERSION.into(),
        input_schema: root.get("input").cloned(),
        output_schema: root.get("output").cloned(),
        nodes,
        edges,
        triggers,
        compatibility: compatibility(
            CompatibilityLevel::Emulated,
            vec!["Compiled from Open Workflow 1.x into Bob Work IR".into()],
        ),
    })
}

fn compile_task(task: &Value) -> Result<WorkflowNode, String> {
    let object = task.as_object().ok_or("Each do item must be an object")?;
    if object.len() != 1 {
        return Err("Each do item must contain exactly one named task".into());
    }
    let (id, config) = object.iter().next().unwrap();
    let body = config
        .as_object()
        .ok_or_else(|| format!("Task `{id}` must be an object"))?;
    let (kind, payload) = classify(body)
        .ok_or_else(|| format!("Task `{id}` uses no supported Open Workflow directive"))?;
    let timeout_seconds = body.get("timeout").and_then(duration_seconds);
    let max_attempts = body
        .get("retry")
        .and_then(|v| v.get("limit"))
        .and_then(Value::as_u64)
        .unwrap_or(1)
        .clamp(1, 20) as u32;
    Ok(WorkflowNode {
        id: id.clone(),
        kind,
        config: payload,
        timeout_seconds,
        max_attempts,
    })
}

fn classify(body: &Map<String, Value>) -> Option<(WorkflowNodeKind, Value)> {
    for (key, kind) in [
        ("set", WorkflowNodeKind::Set),
        ("do", WorkflowNodeKind::Sequence),
        ("fork", WorkflowNodeKind::Parallel),
        ("switch", WorkflowNodeKind::Switch),
        ("if", WorkflowNodeKind::Condition),
        ("while", WorkflowNodeKind::Loop),
        ("for", WorkflowNodeKind::ForEach),
        ("try", WorkflowNodeKind::TryCatch),
        ("wait", WorkflowNodeKind::Wait),
        ("listen", WorkflowNodeKind::Listen),
        ("emit", WorkflowNodeKind::Emit),
        ("raise", WorkflowNodeKind::Raise),
    ] {
        if let Some(value) = body.get(key) {
            return Some((kind, value.clone()));
        }
    }
    if let Some(call) = body.get("call") {
        let name = call
            .as_str()
            .or_else(|| call.get("function").and_then(Value::as_str))
            .unwrap_or("");
        let kind = if name.starts_with("bobWork.agent") {
            WorkflowNodeKind::Agent
        } else if name.starts_with("bobWork.team") {
            WorkflowNodeKind::Team
        } else if name.starts_with("bobWork.skill") {
            WorkflowNodeKind::Skill
        } else if name.starts_with("mcp") {
            WorkflowNodeKind::Mcp
        } else if name.starts_with("http") {
            WorkflowNodeKind::Http
        } else if name.starts_with("openapi") {
            WorkflowNodeKind::Openapi
        } else if name.starts_with("a2a") {
            WorkflowNodeKind::A2a
        } else if name.starts_with("bobWork.workflow") {
            WorkflowNodeKind::Subworkflow
        } else {
            return None;
        };
        return Some((kind, Value::Object(body.clone())));
    }
    if let Some(run) = body.get("run") {
        let kind = if run.get("container").is_some() {
            WorkflowNodeKind::Container
        } else if run.get("script").is_some() {
            WorkflowNodeKind::Script
        } else {
            WorkflowNodeKind::Shell
        };
        return Some((kind, Value::Object(body.clone())));
    }
    if body.get("approval").is_some() {
        return Some((WorkflowNodeKind::Approval, Value::Object(body.clone())));
    }
    if body.get("human-input").is_some() {
        return Some((WorkflowNodeKind::HumanInput, Value::Object(body.clone())));
    }
    None
}

pub struct WorkflowEngine {
    runs_dir: PathBuf,
}
impl WorkflowEngine {
    pub fn new(home: &Path) -> Self {
        Self {
            runs_dir: home.join("workflow-runs"),
        }
    }
    pub fn start(
        &self,
        graph: &WorkflowGraph,
        input: Value,
        executor: &mut dyn WorkflowNodeExecutor,
    ) -> Result<WorkflowRun, String> {
        let now = Utc::now().to_rfc3339();
        let mut run = WorkflowRun {
            id: uuid::Uuid::new_v4().to_string(),
            workflow_id: graph.id.clone(),
            workflow_version: graph.version.clone(),
            state: RunState::Pending,
            input: input.clone(),
            context: json!({"input":input}),
            output: None,
            error: None,
            next_node: 0,
            steps: vec![],
            created_at: now.clone(),
            updated_at: now,
        };
        self.persist_graph(&run.id, graph)?;
        self.persist(&run)?;
        self.continue_run(graph, &mut run, executor)?;
        Ok(run)
    }
    pub fn validate_executable(
        graph: &WorkflowGraph,
        supported_external: &[WorkflowNodeKind],
    ) -> Result<(), Vec<String>> {
        let builtins = [
            WorkflowNodeKind::Set,
            WorkflowNodeKind::Sequence,
            WorkflowNodeKind::Parallel,
            WorkflowNodeKind::Condition,
            WorkflowNodeKind::Switch,
            WorkflowNodeKind::Loop,
            WorkflowNodeKind::ForEach,
            WorkflowNodeKind::TryCatch,
            WorkflowNodeKind::Wait,
            WorkflowNodeKind::Approval,
            WorkflowNodeKind::HumanInput,
            WorkflowNodeKind::Raise,
        ];
        let errors: Vec<String> = graph
            .nodes
            .iter()
            .filter(|node| {
                !builtins.contains(&node.kind) && !supported_external.contains(&node.kind)
            })
            .map(|node| {
                format!(
                    "Node `{}` uses unsupported executor {:?}",
                    node.id, node.kind
                )
            })
            .collect();
        if errors.is_empty() {
            Ok(())
        } else {
            Err(errors)
        }
    }
    pub fn resume(
        &self,
        graph: &WorkflowGraph,
        id: &str,
        executor: &mut dyn WorkflowNodeExecutor,
    ) -> Result<WorkflowRun, String> {
        let mut run = self.load(id)?;
        if !matches!(
            run.state,
            RunState::Suspended | RunState::WaitingApproval | RunState::Failed
        ) {
            return Err(format!("Run `{id}` cannot resume from {:?}", run.state));
        }
        if matches!(run.state, RunState::Suspended | RunState::WaitingApproval) {
            run.next_node = run.next_node.saturating_add(1);
        }
        run.state = RunState::Pending;
        run.error = None;
        self.continue_run(graph, &mut run, executor)?;
        Ok(run)
    }
    pub fn cancel(&self, id: &str) -> Result<WorkflowRun, String> {
        let mut run = self.load(id)?;
        run.state = RunState::Cancelled;
        run.updated_at = Utc::now().to_rfc3339();
        self.persist(&run)?;
        Ok(run)
    }
    pub fn suspend(&self, id: &str) -> Result<WorkflowRun, String> {
        let mut run = self.load(id)?;
        if matches!(run.state, RunState::Completed | RunState::Cancelled) {
            return Err(format!(
                "Run `{id}` cannot be suspended from {:?}",
                run.state
            ));
        }
        run.state = RunState::Suspended;
        run.updated_at = Utc::now().to_rfc3339();
        self.persist(&run)?;
        Ok(run)
    }
    pub fn load(&self, id: &str) -> Result<WorkflowRun, String> {
        serde_json::from_str(
            &fs::read_to_string(self.runs_dir.join(format!("{id}.json")))
                .map_err(|_| format!("Workflow run not found: {id}"))?,
        )
        .map_err(|e| e.to_string())
    }
    pub fn load_graph(&self, id: &str) -> Result<WorkflowGraph, String> {
        serde_json::from_str(
            &fs::read_to_string(self.runs_dir.join(format!("{id}.graph.json")))
                .map_err(|_| format!("Workflow graph not found for run: {id}"))?,
        )
        .map_err(|e| e.to_string())
    }
    fn continue_run(
        &self,
        graph: &WorkflowGraph,
        run: &mut WorkflowRun,
        executor: &mut dyn WorkflowNodeExecutor,
    ) -> Result<(), String> {
        run.state = RunState::Running;
        self.persist(run)?;
        while run.next_node < graph.nodes.len() {
            if run.state == RunState::Cancelled {
                break;
            }
            let node = &graph.nodes[run.next_node];
            let started = Utc::now().to_rfc3339();
            let mut last_error = None;
            let mut result = None;
            for attempt in 1..=node.max_attempts {
                match self.execute_node(node, &mut run.context, executor) {
                    Ok(value) => {
                        result = Some(value.clone());
                        run.steps.push(StepRun {
                            node_id: node.id.clone(),
                            attempt,
                            state: RunState::Completed,
                            output: Some(value),
                            error: None,
                            started_at: started.clone(),
                            completed_at: Some(Utc::now().to_rfc3339()),
                        });
                        break;
                    }
                    Err(error) => {
                        if error.starts_with("WAIT:") || error == "APPROVAL_REQUIRED" {
                            run.state = if error == "APPROVAL_REQUIRED" {
                                RunState::WaitingApproval
                            } else {
                                RunState::Suspended
                            };
                            run.steps.push(StepRun {
                                node_id: node.id.clone(),
                                attempt,
                                state: run.state.clone(),
                                output: None,
                                error: None,
                                started_at: started.clone(),
                                completed_at: None,
                            });
                            break;
                        }
                        last_error = Some(error.clone());
                        run.steps.push(StepRun {
                            node_id: node.id.clone(),
                            attempt,
                            state: RunState::Failed,
                            output: None,
                            error: Some(error),
                            started_at: started.clone(),
                            completed_at: Some(Utc::now().to_rfc3339()),
                        });
                    }
                }
            }
            if matches!(run.state, RunState::Suspended | RunState::WaitingApproval) {
                self.persist(run)?;
                return Ok(());
            }
            if let Some(error) = last_error.filter(|_| result.is_none()) {
                run.state = RunState::Failed;
                run.error = Some(error);
                self.persist(run)?;
                return Ok(());
            }
            if let Some(value) = result {
                ensure_object(&mut run.context).insert(node.id.clone(), value);
            }
            run.next_node += 1;
            run.updated_at = Utc::now().to_rfc3339();
            self.persist(run)?;
        }
        if run.state != RunState::Cancelled {
            run.state = RunState::Completed;
            run.output = Some(run.context.clone());
            run.updated_at = Utc::now().to_rfc3339();
            self.persist(run)?
        }
        Ok(())
    }
    fn execute_node(
        &self,
        node: &WorkflowNode,
        context: &mut Value,
        executor: &mut dyn WorkflowNodeExecutor,
    ) -> Result<Value, String> {
        match node.kind {
            WorkflowNodeKind::Set => {
                let values = node.config.as_object().ok_or("set must be an object")?;
                for (k, v) in values {
                    let resolved = resolve(v, context);
                    ensure_object(context).insert(k.clone(), resolved);
                }
                Ok(Value::Object(values.clone()))
            }
            WorkflowNodeKind::Sequence => self.execute_inline(
                node.config.as_array().ok_or("do must be an array")?,
                context,
                executor,
            ),
            WorkflowNodeKind::Parallel => {
                let branches = node
                    .config
                    .get("branches")
                    .and_then(Value::as_array)
                    .or_else(|| node.config.as_array())
                    .ok_or("fork needs branches")?;
                let mut outputs = vec![];
                for branch in branches {
                    let tasks = branch
                        .get("do")
                        .and_then(Value::as_array)
                        .or_else(|| branch.as_array())
                        .ok_or("fork branch needs do")?;
                    let mut isolated = context.clone();
                    outputs.push(self.execute_inline(tasks, &mut isolated, executor)?);
                }
                Ok(Value::Array(outputs))
            }
            WorkflowNodeKind::Switch => {
                for case in node.config.as_array().ok_or("switch must be an array")? {
                    let obj = case.as_object().ok_or("switch case must be an object")?;
                    for (condition, tasks) in obj {
                        if condition == "default" || evaluate(condition, context) {
                            let list = tasks
                                .get("do")
                                .and_then(Value::as_array)
                                .or_else(|| tasks.as_array())
                                .ok_or("switch case needs do")?;
                            return self.execute_inline(list, context, executor);
                        }
                    }
                }
                Ok(Value::Null)
            }
            WorkflowNodeKind::Condition => {
                let object = node.config.as_object().ok_or("if must be an object")?;
                let expression = object
                    .get("condition")
                    .or_else(|| object.get("when"))
                    .and_then(Value::as_str)
                    .ok_or("if needs condition")?;
                let branch = if evaluate(expression, context) {
                    "then"
                } else {
                    "else"
                };
                let Some(tasks) = object.get(branch).and_then(Value::as_array) else {
                    return Ok(Value::Null);
                };
                self.execute_inline(tasks, context, executor)
            }
            WorkflowNodeKind::Loop => {
                let object = node.config.as_object().ok_or("while must be an object")?;
                let expression = object
                    .get("condition")
                    .or_else(|| object.get("while"))
                    .and_then(Value::as_str)
                    .ok_or("while needs condition")?;
                let tasks = object
                    .get("do")
                    .and_then(Value::as_array)
                    .ok_or("while needs do")?;
                let limit = object
                    .get("limit")
                    .and_then(Value::as_u64)
                    .unwrap_or(100)
                    .clamp(1, 1000);
                let mut outputs = Vec::new();
                while evaluate(expression, context) {
                    if outputs.len() as u64 >= limit {
                        return Err(format!("loop exceeded its limit of {limit} iterations"));
                    }
                    outputs.push(self.execute_inline(tasks, context, executor)?);
                }
                Ok(Value::Array(outputs))
            }
            WorkflowNodeKind::ForEach => {
                let object = node.config.as_object().ok_or("for must be an object")?;
                let source = object
                    .get("in")
                    .map(|v| resolve(v, context))
                    .unwrap_or(Value::Array(vec![]));
                let tasks = object
                    .get("do")
                    .and_then(Value::as_array)
                    .ok_or("for needs do")?;
                let mut outputs = vec![];
                for item in source.as_array().ok_or("for input must be an array")? {
                    ensure_object(context).insert("item".into(), item.clone());
                    outputs.push(self.execute_inline(tasks, context, executor)?)
                }
                Ok(Value::Array(outputs))
            }
            WorkflowNodeKind::TryCatch => {
                let object = node.config.as_object().ok_or("try must be an object")?;
                let tasks = object
                    .get("do")
                    .and_then(Value::as_array)
                    .ok_or("try needs do")?;
                match self.execute_inline(tasks, context, executor) {
                    Ok(v) => Ok(v),
                    Err(error) => {
                        ensure_object(context).insert("error".into(), Value::String(error));
                        let catch = object
                            .get("catch")
                            .and_then(|v| v.get("do"))
                            .and_then(Value::as_array)
                            .ok_or("try failed without catch.do")?;
                        self.execute_inline(catch, context, executor)
                    }
                }
            }
            WorkflowNodeKind::Wait => {
                let seconds = duration_seconds(&node.config).unwrap_or(0);
                if seconds > 0 {
                    run_suspend_marker(context, "wait");
                    return Err(format!("WAIT:{seconds}"));
                }
                Ok(json!({"waitedSeconds":0}))
            }
            WorkflowNodeKind::Approval | WorkflowNodeKind::HumanInput => {
                Err("APPROVAL_REQUIRED".into())
            }
            WorkflowNodeKind::Raise => Err(node
                .config
                .as_str()
                .unwrap_or("Workflow raised an error")
                .into()),
            _ => executor.execute(node, context),
        }
    }
    fn execute_inline(
        &self,
        tasks: &[Value],
        context: &mut Value,
        executor: &mut dyn WorkflowNodeExecutor,
    ) -> Result<Value, String> {
        let mut out = Value::Null;
        for task in tasks {
            let node = compile_task(task)?;
            out = self.execute_node(&node, context, executor)?;
            ensure_object(context).insert(node.id, out.clone());
        }
        Ok(out)
    }
    fn persist(&self, run: &WorkflowRun) -> Result<(), String> {
        fs::create_dir_all(&self.runs_dir).map_err(|e| e.to_string())?;
        let path = self.runs_dir.join(format!("{}.json", run.id));
        let tmp = path.with_extension("json.tmp");
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(run).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        fs::rename(tmp, path).map_err(|e| e.to_string())
    }
    fn persist_graph(&self, id: &str, graph: &WorkflowGraph) -> Result<(), String> {
        fs::create_dir_all(&self.runs_dir).map_err(|e| e.to_string())?;
        let path = self.runs_dir.join(format!("{id}.graph.json"));
        let tmp = path.with_extension("json.tmp");
        fs::write(
            &tmp,
            serde_json::to_vec_pretty(graph).map_err(|e| e.to_string())?,
        )
        .map_err(|e| e.to_string())?;
        fs::rename(tmp, path).map_err(|e| e.to_string())
    }
}

fn ensure_object(value: &mut Value) -> &mut Map<String, Value> {
    if !value.is_object() {
        *value = json!({})
    }
    value.as_object_mut().unwrap()
}
fn resolve(value: &Value, context: &Value) -> Value {
    if let Some(raw) = value.as_str() {
        if let Some(path) = raw.strip_prefix("${ .").and_then(|v| v.strip_suffix(" }")) {
            return context
                .pointer(&format!("/{}", path.replace('.', "/")))
                .cloned()
                .unwrap_or(Value::Null);
        }
    }
    value.clone()
}
fn evaluate(expression: &str, context: &Value) -> bool {
    let e = expression
        .trim()
        .trim_start_matches("${")
        .trim_end_matches('}')
        .trim();
    if let Some(path) = e.strip_prefix('.') {
        return context
            .pointer(&format!("/{}", path.replace('.', "/")))
            .map(|v| v.as_bool().unwrap_or(!v.is_null()))
            .unwrap_or(false);
    }
    false
}
fn duration_seconds(value: &Value) -> Option<u64> {
    value
        .as_u64()
        .or_else(|| {
            value
                .as_str()
                .and_then(|s| s.strip_suffix('s'))
                .and_then(|s| s.parse().ok())
        })
        .or_else(|| value.get("seconds").and_then(Value::as_u64))
}
fn run_suspend_marker(context: &mut Value, reason: &str) {
    ensure_object(context).insert("suspendReason".into(), Value::String(reason.into()));
}

#[cfg(test)]
mod tests {
    use super::*;
    fn graph(raw: &str) -> WorkflowGraph {
        compile_open_workflow("test", raw).unwrap()
    }
    #[test]
    fn compiles_and_runs_sequence() {
        let g=graph("document: {dsl: '1.0.3', name: demo, version: '1'}\ndo:\n - first: {set: {answer: 42}}\n - second: {set: {copy: '${ .answer }'}}");
        let h = tempfile::tempdir().unwrap();
        let run = WorkflowEngine::new(h.path())
            .start(&g, json!({}), &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(run.state, RunState::Completed);
        assert_eq!(run.context["copy"], 42);
        assert_eq!(run.steps.len(), 2)
    }
    #[test]
    fn retries_and_fails_raise() {
        let g=graph("document: {dsl: '1.0.3', name: demo, version: '1'}\ndo:\n - stop: {raise: boom, retry: {limit: 2}}");
        let h = tempfile::tempdir().unwrap();
        let run = WorkflowEngine::new(h.path())
            .start(&g, json!({}), &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(run.state, RunState::Failed);
        assert_eq!(run.steps.len(), 2)
    }
    #[test]
    fn rejects_unknown_before_run() {
        let errors = compile_open_workflow(
            "test",
            "document: {dsl: '1.0.3', name: demo}\ndo:\n - bad: {teleport: true}",
        )
        .unwrap_err();
        assert!(errors[0].contains("supported"))
    }
    #[test]
    fn runs_parallel_switch_for_and_try_catch() {
        let raw = r#"
document: {dsl: '1.0.3', name: controls, version: '1'}
do:
  - choose:
      switch:
        - ".input.enabled":
            do:
              - selected: {set: {choice: yes}}
        - default:
            do:
              - selected: {set: {choice: no}}
  - branches:
      fork:
        branches:
          - do: [{left: {set: {branch: left}}}]
          - do: [{right: {set: {branch: right}}}]
  - items:
      for:
        in: [1, 2, 3]
        do: [{seen: {set: {last: '${ .item }'}}}]
  - guarded:
      try:
        do: [{fail: {raise: boom}}]
        catch:
          do: [{recovered: {set: {ok: true}}}]
"#;
        let graph = graph(raw);
        let home = tempfile::tempdir().unwrap();
        let run = WorkflowEngine::new(home.path())
            .start(&graph, json!({"enabled":true}), &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(run.state, RunState::Completed);
        assert_eq!(run.context["choice"], "yes");
        assert_eq!(run.context["last"], 3);
        assert_eq!(run.context["ok"], true);
    }
    #[test]
    fn wait_is_durable_and_resume_skips_wait() {
        let g = graph("document: {dsl: '1.0.3', name: wait, version: '1'}\ndo:\n - pause: {wait: 2s}\n - after: {set: {done: true}}");
        let home = tempfile::tempdir().unwrap();
        let engine = WorkflowEngine::new(home.path());
        let first = engine
            .start(&g, json!({}), &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(first.state, RunState::Suspended);
        let resumed = engine
            .resume(&g, &first.id, &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(resumed.state, RunState::Completed);
        assert_eq!(resumed.context["done"], true);
        assert_eq!(engine.load(&first.id).unwrap().state, RunState::Completed);
    }
    #[test]
    fn approval_run_can_be_cancelled() {
        let g = graph("document: {dsl: '1.0.3', name: approval, version: '1'}\ndo:\n - gate: {approval: {message: ok}}\n - after: {set: {done: true}}");
        let home = tempfile::tempdir().unwrap();
        let engine = WorkflowEngine::new(home.path());
        let first = engine
            .start(&g, json!({}), &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(first.state, RunState::WaitingApproval);
        assert_eq!(engine.cancel(&first.id).unwrap().state, RunState::Cancelled);
    }

    #[test]
    fn condition_selects_only_the_matching_branch() {
        let g = graph(
            r#"
document: {dsl: '1.0.3', name: condition, version: '1'}
do:
  - gate:
      if:
        condition: "${ .input.enabled }"
        then: [{accepted: {set: {result: accepted}}}]
        else: [{rejected: {set: {result: rejected}}}]
"#,
        );
        let home = tempfile::tempdir().unwrap();
        let run = WorkflowEngine::new(home.path())
            .start(&g, json!({"enabled": false}), &mut RejectExternalNodes)
            .unwrap();
        assert_eq!(run.context["result"], "rejected");
    }

    #[test]
    fn executable_preflight_rejects_missing_external_executor() {
        let g = graph("document: {dsl: '1.0.3', name: call, version: '1'}\ndo:\n - remote: {call: http, with: {endpoint: 'https://example.invalid'}}");
        let errors =
            WorkflowEngine::validate_executable(&g, &[WorkflowNodeKind::Agent]).unwrap_err();
        assert!(errors[0].contains("remote"));
        assert!(WorkflowEngine::validate_executable(&g, &[WorkflowNodeKind::Http]).is_ok());
    }
}
