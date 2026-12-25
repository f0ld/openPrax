#!/usr/bin/env python3
"""Writes invented files in the two formats in which SoliPrax gives out the
record of one patient. Only the structure is that of the program, see
docs/import/soliprax.md. Everybody and everything in them is invented.

    python3 -I make.py
"""

import struct
from datetime import date
from pathlib import Path

HERE = Path(__file__).parent
PATIENT = ("Müller-Lüdenscheidt", "Erika")
SAVED = date(2026, 12, 1)

ROWS = [  # as printed: the newest first
    (
        "20.11.2026",
        "Therapieplan",
        "Akupunktur, 6 Sitzungen \r\nTee: Kamille\t– morgens\r\nWiedervorstellung im März",
        "",
    ),
    ("20.11.2026", "Spontanbericht", "Schlaf besser seit dem letzten Termin.", ""),
    (
        "07.03.2025",
        "Rückfrage",
        "\r\n".join(f"{n}. Frage nach dem Befinden, Antwort: gut" for n in range(1, 13)),
        "",
    ),
    (
        "07.03.2025",
        "Befund",
        "Zunge blass, siehe Skizze\r\nPuls ruhig",
        r"{\pict\wmetafile8 0100ff}\par ",
    ),
]


# --- The print file .rps --------------------------------------------------


def text(value: str) -> bytes:
    if value.isascii():
        raw = value.encode()
        head = b"\x06" + bytes([len(raw)]) if len(raw) < 256 else b"\x0c" + struct.pack("<I", len(raw))
        return head + raw
    raw = value.encode()
    return b"\x14" + struct.pack("<I", len(raw)) + raw


def whole(value: int) -> bytes:
    if -128 <= value < 128:
        return b"\x02" + struct.pack("<b", value)
    return b"\x04" + struct.pack("<i", value)


def cell(kind: str, left: int, right: int) -> bytes:
    return (
        text("TdxReportCell" + kind)
        + b"\x04"
        + struct.pack("<i", 0x1D24D940)
        + whole(-1)
        + struct.pack("<4i", left, 0, right, 1600)
        + text("TdxPSCellUltraFlatBorder")
        + b"\x04\xce\xdf\xf6\x00"
        + b"\x04\xfd\xfd\xfd\x00" * 2
        + text("TdxPSSolidFillPattern")
    )


def rich_text(value: str, extra: str) -> bytes:
    body = "".join(
        c if c.isascii() else f"\\u{ord(c)}?" for c in value.replace("\t", "\\tab ")
    ).replace("\r\n", "\\par\r\n")
    raw = ("{\\rtf1\\ansi{\\fonttbl{\\f0 Calibri;}}\\f0 " + body + extra + "}").encode()
    return b"\x0c" + struct.pack("<I", len(raw)) + raw


def table() -> bytes:
    out = b"\x01" + whole(26356) + b"IL \x06\x0a\x00" + bytes(200)
    zero = bytes(16)
    for day, category, words, extra in ROWS:
        for _ in range(2):
            out += cell("", 0, 6300) + whole(0) + b"\x00\x08\x00\x80\x01"
        some = b"\x04\x00\x00\x00\x80"
        out += cell("String", 0, 656) + whole(1) + b"\x0f\x040\xc0\x08" + some + text(day) + zero + b"\x00\x01\x00"
        out += cell("Image", 656, 1744) + whole(1) + b"\x0f00\xe3\x08" + some + text(category) + zero
        out += b"\x09" + whole(0) + whole(0) + whole(8)
        out += cell("RichEditGraphicEx", 1744, 6300) + whole(1) + b"\x0f\x090\xc2\x08" + whole(0)
        out += text(words) + zero + rich_text(words, extra)
        out += b"\x02\x00\x00\x00" * 4 + b"\x04\xfd\xfd\xfd\x00" + whole(-1) + b"\x03\xd9\x02\x00\x00\x01\x00"
    return out + b"\x00" + text("TdxPSCellUltraFlatBorder") + text("TdxPSSolidFillPattern") + bytes(300)


def report() -> bytes:
    kind = b"\x00" * 4
    link = struct.pack("<HHI", 0x0202, 4, 0) + bytes(5) + text("TdxGridReportLink") + text("TcxGrid")
    days = (SAVED - date(1899, 12, 30)).days + 0.63
    pages = text("Neuer Bericht") + b"\x11" + struct.pack("<d", days) + text("Marke")
    pages += b"\x12" + bytes(4) + b"\x04" + struct.pack("<i", 500) + bytes(500)
    font = b"\x08\x04\xff\xff\xff\x00" + whole(1) + whole(0) + text("Times New Roman") + whole(0) + whole(14)
    title = font + whole(1) + whole(0) + whole(1) + text("Patientenakte %s, %s" % PATIENT) + whole(0) + whole(1) + b"\x09"
    foot = font + whole(1) + whole(0) + whole(0) + b"\x12" + bytes(4) + whole(1) + whole(1) + b"\x09"
    parts = [kind, link, pages, title, foot, table()]
    at = [32]
    for part in parts:
        at.append(at[-1] + len(part))
    return struct.pack("<8I", at[0], at[1], at[2], at[3], at[5], at[4], 0, 0) + b"".join(parts)


# --- The report according to Art. 15 DSGVO as PDF -------------------------

B, R = "F2", "F1"  # bold, regular
FIRST = [  # left, height from above, font, text
    (71, 45, B, "Auskunft über gespeicherte Daten (gemäß Artikel 15 DSGVO)"),
    (92, 105, B, "Praxis Beispiel"),
    (92, 120, R, "12345 Musterstadt"),
    (71, 200, R, "Hier steht ein Brief an die Patientin."),
    (71, 352, B, "Patient:"),
    (179, 352, B, "Frau %s %s" % (PATIENT[1], PATIENT[0])),
    (179, 366, R, "Musterweg 1a"),
    (179, 380, R, "12345 Musterstadt"),
    (73, 397, B, "Geburtsdatum:"),
    (179, 396, R, "07.03.1961"),
    (73, 415, B, "Versicherung:"),
    (179, 414, R, "Musterkasse"),
    (73, 430, B, "Abrechnungsart:"),
    (179, 430, R, "PKV"),
    (71, 451, B, "Rechnungsemfänger:"),  # misspelt in the program
    (179, 451, R, "Herrn Hans %s" % PATIENT[0]),
    (179, 465, R, "Musterweg 1a"),
    (179, 479, R, "12345 Musterstadt"),
    (73, 502, B, "Zusatzinfo:"),
    (71, 508, B, "Anamnese"),
    (71, 521, R, "Kopfschmerzen seit 2019, meist abends"),
    (71, 532, R, "Vater: Bluthochdruck"),
    (71, 563, B, "Spontanbericht"),
    (71, 577, R, "Schläft schlecht ein."),
    (71, 653, B, "Gelenkter Bericht"),
    (71, 672, B, "Klinische Untersuchung"),
    (71, 691, B, "Befunde"),
    (71, 724, R, "5.3.2025:"),
    (71, 735, R, "Labor: Eisen niedrig"),
    (70, 752, B, "Dienstag, 1. Dezember 2026"),
    (517, 752, B, "Seite 1 von 2"),
]
SECOND = [
    (71, 41, R, "12.6.2025:"),
    (71, 52, R, "Labor: Eisen im Normbereich"),
    (71, 100, B, "Therapien"),
    (71, 219, B, "Medikation"),
    (71, 231, R, "Eisen 1–0–0"),
    (71, 250, B, "Dauerdiagnose"),
    (71, 262, R, "Migräne"),
    (71, 280, B, "Hobbys"),  # a heading nobody has seen yet
    (71, 292, R, "Singt im Chor."),
    (73, 612, B, "Journal"),
    (73, 647, R, "Akupunktur, 6 Sitzungen"),
    (73, 672, R, "Schlaf besser seit dem letzten Termin."),
    (70, 752, B, "Dienstag, 1. Dezember 2026"),
    (517, 752, B, "Seite 2 von 2"),
]


def page(lines: list) -> bytes:
    out = []
    for x, top, font, words in lines:
        raw = words.encode("cp1252").replace(b"\\", b"\\\\").replace(b"(", b"\\(").replace(b")", b"\\)")
        out.append(b"BT /%s 10 Tf %d %d Td (%s) Tj ET" % (font.encode(), x, 842 - top - 10, raw))
    return b"\n".join(out)


def pdf(pages: list) -> bytes:
    objects = [b"<< /Type /Catalog /Pages 2 0 R >>", b""]
    for name in (b"Helvetica", b"Helvetica-Bold"):
        objects.append(
            b"<< /Type /Font /Subtype /Type1 /BaseFont /%s /Encoding /WinAnsiEncoding >>" % name
        )
    kids = []
    for lines in pages:
        stream = page(lines)
        objects.append(b"<< /Length %d >>\nstream\n%s\nendstream" % (len(stream), stream))
        objects.append(
            b"<< /Type /Page /Parent 2 0 R /MediaBox [0 0 595 842] /Contents %d 0 R"
            b" /Resources << /Font << /F1 3 0 R /F2 4 0 R >> >> >>" % len(objects)
        )
        kids.append(b"%d 0 R" % len(objects))
    objects[1] = b"<< /Type /Pages /Kids [%s] /Count %d >>" % (b" ".join(kids), len(kids))
    out, at = b"%PDF-1.7\n", []
    for i, o in enumerate(objects, 1):
        at.append(len(out))
        out += b"%d 0 obj\n%s\nendobj\n" % (i, o)
    start = len(out)
    out += b"xref\n0 %d\n0000000000 65535 f \n" % (len(at) + 1)
    out += b"".join(b"%010d 00000 n \n" % a for a in at)
    return out + b"trailer\n<< /Size %d /Root 1 0 R >>\nstartxref\n%d\n%%%%EOF\n" % (len(at) + 1, start)


(HERE / "akte.rps").write_bytes(report())
(HERE / "auskunft.pdf").write_bytes(pdf([FIRST, SECOND]))
