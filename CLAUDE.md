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
- `crates/protocol` (`natrix-protocol`): `ClientMessage` (Hello cu `protocol_version`, CreateRoom, JoinRoom, LeaveRoom, Ping) / `ServerMessage` (Welcome, RoomJoined, MemberJoined/Updated/Left, HostChanged, RoomLeft, Pong, Error cu `ErrorCode`), serde `tag = "type"`. `PROTOCOL_VERSION` se crește la orice schimbare incompatibilă. Codurile de invitație au 6 caractere, fără 0/O/1/I (`normalize_code`).
- `crates/decode` (`natrix-decode`): `SourceDecoder` peste symphonia 0.5 (mp3, flac, ogg/vorbis, wav, aac, alac). Dă blocuri `f32` intercalate (`Block { samples, channels }`) și face seek precis la eșantion. Setările copiază ce făcea rodio (`enable_gapless`, `SampleBuffer<f32>`), ca hash-urile să rămână aceleași.
- `crates/library` (`natrix-library`): `Library` peste SQLite (rusqlite, WAL): tabelele `folders` și `tracks`. Scanare recursivă, tag-uri cu lofty, `TrackId` = BLAKE3 pe audio DECODAT (cu `natrix-decode`; antetul hash-ului e rata `u32` + canalele `u16`, ca înainte). Re-scanarea sare fișierele cu aceeași dimensiune + mtime. Fiecare fir își deschide propria `Library`.
- `crates/audio` (`natrix-audio`): actor pe firul `natrix-audio`. Primește `Command` (Play, PlayQueue, Pause, Resume, Stop, Seek, SetVolume, Next, Previous, Schedule la un `Instant`, Prepare, Preload, SetLatency, SetDriftConfig, SetLowPower, SetOutputDevice, Clicks, Shutdown) printr-un mpsc și trimite `AudioEvent` (StateChanged, Position la 4 Hz, TrackEnded, Error, Prepared, Sync). Sunetul e ascuns în trăsătura `Output`: `NativeOutput` în aplicație, un fals în teste.
  - Motorul propriu (`native/`) are trei fire:
    - **feeder** („natrix-decode”): decodează, aduce la stereo și trece prin rubato `Async` sinc (64 coeficienți, interpolare liniară, ales după măsurători). Rubato face și conversia la rata plăcii, și viteza variabilă (`set_resample_ratio_relative` cu rampă). Umple un ring `rtrb` de ~0,5 s și trimite evenimente `Started`/`Checkpoint`/`Ended` cu indexul cadrului și poziția în piesă.
    - **renderer** (callback-ul cpal): doar copiază din ring, aplică volumul cu rampă de 5 ms și ducking-ul (`VoiceMix`: exponențial, coboară în ~60 ms, revine în ~350 ms, doar pe muzică), adună clicurile de calibrare și vocea, iar la cerere copiază mixul final în ring-ul de referință pentru ecou. Numără cadrele redate (`Shared::consumed`) și nu alocă, nu blochează, nu folosește lock-uri.
    - **actorul**: `position()` = cadrul redat minus latența raportată de cpal, tradus în poziție prin punctele de control. Ce returnează e deci poziția AUZITĂ.
  - Seek și piesă nouă: feeder-ul setează `flush_to`, iar renderer-ul coboară volumul la 0 și abia apoi aruncă cadrele vechi. Un ring gol (underrun) face volumul 0, iar sunetul revine cu rampă.
  - Gapless doar în coada locală (`set_gapless(true)` la Play/PlayQueue; în cameră e oprit). Piesa preîncărcată se leagă cadru-la-cadru, iar `load` pe aceeași cale o adoptă fără flush.
  - Redarea programată (`Schedule`) se declanșează cu latența ieșirii (raportată + offset manual) MAI DEVREME, ca sunetul să se audă la `at`; fără seek. `retime` mută linia de timp fără să reseteze corecția. La 500 ms, `check_drift` trimite `AudioEvent::Sync(SyncReport)` (inclusiv `output_latency_ms`).
  - `NativeOutput::recover` (la fiecare tick): dacă placa a dispărut sau nu mai cheamă callback-ul 3 s, reconstruiește motorul pe placa implicită și continuă de la aceeași poziție; când placa aleasă revine, se întoarce pe ea. Firele de voce își iau capetele noi din `VoiceBus`.
  - `DeviceChoice::Fake` e un dispozitiv simulat (rată, latență, skew, captură) pentru teste fără placă de sunet: `tests/native.rs` acoperă poziția, resampling-ul, seek-ul și pauza fără pocnituri, gapless, viteza, clicul și convergența drift-ului.
- `crates/server` (`natrix-server`): este lib + bin, construit pe axum. Rutele sunt `/ws` și `/health`. Ceasul serverului e monoton, în ms de la pornire (`AppState::server_time_ms`). `Pong` are t1 (la sosire) și t2 (pus de task-ul de scriere chiar înainte de trimitere). Ancora `RoomPlayback` stă în actorul camerei și pleacă în `RoomJoined`.
  - Redarea comună e în `room/playback.rs`: coada, `version` (crește la orice schimbare; cererile vechi primesc `StaleVersion`), `host_only`, starea Waiting (`Ready` de la membrii conectați sau timeout). Comenzile se programează la `acum + schedule_lead`. Un timer `TrackEnd` trece singur la piesa următoare.
  - `tests/playback.rs`: 3 clienți, play/pauză/seek/skip, cereri concurente, intrare târzie, timeout Ready, host_only, coadă.
  - Fiecare cameră e un actor (`room.rs`): un task tokio cu inbox mpsc, fără mutex-uri. Host-ul e mereu primul membru din `members`.
  - `Registry` mapează codul la `RoomHandle` și are un mutex mic, fără `.await` cât e ținut.
  - Timerele (grație 60 s, cameră goală 5 min) sunt mesaje pe care actorul și le trimite singur, cu „epoch” ca să ignore timerele vechi.
  - SQLite prin sqlx (migrări în `crates/server/migrations`) păstrează doar dispozitivele (cu hash-ul token-ului) și istoricul camerelor. Starea live stă în memorie.
  - Configurarea vine din variabile `NATRIX_*` (`config.rs`). Imaginea Docker se construiește cu `crates/server/Dockerfile`.
  - Testele de integrare sunt în `crates/server/tests`: server pe port aleator, `sqlite::memory:`, timpi scurți. `net_client.rs` folosește un proxy TCP ca să simuleze căderi de rețea.
- `crates/sync` (`natrix-sync`): logică pură, primește timpul ca parametru.
  - `ClockSync` estimează offset-ul de ceas în stil NTP/SyncPlay: 4 timestamp-uri pe Ping/Pong, fereastră de 8 eșantioane. Alege eșantionul cu eroarea posibilă minimă, `rtt/2 + vârstă × derivă`, adică practic RTT-ul minim.
  - Ping-urile pleacă la 1 s până la 5 eșantioane, apoi la 10 s.
  - `current_position(ancoră, server_now)` dă poziția din `RoomPlayback`.
  - `DriftController` aplică pragurile: sub 30 ms nimic, 30–500 ms viteză proporțională (max ±2%, histerezis până sub 8 ms), peste 500 ms seek. Totul e configurabil prin `DriftConfig`.
  - `estimate_latency` calculează mediana întârzierii apăsărilor față de metronom (asistentul de calibrare).
  - `tests/precision.rs` simulează în timp virtual 3 clienți timp de 10 minute: rețele diferite, ceasuri și plăci de sunet care derivă, Bluetooth, pauză, seek și reconectare. Raportează diferența maximă dintre ce aud clienții.
  - Testele simulează rețele cu jitter, vârfuri, asimetrie și derivă. `cargo test -p natrix-sync raport -- --nocapture` afișează precizia.
- `crates/jam` (`natrix-jam`): `RoomPlayer` traduce starea camerei în comenzi audio locale.
  - `on_status`: dacă ancora a venit înainte ca ceasul să fie măsurat (de exemplu după reconectare), o amână. Dacă offset-ul ceasului se mută cu peste 2 ms, reprogramează ancora.
  - Waiting: caută piesa cu `Library::find_match` (hash, apoi titlu + artist + durată ±2 s). Dacă o găsește, trimite `Prepare` și răspunde `Ready` la `Prepared`, prin `on_prepared`. Dacă nu, răspunde `Ready { found: false }` și tace.
  - Redare: `Schedule` la `local_instant_for(at_server_ms)`, plus `Preload` pentru piesa următoare.
  - `LocalStatus` (piese lipsă) pleacă printr-un callback. În aplicație e evenimentul `room://local`.
  - `tests/jam.rs`: server real + 3 participanți cu biblioteci și ieșire audio simulată; măsoară diferența de pornire.
- `crates/voice` (`natrix-voice`): vocea, fără Tauri. Are nevoie de `cmake` la compilare (libopus). Serverul NU depinde de ea.
  - `capture`: fir `natrix-voice-mic` (callback cpal → ring → rubato 48 kHz mono → cadre de 20 ms). `transmit`: poarta (PTT sau VAD pe energie cu histerezis și coadă de 300 ms), numerotarea pachetelor. Secvența crește doar la pachetele trimise, timestamp-ul mereu: gol în secvență = pierdere, gol doar în timestamp = pauză.
  - `process`: trece-sus (mereu) → anularea ecoului (`sonora`, AEC3 în Rust pur; referința e mixul complet) → RNNoise (`nnnoiseless`) → poarta → AGC (în `transmit`, învață doar cât vorbești). Costurile: `cargo run --release -p natrix-voice --example cost`.
  - Numerotarea pachetelor (`PacketNumbers`) e a conexiunii, nu a capturii: dacă ar reporni de la zero la schimbarea microfonului, ceilalți ar arunca pachetele ca întârziate.
  - `permission`: microfon blocat de sistem. Pe macOS fluxul ar porni, dar numai cu liniște, deci întrebăm înainte; UI-ul primește `mic_blocked`.
  - `mic_test`: înregistrează 5 s prin tot lanțul și redă local. Ignoră mutul și PTT, deci NU trebuie să ajungă niciodată la conexiune.
  - `codec`: Opus 28 kb/s, FEC, DTX. Atenție la teste: un ton perfect constant e oprit de DTX (pare zgomot de fond); microfoanele false vorbesc „în silabe”.
  - `jitter`: jitter buffer adaptiv 40–120 ms, logică pură cu timpul ca parametru (`jitter_tests.rs`). Ascunde pierderile cu FEC, apoi PLC.
  - `playout`: fir `natrix-voice-out`, un decodor per vorbitor, volum per persoană, deafen, mixare, semnalul de ducking; scrie în a doua intrare a mixerului prin `natrix_audio::VoiceBus` (ring separat de clicuri; la schimbarea plăcii primește altul). Doarme când nu vorbește nimeni.
  - `transport`: clientul QUIC; verifică certificatul prin amprenta primită pe WebSocket.
  - `manager`: `Voice`, actor tokio: join/leave, reintrare automată după cădere, starea pentru UI.
  - `tests/voice.rs`: server real + 3 clienți falși (inclusiv proxy UDP cu pierderi și jitter). Exemplul `friend` e un prieten fără interfață, pentru teste și măsurători.
- Releul de voce e în `crates/server/src/voice.rs` (QUIC, `NATRIX_VOICE_PORT`, implicit UDP 8090): token de unică folosință per intrare, scrie el ID-ul vorbitorului, nu decodează. Semnalizarea (cine e în voce, mut, vorbește) e în `room/voice.rs`. `Config::default()` are vocea oprită.
- `crates/desktop` (`natrix-desktop`): logica pură a integrării cu desktopul, testată fără Tauri.
  - `shortcuts`: `Action`, `Chord` (forma `Control+Shift+F6`, taste ca `KeyboardEvent.code`), regulile (tastele de scris cer modificator, AltGr, combinațiile sistemului), conflictele și `registrations` (push-to-talk se înregistrează și cu Shift/Ctrl ținut, pentru că sistemul cere potrivire exactă). Citirea din `settings.json` e tolerantă: o intrare stricată revine la implicit.
  - `journal`: `RollingFile` (5 fișiere × 1 MB) și `redact` (ascunde folderul personal și șirurile hex lungi, deci și token-ul).
  - `link` (`natrix://join/<cod>` și codul lui QR), `overlay` (setări + locul pe ecran), `badge` (punctul de pe iconița din tray), `view` (`Snapshot` → `TrayView`), `notice` (textele și când merită o notificare).
- `crates/net` (`natrix-net`): `NetClient::connect` pornește un task tokio cu reconectare (backoff 0,5 s → 10 s, cu jitter), reintrare automată în cameră, sincronizarea ceasului cu `natrix-sync`, cu `ClockSync` resetat la fiecare reconectare. Expune `offset_ms`, `offset_error_ms` și `clock_synced` în `ConnectionStatus`, plus `server_now_ms()` și `local_instant_for(server_ms)`. `room_request(RoomRequest)` trimite cereri de redare/coadă și pune singur `version`-ul ultimei stări primite. Evenimentele sunt `NetEvent` (Status, Identity, Server), cu tag `kind`. `explain.rs` traduce erorile de conectare pentru utilizator; detaliul tehnic merge în jurnal. Exemplul `cli` simulează un prieten.
- `src-tauri/src/room.rs`: comenzile de cameră `room_play`, `room_pause`, `room_resume`, `room_seek`, `room_skip`, `room_add` (după ID-ul piesei locale), `room_remove`, `room_move` și `room_set_host_only`. Tot aici rulează `RoomPlayer` (din `natrix-jam`) în task-ul care primește evenimentele de rețea. Mai are comenzile `get_profile`, `set_display_name`, `set_server_url`, `create_room`, `join_room`, `leave_room`, `get_connection_status`, `get_room` și `subscribe_room` (Channel de `NetEvent`). Ține `RoomView` actualizat în Rust. `settings.rs` salvează numele, token-ul, adresa serverului, `output_latency_ms` și `output_device` în `settings.json`. `audio_settings.rs` conține comenzile `get/set_output_latency`, `list_output_devices`, `get/set_output_device` și calibrarea (`start_calibration`, `calibration_tap`, `finish_calibration`). `NATRIX_DATA_DIR` schimbă folderul de date (mai multe instanțe), iar `NATRIX_SERVER_URL` schimbă serverul.
- `src-tauri/src/voice.rs`: comenzile de voce (`voice_join`, `voice_leave`, `voice_set_muted`, `voice_set_deafened`, `voice_test_start/stop`, `voice_ptt`, `voice_level`, `get/set_voice_settings`, `get_voice_status`, `get_voice_stats`, `list_input_devices`) și evenimentul `voice://status`. `NATRIX_FAKE_MIC=1` înlocuiește microfonul cu o voce sintetică. `Info.plist` conține textul permisiunii de microfon.
- Integrarea cu desktopul, în `src-tauri/src`:
  - `shell.rs`: firul `natrix-shell`. Oricine schimbă ceva cheamă `shell::poke`; el adună schimbările (40 ms), citește un `Snapshot` și actualizează tray-ul și overlay-ul doar unde diferă.
  - `window.rs`: închiderea în tray și **modul economic**. E activ cât fereastra e ascunsă, minimizată sau acoperită (`document.hidden`, anunțat prin `set_ui_visible`). Atunci `Channel`-urile nu mai trimit nimic, interfața își oprește cronometrele (`ui.awake`), motorul audio nu mai trimite poziția și verifică drift-ul la 2 s, iar ping-ul e la 20 s (`natrix_sync::low_power`, verificat în `tests/precision.rs`). La revenire, `ui://power` face interfața să-și ceară toată starea. Orice cronometru nou din UI trebuie să respecte `ui.awake`.
  - `shortcuts.rs`: înregistrarea scurtăturilor și `perform(Action)`, folosit și de tray. Înregistrarea se face DOAR de pe firul principal (pluginul s-ar putea bloca altfel), deci comenzile respective sunt sincrone.
  - `journal.rs`: pornește `tracing` (terminal + `logs/` în folderul de date), prinde panicurile și exportă raportul (`export_report`). Nu loga nume, token-uri sau căi pe care `redact` nu le prinde.
  - Prima pornire: `Settings::needs_setup` (`onboarded`), componenta `Onboarding`. `NetState::pending_join` ține minte linkul deschis înainte de configurare, până răspunde serverul.
  - Paginile externe se deschid doar prin `open_page(Page)`, cu lista din Rust.
  - `tray.rs`, `overlay.rs` (fereastra `overlay`, ruta `src/routes/overlay`, creată doar cât e pornit), `links.rs`, `notify.rs`, `desktop.rs` (comenzile de setări și autostart).
  - Pluginurile se folosesc numai din Rust, deci `capabilities/default.json` nu dă interfeței acces la ele; overlay-ul are doar voie să asculte evenimente (`capabilities/overlay.json`).
  - `single-instance` e primul plugin și e oprit cu `NATRIX_DATA_DIR`. Volumul muzicii stă în `settings.json` (`music_volume`), ca să-l poată schimba și scurtăturile.
- `src-tauri/src/commands.rs`: comenzile `add_folder`, `get_library`, `search_library`, `get_cover`, `subscribe_player`, `play_track`, `pause`, `resume`, `stop`, `seek`, `set_volume`, `next`, `previous`. Scanarea rulează pe firul `natrix-scan` și anunță prin evenimentele `library://scan-progress` și `library://updated`. Evenimentele player-ului merg prin `Channel`.
- `src/`: UI SvelteKit (adapter-static, SPA) în Svelte 5 cu runes și TypeScript. `src/lib/api.ts` are tipurile, oglindă a celor din Rust. `player.svelte.ts` e starea reactivă a player-ului (interpolează poziția între tick-uri). Componente: `LibraryView`, `PlayerBar`, `SnakeProgress`, `Logo`, `RoomsView` (Lobby + cameră), `RoomQueue` (coada comună, drag), `NameDialog`, `ConnectionBadge`, `AudioSettings` (dialogul Setări, cu file; latență + calibrare), `ShortcutSettings`, `OverlaySettings`, `BackgroundSettings` (tipurile lor în `desktop.ts`), `AboutSettings`, `Onboarding`, `ServerForm` (adresa + verificarea pe loc), `MicTest`, `EmptyState`, `Spinner`, `Icon` (fără emoji în interfață), `VoicePanel` (cu starea în `voice.svelte.ts`), `VoiceSettings` (fila „Voce” din `AudioSettings`), `MicMeter` (VU-metru cu prag) și `DebugPanel` (Ctrl/Cmd+Shift+D). În cameră, `player.svelte.ts` trimite cereri camerei în loc să comande playerul local. `net.ts` și `room.svelte.ts` sunt partea de rețea, iar `library.svelte.ts` e starea bibliotecii.
- Tema vizuală urmează logo-ul: teal închis cu accent auriu, culorile ca variabile CSS în `src/routes/+page.svelte`. Fără biblioteci UI.

## Beta
- `docs/BETA.md` e ghidul pentru prieteni (Tailscale, instalatoare, probleme). `scripts/start-server.sh` și `docker-compose.yml` pornesc serverul; CI-ul verifică și imaginea Docker.
- `.github/workflows/beta.yml` (pornit de mână) construiește instalatoarele nesemnate. Pe macOS semnătura e ad-hoc (`signingIdentity: "-"`), fără hardened runtime: cu el, microfonul ar fi blocat fără entitlements.
- `static/licenses.json` e generat cu `npm run licenses` (cargo-about, `about.toml`) și se pune în git. Rulează-l când schimbi dependențele.

## Convenții
- Comentariile din cod sunt în **română**. Identificatorii rămân în engleză.
- Crate-urile din `crates/` **nu au voie să depindă de Tauri**.
- Dependențele comune se declară în `[workspace.dependencies]` din `Cargo.toml` de la rădăcină și se folosesc cu `{ workspace = true }`.
- Fiecare fază se termină cu ceva testabil: teste unitare și/sau o demonstrație rulabilă.
- Codul trebuie să treacă `cargo fmt`, `cargo clippy -- -D warnings` și testele înainte de commit.
- În callback-ul audio în timp real nu se alocă memorie, nu se blochează și nu se folosesc lock-uri.
- Comunicarea Rust→UI: comenzi pentru request/response, `tauri::ipc::Channel` pentru fluxuri frecvente și evenimente doar pentru notificări rare.

## Reguli de lucru
- Lucrezi întotdeauna pe un **branch nou pentru fiecare sarcină** (ex: `faza-3a-ceas`), niciodată direct pe `main`. Pe `main` ajunge ceva doar prin Pull Request, după ce confirmă Bogdan. Nu faci merge singur.
- În mesajele de commit, în Pull Request-uri și în cod **nu te menționezi**: fără „Co-Authored-By: Claude”, fără „Generated with Claude Code”, fără semnături sau linkuri de sesiune. Commit-urile apar doar pe numele lui Bogdan.
- Mesajele pentru utilizator: în română, propoziții întregi, cu ce are de făcut, fără termeni tehnici.
- Mesajele de commit sunt **scurte, în română, la imperativ** (ex: „Adaugă sincronizarea ceasului”).
- Commit-uri mici, câte unul după fiecare pas care funcționează.
- **Cost zero**: nu folosim servicii, găzduire, certificate sau dependențe plătite. Pentru test, serverul rulează local sau pe calculatorul lui Bogdan, iar prietenii se conectează prin Tailscale (plan gratuit). Mai târziu, eventual, pe Oracle Cloud Always Free.

## Comenzi utile
```bash
npm run tauri dev
cargo test --workspace
cargo clippy --workspace --all-targets -- -D warnings
cargo fmt --all
npm run check            # svelte-check
cargo run -p natrix-server                                   # server pe :8080
cargo run -p natrix-net --example cli -- Bob [COD]           # un „prieten” de test
NATRIX_DATA_DIR=/tmp/natrix-2 ./target/debug/Natrix          # a doua instanță
npm run tauri build -- --bundles app                         # aplicația împachetată (linkurile natrix:// pe macOS)
cargo run -p natrix-audio --example play -- a.mp3 b.flac   # motorul audio fără UI
cargo run -p natrix-voice --example friend -- Bob [COD] --fals --fara-sunet   # prieten cu voce sintetică
```

Atenție: `npm run tauri dev` are nevoie de `cargo` în PATH (`source "$HOME/.cargo/env"`).
