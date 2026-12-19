# Contributing to Kotam

Use a stable Rust MSVC toolchain and Windows SDK. Run `cargo fmt --check`, `cargo clippy --release --all-targets -- -D warnings`, and `cargo test` before opening a pull request.

To add a provider:

1. Add a module in `src/providers/` implementing `Provider`: a stable key, local detection, minimum refresh interval and quota reading.
2. Register it in `providers::sources`. Use the `Io` interface for HTTP and processes, with bounded timeouts. Credentials belong only in memory and must never appear in errors or history.
3. Map results to `Pool` and `Window` and add localized labels in `src/i18n.rs` as needed.
4. Add synthetic fixtures in `tests/ornekler/`. Cover detection, malformed and missing data, and unknown/expired measurements. Tests must use fake I/O and must not access real accounts.

Keep visual changes consistent with `DESIGN.md`. Generate screenshots with:

```powershell
target/release/kotam.exe --panel-png docs/panel.png --ornek tests/ornekler/ornek-tam.json --dil tr
target/release/kotam.exe --panel-png docs/panel-en.png --ornek tests/ornekler/ornek-tam.json --dil en
target/release/kotam.exe --simge-png docs/icons.png --ornek tests/ornekler/ornek-tam.json
```
