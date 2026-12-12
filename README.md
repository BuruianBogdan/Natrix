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
- Camere: creezi o cameră și primești un cod de 6 caractere (ușor de dictat), iar prietenii intră cu el și vă vedeți în listă. Host-ul are coroniță. Dacă pleacă, rolul trece la următorul membru.
- Conexiunea se reface singură după o cădere de rețea și te readuce în cameră. Ai 60 de secunde până să fii scos. Indicatorul verde/galben/roșu arată și ping-ul.
- **Ascultare sincronizată:** camera are o coadă comună. Adaugi piese din Bibliotecă cu dublu-click sau cu ＋, le reordonezi prin drag și le ștergi. Play, pauza, seek-ul și skip-ul se aplică tuturor în același moment.
- Fiecare ascultă **propria copie** a piesei. Aplicația o caută în biblioteca ta după hash, apoi după titlu + artist + durată. Dacă nu o ai, vezi „Lipsește la tine” și ai liniște până la următoarea. Nu se transferă niciun fișier.
- Host-ul poate activa „Doar eu controlez redarea”. Ceilalți pot doar să adauge în coadă.
- **Corecția de drift:** la fiecare ~500 ms, playerul își compară poziția cu cea a camerei. Sub 30 ms nu face nimic. Între 30 și 500 ms ajustează ușor viteza (implicit maxim ±2%). Peste 500 ms face seek.
- **Setări audio:** alegerea plăcii de sunet, plus un offset de latență per dispozitiv (pentru căștile Bluetooth care își raportează greșit întârzierea), cu un asistent de calibrare pe bază de metronom. Latența raportată de sistem se compensează automat.
- **Motor audio propriu:** poziția vine din contorul de eșantioane redate de placa de sunet. Piesele din coada locală se leagă fără pauză (gapless). Pauza, play-ul și seek-ul se fac cu rampă de volum, fără pocnituri.
- **Ecran de Debug** (Ctrl/Cmd+Shift+D): offset-ul ceasului, RTT, poziția așteptată și cea reală, drift-ul, corecția activă și versiunea stării.

## Stack

| Parte | Tehnologie |
|---|---|
| Aplicație | [Tauri 2](https://v2.tauri.app) |
| Nucleu (audio, bibliotecă, sincronizare, voce, rețea) | Rust |
| Interfață | Svelte 5 + TypeScript |
| Bibliotecă locală | SQLite (`rusqlite`), tag-uri cu `lofty`, hash BLAKE3 |
| Decodare | `symphonia` (mp3, flac, ogg/vorbis, wav, m4a/aac/alac) |
| Redare | motor propriu: `rubato` (resampling + viteză variabilă), `rtrb` (ring buffer lock-free), `cpal` (ieșire) |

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
│   ├── decode/           # decodarea fișierelor audio (symphonia)
│   ├── audio/            # motorul audio: actor + motor propriu (rubato, rtrb, cpal)
│   ├── protocol/         # mesajele client ↔ server
│   ├── sync/             # sincronizare: offset de ceas (NTP), ancora de redare
│   ├── jam/              # redarea comună pe un calculator: cameră -> motor audio
│   ├── net/              # clientul de rețea: WebSocket, reconectare, ceas
│   └── server/           # serverul: camere, coduri de invitație, SQLite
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

## Serverul

Aplicația se conectează implicit la `ws://localhost:8080/ws`. Pornești serverul local așa:

```bash
cargo run -p natrix-server
```

Se configurează prin variabile de mediu:

| Variabilă | Implicit | Ce face |
|---|---|---|
| `NATRIX_HOST` | `0.0.0.0` | adresa pe care ascultă |
| `NATRIX_PORT` | `8080` | portul |
| `NATRIX_DATABASE` | `natrix-server.db` | fișierul SQLite (dispozitive și istoricul camerelor) |
| `NATRIX_RECONNECT_GRACE_SECS` | `60` | cât așteaptă un membru deconectat |
| `NATRIX_EMPTY_ROOM_TTL_SECS` | `300` | după cât se șterge o cameră goală |
| `NATRIX_SCHEDULE_LEAD_MS` | `300` | cu cât în viitor se programează Play/Pauză/Seek |
| `NATRIX_READY_TIMEOUT_MS` | `5000` | cât se așteaptă ca membrii să încarce o piesă nouă |
| `RUST_LOG` | `info` | nivelul de logare |

`GET /health` întoarce starea serverului și numărul de camere deschise.

Cu Docker:

```bash
docker build -f crates/server/Dockerfile -t natrix-server .
docker run -p 8080:8080 -v natrix-data:/data natrix-server
```

### Două instanțe pe același calculator

Fiecare instanță are nevoie de un folder de date separat (bibliotecă, nume, identitate), dat prin `NATRIX_DATA_DIR`:

```bash
cargo run -p natrix-server                                     # terminal 1: serverul
npm run tauri dev                                              # terminal 2: prima fereastră
NATRIX_DATA_DIR=/tmp/natrix-prieten ./target/debug/Natrix      # terminal 3: a doua fereastră
```

A doua fereastră folosește interfața servită de `npm run tauri dev`, deci pornește după prima. Un „prieten” se poate simula și direct din terminal:

```bash
cargo run -p natrix-net --example cli -- Bob            # creează o cameră
cargo run -p natrix-net --example cli -- Bob K7MPQ2     # intră în camera K7MPQ2
```

Altă adresă de server: `NATRIX_SERVER_URL=ws://192.168.1.10:8080/ws`.

## Comenzi utile

```bash
cargo test --workspace                                   # toate testele Rust
cargo clippy --workspace --all-targets -- -D warnings    # lint
cargo fmt --all                                          # formatare
npm run check                                            # verificare Svelte + TypeScript
cargo run -p natrix-audio --example play -- a.mp3 b.flac # motorul audio, fără interfață
cargo test -p natrix-sync --test precision -- --nocapture   # simularea de precizie cu 3 clienți
npm run tauri build                                      # build de release
```

## Roadmap

- [x] **Faza 0 – Fundație:** workspace Cargo, Tauri 2 + Svelte, CI
- [x] **Faza 1 – Player local:** bibliotecă (scanare, tag-uri, hash, SQLite), motor audio, interfață bibliotecă + player
- [x] **Faza 2 – Server + camere:** axum, actor per cameră, cod de invitație, WebSocket, reconectare, host automat
- [x] **Faza 3 – Sincronizare MVP:** coadă comună, ping NTP, ancoră de timp, intrare târzie în cameră; sub 50 ms între clienți
  - [x] 3A: sincronizarea ceasului și ancora de redare
  - [x] 3B: coada comună, cereri de redare cu versiuni, starea Waiting, piese lipsă
  - [x] 3C: corecția de drift, offset de latență cu calibrare, ecran de Debug, robustețe la reconectare
  - [ ] de confirmat: măsurătoare acustică pe 2 calculatoare diferite (în simulare: max 47,9 ms)
- [x] **Faza 4 – Motor audio propriu:** symphonia + rubato + cpal, compensarea latenței, ajustare de rată, gapless; sub 50 ms
- [ ] **Faza 5 – Voce v1:** Opus, releu quinn, push-to-talk, detecție de voce, jitter buffer, ducking
- [ ] **Faza 6 – Gamer + polish:** tray, scurtături globale, overlay, suprimare zgomot, deploy, beta
- [ ] **Faza 7 – Distribuție:** pachete nesemnate (cost zero), updater, raportare erori opt-in, GDPR
- [ ] **Faza 8 – Mobil:** pluginuri Kotlin/Swift, redare în fundal, captură nativă
- [ ] **Faza 9 – Scalare:** OAuth, Postgres, mai multe noduri, surse licențiate, rotație DJ

## Licență

[MIT](LICENSE) © Bogdan Buruian
