# Security Policy

## Supported versions

Security fixes are provided for the latest stable release.

## Reporting a vulnerability

Follow the private reporting instructions in the
[PuppyOne security policy](https://github.com/puppyone-ai/puppyone/blob/main/.github/SECURITY.md).
Include reproduction steps and the affected CLI version when possible.

Do not open a public issue for an unpatched vulnerability. Do not commit
tokens, `.env` files, credentials, or private download URLs.

The npm package carries the native CLI. It has no install hook. The desktop
application comes from the PuppyOne website and updates itself. To open
files it talks only to a PuppyOne of the same user, over a socket that must be
owned by that user, and sends only the absolute paths the user named.
