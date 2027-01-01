// Technical and organisational measures (P3-22, Art. 32 DSGVO), ordered by
// the protection goals of the Standard-Datenschutzmodell.
#show: internal.with("Technische und organisatorische Maßnahmen")

nach Art. 32 DSGVO, geordnet nach den Gewährleistungszielen des Standard-Datenschutzmodells
(SDM). Was openPrax technisch leistet, ist eingetragen. Was die Praxis selbst regeln muss,
steht zum Ankreuzen daneben: Kreuzen Sie nur an, was wirklich umgesetzt ist.

#rows([Praxis], responsible, [Datenschutz-\ beauftragte Person], officer)

#let goal(title, tech, practice) = [
  = #title
  == Durch openPrax #d.version
  #tech
  == Durch die Praxis
  #practice
]

#goal([1 Vertraulichkeit], [
  - Datenbank (SQLCipher, AES-256), Anhänge und Sicherungen sind verschlüsselt. Ohne Passwort oder Notfallschlüssel ist ein entwendeter Rechner oder Datenträger nicht lesbar.
  - Jede Person hat ein eigenes Konto mit Passwort (mindestens 10 Zeichen, Argon2id) und eine Rolle: Inhaber, Therapeut, Empfang oder Abrechnung. Empfang sieht nur Stammdaten. Abrechnung sieht außerdem Leistungen und Rechnungen mit den darauf gedruckten Diagnosen, Belege und Ausgaben, aber keine Karteikarten, Löhne und Anlagen.
  - Automatische Sperre nach #d.idle_minutes Minuten ohne Eingabe und vor dem Ruhezustand. Die Einstellung gilt für diesen Rechner.
  - #if d.calendars.len() == 0 [openPrax überträgt keine Praxis- oder Patientendaten über das Internet; es] else [openPrax überträgt über das Internet nur Termine in den Kalender bei: #calendars(d.calendars). Die Übertragung ist verschlüsselt (HTTPS). Zeiten kommen ohne Angabe zur Person an; mit Namen sind es Gesundheitsdaten, die der Anbieter lesen kann. Das Passwort dafür liegt nur in der verschlüsselten Datenbank. Sonst überträgt openPrax keine Praxis- oder Patientendaten. Es] gibt keine Fernwartung und keine Nutzungsstatistik.#if d.update_check [ Eingeschaltet ist die wöchentliche Suche nach neuen Versionen: Sie ruft eine Datei von GitHub ab; dabei wird die IP-Adresse des Anschlusses übermittelt. Neue Versionen werden erst auf Knopfdruck geladen, ebenfalls von GitHub, und nur mit gültiger Signatur und nach einer Datensicherung eingespielt.]
  - Beim Drucken entsteht eine unverschlüsselte Kopie im temporären Ordner des angemeldeten Benutzers. openPrax löscht sie beim nächsten Druck, beim Sperren und beim Beenden. Gelingt das nicht, weil das PDF-Programm sie noch geöffnet hat, versucht openPrax es beim nächsten Sperren oder Start erneut.
  - Der Kalender zeigt Namen von Menschen mit einem Termin; das sind Gesundheitsdaten. Abrechnung sieht den Kalender nicht. Die Schaltfläche „Namen verbergen“ im Kalender blendet die Namen auf dem Bildschirm aus. Eine gedruckte Tagesliste enthält nur, was gebraucht wird (nicht abgesagte Termine, keine Notizen; Geburtsdatum und Telefon nur auf Wunsch), und steht im Zugriffsprotokoll.
  - Die Kalenderdatei für das Handy ist nicht verschlüsselt. Ohne Einstellung enthält sie nur Zeiten und das Wort „Belegt“. Nur die Praxisleitung kann Namen einschalten, nach einer Bestätigung; gesperrte Akten und Sperrzeiten bleiben „Belegt“. Ausschalten schreibt die gehaltene Datei sofort neu; Kopien auf Handys und in Clouds bleiben.
  - Gesperrte Akten (Art. 18 DSGVO) erscheinen in keiner Liste; nur die Praxisleitung kann sie mit Angabe eines Grundes öffnen.
], todo(
  [Praxisräume und Aktenschränke sind außerhalb der Öffnungszeiten abgeschlossen.],
  [Bildschirme sind von Wartenden nicht einsehbar. Der Bildschirm mit dem Kalender steht so, dass der Empfangsbereich nicht mitliest, oder „Namen verbergen“ ist eingeschaltet.],
  [Gedruckte Tageslisten liegen nicht offen aus und werden nach dem Tag vernichtet.],
  [Wird die Kalenderdatei benutzt: Ort der Datei und Handy sind geschützt (Gerätesperre, Verschlüsselung des Handys); ob die Cloud des Handys Termine kopiert, ist geklärt: #gap("", width: 5cm)],
  [Ist ein Kalender bei einem Anbieter verbunden: Es ist ein App-Passwort, nicht das Hauptpasswort; bei Übertragung mit Namen gibt es mit ihm einen Vertrag nach Art. 28 DSGVO: #gap("", width: 4cm)],
  [Am Rechner meldet sich jede Person mit eigenem Betriebssystem-Konto an; dessen Sperre ist eingerichtet.],
  [Passwörter werden nicht weitergegeben und nicht am Arbeitsplatz notiert.],
  [Der Notfallschlüssel liegt getrennt vom Rechner an einem sicheren Ort: #gap("", width: 5.5cm)],
  [Mitarbeitende sind schriftlich zur Verschwiegenheit verpflichtet, am: #gap("", width: 4cm)],
  [Konten ausgeschiedener Personen werden am letzten Arbeitstag deaktiviert.],
  [Unverschlüsselte Ausdrucke und Exporte (PDF, ZIP, CSV) werden danach gelöscht oder vernichtet.],
  [Ausgestellte Rezepte liegen nicht offen aus; blanko unterschriebene Blätter gibt es nicht.],
  [Heruntergeladene Kontoauszüge sind aufzubewahren (§ 147 AO) und liegen an einem geschützten Ort, nicht im Download-Ordner.],
  [Daten für die Steuerberatung gehen auf einem sicheren Weg dorthin, und zwar: #gap("", width: 5.5cm)],
  [Betreuung der Rechner durch: #gap(d.it_support, width: 7cm). Ein Vertrag nach Art. 28 DSGVO liegt vor, sofern Zugriff auf Patientendaten möglich ist.],
))

#goal([2 Integrität], [
  - Einträge werden nie überschrieben: Jede Korrektur ist eine neue Fassung mit Zeitpunkt, Person und Grund; frühere Fassungen bleiben lesbar.
  - Ausgestellte Rechnungen, gebuchte Zahlungen, Belege und Buchungen sind unveränderlich; berichtigt wird durch Storno und Gegenbuchung.
  - Ausgestellte Rezepte und Empfehlungen sind unveränderlich; ein erneuter Ausdruck zeigt genau das gespeicherte Blatt.
  - Alle Änderungen stehen in einem Protokoll, dessen Einträge durch Prüfwerte verkettet sind. Nachträgliche Eingriffe in die Datenbank fallen bei der Prüfung auf.
  - Datenbank und Protokoll werden täglich nach der Anmeldung und bei jeder Sicherung geprüft; Auffälligkeiten zeigt die Startseite. Automatische Sicherungen halten dann an.
  - Der Prüfwert steht in jeder Sicherung und auf jeder gedruckten Karteikarte, also auch außerhalb der Datenbank.
  - Grenze: Wer das Passwort der Praxisleitung und Zugriff auf alle Sicherungen hat, könnte Daten und Protokoll neu aufbauen.
], todo(
  [Betriebssystem und Programme werden zeitnah aktualisiert, ein Virenschutz ist aktiv.],
  [Meldungen auf der Startseite werden sofort nachgegangen; zuständig: #gap("", width: 5cm)],
  [Niemand außer der Praxisleitung hat Administratorrechte am Praxisrechner.],
))

#goal([3 Verfügbarkeit und Belastbarkeit], [
  - Automatische Sicherung täglich ab #d.backup_hour Uhr und beim Schließen, sofern sich etwas geändert hat; jede Sicherung wird nach dem Schreiben geprüft.
  - Aufbewahrt werden 7 Tages-, 4 Wochen- und 12 Monatssicherungen.
  - Fehlt das Sicherungsziel oder ist die letzte Sicherung zu alt, warnt openPrax.
  - Alle 90 Tage erinnert openPrax an einen Wiederherstellungstest. Letzte Sicherung: #d.last_backup. Letzter Test: #d.last_test.
], todo(
  [Die Sicherungen liegen auf einem anderen Gerät: #gap(d.backup_place, width: 7cm)],
  [Mindestens eine Sicherung liegt außerhalb der Praxisräume oder ist vor Brand und Diebstahl geschützt.],
  [Ein Ersatzrechner ist verfügbar oder kurzfristig zu beschaffen.],
  [Der Wiederherstellungstest wird mindestens vierteljährlich durchgeführt.],
))

#goal([4 Nichtverkettung (Zweckbindung)], [
  - Patientendaten bleiben in der Praxis. Die Seite „Auswertung“ zählt nur Zahlen der Praxis zusammen, ohne Namen und Diagnosen; in Datei und Ausdruck fehlen Angaben zu weniger als 5 Personen.
  - Daten für Steuerberatung und Finanzverwaltung enthalten keine Diagnosen; Bezeichnungen von Leistungen nur auf Wunsch.
  - Zusätzliche Verwendungen (E-Mail, Erinnerungen, Fotos, Weitergabe) werden als Einwilligung mit Datum erfasst, ein Widerruf ebenso.
], todo(
  [Patientendaten werden nicht in private Geräte, Messenger oder Internetdienste übernommen.],
  [Fotos entstehen nur mit Einwilligung und werden nach der Übernahme vom Aufnahmegerät gelöscht.],
))

#goal([5 Transparenz], [
  - Das Zugriffsprotokoll zeigt der Praxisleitung, wer welche Akte wann geöffnet oder exportiert, wer ein Rezept erneut gedruckt und wer nach einer Charge gesucht hat.
  - Quelltext, Datenformat und Prüfverfahren von openPrax sind öffentlich dokumentiert.
], todo(
  [Patientinnen und Patienten erhalten die Informationen zum Datenschutz (Art. 13 DSGVO); das Datum steht auf der Karteikarte.],
  [Mitarbeitende sind über das Zugriffsprotokoll informiert.],
  [Das Verzeichnis von Verarbeitungstätigkeiten ist aktuell.],
))

#goal([6 Intervenierbarkeit (Rechte der Betroffenen)], [
  - Auskunft, Kopie und Datenübertragung: „Datenauskunft“ erzeugt alle gespeicherten Daten als PDF, JSON und Originaldateien.
  - Berichtigung mit erhaltener Vorgeschichte, Einschränkung durch „Akte sperren“.
  - Termine löscht openPrax selbst, #period nach dem Tag des Termins (einstellbar von einem bis zwölf Monaten).
  - Löschung nach Ablauf der Aufbewahrungsfrist; Löschprotokoll ohne Inhalte. In Sicherungen bleiben gelöschte Akten bis zu etwa zwölf Monate enthalten und werden nicht anderweitig genutzt.
], todo(
  [Anfragen werden innerhalb eines Monats beantwortet; zuständig: #gap("", width: 5cm)],
  [Nach einer Wiederherstellung aus einer Sicherung werden inzwischen gelöschte Akten erneut gelöscht.],
  [Nicht mehr benutzte Sicherungslaufwerke werden sicher gelöscht oder vernichtet.],
))

#goal([7 Datenminimierung], [
  - Pflichtangaben sind nur Name und Geburtsdatum, alles Weitere ist freiwillig.
  - Auf Rezepten und Empfehlungen steht die Anschrift nur auf Wunsch, eine Diagnose nie von selbst.
  - Dateinamen von Ausdrucken und Exporten enthalten die Patienten- oder Rechnungsnummer, nicht den Namen.
], todo(
  [Es wird nur erfasst, was für Behandlung, Abrechnung oder gesetzliche Pflichten nötig ist.],
))

= 8 Datenpannen und regelmäßige Überprüfung

Eine Verletzung des Schutzes von Patientendaten (z. B. gestohlener Rechner, falsch verschickter
Befund) ist der Aufsichtsbehörde in der Regel binnen 72 Stunden zu melden (Art. 33 DSGVO), bei
hohem Risiko auch den Betroffenen (Art. 34). Ob das Risiko bei verschlüsselten Daten entfällt,
ist im Einzelfall zu prüfen und festzuhalten.

#rows([Aufsichtsbehörde], gap(d.authority), [Zuständig in der Praxis], gap(""))

// Together, so that the signature is never alone on a page.
#block(breakable: false)[
Diese Maßnahmen werden mindestens einmal im Jahr überprüft (Art. 32 Abs. 1 lit. d DSGVO):

#table(
  columns: (3cm, 1fr, 4.5cm), stroke: 0.4pt + luma(150), inset: 6pt,
  table.header([*Datum*], [*Ergebnis, Änderungen*], [*geprüft von*]),
  ..range(3).map(_ => ([#v(0.9em)], [], [])).flatten(),
)
#signature
]
