# Natrix: context pentru asistent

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
- `src-tauri/`: carcasa Tauri (crate `natrix`, lib `natrix_lib`). DOAR comenzi, pluginuri și `AppState`.
- `crates/core` (`natrix-core`): `TrackId` (BLAKE3), `Track`, `CoreError` (thiserror).
- `crates/protocol` (`natrix-protocol`): `ClientMessage` / `ServerMessage`, serde `tag = "type"`.
- `crates/library` (`natrix-library`): `Library` peste SQLite (rusqlite, WAL): tabelele `folders` și `tracks`. Scanare recursivă, tag-uri cu lofty, `TrackId` = BLAKE3 pe audio DECODAT (rodio doar ca decodor). Re-scanarea sare fișierele cu aceeași dimensiune + mtime. Fiecare fir își deschide propria `Library`.
- `crates/audio` (`natrix-audio`): actor pe firul `natrix-audio`. Primește `Command` (Play, PlayQueue, Pause, Resume, Stop, Seek, SetVolume, Next, Previous, Shutdown) printr-un mpsc și trimite `AudioEvent` (StateChanged, Position la 4 Hz, TrackEnded, Error). Sunetul e ascuns în trăsătura `Output`: `RodioOutput` în aplicație, un fals în teste (fără placă de sunet). `RodioOutput` creează un `Player` rodio nou per piesă (altfel `get_pos()` rămâne pe piesa veche).
- `crates/server` (`natrix-server`): binar tokio, devine server axum în Faza 2.
- `src-tauri/src/commands.rs`: comenzile `add_folder`, `get_library`, `search_library`, `get_cover`, `subscribe_player`, `play_track`, `pause`, `resume`, `stop`, `seek`, `set_volume`, `next`, `previous`. Scanarea rulează pe firul `natrix-scan` și anunță prin evenimentele `library://scan-progress` și `library://updated`. Evenimentele player-ului merg prin `Channel`.
- `src/`: UI SvelteKit (adapter-static, SPA) în Svelte 5 cu runes și TypeScript. `src/lib/api.ts` are tipurile, oglindă a celor din Rust. `player.svelte.ts` e starea reactivă a player-ului (interpolează poziția între tick-uri). Componente: `LibraryView`, `PlayerBar`, `SnakeProgress`, `Logo`.
- Tema vizuală e „șarpe de apă” (Natrix natrix): verde-măsliniu cu accent galben, culorile ca variabile CSS în `src/routes/+page.svelte`. Fără biblioteci UI.

## Convenții
- Comentariile din cod sunt în **română**. Identificatorii rămân în engleză.
- Crate-urile din `crates/` **nu au voie să depindă de Tauri**.
- Dependențele comune se declară în `[workspace.dependencies]` din `Cargo.toml` de la rădăcină și se folosesc cu `{ workspace = true }`.
- Fiecare fază se termină cu ceva testabil: teste unitare și/sau o demonstrație rulabilă.
- Codul trebuie să treacă `cargo fmt`, `cargo clippy -- -D warnings` și testele înainte de commit.
- În callback-ul audio în timp real nu se alocă memorie, nu se blochează și nu se folosesc lock-uri.
- Comunicarea Rust→UI: comenzi pentru request/response, `tauri::ipc::Channel` pentru fluxuri frecvente și evenimente doar pentru notificări rare.
- **Fără nicio atribuire Claude/AI** în commit-uri, mesaje de commit, PR-uri, cod sau documentație.
- Lucrul pe fază se face pe un branch `faza-N-...`, cu commit-uri mici și PR către `main`.

## Comenzi utile
```bash
npm run tauri dev
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
npm run check            # svelte-check
cargo run -p natrix-server
cargo run -p natrix-audio --example play -- a.mp3 b.flac   # motorul audio fără UI
```

Atenție: `npm run tauri dev` are nevoie de `cargo` în PATH (`source "$HOME/.cargo/env"`).
