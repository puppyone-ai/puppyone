//! Provider-local stdio front end for the existing turn CLI. No shell,
//! network listener, account, executable path or destination in tool input.
//! The provider sees only the tool schema until it requests approval.
use super::{ComputerReference, MAX_FRAME, fs, invoke, runtime};
use crate::platform::paths::canonical_user_path;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    io::{self, BufRead, Read, Write},
    path::{Path, PathBuf},
};

pub const TOOL: &str = "computer_exec";
pub const FILES: &str = "computer_files";
pub const SWITCH: &str = "--puppyone-computer-stdio";
const PREFIX: &str = "po-calls-";

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ExecArgs {
    computer: String,
    argv: Vec<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct FileArgs {
    computer: String,
    operation: String,
    folder: Option<String>,
    path: Option<String>,
}

#[derive(Clone, Debug, Serialize)]
pub struct Call {
    pub computer: String,
    pub operation: &'static str,
    pub argv: Vec<String>,
}

impl Call {
    pub fn parse_tool(tool: &str, value: &Value) -> Option<Self> {
        if serde_json::to_vec(value).ok()?.len() > 4096 {
            return None;
        }
        let call = match tool {
            TOOL => {
                let ExecArgs { computer, argv } = serde_json::from_value(value.clone()).ok()?;
                if argv.first()?.is_empty() || argv.len() > 128 {
                    return None;
                }
                Self {
                    computer,
                    operation: "exec",
                    argv,
                }
            }
            FILES => {
                let FileArgs {
                    computer,
                    operation,
                    folder,
                    path,
                } = serde_json::from_value(value.clone()).ok()?;
                let (operation, argv) = match (operation.as_str(), folder, path) {
                    ("folders", None, None) => ("folders", vec![]),
                    ("list", Some(folder), path) if !folder.is_empty() => {
                        ("ls", vec![folder, path.unwrap_or_default()])
                    }
                    ("read", Some(folder), Some(path))
                        if !folder.is_empty() && !path.is_empty() =>
                    {
                        ("read", vec![folder, path])
                    }
                    _ => return None,
                };
                Self {
                    computer,
                    operation,
                    argv,
                }
            }
            _ => return None,
        };
        if call.computer.is_empty() || call.argv.iter().any(|s| s.contains('\0')) {
            return None;
        }
        Some(call)
    }

    // A filename cannot be supplied through JSON. Equal parameters in a
    // different provider session resolve in a different private directory.
    fn key(&self, dir: &Path) -> io::Result<PathBuf> {
        Ok(dir.join(blake3::hash(&serde_json::to_vec(self)?).to_hex().as_str()))
    }
}

pub struct Session(tempfile::TempDir);

impl Session {
    pub fn new() -> io::Result<Self> {
        let dir = tempfile::Builder::new()
            .prefix(PREFIX)
            .rand_bytes(20)
            .tempdir()?;
        fs::set_private_dir_permissions(dir.path())?;
        Ok(Self(dir))
    }

    pub fn directory(&self) -> &Path {
        self.0.path()
    }

    // Pass the reference to the separate stdio process only on the provider's
    // accept path. Never store credentials or pass an executable to a shell.
    pub fn handoff(&self, call: &Call, reference: &ComputerReference) -> io::Result<Handoff> {
        if !reference.valid() || call.computer != reference.alias {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let path = call.key(self.directory())?;
        let mut file = tempfile::NamedTempFile::new_in(self.directory())?;
        file.write_all(&serde_json::to_vec(reference)?)?;
        file.persist_noclobber(&path).map_err(|e| e.error)?;
        Ok(Handoff(path))
    }
}

pub struct Handoff(PathBuf);
impl Drop for Handoff {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

fn take(dir: &Path, call: &Call) -> io::Result<ComputerReference> {
    // The live desktop lease must still authenticate the invocation. Consume
    // the handoff atomically even if a provider repeats tools/call.
    let path = call.key(dir)?;
    let claimed = dir.join(uuid::Uuid::new_v4().to_string());
    std::fs::rename(path, &claimed)?;
    let guard = Handoff(claimed);
    let metadata = guard.0.symlink_metadata()?;
    if !metadata.is_file() || metadata.len() > 32 * 1024 {
        return Err(io::ErrorKind::InvalidData.into());
    }
    let file = std::fs::File::open(&guard.0)?;
    let reference: ComputerReference = serde_json::from_reader(file.take(32 * 1024))?;
    if !reference.valid()
        || reference.alias != call.computer
        || Path::new(&reference.executable)
            .parent()
            .and_then(Path::parent)
            != dir.parent()
    {
        return Err(io::ErrorKind::PermissionDenied.into());
    }
    Ok(reference)
}

#[derive(Default)]
struct Output {
    bytes: Vec<u8>,
    truncated: bool,
}
impl Write for Output {
    fn write(&mut self, data: &[u8]) -> io::Result<usize> {
        let count = data.len().min(MAX_FRAME - self.bytes.len());
        self.bytes.extend_from_slice(&data[..count]);
        self.truncated |= count != data.len();
        Ok(data.len())
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn reply(message: &str, error: bool) -> Value {
    json!({"content":[{"type":"text","text":message}],"isError":error})
}

fn execute(dir: &Path, tool: &str, args: &Value) -> Value {
    let Some(call) = Call::parse_tool(tool, args) else {
        return reply("Invalid computer command.", true);
    };
    let Ok(reference) = take(dir, &call) else {
        return reply(
            "No current provider approval for this computer command. No command was sent.",
            true,
        );
    };
    let Some(turn) = Path::new(&reference.executable).parent() else {
        return reply("This computer selection expired.", true);
    };
    let mut args = vec![call.operation.into(), reference.alias];
    if call.operation == "exec" {
        args.push("--".into());
    }
    args.extend(call.argv);
    let (mut stdout, mut stderr) = (Output::default(), Output::default());
    match runtime().block_on(invoke(turn, &args, &mut stdout, &mut stderr)) {
        Err(e) => reply(&e.to_string(), true),
        Ok(code) => reply(
            &json!({
                "exit":code,"stdout":String::from_utf8_lossy(&stdout.bytes),
                "stderr":String::from_utf8_lossy(&stderr.bytes),
                "truncated":stdout.truncated || stderr.truncated
            })
            .to_string(),
            code != 0,
        ),
    }
}

pub(super) fn request(dir: &Path, msg: &Value) -> Option<Value> {
    let id = msg.get("id")?.clone();
    let params = &msg["params"];
    let result = match msg["method"].as_str()? {
        "initialize" => json!({
            "protocolVersion":"2025-06-18", "capabilities":{"tools":{}},
            "serverInfo":{"name":"PuppyOne Computer","version":env!("CARGO_PKG_VERSION")}
        }),
        "ping" => json!({}),
        "tools/list" => json!({"tools":[{
            "name":TOOL,
            "description":"Run a program in the shared project on the computer explicitly selected with @ for this turn. Use only when this turn includes a computer selection. Pass a program and separate arguments.",
            "inputSchema":{"type":"object","additionalProperties":false,"required":["computer","argv"],"properties":{
                "computer":{"type":"string","description":"Selected computer alias without @"},
                "argv":{"type":"array","minItems":1,"maxItems":128,"items":{"type":"string"}}
            }}
        },{
            "name":FILES,
            "description":"Read files on the computer selected with @ this turn. Use folders first to discover authorized labels, list with an exact folder label, or read with a label and a relative UTF-8 file path. No shell access.",
            "inputSchema":{"type":"object","additionalProperties":false,"required":["computer","operation"],"properties":{
                "computer":{"type":"string"},"operation":{"type":"string","enum":["folders","list","read"]},
                "folder":{"type":"string"},"path":{"type":"string"}
            }}
        }]}),
        "tools/call" if params["name"] == TOOL || params["name"] == FILES => {
            execute(dir, params["name"].as_str()?, &params["arguments"])
        }
        _ => {
            return Some(
                json!({"jsonrpc":"2.0","id":id,"error":{"code":-32601,"message":"Unknown method or tool"}}),
            );
        }
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":result}))
}

pub(super) fn run(dir: PathBuf) -> io::Result<()> {
    let suffix = dir
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix(PREFIX));
    if !suffix.is_some_and(|s| s.len() == 20 && s.bytes().all(|b| b.is_ascii_alphanumeric()))
        || !dir.symlink_metadata()?.is_dir()
        || canonical_user_path(dir.parent().ok_or(io::ErrorKind::InvalidInput)?)?
            != canonical_user_path(&std::env::temp_dir())?
    {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut input = io::stdin().lock();
    let mut output = io::stdout().lock();
    loop {
        let mut line = Vec::new();
        let n = input
            .by_ref()
            .take(MAX_FRAME as u64)
            .read_until(b'\n', &mut line)?;
        if n == 0 {
            return Ok(());
        }
        if n == MAX_FRAME {
            return Err(io::ErrorKind::InvalidData.into());
        }
        let msg: Value = serde_json::from_slice(&line)?;
        if let Some(response) = request(&dir, &msg) {
            writeln!(output, "{response}")?;
            output.flush()?;
        }
    }
}
