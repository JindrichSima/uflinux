# Publishing UFLinux packages

The OS, applications and kernels share one APKv3 feed on the Alpine origin.
Keep Alpine main and community enabled. Replace the former UFLinux repository
lines with one entry in `/etc/apk/repositories`.

```text
v3 https://repo.uflinux.org/apk/v3.25/uflinux
```

All four architectures use signed `Packages.adb` indexes. The signed
`manifest.json` inventories packages, project ownership and revision history.
The browser project still publishes releases. The apps workflow checks those
packages and preserves their signatures. GitHub hosts the release notes, checksums and all images it accepts.

## GitHub Actions

Use a separate Ed25519 key pair for each publishing repository. Store each
complete OpenSSH private key as its own repository secret
`REPO_SFTP_PRIVATE_KEY`. Install only its public half for the matching SFTP user.
Use the protected environment `apk-signing` on all four repositories, including
the browser. Limit it to main and release tags. Store the shared P-384 PEM pair
as `APK_SIGNING_PRIVATE_KEY` and `APK_SIGNING_PUBLIC_KEY`. Never give the
production key to a compile job. See [APK bootstrap](apkv3.md).

Set the following repository variables on each project.

| Variable | Value |
|---|---|
| REPO_SFTP_USER | `repo-uflinux`, `repo-apps` or `repo-kernel` respectively |
| REPO_SFTP_HOST | The literal IPv6 address of the origin |
| REPO_SFTP_PORT | `22` |
| REPO_SFTP_KNOWN_HOSTS | Complete verified Ed25519 known_hosts entry for the address |
| APK_REPOSITORY_URL | `https://repo.uflinux.org/apk/v3.25/uflinux` |

The GitHub-hosted Ubuntu job checks IPv6 before starting the signing container.
It installs WARP from Cloudflare's signed Ubuntu repository only when the direct
probe fails. SFTP always uses the IPv6 origin and checks its host key.

Publish `.github/workflows/publish-apk.yml` and `repository/` from uflinux
first. The publisher requires a verified live manifest. If the origin is lost,
restore a verified snapshot and its objects from backup before resuming uploads.

Every signed apps collection from a release tag, scheduled build or manual
run with Publish enabled goes directly to the pinned SFTP publisher. A failed
build shard leaves its previous packages in place. Pull requests, branch
smoke tests and manual validation runs do not sign or publish packages.

With the three repositories
checked out side by side, run `python3 uflinux/repository/pin.py` at the
published uflinux commit. Commit both caller updates. Repeat the pinning step
when adopting a new publisher. Keep publisher code, host policy and client
trust keys in sync when adding packages or targets.

Trusted releases submit an artifact called `repository-input`. The shared
workflow reads the active signed manifest, verifies packages, replaces only
the caller's packages, signs the combined indexes and manifest and uploads
changed blobs. A final SFTP rename signals completion. The VM rechecks every
signature and package set, compares independently rebuilt indexes and switches
`live/current` atomically. Concurrent writers refresh their base and retry.
The workflow checks the receipt and verifies the public HTTPS response.

## Release downloads

Use the OS repository's existing SFTP credentials. A proxied AAAA for
`download.uflinux.org` points to the same origin as `repo.uflinux.org`.
After provisioning the origin, pipe the DNS token to
`/etc/uflinux-repo/acme-issue download.uflinux.org` and run
`sh install-downloads` in that directory. The weekly ACME job checks both
certificates. Directory listings cache for one minute and versioned images
cache for a year. Keep Cloudflare byte-range support enabled.

The `uflinux-downloads` service accepts requests only from the OS inbox.
It verifies the file size and SHA-256 in private storage, preserves a 5 GiB
reserve, and links a complete file into `/srv/uflinux/downloads/vVERSION/`.
Allow space for two copies during transfer. An existing image is immutable.
Check `/var/log/uflinux-downloads.log` for receipts.

The daily **Check image backups and retire older downloads** workflow verifies
the published release dates, GitHub part digests, total size, checksums and links
before requesting retirement. The origin also checks the live website catalog.
Missing or incomplete backups keep their originals. Retired URLs redirect to
the corresponding GitHub release. The workflow can also be run manually.

## Origin maintenance

On the dedicated Alpine VM, keep `feed.py` and the contents of
`repository/server/` under `/etc/uflinux-repo`. Install the three deploy
public keys as `uflinux.pub`, `apps.pub` and `kernel.pub` there and the single
`uflinux-2026.ec384.pub` under `keys/`. Install the verified x86_64 static
client from the bootstrap release as `/etc/uflinux-repo/bin/apk` (mode 0755).
Run `sh provision.sh` from that directory as root.
Back up active snapshots, objects and root-only ACME state separately.

Point a proxied AAAA record for `repo` at the origin, use Full (strict) and
preserve origin cache headers. Cache only immutable hash paths. Refresh the
nginx IPv6 allowlist when Cloudflare's published ranges change.
Use a DNS token scoped to uflinux.org with DNS edit and zone read access.
Store the zone ID in `/etc/uflinux-repo/cloudflare-zone` and pipe the token to `/etc/uflinux-repo/acme-issue` as root. The script uses Let's Encrypt
DNS-01 with `dns_cf` and EC P-384. acme.sh keeps the credential under
`/etc/acme` for unattended renewals. Supplying a replacement token triggers
a new DNS challenge.

Alpine crond runs `/etc/periodic/weekly/uflinux-acme` every Saturday at 03:00 UTC.
acme.sh installs the full chain and key under `/etc/uflinux-repo`. Its reload
hook verifies the certificate and nginx configuration before a graceful
reload. The weekly job checks the certificate nginx actually serves, retries
missed installations and sends failures to syslog as `uflinux-acme`.
Run the weekly script directly to check it without forcing a renewal.

Inspect `/var/log/uflinux-repo.log` and `/srv/uflinux/status` for rejected uploads.
The origin retains the active snapshot and two previous snapshots. For rollback,
pause publishing and verify the chosen snapshot before switching it as root.

```sh
set -eu
cd /srv/uflinux/live
previous=REPLACE_WITH_PREVIOUS_SNAPSHOT_ID
test -d "$previous"
openssl dgst -sha256 -verify /etc/uflinux-repo/keys/uflinux-2026.ec384.pub \
  -signature "$previous/manifest.sig" "$previous/manifest.json"
rc-service uflinux-repo stop
trap 'rc-service uflinux-repo start' EXIT
ln -s "$previous" .rollback
mv -Tf .rollback current
```

Check the published manifest and all four indexes before resuming releases.
