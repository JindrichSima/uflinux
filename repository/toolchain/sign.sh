#!/bin/sh
set -eu
umask 077
private=$(mktemp)
trap 'rm -f "$private"' EXIT
printf '%s\n' "$SIGNING_KEY" > "$private"
unset SIGNING_KEY
pub=uflinux-2026.ec384.pub
openssl pkey -in "$private" -pubout | cmp - "$pub"
mkdir -p /tmp/apk-trust
cp "$pub" /tmp/apk-trust/
for arch in x86_64 aarch64 riscv64 ppc64le; do
    test -s "apk.static-$arch"
    for package in apk-tools libapk apk-tools-static; do
        file="$package-3.0.12-r100.$arch.apk"
        apk adbsign --reset-signatures --allow-untrusted --compression zstd:9 --sign-key "$private" "$file"
        apk --keys-dir /tmp/apk-trust verify "$file"
    done
done
sha256sum apk.static-* *.apk "$pub" >SHA256SUMS
openssl dgst -sha384 -sign "$private" -out SHA256SUMS.sig SHA256SUMS
openssl dgst -sha384 -verify "$pub" -signature SHA256SUMS.sig SHA256SUMS
chmod 644 SHA256SUMS* *.apk
