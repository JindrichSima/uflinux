#!/usr/bin/env bash
set -euo pipefail
probe() { nc -6 -z -w 8 "$REPO_SFTP_HOST" "$REPO_SFTP_PORT"; }
if probe; then exit 0; fi
# Use Cloudflare's signed Ubuntu 24.04 repository only on runners without IPv6.
curl -fsSL https://pkg.cloudflareclient.com/pubkey.gpg -o "$RUNNER_TEMP/warp.asc"
test "$(gpg --show-keys --with-colons "$RUNNER_TEMP/warp.asc" | awk -F: '$1=="fpr"{print $10; exit}')" = C068A2B5771775193CBE1F2F6E2DD2174FA1C3BA
gpg --dearmor < "$RUNNER_TEMP/warp.asc" | sudo tee /usr/share/keyrings/warp.gpg >/dev/null
echo 'deb [signed-by=/usr/share/keyrings/warp.gpg] https://pkg.cloudflareclient.com/ noble main' | sudo tee /etc/apt/sources.list.d/warp.list
sudo apt-get update -qq
sudo apt-get install -y --no-install-recommends cloudflare-warp
sudo systemctl start warp-svc
warp-cli --accept-tos registration new
warp-cli --accept-tos connect
for _ in {1..20}; do
    if probe; then exit 0; fi
    sleep 2
done
echo 'SSH over IPv6 is unreachable' >&2
exit 1
