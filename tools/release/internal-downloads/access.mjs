// Operator command. Never sends the bearer credential to Wrangler or stdout.
import { randomBytes, createHash } from "node:crypto";
import { writeFileSync } from "node:fs";
import { execFileSync } from "node:child_process";

const bucket = "puppyone-desktop-internal/_access/";
const [op, arg, recipient] = process.argv.slice(2);
const ci = op === "rotate-ci" && ["desktop-internal-read", "desktop-internal", "desktop-signing"].includes(arg);
if (ci || (op === "issue" && arg && recipient)) {
  const token = randomBytes(32).toString("hex");
  const id = createHash("sha256").update(token).digest("hex");
  const expiresAt = Date.now() + (ci ? 365 : 7) * 86400000;
  if (!ci) writeFileSync(arg, token, { mode: 0o600, flag: "wx" });
  execFileSync("wrangler", ["r2", "object", "put", bucket + id, "--remote", "--pipe", "--content-type", "application/json"],
    { input: JSON.stringify({ recipient: ci ? "GitHub Actions " + arg : recipient, expiresAt }) });
  console.log("Read grant", id, "expires", new Date(expiresAt).toISOString());
  if (ci) {
    execFileSync("gh", ["secret", "set", "PUPPYONE_INTERNAL_RELEASE_TOKEN", "--repo", "puppyone-ai/puppyone",
      "--env", arg], { input: token });
  }
} else if (op === "revoke" && /^[0-9a-f]{64}$/.test(arg)) {
  execFileSync("wrangler", ["r2", "object", "delete", bucket + arg, "--remote"]);
  console.log("Revoked", arg);
} else {
  throw new Error("Use issue <private-token-file> <recipient> or rotate-ci <environment> or revoke <grant-id>");
}
