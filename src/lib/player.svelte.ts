// Starea player-ului în UI, ca obiect reactiv Svelte 5 (runes).
// Sursa de adevăr rămâne motorul Rust; aici doar oglindim ce ne trimite.
import { api, type AudioEvent, type LibraryTrack, type PlayerState, type SyncReport } from "./api";
import { listen } from "@tauri-apps/api/event";
import { netApi } from "./net";
import { rooms } from "./room.svelte";
import { ui } from "./ui.svelte";

/** De câte ori pe secundă mișcăm bara de progres. Se mută cu câțiva pixeli pe
 *  secundă, deci 60 de cadre ar fi muncă degeaba. */
const PROGRESS_FPS = 10;

class Player {
  state = $state<PlayerState>({ state: "Idle" });
  /** Ultima poziție primită din Rust și momentul (performance.now) când a venit. */
  private basePosition = 0;
  private baseTime = 0;
  /** Poziția afișată, interpolată între tick-uri (Rust trimite doar de 4x/s). */
  position = $state(0);
  duration = $state(0);
  volume = $state(0.8);
  current = $state<LibraryTrack | null>(null);
  coverUrl = $state<string | null>(null);
  error = $state<string | null>(null);
  /** Ultimul raport de drift și istoricul recent (pentru ecranul de Debug). */
  sync = $state<SyncReport | null>(null);
  driftHistory = $state<number[]>([]);

  /** Toate piesele cunoscute, ca să găsim titlul după track_id. */
  private tracksById = new Map<string, LibraryTrack>();

  get isPlaying() {
    return this.state.state === "Playing";
  }

  async init() {
    await api.subscribePlayer((e) => this.onEvent(e));
    // Volumul stă acum în setările din Rust (îl schimbă și scurtăturile
    // globale); cel salvat de versiunile vechi se mută o singură dată.
    const old = localStorage.getItem("natrix.volume");
    if (old !== null) {
      await api.setVolume(Number(old), true);
      localStorage.removeItem("natrix.volume");
    }
    this.volume = await api.getVolume();
    await listen<number>("player://volume", (e) => (this.volume = e.payload));
    // Mișcăm bara de progres lin între tick-uri, doar cât se redă și se vede.
    $effect.root(() => {
      $effect(() => {
        if (!this.isPlaying || !ui.awake) return;
        const timer = setInterval(() => {
          const p = this.basePosition + (performance.now() - this.baseTime);
          this.position = this.duration > 0 ? Math.min(p, this.duration) : p;
        }, 1000 / PROGRESS_FPS);
        return () => clearInterval(timer);
      });
    });
  }

  setTracks(tracks: LibraryTrack[]) {
    for (const t of tracks) this.tracksById.set(t.id, t);
  }

  private onEvent(e: AudioEvent) {
    switch (e.type) {
      case "StateChanged":
        this.state = e.state;
        if (e.state.state === "Idle") {
          this.setCurrent(null);
          this.setBase(0);
        } else {
          this.setCurrent(this.tracksById.get(e.state.track_id) ?? null);
          if ("position_ms" in e.state) this.setBase(e.state.position_ms);
        }
        break;
      case "Position":
        this.setBase(e.position_ms);
        this.duration = e.duration_ms || this.current?.duration || 0;
        break;
      case "Error":
        this.error = e.message;
        setTimeout(() => (this.error = null), 5000);
        break;
      case "TrackEnded":
      case "Prepared":
        break;
      case "Sync": {
        const { type: _, ...report } = e;
        this.sync = report;
        this.driftHistory = [...this.driftHistory.slice(-59), e.drift_ms];
        break;
      }
    }
  }

  private setBase(ms: number) {
    this.basePosition = ms;
    this.baseTime = performance.now();
    this.position = ms;
  }

  private async setCurrent(track: LibraryTrack | null) {
    if (track?.id === this.current?.id) return;
    this.current = track;
    if (this.coverUrl) URL.revokeObjectURL(this.coverUrl);
    this.coverUrl = null;
    if (track?.has_cover) {
      try {
        const bytes = await api.getCover(track.id);
        // Verificăm că între timp nu s-a schimbat piesa.
        if (this.current?.id === track.id) {
          this.coverUrl = URL.createObjectURL(new Blob([bytes]));
        }
      } catch {
        /* fără copertă: rămâne placeholder-ul */
      }
    }
  }

  // Când ești într-o cameră, butoanele NU comandă direct playerul local:
  // trimit cereri camerei, iar serverul programează aceeași comandă pentru
  // toți (inclusiv pentru tine). Volumul rămâne local.

  /** În cameră: se redă (nu e pauză și nu se încarcă). */
  get roomPlaying() {
    const p = rooms.playback;
    return !!p && !p.paused && !p.waiting;
  }

  play(track: LibraryTrack, queue: LibraryTrack[]) {
    if (rooms.inRoom) {
      // În cameră: adaugă în coadă; dacă nu se redă nimic, o și pornește.
      return rooms.request(netApi.add(track.id, !rooms.playback));
    }
    return api.playTrack(track.id, queue.map((t) => t.id));
  }

  togglePlay() {
    if (rooms.inRoom) {
      const p = rooms.playback;
      if (!p) return rooms.request(netApi.play(null));
      if (p.waiting) return;
      return rooms.request(p.paused ? netApi.resume() : netApi.pause());
    }
    if (this.state.state === "Playing") return api.pause();
    if (this.state.state === "Paused") return api.resume();
  }

  next() {
    return rooms.inRoom ? rooms.request(netApi.skip()) : api.next();
  }

  previous() {
    // În cameră, „înapoi” repornește piesa curentă pentru toți.
    return rooms.inRoom ? rooms.request(netApi.seek(0)) : api.previous();
  }

  seek(ms: number) {
    this.setBase(ms);
    return rooms.inRoom ? rooms.request(netApi.seek(ms)) : api.seek(ms);
  }

  /** `save` abia când s-a dat drumul la slider. */
  setVolume(v: number, save: boolean) {
    this.volume = v;
    return api.setVolume(v, save);
  }
}

export const player = new Player();
