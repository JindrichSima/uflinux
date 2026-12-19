#!/usr/bin/env python3
"""Validate UFLinux catalogs and report coverage against current source messages."""
import argparse
import collections
from pathlib import Path
import os
import re
import struct
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
# The repositories that publish message catalogs. Which catalogs a repository
# publishes is read from its own tree: every template found inside one of these
# directories is measured, so a domain added yesterday is covered today and a
# domain that moves does not leave a stale path behind. A repository in this list
# with no template still measured is reported, because a catalog nobody measured
# is not a catalog with no translations.
CATALOG_REPOS = ("docs", "store", "uflinux", "uflinux-chess", "uflinux-files",
                 "uflinux-hardinfo2-gtk4", "uflinux-rds", "uflinux-webbrowser",
                 "webpage")
# Build output and vendor trees: they can hold a copy of a template that is the
# output of a build rather than the source of a catalog.
IGNORED = {"dist", "node_modules", "target", "build", ".git", "__pycache__"}


def domains(root):
    """Every catalog the checkout declares, as (directory, domain) pairs."""
    found = []
    for repo in CATALOG_REPOS:
        tree = root / repo
        if not tree.is_dir():
            continue
        for directory, children, files in os.walk(tree):
            children[:] = sorted(name for name in children if name not in IGNORED)
            for template in sorted(files):
                domain = template[:-len(".pot")] if template.endswith(".pot") else ""
                # A template belongs to a catalog only where a locale list and a
                # catalog of the same name sit beside it.
                if domain and (Path(directory) / f"{domain}.pot").is_file() \
                        and (Path(directory) / "GNOME-LINGUAS").is_file():
                    found.append((Path(directory).relative_to(root), domain))
    return found


DOMAINS = domains(ROOT)

def messages(mo):
    """Return fully translated MO entries, including context and plural source IDs."""
    endian = "<" if mo[:4] == b"\xde\x12\x04\x95" else ">"
    magic, _version, size, originals, translations = struct.unpack_from(endian + "5I", mo)
    if magic != 0x950412DE:
        raise ValueError("Invalid gettext message catalog")

    def strings(offset):
        for length, pos in struct.iter_unpack(endian + "2I", mo[offset:offset + 8 * size]):
            yield mo[pos:pos + length]

    entries = dict(zip(strings(originals), strings(translations), strict=True))
    header = entries.pop(b"", b"")
    plural_forms = re.search(rb"(?im)^Plural-Forms:.*?nplurals\s*=\s*(\d+)", header)
    nplurals = int(plural_forms[1]) if plural_forms else 2
    return {
        key for key, value in entries.items()
        if value and (b"\0" not in key
                      or (value.count(b"\0") == nplurals - 1 and all(value.split(b"\0"))))
    }


def template_messages(path):
    # msgen gives template entries a temporary translation so msgfmt emits them.
    template = path.read_bytes().replace(b"charset=CHARSET", b"charset=UTF-8")
    template = template.replace(b"nplurals=INTEGER; plural=EXPRESSION;", b"nplurals=2; plural=n != 1;")
    source = subprocess.check_output(["msgen", "-o", "-", "-"], input=template)
    return messages(subprocess.check_output(["msgfmt", "-o", "-", "-"], input=source))


def inherited_from(code):
    # Mirrors Language::catalog_codes in settings/locale. A script variant must
    # never take translations from a catalog for a different script.
    if code in {"be@latin", "sr@latin", "uz@cyrillic", "zh_CN", "zh_TW"}:
        return None
    if code == "zh_HK":
        return "zh_TW"
    if code in {"ca@valencia", "sr@ije"}:
        return code.split("@", 1)[0]
    return code.split("_", 1)[0] if "_" in code else None


def main(argv=None):
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--csv", action="store_true")
    parser.add_argument("--domain", action="append",
                        help="Check only this domain. May be repeated.")
    parser.add_argument("--staged", type=Path, help="Read installed catalogs from this package staging root.")
    parser.add_argument("--require-complete", action="store_true",
                        help="Fail if any supported locale still needs translations.")
    parser.add_argument("--min-coverage", type=int, metavar="PCT",
                        help="Fail if any locale translates less than PCT percent of a domain. "
                             "Domains are translated to different depths, and a domain that "
                             "quietly falls behind its peers is how a catalogue ends up half "
                             "empty in the languages nobody tests.")
    args = parser.parse_args(argv)
    by_locale = collections.Counter()
    expected = None
    valid = True
    measured = {directory.parts[0] for directory, _ in DOMAINS}
    absent = [f"{repo} (the repository is not in this checkout)" for repo in CATALOG_REPOS
              if repo not in measured]
    absent += sorted(f"{name} (--domain)" for name in set(args.domain or ())
                     if name not in {domain for _, domain in DOMAINS})
    if args.csv:
        print("domain,locale,translated,source_messages")
    for directory, domain in DOMAINS:
        if args.domain and domain not in args.domain:
            continue
        path = ROOT / directory
        codes = sorted(line for line in (path / "GNOME-LINGUAS").read_text().splitlines()
                       if line and not line.startswith("#"))
        if expected is None:
            expected = codes
        if expected != codes or len(set(codes)) != len(codes):
            raise SystemExit(f"{path}: locale list differs from the other domains")
        source = template_messages(path / f"{domain}.pot")
        catalogs = {}
        for code in codes:
            filename = f"{domain}-{code}.po" if domain == "uflinux-install" else f"{code}.po"
            try:
                if args.staged:
                    mo = (args.staged / "usr/share/locale" / code / "LC_MESSAGES" / f"{domain}.mo").read_bytes()
                else:
                    mo = subprocess.check_output(["msgfmt", "--check", "-o", "-", path / filename])
                catalogs[code] = messages(mo) & source
            except (OSError, ValueError, struct.error, subprocess.CalledProcessError) as error:
                print(f"{domain} {code}: {error}", file=sys.stderr)
                valid = False
        completed = 0
        empty = 0
        incomplete = []
        # The mean says how far a domain is from done; the worst locale says whether one
        # language is being left behind by more than the rest. Both are needed, because a
        # domain can average 98 % while one locale sits at 60 %.
        percent = []
        for code in codes:
            direct = catalogs.get(code, set())
            effective = direct | catalogs.get(inherited_from(code), set())
            by_locale[code] += len(effective)
            completed += len(effective)
            empty += not effective
            percent.append((len(effective) / len(source) * 100, code))
            if len(effective) != len(source):
                incomplete.append(f"{code} ({len(source) - len(effective)})")
            if args.csv:
                print(f"{domain},{code},{len(effective)},{len(source)}")
        worst, worst_code = min(percent)
        mean = sum(value for value, _ in percent) / len(percent)
        if not args.csv:
            print(f"{domain}: {completed:,}/{len(codes) * len(source):,} translated, "
                  f"including locale fallback ({mean:.1f}% mean, worst {worst_code} {worst:.1f}%); "
                  f"{empty} of {len(codes)} locales have no translated entries")
        if args.min_coverage is not None and worst < args.min_coverage:
            print(f"{domain}: {worst_code} translates {worst:.1f}% of this domain, under the "
                  f"required {args.min_coverage}%", file=sys.stderr)
            valid = False
        if args.require_complete and incomplete:
            print(f"{domain}: missing translations for {', '.join(incomplete)}", file=sys.stderr)
            valid = False
    for note in absent:
        # Where the CSV goes is a machine, so the note goes to the stream a person reads.
        print(f"not checked, no catalog template was measured: {note}",
              file=sys.stderr if args.csv else sys.stdout)
    if expected is None:
        raise SystemExit("None of the requested domains is in this checkout")
    if not args.csv:
        print("Locales with zero translated entries across the checked domains:",
              ", ".join(sorted(code for code in expected if not by_locale[code])) or "none")
    return 0 if valid else 1

if __name__ == "__main__":
    raise SystemExit(main())
