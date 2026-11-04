# Änderungsprotokoll

Alle nennenswerten Änderungen für Anwenderinnen und Anwender. Format nach
[Keep a Changelog](https://keepachangelog.com/de/1.1.0/), Versionen nach SemVer.

## [Unveröffentlicht]

### Neu
- Verschlüsselte Praxisdatenbank (SQLCipher) mit Benutzerkonten und Rollen
  (Inhaber, Therapeut, Empfang, Abrechnung).
- Notfallschlüssel zum Entsperren, falls alle Passwörter verloren sind.
- Fälschungssicheres Änderungsprotokoll (Hash-Kette) mit Prüfbefehl.
- Verwaltungsprogramm `openprax-cli`: Praxis anlegen, prüfen, sichern, Schema-Migration.
