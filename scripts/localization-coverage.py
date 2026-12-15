#!/usr/bin/env python3
"""Validate UFLinux catalogs and report coverage against current source messages."""
import argparse
import collections
from pathlib import Path
import re
import struct
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
DOMAINS = {
    "docs/po": "uflinux-docs",
    "store/po": "uflinux-software",
    "uflinux/aports/uflinux-install": "uflinux-install",
    "uflinux/settings/po/oobe": "uflinux-oobe",
    "uflinux/settings/po/installer": "uflinux-installer",
    "uflinux/settings/po/portal": "uflinux-portal",
    "uflinux/settings/po/screencapture": "uflinux-screencapture",
    "uflinux/settings/po/settings": "uflinux-settings",
    "uflinux-chess/po": "uflinux-chess",
    "uflinux-files/po": "uflinux-files",
    "uflinux-hardinfo2-gtk4/po": "hardinfo2",
    "uflinux-rds/po/ctl": "uflinux-rds",
    "uflinux-rds/po/web": "uflinux-rds-web",
    "uflinux-webbrowser/extensions/codec-filter/po": "uflinux-codec-filter",
    "webpage/po": "uflinux-webpage",
}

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
    parser.add_argument("--domain", action="append", choices=DOMAINS.values(),
                        help="Check only this domain. May be repeated.")
    parser.add_argument("--staged", type=Path, help="Read installed catalogs from this package staging root.")
    parser.add_argument("--require-complete", action="store_true",
                        help="Fail if any supported locale still needs translations.")
    args = parser.parse_args(argv)
    by_locale = collections.Counter()
    expected = None
    valid = True
    if args.csv:
        print("domain,locale,translated,source_messages")
    for directory, domain in DOMAINS.items():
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
        for code in codes:
            direct = catalogs.get(code, set())
            effective = direct | catalogs.get(inherited_from(code), set())
            by_locale[code] += len(effective)
            completed += len(effective)
            empty += not effective
            if len(effective) != len(source):
                incomplete.append(f"{code} ({len(source) - len(effective)})")
            if args.csv:
                print(f"{domain},{code},{len(effective)},{len(source)}")
        if not args.csv:
            print(f"{domain}: {completed:,}/{len(codes) * len(source):,} translated, including locale fallback; "
                  f"{empty} of {len(codes)} locales have no translated entries")
        if args.require_complete and incomplete:
            print(f"{domain}: missing translations for {', '.join(incomplete)}", file=sys.stderr)
            valid = False
    if not args.csv:
        print("Locales with zero translated entries across the checked domains:",
              ", ".join(sorted(code for code in expected if not by_locale[code])) or "none")
    return 0 if valid else 1

if __name__ == "__main__":
    raise SystemExit(main())
