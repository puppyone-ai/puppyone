import { forwardRef, type ComponentProps, type HTMLAttributes, type ReactNode } from 'react';
import { CircleAlert, GripVertical } from 'lucide-react';
import { ProviderMark } from '../agentMarks';
import { useAdeI18n } from '../i18n';
import { AdeTranscript } from './AdeTranscript';

interface Header {
  title?: string;
  provider?: string;
  secondary?: ReactNode;
  actions?: ReactNode;
  trailing?: ReactNode;
  multiPane?: boolean;
  drag?: { cardId: string; sessionId: string };
}

export function ChatHeader({ title, provider, secondary, actions, trailing, multiPane = false, drag }: Header) {
  const { t } = useAdeI18n();
  const mark = provider && <ProviderMark id={provider} placement="title" />;
  return <header className="ade-pane-header" data-has-trailing={!!trailing} data-multi-pane={multiPane}>
    {title && <div className="ade-pane-identity">
      {drag ? <div className="ade-pane-grip" draggable title={t('pane.drag')} onDragStart={event => {
        event.dataTransfer.effectAllowed = 'move';
        event.dataTransfer.setData('application/x-puppyone-ade-pane', JSON.stringify(drag));
      }}>
        <span className="ade-pane-mark-rest">{mark}</span>
        <GripVertical size={14} strokeWidth={1.8} className="ade-pane-mark-hover" />
      </div> : mark}
      <span className="ade-pane-title">{title}</span>
      {secondary}
    </div>}
    <div className="ade-pane-header-spacer" />
    {actions && <div className="ade-pane-actions" data-has-trailing={!!trailing}>{actions}</div>}
    {trailing}
  </header>;
}

interface ChatPaneProps extends HTMLAttributes<HTMLElement> {
  header: Header;
  focused?: boolean;
  blank?: boolean;
}

export const ChatPane = forwardRef<HTMLElement, ChatPaneProps>(function ChatPane(
  { header, focused = true, blank = false, children, ...events }, ref,
) {
  return <section ref={ref} {...events} className="ade-pane" data-focused={focused} data-blank={blank}>
    <ChatHeader {...header} />
    {children}
  </section>;
});

export function Conversation({ lead, ...transcript }: ComponentProps<typeof AdeTranscript> & { lead?: ReactNode }) {
  return <div className="ade-conversation-stage">
    {lead}
    <AdeTranscript {...transcript} />
  </div>;
}

export function ChatLauncher({ children, target, notice, error }: {
  children: ReactNode; target?: ReactNode; notice?: string | null; error?: string | null;
}) {
  const { t } = useAdeI18n();
  return <div className="ade-launcher-stage">
    <div className="ade-launcher-spacer" />
    <div className="ade-launcher-column">
      <h1 className="ade-launcher-heading">{t('whatDoYouWant')}</h1>
      {target}
      {children}
    </div>
    <div className="ade-launcher-spacer ade-launcher-spacer-bottom">
      <div className="ade-launcher-below">
        {notice && <div className="ade-composer-notice">{notice}</div>}
        {error && <div className="ade-launcher-error">
          <CircleAlert size={13} strokeWidth={1.85} style={{ color: 'var(--po-danger)', flexShrink: 0 }} />
          {error}
        </div>}
      </div>
    </div>
  </div>;
}
