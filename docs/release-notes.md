**Vorabversion in Entwicklung, noch nicht für den Einsatz in einer Praxis
freigegeben. Bitte nur mit erfundenen Testdaten verwenden.** Rechtsanwalt,
Steuerberatung und Datenschutzbeauftragte haben noch nichts geprüft, und die
Nutzung geschieht auf eigene Gefahr. Wer trotzdem eigene Daten ausprobiert:
das bisherige Programm unverändert weiterführen und openPrax nicht als einzige
Akte verwenden.

Neu in dieser Version:

- **Aktualisieren mit einem Klick:** openPrax kann einmal pro Woche nach neuen
  Versionen sehen, wenn Sie das erlauben. „Jetzt aktualisieren“ lädt die neue
  Version, prüft ihre Echtheit, sichert die Praxis und startet neu. **Diese
  Version muss noch einmal von Hand installiert werden**, die nächsten nicht
  mehr.
- **Umstieg von SoliPrax:** Die Datei „Patientendaten.xls“ aus SoliPrax wird
  erkannt, alle Patienten werden mit Geburtsdatum, Anschrift, Telefon, E-Mail
  und Warnhinweisen angelegt. Neu: Auch die Karteikarten lassen sich übernehmen,
  je Patient aus der „Patientenakte … .rps“ und der Auskunft nach DSGVO (PDF).
- **Abrechnung:** Preisliste, Leistungen, Rechnungen mit Vorschau und
  QR-Code, Zahlungen, Kontoauszug (CAMT), Mahnungen, Exporte für die
  Steuerberatung.
- **Datenschutz:** Muster für die Unterlagen der Praxis zum Ausfüllen und
  Drucken.

Dazu die Karteikarte mit Schnelleinträgen, Verlauf, Diagnosen, Anhängen,
Einwilligungen, Volltextsuche, Aufbewahrungsfristen, Datenauskunft und
verschlüsselter Datensicherung. Alles bleibt auf dem eigenen Rechner. Termine
und Rezepte fehlen noch. Alle Änderungen stehen im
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
