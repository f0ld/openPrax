// Price list to hang up or lay out in the practice (P4-17, § 12 PAngV).
#letterhead
#v(0.6cm)
#text(size: 15pt, weight: "bold", d.title) #h(1fr) Stand: #d.date

#table(
  columns: (1.6cm, 1fr, 2.4cm),
  align: (i, _) => if i < 2 { left } else { right },
  stroke: (_, y) => if y == 0 { (bottom: 0.7pt) } else { (bottom: 0.3pt + luma(190)) },
  inset: (x: 3pt, y: 5pt),
  table.header(..([Ziffer], [Leistung], [Preis]).map(c => text(size: 9pt, weight: "bold", c))),
  ..d.rows.map(r => ([#r.number], [#r.title], [#r.fee])).flatten(),
)

Die Preise gelten je Leistung. #d.vat_note
