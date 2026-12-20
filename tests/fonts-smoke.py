#!/usr/bin/env python3
"""Check font selection on the installed desktop, including the actual GTK glyph run."""
import subprocess

import gi

gi.require_version("Gtk", "4.0")
from gi.repository import Gio, Gtk

for pattern, family in {
    "sans-serif": "Ubuntu Sans",
    "system-ui": "Ubuntu Sans",
    "UFlinux missing family": "Ubuntu Sans",
    "serif": "Noto Serif",
    "monospace": "Ubuntu Sans Mono",
    "Ubuntu Nerd Font": "Ubuntu Sans",
    "UbuntuMono Nerd Font Mono": "Ubuntu Sans Mono",
    "Ubuntu Sans:lang=ja:charset=4e2d": "Noto Sans CJK JP",
    "Ubuntu Sans:lang=ko:charset=4e2d": "Noto Sans CJK KR",
    "sans-serif:lang=zh-cn:charset=4e2d": "Noto Sans CJK SC",
    "sans-serif:lang=zh-tw:charset=4e2d": "Noto Sans CJK TC",
    "sans-serif:charset=1f600": "Noto Color Emoji",
    "monospace:lang=zh-cn:charset=4e2d": "Noto Sans Mono CJK SC",
    "Ubuntu Sans Mono:lang=ja:charset=4e2d": "Noto Sans Mono CJK JP",
    "monospace:charset=276f": "Noto Sans Symbols 2",
    "Ubuntu Sans Mono:charset=e0b0": "Symbols Nerd Font Mono",
    "monospace:charset=f013": "Symbols Nerd Font Mono",
}.items():
    actual = subprocess.check_output(["fc-match", "-f", "%{family[0]}", pattern], text=True)
    assert actual == family, (pattern, actual, family)
    print(pattern, actual)

interface = Gio.Settings.new("org.gnome.desktop.interface")
assert interface.get_string("monospace-font-name") == "Ubuntu Sans Mono 10"
assert interface.get_string("font-rendering") == "automatic"
assert interface.get_string("font-antialiasing") == "grayscale"
Gtk.init()
label = Gtk.Label(label="Příliš žluťoučký kůň")
window = Gtk.Window(child=label)
window.present()
layout = label.get_layout()
iterator = layout.get_iter()
font = iterator.get_run_readonly().item.analysis.font.describe()
print(font.to_string())
assert font.get_family() == "Ubuntu Sans" and int(font.get_weight()) == 450
window.destroy()
