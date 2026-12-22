#!/usr/bin/env python3
"""Report translation rows written in a script the locale does not use.

Latin letters are always allowed beside a local script: a brand, a command, a file
name and a hardware acronym stay as they are. Anything else from another script is a
damaged row. Nothing writes a Sinhala letter into a Tibetan sentence or a Cyrillic
one into a Croatian word on purpose, and a replacement character is never text.

The damage is real and it is invisible to every other gate: `msgfmt` accepts a filled
row, and a coverage gate counts it. Rows arrive that way from translation platforms
and from machine-translation pipelines that substitute a look-alike character.

Usage:
    scripts/localization-script-audit.py [--max-foreign N] [--list] [directory]

Exit status is 0 while the number of damaged rows is at or below --max-foreign
(unlimited without it), 1 above it.
"""

from __future__ import annotations

import argparse
import collections
import glob
import sys
from pathlib import Path

SCRIPT_OF = [
    (0x0600, 0x06FF, "Arabic"), (0x0590, 0x05FF, "Hebrew"), (0x0400, 0x04FF, "Cyrillic"),
    (0x0370, 0x03FF, "Greek"), (0x0530, 0x058F, "Armenian"), (0x0E00, 0x0E7F, "Thai"),
    (0x0E80, 0x0EFF, "Lao"), (0x1000, 0x109F, "Myanmar"), (0x10A0, 0x10FF, "Georgian"),
    (0x1200, 0x137F, "Ethiopic"), (0x0F00, 0x0FFF, "Tibetan"), (0x0900, 0x097F, "Devanagari"),
    (0x0980, 0x09FF, "Bengali"), (0x0A00, 0x0A7F, "Gurmukhi"), (0x0A80, 0x0AFF, "Gujarati"),
    (0x0B00, 0x0B7F, "Oriya"), (0x0B80, 0x0BFF, "Tamil"), (0x0C00, 0x0C7F, "Telugu"),
    (0x0C80, 0x0CFF, "Kannada"), (0x0D00, 0x0D7F, "Malayalam"), (0x0D80, 0x0DFF, "Sinhala"),
    (0x1780, 0x17FF, "Khmer"), (0x3040, 0x30FF, "CJK"), (0x3400, 0x4DBF, "CJK"),
    (0x4E00, 0x9FFF, "CJK"), (0xAC00, 0xD7AF, "Hangul"), (0xF900, 0xFAFF, "CJK"),
    (0xFF60, 0xFFEF, "CJK"), (0x1800, 0x18AF, "Mongolian"), (0x2D80, 0x2FDF, "Tifinagh"),
]

# The script a locale is written in. Latin-only locales are absent.
EXPECT = {
    "be": "Cyrillic", "bg": "Cyrillic", "kk": "Cyrillic", "ky": "Cyrillic", "mk": "Cyrillic",
    "mn": "Cyrillic", "ru": "Cyrillic", "sr": "Cyrillic", "sr@ije": "Cyrillic",
    "tg": "Cyrillic", "tt": "Cyrillic", "uk": "Cyrillic", "uz@cyrillic": "Cyrillic",
    "el": "Greek", "zh": "CJK", "zh_CN": "CJK", "zh_TW": "CJK", "zh_HK": "CJK",
    "ar": "Arabic", "ckb": "Arabic", "fa": "Arabic", "ku": "Arabic", "ps": "Arabic",
    "ug": "Arabic", "ur": "Arabic", "he": "Hebrew", "yi": "Hebrew",
    "hi": "Devanagari", "mr": "Devanagari", "ne": "Devanagari", "as": "Bengali",
    "bn": "Bengali", "bn_IN": "Bengali", "pa": "Gurmukhi", "gu": "Gujarati", "or": "Oriya",
    "ta": "Tamil", "te": "Telugu", "kn": "Kannada", "ml": "Malayalam", "si": "Sinhala",
    "th": "Thai", "lo": "Lao", "km": "Khmer", "bo": "Tibetan", "my": "Myanmar",
    "ka": "Georgian", "hy": "Armenian", "am": "Ethiopic", "ja": "CJK", "ko": "Hangul",
}

# Punctuation shared across scripts, and the sign a script borrows from its neighbour.
SHARED = set("…·—–’‘“”«»、。།༎་ًٌٍَُِّْ\u200c\u200d\u02bc\u02bb\u0964\u0965"
             "،؛٪؟۔ᠠᠡᠢᠣᠤᠥᠦᠧᠨᠩᠪᠫᠬᠭᠮᠮᠯᠭ")


def script_of(ch: str) -> str | None:
    for lo, hi, name in SCRIPT_OF:
        if lo <= ord(ch) <= hi:
            return name
    return None


def foreign(locale: str, text: str) -> set[str]:
    """Scripts the row uses that this locale does not write in."""
    want = EXPECT.get(locale)
    allowed = {"Latin"} if want is None else {want, "Latin"}
    out: set[str] = set()
    for ch in text:
        if ch == "\ufffd":
            out.add("REPLACEMENT")
        elif ord(ch) > 0x0370 and ch not in SHARED:
            name = script_of(ch)
            if name and name not in allowed:
                out.add(name)
    return out


def locale_of(path: str) -> str:
    name = Path(path).stem
    for prefix in ("uflinux-install-", "uflinux-"):
        if name.startswith(prefix):
            return name[len(prefix):]
    return name


def msgstrs(text: str) -> list[tuple[str, list[str]]]:
    """(msgid, msgstrs) for every entry, read without importing a PO library."""
    entries, key, values, msgid = [], None, [], None
    for line in text.splitlines():
        if line.startswith("msgctxt ") or line.startswith("#"):
            continue
        if line.startswith("msgid "):
            if key is not None:
                entries.append((key, values))
            key, values = _unquote(line[6:]), []
            msgid = "msgid"
        elif line.startswith("msgid_plural "):
            pass
        elif line.startswith("msgstr") and "[" in line:
            values.append(_unquote(line[line.index("]") + 2:]))
        elif line.startswith("msgstr "):
            if key is not None:
                values.append(_unquote(line[7:]))
        elif line.startswith('"'):
            if values:
                values[-1] += _unquote(line)
            elif key is not None:
                key += _unquote(line)
    if key is not None:
        entries.append((key, values))
    return [(k, v) for k, v in entries if k and v]


def _unquote(token: str) -> str:
    body = token.strip()
    if body.startswith('"') and body.endswith('"'):
        body = body[1:-1]
    return (body.replace("\\n", "\n").replace("\\t", "\t")
            .replace('\\"', '"').replace("\\\\", "\\"))


def main(argv: list[str]) -> int:
    ap = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    ap.add_argument("root", nargs="?", default=".", help="tree to walk (default: here)")
    ap.add_argument("--max-foreign", type=int, help="fail above this many damaged rows")
    ap.add_argument("--list", action="store_true", help="print every damaged row")
    args = ap.parse_args(argv)

    counts: collections.Counter[str] = collections.Counter()
    kinds: collections.Counter[str] = collections.Counter()
    rows = 0
    for path in sorted(glob.glob(str(Path(args.root) / "**/*.po"), recursive=True)):
        if any(x in path for x in ("/kernel/", "node_modules", "/target/", "/.git/")):
            continue
        locale = locale_of(path)
        for msgid, strings in msgstrs(Path(path).read_text(encoding="utf-8",
                                                           errors="surrogateescape")):
            bad = foreign(locale, strings[0])
            if not bad:
                continue
            rows += 1
            counts[path] += 1
            for b in bad:
                kinds[b] += 1
            if args.list:
                print("%-60s %-40s %s  %s" % (path, msgid[:40].replace("\n", " "),
                                              sorted(bad), strings[0][:40].replace("\n", " ")))
    if not args.list:
        for path, n in counts.most_common(40):
            print("%-64s %5d" % (path, n))
    print("%d damaged rows in %d catalogues; scripts seen: %s"
          % (rows, len(counts), ", ".join("%s %d" % kv for kv in kinds.most_common())))
    return 1 if args.max_foreign is not None and rows > args.max_foreign else 0


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
