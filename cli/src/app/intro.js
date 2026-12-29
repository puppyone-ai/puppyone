import { access, mkdir, writeFile } from "node:fs/promises";
import path from "node:path";

import { showBanner } from "../banner.js";
import { CONFIG_DIR } from "../config.js";
import { version } from "../version.js";

const INTRO_ENV = "PUPPYONE_INTRO";
const INTRO_TAGLINE = "Opening PuppyOne";

export async function showIntro({
  environment = process.env,
  mode = "auto",
  showBannerImpl = showBanner,
  stateDirectory = CONFIG_DIR,
  stdout = process.stdout,
  versionNumber = version,
} = {}) {
  if (!stdout?.isTTY) return false;

  const resolvedMode = resolveIntroMode(mode, environment[INTRO_ENV]);
  if (resolvedMode === "never") return false;

  const markerPath = path.join(
    stateDirectory,
    `.intro-${sanitizeVersion(versionNumber)}`,
  );
  if (resolvedMode === "once" && await fileExists(markerPath)) {
    return false;
  }

  let displayed;
  try {
    displayed = await showBannerImpl({
      stdout,
      tagline: INTRO_TAGLINE,
    });
  } catch {
    return false;
  }
  if (displayed === false) return false;

  await rememberIntro(markerPath, versionNumber);
  return true;
}

function resolveIntroMode(mode, configuredMode) {
  if (mode === "always" || mode === "never" || mode === "once") return mode;

  const normalized = String(configuredMode || "").trim().toLowerCase();
  if (["always", "1", "true", "on"].includes(normalized)) return "always";
  if (["never", "0", "false", "off"].includes(normalized)) return "never";
  return "once";
}

function sanitizeVersion(value) {
  return String(value || "unknown").replace(/[^0-9A-Za-z._-]/g, "_");
}

async function fileExists(filename) {
  try {
    await access(filename);
    return true;
  } catch {
    return false;
  }
}

async function rememberIntro(markerPath, versionNumber) {
  try {
    await mkdir(path.dirname(markerPath), { recursive: true, mode: 0o700 });
    await writeFile(
      markerPath,
      `${JSON.stringify({
        shownAt: new Date().toISOString(),
        version: versionNumber,
      })}\n`,
      { mode: 0o600 },
    );
  } catch {
    // Branding must never prevent PuppyOne from opening.
  }
}
