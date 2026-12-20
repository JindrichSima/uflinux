"""Export static clients from the same signed packages used by the OS."""
import os
from pathlib import Path
import shutil

import apk3
from builder import ARCHES, extract_client, run, sha


def export(repository, output):
    private = os.environ.pop("APK_SIGNING_PRIVATE_KEY")
    output.mkdir(parents=True, exist_ok=True)
    public = output / apk3.KEY
    shutil.copyfile(repository / apk3.KEY, public)
    if sha(public) != apk3.FINGERPRINT:
        raise ValueError("Unexpected bootstrap signing key")
    assets = [public]
    for arch in sorted(ARCHES):
        client = output / f"apk.static-{arch}"
        extract_client(repository, arch, client)
        assets.append(client)
    manifest = output / "apk-tools.SHA256SUMS"
    manifest.write_text("".join(f"{sha(p)}  {p.name}\n" for p in assets))
    signature = output / "apk-tools.SHA256SUMS.sig"
    run(["openssl", "dgst", "-sha384", "-sign", "/dev/stdin", "-out", signature,
         manifest], input=private.strip().encode() + b"\n")
    run(["openssl", "dgst", "-sha384", "-verify", public, "-signature", signature, manifest])


if __name__ == "__main__":
    export(Path("out/repository"), Path("out/bootstrap"))
