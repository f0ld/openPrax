#!/usr/bin/env python3
"""Turns Anlage 2 of the BBhV into beihilfe.tsv.

    curl -LO https://www.gesetze-im-internet.de/bbhv/xml.zip && unzip xml.zip
    python3 -I beihilfe.py BJNR032600009.xml > beihilfe.tsv

Then check `git diff` against the amending regulation and update `AS_OF` in
src/beihilfe.rs. Columns: number, heading, text, note, maximum in cents.
"""

import re
import sys
import xml.etree.ElementTree as ET


def text(element):
    """(text, note): notes are the italic parts."""
    plain, note = element.text or "", ""
    for child in element:
        if child.tag == "I":
            note += " " + "".join(child.itertext())
        elif child.tag == "BR":
            plain += " "
        else:
            inner = text(child)
            plain, note = plain + inner[0], note + inner[1]
        plain += child.tail or ""
    return plain, note


def clean(s):
    s = " ".join(s.split())
    assert "\t" not in s
    return s


root = ET.parse(sys.argv[1]).getroot()
norms = [n for n in root.iter("norm") if n.findtext("metadaten/enbez", "").strip() == "Anlage 2"]
assert len(norms) == 1, "one Anlage 2"

heading = ""  # of the group, or of a number split into several rows
number, parent, rows_left = "", "", 0
for row in norms[0].find(".//tbody"):
    cells = [text(e) for e in row]
    amount = clean(cells[-1][0])
    if row[0].find("B") is not None:  # a group: number range and heading
        heading = clean(cells[1][0])
        continue
    assert re.fullmatch(r"\d+,\d\d €", amount), cells
    if rows_left:  # number and heading continue from the row above
        rows_left -= 1
        body = cells[0]
    else:
        number, parent, body = clean(cells[0][0]), "", cells[1]
        if len(cells) == 4:
            parent, body = clean(cells[1][0]), cells[2]
            rows_left = int(row[0].get("morerows", "0"))
    assert re.fullmatch(r"\d+(\.\d+)?[a-z]?", number), number
    note = clean(body[1]).removeprefix("Anmerkung:").strip()
    cents = int(amount.removesuffix(" €").replace(",", ""))
    print(number, parent or heading, clean(body[0]), note, cents, sep="\t")
