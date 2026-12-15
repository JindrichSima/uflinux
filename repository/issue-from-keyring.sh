#!/bin/bash
set -euo pipefail
secret-tool lookup service cloudflare-uflinux account deployment |
    ssh -o StrictHostKeyChecking=yes -o BatchMode=yes "root@$(cat "$HOME/.config/uflinux-repo/host")" /etc/uflinux-repo/acme-issue
