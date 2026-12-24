// Records of processing activities (P3-22, Art. 30 Abs. 1 DSGVO).
#let activity(title, note: none, ..cells) = block(breakable: false)[
  == #title
  #if note != none { block(below: 0.6em, text(size: 9.5pt, style: "italic", note)) }
  #rows(..cells)
]
#let toms = [siehe „Technische und organisatorische Maßnahmen“]
#let none-abroad = [keine]

#show: internal.with("Verzeichnis von Verarbeitungstätigkeiten")

nach Art. 30 Abs. 1 DSGVO. Das Verzeichnis ist auch für kleine Praxen Pflicht, weil sie
Gesundheitsdaten verarbeiten (Art. 30 Abs. 5). Es bleibt in der Praxis und wird der
Aufsichtsbehörde auf Anfrage vorgelegt.

= Verantwortlich
#rows(
  [Praxis], responsible,
  [Datenschutz-\ beauftragte Person], officer,
  [Aufsichtsbehörde], gap(d.authority),
  [Zuletzt geprüft], [am: #gap("", width: 3cm) von: #gap("", width: 5cm)],
)

= Teil A: Verarbeitungen in openPrax

#activity(
  [A 1 Patientenverwaltung und Behandlungsdokumentation],
  [Zweck], [Behandlung, Erfüllung des Behandlungsvertrags, gesetzliche Dokumentation (§ 630f BGB), Benachrichtigung bei Rückrufen von Arzneimitteln],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b und c, Art. 9 Abs. 2 lit. h DSGVO mit § 22 Abs. 1 Nr. 1 lit. b BDSG; für einzelne Vorgänge Einwilligung (Art. 9 Abs. 2 lit. a)],
  [Betroffene], [Patientinnen und Patienten; genannte Angehörige, Mitbehandelnde und abweichende Rechnungsempfänger],
  [Daten], [Name, Geburtsdatum, Geschlecht, Anschrift, Telefon, E-Mail, Versicherung, Warnhinweise; Anamnese, Befunde, Diagnosen (ICD-10-GM), Therapie, Verlauf, Aufklärung, Rezepte und Empfehlungen, angewendete Mittel mit Charge, Dokumente und Bilder; Einwilligungen; Herkunft übernommener Altdaten],
  [Empfänger], [#if lines(d.recipients).len() == 0 { gaps(2) } else { list(..lines(d.recipients)) } Rezepte und Empfehlungen erhält nur die Patientin oder der Patient, auf Papier; Apotheken bekommen sie von dort.],
  [Drittland], none-abroad,
  [Löschung], [zehn Jahre nach Behandlungsende bzw. letzter Dokumentation (§ 630f Abs. 3 BGB), im Einzelfall länger mit festgehaltenem Grund. openPrax führt die Fristen und erinnert einmal im Jahr; gelöscht wird nach Bestätigung durch die Praxisleitung. Übrig bleiben Patientennummer, Löschdatum und Name der löschenden Person.],
  [Schutz], toms,
)
#activity(
  [A 2 Auskunft, Kopien und Ausdrucke],
  [Zweck], [Auskunft und Kopie (Art. 15 DSGVO, § 630g BGB), Datenübertragung (Art. 20 DSGVO), Ausdruck der Karteikarte],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. c, Art. 9 Abs. 2 lit. h DSGVO],
  [Betroffene], [Patientinnen und Patienten],
  [Daten], [vollständige Akte mit früheren Fassungen, Anhängen, Rechnungen und Zahlungen; Zeitpunkte der Zugriffe ohne Namen],
  [Empfänger], [die betroffene Person oder von ihr Bevollmächtigte. Vorher prüfen, ob andere Personen genannt sind (Art. 15 Abs. 4 DSGVO).],
  [Drittland], none-abroad,
  [Löschung], [Die erzeugten Dateien sind nicht verschlüsselt und werden nach der Übergabe von der Praxis gelöscht. openPrax protokolliert jeden Export.],
  [Schutz], toms,
)
#activity(
  [A 3 Datensicherung],
  [Zweck], [Wiederherstellung nach Verlust oder Defekt, Nachweis der Unverändertheit],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. c mit Art. 32 Abs. 1 lit. b und c DSGVO],
  [Betroffene], [alle Personen aus A 1, A 4 und A 5],
  [Daten], [vollständiger Datenbestand, verschlüsselt],
  [Empfänger], [keine; Aufbewahrungsort: #gap(d.backup_place)],
  [Drittland], none-abroad,
  [Löschung], [7 Tages-, 4 Wochen- und 12 Monatssicherungen, ältere werden beim Sichern ersetzt. Gelöschte Akten sind deshalb bis zu etwa zwölf Monate in Sicherungen enthalten. Sicherungen, die nicht mehr zum Änderungsprotokoll passen, bleiben als Beweis erhalten, bis die Praxis entscheidet.],
  [Schutz], toms,
)
#activity(
  [A 4 Benutzerkonten, Änderungs- und Zugriffsprotokoll],
  note: [Betrifft auch Mitarbeitende. Informieren Sie sie darüber (Art. 13 DSGVO).],
  [Zweck], [Zugriffsschutz, Nachweis wer was wann dokumentiert, geöffnet, gedruckt oder exportiert hat],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. c mit Art. 32 DSGVO und § 630f Abs. 1 BGB; bei Beschäftigten außerdem Art. 6 Abs. 1 lit. b und f DSGVO],
  [Betroffene], [Praxisleitung und Mitarbeitende; Patientinnen und Patienten],
  [Daten], [Name, frühere Namen, Berufsbezeichnung, Anmeldename, Rolle, Zeitpunkt und Art des Zugriffs, betroffene Akte],
  [Empfänger], [keine; Einsicht nur durch die Praxisleitung],
  [Drittland], none-abroad,
  [Löschung], [Das Änderungsprotokoll ist Teil der Dokumentation und wird nicht gelöscht; es enthält Prüfwerte statt Inhalten. Das Zugriffsprotokoll löscht openPrax bisher nicht, auch nicht zusammen mit der Akte. Beabsichtigte Frist: #gap("", width: 5cm)],
  [Schutz], toms,
)

#activity(
  [A 5 Abrechnung],
  [Zweck], [Information über die Kosten, Rechnungen, Zuordnung von Zahlungen, Mahnungen, steuerliche Aufzeichnungen],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b und c DSGVO (Behandlungsvertrag; § 630c Abs. 3 BGB, § 147 AO, § 14b UStG); Gesundheitsdaten auf Rechnungen: Art. 9 Abs. 2 lit. h, bei offenen Forderungen lit. f DSGVO],
  [Betroffene], [Patientinnen und Patienten, abweichende Rechnungsempfänger, Personen, die für andere zahlen],
  [Daten], [Name und Anschrift, Leistungen und gekaufte Produkte mit Datum, Preis und Charge, Diagnosen auf der Rechnung, Rechnungsnummer, Zahlungen mit Tag, Betrag, Name und Verwendungszweck, Mahnungen. Aus eingelesenen Kontoauszügen wird nur gespeichert, was einer Rechnung zugeordnet wurde.],
  [Empfänger], [Rechnungsempfänger; Steuerberatung (Beträge und Rechnungsnummern, Namen nach Auswahl, keine Diagnosen); Finanzverwaltung bei einer Prüfung. Weitere: #gap("", width: 5cm)],
  [Drittland], none-abroad,
  [Löschung], [Rechnungen und Zahlungen: acht Jahre ab Ende des Kalenderjahres (§ 147 Abs. 3 AO). openPrax löscht sie zusammen mit der Akte (A 1), wenn beide Fristen abgelaufen sind. Exportierte Dateien löscht die Praxis selbst; heruntergeladene Kontoauszüge bewahrt sie wie andere Buchungsbelege auf.],
  [Schutz], toms,
)

#pagebreak(weak: true)
= Teil B: Verarbeitungen außerhalb von openPrax

Diese Verarbeitungen kennt openPrax nicht. Bitte ergänzen oder streichen Sie sie.

#activity(
  [B 1 Buchführung, Kassenbuch und Bank],
  [Zweck], [Buchführung, Bareinnahmen, Zahlungsverkehr, steuerliche Pflichten],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b und c DSGVO, § 147 AO],
  [Betroffene, Daten], [Patientinnen und Patienten, Lieferanten: Name, Beträge, Rechnungsnummern, Bankverbindung],
  [Programm], gap(""),
  [Empfänger], [z. B. Steuerberatung, Bank, Finanzamt: #gap("")],
  [Drittland], gap(""),
  [Löschung], [Buchungsbelege in der Regel acht Jahre, Bücher und Jahresabschlüsse zehn Jahre],
)
#activity(
  [B 2 Termine, Telefon, E-Mail],
  [Zweck], [Terminvergabe und Kommunikation],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b DSGVO; Erinnerungen und E-Mails mit Gesundheitsbezug nur mit Einwilligung],
  [Betroffene, Daten], [Name, Kontaktdaten, Termin, Anliegen],
  [Programm, Anbieter], gap(""),
  [Auftragsverarbeitung], [Vertrag nach Art. 28 DSGVO geschlossen am: #gap("", width: 4cm)],
  [Drittland], gap(""),
  [Löschung], gap(""),
)
#activity(
  [B 3 Personalverwaltung],
  note: [Entfällt ohne Beschäftigte.],
  [Zweck], [Begründung und Durchführung der Arbeitsverhältnisse, Lohnabrechnung],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b und c DSGVO, § 26 BDSG],
  [Betroffene, Daten], [Beschäftigte: Stammdaten, Arbeitszeit, Lohn- und Steuerdaten],
  [Empfänger], [z. B. Lohnbüro, Finanzamt, Krankenkassen: #gap("")],
  [Löschung], gap(""),
)
#activity(
  [B 4 Internetseite],
  note: [Entfällt ohne eigene Seite.],
  [Zweck], [Information über die Praxis],
  [Anbieter], gap(""),
  [Betroffene, Daten], [Besucherinnen und Besucher: IP-Adresse, Protokolldaten, Formulareingaben],
  [Löschung], gap(""),
)
#activity(
  [B 5 #gap("", width: 8cm)],
  [Zweck], gap(""), [Rechtsgrundlage], gap(""), [Betroffene, Daten], gap(""),
  [Empfänger], gap(""), [Drittland], gap(""), [Löschung], gap(""),
)
