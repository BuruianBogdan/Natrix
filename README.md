<p align="center">
  <img src="src-tauri/icons/128x128@2x.png" width="128" alt="Natrix" />
</p>

<h1 align="center">🐍 Natrix</h1>

<p align="center">Ascultă muzică sincronizat cu prietenii, plus voice chat ușor pentru gameri.</p>

---

**Natrix** este o aplicație desktop (Windows, macOS, iar mai târziu Android și iOS) în care un grup de prieteni aude aceeași piesă în același moment. Pauza, skip-ul și seek-ul se aplică tuturor, ca la Spotify Jam. Peste muzică vine un voice chat gândit pentru gameri, care consumă foarte puține resurse.

Fiecare participant redă **propria copie locală** a piesei. Piesele se recunosc după hash-ul conținutului audio, așa că serverul trimite doar *ce* piesă se redă și *când* începe. Prin server nu trece niciodată muzică. Planul complet și motivele din spatele deciziilor sunt în [docs/PLAN.md](docs/PLAN.md).

## Ce știe acum

- Adaugi foldere cu muzică (mp3, flac, ogg, wav, m4a); scanarea rulează în fundal.
- Biblioteca e salvată în SQLite și se actualizează la fiecare pornire. Fișierele neschimbate nu mai sunt procesate.
- Poți căuta după titlu, artist sau album.
- Dublu-click pornește o piesă, iar restul listei devine coada.
- Player: play/pauză (și tasta **Space**), înainte/înapoi, seek, volum, copertă.

## Stack

| Parte | Tehnologie |
|---|---|
| Aplicație | [Tauri 2](https://v2.tauri.app) |
| Nucleu (audio, bibliotecă, sincronizare, voce, rețea) | Rust |
| Interfață | Svelte 5 + TypeScript |
| Bibliotecă locală | SQLite (`rusqlite`), tag-uri cu `lofty`, hash BLAKE3 |
| Redare | `rodio` (în Faza 4 vine un motor propriu, `symphonia` + `cpal`) |

## Structură

```
.
├── Cargo.toml            # workspace Cargo: dependențe comune, profil release
├── src/                  # interfața Svelte
│   ├── lib/              #   componente, starea player-ului, apeluri către Rust
│   └── routes/           #   pagina principală și tema
├── src-tauri/            # carcasa Tauri: comenzi, pluginuri, permisiuni, iconițe
├── crates/
│   ├── core/             # tipuri comune: TrackId, Track, erori
│   ├── library/          # biblioteca locală: scanare, tag-uri, hash, SQLite
│   ├── audio/            # motorul audio: actor pe fir propriu, coadă de redare
│   ├── protocol/         # mesajele client ↔ server
│   └── server/           # serverul de sincronizare (din Faza 2)
├── docs/PLAN.md          # planul complet
└── .github/workflows/    # CI
```

Crate-urile din `crates/` nu depind de Tauri, așa că se testează direct cu `cargo test`, fără interfață.

## Cerințe

- Rust stabil, instalat cu [rustup](https://rustup.rs) (include `clippy` și `rustfmt`)
- Node.js 22+ și npm
- macOS: Xcode Command Line Tools (`xcode-select --install`)
- Windows: Microsoft C++ Build Tools și WebView2

## Pornire

```bash
npm install          # dependențele interfeței
npm run tauri dev    # pornește aplicația în mod dezvoltare
```

## Comenzi utile

```bash
cargo test --workspace                                   # toate testele Rust
cargo clippy --workspace --all-targets -- -D warnings    # lint
cargo fmt --all                                          # formatare
npm run check                                            # verificare Svelte + TypeScript
cargo run -p natrix-audio --example play -- a.mp3 b.flac # motorul audio, fără interfață
cargo run -p natrix-server                               # serverul (schelet)
npm run tauri build                                      # build de release
```

## Roadmap

- [x] **Faza 0 – Fundație:** workspace Cargo, Tauri 2 + Svelte, CI
- [x] **Faza 1 – Player local:** bibliotecă (scanare, tag-uri, hash, SQLite), motor audio, interfață bibliotecă + player
- [ ] **Faza 2 – Server + camere:** axum, actor per cameră, cod de invitație, WebSocket, coadă comună
- [ ] **Faza 3 – Sincronizare MVP:** ping NTP, ancoră de timp, intrare târzie în cameră; 2 PC-uri sub 100 ms
- [ ] **Faza 4 – Motor audio propriu:** symphonia + cpal, compensarea latenței, ajustare de rată, gapless; sub 50 ms
- [ ] **Faza 5 – Voce v1:** Opus, releu quinn, push-to-talk, detecție de voce, jitter buffer, ducking
- [ ] **Faza 6 – Gamer + polish:** tray, scurtături globale, overlay, suprimare zgomot, deploy, beta
- [ ] **Faza 7 – Distribuție:** semnare, updater, raportare erori opt-in, GDPR
- [ ] **Faza 8 – Mobil:** pluginuri Kotlin/Swift, redare în fundal, captură nativă
- [ ] **Faza 9 – Scalare:** OAuth, Postgres, mai multe noduri, surse licențiate, rotație DJ

## Licență

[MIT](LICENSE) © Bogdan Buruian
