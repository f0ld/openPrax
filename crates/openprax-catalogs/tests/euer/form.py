#!/usr/bin/env python3
"""Reads line and Kennzahl of every field from the official form Anlage EÜR.

    curl -L -o form.pdf "<address in src/euer.rs>"
    pdftotext -layout form.pdf form.txt
    python3 -I form.py form.txt 2026 > form-2026.tsv

The result is what the hand-written tables in data/euer are tested against. So
do not copy from here into them: whoever adds a year reads the form as well.
Columns: form, block, Kennzahl, line.

The file of the BMF also holds the forms for partnerships, which use the same
Kennzahlen with other lines. Only the pages of Anlage EÜR and AVEÜR are read.
"""

import re
import sys

text, year = open(sys.argv[1], encoding="utf-8").read(), sys.argv[2]
FORMS = [("euer", f"{year}AnlEÜR80"), ("aveuer", f"{year}AnlAVEÜR81")]

rows = []
for form, mark in FORMS:
    block = None
    for page in text.split("\f"):
        if mark not in page:
            continue
        line = None
        for row in page.split("\n"):
            # The number at the right edge of a heading opens a block.
            heading = re.search(r"[^\d\s,]\s{12,}(\d{2})$", row.rstrip())
            if heading and "Steuernummer" not in row:
                block = heading.group(1)
            # Vertical bar code number that shares a row with a field.
            row = re.sub(r"\d{12}", " " * 12, row)
            numbered = re.match(r"\s{0,17}(\d{1,3})\s{2,}\S", row)
            if numbered:
                line = numbered.group(1)
            # A Kennzahl stands alone, with a sign at most.
            for field in re.finditer(r"(?:^|\s{2,})(\d{3})(?=\s+[−+=]|\s{2,}|\s*$)", row):
                if field.start(1) < 20 and numbered:
                    continue
                if block and line:
                    rows.append((form, block, field.group(1), line))

assert len(rows) == len({r[:3] for r in rows}), "form, block and Kennzahl are unique"
print("".join("\t".join(r) + "\n" for r in rows), end="")
