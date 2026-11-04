# GUI spikes (ADR-001)

Throwaway code that builds the same two screens — patient search over 20,000
patients and a 2,000-entry timeline — in Slint (P0-05) and Tauri 2 + Svelte
(P0-06). Not part of the product workspace. Results: `docs/adr/0001-gui-framework.md`.

```sh
cargo xtask fake-data                    # writes dev-data/
cd spikes/slint && cargo run --release -- ../../dev-data --bench
cd spikes/tauri && npm install && npm run build
cd src-tauri && cargo run --release -- ../../../dev-data --bench
```

`--bench` types „müller anna“ and deletes it again with real key events (Slint)
or input events (Tauri), then scrolls the timeline to the end, prints the
measurements and exits.
