// Verfahrensdokumentation for documentation, billing and accounting (P3-24, P4-18,
// P6-17, P7-27; GoBD, REQ-KASSE-3).
#show: internal.with("Verfahrensdokumentation")
#let choice(label) = box[#box(square(size: 0.7em, stroke: 0.6pt)) #label #h(0.8em)]

für Behandlungsdokumentation#if d.books [, Abrechnung und Buchhaltung] else [ und Abrechnung] mit openPrax, gegliedert wie von den GoBD vorgesehen: allgemeine
Beschreibung, Anwenderdokumentation, technische Systemdokumentation, Betriebsdokumentation. Bewahren
Sie jede Fassung so lange auf wie die Unterlagen, die mit dem Verfahren entstanden sind.

= 1 Allgemeine Beschreibung
#rows(
  [Praxis], responsible,
  [Erlaubnis nach dem Heilpraktikergesetz], [erteilt von: #gap(p.permit_authority)],
  [Steuernummer], gap(p.tax_number),
  [Programm], [openPrax #d.version, freie Software (GPL-3.0-or-later)],
  [Gegenstand], [Verwaltung der Patientenstammdaten, Behandlungsdokumentation nach § 630f BGB, Privatrezepte und Empfehlungen auf Papier, Leistungen, verkaufte Produkte, Rechnungen, unbare Zahlungen und Mahnungen#if d.books [; Belege, Ausgaben, andere Einnahmen und Anlagen, daraus die Werte für die Anlage EÜR]],
  ..if d.books {
    ([Nicht enthalten], [Kasse, Warenbestand, Lohnabrechnung und Fahrtenbuch. Diese führt die Praxis mit: #gap("") \ openPrax übermittelt nichts an das Finanzamt. Die Praxis prüft die Werte und überträgt sie selbst oder gibt sie der Steuerberatung.],
     [Umfang der Buchhaltung], [in openPrax geführt seit: #gap("", width: 3cm) \ Was außerhalb gebucht wird: #gap("")])
  } else {
    ([Nicht enthalten], [Kasse, Ausgaben, Warenbestand und Buchführung. Diese führt die Praxis mit: #gap("") \ Die Buchhaltung von openPrax nutzt die Praxis zurzeit nicht.],)
  },
  [Kassenbuch], [Bareinnahmen hält die Praxis täglich fest in: #gap("")],
  [Umsatzsteuer], [Heilbehandlungen steuerfrei nach § 4 Nr. 14 Buchst. a UStG. Andere Leistungen: \ #choice[keine] #choice[steuerpflichtig] #choice[Kleinunternehmer (§ 19 UStG)]],
  [Verkauf von Produkten], [#choice[nein] #choice[ja, als Gewerbe angemeldet am: #gap("", width: 3cm)] \ Ein Verkauf ist keine Heilbehandlung und immer steuerpflichtig, außer für Kleinunternehmer.],
)

#block(breakable: false)[
== Keine Kassenfunktion: Erklärung des openPrax-Projekts
openPrax #d.version kann *keine Barzahlungen erfassen*, auch nicht durch eine Einstellung,
Freischaltung oder Erweiterung. Als Zahlungsweg einer Rechnung gibt es nur Überweisung, Karte und
Lastschrift, bei Ausgaben außerdem die Zahlung vom privaten Konto; auch die Datenbank weist jeden
anderen Wert ab. Es gibt keine Barquittungen, keine Gutscheine und keine
Guthaben. Nach Einschätzung des Projekts hat das Programm damit keine Kassenfunktion im Sinne von
§ 146a der Abgabenordnung und braucht keine technische Sicherheitseinrichtung.

Bezahlt jemand bar, steht die Einnahme im Kassenbuch der Praxis. In openPrax lässt sich die Rechnung
dann als „Erledigt“ von der Liste offener Rechnungen nehmen. Dieser Vermerk nennt weder Betrag noch
Zahlungsweg noch Zahlungstag.

Für die Anlage EÜR kann die Praxis aus ihrem Kassenbuch die *Summe* der Bareinnahmen eines
abgeschlossenen Monats übernehmen, getrennt nach Umsatzsteuer. Dabei gibt es kein Textfeld und keinen
Bezug zu einer Rechnung, Leistung oder Person. Einzelne Barzahlungen gehören auch in kein anderes
Textfeld von openPrax.
]

*Aufgaben in der Praxis.* Wer mit openPrax arbeitet und welche Rechte die Personen haben:
#table(
  columns: (1fr, 4cm, 3.5cm), stroke: 0.4pt + luma(150), inset: 5pt,
  table.header([*Name*], [*Rolle*], [*Konto*]),
  ..d.users.map(u => (u.name, u.role, if u.active [aktiv] else [deaktiviert])).flatten(),
)
Inhaber: alle Rechte, auch Benutzer, Rechnungsangaben, Sperren und Löschen. Therapeut: Karteikarten
lesen und schreiben, Rezepte ausstellen, Produktliste pflegen, Leistungen erfassen. Empfang: Stammdaten. Abrechnung: Stammdaten, Leistungen,
Verkaufspreise, Rechnungen, Zahlungen und Mahnungen#if d.books [, Belege und Ausgaben, aber keine Löhne, Privatentnahmen und Anlagen und nicht die Seite „Jahr“]\; keine Karteikarten und keine Rezepte, aber die Diagnosen auf Rechnungen.

= 2 Anwenderdokumentation
#rows(
  [Patient aufnehmen], [Stammdaten erfassen; openPrax vergibt eine fortlaufende, nie wiederverwendete Patientennummer und weist auf mögliche Doppelte hin.],
  [Dokumentieren], [Einträge mit Art (Anamnese, Befund, Diagnose, Therapie, Verlauf …) auf der Karteikarte. Zeitpunkt und Person hält openPrax fest. Dokumentiert wird in unmittelbarem zeitlichen Zusammenhang mit der Behandlung (§ 630f Abs. 1 BGB).],
  [Korrigieren], [„Korrigieren“ legt eine neue Fassung mit Grund an. Der ursprüngliche Inhalt bleibt erhalten und lesbar.],
  [Anhänge], [Befunde, Briefe und Bilder werden als Kopie der Originaldatei verschlüsselt übernommen und lassen sich nicht ändern.],
  [Altdaten übernehmen], [Übernommene Stammdaten und Einträge tragen ihre Herkunft und ihr ursprüngliches Datum. Übernommen aus: #gap("", width: 5cm) am: #gap("", width: 2.5cm)],
  [Behandlung abschließen], [Mit dem Behandlungsende beginnt die Aufbewahrungsfrist von zehn Jahren; spätere Einträge verlängern sie. Im Einzelfall verlängert die Praxisleitung sie mit Grund.],
  [Sperren und löschen], [Nur durch die Praxisleitung; gelöscht wird frühestens nach Ablauf der Frist und nach Bestätigung.],
  [Auskunft und Ausdruck], [„Datenauskunft“ und „Karteikarte als PDF“; jeder Export wird protokolliert.],
  [Kosten vorher mitteilen], [„Kosteninformation“ auf der Karteikarte erzeugt ein PDF mit geplanten Leistungen und Preisen (§ 630c Abs. 3 BGB). Es bleibt bei der Akte; die Aushändigung wird mit Datum vermerkt.],
  [Leistungen erfassen], [Mit Behandlungstag, Ziffer, Text, Anzahl und Preis aus der Preisliste der Praxis. Änderungen legen eine neue Fassung an und sind nur möglich, solange die Leistung auf keiner gültigen Rechnung steht.],
  [Produktliste], [Die Praxis legt selbst an, was sie aufschreibt, empfiehlt oder verkauft: Name, Form, Packung, Hersteller, PZN, Abgabe und üblicher Einnahmetext. openPrax liefert keine Arzneimitteldaten. Jede Änderung legt eine neue Fassung an. Die Liste gehört zu keiner Akte und wird mit keiner gelöscht; Namen von Patientinnen und Patienten gehören nicht hinein.],
  [Rezept oder Empfehlung], [Entwurf aus der Produktliste oder als freier Text, Vorschau ansehen, „Ausstellen“, ausdrucken und von Hand unterschreiben. Es trägt immer das Datum dieses Tages. Danach ist das Blatt unveränderlich; sein Inhalt steht als Eintrag auf der Karteikarte. Verschreibungspflichtige Mittel nimmt openPrax auf kein Privatrezept. Ob etwas zu dieser Person passt, prüft openPrax nicht.],
  [Rezept zurückziehen], [Vermerk mit Grund, Tag und Person. Das Blatt bleibt gespeichert. Das Papier holt die Praxis zurück oder lässt es vernichten.],
  [Mittel anwenden], [Als Eintrag der Art „Medikation“ mit Menge und Chargenbezeichnung.],
  [Produkte verkaufen], [Nur, wenn die Praxisleitung den Verkauf einschaltet. Preis und Umsatzsteuer kommen aus der Produktliste; der Verkauf steht mit Tag, Anzahl und Charge bei den Leistungen und kommt auf die Rechnung. Für apothekenpflichtige und verschreibungspflichtige Mittel nimmt openPrax keinen Preis an.],
  [Rückruf einer Charge], [„Charge suchen“ nennt, bei wem sie angewendet oder an wen sie verkauft wurde. Die Suche wird protokolliert.],
  [Rechnung ausstellen], [Entwurf prüfen, dann „Jetzt ausstellen“. Erst dabei vergibt openPrax die nächste Nummer. Danach ist die Rechnung unveränderlich.],
  [Rechnung berichtigen], [Nur durch „Stornieren“: Eine Stornorechnung mit eigener Nummer nennt die ursprüngliche und hebt sie auf. Dann folgt eine neue Rechnung.],
  [Zahlungen], [Von Hand oder aus dem Kontoauszug (CAMT-Datei der Bank). Vorschläge prüft die Praxis, bevor gebucht wird. Jede Bankbuchung lässt sich nur einmal übernehmen. Eine Zahlung wird nicht gelöscht, sondern durch eine Gegenbuchung zurückgenommen.],
  [Offene Rechnungen], [Zahlungserinnerung und bis zu zwei Mahnungen, jeweils als unveränderliches Schreiben. „Erledigt“ und „Erlassen“ sind Vermerke mit Datum und Person; sie lassen sich aufheben, bleiben aber sichtbar.],
  [Weitergabe an die Steuerberatung], [„Für die Steuer“: Rechnungs- und Zahlungsliste oder Buchungsstapel für DATEV#if d.books [, auf Wunsch mit Ausgaben und anderen Einnahmen]. Weitergegeben wird wie oft und auf welchem Weg: #gap("")],
)
#if d.books [
== Buchhaltung
#rows(
  [Belege erfassen], [Datei hinzufügen, in das Fenster ziehen oder aus dem eigenen Beleg-Ordner übernehmen. openPrax vergibt eine fortlaufende Nummer je Jahr und bewahrt die Datei unverändert und verschlüsselt auf. Elektronische Belege werden so gespeichert, wie sie ankamen, nicht ausgedruckt und eingescannt. Belege, die älter als zehn Tage und nicht gebucht sind, kennzeichnet openPrax.],
  [Papierbelege], [nach der Arbeitsanweisung unten.],
  [Beleg aussortieren], [mit Grund. Der Beleg bleibt gespeichert und lässt sich zurückholen.],
  [Eigenbeleg], [Gibt es keine Rechnung, legt openPrax ein PDF mit Empfänger, Zweck, Betrag, Tag, Grund und dem Namen der buchenden Person als Beleg ab.],
  [Ausgabe oder andere Einnahme buchen], [mit Tag der Zahlung, Kategorie, Betrag, Umsatzsteuer, privatem Anteil und Beleg. Vorschläge kommen vom Beleg oder von der letzten Buchung mit diesem Namen; gebucht wird erst nach Prüfung. Jede Buchung erhält eine fortlaufende Nummer je Steuerjahr.],
  [Buchung berichtigen], [Nur durch „Zurücknehmen“ mit Grund: Eine Gegenbuchung hebt die erste auf. Dann wird neu gebucht.],
  [Abbuchungen auf dem Kontoauszug], [Unter „Kontoauszug“ nur für Personen, die Ausgaben buchen dürfen. openPrax speichert nur, was gebucht wird. Alles andere, auch Privates, wird nur angezeigt.],
  [Anlagen], [Nur der Inhaber: Gegenstände mit Kosten, Nutzungsdauer und Abschreibung, Abgang mit Tag und Grund. Das Anlageverzeichnis liegt der Ausfüllhilfe bei.],
  [Steuerjahr], [Nur der Inhaber: Fragen zum Jahr beantworten, offene Punkte abarbeiten, Pauschalen und private Nutzung eintragen, festschreiben und abschließen. In festgeschriebenen Zeiträumen lässt sich nichts mehr buchen. Wieder öffnen kann sie nur der Inhaber mit Begründung.],
)
== Arbeitsanweisung: Papierbelege einscannen
+ *Wer:* Eingescannt wird durch #gap("", width: 6cm), kontrolliert durch #gap("", width: 5cm).
+ *Wann:* bald nach dem Eingang, spätestens innerhalb von zehn Tagen.
+ *Was:* jeder Beleg auf Papier einzeln und vollständig, mit allen Seiten, auch der Rückseite, wenn dort etwas steht. Geheftete oder gefaltete Belege vorher lösen und glätten.
+ *Wie:* gut lesbar, in Farbe, wenn Farbe etwas bedeutet. Das Bild muss mit dem Papier übereinstimmen (§ 147 Abs. 2 AO). Es wird nichts beschnitten, bearbeitet oder geschwärzt.
+ *Aufnehmen:* in openPrax als „eingescannter Papierbeleg“ hinzufügen.
+ *Prüfen:* das Bild in openPrax mit dem Papier vergleichen: vollständig, lesbar, richtige Seiten. Ist es nicht in Ordnung, den Beleg mit Grund aussortieren und neu einscannen.
+ *Papier behalten,* bis der Beleg gebucht ist und eine Sicherung danach gelungen ist.
+ *Danach:* #choice[Papier wird aufbewahrt in: #gap("", width: 4cm)] #choice[Papier wird vernichtet, außer:] Verträge, amtliche Schreiben, Rechnungen über Anlagen und alles, was im Original gebraucht wird, zum Beispiel für die Gewährleistung. Weitere: #gap("", width: 5cm)
Ob und welche Originale vernichtet werden dürfen, ist mit der Steuerberatung abgestimmt am: #gap("", width: 3cm)
#parbreak()
]
Ausführliche Anleitung: Schnellstart-Anleitung zu openPrax. Ergänzende Regeln der Praxis:
#gaps(3)

= 3 Technische Systemdokumentation
== Aufbau
openPrax ist ein lokales Programm für Windows, macOS und Linux ohne Server; die
Patientendaten verlassen den Rechner nur als Sicherung, Ausdruck oder Export. Quelltext, Aufbau und Prüfverfahren sind öffentlich; zur eingesetzten Version
gehört der gleich bezeichnete Stand des Quelltexts.
#rows(
  [Datenbank], [eine mit SQLCipher (AES-256) verschlüsselte SQLite-Datei, Schema-Version #d.schema],
  [Anhänge], [einzeln verschlüsselte Dateien, gebunden an den Prüfwert (SHA-256) ihres Inhalts],
  [Schlüssel], [zufälliger Hauptschlüssel, für jede Person mit ihrem Passwort (Argon2id) und einmal mit dem Notfallschlüssel verschlossen],
  [Datenverzeichnis], gap(d.data_dir),
)
== Unveränderbarkeit und Nachvollziehbarkeit
- Einträge, Fassungen, Diagnosen, Anhänge, Rezepte, Produkte, Rechnungen, Zahlungen, Vermerke und Mahnungen#if d.books [, Belege und Buchungen] lassen sich nur hinzufügen. Regeln in der Datenbank weisen Ändern und Löschen ab; einzige Ausnahme ist die protokollierte Löschung nach Fristablauf.
- Jede Änderung erzeugt einen Protokolleintrag mit laufender Nummer, Zeit, Person, Datensatz und Prüfwert des Inhalts. Jeder Eintrag enthält den Prüfwert seines Vorgängers (SHA-256-Kette).
- Eine Prüfung vergleicht Protokoll und Daten. Veränderte, entfernte oder untergeschobene Datensätze und Lücken in der Kette werden gemeldet.
- Der jüngste Prüfwert steht in jeder Sicherung und auf jeder gedruckten Karteikarte; ältere Sicherungen werden bei jeder neuen damit verglichen.
- Grenze: Wer über den Hauptschlüssel verfügt, könnte Daten und Kette vollständig neu aufbauen. Erkennbar ist das nur an älteren Sicherungen und Ausdrucken.
== Rechnungen
- *Nummern:* Jahr und laufende Nummer, eine Reihe je Jahr für Rechnungen und Stornorechnungen. Nummer, Rechnung, PDF und Protokolleintrag entstehen in einem Schritt; misslingt er, wird keine Nummer verbraucht. Die Datenbank weist doppelte und übersprungene Nummern ab. Nur die Praxisleitung kann die Reihe mit einer höheren Nummer fortsetzen, zum Beispiel beim Wechsel des Programms oder nach einer Wiederherstellung. Der Grund wird gespeichert und steht in den Daten für die Betriebsprüfung. Festgelegt: #gap("", width: 5cm)
- *Inhalt:* Gespeichert werden die Positionen, alle gedruckten Angaben und das PDF mit seinem Prüfwert. Ein erneuter Ausdruck zeigt dieses PDF. Spätere Änderungen an Stammdaten, Preisen oder Briefkopf wirken nicht zurück.
- *Umsatzsteuer:* je Position festgelegt und je Steuersatz aus der Summe herausgerechnet. Steuersatz und Kleinunternehmerregelung richten sich nach dem Tag der Leistung.
- *Kontoauszüge:* openPrax liest die Datei, speichert aber nur, was gebucht wird (Tag, Betrag, Name und Verwendungszweck). Die Datei selbst bewahrt die Praxis auf: #gap("", width: 5cm)
#if d.books [
== Buchhaltung
- *Nummern:* Belege und Buchungen haben je Jahr eine eigene Reihe. Die Datenbank weist Lücken und doppelte Nummern ab.
- *Zeitpunkt:* Neben dem Tag der Zahlung stehen der Tag der Erfassung und die Person. Es zählt der Tag der Zahlung; für Zahlungen, die sich wiederholen, gilt um den Jahreswechsel die Zehn-Tage-Regel (§ 11 EStG).
- *Berechnung:* Kategorien, Zeilen der Anlage EÜR, Beträge und Grenzen kommen aus Tabellen je Steuerjahr, die zur Version des Programms gehören. Summen und Abschreibungen berechnet openPrax bei jeder Ansicht neu aus den Buchungen.
- *Abschluss:* Beim Abschließen eines Jahres speichert openPrax Werte, Journal und Ausfüllhilfe so, wie sie an diesem Tag waren. Ein neuer Abschluss ersetzt den alten nicht.
- *Festschreiben:* In einem festgeschriebenen Zeitraum weist die Datenbank Buchungen, Zahlungen und Änderungen an Anlagen ab. Wer wann festgeschrieben oder mit welcher Begründung geöffnet hat, bleibt gespeichert.
]
== Rezepte und Empfehlungen
Gespeichert werden die Mittel, wie sie auf dem Blatt stehen, alle gedruckten Angaben und das PDF mit
seinem Prüfwert, in einem Schritt mit dem Eintrag auf der Karteikarte und dem Protokoll. Ein erneuter
Ausdruck zeigt dieses PDF und wird im Zugriffsprotokoll vermerkt. Spätere Änderungen an Stammdaten,
Produktliste oder Berufsbezeichnung wirken nicht zurück.
== Zeitangaben
Zeitpunkte stammen von der Uhr des Praxisrechners und werden in Weltzeit (UTC) gespeichert.
== Lesbarkeit und Auswertung
Vollständige Ausgabe je Patient als PDF und in einem dokumentierten, maschinenlesbaren Format (JSON
mit veröffentlichtem Schema), dazu die Anhänge in ihrem ursprünglichen Format.

Für eine Außenprüfung gibt openPrax Rechnungen, Positionen, Steuersummen, Zahlungen, Vermerke und
Mahnungen eines Zeitraums als Tabellen mit Beschreibungsdatei aus (Datenträgerüberlassung, § 147
Abs. 6 AO; Beschreibungsstandard Version 1.6). Diagnosen sind darin nicht enthalten, Bezeichnungen
der Leistungen und Namen nur nach Auswahl. Auf Rechnungs-PDF stehen Diagnosen; vor der Weitergabe
prüft die Praxis, ob sie zu schwärzen sind.
#if d.books [
#parbreak()
Buchungen, Belegliste, Anlagen und Abschreibungen liegen den Tabellen bei, wenn der Inhaber sie nicht
abwählt, die Dateien der Belege nur nach Auswahl. Auf Belegen wie Laborrechnungen können Namen von
Patientinnen und Patienten stehen.
]
== Aufbewahrung
Rechnungen und Zahlungen: acht Jahre ab Ende des Kalenderjahres (§ 147 Abs. 3 AO, § 14b UStG);
Behandlungsunterlagen, auch Rezepte und Empfehlungen: zehn Jahre nach Abschluss der Behandlung (§ 630f Abs. 3 BGB). openPrax löscht
Rechnungen nur zusammen mit der Akte und frühestens, wenn beide Fristen abgelaufen sind. Vorher weist
openPrax darauf hin, dass die Steuer für diese Jahre nicht mehr änderbar sein darf (§ 147 Abs. 3 AO);
das prüft die Praxis.
#if d.books [
#parbreak()
Belege, Buchungen und Anlagen eines Steuerjahres bewahrt openPrax gemeinsam zehn Jahre auf, solange
eine Anlage noch abgeschrieben wird, länger. Löschen kann der Inhaber nur ein festgeschriebenes Jahr
als Ganzes und erst nach Ablauf der Frist. Wer wann welches Jahr gelöscht hat, bleibt gespeichert.
]
== Programmwechsel
Ändert eine neue Version den Aufbau der Datenbank, sichert openPrax sie vorher vollständig. Die
Prüfung über alle früheren Einträge bleibt danach möglich.

= 4 Betriebsdokumentation
== Datensicherung
#rows(
  [Zeitpunkt], [automatisch täglich ab #d.backup_hour Uhr und beim Schließen, sofern sich etwas geändert hat; jederzeit von Hand],
  [Ziel], [#gap(d.backup_dir) #if d.backup_place != "" [ \ #d.backup_place]],
  [Umfang], [Datenbank, Anhänge und verschlossene Schlüssel; verschlüsselt],
  [Prüfung], [jede Sicherung nach dem Schreiben],
  [Aufbewahrung], [7 Tages-, 4 Wochen- und 12 Monatssicherungen],
  [Letzte Sicherung], [#d.last_backup],
  [Letzter Wieder-\ herstellungstest], [#d.last_test],
)
== Wiederherstellung und Notfall
Neues Gerät einrichten, openPrax installieren, Sicherung mit `openprax-cli restore` in ein leeres
Verzeichnis zurückspielen, mit Passwort oder Notfallschlüssel öffnen, Prüfung abwarten. Der
Notfallschlüssel liegt hier: #gap("")
== Aktualisierung
Neue Versionen installiert: #gap(d.it_support). Vorher wird gesichert, danach die Startseite auf
Meldungen geprüft.
== Kontrollen
#table(
  columns: (1fr, 3.2cm, 4.2cm), stroke: 0.4pt + luma(150), inset: 5pt,
  table.header([*Kontrolle*], [*Wie oft*], [*Zuständig*]),
  [Meldungen auf der Startseite beachten], [täglich], [],
  [Bareinnahmen ins Kassenbuch eintragen], [täglich], [],
  [Zahlungseingänge buchen, offene Rechnungen prüfen], [monatlich], [],
  ..if d.books {
    ([Belege erfassen und buchen], [mindestens alle zehn Tage], [],
     [Eingescannte Belege mit dem Papier vergleichen], [vierteljährlich, Stichprobe], [],
     [Ausgaben mit dem Kontoauszug vergleichen], [monatlich], [],
     [Steuerjahr prüfen, festschreiben und abschließen], [jährlich], [])
  },
  [Wiederherstellung testen], [alle 90 Tage], [],
  [Zugriffsprotokoll stichprobenweise ansehen], [vierteljährlich], [],
  [Benutzer und Rollen prüfen], [bei jedem Personalwechsel], [],
  [Produktliste mit den Packungen vergleichen], [jährlich und bei neuen Packungen], [],
  [Aufbewahrungsfristen prüfen], [jährlich], [],
  [Diese Dokumentation prüfen], [jährlich und bei jeder Änderung], [],
)

= 5 Änderungen dieser Dokumentation
#table(
  columns: (2.2cm, 2.8cm, 1fr, 3.6cm), stroke: 0.4pt + luma(150), inset: 6pt,
  table.header([*Datum*], [*openPrax*], [*Änderung*], [*Name*]),
  d.date, d.version, [Erstellt], [],
  ..range(5).map(_ => ([#v(0.9em)], [], [], [])).flatten(),
)
#signature
