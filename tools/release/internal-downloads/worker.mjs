// No public origin fallback. Only the legacy Internal prefix is routed here.
// Credentials are 256 random bits. R2 stores only revocable, expiring digests
// outside the distribution namespace. Never put a token in a URL or a build.
const privateHeaders = { "Cache-Control": "private, no-store", "X-Content-Type-Options": "nosniff" };
function reject(status) {
  const headers = new Headers(privateHeaders);
  if (status === 401) headers.set("WWW-Authenticate", 'Bearer realm="PuppyOne Internal"');
  return new Response(null, { status, headers });
}

export default {
  async fetch(request, { INTERNAL }) {
    const { origin, pathname } = new URL(request.url);
    if (origin !== "https://downloads.puppyone.ai" || !pathname.startsWith("/desktop/internal/")) return reject(404);
    if (request.method !== "GET" && request.method !== "HEAD") return reject(405);
    const match = /^Bearer ([0-9a-f]{64})$/.exec(request.headers.get("Authorization") ?? "");
    if (!match) return reject(401);

    const digest = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(match[1]));
    const id = Array.from(new Uint8Array(digest), b => b.toString(16).padStart(2, "0")).join("");
    const grant = await INTERNAL.get("_access/" + id);
    if (!grant) return reject(401);
    const { expiresAt } = await grant.json();
    if (!Number.isSafeInteger(expiresAt) || expiresAt <= Date.now()) return reject(401);

    const key = pathname.slice(1);
    const head = request.method === "HEAD";
    const object = head ? await INTERNAL.head(key) : await INTERNAL.get(key, { range: request.headers });
    if (!object) return reject(404);
    const headers = new Headers();
    object.writeHttpMetadata(headers);
    for (const [name, value] of Object.entries(privateHeaders)) headers.set(name, value);
    headers.set("ETag", object.httpEtag);
    headers.set("Accept-Ranges", "bytes");
    const partial = !head && object.range && request.headers.has("Range");
    if (partial) {
      const { offset, length } = object.range;
      headers.set("Content-Range", "bytes " + offset + "-" + (offset + length - 1) + "/" + object.size);
    }
    headers.set("Content-Length", String(partial ? object.range.length : object.size));
    return new Response(head ? null : object.body, { status: partial ? 206 : 200, headers });
  },
};
