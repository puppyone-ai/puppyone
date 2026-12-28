# Security Policy

## Supported versions

Security fixes are provided for the latest stable release.

## Reporting a vulnerability

Use GitHub's private
[Report a vulnerability](https://github.com/puppyone-ai/puppyone/blob/main/.github/SECURITY.md)
form. Include reproduction steps and the affected CLI version when possible.

Do not open a public issue for an unpatched vulnerability. Do not commit
tokens, `.env` files, credentials, or private download URLs.

The CLI never downloads, installs, or executes PuppyOne releases; PuppyOne is
installed from the website's notarized installer and updates itself. To open
files it talks only to a PuppyOne of the same user, over a socket that must be
owned by that user, and sends only the absolute paths the user named.
