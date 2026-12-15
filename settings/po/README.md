# Translating UFlinux

English source text is the fallback. Maintain UTF-8 PO catalogs alongside the
application. Use GNU gettext with Rust support for extraction.

Run these commands from a catalog directory in this repository. The available
directories are settings/po/settings, settings/po/installer, settings/po/portal, settings/po/screencapture.

    make pot
    # For a new language, replace fr with its locale code.
    msginit --locale=fr --input="$(ls *.pot)" --output-file=fr.po
    # After source changes, merge existing work and review fuzzy entries.
    make update
    make check
    make install DESTDIR="$(mktemp -d)"

Edit msgstr fields, preserving placeholders, command options, keyboard
mnemonics and trailing semicolons in desktop keywords. Keep all plural forms
required by the language. Czech uses three forms (1, 2–4, other). The build
checks all catalogs and requires a complete Czech translation of the template.
Commit the PO and POT files. Compiled MO files belong in the package.

For native Rust apps, start a new process with the desired session locale.
Compile with LOCALEDIR pointing at the staged usr/share/locale directory to
test locally. Translate complete user-facing messages at the display boundary.
Use literal tr calls in Rust and mark for strings looked up later. Keep action
ids, D-Bus payloads and machine output stable.

The installer uses one catalog for the GTK and terminal interfaces. The picker
and installer backend use the same ICU territory locales. Add a language PO
such as fr.po or a regional override such as fr_CA.po to the installer directory.
English is the fallback when the catalog is unavailable.
The separate manual installer uses uflinux-install-LOCALE.po in aports/uflinux.
Register its source and SHA-512 in the uflinux recipe.

Each gettext domain tracks the GNOME languages with translation teams in
`GNOME-LINGUAS`. The desktop picker maps those codes to regional and script
variants through `settings/locale/display-locales.tsv`. Leave entries that need
translation empty and review draft wording in context before replacing it.

Run `python3 scripts/localization-coverage.py` from the UFLinux checkout when all
ten repositories share a parent directory. Use `--csv` for one row per locale and
domain, including the translated and source message counts. Use repeated
`--domain` options to check just the selected catalogs from this checkout.
Use `--staged` with the package staging root to verify the catalogs that ship.

Before releasing these Settings and installer translations, run the Localization
workflow with `require_complete` enabled. Record fluent review of the installer
and Settings deletion and authentication text for each locale against the
release revision. This review includes errors, confirmations and polkit prompts.
