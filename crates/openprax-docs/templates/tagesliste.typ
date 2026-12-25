// The appointments of one day (P5-18, REQ-CAL-13). All data comes from
// /data.json as plain text.
#let d = json("/data.json")

#set document(title: "Tagesliste " + d.day)
#set text(font: "Libertinus Serif", size: 10.5pt, lang: "de")
#set par(justify: false, leading: 0.55em)
#set page(
  paper: "a4",
  margin: (top: 2.2cm, bottom: 2.2cm, x: 1.8cm),
  header: [
    #set text(size: 8.5pt)
    #strong(d.practice)
    #line(length: 100%, stroke: 0.4pt)
  ],
  footer: context [
    #set text(size: 8pt)
    #line(length: 100%, stroke: 0.4pt)
    #grid(
      columns: (1fr, auto),
      [*Enthält Gesundheitsdaten. Nach Gebrauch vernichten.* Stand: #d.printed],
      align(right)[Seite #counter(page).display() von #counter(page).final().first()],
    )
  ],
)

#text(size: 16pt, weight: "bold", d.day)
#if d.note != "" [\ #d.note]

#let grey = luma(90)
#for p in d.people [
  #v(0.6em)
  #block(sticky: true)[
    #text(size: 12.5pt, weight: "bold", p.name)
    #if p.note != "" [ #h(0.5em) #text(fill: grey, p.note)]
  ]
  #if p.rows.len() == 0 [
    Keine Termine.
  ] else [
    #table(
      columns: (2.6cm, 1fr, 4.6cm, 2.6cm),
      stroke: (x, y) => if y > 0 { (top: 0.4pt + luma(180)) },
      inset: (x: 3pt, y: 5pt),
      table.header(..("Zeit", "Name", "Terminart", "Raum").map(t => text(size: 8.5pt, fill: grey, t))),
      ..p.rows.map(r => (
        r.time,
        [
          #strong(r.name)
          #if r.details != "" [\ #text(size: 9pt, r.details)]
        ],
        r.kind,
        r.room,
      )).flatten(),
    )
  ]
]
