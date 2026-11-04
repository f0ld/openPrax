# Änderungsprotokoll

Alle nennenswerten Änderungen für Anwenderinnen und Anwender. Format nach
[Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionen nach SemVer.

## [Unveröffentlicht]

### Neu
- Programmfenster: Einrichtungsassistent mit Notfallschlüssel (muss zur Bestätigung
  abgetippt werden), Anmeldung, Startseite mit Datensicherung und
  Wiederherstellungstest, Einstellungen (helles/dunkles Design, Schriftgröße
  100–200 %, Sperrzeit). Automatische Sperre bei Inaktivität und mit Strg+L.
- Verschlüsselte Praxisdatenbank (SQLCipher) mit Benutzerkonten und Rollen
  (Inhaber, Therapeut, Empfang, Abrechnung).
- Notfallschlüssel zum Entsperren, falls alle Passwörter verloren sind.
- Fälschungssicheres Änderungsprotokoll (Hash-Kette) mit Prüfbefehl.
- Verschlüsselte Ablage für Anhänge; gleiche Dateien werden nur einmal gespeichert.
- Verschlüsselte Sicherungen auf Ordner, USB-Stick oder Netzlaufwerk, mit Prüfung
  nach dem Schreiben und automatischem Aufräumen (7 tägliche, 4 wöchentliche,
  12 monatliche Sicherungen).
- Wiederherstellung auf einem neuen Rechner mit Passwort oder Notfallschlüssel,
  und „Wiederherstellung testen“ ohne Risiko für die laufenden Daten.
- Verwaltungsprogramm `openprax-cli`: Praxis anlegen, prüfen, sichern,
  wiederherstellen, Wiederherstellung testen, Schema-Migration.
