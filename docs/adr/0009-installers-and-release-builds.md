# ADR-009: Installers and release builds

- Status: Accepted
- Date: 2026-12-23
- Tickets: P3-13, P3-14, P3-15, P3-17, P3-18

## Context

The alpha shipped plain archives. Practices need an installer per system, for
x86_64 and ARM64, and a way to check what they get. The alpha for Windows also
needed `VCRUNTIME140.dll`, which a fresh Windows does not have, and would not
have started there.

## Decision

- **One script per system** under `packaging/`, called by the Release workflow
  and usable by hand. The workflow only provides the machines.
- **Windows: MSI with WiX 3.14.1, called directly** instead of through
  `cargo-wix` as first planned. It is two commands, and one tool less has a
  part in the release. The script downloads WiX and checks its hash, because the ARM
  runner has none. WiX 4 and later ask for a maintenance fee from users who
  earn money with it; not needed here.
- The MSI installs for all users into "Program Files". It never touches
  practice data. Windows Installer ignores everything after x.y.z in a
  version, so the same x.y.z may replace itself; otherwise alpha.2 could not
  replace alpha.1. The price: it cannot tell a later from an earlier alpha.
- **The C runtime is linked in** (`crt-static` in `.cargo/config.toml`). The
  packaging script fails if a program still asks for `VCRUNTIME140.dll`.
- **macOS: one .dmg** for both architectures, with an ad-hoc signature over the
  bundle. That is no proof of origin (P3-16), but without it macOS may call the
  download damaged instead of offering to open it. `openprax-cli` lies inside
  the app.
- **ARM64 is built on ARM runners**, not cross-compiled, so the tests run on
  the real thing. The Flatpak stays x86_64 only until someone asks.
- **Bill of materials** in CycloneDX 1.5, one per program, for all platforms
  together. OpenSSL and SQLCipher are added by hand: they are C code inside
  Rust crates, and a scanner would otherwise miss an advisory.
- **Reproducible on Linux:** the Release workflow builds the programs again
  on a fresh machine and compares. Same commit, same path, same Ubuntu
  release. Windows and macOS are not checked.
- **Dependabot** proposes updates weekly and merges nothing. It is part of
  GitHub; Renovate would have needed write access for another app (decided on
  2026-12-27). New versions wait
  seven days, security fixes do not.

## Consequences

- The release tests run on five machines; a run by hand can build one system
  and leaves out the tests, which CI has already run in debug mode.
- Until P3-16 every system still warns before the first start.
- The packages of a branch carry the branch name, those of a tag the tag.
