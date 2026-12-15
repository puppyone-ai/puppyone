# Chat session UI

This module renders a chat session in both IDE and ADE views. `conversation/`
coordinates visible state; `ui/transcript/` handles row updates, scroll and
selection; `ui/markdown/` renders message content. Keep provider-specific
transport and persistence out of these views.

Shared session policy lives in `core/client/src/features/chat_session/`.
See the [session contract](https://github.com/puppyone-ai/puppy-docs/blob/main/puppyone/architecture-new/desktop/agent/sessions.md)
for ownership and replay. Run `python3 -B tools/check-ui-boundaries.py` from
the repository root and `cargo test --locked -p po-app -- chat_session::`.
