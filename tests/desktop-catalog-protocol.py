#!/usr/bin/env python3
"""Check live desktop-entry changes in the resident Start catalog."""
import os
from pathlib import Path
import subprocess
import time

import pyatspi
from gi.repository import GLib


def find(name):
    queue = [app for app in pyatspi.Registry.getDesktop(0) if app.name == 'uflinux-desktop']
    while queue:
        node = queue.pop(0)
        if node.name == name and node.getState().contains(pyatspi.STATE_SHOWING):
            return node
        try:
            queue.extend([child for child in node if child])
        except Exception:
            pass
    return None


def wait(predicate, message):
    deadline = time.monotonic() + 10
    while time.monotonic() < deadline:
        while GLib.MainContext.default().pending():
            GLib.MainContext.default().iteration(False)
        try:
            value = predicate()
            if value:
                return value
        except (RuntimeError, LookupError):
            pass
        time.sleep(.05)
    raise AssertionError(message)


name = 'UFLinux Live Catalog Fixture'
entry = Path(os.environ['XDG_DATA_HOME']) / 'applications/uflinux-catalog-fixture.desktop'
try:
    subprocess.run([os.environ['UFLINUX_DESKTOP_BIN'], '--start-menu', '--output', 'HEADLESS-1'],
                   check=True, timeout=5)
    search = wait(lambda: find('Search applications and files'), 'Start search was not available')
    assert search.queryEditableText().setTextContents(name)
    entry.write_text('[Desktop Entry]\nType=Application\nName=' + name +
                     '\nExec=/bin/true\nIcon=utilities-terminal\nStartupWMClass=UF-Catalog-Fixture\n')
    wait(lambda: find(name), 'New desktop entry did not appear in Start search')
    entry.unlink()
    wait(lambda: not find(name), 'Removed desktop entry remained in Start search')
    print('Live desktop-entry addition, search and removal passed')
finally:
    entry.unlink(missing_ok=True)
    subprocess.run([os.environ['UFLINUX_DESKTOP_BIN'], '--hide'], check=True, timeout=5)

# Start must launch the distro terminal even if Foot is also installed.
terminal = entry.with_name('org.gnome.Ptyxis.desktop')
foot = entry.with_name('foot.desktop')
marker = entry.parent.parent / 'launched-terminal'
assert entry.parent.parent == Path(os.environ['XDG_RUNTIME_DIR']) / 'data'
assert not any(p.exists() for p in (terminal, foot, marker))
try:
    terminal.write_text('[Desktop Entry]\nType=Application\nName=Fixture Ptyxis\n'
                        'Exec=/bin/false\nActions=new-window;\n'
                        '[Desktop Action new-window]\nName=New Window\n'
                        f'Exec=/bin/touch {marker}\n')
    for with_foot in (False, True):
        if with_foot:
            foot.write_text('[Desktop Entry]\nType=Application\nName=Foot\nExec=/bin/false\n')
        subprocess.run([os.environ['UFLINUX_DESKTOP_BIN'], '--start-menu'], check=True, timeout=5)

        def terminal_controls():
            queue = [a for a in pyatspi.Registry.getDesktop(0) if a.name == 'uflinux-desktop']
            labels = []
            while queue:
                node = queue.pop()
                if node.name == 'Terminal' and node.getState().contains(pyatspi.STATE_SHOWING):
                    labels.append(node)
                queue.extend(child for child in node if child)
            # Require both the shortcut and a separate favorite row.
            if len([n for n in labels if n.getRoleName() == 'label']) >= 2:
                shortcut = next((n for n in labels if n.getRoleName() in ('button', 'push button')), None)
                row = next(n for n in labels if n.getRoleName() == 'label' and
                           n.parent.parent.getRoleName() not in ('button', 'push button'))
                while row and row.getRoleName() != 'list item':
                    row = row.parent
                if row and shortcut:
                    return shortcut, row

        button, _ = wait(terminal_controls, 'Missing Terminal favorite or shortcut')
        assert button.queryAction().doAction(0)
        wait(marker.exists, 'Terminal shortcut did not launch the Ptyxis new-window action')
        marker.unlink()
        wait(lambda: not find('Search applications and files'), 'Start did not close')
        subprocess.run([os.environ['UFLINUX_DESKTOP_BIN'], '--start-menu'], check=True, timeout=5)
        _, favorite = wait(terminal_controls, 'Favorite disappeared after launching Terminal')
        bounds = favorite.queryComponent().getExtents(pyatspi.WINDOW_COORDS)
        x, y = str(bounds.x + bounds.width // 2), str(bounds.y + bounds.height // 2)
        width, height = os.environ.get('UFLINUX_TEST_OUTPUT_SIZE', '1280x720').split('x')
        subprocess.run([os.environ['UFLINUX_POINTER_DRIVER'], x, y, x, y, width, height],
                       check=True, timeout=5)
        wait(marker.exists, 'Favorite did not launch the Ptyxis new-window action')
        marker.unlink()
        wait(lambda: not find('Search applications and files'), 'Start did not close')
    print('Both Terminal entries launched Ptyxis with and without Foot')
finally:
    terminal.unlink(missing_ok=True)
    foot.unlink(missing_ok=True)
    marker.unlink(missing_ok=True)
