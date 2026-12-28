//! OS command resolution for the managed cloud image only.
use super::steward::Runner;

/// This computer's `npm`, run as the Server's own user.
pub struct Npm;

impl Runner for Npm {
    fn run(&self, command: &[String]) -> Result<String, String> {
        let (program, args) = command.split_first().ok_or("an empty command")?;
        let mut cmd = crate::platform::process::tool_command(program, args);
        let output = cmd
            .env("npm_config_update_notifier", "false")
            .env("npm_config_fund", "false")
            .stdin(std::process::Stdio::null())
            .output()
            .map_err(|e| format!("{program}: {e}"))?;
        if output.status.success() {
            return Ok(String::from_utf8_lossy(&output.stdout).into_owned());
        }
        let error = String::from_utf8_lossy(&output.stderr);
        let error = error.trim();
        let tail = &error[error.floor_char_boundary(error.len().saturating_sub(400))..];
        let step = args.first().map_or("", String::as_str);
        let status = output.status;
        Err(format!("{program} {step} failed ({status}): {tail}"))
    }
}
