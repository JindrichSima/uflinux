#!/usr/bin/env python3
"""Check all UFLinux catalogs and report translation coverage in a shared checkout."""
import collections
import os
from pathlib import Path
import re
import subprocess
import sys

ROOT = Path(__file__).resolve().parents[2]
DOMAINS = {
    "docs/po": "uflinux-docs",
    "store/po": "uflinux-software",
    "uflinux/aports/uflinux": "uflinux-install",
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

def main():
    by_locale = collections.Counter()
    expected = None
    valid = True
    if "--csv" in sys.argv:
        print("domain,locale,translated,source_messages")
    for directory, domain in DOMAINS.items():
        path = ROOT / directory
        codes = sorted(line for line in (path / "GNOME-LINGUAS").read_text().splitlines()
                       if line and not line.startswith("#"))
        if expected is None:
            expected = codes
        if expected != codes or len(set(codes)) != len(codes):
            raise SystemExit(f"{path}: locale list differs from the other domains")
        messages = sum(line.startswith("msgid ") for line in
                       (path / f"{domain}.pot").read_text().splitlines()) - 1
        completed = 0
        empty = 0
        for code in codes:
            filename = f"{domain}-{code}.po" if domain == "uflinux-install" else f"{code}.po"
            result = subprocess.run(
                ["msgfmt", "--check", "--statistics", "-o", os.devnull, path / filename],
                stderr=subprocess.PIPE, text=True, env={**os.environ, "LC_ALL": "C"},
            )
            if result.returncode:
                print(result.stderr, file=sys.stderr, end="")
                valid = False
                continue
            match = re.search(r"(\d+) translated messages?", result.stderr)
            translated = int(match[1]) if match else 0
            by_locale[code] += translated
            completed += translated
            empty += translated == 0
            if "--csv" in sys.argv:
                print(f"{domain},{code},{translated},{messages}")
        if "--csv" not in sys.argv:
            print(f"{domain}: {completed:,}/{len(codes) * messages:,} translated; "
                  f"{empty} of {len(codes)} catalogs have no translated entries")
    if "--csv" not in sys.argv:
        print("Locales with zero translated entries across all domains:",
              ", ".join(sorted(code for code in expected if not by_locale[code])) or "none")
    return 0 if valid else 1

if __name__ == "__main__":
    raise SystemExit(main())
