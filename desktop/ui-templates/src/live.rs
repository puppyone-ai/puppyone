//! v4 adds a content-addressed, import-free guest to a v3 snapshot.
//! Only the worker process instantiates a module. The parent checks the result again.
use crate::bundle::{Adaptive, PAIR_LIMIT};
use puppyone_ui::{Input, Scene};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
pub const MAX_MODULE: usize = 2 * 1024 * 1024;
pub const MAX_MANIFEST: usize = PAIR_LIMIT + 2048;
const MAX_OUTPUT: usize = 2 * 1024 * 1024;
const MAX_INPUT: usize = 512 * 1024;
const FLAG: &str = "--puppyone-template-worker-v1";
#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Package {
    schema_version: u8,
    sdk: u16,
    permissions: Vec<String>,
    pub digest: String,
    pub base: Adaptive,
}
impl Package {
    pub fn wrap(bytes: &[u8], id: &str, module: &[u8]) -> Result<Vec<u8>, String> {
        let base = Adaptive::parse(bytes, id)?;
        let p = Self {
            schema_version: 4,
            sdk: 1,
            permissions: vec!["visible-session-navigation".into()],
            digest: blake3::hash(module).to_hex().to_string(),
            base,
        };
        p.verify(module)?;
        serde_json::to_vec(&p).map_err(err)
    }
    pub fn parse(bytes: &[u8], id: &str) -> Result<Self, String> {
        if bytes.len() > MAX_MANIFEST {
            return Err("oversized live package".into());
        }
        let p: Self = serde_json::from_slice(bytes).map_err(err)?;
        if p.schema_version != 4
            || p.sdk != 1
            || p.permissions != ["visible-session-navigation"]
            || blake3::Hash::from_hex(&p.digest).is_err()
        {
            return Err("unsupported template ABI or permissions".into());
        }
        Adaptive::parse(&serde_json::to_vec(&p.base).map_err(err)?, id)?;
        Ok(p)
    }
    pub fn module_name(&self) -> String {
        format!("{}.wasm", self.digest)
    }
    pub fn verify(&self, bytes: &[u8]) -> Result<(), String> {
        if bytes.len() > MAX_MODULE
            || !bytes.starts_with(b"\0asm\x01\0\0\0")
            || blake3::hash(bytes).to_hex().as_str() != self.digest
        {
            return Err("missing, damaged or oversized view module".into());
        }
        Ok(())
    }
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

pub fn worker_requested() -> bool {
    std::env::args_os().nth(1).is_some_and(|s| s == FLAG)
}
/// Call before initializing GPUI, storage, networking or any per-user services.
pub fn worker_main() -> ! {
    match handle() {
        Ok(bytes) => {
            if std::io::stdout().write_all(&bytes).is_ok() {
                std::process::exit(0)
            }
        }
        Err(e) => eprintln!("view: {e}"),
    }
    std::process::exit(1)
}
fn handle() -> Result<Vec<u8>, String> {
    let mut reader = std::io::stdin().lock();
    let mut n = [0; 4];
    reader.read_exact(&mut n).map_err(err)?;
    let len = u32::from_le_bytes(n) as usize;
    if len > MAX_MODULE {
        return Err("module too large".into());
    }
    let mut bytes = vec![0; len];
    reader.read_exact(&mut bytes).map_err(err)?;
    let mut data = vec![];
    reader
        .take(MAX_INPUT as u64 + 1)
        .read_to_end(&mut data)
        .map_err(err)?;
    if data.len() > MAX_INPUT {
        return Err("input too large".into());
    }
    if std::env::args_os().nth(2).is_some_and(|v| v == "signature") {
        let name = std::str::from_utf8(&data).map_err(err)?;
        let entry = crate::source::live_entry(std::path::Path::new(name), &bytes)?;
        return Ok(entry.unwrap_or_default().as_bytes().to_vec());
    }
    use wasmi::{Config, Engine, Linker, Module, Store, StoreLimitsBuilder};
    let mut config = Config::default();
    config.consume_fuel(true);
    let engine = Engine::new(&config);
    let module = Module::new(&engine, bytes.as_slice()).map_err(err)?;
    if module.imports().next().is_some() {
        return Err("view imports are not permitted".into());
    }
    let limits = StoreLimitsBuilder::new()
        .instances(1)
        .memories(1)
        .tables(1)
        .memory_size(32 << 20)
        .table_elements(4096)
        .build();
    let mut store = Store::new(&engine, limits);
    store.limiter(|l| l);
    store.set_fuel(60_000_000).map_err(err)?;
    let instance = Linker::new(&engine)
        .instantiate(&mut store, &module)
        .map_err(err)?
        .ensure_no_start(&mut store)
        .map_err(err)?;
    // SDK 1 modules reject unknown fields. Negotiate on the actual module
    // export, never on a user-supplied manifest or a byte substring.
    if instance.get_export(&store, "puppyone_colors_v1").is_none() {
        let mut value: serde_json::Value = serde_json::from_slice(&data).map_err(err)?;
        if let Some(fields) = value.as_object_mut()
            && fields.remove("colors").is_some()
        {
            data = serde_json::to_vec(&value).map_err(err)?;
        }
    }
    let mem = instance
        .get_memory(&store, "memory")
        .ok_or("view missing memory")?;
    let alloc = instance
        .get_typed_func::<u32, u32>(&store, "alloc")
        .map_err(err)?;
    let render = instance
        .get_typed_func::<(u32, u32), u64>(&store, "render")
        .map_err(err)?;
    let ptr = alloc.call(&mut store, data.len() as u32).map_err(err)?;
    mem.write(&mut store, ptr as usize, &data).map_err(err)?;
    let pair = render
        .call(&mut store, (ptr, data.len() as u32))
        .map_err(err)?;
    let len = (pair as u32) as usize;
    if len > MAX_OUTPUT {
        return Err("view result too large".into());
    }
    let mut out = vec![0; len];
    mem.read(&store, (pair >> 32) as usize, &mut out)
        .map_err(err)?;
    Ok(out)
}

pub(crate) fn exchange(
    mut cmd: Command,
    op: &str,
    module: &[u8],
    input: &[u8],
) -> Result<Vec<u8>, String> {
    if module.len() > MAX_MODULE || input.len() > MAX_INPUT {
        return Err("view input exceeds limits".into());
    }
    cmd.arg(FLAG)
        .arg(op)
        .env_clear()
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    if let Some(dir) = std::env::var_os("SystemRoot") {
        cmd.env("SystemRoot", dir);
    }
    let mut child = cmd.spawn().map_err(err)?;
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap().take(MAX_OUTPUT as u64 + 1);
    let mut stderr = child.stderr.take().unwrap().take(4096);
    let mut output = vec![];

    thread::scope(|scope| -> Result<(), String> {
        let writer = scope.spawn(move || -> std::io::Result<()> {
            stdin.write_all(&(module.len() as u32).to_le_bytes())?;
            stdin.write_all(module)?;
            stdin.write_all(input)
        });
        let read = scope.spawn(|| stdout.read_to_end(&mut output));
        let diag = scope.spawn(move || {
            let mut reason = vec![];
            stderr.read_to_end(&mut reason).map(|_| reason)
        });
        let deadline = Instant::now() + Duration::from_secs(3);
        let status = loop {
            match child.try_wait() {
                Ok(Some(s)) => break s,
                Ok(None) if Instant::now() < deadline => thread::sleep(Duration::from_millis(3)),
                _ => {
                    let _ = child.kill();
                    let _ = child.wait();
                    return Err("view worker timed out".into());
                }
            }
        };
        let reason = diag
            .join()
            .map_err(|_| "worker diagnostic error")?
            .map_err(err)?;
        if !status.success() {
            return Err(format!(
                "view worker failed ({status}) {}",
                String::from_utf8_lossy(&reason)
            ));
        }
        writer
            .join()
            .map_err(|_| "worker input error")?
            .map_err(err)?;
        read.join()
            .map_err(|_| "worker output error")?
            .map_err(err)?;
        Ok(())
    })?;
    if output.len() > MAX_OUTPUT {
        return Err("oversized scene".into());
    }
    Ok(output)
}

pub fn evaluate(cmd: Command, module: &[u8], data: &Input) -> Result<Scene, String> {
    let output = exchange(
        cmd,
        "render",
        module,
        &serde_json::to_vec(data).map_err(err)?,
    )?;
    let scene: Scene = serde_json::from_slice(&output).map_err(err)?;
    scene.validate(data)?;
    Ok(scene)
}
