import { execFile } from "node:child_process";
import fs from "node:fs/promises";
import path from "node:path";
import { promisify } from "node:util";
import plistPackage from "plist";
import {
  assertDesktopBuildInfo,
  getDesktopBuildChannelPolicy,
  toDesktopReleaseIdentity,
} from "../../shared/desktop-build-identity.mjs";
import { resolveDesktopApplicationIdentity } from "../../shared/desktop/application-identity.mjs";
import { getDesktopTargetDefinition } from "../desktop/targets/target-manifest.mjs";

import { verifyMacosAppIcon } from "../desktop/build/macos-app-icon.mjs";

const run = promisify(execFile);

function verifyComputerRollout(identity, stamped) {
  if (Object.hasOwn(identity, "personalComputersEnabled")
    && identity.personalComputersEnabled !== stamped?.personalComputersEnabled) {
    throw new Error("Packaged executable differs from the personal computer rollout in Build Identity.");
  }
}
const { parse: parsePlist } = plistPackage;

export async function verifyPackagedDesktopBuild({
  releaseDirectory,
  buildInfo,
  target = "macos-arm64",
  windowsSigningMode = "authenticode",
  readExecutableIdentity = defaultReadExecutableIdentity,
}) {
  const identity = assertDesktopBuildInfo(buildInfo);
  const targetDefinition = getDesktopTargetDefinition(target);
  if (targetDefinition.platform === "windows") {
    return verifyPackagedWindowsBuild({
      releaseDirectory,
      identity,
      target: targetDefinition,
      windowsSigningMode,
      readExecutableIdentity,
    });
  }
  if (targetDefinition.platform !== "macos") {
    throw new Error(`Packaged Build Identity verification is not implemented for ${targetDefinition.id}.`);
  }
  const policy = getDesktopBuildChannelPolicy(identity.channel);
  const entries = await collectReleaseEntries(releaseDirectory);
  const applications = entries.filter((entry) => entry.type === "directory" && entry.path.endsWith(".app"));
  if (applications.length === 0) {
    throw new Error("No packaged macOS application was found for Build Identity verification.");
  }

  for (const application of applications) {
    const applicationBundleName = path.basename(application.path);
    const expectedApplicationBundleName = `${policy.applicationName}.app`;
    if (applicationBundleName.toLocaleLowerCase("en-US")
      !== expectedApplicationBundleName.toLocaleLowerCase("en-US")) {
      throw new Error(
        `Packaged app ${applicationBundleName} must be named ${expectedApplicationBundleName}, ignoring case.`,
      );
    }
    const resourcesDirectory = path.join(application.path, "Contents", "Resources");
    const embeddedBuildInfo = assertDesktopBuildInfo(JSON.parse(
      await fs.readFile(path.join(resourcesDirectory, "build-info.json"), "utf8"),
    ));
    if (JSON.stringify(embeddedBuildInfo) !== JSON.stringify(identity)) {
      throw new Error(`${path.basename(application.path)} embeds a different Build Identity.`);
    }

    const plist = parsePlist(
      await fs.readFile(path.join(application.path, "Contents", "Info.plist"), "utf8"),
    );
    const expectedPlist = {
      CFBundleIdentifier: policy.applicationId,
      CFBundleName: policy.applicationName,
      CFBundleDisplayName: policy.applicationName,
      CFBundleShortVersionString: identity.baseVersion,
      CFBundleVersion: identity.platformBuildNumber ?? identity.baseVersion,
    };
    for (const [key, expected] of Object.entries(expectedPlist)) {
      if (String(plist[key] ?? "") !== expected) {
        throw new Error(
          `${path.basename(application.path)} ${key} must be ${expected}; received ${String(plist[key])}.`,
        );
      }
    }

    await verifyMacosAppIcon(application.path);

    if (embeddedBuildInfo.runtime === "gpui") {
      const executableName = String(plist.CFBundleExecutable ?? "puppy-one-rust");
      const executablePath = path.join(application.path, "Contents", "MacOS", executableName);
      const { stdout } = await run(executablePath, ["--puppyone-build-identity"]);
      const stamped = JSON.parse(stdout);
      verifyComputerRollout(identity, stamped);
      if (stamped.runtime !== "gpui") {
        throw new Error(`${path.basename(application.path)} executable did not report gpui runtime.`);
      }
      if (stamped.version !== identity.version || stamped.channel !== identity.channel) {
        throw new Error(
          `${path.basename(application.path)} executable identity ${stamped.channel} ${stamped.version} must equal ${identity.channel} ${identity.version}.`,
        );
      }
      if (stamped.commitSha !== identity.commitSha || stamped.buildId !== identity.buildId) {
        throw new Error(`${path.basename(application.path)} executable commit/buildId does not match Build Identity.`);
      }
      if (policy.updateFeedUrl) {
        if (stamped.updateFeedUrl !== policy.updateFeedUrl) {
          throw new Error(`${path.basename(application.path)} does not embed its canonical update feed.`);
        }
      } else if (stamped.updateFeedUrl && /desktop\/(?:internal|stable)\//.test(stamped.updateFeedUrl)) {
        throw new Error("Development builds must not embed an Internal or Stable update feed.");
      }
    } else {
      const { extractFile } = (await import("@electron/asar")).default;
      const applicationPackage = JSON.parse(
        extractFile(path.join(resourcesDirectory, "app.asar"), "package.json").toString("utf8"),
      );
      if (applicationPackage.version !== identity.version) {
        throw new Error(
          `${path.basename(application.path)} package version ${applicationPackage.version} must equal ${identity.version}.`,
        );
      }

      const updateConfigurationPath = path.join(resourcesDirectory, "app-update.yml");
      const updateConfiguration = await fs.readFile(updateConfigurationPath, "utf8").catch((error) => {
        if (error?.code === "ENOENT" && !policy.updateFeedUrl) return null;
        throw error;
      });
      if (policy.updateFeedUrl) {
        if (!updateConfiguration?.includes(`url: ${policy.updateFeedUrl}`)) {
          throw new Error(`${path.basename(application.path)} does not embed its canonical update feed.`);
        }
        if (!updateConfiguration.includes(`channel: ${policy.updateChannel}`)) {
          throw new Error(`${path.basename(application.path)} does not embed its canonical update channel.`);
        }
      } else if (updateConfiguration && /desktop\/(?:internal|stable)\//.test(updateConfiguration)) {
        throw new Error("Development builds must not embed an Internal or Stable update feed.");
      }
    }
  }

  const distributableFiles = entries.filter((entry) => (
    entry.type === "file" && (entry.path.endsWith(".dmg") || entry.path.endsWith(".zip"))
  ));
  for (const extension of [".dmg", ".zip"]) {
    const candidates = distributableFiles.filter((entry) => entry.path.endsWith(extension));
    if (candidates.length === 0) throw new Error(`No ${extension} artifact was produced.`);
    for (const candidate of candidates) {
      if (!path.basename(candidate.path).includes(`-${identity.version}-`)) {
        throw new Error(`${path.basename(candidate.path)} does not contain Build Identity version ${identity.version}.`);
      }
    }
  }

  const updaterMetadataName = policy.updateChannel
    ? `${policy.updateChannel}-mac.yml`
    : null;
  const updaterMetadata = entries.filter((entry) => (
    entry.type === "file" && path.basename(entry.path) === updaterMetadataName
  ));
  if (policy.updateFeedUrl) {
    if (updaterMetadata.length === 0) {
      throw new Error(`No ${updaterMetadataName} was produced for a published build.`);
    }
    for (const entry of updaterMetadata) {
      const source = await fs.readFile(entry.path, "utf8");
      if (!source.includes(`version: ${identity.version}`)) {
        throw new Error(`${updaterMetadataName} version does not match Build Identity.`);
      }
    }
  }

  return Object.freeze({
    applications: applications.map((entry) => entry.path),
    distributables: distributableFiles.map((entry) => entry.path),
    updaterMetadata: updaterMetadata.map((entry) => entry.path),
  });
}

async function defaultReadExecutableIdentity(executablePath) {
  const { stdout } = await run(executablePath, ["--puppyone-build-identity"]);
  return JSON.parse(stdout);
}

async function verifyPackagedWindowsBuild({
  releaseDirectory,
  identity,
  target,
  windowsSigningMode,
  readExecutableIdentity,
}) {
  if (!["authenticode", "unsigned"].includes(windowsSigningMode)) {
    throw new Error(`Unsupported Windows signing mode: ${String(windowsSigningMode)}.`);
  }
  const application = resolveDesktopApplicationIdentity({
    releaseIdentity: toDesktopReleaseIdentity(identity),
    target,
  });
  const entries = await collectReleaseEntries(releaseDirectory);
  const stageDirectories = entries.filter((entry) => (
    entry.type === "directory" && path.basename(entry.path).toLowerCase() === "stage"
  ));
  const unpackedDirectories = entries.filter((entry) => (
    entry.type === "directory" && path.basename(entry.path).toLowerCase() === "win-unpacked"
  ));
  const isGpui = identity.runtime === "gpui"
    || (stageDirectories.length === 1 && unpackedDirectories.length === 0);

  let applicationDirectory;
  if (isGpui) {
    if (stageDirectories.length !== 1) {
      throw new Error(`Expected one stage application directory for Windows GPUI; received ${stageDirectories.length}.`);
    }
    applicationDirectory = stageDirectories[0].path;
    const executablePath = path.join(applicationDirectory, "puppy-one-rust.exe");
    const executableStats = await fs.stat(executablePath).catch((error) => {
      if (error?.code === "ENOENT") return null;
      throw error;
    });
    if (!executableStats?.isFile()) {
      throw new Error("Packaged Windows GPUI application must contain puppy-one-rust.exe.");
    }
    const pdfiumPath = path.join(applicationDirectory, "pdfium.dll");
    const pdfiumStats = await fs.stat(pdfiumPath).catch((error) => {
      if (error?.code === "ENOENT") return null;
      throw error;
    });
    if (!pdfiumStats?.isFile()) {
      throw new Error("Packaged Windows GPUI application must bundle pdfium.dll.");
    }

    const resourcesDirectory = path.join(applicationDirectory, "resources");
    const embeddedBuildInfo = assertDesktopBuildInfo(JSON.parse(
      await fs.readFile(path.join(resourcesDirectory, "build-info.json"), "utf8"),
    ));
    if (JSON.stringify(embeddedBuildInfo) !== JSON.stringify(identity)) {
      throw new Error("Packaged Windows application embeds a different Build Identity.");
    }
    if (embeddedBuildInfo.runtime !== "gpui") {
      throw new Error("Packaged Windows GPUI build-info.json must declare runtime gpui.");
    }
    const cloudConfig = JSON.parse(
      await fs.readFile(path.join(resourcesDirectory, "desktop-cloud.json"), "utf8"),
    );
    if (
      cloudConfig?.schemaVersion !== 1 ||
      typeof cloudConfig?.apiBase !== "string" ||
      typeof cloudConfig?.webOrigin !== "string"
    ) {
      throw new Error("Packaged Windows GPUI application must embed valid desktop-cloud.json.");
    }
    if (identity.channel === "stable" || identity.channel === "internal") {
      const expectedApiHost = identity.channel === "stable" ? "api.puppyone.ai" : "qubits-api.puppyone.ai";
      const expectedWebHost = identity.channel === "stable" ? "try.puppyone.ai" : "qubits-try.puppyone.ai";
      if (new URL(cloudConfig.apiBase).hostname !== expectedApiHost) {
        throw new Error(
          `Packaged Windows GPUI desktop-cloud.json apiBase must point to ${expectedApiHost}.`,
        );
      }
      if (new URL(cloudConfig.webOrigin).hostname !== expectedWebHost) {
        throw new Error(
          `Packaged Windows GPUI desktop-cloud.json webOrigin must point to ${expectedWebHost}.`,
        );
      }
    }

    const stamped = await readExecutableIdentity(executablePath);
    verifyComputerRollout(identity, stamped);
    if (stamped?.runtime !== "gpui") {
      throw new Error("Packaged Windows GPUI executable did not report gpui runtime.");
    }
    if (stamped.version !== identity.version || stamped.channel !== identity.channel) {
      throw new Error(
        `Packaged Windows GPUI executable identity ${stamped.channel} ${stamped.version} must equal ${identity.channel} ${identity.version}.`,
      );
    }
    if (stamped.commitSha !== identity.commitSha || stamped.buildId !== identity.buildId) {
      throw new Error("Packaged Windows GPUI executable commit/buildId does not match Build Identity.");
    }
    if (application.updateFeedUrl) {
      if (stamped.updateFeedUrl !== application.updateFeedUrl) {
        throw new Error("Packaged Windows application does not embed its canonical update feed.");
      }
    } else if (stamped.updateFeedUrl && /desktop\/(?:internal|stable)\//.test(stamped.updateFeedUrl)) {
      throw new Error("Development builds must not embed an Internal or Stable update feed.");
    }

    const portableZips = entries.filter((entry) => (
      entry.type === "file"
      && new RegExp(`-${escapeRegExp(identity.version)}-win-${target.arch}\\.zip$`, "i").test(path.basename(entry.path))
    ));
    if (portableZips.length === 0) {
      throw new Error(`No portable Windows ZIP archive was produced for ${identity.version}.`);
    }
  } else {
    if (unpackedDirectories.length !== 1) {
      throw new Error(`Expected one win-unpacked application; received ${unpackedDirectories.length}.`);
    }

    applicationDirectory = unpackedDirectories[0].path;
    const executablePath = path.join(applicationDirectory, `${application.applicationName}.exe`);
    const executableStats = await fs.stat(executablePath).catch((error) => {
      if (error?.code === "ENOENT") return null;
      throw error;
    });
    if (!executableStats?.isFile()) {
      throw new Error(`Packaged Windows application must contain ${application.applicationName}.exe.`);
    }

    const resourcesDirectory = path.join(applicationDirectory, "resources");
    const embeddedBuildInfo = assertDesktopBuildInfo(JSON.parse(
      await fs.readFile(path.join(resourcesDirectory, "build-info.json"), "utf8"),
    ));
    if (JSON.stringify(embeddedBuildInfo) !== JSON.stringify(identity)) {
      throw new Error("Packaged Windows application embeds a different Build Identity.");
    }
    const { extractFile } = (await import("@electron/asar")).default;
    const applicationPackage = JSON.parse(
      extractFile(path.join(resourcesDirectory, "app.asar"), "package.json").toString("utf8"),
    );
    if (applicationPackage.version !== identity.version) {
      throw new Error(
        `Packaged Windows application version ${applicationPackage.version} must equal ${identity.version}.`,
      );
    }

    const updateConfiguration = await fs.readFile(
      path.join(resourcesDirectory, "app-update.yml"),
      "utf8",
    ).catch((error) => {
      if (error?.code === "ENOENT" && !application.updateFeedUrl) return null;
      throw error;
    });
    if (application.updateFeedUrl) {
      if (!updateConfiguration?.includes(`url: ${application.updateFeedUrl}`)) {
        throw new Error("Packaged Windows application does not embed its canonical update feed.");
      }
      if (!updateConfiguration.includes(`channel: ${application.updateChannel}`)) {
        throw new Error("Packaged Windows application does not embed its canonical update channel.");
      }
      if (
        identity.channel === "stable"
        && windowsSigningMode === "authenticode"
        && !/^publisherName\s*:/m.test(updateConfiguration)
      ) {
        throw new Error("Packaged Stable Windows application does not pin its Authenticode publisher name.");
      }
      if (
        identity.channel === "stable"
        && windowsSigningMode === "unsigned"
        && /^publisherName\s*:/m.test(updateConfiguration)
      ) {
        throw new Error("Packaged unsigned Stable Windows application must not claim an Authenticode publisher name.");
      }
    } else if (updateConfiguration && /desktop\/(?:internal|stable)\//.test(updateConfiguration)) {
      throw new Error("Development builds must not embed an Internal or Stable update feed.");
    }
  }

  const installers = entries.filter((entry) => (
    entry.type === "file" && /-setup\.exe$/i.test(path.basename(entry.path))
  ));
  if (installers.length === 0) throw new Error("No NSIS setup executable was produced.");
  for (const installer of installers) {
    const name = path.basename(installer.path);
    if (!name.includes(`-${identity.version}-`) || !/-x64-setup\.exe$/i.test(name)) {
      throw new Error(`${name} must contain Build Identity version ${identity.version} and x64 architecture.`);
    }
  }

  const updaterMetadataName = application.updateChannel
    ? `${application.updateChannel}.yml`
    : null;
  const updaterMetadata = entries.filter((entry) => (
    entry.type === "file" && path.basename(entry.path) === updaterMetadataName
  ));
  if (application.updateFeedUrl) {
    if (updaterMetadata.length === 0) {
      throw new Error(`No ${updaterMetadataName} was produced for a published Windows build.`);
    }
    for (const entry of updaterMetadata) {
      const source = await fs.readFile(entry.path, "utf8");
      if (!source.includes(`version: ${identity.version}`)) {
        throw new Error(`${updaterMetadataName} version does not match Build Identity.`);
      }
      if (!source.includes(path.basename(installers[0].path))) {
        throw new Error(`${updaterMetadataName} does not reference the NSIS installer.`);
      }
    }
  }

  return Object.freeze({
    applications: [applicationDirectory],
    distributables: installers.map((entry) => entry.path),
    updaterMetadata: updaterMetadata.map((entry) => entry.path),
  });
}

function escapeRegExp(value) {
  return String(value).replace(/[.*+?^${}()|[\]\\]/g, "\\$&");
}

async function collectReleaseEntries(releaseDirectory) {
  const entries = [];
  const pending = [path.resolve(releaseDirectory)];
  while (pending.length > 0) {
    const current = pending.pop();
    const children = await fs.readdir(current, { withFileTypes: true });
    for (const child of children) {
      const childPath = path.join(current, child.name);
      const type = child.isDirectory() ? "directory" : child.isFile() ? "file" : "other";
      entries.push({ path: childPath, type });
      if (child.isDirectory() && !child.name.endsWith(".app")) pending.push(childPath);
    }
  }
  return entries;
}
