// Eigenbeleg (P7-07): the practice's own record of an expense without a bill.
// All data comes from /data.json as plain text.
#let d = json("/data.json")

#set document(title: "Eigenbeleg " + d.number)
#set text(font: "Libertinus Serif", size: 10.5pt, lang: "de")
#set par(justify: false, leading: 0.6em)
#set page(
  paper: "a5",
  flipped: true,
  margin: (top: 2.2cm, bottom: 1.8cm, x: 1.8cm),
  header: [
    #set text(size: 8.5pt)
    #strong(d.practice.name) \ #d.practice.owner · #d.practice.address
    #line(length: 100%, stroke: 0.4pt)
  ],
  footer: [
    #set text(size: 8pt)
    #line(length: 100%, stroke: 0.4pt)
    Erstellt mit openPrax von #d.author am #d.created.
  ],
)

#text(size: 16pt, weight: "bold")[Eigenbeleg #d.number]

#table(
  columns: (4.2cm, 1fr),
  stroke: none,
  inset: (x: 0pt, y: 3pt),
  column-gutter: 8pt,
  ..d.fields.map(f => (text(fill: luma(90), f.label), f.value)).flatten(),
)
