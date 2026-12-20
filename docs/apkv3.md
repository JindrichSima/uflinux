# Upgrading to the UFLinux APKv3 repository

UFLinux publishes APKv3 packages and signed `Packages.adb` indexes compressed with Zstandard level 9 on x86_64, aarch64, riscv64 and ppc64le. The Alpine 3.25 package manager lacks this decoder. Installing the standalone zstd utility does not add support to libapk.

The repository line remains `v3 https://repo.uflinux.org/apk/v3.25/uflinux`. Alpine main and community remain available with their own trust roots.

## Existing installations

Back up the system before upgrading. Wait for the new feed to be activated. A fresh installation from the new ISO includes everything required.

1. Obtain a trusted copy of `repository/toolchain/bootstrap.sh` from the UFLinux source release. Review it before running it as root.
2. Verify the SHA-256 digest of the PEM file `uflinux-2026.ec384.pub` through an independent channel. The expected digest is `c0889f8c7cf1fcc23effb93bf58eba4673334ffa8bf238fb42f8f647d42718c5`.
3. Remove retired UFLinux repository entries from `/etc/apk/repositories` and `/etc/apk/repositories.d/*.list`. Preserve the two Alpine entries and the unified line shown above. The bootstrap adds the unified line if missing.
4. Ensure curl and OpenSSL are installed. Run `doas sh repository/toolchain/bootstrap.sh` from the source checkout. Reboot after the upgrade.

The script checks the new key, the detached SHA-384 signature of the bootstrap manifest, and the architecture-specific static client checksum before executing it. It verifies the new index, simulates installation, installs the Zstandard-enabled package manager and retires known UFLinux keys. It stops if the new repository is unavailable. Never bypass signature verification.

## Maintenance

The protected GitHub environment `apk-signing` in each of uflinux, apps, kernel and uflinux-webbrowser holds the same P-384 key pair. Keep the private key out of build artifacts and the origin.

The regular OS matrix builds apk-tools, libapk and apk-tools-static for each architecture. The image job extracts its client from the signed static APK. Version tags publish the packages to the unified feed and attach the four static clients, public key, `apk-tools.SHA256SUMS` and its detached SHA-384 signature to the OS release.

The initial compiler environment uses a previously verified client. Keep its version and manifest digest independent of the recipe. When rotating the seed, verify the OS release manifest against the pinned key first, then update the release URL, manifest filenames and digest in both copies of `scripts/apk3.py` and the URL and filenames in `repository/toolchain/bootstrap.sh`. Test with an empty cache before merging.

All build targets use Clang 23, LLD, -O3 and full LTO. The UFLinux release package provides the virtual capability `uflinux-apk-zstd`, which is exactly what a stock package manager lacks, and the recipe tracks Alpine's own apk-tools version with the revision that marks it ours: an image upgrades its package manager from whichever feed offers the newest one, and an apk without the decoder cannot read this feed's index. The recipe's source is the upstream tag archive mirrored as a release asset named `apk-tools-<version>-r100`, uploaded before the recipe is bumped, because GitLab refuses archive downloads from the build runners and Alpine's distfiles mirror carries a version only days after its release.
