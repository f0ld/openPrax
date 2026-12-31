# openPrax

Freie Praxisverwaltung für Heilpraktiker — lokal, verschlüsselt, quelloffen (GPL-3.0-or-later).

> [!WARNING]
> **In Entwicklung – noch nicht für den Einsatz in einer Praxis.**
>
> - Bitte **keine echten Patientendaten** eingeben, nur erfundene Testdaten.
> - Funktionen fehlen noch oder ändern sich. Daten aus einer Entwicklungsversion
>   lassen sich später vielleicht nicht übernehmen.
> - Rechtsanwalt, Steuerberatung und Datenschutzbeauftragte haben **noch nichts
>   geprüft**. Rechnungen, Exporte und Muster beruhen auf eigener Recherche und
>   ersetzen keine Beratung. Was wir annehmen, steht in
>   [`docs/assumptions.md`](docs/assumptions.md) und
>   [`docs/legal-review.md`](docs/legal-review.md).
> - Die Dateien zum Herunterladen sind Vorabversionen ohne Signatur, und die
>   Nutzung geschieht auf eigene Gefahr.
>
> **Work in progress – not ready for use in a practice.** Do not enter real
> patient data. Features are missing or will change, and data from development
> builds may not carry over. No lawyer, tax adviser or data protection officer
> has reviewed anything yet. The downloads are unsigned pre-releases, and there
> is no warranty.

## Zweckbestimmung (intended purpose)

openPrax dient ausschließlich der **Verwaltung, Dokumentation und Abrechnung** in
Heilpraktikerpraxen. Die Software berechnet oder schlägt keine Diagnosen, Dosierungen,
Wechselwirkungen oder Therapien vor und ist kein Medizinprodukt im Sinne der
Verordnung (EU) 2017/745 (REQ-MDR-1, REQ-MDR-2).

openPrax is free practice-management software for German Heilpraktiker. It is
intended for administration, documentation and billing only. It does not compute
or suggest diagnoses, doses, interactions or therapies and is not a medical device
under EU MDR 2017/745.

## Principles

1. **Local-first and private by default.** All data stays in one encrypted file on the practice computer. No cloud, no telemetry. Appointments leave it only if you connect a calendar on your phone.
2. **Compliance built in.** Retention, tamper-evident history and GoBD numbering are enforced by the data layer.
3. **Fast and keyboard-driven.**
4. **German first.** UI and documents are German; code and issues are English.
5. **Your data is yours.** Open formats, full export, documented schema.

The full specification and roadmap is in
[`openPrax — Technical Specification & Development Roadmap.md`](openPrax%20—%20Technical%20Specification%20&%20Development%20Roadmap.md).

## Download

Unsigned test versions are on the [releases page](https://github.com/f0ld/openPrax/releases):
`.msi` for Windows, `.dmg` for macOS, `.deb`, AppImage and Flatpak for Linux (x86_64 and
ARM64). The German quick-start guide is
[`docs/schnellstart.md`](docs/schnellstart.md), the known issues are in
[`docs/bekannte-probleme.md`](docs/bekannte-probleme.md). Test data only.

A release is made by pushing a tag `v<version>`: the `Release` workflow tests
and builds all platforms with the scripts in `packaging/`, attaches a bill of
materials and creates a draft release for review.

## Building

Requires Rust 1.92 or newer and a C compiler. Development builds link the system
OpenSSL (`libcrypto`) for SQLCipher; on Fedora install `openssl-devel`, on Debian/Ubuntu
`libssl-dev`. Release builds can compile OpenSSL from source instead:
`cargo build --release --features openprax-store/vendored-openssl` (needs Perl with
`FindBin` and `IPC::Cmd`).

```sh
cargo test --workspace
cargo run -p openprax-ui            # the desktop app (binary: openprax)
cargo run -p openprax-cli -- --help
```

To try the app without touching your real settings, point it at a throwaway
config: `OPENPRAX_CONFIG=/tmp/op/config.json cargo run -p openprax-ui`. The
`demo` feature walks through every screen and saves PNG snapshots:
`OPENPRAX_CONFIG=/tmp/op/config.json OPENPRAX_DEMO_DIR=/tmp/op cargo run -p openprax-ui --features demo`.
`cargo xtask screenshots` runs it at 100, 150 and 200 % font size.

### Try the admin CLI

```sh
export OPENPRAX_DIR=/tmp/praxis-demo
cargo run -p openprax-cli -- init --praxis "Naturheilpraxis Demo" --inhaber "Erika Mustermann" --login erika
cargo run -p openprax-cli -- verify --login erika
cargo run -p openprax-cli -- user-add --login erika --neu tom --name "Tom Beispiel" --rolle Therapeut
cargo run -p openprax-cli -- backup --login erika --ziel /media/usb/praxis-sicherung
cargo run -p openprax-cli -- restore-test --login erika
cargo run -p openprax-cli -- restore /media/usb/praxis-sicherung/openprax-…Z.opbak --nach /tmp/praxis-neu --login erika
```

## Workspace

| Crate | Responsibility |
| --- | --- |
| `openprax-domain` | Entities, value objects, retention and permission rules. No I/O. |
| `openprax-crypto` | Master key, Argon2id key wrapping, recovery key, blob sealing |
| `openprax-store` | SQLCipher database, migrations, audit hash chain, key slots |
| `openprax-docs` | PDF rendering with Typst: Karteikarte, Notfallschlüssel |
| `openprax-catalogs` | ICD-10-GM import (ClaML, BfArM TXT, CSV); GebüH in Phase 4 |
| `openprax-app` | Use cases, session, permissions |
| `openprax-ui` | Desktop UI (Slint, ADR-001) |
| `openprax-cli` | Admin CLI: init, verify, backup, migrate |
| `xtask` | Build and developer tooling |

The patient export (Art. 15/20 DSGVO) is a ZIP with `patient.json`; its
format is published as JSON Schema in
[`schema/patient-export-v4.json`](schema/patient-export-v4.json) so other
software can read it.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). Security issues: [SECURITY.md](SECURITY.md).

## Licence

GPL-3.0-or-later. See [LICENSE](LICENSE). openPrax comes with no warranty.
openPrax is independent and not affiliated with any other practice-software vendor.
