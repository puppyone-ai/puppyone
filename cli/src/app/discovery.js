import { homedir } from "node:os";
import path from "node:path";

import { APP_BUNDLE_ID, APP_BUNDLE_NAME, INFO_PLIST_KEYS } from "./contract.js";

const PLUTIL = "/usr/bin/plutil";

export function defaultApplicationDirectories(homeDirectory = homedir()) {
  return ["/Applications", path.join(homeDirectory, "Applications")];
}

/**
 * What an app bundle says about itself, including what `puppyone open` may
 * ask of it. Null when the path is not an app bundle.
 */
export async function readAppDeclaration(appPath, runCommand) {
  const plistPath = path.join(appPath, "Contents", "Info.plist");
  const info = await readPlist(plistPath, runCommand);
  if (!info || typeof info.CFBundleIdentifier !== "string") return null;
  const extensions = info[INFO_PLIST_KEYS.openExtensions];
  return {
    path: appPath,
    bundleId: info.CFBundleIdentifier,
    name: stringOrNull(info.CFBundleDisplayName) ?? stringOrNull(info.CFBundleName) ?? path.basename(appPath, ".app"),
    version: stringOrNull(info.CFBundleShortVersionString),
    protocol: Number.isInteger(info[INFO_PLIST_KEYS.protocol]) ? info[INFO_PLIST_KEYS.protocol] : null,
    userDataName: stringOrNull(info[INFO_PLIST_KEYS.userDataName]),
    openExtensions: Array.isArray(extensions)
      ? extensions.filter((value) => typeof value === "string").map((value) => value.toLowerCase())
      : null,
    openMaxBytes: Number.isSafeInteger(info[INFO_PLIST_KEYS.openMaxBytes]) ? info[INFO_PLIST_KEYS.openMaxBytes] : null,
  };
}

/**
 * The PuppyOne to talk to. PUPPYONE_APP_PATH, set by the PuppyOne terminal,
 * names the hosting app of any channel. Otherwise only the stable app in an
 * Applications folder counts.
 */
export async function findApp({ environment, applicationDirectories, runCommand }) {
  const named = environment.PUPPYONE_APP_PATH;
  if (named) {
    const declaration = await readAppDeclaration(path.resolve(named), runCommand);
    if (declaration) return declaration;
  }
  for (const directory of applicationDirectories) {
    const declaration = await readAppDeclaration(path.join(directory, APP_BUNDLE_NAME), runCommand);
    if (declaration?.bundleId === APP_BUNDLE_ID) return declaration;
  }
  return null;
}

async function readPlist(plistPath, runCommand) {
  const whole = await runCommand(PLUTIL, ["-convert", "json", "-o", "-", plistPath]);
  if (whole.code === 0) {
    try {
      return JSON.parse(whole.stdout);
    } catch {
      // Fall through to reading the keys one by one.
    }
  }
  // A plist holding dates or data cannot become JSON as a whole.
  const info = {};
  for (const key of [
    "CFBundleIdentifier",
    "CFBundleDisplayName",
    "CFBundleName",
    "CFBundleShortVersionString",
    ...Object.values(INFO_PLIST_KEYS),
  ]) {
    const result = await runCommand(PLUTIL, ["-extract", key, "json", "-o", "-", plistPath]);
    if (result.code !== 0) continue;
    try {
      info[key] = JSON.parse(result.stdout);
    } catch {
      // A key that does not convert is treated as absent.
    }
  }
  return Object.keys(info).length > 0 ? info : null;
}

function stringOrNull(value) {
  return typeof value === "string" && value ? value : null;
}
