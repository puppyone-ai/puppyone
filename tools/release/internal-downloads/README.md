# Desktop release isolation

The marketing site reads `desktop/stable/latest.json` in the public
`puppyone-desktop` bucket. This single record selects both installers.
Catalogs supply history, including explicit legacy downloads. The stable
publisher derives the record from the verified release set and both immutable
manifests. It commits last using the previous object's ETag. Existing updater
feeds retain their shipped URLs.

| GitHub environment | Allowed ref | Capability |
| --- | --- | --- |
| desktop-internal-read | qubits, main branches | Read private version metadata and artifacts |
| desktop-internal | qubits, main branches | Write the private bucket and verify reads |
| desktop-signing | Existing reviewer gate | Read the promotion source before rebuilding |
| desktop-stable | v* tags | Write the public bucket |

Keep the object keys in their respective GitHub environments. Internal uses
`R2_INTERNAL_ACCESS_KEY_ID` and `R2_INTERNAL_SECRET_ACCESS_KEY`. Stable uses
`R2_ACCESS_KEY_ID` and `R2_SECRET_ACCESS_KEY`. Both require
`CLOUDFLARE_ACCOUNT_ID`. Never give a build job an object writer.
Only the stable workflow publishes shared viewer packs. Leave the one-time
legacy backfill disabled. It assumed both channels were in a single bucket.

## Private distribution

Keep `puppyone-desktop-internal` private, with no custom domains or r2.dev.
Deploy the scoped Worker from this directory with `wrangler deploy`.
It accepts GET and HEAD under `downloads.puppyone.ai/desktop/internal/`.
It denies the corresponding updates.puppyone.ai path. Tokens are random
bearer credentials with read access to all internal desktop objects. Their
digest records live outside the served prefix. Remove the record to revoke
the credential. Do not send these credentials to the marketing site.

An operator with Wrangler configured can issue a separate seven-day grant
for each tester. Run outside the checkout for the token file, protect it with
a user-only ACL and transfer it through an approved secret channel.

```sh
node tools/release/internal-downloads/access.mjs issue "$HOME/.puppyone-update-token" tester-id
node tools/release/internal-downloads/access.mjs revoke GRANT_ID
```

Set `PUPPYONE_INTERNAL_UPDATE_TOKEN_FILE` to the absolute path of the file
before starting a compatible Internal app. The file contains only the token.
Already installed builds without this support require a manual authenticated
download of the first compatible build. For manual downloads, supply the
header on stdin and verify the downloaded artifact against the manifest.
Use the same approach for the immutable installer URL in the pointer.

```sh
printf 'Authorization: Bearer %s\\n' "$(cat "$PUPPYONE_INTERNAL_UPDATE_TOKEN_FILE")" |
  curl -fsS -H @- https://downloads.puppyone.ai/desktop/internal/mac/latest/latest.json
```

Use `windows/x64/nsis/latest/latest.json` for Windows. Never distribute a
GitHub deployment secret as a tester credential. To rotate the annual CI
read grants, run the command below for desktop-internal-read, desktop-internal
and desktop-signing separately, then validate the new read before revoking
the old grant. Record the printed grant ID and expiry in the operator log.
Existing grant IDs are object names under `_access/`. Only recipient and
expiry are stored in those objects.

```sh
node tools/release/internal-downloads/access.mjs rotate-ci desktop-internal-read
```

## Verification and recovery

Run `node scripts/desktop-stable-pointer.mjs --verify` after propagation.
This checks both public download redirects, the release set, both immutable
manifests, both update pointers and anonymous denial for internal catalogs.
A failed publication before the head commit restores the updater snapshots.
If the write outcome is uncertain, inspect the R2 head and the release set
before retrying. Do not override a competing commit. For a deliberate rollback
use a previously verified pair, restore its matching updater projections and
conditionally replace the public head using its current ETag. Never reconstruct
the head by sorting catalog versions or by relabeling an Internal build.
