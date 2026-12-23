**Vorabversion – bitte nur mit erfundenen Testdaten verwenden.**

Erste lauffähige Version der Karteikarte: Patientenverwaltung, Karteikarte
mit Schnelleinträgen, Korrekturen mit Verlauf, Diagnosen mit ICD-10-GM,
Anhänge, Einwilligungen, Volltextsuche, Aufbewahrungsfristen, Sperrung und
Löschung, Zugriffsprotokoll, Datenauskunft nach Art. 15 DSGVO, PDF-Druck,
CSV-Import und verschlüsselte Datensicherung. Alles lokal und verschlüsselt.

| Datei | System |
| --- | --- |
| `…-windows-x86_64.msi` | Windows 10/11, 64 Bit |
| `…-windows-aarch64.msi` | Windows 11 auf ARM |
| `…-macos-universal.dmg` | macOS 13 oder neuer, Apple-Chip und Intel |
| `openprax_…_amd64.deb`, `…_arm64.deb` | Debian, Ubuntu, Linux Mint |
| `…-linux-….AppImage` | Linux, glibc 2.35 oder neuer |
| `…-linux-x86_64.flatpak` | Linux x86_64 mit Flatpak |
| `…-windows-….zip`, `…-linux-….tar.gz` | ohne Installation |

Die Programme sind nicht signiert: Wie man sie trotzdem startet, steht im
[Schnellstart](https://github.com/f0ld/openPrax/blob/main/docs/schnellstart.md).
[Bekannte Einschränkungen](https://github.com/f0ld/openPrax/blob/main/docs/bekannte-probleme.md).
Prüfsummen: `SHA256SUMS.txt`. Verwendete Bibliotheken (Stückliste im Format
CycloneDX): `…-sbom.cdx.json`.
