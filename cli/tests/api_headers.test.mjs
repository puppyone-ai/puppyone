import assert from "node:assert/strict";

import { createAccessKeyClient, ApiError } from "../src/api.js";
import { REPOSITORY_CONTRACT_VERSION } from "../src/repository-contract.js";

const API_URL = "https://api.example.test";
const ACCESS_KEY = "cli_test_key";

const realFetch = globalThis.fetch;
const captured = [];

// The Cloud envelope is `{ code, message, data }` with `code === 0`
// meaning success; `request` rejects anything else.
function stubFetch({ status = 200, payload = { code: 0, message: "ok", data: {} } } = {}) {
  globalThis.fetch = async (url, options = {}) => {
    captured.push({ url: String(url), options });
    return {
      ok: status >= 200 && status < 300,
      status,
      headers: { get: () => "application/json" },
      async text() {
        return JSON.stringify(payload);
      },
      async json() {
        return payload;
      },
    };
  };
}

function lastRequest() {
  assert.ok(captured.length > 0, "expected at least one fetch call");
  return captured[captured.length - 1];
}

// `collectOpts` walks a commander command; a bare object is enough here.
const cmd = { opts: () => ({}), parent: null };

// ── Every request carries the repository-contract header ───────────
{
  captured.length = 0;
  stubFetch();
  const client = createAccessKeyClient(ACCESS_KEY, cmd, API_URL);
  await client.get("/ap-fs/ls", { path: "" });

  const { options } = lastRequest();
  assert.equal(
    options.headers["X-PuppyOne-Repository-Contract"],
    REPOSITORY_CONTRACT_VERSION,
    "repository-contract header missing; backend resolution will reject v2 scopes",
  );
}

// ── The access key travels in a header, never in the URL ───────────
{
  captured.length = 0;
  stubFetch();
  const client = createAccessKeyClient(ACCESS_KEY, cmd, API_URL);
  await client.get("/ap-fs/ls", { path: "notes" });

  const { url, options } = lastRequest();
  assert.equal(options.headers["X-Access-Key"], ACCESS_KEY);
  assert.equal(url.includes(ACCESS_KEY), false, "access key leaked into the URL");
  assert.equal(url.includes("api_key="), false);
  assert.equal(url.includes("access_key="), false);
}

// ── Client kind is reported and overridable ────────────────────────
{
  captured.length = 0;
  stubFetch();
  await createAccessKeyClient(ACCESS_KEY, cmd, API_URL).get("/ap-fs/ls");
  assert.ok(lastRequest().options.headers["X-Puppy-Client"]);

  captured.length = 0;
  stubFetch();
  await createAccessKeyClient(ACCESS_KEY, cmd, API_URL, {
    clientKind: "desktop",
  }).get("/ap-fs/ls");
  assert.equal(lastRequest().options.headers["X-Puppy-Client"], "desktop");
}

// ── Headers are present on writes as well as reads ─────────────────
{
  for (const method of ["post", "put", "patch"]) {
    captured.length = 0;
    stubFetch();
    const client = createAccessKeyClient(ACCESS_KEY, cmd, API_URL);
    await client[method]("/ap-fs/write", { path: "a.md", content: "x" });

    const { options } = lastRequest();
    assert.equal(options.method, method.toUpperCase());
    assert.equal(
      options.headers["X-PuppyOne-Repository-Contract"],
      REPOSITORY_CONTRACT_VERSION,
      `${method} is missing the repository-contract header`,
    );
    assert.equal(options.headers["Content-Type"], "application/json");
  }
}

// ── Query parameters are encoded, not concatenated ─────────────────
{
  captured.length = 0;
  stubFetch();
  const client = createAccessKeyClient(ACCESS_KEY, cmd, API_URL);
  await client.get("/ap-fs/ls", { path: "notes/a b&c", include_hidden: true });

  const { url } = lastRequest();
  assert.equal(url.includes(" "), false, "unencoded space in query string");
  assert.ok(url.includes("include_hidden=true"));
}

// ── A missing access key fails fast with a typed error ─────────────
{
  assert.throws(
    () => createAccessKeyClient("", cmd, API_URL),
    (error) => error instanceof ApiError && error.code === "MISSING_KEY",
  );
}

globalThis.fetch = realFetch;

console.log("api header contract: ok");
