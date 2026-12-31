// Data protection impact assessment (P3-22, Art. 35 DSGVO): threshold check
// first, then a voluntary assessment.
#show: internal.with("Datenschutz-Folgenabschätzung")

nach Art. 35 DSGVO. *Teil A* hält fest, ob eine Folgenabschätzung vorgeschrieben ist. *Teil B*
ist eine Folgenabschätzung für den Einsatz von openPrax, die Sie auch freiwillig durchführen
können.

#rows([Praxis], responsible, [Datenschutz-\ beauftragte Person], officer, [Aufsichtsbehörde], gap(d.authority))

= Teil A: Prüfung, ob eine Folgenabschätzung vorgeschrieben ist

Vorgeschrieben ist sie bei einem voraussichtlich hohen Risiko, insbesondere bei *umfangreicher*
Verarbeitung von Gesundheitsdaten (Art. 35 Abs. 3 lit. b DSGVO). Die Verarbeitung durch eine
einzelne Ärztin oder einen einzelnen Arzt gilt nicht als umfangreich (Erwägungsgrund 91). Für
eine Heilpraktikerpraxis mit einer behandelnden Person gilt nach unserer Einschätzung dasselbe.

Kreuzen Sie an, was auf die Praxis zutrifft:

#todo(
  [Mehrere Behandelnde nutzen denselben Patientenbestand, oder die Zahl der Patientinnen und Patienten ist für eine Einzelpraxis ungewöhnlich hoch.],
  [Patientendaten liegen bei Internetdiensten (z. B. Online-Terminbuchung, Videosprechstunde, Cloudspeicher).],
  [Verfahren mit künstlicher Intelligenz oder automatischer Auswertung von Patientendaten werden eingesetzt.],
  [Praxisräume werden mit Video überwacht.],
  [Es werden genetische oder biometrische Daten verarbeitet.],
  [Eine Verarbeitung steht auf der Liste der Aufsichtsbehörde nach Art. 35 Abs. 4 DSGVO.],
)

#v(0.6em)
*Trifft nichts zu*, ist eine Folgenabschätzung nach dieser Einschätzung nicht vorgeschrieben.
*Trifft etwas zu*, lassen Sie sich beraten. Ist sie vorgeschrieben, muss die Praxis unabhängig
von ihrer Größe auch eine Datenschutzbeauftragte oder einen Datenschutzbeauftragten benennen
(§ 38 Abs. 1 Satz 2 BDSG).

*Ergebnis*
#todo(
  [nicht vorgeschrieben; Teil B wird nicht ausgefüllt],
  [nicht vorgeschrieben; Teil B wird freiwillig ausgefüllt],
  [vorgeschrieben],
)
Begründung: #gaps(2)
#signature

#pagebreak()
= Teil B: Folgenabschätzung für openPrax

== 1 Beschreibung der Verarbeitung
openPrax ist ein Programm zur Patientenverwaltung, Behandlungsdokumentation und Abrechnung. Es läuft auf einem
Rechner der Praxis und speichert alle Daten dort verschlüsselt; #if d.calendars.any(c => c.names) [es überträgt Zeiten und Namen von Terminen in den Kalender bei #calendars(d.calendars), sonst keine Patientendaten] else [es überträgt keine
Patientendaten] über das Internet. Verarbeitet werden Stammdaten, Termine, Gesundheitsdaten, Rezepte und Empfehlungen, Rechnungen und Zahlungen der Patientinnen
und Patienten sowie Zugriffsdaten der Benutzer. Einzelheiten: Verzeichnis von Verarbeitungstätigkeiten, Teil A. Das
Programm berechnet und schlägt keine Diagnosen, Therapien, Mittel oder Dosierungen vor und prüft auch nicht, ob ein
Mittel zu einer Person passt.

== 2 Notwendigkeit und Verhältnismäßigkeit
- Die Dokumentation ist gesetzlich vorgeschrieben (§ 630f BGB), auch elektronisch zulässig.
- Pflichtangaben sind nur Name und Geburtsdatum.
- Diagnosen schlägt openPrax für die Rechnung nur bei versicherten Personen vor; die Praxis kann sie weglassen. In Daten für Steuerberatung und Finanzverwaltung sind sie nicht enthalten.
- Auf Rezepten und Empfehlungen stehen Name, Geburtsdatum und die Mittel; die Anschrift nur auf Wunsch, eine Diagnose nie von selbst.
- Aus Kontoauszügen wird nur gespeichert, was die Praxis bucht.
- Die Auswertung der Praxis kommt ohne Namen, Diagnosen, Alter, Geschlecht und Wohnort aus und wird nicht gespeichert.
- Die Speicherdauer folgt der gesetzlichen Frist; längere Aufbewahrung nur im Einzelfall mit Grund.
- Rechte der Betroffenen: Auskunft, Berichtigung, Sperrung und Löschung sind Funktionen des Programms.
- Information der Betroffenen: Informationen zum Datenschutz, Aushändigung auf der Karteikarte vermerkt.

== 3 Risiken und Maßnahmen
Bewerten Sie das verbleibende Risiko mit *gering*, *mittel* oder *hoch*.

#set text(size: 9.5pt)
#table(
  columns: (3.4cm, 1fr, 1fr, 1.9cm), stroke: 0.4pt + luma(150), inset: 5pt,
  table.header([*Risiko*], [*Maßnahmen in openPrax*], [*Aufgabe der Praxis*], [*Restrisiko*]),
  [Diebstahl oder Verlust von Rechner oder Datenträger], [Verschlüsselung von Datenbank, Anhängen und Sicherungen. Unverschlüsselte Kopien entstehen nur beim Drucken (danach gelöscht) und beim Export], [Starke Passwörter; Notfallschlüssel getrennt aufbewahren], [],
  [Unbefugte sehen Daten am Bildschirm], [Automatische Sperre nach #d.idle_minutes Minuten und vor dem Ruhezustand; Rollen], [Bildschirm abwenden, beim Verlassen sperren (Strg+L)], [],
  [Mitarbeitende öffnen Akten ohne Anlass], [Rollen, Zugriffsprotokoll, gesperrte Akten nur mit Grund], [Verpflichtung zur Verschwiegenheit; Protokoll stichprobenweise ansehen], [],
  [Einträge werden unbemerkt verändert], [Alle Fassungen bleiben erhalten; verkettetes Protokoll, tägliche Prüfung, Prüfwerte in Sicherungen und Ausdrucken], [Sicherungen und Ausdrucke aufbewahren; Meldungen nachgehen], [],
  [Datenverlust durch Defekt, Brand oder Schadprogramme], [Tägliche geprüfte Sicherungen, 7/4/12 Stände, Erinnerung an Wiederherstellungstests], [Sicherungsziel auf anderem Gerät, eine Kopie außer Haus; Virenschutz], [],
  [Passwort und Notfallschlüssel gehen beide verloren], [Mehrere Konten möglich; Notfallschlüssel wird bei der Einrichtung geprüft], [Notfallschlüssel ausdrucken und sicher verwahren. Ohne beides sind die Daten endgültig verloren.], [],
  [Ausdrucke oder Exporte geraten in falsche Hände], [Warnung vor dem Export, Protokoll, Dateinamen ohne Patientennamen], [Übergabe nur an Berechtigte; Dateien danach löschen], [],
  [Daten für Steuerberatung oder Finanzverwaltung verraten Gesundheitsdaten], [Keine Diagnosen in den Ausgaben; Bezeichnungen der Leistungen nur auf Wunsch; im Buchungsstapel für DATEV keine Namen zu Rechnungen; Dateien von Belegen nur auf Wunsch; Warnung und Protokoll], [Sicheren Weg für die Übergabe vereinbaren; Diagnosen auf Rechnungs-PDF bei Bedarf schwärzen], [],
  [Ein Rezept wird für die falsche Person oder mit falschem Mittel ausgestellt], [Name, Geburtsdatum und Warnhinweise stehen über dem Formular; ausgestellt wird nur, was die Vorschau zeigt; beim Wiederholen sind Änderungen der Produktliste gekennzeichnet; Zurückziehen mit Grund], [Vorschau und Ausdruck vor der Unterschrift lesen; ein falsches Blatt zurückholen und vernichten], [],
  [Bei einem Rückruf werden Betroffene nicht gefunden], [Suche nach der Charge in Verkäufen und Karteikarten; Hinweis auf gesperrte Akten], [Chargen beim Anwenden und Verkaufen eintragen], [],
  [Zahlung wird falsch zugeordnet, jemand wird zu Unrecht gemahnt], [Zuordnungen sind Vorschläge und werden erst nach Bestätigung gebucht; Zahlungen lassen sich übertragen; jede Mahnung wird einzeln ausgelöst], [Unsichere Vorschläge prüfen; vor dem Mahnen den Kontoauszug einlesen], [],
  [Kontoauszüge enthalten Daten Unbeteiligter], [Die Datei wird nur gelesen, nicht gespeichert; Eingänge ohne passende Rechnung sind ausgeblendet, Abbuchungen sehen nur Inhaber und Abrechnung], [Heruntergeladene Datei geschützt aufbewahren, nicht im Download-Ordner lassen], [],
  [Belege nennen Patientinnen, Patienten oder Beschäftigte, zum Beispiel Laborrechnungen und Lohnzettel], [Belege sind verschlüsselt und nur für Inhaber und Abrechnung sichtbar, Lohnbelege nach dem Buchen nur für den Inhaber; Warnung und Protokoll beim Speichern einer Kopie], [Lohnbelege selbst aufnehmen und gleich buchen; nur aufnehmen, was für die Steuer nötig ist], [],
  [Eine Auswertung verrät etwas über Einzelne], [In Datei und Ausdruck keine Angaben zu weniger als 5 Personen, auch nicht rechnerisch; keine Auswahl nach Merkmalen von Personen], [Zahlen aus Monaten mit sehr wenigen Rechnungen nicht weitergeben; keine Namen in Bezeichnungen von Leistungen], [],
  [Der Kalender oder eine Kalenderdatei verrät, wer in Behandlung ist], [Abrechnung sieht den Kalender nicht; Zugriffsprotokoll für Ausdrucke und Kalenderdatei; „Namen verbergen“ für den Bildschirm; Tagesliste nur mit dem Nötigen; Kalenderdatei und verbundener Kalender ohne Namen, Namen nur nach Einschalten durch die Praxisleitung mit Bestätigung, nie für gesperrte Akten; Termine werden nach der Frist gelöscht], [Bildschirm nicht für Wartende sichtbar; Datei und Handy schützen, Cloud des Handys klären; Tageslisten vernichten; Namen nur einschalten, wenn die Datenschutzbeauftragte oder der Datenschutzbeauftragte es für vertretbar hält], [],
  [Daten werden zu lange gespeichert], [Fristen je Akte, jährliche Erinnerung, Löschung mit Protokoll], [Jährliche Prüfung durchführen; alte Datenträger vernichten], [],
  [Fehler im Programm], [Offener Quelltext, automatische Tests; Vorabversionen sind nicht für echte Patientendaten bestimmt], [Aktualisierungen einspielen; Sicherungen testen], [],
)
#set text(size: 10.5pt)

#block(breakable: false)[
== 4 Ergebnis
#todo(
  [Das verbleibende Risiko ist vertretbar; openPrax wird eingesetzt.],
  [Weitere Maßnahmen sind nötig (unten eintragen).],
  [Es verbleibt ein hohes Risiko. Vor dem Einsatz ist die Aufsichtsbehörde zu konsultieren (Art. 36 DSGVO).],
)
#gaps(3)
Rat der datenschutzbeauftragten Person (falls benannt): #gaps(1)
Nächste Überprüfung am: #gap("", width: 4cm)
#signature
]
