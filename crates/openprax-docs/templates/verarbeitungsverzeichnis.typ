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
  [Betroffene], [alle Personen aus A 1, A 4 bis A 6 und A 8],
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
  [Daten], [Name und Anschrift, Leistungen und gekaufte Produkte mit Datum, Preis und Charge, Diagnosen auf der Rechnung, Rechnungsnummer, Zahlungen mit Tag, Betrag, Name und Verwendungszweck, Mahnungen. Aus eingelesenen Kontoauszügen wird nur gespeichert, was gebucht wird.],
  [Empfänger], [Rechnungsempfänger; Steuerberatung (Beträge und Rechnungsnummern, Namen nach Auswahl, keine Diagnosen); Finanzverwaltung bei einer Prüfung. Weitere: #gap("", width: 5cm)],
  [Drittland], none-abroad,
  [Löschung], [Rechnungen und Zahlungen: acht Jahre ab Ende des Kalenderjahres (§ 147 Abs. 3 AO). openPrax löscht sie zusammen mit der Akte (A 1), wenn beide Fristen abgelaufen sind. Exportierte Dateien löscht die Praxis selbst; heruntergeladene Kontoauszüge bewahrt sie wie andere Buchungsbelege auf.],
  [Schutz], toms,
)

#activity(
  [A 6 Terminkalender],
  note: [Termine sind keine Behandlungsdokumentation. Was für die Behandlung wichtig ist, gehört in die Karteikarte.],
  [Zweck], [Vergabe und Verwaltung von Terminen, Planung der Behandlungszeiten, Nachweis versäumter oder zu spät abgesagter Termine],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b DSGVO; Termine bei einer Heilpraktikerin oder einem Heilpraktiker verraten Gesundheitsdaten: Art. 9 Abs. 2 lit. h DSGVO mit § 22 Abs. 1 Nr. 1 lit. b BDSG. Eine Einwilligung ist dafür nicht nötig. Erinnerungen verschickt openPrax nicht.],
  [Betroffene], [Patientinnen und Patienten; Personen ohne Karteikarte, die nur einen Termin haben (Name, Telefon); Behandelnde, deren Name als Kalender erscheint],
  [Daten], [Tag, Uhrzeit, Dauer, Art des Termins, behandelnde Person, Raum, Zustand (geplant, angekommen, erledigt, nicht erschienen, abgesagt), kurze Notiz der Praxis (höchstens 200 Zeichen), Sperrzeiten der Praxis; frühere Fassungen eines Termins],
  [Empfänger], [keine. Die Tagesliste und der Terminzettel für die Patientin oder den Patienten sind Ausdrucke; was damit geschieht, entscheidet die Praxis. Eine Kalenderdatei (siehe A 7) enthält ohne eine Einstellung nur Zeiten.],
  [Drittland], none-abroad,
  [Löschung], [openPrax löscht Termine selbst, #period nach dem Tag des Termins (einstellbar von einem bis zwölf Monaten; Voreinstellung drei Monate). Dasselbe gilt für Personen ohne Karteikarte. Ein Termin, der für einen Anspruch aufbewahrt wird, kann länger bleiben, höchstens bis der Anspruch verjährt ist. In Sicherungen bleiben gelöschte Termine bis zu etwa zwölf Monate enthalten (A 3).],
  [Schutz], [#toms. Rollen: Abrechnung sieht den Kalender nicht, #if d.therapists_own_only [Empfang sieht die Termine aller, Therapeuten nur die im eigenen Kalender.] else [Empfang und Therapeuten sehen die Termine aller.] Im Zugriffsprotokoll stehen der Ausdruck einer Tagesliste, das Speichern der Kalenderdatei, die Auskunft für eine Person ohne Karteikarte und das Öffnen einer Karteikarte; das Ansehen des Kalenders selbst steht dort nicht. Mit „Namen verbergen“ zeigt der Bildschirm keine Namen, zum Beispiel wenn Wartende mitlesen können.],
)
#activity(
  [A 7 Kalenderdatei und Kalender auf dem Handy],
  note: [Nur, wenn die Praxis eines davon benutzt. Die Datei ist nicht verschlüsselt. #if d.calendars.len() == 0 [Zurzeit ist kein Kalender verbunden.] else [Verbunden ist zurzeit der Kalender bei: #calendars(d.calendars).]],
  [Zweck], [Termine auch außerhalb des Rechners sehen, zum Beispiel auf einem Handy],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. b DSGVO, für Namen zusätzlich Art. 9 Abs. 2 lit. h DSGVO. Ob das genügt, wenn die Datei auf einem Handy oder in einer Cloud liegt, ist von der Datenschutzbeauftragten oder einem Anwalt zu klären.],
  [Betroffene], [Patientinnen und Patienten und Personen ohne Karteikarte, aber nur mit Namen, wenn die Praxis das eingeschaltet hat. Behandelnde bekommen nur ihre eigene Datei, die Praxisleitung die aller],
  [Daten], [Standard: nur Beginn und Ende und das Wort „Belegt“. Nur wenn die Inhaberin oder der Inhaber es eingeschaltet hat (Einstellung „Namen in der Kalenderdatei“, beim verbundenen Kalender eine eigene Wahl): der Name der Person. Nie Patientennummer, Art, Notiz, Telefon, Geburtsdatum oder Zustand; gesperrte Akten und Sperrzeiten bleiben „Belegt“. Namen sind Gesundheitsdaten.],
  [Empfänger], [Wer die Datei oder das Handy öffnen kann; der Anbieter eines verbundenen Kalenders; Anbieter der Cloud, wenn das Handy die Datei dorthin kopiert (bei Namen Vertrag nach Art. 28 DSGVO nötig, Drittland möglich): #gap("", width: 5cm)],
  [Drittland], gap(""),
  [Löschung], [Aus einem verbundenen Kalender nimmt openPrax vergangene, abgesagte und gelöschte Termine wieder heraus, ebenso alle seine Einträge, wenn die Verbindung getrennt wird; Sicherungen des Anbieters erreicht es nicht. Eine gespeicherte Datei ändert sich nicht von selbst; wählt die Praxis „Nach jeder Änderung aktualisieren“, schreibt openPrax sie nach jeder Änderung neu. Schaltet die Praxis die Namen aus, schreibt openPrax diese Datei sofort ohne Namen neu, sobald ihr Ort erreichbar ist; Kopien auf Handys und in Clouds kann openPrax nicht zurückholen. Eingeschaltet am: #gap("", width: 3cm) Nach dem Ausschalten Kopien gelöscht am: #gap("", width: 3cm)],
  [Schutz], [openPrax verlangt vor dem Einschalten der Namen eine Bestätigung und nennt die Gefahren. Mit dem Ort der Datei zusammen: #gap("", width: 6cm)],
)
#activity(
  [A 8 Buchhaltung],
  note: [Nur, wenn die Praxis sie in openPrax führt. #if d.books [Zurzeit enthält openPrax Belege oder Buchungen.] else [Zurzeit enthält openPrax keine Belege und Buchungen.]],
  [Zweck], [Erfassen von Belegen, Ausgaben, anderen Einnahmen und Anlagen, Zusammenstellung für die Anlage EÜR, Nachweis gegenüber der Finanzverwaltung],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. c DSGVO mit § 147 AO und § 4 Abs. 3 bis 7 EStG; für Beschäftigte auch Art. 6 Abs. 1 lit. b DSGVO, § 26 BDSG; für Gesundheitsdaten auf Belegen, zum Beispiel Laborrechnungen, Art. 9 Abs. 2 lit. h DSGVO],
  [Betroffene], [Lieferanten und Dienstleister; Beschäftigte (Löhne); Personen, die bewirtet oder beschenkt wurden; Patientinnen und Patienten, soweit sie auf Belegen genannt sind],
  [Daten], [Name, Tag, Betrag, Text der Buchung, Verwendungszweck gebuchter Umsätze, bei Bewirtungen und Geschenken Namen, Ort und Anlass; Belege als Datei mit allem, was darauf steht. Abbuchungen, die nicht gebucht werden, speichert openPrax nicht.],
  [Empfänger], [Steuerberatung; Finanzverwaltung bei einer Prüfung. Weitere: #gap("", width: 5cm)],
  [Drittland], none-abroad,
  [Löschung], [Alles zu einem Steuerjahr gemeinsam nach zehn Jahren (§ 147 Abs. 3 AO), solange eine Anlage noch abgeschrieben wird, später. Gelöscht wird durch die Praxisleitung. Dateien aus dem Beleg-Ordner löscht openPrax dort nach der Übernahme, überschreibt sie aber nicht.],
  [Schutz], [#toms. Rollen: Belege und Ausgaben sehen Inhaber und Abrechnung; Löhne, Privatentnahmen, Anlagen und Jahreswerte nur der Inhaber. Einen Lohnbeleg kann Abrechnung sehen, bis er gebucht ist.],
)
#activity(
  [A 9 Auswertung der Praxis],
  [Zweck], [Zusammengefasste Zahlen zu Einnahmen, Rechnungen, offenen Posten, Leistungen, Kostenträgern, neuen Patientinnen und Patienten und Ausgaben, um die eigene Praxis zu führen],
  [Rechtsgrundlage], [Art. 6 Abs. 1 lit. f DSGVO; soweit Gesundheitsdaten eingehen, Art. 9 Abs. 2 lit. h DSGVO mit § 22 Abs. 1 Nr. 1 lit. b BDSG. Von der Datenschutzbeauftragten oder dem Datenschutzbeauftragten zu prüfen.],
  [Betroffene], [Patientinnen und Patienten],
  [Daten], [Summen und Anzahlen ohne Namen, berechnet beim Öffnen und nicht gespeichert. Diagnosen, Alter, Geschlecht und Wohnort gehen nicht ein, und es gibt keine Zahlen je Mitarbeiterin oder Mitarbeiter.],
  [Empfänger], [keine. In Datei und Ausdruck stehen keine Angaben zu Gruppen von weniger als 5 Personen; Summen eines Monats stehen vollständig darin.],
  [Drittland], none-abroad,
  [Löschung], [Gespeicherte Dateien löscht die Praxis selbst.],
  [Schutz], [#toms. Abrechnung sieht nur Einnahmen, Rechnungen, offene Posten und Zahlungsdauer.],
)

#pagebreak(weak: true)
= Teil B: Verarbeitungen außerhalb von openPrax

Diese Verarbeitungen kennt openPrax nicht. Bitte ergänzen oder streichen Sie sie.

#activity(
  [B 1 Buchführung, Kassenbuch und Bank],
  note: [Was die Praxis in openPrax bucht, steht in A 8.],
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
  [Betroffene, Daten], [Name, Kontaktdaten, Termin, Anliegen; die Termine in openPrax stehen in A 6],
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
