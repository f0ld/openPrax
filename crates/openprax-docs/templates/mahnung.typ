// Payment reminder in three levels (P4-13, legal review L-25).
#head((([Datum], [#d.date]), ([Rechnung], [#d.invoice_number])))

#text(size: 13pt, weight: "bold", d.title)

#for t in d.text { par(t) }

#block(above: 1.2em, below: 1.2em, table(
  columns: (1fr, 3cm), align: (left, right), inset: (x: 3pt, y: 4.5pt),
  stroke: (_, y) => (bottom: 0.3pt + luma(190)),
  ..d.sums.map(s => ([#s.label], [#s.amount])).flatten(),
  strong(d.total_label), strong(d.total),
))

#payment[#d.pay_text]

#for t in d.after { par(t) }

#block(above: 1.6em)[Mit freundlichen Grüßen \ #p.owner]
