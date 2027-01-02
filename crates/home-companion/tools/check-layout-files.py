#!/usr/bin/env python3
# SPDX-License-Identifier: GPL-3.0-or-later
# SPDX-FileCopyrightText: 2026 Andrea Mattera
"""What a layout file (ui/layouts/*/*.slint) may not have: it places and sizes the pieces of a page, and the
pieces (ui/parts/, ui/design/) know the rest. Refused, outside comments and imports:

- a colour written by hand (#rrggbb, rgb(), a named one): they are in Theme;
- an icon chosen from the data (`c ? Icons.a : Icons.b`): in ui/parts/;
- a text between quotes that is not a page's or a dialog's name, or a font's.

usage: check-layout-files.py [DIR]   (default: the ui/layouts of this crate)
"""
import pathlib
import re
import sys

UI = pathlib.Path(__file__).resolve().parent.parent / "ui"
FONTS = {"Inter", "Inter Tnum"}
COLOUR = re.compile(r"#[0-9a-fA-F]{3,8}\b|\brgba?\(|\bhsv\(|\bColors\."
    r"|(?:\bcolor|\bbackground|-color)\s*:[^;]*\b(?:black|white|red|green|blue|yellow|orange|gr[ae]y|gold|brown|pink|purple|cyan|magenta)\b")
STRING = re.compile(r'"((?:[^"\\]|\\.)*)"')
# The names companion.slint compares `desk-page`, `page` and `dialog` with.
NAMED = re.compile(r'\b(?:desk-page|AppState\.page|AppState\.dialog)\s*==\s*"([^"]+)"')


def faults(text, names):
    """(line, what) of a file's text."""
    # Comments and imports away, the lines kept.
    text = re.sub(r"/\*.*?\*/", lambda m: "\n" * m.group().count("\n"), text, flags=re.S)
    text = re.sub(r"//[^\n]*", "", text)
    text = re.sub(r"\bimport\b[^;]*;", lambda m: "\n" * m.group().count("\n"), text)
    at = lambda m: text.count("\n", 0, m.start()) + 1
    found = [(at(m), f"a colour by hand: {m.group()}") for m in COLOUR.finditer(text)]
    for m in STRING.finditer(text):
        if m.group(1) and m.group(1) not in names | FONTS:
            found.append((at(m), f"a text: {m.group()}"))
    for m in re.finditer(r"[^;{}]*", text):
        if "?" in m.group() and "Icons." in m.group():
            line = text.count("\n", 0, m.start() + m.group().index("Icons.")) + 1
            found.append((line, "an icon chosen here"))
    return sorted(found)


def main():
    names = set(NAMED.findall((UI / "companion.slint").read_text())) | {"home"}
    root = pathlib.Path(sys.argv[1]) if len(sys.argv) > 1 else UI / "layouts"
    files = sorted(root.rglob("*.slint"))
    bad = [(f, line, what) for f in files for line, what in faults(f.read_text(), names)]
    for f, line, what in bad:
        print(f"{f}:{line}: {what}")
    print(f"{len(files)} layout files: {'FAIL' if bad or not files else 'ok'}")
    sys.exit(1 if bad or not files else 0)


if __name__ == "__main__":
    main()
