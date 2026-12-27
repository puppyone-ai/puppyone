export type FileVisualKind =
  | 'folder'
  | 'json'
  | 'markdown'
  | 'html'
  | 'pdf'
  | 'image'
  | 'audio'
  | 'video'
  | 'spreadsheet'
  | 'archive'
  | 'code'
  | 'text'
  | 'file';

const EXTENSION_KIND: Record<string, FileVisualKind> = {
  json: 'json',
  jsonl: 'json',
  md: 'markdown',
  mdx: 'markdown',
  markdown: 'markdown',
  html: 'html',
  htm: 'html',
  xhtml: 'html',
  pdf: 'pdf',
  jpg: 'image',
  jpeg: 'image',
  png: 'image',
  gif: 'image',
  webp: 'image',
  svg: 'image',
  avif: 'image',
  heic: 'image',
  mp3: 'audio',
  wav: 'audio',
  m4a: 'audio',
  aac: 'audio',
  flac: 'audio',
  ogg: 'audio',
  opus: 'audio',
  mp4: 'video',
  mov: 'video',
  webm: 'video',
  avi: 'video',
  mkv: 'video',
  csv: 'spreadsheet',
  tsv: 'spreadsheet',
  xls: 'spreadsheet',
  xlsx: 'spreadsheet',
  zip: 'archive',
  rar: 'archive',
  '7z': 'archive',
  tar: 'archive',
  gz: 'archive',
  tgz: 'archive',
  js: 'code',
  jsx: 'code',
  ts: 'code',
  tsx: 'code',
  css: 'code',
  scss: 'code',
  py: 'code',
  rb: 'code',
  go: 'code',
  rs: 'code',
  java: 'code',
  c: 'code',
  cpp: 'code',
  h: 'code',
  sh: 'code',
  yml: 'code',
  yaml: 'code',
  xml: 'code',
  toml: 'code',
  txt: 'text',
  log: 'text',
};

const KIND_ACCENT: Record<FileVisualKind, string> = {
  folder: 'var(--po-file-accent-default)',
  json: 'var(--po-file-accent-json)',
  markdown: 'var(--po-file-accent-markdown)',
  html: 'var(--po-file-accent-html)',
  pdf: 'var(--po-file-accent-pdf)',
  image: 'var(--po-file-accent-image)',
  audio: 'var(--po-file-accent-audio)',
  video: 'var(--po-file-accent-video)',
  spreadsheet: 'var(--po-file-accent-sheet)',
  archive: 'var(--po-file-accent-pdf)',
  code: 'var(--po-file-accent-code)',
  text: 'var(--po-file-accent-default)',
  file: 'var(--po-file-accent-default)',
};

export function getFileExtension(name: string): string | null {
  const match = /\.([^./]{1,12})$/.exec(name.trim());
  return match ? match[1].toLowerCase() : null;
}

export function getFileVisualKind(name: string, type?: string | null): FileVisualKind {
  if (type === 'folder') return 'folder';
  if (type === 'json') return 'json';
  if (type === 'markdown') return 'markdown';
  if (type === 'html') return 'html';
  if (type === 'pdf') return 'pdf';
  if (type === 'image') return 'image';
  if (type === 'audio') return 'audio';
  if (type === 'video') return 'video';

  const ext = getFileExtension(name);
  return ext && EXTENSION_KIND[ext] ? EXTENSION_KIND[ext] : 'file';
}

export function getFileAccent(kind: FileVisualKind): string {
  return KIND_ACCENT[kind];
}
