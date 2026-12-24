// Sheet for someone with appointments but without a record (P5-22, Art. 15
// DSGVO). All data comes from /data.json as plain text.
#let d = json("/data.json")

#set document(title: "Auskunft zu Ihren Terminen")
#set text(font: "Libertinus Serif", size: 10.5pt, lang: "de")
#set par(justify: false, leading: 0.6em)
#set page(
  paper: "a4",
  margin: (top: 2.4cm, bottom: 2.2cm, x: 2cm),
  header: [
    #set text(size: 8.5pt)
    #strong(d.practice.name) \ #d.practice.owner · #d.practice.address
    #line(length: 100%, stroke: 0.4pt)
  ],
  footer: context [
    #set text(size: 8pt)
    #line(length: 100%, stroke: 0.4pt)
    #grid(
      columns: (1fr, auto),
      [Vertraulich. Stand: #d.printed],
      align(right)[Seite #counter(page).display() von #counter(page).final().first()],
    )
  ],
)

#let facts(rows) = table(
  columns: (3cm, 1fr),
  stroke: none,
  inset: (x: 0pt, y: 2pt),
  column-gutter: 8pt,
  ..rows.map(f => (text(fill: luma(90), f.label), f.value)).flatten(),
)

#text(size: 16pt, weight: "bold")[Auskunft zu Ihren Terminen]

Sie haben Termine bei uns, aber noch keine Patientenakte. Das ist alles, was in unserem
Praxisprogramm zu Ihnen und Ihren Terminen gespeichert ist (Art. 15 DSGVO).

#facts((
  (label: "Name", value: d.name),
  (label: "Telefon", value: if d.phone == "" { "–" } else { d.phone }),
  (label: "Eingetragen", value: d.changed + " von " + d.changed_by),
))

#for (i, a) in d.appointments.enumerate() [
  === Termin #(i + 1)
  #for (n, version) in a.versions.enumerate() [
    #if a.versions.len() > 1 [
      #if n + 1 == a.versions.len() [_Gültiger Stand_] else [_Früherer Stand (#(n + 1))_]
    ]
    #block(breakable: false, facts(version))
  ]
]

=== Wozu und wie lange
Wir verwenden diese Angaben nur, um Termine zu planen. Sie werden
#if d.delete_after_months == 1 [einen Monat] else [#d.delete_after_months Monate]
nach dem Termin automatisch gelöscht. Einen Termin, den wir für eine Forderung brauchen,
behalten wir höchstens drei Jahre über das Ende des Jahres hinaus. In verschlüsselten
Sicherungskopien bleiben gelöschte Angaben, bis diese Kopien ersetzt werden.

Alles Weitere, auch zu Ihren Rechten, steht in unseren Datenschutzhinweisen.
