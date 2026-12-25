import { memo, useMemo } from 'react';
import { GFM, parser } from '@lezer/markdown';
import { FileText } from 'lucide-react';
import { AssistantCodeBlock, looksLikeWorkspaceFilePath, stripLineAnchor } from './AdeTranscriptParts';
import { WorkspaceMarkdownImage, WorkspaceMarkdownLink } from './AdeTranscriptExtras';
import { StreamingProse } from './StreamingProse';
import ReactMarkdown, { type Components } from 'react-markdown';
import remarkGfm from 'remark-gfm';
import remarkBreaks from 'remark-breaks';

type Props = {
  text: string;
  streaming: boolean;
  projectId: string;
  dark: boolean;
  onOpenFile: (path: string) => void;
  onOpenUrl?: (url: string) => void;
  onOpenHtmlArtifact: (html: string, title: string) => void;
};

const blocks = parser.configure(GFM);

// Only split at top-level block boundaries, never inside a list, a table
// or a fenced code block. References and footnotes can cross arbitrarily
// many blocks and have to share one document. Completed replies always use
// the original whole-document renderer.
export function stableCuts(prefix: string, startsParagraph = false) {
  const cuts: number[] = [];
  if (!prefix || /\]\s*:|\[\^/.test(prefix)) return cuts;
  // A single sentinel is enough to tell whether a new unindented word
  // starts a top-level paragraph or is still part of e.g. an open fence.
  const root = blocks.parse(startsParagraph ? prefix + 'x' : prefix).topNode;
  for (let node = root.firstChild; node; node = node.nextSibling) {
    if (node.from === prefix.length || node.from - (cuts.at(-1) ?? 0) >= 384) cuts.push(node.from);
  }
  return cuts;
}

const MarkdownBlock = memo(function MarkdownBlock({ text, components }: { text: string; components: Components }) {
  // A single plain line cannot contain block or inline markup. As soon as
  // any syntax, a possible autolink or a line break appears use full GFM.
  if (/^[\p{L}\p{N}][\p{L}\p{N}\p{M}\p{Extended_Pictographic} ，。！？：、；（）!?,']*$/u.test(text)) {
    return <p>{text.trimEnd()}</p>;
  }
  return <ReactMarkdown remarkPlugins={[remarkGfm, remarkBreaks]} components={components}>{text}</ReactMarkdown>;
});

// Keep earlier prose around tool boundaries memoized and preserve the DOM
// identity of code blocks, links and images while the tail grows.
export const ReplyMarkdown = memo(function ReplyMarkdown({
  text, streaming, projectId, dark, onOpenFile, onOpenUrl, onOpenHtmlArtifact,
}: Props) {
  const components = useMemo<Components>(() => ({
    pre({ children }) {
      return <>{children}</>;
    },
    a({ href, children }) {
      return (
        <WorkspaceMarkdownLink
          href={href}
          onOpenFile={onOpenFile}
          onOpenUrl={onOpenUrl}
        >
          {children}
        </WorkspaceMarkdownLink>
      );
    },
    img({ src, alt }) {
      return (
        <WorkspaceMarkdownImage
          projectId={projectId}
          src={typeof src === 'string' ? src : undefined}
          alt={alt}
          onOpenFile={onOpenFile}
        />
      );
    },
    table({ children }) {
      return (
        <div className="ade-md-table-wrap">
          <table className="ade-md-table">{children}</table>
        </div>
      );
    },
    code({ className, children, ...rest }) {
      const textVal = String(children ?? '');
      const isBlock = Boolean(className) || textVal.includes('\n');
      if (!isBlock) {
        if (looksLikeWorkspaceFilePath(textVal)) {
          const clean = stripLineAnchor(textVal);
          return (
            <button
              type="button"
              className="ade-inline-file-chip"
              title={textVal.trim()}
              onClick={() => onOpenFile(clean)}
            >
              <FileText size={11.5} strokeWidth={1.75} />
              <span>{textVal.trim()}</span>
            </button>
          );
        }
        return (
          <code className="ade-inline-code" {...rest}>
            {children}
          </code>
        );
      }
      return (
        <AssistantCodeBlock
          className={className}
          dark={dark}
          streaming={streaming}
          onOpenHtmlArtifact={onOpenHtmlArtifact}
        >
          {children}
        </AssistantCodeBlock>
      );
    },
  }), [dark, projectId, streaming, onOpenFile, onOpenUrl, onOpenHtmlArtifact]);
  const lastBreak = streaming ? text.lastIndexOf('\n\n') : -1;
  const prefix = lastBreak < 0 ? '' : text.slice(0, lastBreak + 2);
  const startsParagraph = !!prefix && /^[\p{L}\p{N}]/u.test(text.slice(prefix.length, prefix.length + 2));
  const cuts = useMemo(() => stableCuts(prefix, startsParagraph), [prefix, startsParagraph]);
  const ends = cuts.length && /\]\s*:|\[\^/.test(text.slice(prefix.length)) ? [] : cuts;
  return <StreamingProse streaming={streaming}>
    {[...ends, text.length].map((end, i) => {
      const start = ends[i - 1] ?? 0;
      return <MarkdownBlock key={start} components={components} text={text.slice(start, end)} />;
    })}
  </StreamingProse>;
});
