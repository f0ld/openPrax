// Patient information on data protection (P3-23, Art. 13 DSGVO). Handed out,
// so it carries no "Muster" note once the practice has approved the text.
#set document(title: "Informationen zum Datenschutz")
#set text(size: 10pt)
#set page(
  paper: "a4", margin: (top: 1.5cm, bottom: 1.7cm, x: 1.9cm), // one page, if the answers are short
  footer: context {
    set text(size: 8pt)
    line(length: 100%, stroke: 0.4pt)
    grid(
      columns: (1fr, auto),
      if d.approved != "" [#p.name · Stand #d.approved] else [Entwurf vom #d.date · Muster – keine Rechtsberatung],
      [Seite #counter(page).display() von #counter(page).final().first()],
    )
  },
)
#show heading: set block(above: 1.05em, below: 0.5em)

// Something is still missing: never print a sentence that looks complete.
#let need(value) = if value.trim() != "" { value } else { text(fill: red, weight: "bold")[(bitte ergänzen)] }

#if d.approved == "" {
  block(fill: rgb("#fde2e1"), inset: 7pt, radius: 3pt, width: 100%, text(fill: red)[
    *Entwurf – noch nicht aushändigen.* Dieses Muster ist keine Rechtsberatung. Bitte prüfen,
    ob jede Aussage auf Ihre Praxis zutrifft, und den Text dann in openPrax freigeben.
  ])
}

#text(size: 16pt, weight: "bold")[Informationen zum Umgang mit Ihren Daten]

Wer Sie behandelt, muss Angaben über Ihre Gesundheit aufschreiben und aufbewahren. Hier lesen
Sie, was mit Ihren Daten geschieht und welche Rechte Sie haben (Art. 13 der
Datenschutz-Grundverordnung, DSGVO).

== Wer ist verantwortlich?
#need(p.name), #need(p.owner) \
#need(p.address) \
#need((if d.phone != "" { "Telefon " + d.phone }, if d.email != "" { "E-Mail " + d.email }).filter(x => x != none).join(" · ", default: ""))
#if d.officer != "" [ \ Datenschutzbeauftragte Person: #d.officer]

== Welche Daten verarbeiten wir und wozu?
Wir verarbeiten Ihre Daten, um Sie zu behandeln, die Behandlung zu dokumentieren und sie
abzurechnen. Das sind Ihre Kontaktdaten und Ihr Geburtsdatum, Angaben zu Ihrer Versicherung und
Ihre Gesundheitsdaten: Vorgeschichte, Beschwerden, Befunde, Diagnosen, Behandlungen und deren
Verlauf, angewendete, verordnete oder empfohlene Mittel sowie Unterlagen, die Sie uns geben.
Dazu kommen Ihre Termine mit Tag, Uhrzeit und Art, Rechnungen und Ihre Zahlungen, die wir anhand unserer Kontoauszüge zuordnen. Zahlt
jemand anderes für Sie, speichern wir auch dessen Namen. Von anderen Behandelnden oder Laboren
erhalten wir Daten nur, wenn Sie einverstanden sind oder den Auftrag dazu gegeben haben.

== Auf welcher Grundlage?
- Behandlungsvertrag mit Ihnen: Art. 6 Abs. 1 lit. b DSGVO
- Gesetzliche Pflichten, vor allem die Pflicht zur Dokumentation (§ 630f BGB) und die Aufbewahrung von Rechnungen: Art. 6 Abs. 1 lit. c DSGVO
- Gesundheitsdaten: Art. 9 Abs. 2 lit. h DSGVO in Verbindung mit § 22 Abs. 1 Nr. 1 lit. b BDSG
- Ihre Einwilligung, wo wir Sie gesondert darum bitten, zum Beispiel für Terminerinnerungen, Fotos oder die Weitergabe an andere Behandelnde: Art. 6 Abs. 1 lit. a und Art. 9 Abs. 2 lit. a DSGVO

Sie sind nicht verpflichtet, uns Auskunft zu geben. Ohne die nötigen Angaben können wir Sie aber
möglicherweise nicht sorgfältig behandeln.

== Wer erhält Ihre Daten?
Wir behandeln Ihre Angaben vertraulich. Wir geben sie nur weiter, wenn das für Ihre Behandlung
oder die Abrechnung nötig ist, wenn ein Gesetz es verlangt oder wenn Sie eingewilligt haben.
Mögliche Empfänger:
#if lines(d.recipients).len() == 0 [ #need("") ] else [ #for r in lines(d.recipients) [- #r] ]
Rezepte und Empfehlungen bekommen nur Sie, auf Papier. Eine Apotheke erfährt davon, was
Sie ihr vorlegen. Eine Übermittlung in Staaten außerhalb der Europäischen Union und des Europäischen
Wirtschaftsraums ist nicht vorgesehen. Automatisierte Entscheidungen einschließlich Profiling
(Art. 22 DSGVO) finden nicht statt.

== Wie lange bewahren wir Ihre Daten auf?
Ihre Behandlungsunterlagen bewahren wir zehn Jahre nach dem Abschluss der Behandlung auf
(§ 630f Abs. 3 BGB). Rechnungen und Buchungsbelege müssen wir nach den steuerlichen Vorschriften in
der Regel acht Jahre aufbewahren (§ 147 Abgabenordnung). Rechnungen gehören zu Ihrer Akte und werden
mit ihr gelöscht, sobald beide Fristen abgelaufen sind. Länger bewahren wir sie nur im Einzelfall auf, zum
Beispiel solange Ansprüche geklärt werden. Danach löschen wir sie. Termine löschen wir nach einer kurzen Frist, in der Regel drei Monate nach dem Termin; was für die Behandlung wichtig ist, steht in Ihrer Akte. In verschlüsselten
Sicherungskopien können Akten und Termine noch etwa ein Jahr länger enthalten sein.

== Welche Rechte haben Sie?
Sie können Auskunft über Ihre Daten und eine Kopie verlangen (Art. 15 DSGVO, § 630g BGB); die
erste Kopie ist kostenlos. Sie können falsche Daten berichtigen (Art. 16), Daten löschen
(Art. 17) oder ihre Verarbeitung einschränken lassen (Art. 18) und Ihre Daten in einem gängigen
Format erhalten (Art. 20). Solange wir gesetzlich zur Aufbewahrung verpflichtet sind, können wir
Behandlungsunterlagen nicht löschen; wir schränken ihre Verarbeitung dann auf Wunsch ein.

*Einwilligungen* können Sie jederzeit mit Wirkung für die Zukunft widerrufen. Was bis dahin
geschehen ist, bleibt rechtmäßig.

*Widerspruch:* Soweit wir Daten aufgrund eines berechtigten Interesses verarbeiten (Art. 6
Abs. 1 lit. f DSGVO), können Sie aus Gründen, die sich aus Ihrer besonderen Situation ergeben,
widersprechen (Art. 21).

Wenden Sie sich dafür einfach an uns. Sie können sich außerdem bei einer Aufsichtsbehörde für den
Datenschutz beschweren (Art. 77), zum Beispiel bei dieser: \
#need(d.authority)
