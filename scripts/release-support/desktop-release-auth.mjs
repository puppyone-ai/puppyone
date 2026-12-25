export function createAuthorizationHeaders(environment) {
  const headers = {};
  if (environment.PUPPYONE_INTERNAL_RELEASE_TOKEN) {
    headers.Authorization = `Bearer ${environment.PUPPYONE_INTERNAL_RELEASE_TOKEN}`;
  }
  if (environment.CF_ACCESS_CLIENT_ID && environment.CF_ACCESS_CLIENT_SECRET) {
    headers["CF-Access-Client-Id"] = environment.CF_ACCESS_CLIENT_ID;
    headers["CF-Access-Client-Secret"] = environment.CF_ACCESS_CLIENT_SECRET;
  }
  return headers;
}

export function assertReleaseCredentialScope(url, headers) {
  if (!headers.Authorization && !headers["CF-Access-Client-Id"]) return;
  const target = new URL(url);
  if (target.origin !== "https://downloads.puppyone.ai" ||
      !target.pathname.startsWith("/desktop/internal/") || target.username || target.password) {
    throw new Error("Refusing to forward an Internal read credential to another origin or channel.");
  }
}
