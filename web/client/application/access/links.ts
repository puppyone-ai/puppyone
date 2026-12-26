// Copyable configuration for other programs. None of these links initiate a request.
export function getApiBase() {
  return (process.env.NEXT_PUBLIC_API_URL || globalThis.location?.origin || '').replace(/\/+$/, '');
}

export function mcpProxyUrl(origin = getApiBase()) {
  return `${origin}/api/v1/mcp/proxy`;
}

export function sandboxRunUrl(id: string) {
  return `${getApiBase()}/api/v1/sandbox-endpoints/${encodeURIComponent(id)}/exec`;
}
