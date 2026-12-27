// The next appointments of one patient, to take home (P5-18): A6 in the corner
// of an A4 sheet, with lines for cutting. All data comes from /data.json as
// plain text.
#let d = json("/data.json")

#let size = (width: 105mm, height: 148mm)
#set document(title: "Ihre Termine")
#set text(font: "Libertinus Serif", size: 11pt, lang: "de")
#set par(justify: false, leading: 0.55em)
#set page(paper: "a4", margin: 0pt)

#let cut = (paint: luma(120), thickness: 0.5pt, dash: "dashed")
#place(top + left, dy: size.height, line(length: size.width, stroke: cut))
#place(top + left, dx: size.width, line(length: size.height, angle: 90deg, stroke: cut))

#block(..size, inset: 9mm, clip: true)[
  #strong(d.practice.name) \
  #text(size: 9pt)[
    #d.practice.address
    #if d.phone != "" [\ Telefon #d.phone]
  ]
  #line(length: 100%, stroke: 0.4pt)
  #text(size: 14pt, weight: "bold")[Ihre Termine] \
  #d.name
  #v(0.3em)
  #table(
    columns: (1fr, auto),
    stroke: (x, y) => if y > 0 { (top: 0.4pt + luma(180)) },
    inset: (x: 0pt, y: 4pt),
    ..d.rows.map(r => (
      [#r.day #if r.person != "" [\ #text(size: 9pt)[bei #r.person]]],
      strong(r.time),
    )).flatten(),
  )
  #if d.more > 0 [#text(size: 9pt)[und #d.more weitere]]
  #if d.partial [#text(size: 9pt)[Termine bei anderen Behandelnden der Praxis stehen nicht auf diesem Zettel.]]
  #place(bottom + left, text(size: 8.5pt)[
    Können Sie nicht kommen? Bitte sagen Sie uns früh Bescheid. \
    #text(fill: luma(90))[Stand: #d.printed]
  ])
]
