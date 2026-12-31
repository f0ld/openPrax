// Shared by the compliance templates (P3-22 to P3-24). It is put in front of
// each of them; all practice data comes from /data.json as plain text.
#let d = json("/data.json")
#let p = d.practice
#let red = rgb("#8c1d18")

#set text(font: "Libertinus Serif", size: 10.5pt, lang: "de")
#set par(justify: false, leading: 0.6em)
#set list(indent: 0.3em)
// Keep "§ 630f" and "Abs. 3" on one line.
#show regex("(§|Art\.|Abs\.|lit\.|Nr\.|Satz) [0-9a-z]"): it => it.text.replace(" ", sym.space.nobreak)
#show heading.where(level: 1): set text(size: 14pt)
#show heading.where(level: 2): set text(size: 11.5pt)
#show heading: set block(above: 1.3em, below: 0.7em)

// A value the practice entered, or a line to fill in by hand.
#let gap(value, width: 100%) = if value.trim() != "" { value } else if width == 100% {
  box(width: width, height: 1.1em, stroke: (bottom: 0.5pt + luma(110)))
} else {
  box(width: width, height: 0.85em, baseline: 0.2em, stroke: (bottom: 0.5pt + luma(110)))
}
#let gaps(n) = for _ in range(n) {
  block(above: 0.4em, below: 0.4em, box(width: 100%, height: 1.3em, stroke: (bottom: 0.5pt + luma(110))))
}
// Months after which past appointments are deleted, as the practice has set
// them: "einen Monat", "3 Monate"; a line to fill in if it is not known.
#let period = if d.appointment_months == 0 {
  text(fill: red, weight: "bold")[(bitte ergänzen)]
} else if d.appointment_months == 1 [einen Monat] else [#d.appointment_months Monate]
// Calendars at a provider (REQ-CAL-19), with what goes there.
#let calendars(all) = all.map(c => c.host + if c.names { " (mit Namen)" } else { " (nur Zeiten)" }).join(", ")
#let lines(value) = value.split("\n").map(l => l.trim()).filter(l => l != "")
#let tick = box(width: 0.75em, height: 0.75em, stroke: 0.6pt, baseline: 0.05em)
#let todo(..items) = grid(
  columns: (auto, 1fr), column-gutter: 0.5em, row-gutter: 0.65em,
  ..items.pos().map(i => (tick, i)).flatten(),
)
#let rows(..cells) = table(
  columns: (4.1cm, 1fr), stroke: 0.4pt + luma(150), inset: 5pt,
  ..cells.pos().chunks(2).map(c => (table.cell(fill: luma(242), strong(c.at(0))), c.at(1))).flatten(),
)
#let responsible = [
  #p.name \ #p.owner \ #gap(p.address)
  #if d.phone != "" [\ Telefon #d.phone]
  #if d.email != "" [\ E-Mail #d.email]
]
#let officer = if d.officer != "" { d.officer } else [
  nicht benannt. Eine Pflicht besteht in der Regel erst, wenn mindestens 20 Personen ständig
  mit der automatisierten Verarbeitung beschäftigt sind oder eine
  Datenschutz-Folgenabschätzung vorgeschrieben ist (§ 38 Abs. 1 BDSG).
]
#let signature = block(breakable: false, above: 2.2em, grid(
  columns: (1fr, 1fr), column-gutter: 1cm, row-gutter: 0.4em,
  gap(""), gap(""), text(size: 8.5pt)[Ort, Datum], text(size: 8.5pt)[Unterschrift Praxisleitung],
))

// Page frame of the documents that stay in the practice.
#let internal(title, body) = {
  set document(title: title)
  set page(
    paper: "a4", margin: (top: 2.4cm, bottom: 2.3cm, x: 2cm),
    header: { set text(size: 8.5pt); grid(columns: (1fr, auto), p.name, title); line(length: 100%, stroke: 0.4pt) },
    footer: context {
      set text(size: 8pt)
      line(length: 100%, stroke: 0.4pt)
      grid(
        columns: (1fr, auto), column-gutter: 1em,
        [Muster – keine Rechtsberatung. Von der Praxis zu prüfen und zu ergänzen. Erstellt mit openPrax #d.version am #d.date.],
        [Seite #counter(page).display() von #counter(page).final().first()],
      )
    },
  )
  text(size: 17pt, weight: "bold", title)
  body
}
