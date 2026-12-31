// The figures of a year for the Anlage EÜR (P7-20, P7-21). All data comes
// from /data.json as plain text.
#let d = json("/data.json")
#let red = rgb("#8c1d18")
#let grey = luma(90)

#set document(title: "Ausfüllhilfe Anlage EÜR " + d.year)
#set text(font: "Libertinus Serif", size: 10pt, lang: "de")
#set par(justify: false, leading: 0.55em)
#set page(
  paper: "a4",
  margin: (top: 2.4cm, bottom: 2.4cm, x: 1.8cm),
  header: [
    #set text(size: 8.5pt)
    #grid(
      columns: (1fr, auto), column-gutter: 1em,
      [#strong(d.practice.name) · #d.practice.owner],
      [Anlage EÜR #d.year · #d.state],
    )
    #line(length: 100%, stroke: 0.4pt)
  ],
  footer: context [
    #set text(size: 8pt)
    #line(length: 100%, stroke: 0.4pt)
    #grid(
      columns: (1fr, auto), column-gutter: 1em,
      [*Vorschau, nicht geprüft.* Erstellt mit openPrax #d.version von #d.author am #d.created.],
      [Seite #counter(page).display() von #counter(page).final().first()],
    )
  ],
)

#text(size: 16pt, weight: "bold")[Ausfüllhilfe zur Anlage EÜR #d.year]
#v(-0.3em)
#text(fill: grey)[
  #d.state
  #if d.practice.address != "" [ · #d.practice.address]
  #if d.tax_number != "" [ · Steuernummer #d.tax_number]
]

#for note in d.notes {
  block(width: 100%, inset: 7pt, stroke: 0.8pt + red, above: 0.8em, note)
}

#if d.findings.len() > 0 [
  #block(sticky: true, above: 1.3em, text(size: 12pt, weight: "bold")[Offene Punkte])
  #list(..d.findings)
]

#for s in d.sections [
  #block(sticky: true, above: 1.4em, text(size: 12pt, weight: "bold", s.title))
  #table(
    columns: (1.3cm, 1.3cm, 1fr, 3.6cm),
    align: (left, left, left, right),
    stroke: (x, y) => if y > 0 { (top: 0.4pt + luma(190)) },
    inset: (x: 3pt, y: 4pt),
    table.header(..("Zeile", "Kennzahl", "Bezeichnung", "Wert").map(t => text(size: 8pt, fill: grey, t))),
    ..s.rows.map(r => {
      let show-cell(t) = if r.sum { strong(t) } else { t }
      (show-cell(r.no), show-cell(r.kz), show-cell(r.label), show-cell(r.value))
    }).flatten(),
  )
]
#if d.source != "" [
  #v(0.6em)
  #text(size: 8.5pt, fill: grey)[Zeilen und Kennzahlen nach dem Vordruck: #d.source]
]

// The register of assets: ten columns need the page across.
#let small-head(..t) = table.header(..t.pos().map(t => text(size: 8pt, fill: grey, t)))
#let rule = (x, y) => if y > 0 { (top: 0.4pt + luma(190)) }
#if d.register.assets.len() > 0 or d.register.small.len() > 0 [
  #set page(flipped: true)
  #set text(size: 9pt)
  #text(size: 14pt, weight: "bold")[Anlageverzeichnis #d.year]
  #if d.register.assets.len() > 0 [
    #let t = d.register.total
    #table(
      columns: (1fr, 1.9cm) + (2.35cm,) * 7,
      align: (left, left) + (right,) * 7,
      stroke: rule,
      inset: (x: 3pt, y: 4pt),
      small-head(
        "Anlage", "Angeschafft", "Anschaffungs\u{AD}kosten", "Wert am Jahresanfang", "Zugang", "Abschreibung",
        "Sonder\u{AD}abschreibung", "Beim Abgang abgesetzt", "Wert am Jahresende",
      ),
      ..d.register.assets.map(a => (
        [#a.name \ #text(size: 8pt, fill: grey, a.info)],
        a.day, a.cost, a.opening, a.additions, a.regular, a.special, a.disposed, a.closing,
      )).flatten(),
      ..("Summe", "", "", t.opening, t.additions, t.regular, t.special, t.disposed, t.closing).map(strong),
    )
  ]
  #if d.register.small.len() > 0 [
    #block(sticky: true, above: 1.4em, text(size: 12pt, weight: "bold")[Geringwertige Wirtschaftsgüter über 250 € je Stück, ohne Umsatzsteuer])
    #text(size: 8.5pt, fill: grey)[Im Jahr der Anschaffung voll abgezogen. Der Tag ist der eingetragene Liefertag, sonst der Tag der Zahlung.]
    #table(
      columns: (1.9cm, 1fr, 2cm, 1.3cm, 2.8cm, 2.8cm, 2.8cm),
      align: (left, left, left, right, right, right, right),
      stroke: rule,
      inset: (x: 3pt, y: 4pt),
      small-head("Tag", "Was", "Buchung", "Stück", "Preis ohne USt", "Kosten", "Abgezogen"),
      ..d.register.small.map(s => (s.day, s.text, s.booking, s.pieces, s.net, s.cost, s.deducted)).flatten(),
    )
  ]
]
