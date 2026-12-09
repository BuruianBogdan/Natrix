# 🐍 Canario

Aplicație cross-platform (Windows, macOS, apoi Android/iOS) pentru **ascultat muzică sincronizat cu prietenii**, în stilul Spotify Jam: toată lumea aude aceeași piesă în același timp, iar skip-ul și pauza se aplică tuturor. Are și un **voice chat ultra-ușor pentru gameri**.

Fiecare redă **propria copie locală** a piesei, identificată prin hash-ul conținutului. Serverul trimite doar ID-ul piesei și momentul pornirii, deci prin el nu trece niciodată audio. Detaliile sunt în [docs/PLAN.md](docs/PLAN.md).

## Stack

- **Tauri 2**: carcasa aplicației desktop/mobil
- **Rust**: nucleul (audio, sincronizare, voce, rețea)
- **Svelte 5 + TypeScript**: interfața

## Structură

```
Canario/
├── Cargo.toml          # workspace Cargo (dependențe comune, profil release)
├── src/                # UI Svelte + TypeScript
├── src-tauri/          # carcasa Tauri (comenzi, pluginuri), cât mai subțire
├── crates/
│   ├── core/           # tipuri comune: TrackId (hash BLAKE3), Track, erori
│   ├── protocol/       # mesaje client <-> server (serde, tag "type")
│   ├── audio/          # motorul audio (deocamdată PlayerState)
│   └── server/         # serverul de sincronizare (Faza 2)
├── docs/PLAN.md        # planul complet
└── .github/workflows/  # CI
```

Crate-urile din `crates/` **nu depind de Tauri**, așa că se testează direct cu `cargo test`.

## Cerințe

- Rust stabil (prin [rustup](https://rustup.rs)), cu `clippy` și `rustfmt`
- Node.js 22+ și npm
- macOS: Xcode Command Line Tools (`xcode-select --install`)
- Windows: Microsoft C++ Build Tools + WebView2

## Comenzi

```bash
npm install                                     # dependențe frontend
npm run tauri dev                               # pornește aplicația în mod dev
cargo test --workspace                          # toate testele Rust
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all                                 # formatare
cargo run -p canario-server                     # serverul (schelet)
npm run tauri build                             # build de release
```

## Roadmap

- [x] **Faza 0 – Fundație:** workspace Cargo, Tauri 2 + Svelte, CI
- [ ] **Faza 1 – Bibliotecă:** scanare foldere, SQLite + lofty, hash BLAKE3, UI bibliotecă
- [ ] **Faza 2 – Server + camere:** axum, actor per cameră, cod invitație, WebSocket, coadă comună
- [ ] **Faza 3 – Sincronizare MVP:** ping NTP, ancoră, `When`, late join; 2 PC-uri sub 100 ms
- [ ] **Faza 4 – Motor propriu:** symphonia + cpal, compensare latență, ajustare rată, gapless; sub 50 ms
- [ ] **Faza 5 – Voce v1:** Opus + releu quinn, PTT, VAD, jitter buffer, ducking
- [ ] **Faza 6 – Gamer + polish:** tray, hotkey-uri, overlay, suprimare zgomot, deploy, beta
- [ ] **Faza 7 – Distribuție:** semnare, updater, Sentry opt-in, GDPR
- [ ] **Faza 8 – Mobil:** pluginuri Kotlin/Swift, redare în fundal, captură nativă
- [ ] **Faza 9 – Scalare:** OAuth, Postgres, sharding, YouTube embed/Jamendo, rotație DJ

> Redarea în Rust (cu rodio) a unui fișier local a fost mutată în Faza 1, odată cu biblioteca.

## Licență

[MIT](LICENSE) © Bogdan Buruian
