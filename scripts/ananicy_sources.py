"""Source selection and provenance for the bundled Ananicy package."""
import argparse
import hashlib
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import tempfile
import time
import urllib.error
import urllib.request


PACKAGE = "uflinux-ananicy"
DAEMON = "ananicy-cpp"
RULES = "cachyos-ananicy-rules"
PROVENANCE = Path("usr/share/uflinux/upstream") / (PACKAGE + ".json")
REPOSITORIES = {
    DAEMON: "https://gitlab.com/ananicy-cpp/ananicy-cpp.git",
    RULES: "https://github.com/CachyOS/ananicy-rules.git",
}
MANIFEST = "sources.json"
STABLE = re.compile(r"v?(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\Z")
COMMIT = re.compile(r"[0-9a-f]{40}\Z")
DIGEST = re.compile(r"[0-9a-f]{128}\Z")


def release_response(url):
    headers = {"User-Agent": "UFLinux-build", "Accept": "application/json"}
    token = os.environ.get("GH_TOKEN")
    if token and url.startswith("https://api.github.com/"):
        headers["Authorization"] = f"Bearer {token}"
    request = urllib.request.Request(url, headers=headers)
    for delay in (1, 4, None):
        try:
            with urllib.request.urlopen(request, timeout=30) as response:
                return json.load(response)
        except (urllib.error.URLError, TimeoutError) as error:
            if delay is None or (isinstance(error, urllib.error.HTTPError)
                                 and error.code not in (429, 500, 502, 503, 504)):
                raise
            time.sleep(delay)


def latest_release(origin):
    if origin == DAEMON:
        # GitLab orders these by release date, including upcoming and beta releases.
        for page in range(1, 11):
            releases = release_response("https://gitlab.com/api/v4/projects/26059766/releases"
                                         f"?per_page=20&page={page}")
            for release in releases:
                tag = release["tag_name"]
                if not release.get("upcoming_release") and STABLE.fullmatch(tag):
                    commit = release["commit"]["id"]
                    if not COMMIT.fullmatch(commit):
                        raise ValueError(f"Invalid release commit for {origin} {tag}")
                    return tag, commit
            if len(releases) < 20:
                break
    else:
        release = release_response("https://api.github.com/repos/CachyOS/ananicy-rules/releases/latest")
        tag = release["tag_name"]
        if not release.get("draft") and not release.get("prerelease") and STABLE.fullmatch(tag):
            return tag, None
    raise ValueError(f"No stable release found for {origin}")


def canonical(entry):
    return json.dumps(entry, sort_keys=True, indent=2) + "\n"


def validate(manifest):
    if not isinstance(manifest, dict) or set(manifest) != set(REPOSITORIES):
        raise ValueError("Ananicy source manifest must contain both upstream projects")
    for origin, entry in manifest.items():
        if (not isinstance(entry, dict) or set(entry) != {"version", "tag", "commit", "sha512"}
                or not all(isinstance(value, str) for value in entry.values())
                or not STABLE.fullmatch(entry["tag"]) or entry["version"] != entry["tag"].removeprefix("v")
                or not COMMIT.fullmatch(entry["commit"]) or not DIGEST.fullmatch(entry["sha512"])):
            raise ValueError(f"Invalid Ananicy source identity for {origin}")
    return manifest


def checksum(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha512").hexdigest()


def bundle_archive(directory, entry):
    archive = directory / (entry["sha512"] + ".tar.gz")
    if checksum(archive) != entry["sha512"]:
        raise ValueError(f"Ananicy source archive checksum mismatch: {archive.name}")
    return archive


def read_bundle(directory):
    manifest = validate(json.loads((directory / MANIFEST).read_text()))
    for origin, entry in manifest.items():
        try:
            bundle_archive(directory, entry)
        except (OSError, ValueError) as error:
            raise ValueError(f"{origin} {entry['tag']}: {error}") from error
    return manifest


def package_version(manifest):
    validate(manifest)
    return manifest[DAEMON]["version"] + "." + manifest[RULES]["version"]


def stage_recipe(recipe_dir, bundle, manifest, cache):
    """Prepare a staged APKBUILD without editing the source checkout."""
    checksums = []
    for origin, entry in manifest.items():
        filename = f"{origin}-{entry['version']}.tar.gz"
        archive = bundle_archive(bundle, entry)
        if archive != cache / archive.name:
            shutil.copyfile(archive, cache / archive.name)
        shutil.copyfile(archive, recipe_dir / filename)
        checksums.append(f"{entry['sha512']}  {filename}\n")
    provenance = recipe_dir / "upstream.json"
    provenance.write_text(canonical(manifest))
    checksums.append(f"{checksum(provenance)}  upstream.json\n")
    recipe = recipe_dir / "APKBUILD"
    text = recipe.read_text().replace('sha512sums="\n', 'sha512sums="\n' + "".join(checksums), 1)
    versions = {"pkgver": package_version(manifest), "_daemonver": manifest[DAEMON]["version"],
                "_rulesver": manifest[RULES]["version"]}
    recipe.write_text(re.sub(r"^(pkgver|_daemonver|_rulesver)=.*$",
                             lambda match: f"{match[1]}={versions[match[1]]}", text, flags=re.M))


def fetch_archive(origin, tag, expected_commit, directory):
    repo = directory / "repo"
    subprocess.run(["git", "init", "--quiet", "--bare", repo], check=True)
    git = ["git", "-C", repo]
    subprocess.run([*git, "fetch", "--quiet", "--depth=1", "--no-tags", REPOSITORIES[origin],
                    f"refs/tags/{tag}"], check=True, timeout=150)
    commit = subprocess.check_output([*git, "rev-parse", "FETCH_HEAD^{commit}"], text=True).strip()
    if not COMMIT.fullmatch(commit) or (expected_commit and commit != expected_commit):
        raise ValueError(f"Release tag {tag} changed while fetching {origin}")
    version = tag.removeprefix("v")
    raw = directory / "source.tar"
    archive = directory / "source.tar.gz"
    with raw.open("wb") as stream:
        subprocess.run([*git, "-c", "tar.umask=0002", "archive", "--format=tar",
                        "--prefix=" + origin + "-" + version + "/", commit], stdout=stream, check=True)
    with archive.open("wb") as stream:
        subprocess.run(["gzip", "-n", "-9", "-c", raw], stdout=stream, check=True)
    return archive, {"version": version, "tag": tag, "commit": commit, "sha512": checksum(archive)}


def resolve(directory):
    directory.mkdir(parents=True, exist_ok=True)
    manifest = {}
    for origin in REPOSITORIES:
        tag = None
        try:
            tag, commit = latest_release(origin)
            with tempfile.TemporaryDirectory(prefix="source-", dir=directory) as work:
                archive, entry = fetch_archive(origin, tag, commit, Path(work))
                archive.replace(directory / (entry["sha512"] + ".tar.gz"))
                manifest[origin] = entry
        except (OSError, ValueError, KeyError, subprocess.SubprocessError) as error:
            raise RuntimeError(f"Could not resolve {origin}{' ' + tag if tag else ''}: {error}") from error
    with tempfile.NamedTemporaryFile(mode="w", dir=directory, delete=False) as output:
        output.write(canonical(manifest))
    Path(output.name).replace(directory / MANIFEST)
    return manifest


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--output", type=Path, required=True)
    args = parser.parse_args()
    try:
        print(canonical(resolve(args.output)), end="")
    except RuntimeError as error:
        parser.exit(1, f"{error}\n")


if __name__ == "__main__":
    main()
