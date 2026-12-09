// Starea player-ului în UI, ca obiect reactiv Svelte 5 (runes).
// Sursa de adevăr rămâne motorul Rust; aici doar oglindim ce ne trimite.
import { api, type AudioEvent, type LibraryTrack, type PlayerState } from "./api";

class Player {
  state = $state<PlayerState>({ state: "Idle" });
  /** Ultima poziție primită din Rust și momentul (performance.now) când a venit. */
  private basePosition = 0;
  private baseTime = 0;
  /** Poziția afișată, interpolată între tick-uri (Rust trimite doar de 4x/s). */
  position = $state(0);
  duration = $state(0);
  volume = $state(Number(localStorage.getItem("canario.volume") ?? "0.8"));
  current = $state<LibraryTrack | null>(null);
  coverUrl = $state<string | null>(null);
  error = $state<string | null>(null);

  /** Toate piesele cunoscute, ca să găsim titlul după track_id. */
  private tracksById = new Map<string, LibraryTrack>();

  get isPlaying() {
    return this.state.state === "Playing";
  }

  async init() {
    await api.subscribePlayer((e) => this.onEvent(e));
    await api.setVolume(this.volume);
    // Bucla de animație: mișcă bara de progres lin între tick-uri.
    const frame = () => {
      if (this.isPlaying) {
        const p = this.basePosition + (performance.now() - this.baseTime);
        this.position = this.duration > 0 ? Math.min(p, this.duration) : p;
      }
      requestAnimationFrame(frame);
    };
    requestAnimationFrame(frame);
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
        break;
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

  play(track: LibraryTrack, queue: LibraryTrack[]) {
    return api.playTrack(track.id, queue.map((t) => t.id));
  }

  togglePlay() {
    if (this.state.state === "Playing") return api.pause();
    if (this.state.state === "Paused") return api.resume();
  }

  seek(ms: number) {
    this.setBase(ms);
    return api.seek(ms);
  }

  setVolume(v: number) {
    this.volume = v;
    localStorage.setItem("canario.volume", String(v));
    return api.setVolume(v);
  }
}

export const player = new Player();
