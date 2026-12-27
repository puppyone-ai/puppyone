export function authEvent(stage: string, intent: 'web' | 'desktop' | 'website', provider?: string) {
  // Only bounded, credential-free metadata. Never pass SDK sessions or URLs.
  if (typeof window !== 'undefined')
    window.dispatchEvent(
      new CustomEvent('puppyone:auth-event', { detail: { stage, intent, provider } })
    );
}
