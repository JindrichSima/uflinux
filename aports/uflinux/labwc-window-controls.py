#!/usr/bin/env python3
"""Build UFLinux's window-control artwork over the packaged labwc theme."""

import argparse
from pathlib import Path


GLYPHS = {
    "iconify": "M 13,21 H 21",
    "max": "M 12.5,12.5 H 21.5 V 21.5 H 12.5 Z",
    "max_toggled": "M 12,15 H 19 V 22 H 12 Z M 15,12 H 22 V 19",
    "close": "M 13,13 L 21,21 M 21,13 L 13,21",
}

THEME_GEOMETRY = {
    "window.button.height": 34,
    "window.button.width": 34,
    "window.button.spacing": 3,
    "window.titlebar.padding.height": 6,
    "window.titlebar.padding.width": 7,
}


def set_geometry(themerc: Path) -> None:
    settings = themerc.read_text().splitlines()
    settings = [
        line for line in settings if line.partition(":")[0] not in THEME_GEOMETRY
    ]
    settings.extend(f"{key}: {value}" for key, value in THEME_GEOMETRY.items())
    themerc.write_text("\n".join(settings) + "\n")


def install_controls(directory: Path, foreground: str) -> None:
    directory.mkdir(parents=True, exist_ok=True)
    for focused, backdrop in (("active", 1.0), ("inactive", 0.65)):
        for hover, disc in (("", 0.10), ("_hover", 0.18)):
            for name, path in GLYPHS.items():
                svg = f'''<svg xmlns="http://www.w3.org/2000/svg" width="34" height="34" viewBox="0 0 34 34">
  <circle cx="17" cy="17" r="12" fill="{foreground}" opacity="{disc * backdrop:.3f}"/>
  <path d="{path}" fill="none" stroke="{foreground}" stroke-width="2"
        stroke-linecap="round" stroke-linejoin="round" opacity="{backdrop}"/>
</svg>
'''
                (directory / f"{name}{hover}-{focused}.svg").write_text(svg)


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("theme_directory", type=Path)
    parser.add_argument("light_directory", type=Path)
    args = parser.parse_args()
    set_geometry(args.theme_directory / "themerc")
    install_controls(args.theme_directory, "#fafafa")
    install_controls(args.light_directory, "#262626")
