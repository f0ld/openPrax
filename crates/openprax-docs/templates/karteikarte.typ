// Karteikarte (P2-21). Reads all data from /data.json; every value is
// inserted as plain text.
#let d = json("/data.json")

#set document(title: "Karteikarte " + d.patient_name)
#set text(font: "Libertinus Serif", size: 10.5pt, lang: "de")
#set par(justify: false, leading: 0.55em)
#set page(
  paper: "a4",
  margin: (top: 2.6cm, bottom: 2.2cm, x: 2cm),
  header: [
    #set text(size: 8.5pt)
    #grid(
      columns: (1fr, auto),
      [#strong(d.practice.name) \ #d.practice.owner · #d.practice.address],
      align(right)[Karteikarte \ #d.patient_name],
    )
    #line(length: 100%, stroke: 0.4pt)
  ],
  footer: context [
    #set text(size: 8pt)
    #line(length: 100%, stroke: 0.4pt)
    #grid(
      columns: (1fr, auto),
      [Vertraulich – Patientendaten. #d.printed],
      align(right)[Seite #counter(page).display() von #counter(page).final().first()],
    )
  ],
)

#text(size: 16pt, weight: "bold", d.patient_name) \
#d.patient_facts

#if d.warnings != "" [
  #block(fill: rgb("#fde2e1"), inset: 7pt, radius: 3pt, width: 100%,
    text(fill: rgb("#8c1d18"), weight: "bold", "⚠ " + d.warnings))
]

#grid(
  columns: (1fr, 1fr),
  column-gutter: 1cm,
  [
    === Stammdaten
    #table(
      columns: (auto, 1fr),
      stroke: none,
      inset: (x: 0pt, y: 2pt),
      column-gutter: 8pt,
      ..d.master.map(f => (text(fill: luma(90), f.label), f.value)).flatten(),
    )
  ],
  [
    === Behandlung
    #d.status
    === Einwilligungen
    #if d.consents.len() == 0 [keine erfasst] else [
      #for c in d.consents [- #c]
    ]
  ],
)

== Einträge (#d.entries.len())

#for e in d.entries [
  #block(breakable: true, above: 0.9em, below: 0.4em)[
    #text(size: 9pt)[#strong(e.date) · #strong(e.kind) · #e.author]
    #if e.note != "" [ #text(size: 8.5pt, fill: luma(90), "(" + e.note + ")")]
    \
    #e.body
  ]
]

// Anchor (P3-29): the audit chain head on paper, outside the database.
#if d.chain_head != "" [
  #block(breakable: false, above: 2em, width: 100%)[
    #line(length: 100%, stroke: 0.4pt)
    #set text(size: 8pt, fill: luma(90))
    Prüfwert des Änderungsprotokolls, Stand #d.chain_head_at: \
    #text(font: "DejaVu Sans Mono", size: 7.5pt, d.chain_head) \
    Mit diesem Wert lässt sich später prüfen, ob das Protokoll bis zu diesem
    Zeitpunkt nachträglich verändert wurde.
  ]
]
