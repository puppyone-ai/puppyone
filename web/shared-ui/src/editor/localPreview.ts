// Local browser data and the native preview bridge only. The application
// resolves every remote resource through its account-scoped file service.
export async function readLocalPreview(url: string): Promise<Blob> {
  if (!/^(?:blob|data|puppyone-local):/.test(url)) throw new Error("Local preview data required");
  const response = await fetch(url, { credentials: "omit", redirect: "error" });
  if (!response.ok) throw new Error(`Preview failed (${response.status})`);
  return response.blob();
}
