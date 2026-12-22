//! The kernel's managed tools (`managedTools`: read, bash, edit, write,
//! grep, find, ls) with Pi's argument names, run by the native workspace
//! tools, and `createPuppyOnePolicyExtension`: project-bound paths and an
//! approval before commands, file mutations or other non-read tools.
use super::super::puppyone_agent_kernel::PUPPYONE_AGENT_APPROVAL_PROTOCOL;
use super::super::puppyone_agent_public_identity::BUILT_IN_AGENT_DISPLAY_NAME;
use super::super::tools as workspace;
use crate::text;
use serde_json::{Map, Value, json};
use sha2::Digest as _;
use std::collections::HashMap;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};

const READ_TOOLS: [&str; 4] = ["read", "grep", "find", "ls"];
const WRITE_TOOLS: [&str; 2] = ["edit", "write"];
const PUBLISH_GIT_TOOL: &str = "publishtogit";
const COMPUTER_TOOL: &str = "computer";
/// Names the desktop driver (`cua-driver`) of a cloud computer. Its launcher
/// sets it, so the tool exists only where the desktop is the Agent's to use.
pub const COMPUTER_DRIVER_ENV: &str = "PUPPYONE_COMPUTER_DRIVER";
const COMPUTER_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(120);
const COMPUTER_GUIDE: &str = "Operate this computer's own desktop, which the user can watch live. \
Runs one desktop driver action and returns its result as text. `launch_app` {name} or `list_windows` {} gives `pid` and `window_id`; `get_window_state` {pid, window_id, query?} \
returns the accessibility tree, whose rows carry an `element_token`; act with `click` {pid, element_token}, \
`type_text` {pid, element_token, text} into that field, `press_key` {pid, key}, `hotkey` {pid, keys} or `scroll`; \
then read `get_window_state` again to confirm the result, and never reuse a token from an older read. \
If a result says delivery failed or the background is unavailable, repeat the action with window_id and delivery_mode \"foreground\". \
`run_steps` {steps: [{tool, args}]} batches actions. For a web page in Chrome or Edge read \
`get_guide` {topic: \"browser\"} first. `list_apps` {} lists programs.";

/// Optional host-installed publisher for `publish_to_git` (used on headless
/// cloud computer Hosts so Git publication signs through the Cloud's
/// `WorkspaceGit.publish` endpoint with `ProjectWriteLease` + ref CAS).
pub type GitPublisher = Arc<dyn Fn(&Path, &Value) -> Result<(String, Value), String> + Send + Sync>;

static GIT_PUBLISHER: LazyLock<Mutex<Option<GitPublisher>>> = LazyLock::new(Mutex::default);
static SCOPED_GIT_PUBLISHERS: LazyLock<Mutex<HashMap<PathBuf, GitPublisher>>> =
    LazyLock::new(Mutex::default);

/// Installs (or clears) the process-wide `publish_to_git` handler and returns
/// the previous handler.
pub fn set_git_publisher(publisher: Option<GitPublisher>) -> Option<GitPublisher> {
    let mut slot = GIT_PUBLISHER.lock().unwrap();
    std::mem::replace(&mut *slot, publisher)
}

/// Installs (or clears) a `publish_to_git` handler scoped to a Host's
/// `data_dir` (matched against the kernel's `PUPPYONE_AGENT_HOME` profile path),
/// isolating concurrent Hosts in the same process.
pub fn set_git_publisher_for_data_dir(
    data_dir: PathBuf,
    publisher: Option<GitPublisher>,
) -> Option<GitPublisher> {
    let key = crate::platform::paths::canonical_user_path_or_self(&data_dir);
    let mut map = SCOPED_GIT_PUBLISHERS.lock().unwrap();
    match publisher {
        Some(handler) => map.insert(key, handler),
        None => map.remove(&key),
    }
}

fn current_git_publisher(profile: Option<&Path>) -> Option<GitPublisher> {
    if let Some(profile) = profile {
        let canonical = crate::platform::paths::canonical_user_path_or_self(profile);
        let map = SCOPED_GIT_PUBLISHERS.lock().unwrap();
        if let Some((_, publisher)) = map
            .iter()
            .filter(|(dir, _)| canonical.starts_with(dir) || profile.starts_with(dir))
            .max_by_key(|(dir, _)| dir.components().count())
        {
            return Some(publisher.clone());
        }
    }
    GIT_PUBLISHER.lock().unwrap().clone()
}

fn valid_git_token(value: &str) -> bool {
    !value.is_empty()
        && value.len() <= 128
        && !value.starts_with('-')
        && !value.starts_with('/')
        && !value.ends_with('/')
        && !value.contains("..")
        && !value.contains("@{")
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'/' | b'.' | b'_' | b'-'))
}

fn validate_publish_input(input: &Value) -> Result<(Option<String>, Option<String>), String> {
    let remote = match input.get("remote").and_then(Value::as_str).map(str::trim) {
        Some("") | None => None,
        Some(value) if valid_git_token(value) && !value.contains('/') => Some(value.to_string()),
        Some(_) => return Err("PuppyOne blocked an invalid Git remote name.".into()),
    };
    let branch = match input.get("branch").and_then(Value::as_str).map(str::trim) {
        Some("") | None => None,
        Some(value) if valid_git_token(value) => Some(value.to_string()),
        Some(_) => return Err("PuppyOne blocked an invalid Git branch name.".into()),
    };
    Ok((remote, branch))
}

/// This computer's desktop driver, if its desktop is the Agent's to use.
fn computer_driver() -> Option<PathBuf> {
    std::env::var_os(COMPUTER_DRIVER_ENV)
        .map(PathBuf::from)
        .filter(|driver| driver.is_file())
}

/// The tool definitions the model sees.
pub fn schema() -> Value {
    schema_with(computer_driver().is_some())
}

pub fn schema_with(computer: bool) -> Value {
    let mut tools = project_tools();
    if computer {
        tools.as_array_mut().unwrap().push(json!({ "type": "function", "function": { "name": COMPUTER_TOOL, "description": COMPUTER_GUIDE,
            "parameters": { "type": "object", "properties": { "action": { "type": "string", "description": "The driver action, such as get_window_state." }, "arguments": { "type": "object", "description": "The action's arguments." } }, "required": ["action"], "additionalProperties": false } } }));
    }
    tools
}

fn project_tools() -> Value {
    let shell = match crate::platform::process::node_platform() {
        "win32" => "Windows PowerShell",
        _ => "shell",
    };
    let path = json!({ "type": "string", "description": "Path relative to the project, or absolute inside it." });
    json!([
        { "type": "function", "function": { "name": "read", "description": "Read a UTF-8 file inside the project. Use offset and limit (1-based lines) for large files.",
            "parameters": { "type": "object", "properties": { "path": path, "offset": { "type": "number" }, "limit": { "type": "number" } }, "required": ["path"], "additionalProperties": false } } },
        { "type": "function", "function": { "name": "bash", "description": format!("Run a {shell} command with the project as its working directory. Requires the user's approval."),
            "parameters": { "type": "object", "properties": { "command": { "type": "string" }, "timeout": { "type": "number" } }, "required": ["command"], "additionalProperties": false } } },
        { "type": "function", "function": { "name": "edit", "description": "Replace exactly one occurrence of oldText with newText in a project file. Requires the user's approval.",
            "parameters": { "type": "object", "properties": { "path": path, "oldText": { "type": "string" }, "newText": { "type": "string" } }, "required": ["path", "oldText", "newText"], "additionalProperties": false } } },
        { "type": "function", "function": { "name": "write", "description": "Create or overwrite a UTF-8 project file. Requires the user's approval.",
            "parameters": { "type": "object", "properties": { "path": path, "content": { "type": "string" } }, "required": ["path", "content"], "additionalProperties": false } } },
        { "type": "function", "function": { "name": "grep", "description": "Search project files for a literal pattern; results carry line numbers.",
            "parameters": { "type": "object", "properties": { "pattern": { "type": "string" }, "path": path }, "required": ["pattern"], "additionalProperties": false } } },
        { "type": "function", "function": { "name": "find", "description": "Find project paths containing a literal name fragment.",
            "parameters": { "type": "object", "properties": { "pattern": { "type": "string" }, "path": path }, "required": ["pattern"], "additionalProperties": false } } },
        { "type": "function", "function": { "name": "ls", "description": "List one project directory.",
            "parameters": { "type": "object", "properties": { "path": path }, "additionalProperties": false } } },
        { "type": "function", "function": { "name": "publish_to_git", "description": "Commit workspace changes and publish them to Git. Always requires the user's explicit approval.",
            "parameters": { "type": "object", "properties": { "message": { "type": "string", "description": "Optional commit message." }, "remote": { "type": "string", "description": "Optional Git remote name (local repositories only)." }, "branch": { "type": "string", "description": "Optional Git branch name (local repositories only)." } }, "additionalProperties": false } } },
    ])
}

/// `canonicalToolName(value)`.
pub fn canonical_tool_name(value: &str) -> String {
    value
        .trim()
        .to_lowercase()
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '_' && *c != '-')
        .collect()
}

/// `toolPath(value)`.
fn tool_path(input: &Value) -> Option<String> {
    ["path", "filePath", "file_path"]
        .iter()
        .filter_map(|key| input.get(*key).and_then(Value::as_str))
        .map(str::trim)
        .find(|path| !path.is_empty())
        .map(str::to_string)
}

/// `isAuthorizedWorkspacePath(root, requested)`: the project-relative path,
/// or `None` outside the project.
pub fn project_relative(root: &Path, requested: &str) -> Option<PathBuf> {
    let candidate = Path::new(requested);
    let joined = if candidate.is_absolute() {
        candidate.to_path_buf()
    } else {
        root.join(candidate)
    };
    let mut normalized = PathBuf::new();
    for component in joined.components() {
        match component {
            Component::ParentDir => {
                if !normalized.pop() {
                    return None;
                }
            }
            Component::CurDir => {}
            other => normalized.push(other.as_os_str()),
        }
    }
    let canonical_root = crate::platform::paths::canonical_user_path_or_self(root);
    let canonical = canonical_potential_path(&normalized);
    let relative = canonical
        .strip_prefix(&canonical_root)
        .or_else(|_| normalized.strip_prefix(root))
        .ok()?;
    Some(if relative.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        relative.to_path_buf()
    })
}

/// `canonicalPotentialPath(candidate)`: the nearest existing ancestor,
/// resolved, with the missing tail appended.
fn canonical_potential_path(candidate: &Path) -> PathBuf {
    if let Ok(canonical) = crate::platform::paths::canonical_user_path(candidate) {
        return canonical;
    }
    match (candidate.parent(), candidate.file_name()) {
        (Some(parent), Some(name)) if parent != candidate => {
            canonical_potential_path(parent).join(name)
        }
        _ => candidate.to_path_buf(),
    }
}

/// What the policy decides before a tool runs.
pub enum Policy {
    Run,
    /// `{ block: true, terminate: true, reason }`.
    Terminate(String),
    /// The user must confirm `request` first.
    Confirm(Value),
}

/// `pi.on("tool_call")` in `createPuppyOnePolicyExtension`.
pub fn policy(root: &Path, tool_call_id: &str, name: &str, input: &Value) -> Policy {
    let tool = canonical_tool_name(name);
    let target = tool_path(input);
    if (READ_TOOLS.contains(&tool.as_str()) || WRITE_TOOLS.contains(&tool.as_str()))
        && let Some(target) = target.as_deref()
        && project_relative(root, target).is_none()
    {
        return Policy::Terminate(
            "PuppyOne blocked a tool path outside the assigned project.".into(),
        );
    }
    if READ_TOOLS.contains(&tool.as_str()) {
        return Policy::Run;
    }
    if tool == PUBLISH_GIT_TOOL
        && let Err(reason) = validate_publish_input(input)
    {
        return Policy::Terminate(reason);
    }
    Policy::Confirm(approval_request(tool_call_id, &tool, input))
}

fn bounded_value(value: &Value, depth: usize) -> Value {
    if depth > 4 {
        return Value::from("[nested]");
    }
    match value {
        Value::String(text) => Value::from(text::head16(text, 8_192)),
        Value::Array(items) => Value::Array(
            items
                .iter()
                .take(32)
                .map(|entry| bounded_value(entry, depth + 1))
                .collect(),
        ),
        Value::Object(map) => Value::Object(
            map.iter()
                .take(64)
                .map(|(key, entry)| {
                    (
                        text::head16(key, 120).to_string(),
                        bounded_value(entry, depth + 1),
                    )
                })
                .collect::<Map<_, _>>(),
        ),
        other => other.clone(),
    }
}

/// `approvalRequest(event, toolName)`.
fn approval_request(tool_call_id: &str, tool: &str, input: &Value) -> Value {
    let input = bounded_value(input, 0);
    let command_tool = tool == "bash";
    let command = if command_tool {
        input["command"].as_str().map(str::to_string)
    } else {
        None
    };
    let kind = if command_tool {
        "command"
    } else if WRITE_TOOLS.contains(&tool) {
        "file-change"
    } else if tool == PUBLISH_GIT_TOOL {
        "git-publish"
    } else {
        "tool"
    };
    let computer = tool == COMPUTER_TOOL;
    let target = tool_path(&input);
    let subject = if tool == PUBLISH_GIT_TOOL {
        input["message"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_string)
            .or_else(|| Some("Publish workspace changes to Git".to_string()))
    } else if computer {
        let action = input["action"].as_str().unwrap_or_default();
        let arguments = input.get("arguments").map(Value::to_string);
        Some(
            format!("{action} {}", arguments.unwrap_or_default())
                .trim()
                .to_string(),
        )
    } else {
        command.clone().or(target.clone())
    };
    let title = match kind {
        "command" => "Run command".to_string(),
        "file-change" => "Change project files".to_string(),
        "git-publish" => "Publish changes to Git".to_string(),
        _ if computer => "Operate this computer's desktop".to_string(),
        _ => format!("Use {tool}"),
    };
    let allow_session = tool != PUBLISH_GIT_TOOL;
    // One "allow for this session" covers the desktop, not one click of it.
    let scope_subject = if computer {
        Some(Value::from(COMPUTER_TOOL))
    } else if command_tool {
        input.get("command").cloned()
    } else {
        target.map(Value::from)
    };
    let scope = sha2::Sha256::digest(
        serde_json::to_string(&scope_subject.unwrap_or_else(|| input.clone()))
            .unwrap_or_default()
            .as_bytes(),
    );
    let safe_id = (!tool_call_id.is_empty()
        && tool_call_id.len() <= 256
        && tool_call_id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b':' | b'.' | b'_' | b'-')))
    .then_some(tool_call_id);
    json!({
        "schema": PUPPYONE_AGENT_APPROVAL_PROTOCOL,
        "toolCallId": safe_id,
        "toolName": tool,
        "kind": kind,
        "title": title,
        "description": subject
            .as_deref()
            .map(|s| text::head16(s, 2_000).to_string())
            .unwrap_or_else(|| format!("{BUILT_IN_AGENT_DISPLAY_NAME} requested a tool action.")),
        // On the desktop what matters is the action itself.
        "reason": subject.filter(|_| computer).unwrap_or_else(|| format!("{BUILT_IN_AGENT_DISPLAY_NAME} requires approval before commands, file mutations, or non-read-only tools.")),
        "command": command,
        "arguments": input,
        "scopeKey": format!("{tool}:{}", hex(&scope)),
        "allowSession": allow_session,
    })
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// A tool's result text and `details` (`{ patch }` for file changes).
pub struct ToolOutcome {
    pub text: String,
    pub is_error: bool,
    pub details: Value,
}

fn relative_input(root: &Path, input: &Value, default_dot: bool) -> Result<String, String> {
    match tool_path(input) {
        Some(path) => project_relative(root, &path)
            .map(|p| p.to_string_lossy().into_owned())
            .ok_or_else(|| "PuppyOne blocked a tool path outside the assigned project.".into()),
        None if default_dot => Ok(".".into()),
        None => Err("A path is required.".into()),
    }
}

fn read_text(root: &Path, relative: &str) -> Option<String> {
    std::fs::read_to_string(root.join(relative)).ok()
}

fn unified_patch(path: &str, before: &str, after: &str) -> String {
    similar::TextDiff::from_lines(before, after)
        .unified_diff()
        .context_radius(3)
        .header(path, path)
        .to_string()
}

/// Runs one tool (blocking).
pub fn execute(
    root: &Path,
    profile: Option<&Path>,
    name: &str,
    input: &Value,
    cancel: &AtomicBool,
) -> ToolOutcome {
    let tool = canonical_tool_name(name);
    let result = (|| -> Result<(String, Value), String> {
        match tool.as_str() {
            "read" => {
                let path = relative_input(root, input, false)?;
                let text = workspace::execute(root, "read", &json!({ "path": path }), cancel)?;
                let offset = input["offset"].as_u64().unwrap_or(1).max(1) as usize;
                let limit = input["limit"].as_u64().map(|l| l as usize);
                let text = if offset > 1 || limit.is_some() {
                    text.lines()
                        .skip(offset - 1)
                        .take(limit.unwrap_or(usize::MAX))
                        .collect::<Vec<_>>()
                        .join("\n")
                } else {
                    text
                };
                Ok((text, json!({})))
            }
            "ls" => {
                let path = relative_input(root, input, true)?;
                Ok((
                    workspace::execute(root, "ls", &json!({ "path": path }), cancel)?,
                    json!({}),
                ))
            }
            "grep" | "find" => {
                let path = relative_input(root, input, true)?;
                let pattern = input["pattern"].as_str().unwrap_or_default();
                Ok((
                    workspace::execute(
                        root,
                        &tool,
                        &json!({ "path": path, "query": pattern }),
                        cancel,
                    )?,
                    json!({}),
                ))
            }
            "bash" => Ok((
                workspace::execute(
                    root,
                    "bash",
                    &json!({ "command": input["command"] }),
                    cancel,
                )?,
                json!({}),
            )),
            "write" => {
                let path = relative_input(root, input, false)?;
                let before = read_text(root, &path).unwrap_or_default();
                let content = input["content"].as_str().ok_or("Content is required.")?;
                let text = workspace::execute(
                    root,
                    "write",
                    &json!({ "path": path, "content": content }),
                    cancel,
                )?;
                Ok((
                    text,
                    json!({ "patch": unified_patch(&path, &before, content) }),
                ))
            }
            "edit" => {
                let path = relative_input(root, input, false)?;
                let before = read_text(root, &path).ok_or("The file could not be read.")?;
                let edits: Vec<(String, String)> = match input["edits"].as_array() {
                    Some(edits) => edits
                        .iter()
                        .map(|edit| {
                            (
                                edit["oldText"].as_str().unwrap_or_default().to_string(),
                                edit["newText"].as_str().unwrap_or_default().to_string(),
                            )
                        })
                        .collect(),
                    None => vec![(
                        input["oldText"].as_str().unwrap_or_default().to_string(),
                        input["newText"].as_str().unwrap_or_default().to_string(),
                    )],
                };
                let mut text = String::new();
                for (old, new) in edits {
                    text = workspace::execute(
                        root,
                        "edit",
                        &json!({ "path": path, "old_text": old, "new_text": new }),
                        cancel,
                    )?;
                }
                let after = read_text(root, &path).unwrap_or_default();
                Ok((
                    text,
                    json!({ "patch": unified_patch(&path, &before, &after) }),
                ))
            }
            PUBLISH_GIT_TOOL => publish_to_git(root, profile, input, cancel),
            COMPUTER_TOOL => {
                let driver = computer_driver().ok_or("This computer has no desktop to operate.")?;
                Ok((operate(&driver, root, input, cancel)?, json!({})))
            }
            _ => Err(format!("Unsupported tool: {name}")),
        }
    })();
    match result {
        Ok((text, details)) => ToolOutcome {
            text,
            is_error: false,
            details,
        },
        Err(error) => ToolOutcome {
            text: error,
            is_error: true,
            details: json!({}),
        },
    }
}

/// Runs one desktop driver action. No shell is involved: the arguments reach
/// the driver exactly as the model wrote them on every operating system.
pub fn operate(
    driver: &Path,
    root: &Path,
    input: &Value,
    cancel: &AtomicBool,
) -> Result<String, String> {
    let action = input["action"].as_str().unwrap_or_default();
    if action.is_empty()
        || !action
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
    {
        return Err("A desktop action name is required, such as get_window_state.".into());
    }
    let mut arguments = match input.get("arguments") {
        None | Some(Value::Null) => json!({}),
        Some(arguments) if arguments.is_object() => arguments.clone(),
        Some(_) => return Err("Desktop action arguments must be an object.".into()),
    };
    // Each call is a program of its own: without a shared session, a token read
    // by one is stale to the next.
    arguments
        .as_object_mut()
        .unwrap()
        .entry("session")
        .or_insert_with(|| "agent".into());
    let arguments = arguments.to_string();
    // A guide is prose; everything else is structured.
    let command: &[&str] = match action {
        "get_guide" => &["call", "--text", action, &arguments],
        _ => &["call", action, &arguments],
    };
    crate::platform::process::run(
        driver,
        command,
        root,
        None,
        COMPUTER_TIMEOUT,
        cancel,
    )
    .map(|output| readable(&String::from_utf8_lossy(&output)))
}

/// The driver's answer as the model reads it: a screenshot is only bytes to a
/// text result, and would crowd out everything after it.
fn readable(output: &str) -> String {
    fn without_images(value: &mut Value) {
        match value {
            Value::Object(fields) => {
                fields.retain(|key, _| !key.ends_with("_b64"));
                fields.values_mut().for_each(without_images);
            }
            Value::Array(items) => items.iter_mut().for_each(without_images),
            _ => {}
        }
    }
    match serde_json::from_str::<Value>(output) {
        Ok(mut answer) => {
            without_images(&mut answer);
            answer.to_string()
        }
        Err(_) => output.to_owned(),
    }
}

fn run_git_argv(root: &Path, args: &[&str]) -> Result<String, String> {
    let mut cmd = crate::platform::process::command(crate::platform::git::git_executable());
    crate::platform::process::hide_console_std(&mut cmd);
    let output = cmd
        .current_dir(crate::platform::paths::process_cwd(root))
        .env(crate::platform::process::MANAGED_AGENT_ENV, "1")
        .env("GIT_TERMINAL_PROMPT", "0")
        .args(args)
        .output()
        .map_err(|err| format!("Failed to invoke git: {err}"))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
        let stdout = String::from_utf8_lossy(&output.stdout).trim().to_string();
        let detail = if !stderr.is_empty() { stderr } else { stdout };
        return Err(if detail.is_empty() {
            format!("git {} failed.", args.first().copied().unwrap_or_default())
        } else {
            detail
        });
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
}

fn publish_to_git(
    root: &Path,
    profile: Option<&Path>,
    input: &Value,
    cancel: &AtomicBool,
) -> Result<(String, Value), String> {
    let (remote, branch) = validate_publish_input(input)?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    if let Some(publisher) = current_git_publisher(profile) {
        return publisher(root, input);
    }
    if remote.is_some() || branch.is_some() {
        return Err(
            "Local publish_to_git pushes the current branch to its configured remote; omit remote and branch."
                .into(),
        );
    }
    let inside = run_git_argv(root, &["rev-parse", "--is-inside-work-tree"])?;
    if inside != "true" {
        return Err("Workspace is not a Git repository.".into());
    }
    let status = run_git_argv(root, &["status", "--porcelain"])?;
    if !status.is_empty() {
        let message = input["message"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or("Publish workspace changes");
        run_git_argv(root, &["add", "-A"])?;
        run_git_argv(root, &["commit", "-m", message])?;
    }
    let commit = run_git_argv(root, &["rev-parse", "HEAD"])?;
    if cancel.load(Ordering::Relaxed) {
        return Err("Cancelled.".into());
    }
    crate::platform::git::operate(root, &crate::platform::git::Operation::Push, cancel)?;
    Ok((
        format!("Published commit {commit} to Git."),
        json!({
            "status": "published",
            "commit": commit,
            "remote": remote,
            "branch": branch,
        }),
    ))
}
