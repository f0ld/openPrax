// Privatrezept and Empfehlung on A6, A5 or A4 (P6-07, spec phase 6, 5.4). All
// data comes from /data.json as plain text.
//
// Every page can stand alone: sender, patient, day and a line for the
// signature are repeated, so a pharmacy never holds a page without them.
#let d = json("/data.json")

#let papers = (
  a6: (width: 105mm, height: 148mm, margin: 8mm, base: 9.5pt, small: 9pt, name: 11pt, head: 16pt, sign: 14mm),
  a5: (width: 148mm, height: 210mm, margin: 13mm, base: 11.5pt, small: 10pt, name: 13pt, head: 20pt, sign: 20mm),
  a4: (width: 210mm, height: 297mm, margin: 20mm, base: 13pt, small: 11pt, name: 15pt, head: 25pt, sign: 26mm),
)
#let p = papers.at(d.paper)
#let inner = p.width - 2 * p.margin
#let gap = p.base * 0.9
#let grey = luma(80)

// Lines stay where they were typed. A string longer than any word gets places
// to break, or it would run off the page.
#let typed(t) = {
  t
    .replace(regex("\S{31,}"), m => m.text.replace(regex("\S{20}"), n => n.text + "\u{200B}"))
    .split("\n")
    .join(linebreak())
}
// The postcode stays with its town.
#let address(t) = typed(t.replace(regex("(\d{5}) "), m => m.captures.at(0) + sym.space.nobreak))
#let fixed(t) = t.replace(" ", sym.space.nobreak)
#let rule(thickness) = line(length: 100%, stroke: thickness)

#set document(title: d.heading, author: d.signer)
#set text(font: ("Libertinus Serif", "DejaVu Sans Mono"), size: p.base, lang: "de", hyphenate: false)
#set par(justify: false, leading: 0.5em, spacing: 0.7em)

#let head(page-text) = {
  set block(spacing: 0.55em)
  grid(
    columns: (1fr, auto), column-gutter: 1em, align: (left + bottom, right + bottom),
    text(size: p.head, weight: "bold", d.heading),
    text(size: p.name, weight: "bold", d.date),
  )
  rule(1.2pt)
  grid(
    columns: (1fr, auto), column-gutter: 1em,
    [
      #strong(typed(d.practice)) \
      #typed(d.signer), #typed(d.profession) \
      #address(d.address) \
      Telefon #fixed(d.phone)
    ],
    text(weight: "bold", page-text),
  )
  rule(0.5pt)
  block[
    #text(size: p.small, fill: grey)[für] #text(size: p.name, weight: "bold", typed(d.patient)), #fixed("geboren am " + d.birth_date)
    #if d.patient_address != "" [\ #address(d.patient_address)]
  ]
  rule(1.2pt)
}

#let foot = grid(
  columns: (1fr, 1fr), column-gutter: 2 * gap, row-gutter: 0.45em,
  // The stamp goes into the empty space above the line.
  v(p.sign), [],
  line(length: 100%, stroke: 0.3pt + grey), line(length: 100%, stroke: 0.8pt),
  text(size: p.small, fill: grey)[Stempel],
  text(size: p.small)[Unterschrift \ #typed(d.signer)],
)

#let labelled(label, body) = block[#text(size: p.small, fill: grey, label) #body]

#let entry(i) = {
  set block(spacing: 0.55em)
  grid(
    columns: (1fr, auto), column-gutter: 1em,
    text(size: p.name, weight: "bold", typed(i.name)),
    if i.quantity != "" { text(size: p.name)[Anzahl *#i.quantity*] },
  )
  let facts = (i.detail, i.maker).filter(x => x != "").map(typed)
  if i.pzn != "" { facts.push(strong(fixed("PZN " + i.pzn))) }
  if facts.len() > 0 { block(facts.join[ · ]) }
  if i.composition != "" { labelled[Rezeptur:][#linebreak()#typed(i.composition)] }
  if i.instructions != "" { labelled[Anwendung:][#typed(i.instructions)] }
  if i.notice != "" {
    block(width: 100%, stroke: (left: 2pt), inset: (left: 0.6em, y: 0.15em), strong(i.notice))
  }
}

// Closes an item; the mark tells the page where its last item ends.
#let closing = [#v(gap, weak: true)#line(length: 100%, stroke: 0.5pt)#metadata("end")<mark>]

// What is left below the last item of a page is struck through: nothing can be
// added by hand. A page that ends within an item has no space left.
#let strike(bottom) = {
  let marks = query(<mark>).filter(m => m.location().page() == here().page())
  if marks.len() > 0 and marks.last().value == "end" {
    let y = marks.last().location().position().y
    if bottom - y > 3mm {
      place(top + left, line(start: (p.margin, bottom), end: (p.width - p.margin, y), stroke: 0.5pt))
    }
  }
}

#context {
  let head-height = measure(width: inner, head[Seite 88 von 88]).height
  let foot-height = measure(width: inner, foot).height
  let sheet = if d.on_a4 { papers.a4 } else { p }
  let room = p.height - 2 * p.margin - head-height - foot-height - 1.5 * gap
  if room < p.height / 5 { panic("no room on the paper") }
  set page(
    width: sheet.width,
    height: sheet.height,
    margin: (
      left: p.margin,
      right: sheet.width - p.width + p.margin,
      top: p.margin + head-height + gap,
      bottom: sheet.height - p.height + p.margin + foot-height + 0.5 * gap,
    ),
    header-ascent: gap,
    footer-descent: 0.5 * gap,
    header: context {
      let last = counter(page).final().first()
      head(if last > 1 [Seite #counter(page).display() von #last])
    },
    footer: foot,
    background: context {
      strike(p.margin + head-height + gap + room)
      if not d.on_a4 { return }
      let cut = (paint: luma(120), thickness: 0.5pt, dash: "dashed")
      place(top + left, dy: p.height, line(length: p.width, stroke: cut))
      place(top + left, dx: p.width, line(length: p.height, angle: 90deg, stroke: cut))
      place(top + left, dx: p.width + 4mm, dy: p.margin, text(size: 9pt, fill: grey)[Hier abschneiden. In Originalgröße drucken.])
    },
  )

  let number(n) = text(size: p.name, weight: "bold")[#n.]
  let indent = measure(number(d.items.len())).width + 0.5em
  let parts = d.items.enumerate().map(((n, i)) => {
    place(top + left, dx: -indent, number(n + 1))
    entry(i)
  }).map(c => (indent, c))
  if d.note != "" { parts.push((0pt, labelled[Hinweis:][#typed(d.note)])) }
  for (indent, content) in parts {
    let part = [#metadata("start")<mark>#pad(left: indent, content)#closing]
    // Torn only if it does not fit on a page of its own.
    block(
      width: 100%, above: 0pt, below: gap,
      breakable: measure(width: inner, part).height > room,
      part,
    )
  }
}
