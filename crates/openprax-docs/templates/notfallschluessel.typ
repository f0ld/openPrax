// Notfallschlüssel sheet (spec 7.1 screen 1).
#let d = json("/data.json")

#set document(title: "Notfallschlüssel")
#set text(font: "Libertinus Serif", size: 11pt, lang: "de")
#set page(paper: "a4", margin: 2.5cm)

#text(size: 20pt, weight: "bold")[Notfallschlüssel] \
#d.practice · #d.created

#v(1cm)
#block(stroke: 1.5pt, inset: 16pt, radius: 4pt, width: 100%,
  align(center, text(font: "DejaVu Sans Mono", size: 17pt, weight: "bold", d.key)))
#v(1cm)

Mit diesem Schlüssel können Sie die Praxisdaten und jede Datensicherung
öffnen, wenn alle Passwörter verloren sind.

- Bewahren Sie dieses Blatt sicher auf, z. B. im Tresor oder bei Ihrer
  Steuerberatung – nicht neben dem Computer.
- Wer diesen Schlüssel hat, kann alle Patientendaten lesen.
- Ohne Passwort und ohne diesen Schlüssel sind die Daten verloren. Niemand,
  auch nicht die Entwickler von openPrax, kann sie wiederherstellen.
