//! Strict MCP JSON-RPC 2.0 stdio server (`modelrelay mcp [--role architect|coordinator|developer]`).
//! Zero non-JSON stdout; diagnostics to stderr only. Runs isolated from the hardware daemon.
use crate::{
    capacity,
    contract::{Approval, Plan, Receipt, Submission},
    engine::{self, ActivateOpts, AgentError, AgentResult, CloseAction, Context, ToolOutput},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    collections::BTreeMap,
    io::{self, BufRead, BufReader, Write},
    path::PathBuf,
};

const PROTOCOL_VERSION: &str = "2024-11-05";
const MAX_MESSAGE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RoleScope {
    Architect,
    Coordinator,
    Developer,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Framing {
    Newline,
    ContentLength,
}

#[derive(Deserialize)]
struct IncomingRpcRequest {
    jsonrpc: Option<String>,
    id: Option<Value>,
    method: Option<String>,
    params: Option<Value>,
}

#[derive(Deserialize)]
struct InitializeParams {
    #[serde(default)]
    roots: Vec<McpRoot>,
}

#[derive(Deserialize)]
struct McpRoot {
    uri: Option<String>,
}

#[derive(Deserialize)]
struct ToolCallParams {
    name: Option<String>,
    arguments: Option<Value>,
}

#[derive(Serialize)]
struct JsonRpcOk<T: Serialize> {
    jsonrpc: &'static str,
    id: Value,
    result: T,
}

#[derive(Serialize)]
struct JsonRpcError<'a> {
    jsonrpc: &'static str,
    id: Value,
    error: JsonRpcErrorBody<'a>,
}

#[derive(Serialize)]
struct JsonRpcErrorBody<'a> {
    code: i64,
    message: &'a str,
}

#[derive(Serialize)]
struct EmptyObject {}

#[derive(Serialize)]
struct ServerCapabilities {
    tools: EmptyObject,
}

#[derive(Serialize)]
struct ServerInfo {
    name: &'static str,
    version: &'static str,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InitializeResult {
    protocol_version: &'static str,
    capabilities: ServerCapabilities,
    server_info: ServerInfo,
}

#[derive(Serialize)]
struct ToolsListResult {
    tools: Vec<ToolDefinition>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolDefinition {
    name: &'static str,
    description: &'static str,
    input_schema: ObjectSchema,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ObjectSchema {
    #[serde(rename = "type")]
    kind: &'static str,
    additional_properties: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    required: Option<&'static [&'static str]>,
    properties: BTreeMap<&'static str, PropertySchema>,
}

#[derive(Serialize)]
struct SimpleType {
    #[serde(rename = "type")]
    kind: &'static str,
}

#[derive(Serialize)]
#[serde(untagged)]
enum SchemaEnum {
    Str(&'static [&'static str]),
    Int(&'static [i64]),
}

#[derive(Serialize)]
#[serde(untagged)]
enum AdditionalProps {
    Bool(bool),
    Type(SimpleType),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct PropertySchema {
    #[serde(rename = "type")]
    kind: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    description: Option<&'static str>,
    #[serde(rename = "enum", skip_serializing_if = "Option::is_none")]
    allowed: Option<SchemaEnum>,
    #[serde(skip_serializing_if = "Option::is_none")]
    additional_properties: Option<AdditionalProps>,
    #[serde(skip_serializing_if = "Option::is_none")]
    required: Option<&'static [&'static str]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    properties: Option<BTreeMap<&'static str, PropertySchema>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    items: Option<Box<PropertySchema>>,
}

impl PropertySchema {
    fn of(kind: &'static str) -> Self {
        Self {
            kind,
            description: None,
            allowed: None,
            additional_properties: None,
            required: None,
            properties: None,
            items: None,
        }
    }
    fn desc(mut self, d: &'static str) -> Self {
        self.description = Some(d);
        self
    }
    fn str_enum(mut self, values: &'static [&'static str]) -> Self {
        self.allowed = Some(SchemaEnum::Str(values));
        self
    }
    fn int_enum(mut self, values: &'static [i64]) -> Self {
        self.allowed = Some(SchemaEnum::Int(values));
        self
    }
    fn map_of(value_kind: &'static str) -> Self {
        Self {
            kind: "object",
            description: None,
            allowed: None,
            additional_properties: Some(AdditionalProps::Type(SimpleType { kind: value_kind })),
            required: None,
            properties: None,
            items: None,
        }
    }
    fn array_of(item_kind: &'static str) -> Self {
        Self::array_of_schema(Self::of(item_kind))
    }
    fn array_of_schema(item: PropertySchema) -> Self {
        Self {
            kind: "array",
            description: None,
            allowed: None,
            additional_properties: None,
            required: None,
            properties: None,
            items: Some(Box::new(item)),
        }
    }
    fn strict_object(
        required: &'static [&'static str],
        properties: BTreeMap<&'static str, PropertySchema>,
    ) -> Self {
        Self {
            kind: "object",
            description: None,
            allowed: None,
            additional_properties: Some(AdditionalProps::Bool(false)),
            required: Some(required),
            properties: Some(properties),
            items: None,
        }
    }
}

#[derive(Serialize)]
struct TextContent {
    #[serde(rename = "type")]
    kind: &'static str,
    text: String,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct ToolCallResult<T: Serialize> {
    content: [TextContent; 1],
    structured_content: T,
    is_error: bool,
}

pub struct Server {
    role: Option<RoleScope>,
    relay_url: String,
    roots: Vec<PathBuf>,
}

impl Server {
    pub fn new(role: Option<RoleScope>, relay_url: Option<String>) -> Self {
        Self {
            role,
            relay_url: relay_url.unwrap_or_else(|| capacity::DEFAULT_RELAY_URL.to_owned()),
            roots: Vec::new(),
        }
    }

    pub fn serve_stdio(&mut self) -> io::Result<()> {
        let stdin = io::stdin();
        let stdout = io::stdout();
        let mut reader = BufReader::new(stdin.lock());
        let mut writer = stdout.lock();
        self.serve_streams(&mut reader, &mut writer)
    }

    pub fn serve_streams(
        &mut self,
        reader: &mut impl BufRead,
        writer: &mut impl Write,
    ) -> io::Result<()> {
        loop {
            let Some((framing, payload)) = read_message(reader)? else {
                return Ok(());
            };
            if let Some(reply) = self.handle_bytes(&payload) {
                write_message(writer, framing, &reply)?;
            }
        }
    }

    fn handle_bytes(&mut self, bytes: &[u8]) -> Option<Vec<u8>> {
        let raw: Value = match serde_json::from_slice(bytes) {
            Ok(v) => v,
            Err(_) => {
                return Some(encode_rpc_error(Value::Null, -32700, "parse error"));
            }
        };
        if !raw.is_object() {
            return Some(encode_rpc_error(Value::Null, -32600, "invalid request"));
        }
        let req: IncomingRpcRequest = match serde_json::from_value(raw) {
            Ok(r) => r,
            Err(_) => return Some(encode_rpc_error(Value::Null, -32600, "invalid request")),
        };
        if req.jsonrpc.as_deref() != Some("2.0") {
            let id = req.id.unwrap_or(Value::Null);
            return Some(encode_rpc_error(id, -32600, "jsonrpc must be '2.0'"));
        }
        let Some(method) = req.method.as_deref() else {
            let id = req.id.unwrap_or(Value::Null);
            return Some(encode_rpc_error(id, -32600, "missing method"));
        };
        let params = req.params.unwrap_or(Value::Null);

        // Notifications carry no `id` and expect no reply.
        if req.id.is_none() || method.starts_with("notifications/") {
            if method == "notifications/roots/list_changed" {
                self.roots.clear();
            }
            return None;
        }
        let id = req.id.unwrap();
        let response = match method {
            "initialize" => {
                self.capture_roots(params);
                encode_rpc_ok(
                    id,
                    InitializeResult {
                        protocol_version: PROTOCOL_VERSION,
                        capabilities: ServerCapabilities {
                            tools: EmptyObject {},
                        },
                        server_info: ServerInfo {
                            name: "modelrelay",
                            version: env!("CARGO_PKG_VERSION"),
                        },
                    },
                )
            }
            "ping" => encode_rpc_ok(id, EmptyObject {}),
            "tools/list" => encode_rpc_ok(
                id,
                ToolsListResult {
                    tools: tool_definitions(self.role),
                },
            ),
            "tools/call" => self.handle_tool_call(id, params),
            _ => encode_rpc_error(id, -32601, "method not found"),
        };
        Some(response)
    }

    fn capture_roots(&mut self, params: Value) {
        if let Ok(init) = serde_json::from_value::<InitializeParams>(params) {
            let parsed: Vec<PathBuf> = init
                .roots
                .into_iter()
                .filter_map(|item| item.uri)
                .filter_map(|uri| parse_file_uri(&uri))
                .collect();
            if !parsed.is_empty() {
                self.roots = parsed;
            }
        }
    }

    fn resolve_project(&self, explicit: Option<&str>) -> AgentResult<PathBuf> {
        if let Some(raw) = explicit {
            if raw.trim().is_empty() {
                return Err(AgentError::detail(
                    "project_root",
                    "project path must not be empty",
                ));
            }
            return Ok(PathBuf::from(raw));
        }
        match self.roots.as_slice() {
            [single] => Ok(single.clone()),
            [] => std::env::current_dir().map_err(|_| "project_root".into()),
            _ => Err(AgentError::with_hint(
                "project_root",
                "multiple MCP workspace roots configured; pass explicit project path",
                "set the 'project' parameter to the target Git repository root",
            )),
        }
    }

    fn handle_tool_call(&self, id: Value, params: Value) -> Vec<u8> {
        let Ok(call) = serde_json::from_value::<ToolCallParams>(params) else {
            return encode_rpc_error(id, -32602, "invalid tool call parameters");
        };
        let Some(name) = call.name.as_deref() else {
            return encode_rpc_error(id, -32602, "missing tool name");
        };
        let args = call
            .arguments
            .unwrap_or_else(|| Value::Object(serde_json::Map::new()));
        if !args.is_object() {
            return encode_tool_error(
                id,
                AgentError::detail("schema", "tool arguments must be a JSON object"),
            );
        }
        if !tool_allowed(self.role, name) {
            return encode_tool_error(
                id,
                AgentError::detail("role_denied", "tool is not permitted for the active role"),
            );
        }
        match self.dispatch_tool(name, args) {
            Ok(out) => {
                let ok = out.is_ok();
                encode_tool_result(id, out, !ok)
            }
            Err(err) => encode_tool_error(id, err),
        }
    }

    fn dispatch_tool(&self, name: &str, args: Value) -> AgentResult<ToolOutput> {
        match name {
            "mr_status" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    batch: Option<String>,
                    relay_url: Option<String>,
                }
                let a: Args = parse_tool_args(args, "mr_status")?;
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(a.relay_url.unwrap_or_else(|| self.relay_url.clone())),
                );
                engine::status(&ctx, a.batch.as_deref()).map(ToolOutput::Status)
            }
            "mr_plan" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    plan: Value,
                    #[serde(default)]
                    validate_only: bool,
                }
                let a: Args = parse_tool_args(args, "mr_plan")?;
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(self.relay_url.clone()),
                );
                let raw = serde_json::to_vec(&a.plan).map_err(|_| "schema")?;
                let plan: Plan = serde_json::from_slice(&raw)
                    .map_err(|e| engine::diagnose_json_schema(&raw, &e, "plan"))?;
                engine::plan(&ctx, plan, a.validate_only).map(ToolOutput::Plan)
            }
            "mr_activate_wave" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    batch: String,
                    max_slots: Option<usize>,
                    permit_dir: Option<String>,
                    skill_hash: Option<String>,
                    relay_url: Option<String>,
                }
                let a: Args = parse_tool_args(args, "mr_activate_wave")?;
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(a.relay_url.unwrap_or_else(|| self.relay_url.clone())),
                );
                let permit_dir = a.permit_dir.map(PathBuf::from);
                engine::activate_wave(
                    &ctx,
                    &a.batch,
                    ActivateOpts {
                        slots: a.max_slots,
                        permit_dir: permit_dir.as_deref(),
                        skill_hash: a.skill_hash.as_deref(),
                    },
                )
                .map(|r| ToolOutput::Wave(Box::new(r)))
            }
            "mr_submit" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    #[serde(default = "default_submit_action")]
                    action: String,
                    assignment: String,
                    outcome: Option<String>,
                    #[serde(default)]
                    checks: BTreeMap<String, i32>,
                    #[serde(default)]
                    deliverables: BTreeMap<String, String>,
                    #[serde(default)]
                    predicates: BTreeMap<String, String>,
                    #[serde(default)]
                    unchanged: BTreeMap<String, String>,
                    milestone: Option<String>,
                }
                fn default_submit_action() -> String {
                    "submit".into()
                }
                let a: Args = parse_tool_args(args, "mr_submit")?;
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(self.relay_url.clone()),
                );
                match a.action.as_str() {
                    "task" | "resume" => engine::task_or_resume(&ctx, &a.assignment)
                        .map(|r| ToolOutput::TaskInfo(Box::new(r))),
                    "progress" => {
                        let ms = a.milestone.ok_or_else(|| {
                            AgentError::detail("schema", "milestone is required for progress")
                        })?;
                        engine::progress(&ctx, &a.assignment, &ms)
                            .map(|r| ToolOutput::Progress(Box::new(r)))
                    }
                    "submit" => {
                        let outcome = a.outcome.ok_or_else(|| {
                            AgentError::detail("schema", "outcome is required for submit")
                        })?;
                        let sub = Submission {
                            assignment: a.assignment.clone(),
                            outcome,
                            checks: a.checks,
                            delivered: a.deliverables,
                            predicates: a.predicates,
                            unchanged: a.unchanged,
                        };
                        engine::submit(&ctx, &a.assignment, sub).map(ToolOutput::Submit)
                    }
                    _ => Err(AgentError::detail(
                        "schema",
                        "action must be one of: submit, task, resume, progress",
                    )),
                }
            }
            "mr_settle" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    assignment: String,
                    permit: Option<String>,
                    permit_file: Option<String>,
                    native_id: String,
                    child_id: String,
                    skill_hash: String,
                    route: Option<String>,
                    events: Option<Vec<String>>,
                    #[serde(default = "default_true")]
                    settled: bool,
                    #[serde(default)]
                    pending: u32,
                    #[serde(default)]
                    next: bool,
                }
                fn default_true() -> bool {
                    true
                }
                let a: Args = parse_tool_args(args, "mr_settle")?;
                if a.permit.is_some() && a.permit_file.is_some() {
                    return Err(AgentError::hint(
                        "usage",
                        "pass either permit or permit_file, not both",
                    ));
                }
                if a.permit.is_none() && a.permit_file.is_none() {
                    return Err(AgentError::from("dispatcher_required"));
                }
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(self.relay_url.clone()),
                );
                let receipt = Receipt {
                    assignment: a.assignment.clone(),
                    native_id: a.native_id,
                    child_id: a.child_id,
                    settled: a.settled,
                    pending: a.pending,
                    permit: a.permit.unwrap_or_default(),
                    route: a.route.unwrap_or_else(|| "modelrelay/developer".to_owned()),
                    hash: a.skill_hash,
                    events: a.events.unwrap_or_else(|| {
                        ["HASH", "READY", "WORK", "DONE"]
                            .into_iter()
                            .map(str::to_owned)
                            .collect()
                    }),
                };
                engine::settle(
                    &ctx,
                    &a.assignment,
                    receipt,
                    a.permit_file.as_deref(),
                    a.next,
                )
                .map(|r| ToolOutput::Settle(Box::new(r)))
            }
            "mr_review" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    batch: Option<String>,
                    assignment: Option<String>,
                    diff_assignment: Option<String>,
                    diff_filter: Option<String>,
                    #[serde(default)]
                    include_patches: bool,
                }
                let a: Args = parse_tool_args(args, "mr_review")?;
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(self.relay_url.clone()),
                );
                let target = a.assignment.as_deref().or(a.batch.as_deref());
                if let Some(ref f) = a.diff_filter
                    && !matches!(f.as_str(), "all" | "unexpected" | "research")
                {
                    return Err(AgentError::detail(
                        "schema",
                        "diff_filter must be 'all', 'unexpected', or 'research'",
                    ));
                }
                engine::review(
                    &ctx,
                    target,
                    a.diff_assignment.as_deref(),
                    a.diff_filter.as_deref(),
                    a.include_patches,
                )
                .map(|r| ToolOutput::Review(Box::new(r)))
            }
            "mr_close" => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Args {
                    project: Option<String>,
                    action: String,
                    batch: Option<String>,
                    assignment: Option<String>,
                    #[serde(default)]
                    native_settled: bool,
                    #[serde(default)]
                    scope_reviewed: bool,
                    #[serde(default)]
                    checks_passed: bool,
                    #[serde(default)]
                    pending: u32,
                    reason: Option<String>,
                }
                let a: Args = parse_tool_args(args, "mr_close")?;
                let action = match a.action.as_str() {
                    "approve" => CloseAction::Approve,
                    "accept" => CloseAction::Accept,
                    "accept_settled" => CloseAction::AcceptSettled,
                    "block" => CloseAction::Block,
                    "abandon" => CloseAction::Abandon,
                    _ => {
                        return Err(AgentError::detail(
                            "schema",
                            "action must be approve, accept, accept_settled, block, or abandon",
                        ));
                    }
                };
                if self.role == Some(RoleScope::Coordinator) && action != CloseAction::Block {
                    return Err(AgentError::detail(
                        "role_denied",
                        "coordinator role may only invoke mr_close with action 'block'",
                    ));
                }
                let ctx = Context::new(
                    self.resolve_project(a.project.as_deref())?,
                    Some(self.relay_url.clone()),
                );
                let target = match action {
                    CloseAction::Approve => a.assignment.as_deref().ok_or_else(|| {
                        AgentError::detail("schema", "approve requires assignment")
                    })?,
                    CloseAction::Block => a
                        .batch
                        .as_deref()
                        .or(a.assignment.as_deref())
                        .ok_or_else(|| {
                            AgentError::detail("schema", "block requires batch or assignment")
                        })?,
                    _ => a.batch.as_deref().ok_or_else(|| {
                        AgentError::detail("schema", "close action requires batch")
                    })?,
                };
                let approval = if action == CloseAction::Block {
                    None
                } else {
                    let batch_id = match a.batch.as_deref() {
                        Some(b) => b.to_owned(),
                        None => target.split('.').next().unwrap_or(target).to_owned(),
                    };
                    Some(Approval {
                        batch: batch_id,
                        native_settled: a.native_settled,
                        pending: a.pending,
                        scope_reviewed: a.scope_reviewed,
                        checks_passed: a.checks_passed,
                        reason: a.reason.unwrap_or_default(),
                    })
                };
                engine::close(&ctx, action, target, approval)
                    .map(|r| ToolOutput::Close(Box::new(r)))
            }
            _ => Err(AgentError::detail("unknown_tool", "unknown MCP tool")),
        }
    }
}

fn parse_tool_args<T: for<'de> Deserialize<'de>>(args: Value, tool: &str) -> AgentResult<T> {
    serde_json::from_value(args).map_err(|_| {
        // Never echo raw serde error text, which can contain user values or permits.
        AgentError::detail("schema", format!("invalid arguments for {tool}"))
    })
}

fn tool_allowed(role: Option<RoleScope>, name: &str) -> bool {
    match role {
        None | Some(RoleScope::Architect) => matches!(
            name,
            "mr_status"
                | "mr_plan"
                | "mr_activate_wave"
                | "mr_submit"
                | "mr_settle"
                | "mr_review"
                | "mr_close"
        ),
        Some(RoleScope::Coordinator) => {
            matches!(
                name,
                "mr_status" | "mr_activate_wave" | "mr_settle" | "mr_close"
            )
        }
        Some(RoleScope::Developer) => matches!(name, "mr_status" | "mr_submit"),
    }
}

fn plan_schema() -> PropertySchema {
    let grant_schema = PropertySchema::strict_object(
        &["op", "path"],
        BTreeMap::from([
            (
                "op",
                PropertySchema::of("string").str_enum(&["create", "modify", "delete"]),
            ),
            ("path", PropertySchema::of("string")),
            ("predicate", PropertySchema::of("string")),
        ]),
    );
    let workspace_schema = PropertySchema::strict_object(
        &["path", "kind", "ops"],
        BTreeMap::from([
            ("path", PropertySchema::of("string")),
            (
                "kind",
                PropertySchema::of("string").str_enum(&["generated", "research"]),
            ),
            (
                "ops",
                PropertySchema::array_of_schema(
                    PropertySchema::of("string").str_enum(&["create", "modify", "delete"]),
                ),
            ),
        ]),
    );
    let task_schema = PropertySchema::strict_object(
        &[
            "id",
            "objective",
            "operations",
            "needs",
            "checks",
            "deliverables",
            "dependencies",
        ],
        BTreeMap::from([
            ("id", PropertySchema::of("string")),
            ("objective", PropertySchema::of("string")),
            ("readOnly", PropertySchema::of("boolean")),
            ("operations", PropertySchema::array_of_schema(grant_schema)),
            ("needs", PropertySchema::array_of("string")),
            ("checks", PropertySchema::array_of("string")),
            ("deliverables", PropertySchema::array_of("string")),
            (
                "dependencies",
                PropertySchema::array_of_schema(PropertySchema::array_of("string"))
                    .desc("Array of [earlierTaskId, kind] pairs (completed|verified|decision|accepted|committed)"),
            ),
            (
                "workspaces",
                PropertySchema::array_of_schema(workspace_schema),
            ),
            ("estimateMinutes", PropertySchema::of("integer")),
            ("attempts", PropertySchema::of("integer")),
            ("facts", PropertySchema::array_of("string")),
            ("milestones", PropertySchema::array_of("string")),
            ("previewPaths", PropertySchema::array_of("string")),
        ]),
    );
    PropertySchema::strict_object(
        &["schema", "batch", "baseline", "protected", "tasks"],
        BTreeMap::from([
            (
                "schema",
                PropertySchema::of("string").str_enum(&["v3-alpha"]),
            ),
            ("batch", PropertySchema::of("string")),
            (
                "baseline",
                PropertySchema::of("string").desc("40-char git rev-parse HEAD SHA"),
            ),
            ("protected", PropertySchema::array_of("string")),
            ("tasks", PropertySchema::array_of_schema(task_schema)),
        ]),
    )
}

fn tool_definitions(role: Option<RoleScope>) -> Vec<ToolDefinition> {
    let all = vec![
        ToolDefinition {
            name: "mr_status",
            description: "Read store readiness, loopback relay capacity, and roleRoutes.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: None,
                properties: BTreeMap::from([
                    (
                        "project",
                        PropertySchema::of("string").desc("Git repository root path"),
                    ),
                    ("batch", PropertySchema::of("string")),
                    ("relay_url", PropertySchema::of("string")),
                ]),
            },
        },
        ToolDefinition {
            name: "mr_plan",
            description: "Validate or freeze a typed batch plan directly without a temp file.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: Some(&["plan"]),
                properties: BTreeMap::from([
                    ("project", PropertySchema::of("string")),
                    ("plan", plan_schema()),
                    ("validate_only", PropertySchema::of("boolean")),
                ]),
            },
        },
        ToolDefinition {
            name: "mr_activate_wave",
            description: "Query relay capacity and reserve 1-2 compatible tasks (maxConcurrentWriters=1), returning briefs and private permits.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: Some(&["batch"]),
                properties: BTreeMap::from([
                    ("project", PropertySchema::of("string")),
                    ("batch", PropertySchema::of("string")),
                    ("max_slots", PropertySchema::of("integer").int_enum(&[1, 2])),
                    (
                        "permit_dir",
                        PropertySchema::of("string").desc(
                            "Private absolute directory outside repo/store for one-use permit files (recommended)",
                        ),
                    ),
                    ("skill_hash", PropertySchema::of("string")),
                    ("relay_url", PropertySchema::of("string")),
                ]),
            },
        },
        ToolDefinition {
            name: "mr_submit",
            description: "Developer submission, milestone progress, or frozen task/resume lookup.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: Some(&["assignment"]),
                properties: BTreeMap::from([
                    ("project", PropertySchema::of("string")),
                    (
                        "action",
                        PropertySchema::of("string")
                            .str_enum(&["submit", "task", "resume", "progress"]),
                    ),
                    ("assignment", PropertySchema::of("string")),
                    ("outcome", PropertySchema::of("string")),
                    (
                        "checks",
                        PropertySchema::map_of("integer")
                            .desc("Map of check name -> process exit code (0 = passed)"),
                    ),
                    (
                        "deliverables",
                        PropertySchema::map_of("string")
                            .desc("Map of deliverable name -> concise non-empty result summary"),
                    ),
                    (
                        "predicates",
                        PropertySchema::map_of("string")
                            .desc("Map of conditional predicate name -> evidence"),
                    ),
                    (
                        "unchanged",
                        PropertySchema::map_of("string")
                            .desc("Map of granted path -> reason left unchanged"),
                    ),
                    ("milestone", PropertySchema::of("string")),
                ]),
            },
        },
        ToolDefinition {
            name: "mr_settle",
            description: "Settle a submitted assignment using its private permit and corroborated worker identities.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: Some(&["assignment", "native_id", "child_id", "skill_hash"]),
                properties: BTreeMap::from([
                    ("project", PropertySchema::of("string")),
                    ("assignment", PropertySchema::of("string")),
                    ("permit", PropertySchema::of("string")),
                    ("permit_file", PropertySchema::of("string")),
                    ("native_id", PropertySchema::of("string")),
                    ("child_id", PropertySchema::of("string")),
                    ("skill_hash", PropertySchema::of("string")),
                    (
                        "route",
                        PropertySchema::of("string")
                            .desc("Child model route (defaults to 'modelrelay/developer')"),
                    ),
                    (
                        "events",
                        PropertySchema::array_of("string")
                            .desc("Lifecycle events (defaults to ['HASH','READY','WORK','DONE'])"),
                    ),
                    (
                        "settled",
                        PropertySchema::of("boolean").desc(
                            "True once this child assignment has reached a terminal state (default: true; must be true to settle)",
                        ),
                    ),
                    (
                        "pending",
                        PropertySchema::of("integer").desc(
                            "In-flight child tasks/approvals still running for THIS assignment — MUST be 0 to settle (default: 0; omit unless >0; NOT remaining batch tasks)",
                        ),
                    ),
                    (
                        "next",
                        PropertySchema::of("boolean").desc(
                            "If true, reserve the next eligible task immediately and write its permit into the same permit_dir (default: false)",
                        ),
                    ),
                ]),
            },
        },
        ToolDefinition {
            name: "mr_review",
            description: "Compact batch or assignment review, settledSummary, and optional scoped diff.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: None,
                properties: BTreeMap::from([
                    ("project", PropertySchema::of("string")),
                    ("batch", PropertySchema::of("string")),
                    ("assignment", PropertySchema::of("string")),
                    ("diff_assignment", PropertySchema::of("string")),
                    (
                        "diff_filter",
                        PropertySchema::of("string").str_enum(&["all", "unexpected", "research"]),
                    ),
                    ("include_patches", PropertySchema::of("boolean")),
                ]),
            },
        },
        ToolDefinition {
            name: "mr_close",
            description: "Explicit root transition (approve/accept/accept_settled/block/abandon) with typed attestations.",
            input_schema: ObjectSchema {
                kind: "object",
                additional_properties: false,
                required: Some(&["action"]),
                properties: BTreeMap::from([
                    ("project", PropertySchema::of("string")),
                    (
                        "action",
                        PropertySchema::of("string").str_enum(&[
                            "approve",
                            "accept",
                            "accept_settled",
                            "block",
                            "abandon",
                        ]),
                    ),
                    ("batch", PropertySchema::of("string")),
                    ("assignment", PropertySchema::of("string")),
                    (
                        "native_settled",
                        PropertySchema::of("boolean").desc(
                            "Required true attestation for approve/accept/accept_settled/abandon confirming all dispatched child threads are settled",
                        ),
                    ),
                    (
                        "scope_reviewed",
                        PropertySchema::of("boolean").desc(
                            "Required true attestation for approve/accept/accept_settled confirming independent scope/diff review",
                        ),
                    ),
                    (
                        "checks_passed",
                        PropertySchema::of("boolean").desc(
                            "Required true attestation for approve/accept/accept_settled confirming independent checks passed",
                        ),
                    ),
                    (
                        "pending",
                        PropertySchema::of("integer").desc(
                            "In-flight child threads still running — MUST be 0 (default: 0; omit unless >0; NOT remaining batch tasks)",
                        ),
                    ),
                    (
                        "reason",
                        PropertySchema::of("string").desc("Concise audit rationale for the close action"),
                    ),
                ]),
            },
        },
    ];
    all.into_iter()
        .filter(|t| tool_allowed(role, t.name))
        .collect()
}

fn encode_rpc_ok<T: Serialize>(id: Value, result: T) -> Vec<u8> {
    serde_json::to_vec(&JsonRpcOk {
        jsonrpc: "2.0",
        id,
        result,
    })
    .unwrap_or_else(|_| b"{}".to_vec())
}

fn encode_rpc_error(id: Value, code: i64, message: &str) -> Vec<u8> {
    serde_json::to_vec(&JsonRpcError {
        jsonrpc: "2.0",
        id,
        error: JsonRpcErrorBody { code, message },
    })
    .unwrap_or_else(|_| b"{}".to_vec())
}

fn encode_tool_result<T: Serialize>(id: Value, payload: T, is_error: bool) -> Vec<u8> {
    let text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".into());
    encode_rpc_ok(
        id,
        ToolCallResult {
            content: [TextContent { kind: "text", text }],
            structured_content: payload,
            is_error,
        },
    )
}

fn encode_tool_error(id: Value, err: AgentError) -> Vec<u8> {
    encode_tool_result(id, err.to_payload(), true)
}

fn read_message(reader: &mut impl BufRead) -> io::Result<Option<(Framing, Vec<u8>)>> {
    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            return Ok(None);
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(len_str) = trimmed
            .strip_prefix("Content-Length:")
            .or_else(|| trimmed.strip_prefix("content-length:"))
        {
            let length: usize = len_str
                .trim()
                .parse()
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "bad content-length"))?;
            if length == 0 || length > MAX_MESSAGE_BYTES {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "message size limit",
                ));
            }
            loop {
                let mut hdr = String::new();
                let h = reader.read_line(&mut hdr)?;
                if h == 0 {
                    return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "eof"));
                }
                if hdr.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0u8; length];
            reader.read_exact(&mut body)?;
            return Ok(Some((Framing::ContentLength, body)));
        }
        if trimmed.len() > MAX_MESSAGE_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "message size limit",
            ));
        }
        return Ok(Some((Framing::Newline, trimmed.as_bytes().to_vec())));
    }
}

fn write_message(writer: &mut impl Write, framing: Framing, body: &[u8]) -> io::Result<()> {
    match framing {
        Framing::Newline => {
            writer.write_all(body)?;
            writer.write_all(b"\n")?;
        }
        Framing::ContentLength => {
            write!(writer, "Content-Length: {}\r\n\r\n", body.len())?;
            writer.write_all(body)?;
        }
    }
    writer.flush()
}

fn parse_file_uri(uri: &str) -> Option<PathBuf> {
    let rest = uri.strip_prefix("file://")?;
    let decoded = percent_decode(rest)?;
    #[cfg(windows)]
    {
        let stripped = decoded.strip_prefix('/').unwrap_or(&decoded);
        Some(PathBuf::from(stripped.replace('/', "\\")))
    }
    #[cfg(not(windows))]
    {
        Some(PathBuf::from(decoded))
    }
}

fn percent_decode(input: &str) -> Option<String> {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' {
            if i + 2 >= bytes.len() {
                return None;
            }
            let hex = std::str::from_utf8(&bytes[i + 1..i + 3]).ok()?;
            let b = u8::from_str_radix(hex, 16).ok()?;
            out.push(b);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    String::from_utf8(out).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn role_scoping_filters_tools_cleanly() {
        let names = |role| -> Vec<&'static str> {
            tool_definitions(role).into_iter().map(|t| t.name).collect()
        };
        assert_eq!(names(None).len(), 7);
        assert_eq!(names(Some(RoleScope::Architect)).len(), 7);
        assert_eq!(
            names(Some(RoleScope::Coordinator)),
            vec!["mr_status", "mr_activate_wave", "mr_settle", "mr_close"]
        );
        assert_eq!(
            names(Some(RoleScope::Developer)),
            vec!["mr_status", "mr_submit"]
        );
        let tools = tool_definitions(None);
        let plan_tool = tools
            .iter()
            .find(|t| t.name == "mr_plan")
            .expect("mr_plan definition");
        let plan_json = serde_json::to_value(&plan_tool.input_schema).unwrap();
        let ws_kinds = &plan_json["properties"]["plan"]["properties"]["tasks"]["items"]["properties"]
            ["workspaces"]["items"]["properties"]["kind"]["enum"];
        assert_eq!(ws_kinds, &serde_json::json!(["generated", "research"]));
        let settle_tool = tools
            .iter()
            .find(|t| t.name == "mr_settle")
            .expect("mr_settle definition");
        let settle_json = serde_json::to_value(&settle_tool.input_schema).unwrap();
        let pending_desc = settle_json["properties"]["pending"]["description"]
            .as_str()
            .expect("mr_settle pending description");
        assert!(pending_desc.contains("MUST be 0"));
        assert!(pending_desc.contains("NOT remaining batch tasks"));
    }

    #[test]
    fn mcp_stdio_initialize_and_role_denial_redact_inputs() {
        let mut srv = Server::new(Some(RoleScope::Developer), None);
        let secret = "SECRET_PERMIT_DO_NOT_ECHO_9999";
        let init = r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{}}"#;
        let call = format!(
            r#"{{"jsonrpc":"2.0","id":2,"method":"tools/call","params":{{"name":"mr_settle","arguments":{{"permit":"{secret}"}}}}}}"#
        );
        let input = format!("{init}\n{call}\n");
        let mut out = Vec::new();
        srv.serve_streams(&mut io::Cursor::new(input.as_bytes()), &mut out)
            .unwrap();
        let text = String::from_utf8(out).unwrap();
        assert!(!text.contains(secret));
        let lines: Vec<Value> = text
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0]["result"]["serverInfo"]["name"], "modelrelay");
        assert_eq!(lines[1]["result"]["isError"], true);
        assert_eq!(
            lines[1]["result"]["structuredContent"]["code"],
            "role_denied"
        );
    }
}
