/**
 * Output for the local commands. With --json there is exactly one JSON
 * document on stdout, for success and failure alike. Without it, results go
 * to stdout and errors to stderr as `Error:` and `Hint:` lines.
 */
export function createOutput({ json = false, stdout = process.stdout, stderr = process.stderr } = {}) {
  return {
    json,

    success(lines, payload) {
      if (json) stdout.write(`${JSON.stringify({ success: true, ...payload }, null, 2)}\n`);
      else for (const line of lines) stdout.write(`${line}\n`);
    },

    failure(error, payload = {}) {
      if (json) {
        stdout.write(`${JSON.stringify({ success: false, ...errorEnvelope(error), ...payload }, null, 2)}\n`);
        return;
      }
      stderr.write(`Error: ${error.message}\n`);
      if (error.hint) stderr.write(`Hint: ${error.hint}\n`);
    },

    /** A report that is printed the same way whether or not it found problems. */
    report(lines, payload) {
      if (json) stdout.write(`${JSON.stringify(payload, null, 2)}\n`);
      else for (const line of lines) stdout.write(`${line}\n`);
    },
  };
}

export function errorEnvelope(error) {
  return {
    error: {
      code: error.code,
      message: error.message,
      ...(error.path ? { path: error.path } : {}),
    },
    ...(error.hint ? { hint: error.hint } : {}),
    ...(error.url ? { url: error.url } : {}),
  };
}
