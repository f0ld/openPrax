// Information on costs with an agreement on the fees (P4-17, § 630c Abs. 3 BGB).
#head((
  ([Datum], [#d.date]),
))

#text(size: 13pt, weight: "bold", d.title)

#grid(columns: (auto, 1fr), column-gutter: 0.8em, [Behandelte Person], [#d.patient])

Vor Beginn der Behandlung informieren wir Sie über die voraussichtlichen Kosten:

#table(
  columns: (1.2cm, 1fr, 2.1cm, 2.4cm, 2.3cm),
  align: (i, _) => if i < 2 { left } else { right },
  stroke: (_, y) => if y == 0 { (bottom: 0.7pt) } else { (bottom: 0.3pt + luma(190)) },
  inset: (x: 3pt, y: 4.5pt),
  table.header(
    ..([Ziffer], [Leistung], [Preis], [Anzahl (geschätzt)], [Betrag])
      .map(c => text(size: 9pt, weight: "bold", c)),
  ),
  ..d.rows.map(r => (
    [#r.number], [#r.title#if r.by_analogy [ (analog berechnet)]], [#r.fee], [#r.quantity], [#r.amount],
  )).flatten(),
)

#block(width: 100%, breakable: false, above: 0.6em, align(right, table(
  columns: (auto, 2.6cm), align: right, stroke: none, inset: (x: 3pt, y: 3pt),
  strong[Voraussichtlich insgesamt], strong(d.total),
)))

Die Anzahl ist eine Schätzung. Berechnet wird nur, was tatsächlich erbracht wurde. Zeichnet sich
ab, dass die Behandlung deutlich teurer wird, informieren wir Sie vorher. #d.vat_note

#block(breakable: false)[
  *Was Versicherungen zahlen*

  - Die gesetzlichen Krankenkassen übernehmen die Kosten in der Regel nicht.
  - Private Krankenversicherungen, Zusatzversicherungen und die Beihilfe zahlen je nach Vertrag oft
    nur einen Teil, manchmal nichts. Bitte klären Sie das vor Beginn der Behandlung mit Ihrer
    Versicherung.
  - Sie schulden das Honorar unabhängig davon, ob und wie viel eine Versicherung erstattet.
]

#block(breakable: false)[
  *Vereinbarung*

  Für die genannten Leistungen vereinbaren wir die oben stehenden Preise. Sie können über den Sätzen
  des Gebührenverzeichnisses für Heilpraktiker (GebüH) und über den Höchstbeträgen der Beihilfe
  liegen.

  Ich habe diese Information vor Beginn der Behandlung erhalten und bin mit den Preisen
  einverstanden.

  #v(1.3cm)
  #grid(
    columns: (1fr, 1.4fr), column-gutter: 1.2cm, row-gutter: 0.4em,
    line(length: 100%, stroke: 0.5pt), line(length: 100%, stroke: 0.5pt),
    text(size: 9pt)[Ort, Datum], text(size: 9pt, d.signer),
  )
]
