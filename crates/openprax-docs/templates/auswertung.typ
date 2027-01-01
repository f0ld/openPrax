// The statistics of a year (P7-25). All data comes from /data.json as plain
// text.
#let d = json("/data.json")
#let red = rgb("#8c1d18")
#let grey = luma(90)

#set document(title: "Auswertung " + d.year)
#set text(font: "Libertinus Serif", size: 10pt, lang: "de")
#set par(justify: false, leading: 0.55em)
#set page(
  paper: "a4",
  margin: (top: 2.4cm, bottom: 2.4cm, x: 1.6cm),
  header: [
    #set text(size: 8.5pt)
    #grid(
      columns: (1fr, auto), column-gutter: 1em,
      [#strong(d.practice.name) · #d.practice.owner],
      [Auswertung #d.year],
    )
    #line(length: 100%, stroke: 0.4pt)
  ],
  footer: context [
    #set text(size: 8pt)
    #line(length: 100%, stroke: 0.4pt)
    #grid(
      columns: (1fr, auto), column-gutter: 1em,
      [Erstellt mit openPrax #d.version von #d.author am #d.created.],
      [Seite #counter(page).display() von #counter(page).final().first()],
    )
  ],
)

#text(size: 16pt, weight: "bold")[Auswertung #d.year, daneben #d.before]
#if d.practice.address != "" [
  #v(-0.3em)
  #text(fill: grey, d.practice.address)
]

#for note in d.notes {
  block(width: 100%, inset: 7pt, stroke: 0.8pt + red, above: 0.8em, note)
}

#for t in d.tables {
  block(sticky: true, above: 1.5em, text(size: 12pt, weight: "bold", t.title))
  for note in t.notes {
    block(sticky: true, above: 0.6em, text(size: 8.5pt, fill: grey, note))
  }
  let n = t.header.len()
  set text(size: if n > 4 { 9pt } else { 10pt })
  table(
    columns: (1fr,) + (auto,) * (n - 1),
    align: (x, y) => if x == 0 { left } else { right },
    stroke: (x, y) => if y > 0 { (top: 0.4pt + luma(190)) },
    inset: (x: 4pt, y: 3.5pt),
    table.header(..t.header.map(h => text(size: 8pt, fill: grey, h))),
    ..t.rows.map(r => r.cells.map(c => if r.sum { strong(c) } else [#c])).flatten(),
  )
}
