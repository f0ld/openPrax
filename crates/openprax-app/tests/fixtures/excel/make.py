#!/usr/bin/env python3
"""Writes the Excel files of this folder with LibreOffice.

    python3 -I make.py <empty folder>

patientendaten.xls has the columns of an export of SoliPrax. Everybody in it is
invented: names like Muster and Beispiel, towns that do not exist. The unused
entries of its directory are filled with FF afterwards, as SoliPrax does it.
"""
import datetime, pathlib, struct, subprocess, sys
from xml.sax.saxutils import quoteattr, escape

COLUMNS = """Zustand|letzte Behandlung|Anrede|Name|Vorname|Geburtstag|Monat|Alter|Abrechnungsart|Versicherung|Beruf|Cave|Straße|Ort|Tel. privat|Tel. geschäftlich|Fax|Mobil|Mobil (Rech.-Empf.)|Email|EMail (Rech.-Empf.)|R.-Anrede|R.-Name|R.-Vorname|R.-Strasse|R.-PLZ/Ort|Verwandt|Rechnungseingangstext|Rechnungsausgangstext|Kopien|Hausarzt|Kontakt|Datenschutzerklärung|Einverständnis|OnlineRechnung""".split("|")
D = datetime.date


def patient(**given):
    p = {"Zustand": "aktiv", "Anrede": "Frau", "Abrechnungsart": "SK", "Versicherung": "unbekannt",
         "Rechnungseingangstext": "Text oben:", "Rechnungsausgangstext": "Text unten", "Kopien": 2}
    p.update({k.replace("_", " "): v for k, v in given.items()})
    b = p.get("Geburtstag")
    if isinstance(b, D):
        p["Monat"], p["Alter"] = b.month, 2026 - b.year
    for own, invoice in [("Anrede", "R.-Anrede"), ("Name", "R.-Name"), ("Vorname", "R.-Vorname"),
                         ("Straße", "R.-Strasse"), ("Ort", "R.-PLZ/Ort"), ("Mobil", "Mobil (Rech.-Empf.)"),
                         ("Email", "EMail (Rech.-Empf.)")]:
        if own in p:
            p.setdefault(invoice, p[own])
    return [p.get(c) for c in COLUMNS]


PEOPLE = [
    patient(Name="Müßig-Muster", Vorname="Erika", Geburtstag=D(1935, 3, 12), Abrechnungsart="PKV1",
            Versicherung="Beispiel-Versicherung", Beruf="Lehrerin", Cave="Allergie: Nickel", Straße="Rosenweg 12a",
            Ort="01234 Musterstadt", Mobil="0170-0000001", Email="erika@example.org", Datenschutzerklärung="Ja",
            Einverständnis="Ja", **{"letzte Behandlung": D(2024, 5, 7), "Tel. privat": "01234-0001",
                                    "Tel. geschäftlich": "01234-0002"}),
    patient(Anrede="Herrn", Name="Beispiel", Vorname="Max Otto", Geburtstag=D(2015, 12, 1), Straße="Am Markt 3",
            Ort="98765 Bad Beispiel", Verwandt="Kind", **{"R.-Anrede": "Frau", "R.-Vorname": "Berta",
            "Mobil (Rech.-Empf.)": "0170-0000002"}),
    patient(Zustand="Barzahler", Name="Probe", Vorname="Kim", Straße="Weg 1", Ort="Nirgendwo",
            Hausarzt="Dr. Beispiel", **{"Tel. privat": "0123/45 abends"}),
    patient(Anrede="Herrn Dr.", Name="von der Probe", Vorname="Karl", Geburtstag=D(1970, 1, 31), Straße="Weg 2",
            Ort="A-1010 Wien", Email="keine"),
    patient(Name="", Vorname="Ohnename", Geburtstag=D(1980, 1, 1)),
]
HEADINGS = [None] * len(COLUMNS)
for i, text in [(0, "Patient"), (12, "Anschrift"), (14, "Telefon"), (21, "Rechnung"), (30, "Info")]:
    HEADINGS[i] = text
SOLIPRAX = [HEADINGS, COLUMNS, *PEOPLE, [len(PEOPLE)]]
OTHER = [["Nachname", "Vorname", "Geburtsdatum", "PLZ", "Ort"],
         ["Muster", "Erika", D(1980, 3, 12), "01234", "Musterstadt"]]


def cell(v):
    if v is None:
        return "<table:table-cell/>"
    if isinstance(v, D):
        return f'<table:table-cell table:style-name="day" office:value-type="date" office:date-value="{v}"/>'
    if isinstance(v, int):
        return f'<table:table-cell office:value-type="float" office:value="{v}"/>'
    return f'<table:table-cell office:value-type="string"><text:p>{escape(v)}</text:p></table:table-cell>'


def write(folder, name, kind, rows):
    ns = {k: f"urn:oasis:names:tc:opendocument:xmlns:{k}:1.0" for k in ("office", "table", "text", "style")}
    ns["number"] = "urn:oasis:names:tc:opendocument:xmlns:datastyle:1.0"
    xml = '<?xml version="1.0" encoding="UTF-8"?>\n' + "<office:document %s office:version=\"1.2\" office:mimetype=\"application/vnd.oasis.opendocument.spreadsheet\">" % " ".join(f"xmlns:{k}={quoteattr(v)}" for k, v in ns.items())
    xml += ('<office:automatic-styles><number:date-style style:name="d"><number:day number:style="long"/><number:text>.</number:text>'
            '<number:month number:style="long"/><number:text>.</number:text><number:year number:style="long"/></number:date-style>'
            '<style:style style:name="day" style:family="table-cell" style:data-style-name="d"/></office:automatic-styles>')
    xml += "<office:body><office:spreadsheet><table:table table:name=\"Liste\">"
    xml += "".join("<table:table-row>" + "".join(map(cell, r)) + "</table:table-row>" for r in rows)
    xml += "</table:table></office:spreadsheet></office:body></office:document>"
    source = folder / f"{name}.fods"
    source.write_text(xml, encoding="utf-8")
    subprocess.run(["soffice", "--headless", f"-env:UserInstallation=file://{folder}/profile", "--convert-to", kind,
                    "--outdir", folder, source], check=True, capture_output=True)
    source.unlink()


def like_soliprax(path):
    """Fills unused entries of the directory with FF."""
    b = bytearray(path.read_bytes())
    size = 1 << b[30]
    word = lambda at: struct.unpack_from("<I", b, at)[0]
    sector, count = word(48), 0
    while sector < 0xFFFFFFF0:
        at = (sector + 1) * size
        for e in range(at, at + size, 128):
            if b[e + 66] == 0:
                b[e:e + 128] = b"\xff" * 128
                count += 1
        table = (word(76 + 4 * (sector // (size // 4))) + 1) * size
        sector = word(table + sector % (size // 4) * 4)
    assert count, "nothing unused in the directory"
    path.write_bytes(b)


if __name__ == "__main__":
    out = pathlib.Path(sys.argv[1]).resolve()
    write(out, "patientendaten", "xls", SOLIPRAX)
    like_soliprax(out / "patientendaten.xls")
    write(out, "liste", "xlsx", OTHER)
