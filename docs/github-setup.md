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
packages and preserves their signatures. ISO and device images stay on GitHub Releases.

## GitHub Actions

Use a separate Ed25519 key pair for each publishing repository. Store each
complete OpenSSH private key as its own repository secret
`REPO_SFTP_PRIVATE_KEY`. Install only its public half for the matching SFTP user.
Keep the existing production signing keys. The OS and apps workflows use
`APK_SIGNING_PRIVATE_KEY` and `APK_SIGNING_PUBLIC_KEY`. The kernel workflow
passes `UFLINUX_APK_SIGNING_KEY` to the publisher. The deployed OS, apps and
kernel public keys currently represent the same signing identity. The browser
has a separate identity. Changing this requires coordinated trust updates on
the origin and clients.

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
first. Run **Publish unified APK repository** once on main with the verified
seed available on the VM. This creates the first signed snapshot. The origin
rejects initialization after that snapshot exists. With the three repositories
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

## Origin maintenance

On the dedicated Alpine VM, keep `feed.py` and the contents of
`repository/server/` under `/etc/uflinux-repo`. Install the three deploy
public keys as `uflinux.pub`, `apps.pub` and `kernel.pub` there and the four
client signing keys under `keys/`. The OS key `uflinux.ec.pub` is a copy of
`uflinux3.ec384.pub`. Run `sh provision.sh` from that directory as root.
Keep the verified seed and its project/architecture/file to SHA-256 map
`/srv/uflinux/seed/seed.json` backed up until initialization succeeds.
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
openssl dgst -sha256 -verify /etc/uflinux-repo/keys/uflinux.ec.pub \
  -signature "$previous/manifest.sig" "$previous/manifest.json"
rc-service uflinux-repo stop
trap 'rc-service uflinux-repo start' EXIT
ln -s "$previous" .rollback
mv -Tf .rollback current
```

Check the published manifest and all four indexes before resuming releases.
