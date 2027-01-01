**Vorabversion in Entwicklung, noch nicht für den Einsatz in einer Praxis
freigegeben. Bitte nur mit erfundenen Testdaten verwenden.** Rechtsanwalt,
Steuerberatung und Datenschutzbeauftragte haben noch nichts geprüft, und die
Nutzung geschieht auf eigene Gefahr. Wer trotzdem eigene Daten ausprobiert:
das bisherige Programm unverändert weiterführen und openPrax nicht als einzige
Akte verwenden.

Neu in dieser Version:

- **Buchhaltung als Vorschau:** Belege ablegen, Ausgaben und andere Einnahmen
  buchen, auch aus dem Kontoauszug oder einer E-Rechnung, Anlagen mit
  Abschreibung führen und am Jahresende eine Ausfüllhilfe für die Anlage EÜR
  drucken. **Noch keine Steuerberatung hat das geprüft. Bitte übernehmen Sie
  keine Zahl daraus in eine Steuererklärung.** openPrax sendet nichts an das
  Finanzamt. Zu sehen für Inhaber und Abrechnung. Die Anlage EÜR für 2027 gibt
  es noch nicht, deshalb stehen für dieses Jahr nur Kennzahlen da.
- **Auswertung:** Einnahmen und Rechnungen je Monat neben dem Vorjahr, offene
  Posten und Zahlungsdauer; für Inhaber auch Leistungen, Kostenträger, neue
  Patienten und Ausgaben. Als PDF oder CSV speichern oder drucken.
- **„Preise aus“ je Patient gemerkt:** Beim Erfassen steht wieder das
  Verzeichnis, mit dem Sie bei diesem Patienten zuletzt Leistungen gespeichert
  haben.
- **„Inaktiv“:** Wer einen kommenden Termin hat, gilt jetzt als aktiv.
- **Produktliste einlesen:** Ein zu hoher Preis wird mit seiner Zeile genannt
  und hält die übrigen Zeilen nicht mehr auf.

Nach dem Aktualisieren lässt sich die Praxis mit älteren Versionen nicht mehr
öffnen. openPrax sichert sie vorher.

Seit den vorigen Versionen dabei:

- **Mehrere Gebührenverzeichnisse:** Unter „Rechnungen“, „Preisliste“ lassen
  sich mehrere Listen einlesen und benennen, zum Beispiel eine je Versicherung
  und eine mit eigenen Ziffern. Beim Erfassen einer Leistung wählen Sie unter
  „Preise aus“, welche gilt.
- **Status der Patienten:** „Aktiv“, „Inaktiv“ (ein Jahr lang kein Eintrag und
  keine Leistung, und kein kommender Termin; das rechnet openPrax selbst aus)
  und „Verstorben“ (setzen nur Sie). Die Patientenliste lässt sich danach
  filtern und auch alphabetisch ordnen; der Status steht auch in der Suche.
- **Kalender auf dem Handy:** openPrax trägt die Termine auf Wunsch in einen
  Kalender bei Ihrem Anbieter ein (iCloud, Nextcloud, GMX, WEB.DE, mailbox.org,
  Posteo und andere mit CalDAV). Ohne Ihre ausdrückliche Wahl nur Zeiten und
  „Belegt“, keine Namen. Nur in eine Richtung: Änderungen am Handy kommen nicht
  zurück. Mit Google und Microsoft geht es nicht. Bisher nur mit einem
  nachgebauten Server geprüft: Bitte berichten Sie, ob es bei Ihrem Anbieter
  klappt.
- **Neue Arten von Einträgen:** „Spontanbericht“ und „Überlegungen“. Alle
  Arten, auch „Medikation“, stehen in einer Liste über dem neuen Eintrag.
- **Behandlungsvertrag** als eigener Punkt unter „Einwilligungen“, mit dem Tag
  der Unterschrift.
- **Später nachtragen:** Über dem neuen Eintrag steht der „Behandlungstag“.
  Er ist heute, bis Sie „Gestern“ drücken oder einen beliebigen früheren Tag
  eingeben, zum Beispiel „Freitag“, „23.12.“ oder „23.12. 14:30“. Einträge,
  Diagnosen und Leistungen bekommen diesen Tag, die Leistungen auch auf der
  Rechnung. Am Eintrag bleibt sichtbar, wann er geschrieben wurde.
- **Art des Eintrags ausschreiben:** „Befund: …“ geht jetzt wie „B: …“, für
  alle Arten.
- **Fenster maximiert:** openPrax öffnet sich über den ganzen Bildschirm. Das
  lässt sich in den Einstellungen unter „Darstellung“ abschalten.
- **Kalender:** Tag, Woche, Monat und Liste für jede behandelnde Person und
  jeden Raum, Termine mit einer Zeile eintragen („fr 9:30 müller
  folgetermin“), Serien, freie Zeiten suchen, Tagesliste und Terminzettel
  drucken, Kalenderdatei für das Handy. „Erledigt“ führt zur Karteikarte und
  schlägt die Leistungen vor. Vergangene Termine löscht openPrax nach einer
  Frist, die Sie einstellen.
- **Rezepte und Produkte:** Privatrezepte und Empfehlungen drucken, eigene
  Produktliste, angewendete Mittel mit Charge, auf Wunsch Verkauf. openPrax
  prüft keine Dosierung und keine Wechselwirkungen.
- **Patienteninformation neu freigeben:** Sie beschreibt jetzt auch Termine,
  Rezepte und Produkte und ist deshalb wieder ein Entwurf, auch wenn Sie sie
  schon freigegeben hatten.
- **Zuverlässiger gesperrt vor dem Ruhezustand (Linux):** Verlor openPrax die
  Verbindung zum Systemdienst, der den Ruhezustand ankündigt, sperrte es sich
  bis zum nächsten Start erst nach dem Aufwachen. Jetzt baut es die Verbindung
  von selbst wieder auf. Ein anderes Programm auf demselben Rechner konnte das
  auslösen (Sicherheitslücke RUSTSEC-2026-0724 in der Bibliothek zbus, jetzt
  geschlossen).
- **Karteikarten aus SoliPrax:** openPrax ergänzt Patienten um ihre Einträge
  aus SoliPrax, einzeln oder für einen ganzen Ordner. Je Patient gehören zwei
  Dateien dazu: die „Patientenakte … .rps“ und die Auskunft nach DSGVO (PDF).
  Vor dem Speichern ist zu sehen, zu wem eine Datei gehört und was neu ist;
  nichts kommt doppelt, nichts wird überschrieben. Eine Anleitung steht auf der
  Importseite. Bisher kennen wir diese Dateien nur aus einer Installation: Bitte
  einige Karteikarten vergleichen und SoliPrax weiter lesbar halten.
- **Aktualisieren mit einem Klick:** openPrax sieht einmal pro Woche nach neuen
  Versionen, wenn Sie das erlauben. „Jetzt aktualisieren“ lädt die neue
  Version, prüft ihre Echtheit, sichert die Praxis und startet neu. Wer noch
  0.1.0-alpha.2 oder älter hat, installiert diese Version einmal von Hand.
- **Umstieg von SoliPrax:** Die Datei „Patientendaten.xls“ aus SoliPrax wird
  erkannt, alle Patienten werden mit Geburtsdatum, Anschrift, Telefon, E-Mail
  und Warnhinweisen angelegt.
- **Abrechnung:** Preisliste, Leistungen, Rechnungen mit Vorschau und
  QR-Code, Zahlungen, Kontoauszug (CAMT), Mahnungen, Exporte für die
  Steuerberatung.
- **Datenschutz:** Muster für die Unterlagen der Praxis zum Ausfüllen und
  Drucken.

Dazu die Karteikarte mit Schnelleinträgen, Verlauf, Diagnosen, Anhängen,
Einwilligungen, Volltextsuche, Aufbewahrungsfristen, Datenauskunft und
verschlüsselter Datensicherung. Alles bleibt auf dem eigenen Rechner.
Alle Änderungen stehen im
[Änderungsprotokoll](https://github.com/f0ld/openPrax/blob/main/CHANGELOG.md).

| Datei | System |
| --- | --- |
| `…-windows-x86_64.msi` | Windows 10/11, 64 Bit |
| `…-windows-aarch64.msi` | Windows 11 auf ARM |
| `…-macos-universal.dmg` | macOS 13 oder neuer, Apple-Chip und Intel |
| `openprax_…_amd64.deb`, `…_arm64.deb` | Debian, Ubuntu, Linux Mint |
| `…-linux-….AppImage` | Linux ab glibc 2.35 (z. B. Ubuntu 22.04, Fedora 36): ausführbar machen und starten |
| `…-linux-x86_64.flatpak` | Linux x86_64 mit Flatpak |
| `…-windows-….zip`, `…-linux-….tar.gz` | ohne Installation |

Die Programme sind nicht signiert: Wie man sie trotzdem startet, steht im
[Schnellstart](https://github.com/f0ld/openPrax/blob/main/docs/schnellstart.md).
[Bekannte Einschränkungen](https://github.com/f0ld/openPrax/blob/main/docs/bekannte-probleme.md).
Prüfsummen: `SHA256SUMS.txt`. Verwendete Bibliotheken (Stückliste im Format
CycloneDX): `…-sbom.cdx.json`.
