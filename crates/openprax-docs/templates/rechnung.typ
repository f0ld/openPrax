// Invoice and cancellation (P4-08, P4-10; REQ-INV-1 to REQ-INV-3).
#head((
  ([Nummer], strong(d.number)),
  ([Datum], [#d.date]),
  ..if d.period != "" { (([Behandlung], [#d.period]),) },
))

#text(size: 13pt, weight: "bold", d.title)

#if d.cancels != "" [
  Hiermit stornieren wir die #d.cancels vollständig. Haben Sie schon gezahlt, erstatten wir Ihnen
  den Betrag oder rechnen ihn auf eine berichtigte Rechnung an.
]

#grid(
  columns: (auto, 1fr), column-gutter: 0.8em, row-gutter: 0.6em,
  [Behandelte Person], [#d.patient],
  ..if d.diagnoses.len() > 0 {
    (if d.diagnoses.len() == 1 [Diagnose] else [Diagnosen], [#d.diagnoses.join(linebreak())])
  },
)

#if d.intro != "" { par(d.intro) }

#let taxed = d.groups.len() > 1
#let cols = (2.05cm, 1.2cm, 1fr, 1cm, 1.9cm, ..if taxed { (1.3cm,) }, 2.1cm)
#table(
  columns: cols,
  align: (i, _) => if i < 3 { left } else { right },
  stroke: (_, y) => if y == 0 { (bottom: 0.7pt) } else { (bottom: 0.3pt + luma(190)) },
  inset: (x: 3pt, y: 4.5pt),
  table.header(
    ..([Datum], [Ziffer], [Leistung], [Anzahl], [Einzelpreis], ..if taxed { ([USt.],) }, [Betrag])
      .map(c => text(size: 9pt, weight: "bold", c)),
  ),
  ..d.lines.map(l => (
    [#l.day], [#l.number],
    [#l.title#if l.by_analogy [ (analog berechnet)]],
    [#l.quantity], [#l.fee], ..if taxed { ([#l.vat],) }, [#l.amount],
  )).flatten(),
)

#block(width: 100%, breakable: false, above: 0.6em, align(right, table(
  columns: (auto, 2.6cm), align: right, stroke: none, inset: (x: 3pt, y: 3pt),
  ..d.sums.map(s => ([#s.label], [#s.amount])).flatten(),
  table.hline(stroke: 0.7pt),
  strong(d.total_label), strong(d.total),
)))

#for note in d.notes { par(note) }

#if d.pay_text != "" {
  payment[
    #d.pay_text

    #text(size: 9pt, d.default_notice)
  ]
}

#if d.closing != "" { block(above: 1.4em, d.closing) }
