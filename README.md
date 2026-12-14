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
- **Audio (din Setări):** alegerea plăcii de sunet, plus un offset de latență per dispozitiv (pentru căștile Bluetooth care își raportează greșit întârzierea), cu un asistent de calibrare pe bază de metronom. Latența raportată de sistem se compensează automat.
- **Motor audio propriu:** poziția vine din contorul de eșantioane redate de placa de sunet. Piesele din coada locală se leagă fără pauză (gapless). Pauza, play-ul și seek-ul se fac cu rampă de volum, fără pocnituri.
- **Voce în cameră:** intri în voce cu un buton, vorbești prin activare vocală (prag reglabil) sau push-to-talk, îți poți opri microfonul sau tot sunetul (deafen), reglezi volumul fiecărui prieten și vezi cine vorbește. Codare Opus, transport criptat (QUIC), fără ca prietenii să-ți vadă IP-ul. Serverul doar retransmite pachetele, nu le decodează și nu le păstrează.
- **Microfon curat:** filtru trece-sus, nivel reglat automat (AGC), suprimarea zgomotului (RNNoise) și, pentru cine ascultă din boxe, anularea ecoului. Testul de microfon te lasă să te auzi exact ca prietenii, fără să trimită nimic.
- **Ducking:** când vorbește un prieten, muzica scade lin (implicit cu 12 dB, reglabil sau oprit) și revine după aceea.
- **Robustețe:** vocea revine singură după o cădere de rețea, iar dacă scoți căștile, redarea și microfonul trec pe dispozitivul implicit și se întorc când le conectezi la loc.
- **În fundal, cât joci:** închiderea ferestrei o ascunde în tray (bara de meniu pe macOS), iar muzica și vocea continuă. Iconița are un punct verde când vorbești și unul roșu când microfonul e pe mut, iar din meniul ei ai play/pauză, skip, mut, deafen, camera curentă și ieșirea.
- **Scurtături globale**, care merg și cu jocul în față: push-to-talk, mut, deafen, play/pauză, skip, volumul muzicii. Le alegi în Setări → Scurtături; aplicația refuză combinațiile deja folosite, pe cele ale sistemului și tastele cu care scrii.
- **Overlay:** arată peste joc piesa și cine vorbește; alegi poziția, mărimea și opacitatea. E o fereastră separată prin care trec click-urile, fără injecție în joc. Merge doar peste jocuri în modul windowed sau borderless.
- **Mod gaming:** cât fereastra nu se vede, interfața nu mai desenează nimic, iar ping-ul și verificările de drift se răresc.
- **Prima pornire** te duce prin nume, folderul cu muzică, proba de căști și microfon și adresa serverului, cu pașii pentru Tailscale.
- **Invitații:** link `natrix://join/<cod>` care deschide aplicația direct în cameră și cod QR.
- **Mesaje pe înțeles** când serverul nu răspunde, codul e greșit sau sistemul blochează microfonul.
- **Jurnal local** (cel mult 5 MB, în folderul de date), cu export pentru un bug report din Setări → Despre. Nu pleacă nimic singur.
- **Discret:** pornire odată cu sistemul (implicit oprită) și notificări discrete, care se pot opri (cineva a intrat în cameră, piesa îți lipsește).
- **Ecran de Debug** (Ctrl/Cmd+Shift+D): cifrele vocii (lățime de bandă, jitter buffer, pachete refăcute), offset-ul ceasului, RTT, poziția așteptată și cea reală, drift-ul, corecția activă și versiunea stării.

## Stack

| Parte | Tehnologie |
|---|---|
| Aplicație | [Tauri 2](https://v2.tauri.app) |
| Nucleu (audio, bibliotecă, sincronizare, voce, rețea) | Rust |
| Interfață | Svelte 5 + TypeScript |
| Bibliotecă locală | SQLite (`rusqlite`), tag-uri cu `lofty`, hash BLAKE3 |
| Cod QR | `qrcodegen` |
| Decodare | `symphonia` (mp3, flac, ogg/vorbis, wav, m4a/aac/alac) |
| Voce | `opus` (libopus), `quinn` (datagrame QUIC), jitter buffer propriu, `nnnoiseless` (zgomot), `sonora` (ecou, AEC3) |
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
│   ├── voice/            # vocea: microfon, Opus, jitter buffer, QUIC
│   ├── desktop/          # scurtături, linkuri, tray, overlay, notificări: logica fără Tauri
│   ├── net/              # clientul de rețea: WebSocket, reconectare, ceas
│   └── server/           # serverul: camere, coduri de invitație, releul de voce, SQLite
├── docs/PLAN.md          # planul complet
├── docs/BETA.md          # cum îți aduci prietenii: server, Tailscale, instalatoare
├── scripts/              # pornirea serverului, generarea licențelor
├── docker-compose.yml    # serverul în Docker
└── .github/workflows/    # CI
```

Crate-urile din `crates/` nu depind de Tauri, așa că se testează direct cu `cargo test`, fără interfață.

## Cerințe

- Rust stabil, instalat cu [rustup](https://rustup.rs) (include `clippy` și `rustfmt`)
- Node.js 22+ și npm
- CMake, pentru compilarea bibliotecii Opus (gratuit): `brew install cmake` pe macOS, `winget install Kitware.CMake` pe Windows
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
| `NATRIX_VOICE_PORT` | `8090` | portul **UDP** al releului de voce (`0` = fără voce) |
| `NATRIX_DATABASE` | `natrix-server.db` | fișierul SQLite (dispozitive și istoricul camerelor) |
| `NATRIX_RECONNECT_GRACE_SECS` | `60` | cât așteaptă un membru deconectat |
| `NATRIX_EMPTY_ROOM_TTL_SECS` | `300` | după cât se șterge o cameră goală |
| `NATRIX_SCHEDULE_LEAD_MS` | `300` | cu cât în viitor se programează Play/Pauză/Seek |
| `NATRIX_READY_TIMEOUT_MS` | `5000` | cât se așteaptă ca membrii să încarce o piesă nouă |
| `RUST_LOG` | `info` | nivelul de logare |

`GET /health` întoarce starea serverului și numărul de camere deschise.

Cu Docker:

```bash
docker compose up --build --detach
```

### Cu prietenii, gratuit

```bash
./scripts/start-server.sh            # compilează, pornește și arată adresa pentru prieteni
./scripts/start-server.sh --docker   # la fel, în Docker, cu docker-compose.yml
```

Prietenii ajung la calculatorul tău prin Tailscale, fără porturi deschise în router și fără găzduire plătită. Pașii exacți sunt în **[docs/BETA.md](docs/BETA.md)**: instalare, invitații, ce adresă scrie fiecare, instalatoarele pentru Windows și macOS, ce faci când nu merge și varianta Oracle Cloud pentru mai târziu.

La prima intrare în voce, sistemul cere acces la microfon. Pe macOS, dacă pornești aplicația din terminal sau din IntelliJ, permisiunea se cere pentru acel program.

Amprenta certificatului de voce circulă pe WebSocket. Prin Tailscale tot traficul e criptat; pe un server public pune WebSocket-ul în spatele `wss://`.

### Vocea, de unul singur

```bash
cargo run --release -p natrix-voice --example friend -- Bob K7MPQ2 --fals --fara-sunet
```

Bob intră în camera ta și „vorbește” cu o voce sintetică (un bâzâit în silabe). Fără `--fals` folosește microfonul, iar fără `--fara-sunet` redă pe difuzoare. `NATRIX_FAKE_MIC=1` pune vocea sintetică și în aplicație.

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

### Tray, scurtături și linkuri

- Scurtăturile implicite sunt Ctrl+Shift+F6 (mut), F7 (deafen), F8 (play/pauză), F9 (skip), F10 și F11 (volum). Push-to-talk nu are una implicită. Pe Mac, tastele F se apasă de obicei împreună cu **fn**.
- Scurtăturile globale nu cer permisiunea *Accesibilitate* pe macOS: folosim doar înregistrarea de combinații a sistemului, nu citim tastatura.
- O combinație înregistrată nu mai ajunge la alte programe, de aceea literele simple sunt refuzate. Tasta simplă pentru push-to-talk (implicit V) merge doar cu Natrix în față.
- Pe macOS, linkurile `natrix://` merg doar cu aplicația împachetată (`npm run tauri build -- --bundles app`), nu în mod dev.
- Pornește o singură instanță; a doua doar aduce fereastra în față. Cu `NATRIX_DATA_DIR` poți porni mai multe.
- `Natrix --hidden` pornește direct în tray (așa o pornește și sistemul).

## Consum

Măsurat pe macOS, build de release, muzică în cameră plus voce cu suprimarea zgomotului, 60 s (procente dintr-un nucleu, memorie pentru toate procesele aplicației):

| | Înainte (Faza 5) | Acum (Faza 6A) |
|---|---|---|
| Fereastra vizibilă | 40,9% CPU, 238 MB | 20,5% CPU, 247 MB |
| Fereastra ascunsă | 12,5% CPU, 231 MB | 7,9% CPU, 164 MB |

Cât e ascunsă, interfața consumă ~0,2%; restul e redarea și vocea. Overlay-ul pornit adaugă ~0,5% și ~50 MB.

## Comenzi utile

```bash
cargo test --workspace                                   # toate testele Rust
cargo clippy --workspace --all-targets -- -D warnings    # lint
cargo fmt --all                                          # formatare
npm run check                                            # verificare Svelte + TypeScript
cargo run --release -p natrix-voice --example cost       # cât CPU costă fiecare etapă a vocii
cargo run -p natrix-audio --example play -- a.mp3 b.flac # motorul audio, fără interfață
cargo test -p natrix-sync --test precision -- --nocapture   # simularea de precizie cu 3 clienți
npm run tauri build                                      # build de release
npm run licenses                                         # licențele din pagina „Despre” (cere cargo-about)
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
- [x] **Faza 5 – Voce v1**
  - [x] 5A: Opus, releu quinn, push-to-talk, detecție de voce, jitter buffer adaptiv
  - [x] 5B: AGC, suprimarea zgomotului, anularea ecoului, ducking, deafen, volum per persoană, test de microfon, schimbarea dispozitivelor din mers
  - [ ] de confirmat: conversație reală prin Tailscale, cu microfoane și căști
- [x] **Faza 6 – Gamer + polish**
  - [x] 6A: tray, scurtături globale, overlay, mod gaming, pornire cu sistemul, o singură instanță, linkuri `natrix://`, notificări
  - [x] 6B: prima pornire, invitații cu QR, server ușor de pornit, mesaje clare, jurnal local, pagina Despre, ghidul de beta
  - [ ] de confirmat: scurtăturile și overlay-ul într-un joc real, pe Windows și macOS
  - [ ] de confirmat: prima seară de beta cu prietenii, prin Tailscale
- [ ] **Faza 7 – Distribuție:** pachete nesemnate (cost zero), updater, raportare erori opt-in, GDPR
- [ ] **Faza 8 – Mobil:** pluginuri Kotlin/Swift, redare în fundal, captură nativă
- [ ] **Faza 9 – Scalare:** OAuth, Postgres, mai multe noduri, surse licențiate, rotație DJ

## Licență

[MIT](LICENSE) © Bogdan Buruian
