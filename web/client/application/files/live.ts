import { raw as cloudRequest } from '@/client/cloud_access/api';
import { raw as sendRaw } from '@/client/server_access/api';
import * as published from '@/client/application/repository/published';
import { resolveFormat } from '@/lib/fileFormats';

export interface LiveWorkspace {
  operation?: { error?: string | null; pending?: boolean } | null;
  id: string; generation: string; project_id: string; state: string; target_ref: string;
}
interface NativeEntry { name: string; kind: string; size: number; modified_ns: string }
interface NativeFile extends NativeEntry { content_base64: string; revision: string }
export const workspaceStatus = (project: string, signal?: AbortSignal) =>
  cloudRequest<{workspace: LiveWorkspace | null}>(['computers.status', project], {signal}, 'status_only=true');

const decode = (data: string) => Uint8Array.from(atob(data), c => c.charCodeAt(0));
const encode = (data: Uint8Array) => {
  let text = '';
  for (let offset = 0; offset < data.length; offset += 8192) text += String.fromCharCode(...data.subarray(offset, offset + 8192));
  return btoa(text);
};
const nodeType = (entry: NativeEntry): published.NodeType => {
  if (entry.kind === 'directory') return 'folder';
  const format = resolveFormat({name: entry.name, mimeType: null});
  if (format.id === 'markdown') return 'markdown';
  if (format.id === 'json') return 'json';
  return 'file';
};
function modifiedNsToIso(modifiedNs?: string | null): string | null {
  if (!modifiedNs) return null;
  try {
    const ms = Number(BigInt(modifiedNs) / BigInt(1_000_000));
    if (!Number.isFinite(ms) || ms <= 0) return null;
    return new Date(ms).toISOString();
  } catch {
    const asNum = Number(modifiedNs);
    if (!Number.isFinite(asNum) || asNum <= 0) return null;
    const ms = asNum > 1e14 ? Math.floor(asNum / 1e6) : asNum;
    return new Date(ms).toISOString();
  }
}

function treeEntry(entry: NativeEntry, path: string): published.TreeEntry {
  return {
    name: entry.name,
    path,
    type: nodeType(entry),
    size_bytes: entry.size,
    content_hash: `native:${entry.modified_ns}:${entry.size}`,
    mime_type: null,
    children_count: null,
    updated_at: modifiedNsToIso(entry.modified_ns),
  };
}

/** One captured workspace generation. Never falls back to published content. */
export function createWorkspaceFiles(workspace: LiveWorkspace) {
  const revisions = new Map<string, string>();
  function query(project: string, path: string) {
    if (project !== workspace.project_id) throw new Error('Workspace Project changed.');
    if (workspace.state !== 'running') throw new Error('Resume this workspace to access its files.');
    return new URLSearchParams({generation: workspace.generation, path});
  }
  async function nativeRead(project: string, path: string, signal?: AbortSignal) {
    const file = await sendRaw<NativeFile>(['workspace.read', workspace.project_id], {signal}, `${query(project, path)}`);
    return file;
  }
  const listDir: typeof published.listDir = async (project, path = '', options) => {
    const value = await sendRaw<{entries: NativeEntry[]}>(
      ['workspace.list', workspace.project_id],
      options,
      `${query(project, path)}`,
    );
    const nodes = value.entries.map(entry => published.entryToNodeInfo(treeEntry(entry, path ? `${path}/${entry.name}` : entry.name), project));
    return {nodes, total: nodes.length};
  };
  const readFile: typeof published.readFile = async (project, path, signal) => {
    const file = await nativeRead(project, path, signal);
    revisions.set(path, file.revision);
    const text = new TextDecoder('utf-8', {fatal: true}).decode(decode(file.content_base64));
    let content = null;
    if (nodeType(file) === 'json') { try { content = JSON.parse(text); } catch { /* Source editor still shows invalid JSON. */ } }
    return {path, type: nodeType(file), content, content_text: text, content_hash: file.revision};
  };
  const stat: typeof published.stat = async (project, path, signal) => {
    const parent = published.getParentPath(path) ?? '';
    if (!path) return {path, type: 'folder', name: '', content_hash: null, exists: true};
    const data = await listDir(project, parent, {signal});
    const found = data.nodes.find(node => node.path === path);
    return found ? {...found, exists: true} : {path, type: 'file', name: path.split('/').at(-1)!, content_hash: null, exists: false};
  };
  const fetchRawBlob: typeof published.fetchRawBlob = async (project, path, options = {}) => {
    if (options.pathBytes) throw new Error('Byte-path links must be opened from published history.');
    const file = await nativeRead(project, path, options.signal);
    return new Blob([decode(file.content_base64)]);
  };
  const writeFile: typeof published.writeFile = async (...args) => {
    const [project, path, content, , { baseRevision: expectedRevision } = {}] = args;
    const text = typeof content === 'string' ? content : JSON.stringify(content, null, 2);
    const result = await sendRaw<{revision: string}>(
      ['workspace.write', workspace.project_id],
      {
        body: JSON.stringify({path, content_base64: encode(new TextEncoder().encode(text ?? 'null')),
         expected_revision: expectedRevision ?? revisions.get(path) ?? null}),
     },
      `${query(project, path)}`,
    );
    revisions.set(path, result.revision);
    // A native save has no Git commit. Keep this wire distinction explicit.
    return {path, commit_id: '', merged: false, conflicts: []};
  };
  const writeBinaryFile: typeof published.writeBinaryFile = async (project, path, bytes) => {
    const result = await sendRaw<{revision: string}>(
      ['workspace.write', workspace.project_id],
      {
        body: JSON.stringify({
          path,
          content_base64: encode(bytes),
          expected_revision: revisions.get(path) ?? null,
        }),
      },
      `${query(project, path)}`,
    );
    revisions.set(path, result.revision);
    return {path, commit_id: '', merged: false, conflicts: []};
  };
  async function operation(project: string, action: string, path: string, destination?: string) {
    return sendRaw(
      ['workspace.change', workspace.project_id],
      {
        body: JSON.stringify({action, path, destination}),
     },
      `${query(project, path)}`,
    );
  }
  const mkdir: typeof published.mkdir = async (project, path) => { await operation(project, 'mkdir', path); return {path}; };
  const moveFile: typeof published.moveFile = async (project, path, destination) => {
    await operation(project, 'move', path, destination); return {old_path: path, new_path: destination};
  };
  const removeFile: typeof published.removeFile = async (project, path) => { await operation(project, 'remove', path); return {path}; };
  const bulkRemoveFiles: typeof published.bulkRemoveFiles = async (project, paths) => {
    for (const path of paths) await removeFile(project, path);
    return {paths, commit_id: ''};
  };
  const downloadNode: typeof published.downloadNode = async (project, path) => {
    const blob = await fetchRawBlob(project, path);
    const url = URL.createObjectURL(blob);
    try { const a = document.createElement('a'); a.href = url; a.download = path.split('/').at(-1) || 'download'; a.click(); }
    finally { setTimeout(() => URL.revokeObjectURL(url), 1000); }
  };
  return {
    listDir,
    readFile,
    stat,
    fetchRawBlob,
    writeFile,
    writeBinaryFile,
    mkdir,
    moveFile,
    removeFile,
    bulkRemoveFiles,
    downloadNode,
  };
}

export type FileClient = ReturnType<typeof createWorkspaceFiles> & {
  uploadFile?: (project: string, path: string, file: File) => Promise<void>;
};
export const publishedFiles: FileClient = published;

/** Capture the editor's displayed base, independently of preview/cache reads. */
export async function nativeTextRevision(text: string): Promise<string> {
  const digest = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(text));
  return [...new Uint8Array(digest)].map(byte => byte.toString(16).padStart(2, '0')).join('');
}
