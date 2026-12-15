"""Exercise the actual session wrapper with isolated machine and user defaults."""
import os
from pathlib import Path
import subprocess
import tempfile
import unittest

SESSION = Path(__file__).resolve().parents[1] / "aports/uflinux/uflinux-session"


class LocaleSession(unittest.TestCase):
    def launch(self, locale=None, region=None, override=None, codes=""):
        with tempfile.TemporaryDirectory() as work:
            root = Path(work)
            for key, value in [("locale", locale), ("region", region)]:
                if value:
                    (root / ("uflinux-" + key)).write_text(value + "\n")
            if override:
                (root / "uflinux").mkdir()
                (root / "uflinux/localization.json").touch()
            for name, script in {
                "dbus-run-session": "unset VALUES; env",
                "xdg-user-dirs-update": "exit 0",
                "uflinux-settingsctl": (
                    'case "$1" in session-locale) printf "%s" "$VALUES";; '
                    'message-language) printf "%s" "$CODES";; esac'
                ),
                "locale": 'printf "%s\n" C C.UTF-8 en_US.UTF-8',
            }.items():
                command = root / name
                command.write_text("#!/bin/sh\n" + script + "\n")
                command.chmod(0o755)
            script = SESSION.read_text().replace("/etc/", work + "/")
            env = dict(PATH=work + ":/usr/bin:/bin", HOME=work, XDG_CONFIG_HOME=work,
                       XDG_RUNTIME_DIR=work, VALUES=override or "", CODES=codes,
                       LC_ALL="C", LANGUAGE="fr", UFLINUX_REGIONAL_LOCALE="stale")
            output = subprocess.check_output(["sh", "-ec", script], env=env, text=True)
            return dict(line.split("=", 1) for line in output.splitlines() if "=" in line)

    def test_existing_install(self):
        env = self.launch("cs_CZ.UTF-8")
        for key in ["LANG", "LC_MESSAGES", "LC_TIME", "LC_NUMERIC", "LC_MONETARY"]:
            self.assertEqual(env[key], "cs_CZ.UTF-8")
        self.assertNotIn("LC_ALL", env)
        self.assertNotIn("LANGUAGE", env)
        self.assertNotIn("UFLINUX_REGIONAL_LOCALE", env)
        self.assertEqual(self.launch()["LANG"], "C.UTF-8")

    def test_application_locale_survives_when_no_system_locale_is_installed(self):
        env = self.launch("sr_RS.UTF-8@latin", "cs_CZ.UTF-8", codes="sr@latin")
        self.assertEqual(env["LANG"], "C.UTF-8")
        self.assertEqual(env["LC_MESSAGES"], "en_US.UTF-8")
        self.assertEqual(env["LANGUAGE"], "sr@latin")
        self.assertEqual(env["UFLINUX_DISPLAY_LOCALE"], "sr_RS.UTF-8@latin")
        self.assertEqual(env["UFLINUX_REGIONAL_LOCALE"], "cs_CZ.UTF-8")
        self.assertEqual(env["LC_NUMERIC"], "C.UTF-8")

    def test_user_choices_and_follow(self):
        env = self.launch("de_DE.UTF-8", "fr_FR.UTF-8",
                          "LANG=en_US.UTF-8\nREGION=cs_CZ.UTF-8\nLAYOUT=cz\nVARIANT=qwerty\nBADKEY=1")
        self.assertEqual(env["LC_MESSAGES"], "en_US.UTF-8")
        self.assertEqual(env["LC_NUMERIC"], "cs_CZ.UTF-8")
        self.assertEqual(env["LC_TIME"], "cs_CZ.UTF-8")
        self.assertEqual(env["UFLINUX_USER_LAYOUT"], "cz")
        self.assertEqual(env["UFLINUX_USER_VARIANT"], "qwerty")
        self.assertNotIn("BADKEY", env)
        self.assertEqual(self.launch("cs_CZ.UTF-8", "de_DE.UTF-8", "REGION=auto")["LC_TIME"],
                         "cs_CZ.UTF-8")
