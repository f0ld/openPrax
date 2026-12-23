// Verfahrensdokumentation for the documentation module (P3-24, GoBD).
// Phase 4 extends it with invoices.
#show: internal.with("Verfahrensdokumentation")

für die Behandlungsdokumentation mit openPrax, gegliedert wie von den GoBD vorgesehen: allgemeine
Beschreibung, Anwenderdokumentation, technische Systemdokumentation, Betriebsdokumentation. Bewahren
Sie jede Fassung so lange auf wie die Unterlagen, die mit dem Verfahren entstanden sind.

= 1 Allgemeine Beschreibung
#rows(
  [Praxis], responsible,
  [Erlaubnis nach dem Heilpraktikergesetz], [erteilt von: #gap(p.permit_authority)],
  [Steuernummer], gap(p.tax_number),
  [Programm], [openPrax #d.version, freie Software (GPL-3.0-or-later)],
  [Gegenstand], [Verwaltung der Patientenstammdaten und Behandlungsdokumentation nach § 630f BGB],
  [Nicht enthalten], [Rechnungen, Zahlungen, Kasse und Buchführung. Diese führt die Praxis mit: #gap("")],
)

*Aufgaben in der Praxis.* Wer mit openPrax arbeitet und welche Rechte die Personen haben:
#table(
  columns: (1fr, 4cm, 3.5cm), stroke: 0.4pt + luma(150), inset: 5pt,
  table.header([*Name*], [*Rolle*], [*Konto*]),
  ..d.users.map(u => (u.name, u.role, if u.active [aktiv] else [deaktiviert])).flatten(),
)
Inhaber: alle Rechte, auch Benutzer, Sperren und Löschen. Therapeut: Karteikarten lesen und
schreiben. Empfang und Abrechnung: Stammdaten, keine Behandlungsdaten.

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
)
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
- Einträge, Fassungen, Diagnosen und Anhänge lassen sich nur hinzufügen. Regeln in der Datenbank weisen Ändern und Löschen ab; einzige Ausnahme ist die protokollierte Löschung nach Fristablauf.
- Jede Änderung erzeugt einen Protokolleintrag mit laufender Nummer, Zeit, Person, Datensatz und Prüfwert des Inhalts. Jeder Eintrag enthält den Prüfwert seines Vorgängers (SHA-256-Kette).
- Eine Prüfung vergleicht Protokoll und Daten. Veränderte, entfernte oder untergeschobene Datensätze und Lücken in der Kette werden gemeldet.
- Der jüngste Prüfwert steht in jeder Sicherung und auf jeder gedruckten Karteikarte; ältere Sicherungen werden bei jeder neuen damit verglichen.
- Grenze: Wer über den Hauptschlüssel verfügt, könnte Daten und Kette vollständig neu aufbauen. Erkennbar ist das nur an älteren Sicherungen und Ausdrucken.
== Zeitangaben
Zeitpunkte stammen von der Uhr des Praxisrechners und werden in Weltzeit (UTC) gespeichert.
== Lesbarkeit und Auswertung
Vollständige Ausgabe je Patient als PDF und in einem dokumentierten, maschinenlesbaren Format (JSON
mit veröffentlichtem Schema), dazu die Anhänge in ihrem ursprünglichen Format.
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
  [Wiederherstellung testen], [alle 90 Tage], [],
  [Zugriffsprotokoll stichprobenweise ansehen], [vierteljährlich], [],
  [Benutzer und Rollen prüfen], [bei jedem Personalwechsel], [],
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
