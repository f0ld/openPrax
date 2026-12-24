// Letter frame for documents sent to patients (P4-08): DIN 5008 form B, fits
// a DL or C6/5 envelope with a window. Put in front of the template that uses
// it; all data comes from /data.json as plain text.
#let d = json("/data.json")
#let p = d.practice

#set document(title: d.title, author: p.owner)
#set text(font: "Libertinus Serif", size: 10.5pt, lang: "de")
#set par(justify: false, leading: 0.6em)
#show regex("(§|Art\.|Abs\.|Nr\.|Buchst\.) [0-9a-z]"): it => it.text.replace(" ", sym.space.nobreak)

#let grey = luma(90)
#let join(..parts, sep: " · ") = parts.pos().filter(x => x != "").join(sep, default: "")

#set page(
  paper: "a4",
  margin: (left: 2.5cm, right: 2cm, top: 2cm, bottom: 3.2cm),
  background: context {
    if counter(page).get().first() == 1 and "recipient" in d {
      // Fold marks and the mark for the hole punch.
      for y in (105mm, 210mm) { place(top + left, dx: 4mm, dy: y, line(length: 4mm, stroke: 0.3pt + grey)) }
      place(top + left, dx: 4mm, dy: 148.5mm, line(length: 6mm, stroke: 0.3pt + grey))
    }
    if d.draft {
      place(center + horizon, rotate(-55deg, text(size: 110pt, weight: "bold", fill: luma(232))[ENTWURF]))
    }
  },
  header: context if counter(page).get().first() > 1 {
    set text(size: 8.5pt, fill: grey)
    grid(columns: (1fr, auto), d.title, p.name)
  },
  footer: context {
    set text(size: 8pt, fill: grey)
    line(length: 100%, stroke: 0.4pt + grey)
    v(-0.5em)
    grid(
      columns: (1fr, 1fr, auto), column-gutter: 1em,
      [#p.name \ #p.address],
      [
        #if p.iban != "" [IBAN #p.iban.replace(" ", sym.space.nobreak) \ ]
        #join(if p.bic != "" { "BIC " + p.bic } else { "" }, p.bank)
      ],
      align(right)[
        #if p.tax_number != "" [Steuernummer #p.tax_number \ ]
        #if counter(page).final().first() > 1 [Seite #counter(page).display() von #counter(page).final().first()]
      ],
    )
  },
)

#let letterhead = box(width: 100%, height: 23mm, clip: true)[
  #grid(
    columns: (1fr, auto), column-gutter: 1em,
    [
      #text(size: 15pt, weight: "bold", p.name)
      #if p.owner != "" and p.owner != p.name [\ #p.owner]
      #if p.profession != "" [\ #text(size: 9.5pt, p.profession)]
    ],
    align(right, text(size: 9pt)[
      #p.address.split(",").map(s => s.trim()).join(linebreak())
      #if p.phone != "" [\ Telefon #p.phone]
      #if p.email != "" [\ #p.email]
    ]),
  )
]

// Everything above the text: letterhead, address window, facts on the right.
#let head(facts) = {
  place(top + left, letterhead)
  // The window: 85 x 45 mm, 45 mm below the edge, text 5 mm inside.
  place(top + left, dy: 25mm, box(width: 80mm, height: 45mm, clip: true)[
    #set par(leading: 0.5em)
    #box(height: 15.5mm, width: 100%, align(bottom, text(size: 7pt, fill: grey, join(p.name, p.address))))
    #v(-0.6em)
    #d.recipient.join(linebreak())
  ])
  place(top + left, dx: 100mm, dy: 30mm, box(width: 65mm)[
    #set text(size: 9.5pt)
    #grid(columns: (auto, 1fr), column-gutter: 0.8em, row-gutter: 0.55em, ..facts.flatten())
  ])
  v(76mm)
}

// How to pay, next to the code banking apps read. Kept together.
#let payment(body) = block(breakable: false, above: 1.4em, {
  if d.qr == "" { body } else {
    grid(
      columns: (1fr, auto), column-gutter: 1.2em,
      body,
      align(center)[
        #image(bytes(d.qr), format: "svg", width: 2.7cm, alt: "QR-Code für die Überweisung")
        #v(-0.7em)
        #text(size: 7pt, fill: grey)[Mit der Banking-App scannen]
      ],
    )
  }
})
