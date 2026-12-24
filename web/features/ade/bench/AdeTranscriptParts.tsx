'use client';

import React, { useEffect, useState } from 'react';
import { useCopyFeedback } from './useCopyFeedback';
import { FileText } from 'lucide-react';
import type { ToolStep } from './toolSteps';
import { AdeLoadingMark } from '../loading/AdeLoadingMark';
import { AdeArtifactCard } from './AdeArtifactCard';
import { AdeMermaidCard } from './AdeMermaidCard';
import {
  AdeSyntaxCode,
  PlanChecklistView,
  ToolDiffBlock,
  extractPlanItems,
} from './AdeTranscriptExtras';
import { useAdeI18n } from '../i18n';

const PLAIN_LANGS = new Set(['text', 'plaintext', 'txt', 'plain']);

export function formatMessageTimestamp(iso: string): string {
  const ts = Date.parse(iso);
  if (!Number.isFinite(ts)) return '';
  const date = new Date(ts);
  const now = new Date();
  const sameDay =
    date.getFullYear() === now.getFullYear() &&
    date.getMonth() === now.getMonth() &&
    date.getDate() === now.getDate();
  if (sameDay) {
    return date.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  }
  const dayStr = date.toLocaleDateString('en-US', { month: 'short', day: 'numeric' });
  const timeStr = date.toLocaleTimeString([], { hour: 'numeric', minute: '2-digit' });
  return `${dayStr}, ${timeStr}`;
}

const KNOWN_FILE_EXTS = new Set([
  'md', 'mdx', 'markdown', 'txt', 'log', 'csv', 'tsv', 'json', 'jsonl', 'yaml', 'yml', 'toml',
  'xml', 'html', 'htm', 'css', 'scss', 'less', 'js', 'jsx', 'mjs', 'cjs', 'ts', 'tsx', 'mts',
  'py', 'rs', 'go', 'java', 'kt', 'swift', 'rb', 'php', 'c', 'cc', 'cpp', 'h', 'hpp', 'cs',
  'sh', 'bash', 'zsh', 'sql', 'graphql', 'gql', 'env', 'ini', 'cfg', 'conf', 'lock',
  'pdf', 'doc', 'docx', 'xls', 'xlsx', 'ppt', 'pptx', 'rtf', 'png', 'jpg', 'jpeg', 'gif',
  'webp', 'svg', 'avif', 'mp3', 'wav', 'mp4', 'mov', 'webm', 'zip', 'tar', 'gz', 'sqlite',
  'sqlite3', 'db', 'duckdb', 'excalidraw', 'contextmap', 'puppyflow', 'puppyoneapp',
]);

const EXTENSIONLESS_FILENAMES = new Set([
  'Dockerfile', 'Makefile', 'Procfile', 'README', 'LICENSE', 'CHANGELOG', 'Cargo.lock',
  '.gitignore', '.env', '.env.local', '.env.example', '.dockerignore',
]);

export function stripLineAnchor(rawPath: string): string {
  return rawPath.trim().replace(/^file:\/\//i, '').replace(/^\/workspace\/repo\/?/, '').replace(/^\.\//, '').replace(/^\/+/, '').replace(/:\d+(?::\d+)?$/, '');
}

/** Semantic workspace file-path classifier matching Rust `markdown/reference.rs` (no JS/version false positives). */
export function looksLikeWorkspaceFilePath(text: string): boolean {
  const trimmed = text.trim();
  if (!trimmed || trimmed.length > 140 || /\s/.test(trimmed)) return false;
  if (/^(https?:|mailto:|data:)/i.test(trimmed)) return false;
  if (/[()[\]{};=<>]/.test(trimmed)) return false;
  const cleaned = trimmed.replace(/:\d+(?::\d+)?$/, '');
  const base = cleaned.split('/').pop() ?? cleaned;
  if (EXTENSIONLESS_FILENAMES.has(base)) return true;
  const dot = base.lastIndexOf('.');
  if (dot <= 0 || dot === base.length - 1) return false;
  const ext = base.slice(dot + 1).toLowerCase();
  if (!KNOWN_FILE_EXTS.has(ext)) return false;
  // Reject bare JS identifier property access like `console.log` (single dot, no slash, ambiguous ext `.log` or `.sh`? `console.log` has ext `log`!).
  if (!cleaned.includes('/') && /^(console|window|document|process|Math|Object|Array|JSON|Number|String|Date|Error|Promise)\./.test(cleaned)) {
    return false;
  }
  return true;
}

function extractToolDetailMeta(tool: ToolStep, output: string) {
  const commandStr = tool.command;
  const planItems = extractPlanItems(tool);
  const filePath = tool.path;

  let diffStr: string | null = null;
  if (typeof tool.input?.diff === 'string') diffStr = tool.input.diff;
  else if (typeof tool.input?.patch === 'string') diffStr = tool.input.patch;
  else if (output.includes('@@') && (output.includes('\n+') || output.includes('\n-'))) diffStr = output;

  return { commandStr, planItems, filePath, diffStr: filePath ? diffStr : null };
}

function ToolCommandHeader({ commandStr }: { commandStr: string }) {
  const copy = useCopyFeedback(commandStr, 'tr.copyCommand');
  return (
    <div className="ade-tool-cmd-head">
      <span className="ade-tool-cmd-prompt">$ {commandStr}</span>
      <button
        type="button"
        className="ade-artifact-copy-btn"
        {...copy.props}
      >
        {copy.icon(11)}
      </button>
    </div>
  );
}

function ToolPrimaryBody({
  tool,
  meta,
  full,
  onOpenFile,
}: {
  tool: ToolStep;
  meta: ReturnType<typeof extractToolDetailMeta>;
  full: boolean;
  onOpenFile?: (path: string) => void;
}) {
  if (meta.planItems) return <PlanChecklistView items={meta.planItems} />;
  if (meta.diffStr && meta.filePath) {
    return (
      <ToolDiffBlock
        filePath={stripLineAnchor(meta.filePath)}
        diffText={meta.diffStr}
        full={full}
        onOpenFile={onOpenFile}
      />
    );
  }
  if (meta.commandStr) return <ToolCommandHeader commandStr={meta.commandStr} />;
  return (
    <>
      {meta.filePath && onOpenFile && (
        <button
          type="button"
          className="ade-tool-diff-file"
          onClick={() => onOpenFile(stripLineAnchor(meta.filePath!))}
        >
          <FileText size={12} strokeWidth={1.7} />
          <span>{stripLineAnchor(meta.filePath)}</span>
        </button>
      )}
      <pre className="ade-tool-pre">{JSON.stringify(tool.input, null, 2)}</pre>
    </>
  );
}

export function ToolExpandedDetail({
  tool,
  full,
  toggleFull,
  onOpenFile,
}: {
  tool: ToolStep;
  full: boolean;
  toggleFull: () => void;
  onOpenFile?: (path: string) => void;
}) {
  const { t } = useAdeI18n();
  const output = React.useMemo(() => (tool.result?.content ?? []).filter(p => p.type === 'text')
    .map(p => p.text ?? '').join('\n'), [tool.result]);
  const meta = extractToolDetailMeta(tool, output);
  const text = meta.diffStr || output;
  const count = React.useMemo(() => text ? 1 + (text.match(/\n/g)?.length ?? 0) : 0, [text]);
  const limited = count > (meta.diffStr ? 40 : 8);
  const isClipped = !full && limited;
  const displayOutput = isClipped ? output.split('\n', 8).join('\n') : output;

  return (
    <div className="ade-tool-detail">
      <ToolPrimaryBody tool={tool} meta={meta} full={full} onOpenFile={onOpenFile} />
      {!meta.diffStr && displayOutput && (
        <div className="ade-tool-output-wrap" data-clipped={isClipped ? 'true' : 'false'}>
          <pre className="ade-tool-pre ade-tool-output">{displayOutput}</pre>
        </div>
      )}
      {limited && (
        <button
          type="button"
          className="ade-tool-show-all"
          aria-expanded={full}
          onClick={toggleFull}
        >
          {full ? t('tr.showLess') : t('tr.showAllLines', { n: count })}
        </button>
      )}
    </div>
  );
}

export function AssistantCodeBlock({
  className,
  children,
  dark,
  streaming,
  onOpenHtmlArtifact,
}: {
  className?: string;
  children?: React.ReactNode;
  dark: boolean;
  streaming: boolean;
  onOpenHtmlArtifact: (html: string, title: string) => void;
}) {
  const langMatch = /language-([\w-]+)/.exec(className || '');
  const lang = (langMatch?.[1] ?? '').toLowerCase();
  const code = String(children ?? '').replace(/\n$/, '');
  const copy = useCopyFeedback(code, 'copy');

  if (!streaming && (lang === 'html' || lang === 'htm' || lang === 'svg')) {
    return (
      <AdeArtifactCard
        language={lang}
        code={code}
        dark={dark}
        onOpenInteractive={onOpenHtmlArtifact}
      />
    );
  }
  if (!streaming && lang === 'mermaid') {
    return <AdeMermaidCard code={code} />;
  }

  const displayLang = lang && !PLAIN_LANGS.has(lang) ? lang : '';
  const isDiff = lang === 'diff' || lang === 'patch';

  return (
    <div className="ade-code-block">
      {displayLang && <span className="ade-code-lang">{displayLang}</span>}
      <button
        type="button"
        className="ade-code-copy"
        {...copy.props}
      >
        {copy.icon(11.5)}
        <span>{copy.label}</span>
      </button>
      <pre className="ade-code-pre">
        {isDiff ? (
          <code>
            {code.split('\n').map((line, idx) => {
              let diffKind: 'add' | 'del' | 'meta' | undefined;
              if (line.startsWith('+') && !line.startsWith('+++')) diffKind = 'add';
              else if (line.startsWith('-') && !line.startsWith('---')) diffKind = 'del';
              else if (line.startsWith('@@')) diffKind = 'meta';
              return (
                <span key={idx} className="ade-diff-line" data-diff={diffKind}>
                  {line}
                  {'\n'}
                </span>
              );
            })}
          </code>
        ) : (
          <AdeSyntaxCode code={code} language={displayLang} />
        )}
      </pre>
    </div>
  );
}

/** Exact port of Rust `transcript/live_tail.rs` (pulsing dots + label + elapsed timer after 5s). */
export function LiveThinkingTail({
  startedAtIso,
  hasTools,
}: {
  startedAtIso: string;
  hasTools: boolean;
}) {
  const { t } = useAdeI18n();
  const [elapsedSec, setElapsedSec] = useState(0);

  useEffect(() => {
    const startMs = Date.parse(startedAtIso) || Date.now();
    const tick = () => setElapsedSec(Math.max(0, Math.floor((Date.now() - startMs) / 1000)));
    tick();
    const timer = window.setInterval(tick, 1000);
    return () => window.clearInterval(timer);
  }, [startedAtIso]);

  return (
    <div className="ade-assistant-thinking" role="status" aria-label={hasTools ? t('tr.working') : t('tr.thinking')}>
      <span>{hasTools ? t('tr.working') : t('tr.thinking')}</span>
      <AdeLoadingMark layout="inline" size="xs" ariaHidden />
      {elapsedSec >= 5 && <span className="ade-thinking-elapsed">{elapsedSec}s</span>}
    </div>
  );
}
