import Markdown from 'react-markdown';
import remarkGfm from 'remark-gfm';

// Server content is untrusted. Never fetch embedded URLs or render raw HTML.
export function PersonalMarkdown({ text }: { text: string }) {
  return <Markdown remarkPlugins={[remarkGfm]} skipHtml components={{
        img: ({ alt }) => <span>{alt}</span>,
        a: ({ href, children }) => href && /^https?:\/\//.test(href)
          ? <a href={href} target="_blank" rel="noreferrer">{children}</a> : <span>{children}</span>,
      }}>{text}</Markdown>;
}
