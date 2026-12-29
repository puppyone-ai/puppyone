import { lstat } from "node:fs/promises";
import net from "node:net";

import { errors } from "./errors.js";

/** Nothing is listening at the endpoint: PuppyOne is not running there. */
export class EndpointUnavailable extends Error {
  constructor(endpoint, reason) {
    super(`PuppyOne is not listening at ${endpoint}: ${reason}`);
    this.name = "EndpointUnavailable";
  }
}

const UNAVAILABLE_CODES = new Set(["ENOENT", "ECONNREFUSED", "ENOTSOCK", "ENOTDIR", "EACCES"]);

/**
 * Sends one request and reads one response. The endpoint must be a socket
 * owned by this user; anything else counts as nobody listening.
 */
export async function sendRequest(endpoint, payload, {
  timeoutMs,
  uid = typeof process.getuid === "function" ? process.getuid() : null,
  connect = net.connect,
} = {}) {
  await assertOwnedSocket(endpoint, uid);
  return new Promise((resolve, reject) => {
    const socket = connect(endpoint);
    let data = "";
    let settled = false;
    let connected = false;
    const finish = (error, value) => {
      if (settled) return;
      settled = true;
      clearTimeout(timer);
      socket.destroy();
      if (error) reject(error);
      else resolve(value);
    };
    const timer = setTimeout(() => finish(errors.appTimeout()), timeoutMs);
    socket.setEncoding("utf8");
    socket.on("connect", () => {
      connected = true;
      socket.write(`${JSON.stringify(payload)}\n`);
    });
    socket.on("data", (chunk) => {
      data += chunk;
      const newline = data.indexOf("\n");
      if (newline !== -1) parse(data.slice(0, newline));
    });
    socket.on("end", () => parse(data));
    socket.on("error", (error) => {
      if (!connected && UNAVAILABLE_CODES.has(error.code)) finish(new EndpointUnavailable(endpoint, error.code));
      else finish(errors.appError(error.message));
    });
    socket.on("close", () => finish(errors.appError("the connection closed without an answer")));

    function parse(line) {
      if (!line.trim()) return;
      try {
        const value = JSON.parse(line);
        if (!value || typeof value !== "object" || Array.isArray(value)) throw new Error("not an object");
        finish(null, value);
      } catch {
        finish(errors.appError("the answer is not JSON"));
      }
    }
  });
}

async function assertOwnedSocket(endpoint, uid) {
  let stats;
  try {
    stats = await lstat(endpoint);
  } catch (error) {
    throw new EndpointUnavailable(endpoint, error.code ?? "missing");
  }
  if (!stats.isSocket()) throw new EndpointUnavailable(endpoint, "not a socket");
  if (uid !== null && stats.uid !== uid) throw new EndpointUnavailable(endpoint, "owned by another user");
}
