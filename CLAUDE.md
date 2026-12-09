# Canario: context pentru Claude

Aplicație Tauri 2 pentru ascultat muzică sincronizat cu prietenii (stil Spotify Jam), plus voice chat ușor pentru gameri. Planul complet, cu deciziile și motivele lor, este în `docs/PLAN.md`; citește-l înainte de o fază nouă.

## Despre dezvoltator
- Lucrează singur, pe macOS, în IntelliJ IDEA Ultimate cu pluginul Rust.
- Nivel Rust începător-intermediar: explică pe scurt deciziile importante.
- Comunicarea se face în română.

## Arhitectură (pe scurt)
- Nucleul Rust face tot (audio, sincronizare, rețea, voce), iar webview-ul doar desenează.
- Fiecare client redă o copie locală. Serverul trimite doar `TrackId` și momente pe ceasul serverului (`at_server_ms`), după modelul Jellyfin SyncPlay: ancoră plus ping NTP.
- Serverul este autoritar: clienții trimit intenții, serverul trimite comenzi programate.
- Prin server nu se transmite niciodată audio (decizie juridică, vezi PLAN.md).

## Structură
- `src-tauri/`: carcasa Tauri (crate `canario`, lib `canario_lib`). DOAR comenzi, pluginuri și `AppState`.
- `crates/core` (`canario-core`): `TrackId` (BLAKE3), `Track`, `CoreError` (thiserror).
- `crates/protocol` (`canario-protocol`): `ClientMessage` / `ServerMessage`, serde `tag = "type"`.
- `crates/audio` (`canario-audio`): motorul audio, deocamdată `PlayerState`.
- `crates/server` (`canario-server`): binar tokio, devine server axum în Faza 2.
- `src/`: UI SvelteKit (adapter-static, SPA) în Svelte 5 cu runes și TypeScript.

## Convenții
- Comentariile din cod sunt în **română**. Identificatorii rămân în engleză.
- Crate-urile din `crates/` **nu au voie să depindă de Tauri**.
- Dependențele comune se declară în `[workspace.dependencies]` din `Cargo.toml` de la rădăcină și se folosesc cu `{ workspace = true }`.
- Fiecare fază se termină cu ceva testabil: teste unitare și/sau o demonstrație rulabilă.
- Codul trebuie să treacă `cargo fmt`, `cargo clippy -- -D warnings` și testele înainte de commit.
- În callback-ul audio în timp real nu se alocă memorie, nu se blochează și nu se folosesc lock-uri.
- Comunicarea Rust→UI: comenzi pentru request/response, `tauri::ipc::Channel` pentru fluxuri frecvente și evenimente doar pentru notificări rare.

## Comenzi utile
```bash
npm run tauri dev
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
npm run check            # svelte-check
cargo run -p canario-server
```
