// Tipurile și apelurile către nucleul Rust. Tipurile oglindesc structurile
// serde din crates/ (dacă schimbi acolo un câmp, schimbă-l și aici).
import { Channel, invoke } from "@tauri-apps/api/core";

/** O piesă din bibliotecă (crates/library: LibraryTrack). */
export interface LibraryTrack {
  id: string; // TrackId: BLAKE3 hex
  title: string;
  artist: string | null;
  album: string | null;
  duration: number; // ms
  path: string;
  has_cover: boolean;
}

/** Starea player-ului (crates/audio: PlayerState, tag "state"). */
export type PlayerState =
  | { state: "Idle" }
  | { state: "Buffering"; track_id: string }
  | { state: "Playing"; track_id: string; position_ms: number }
  | { state: "Paused"; track_id: string; position_ms: number };

/** Evenimentele motorului audio (crates/audio: AudioEvent, tag "type"). */
export type AudioEvent =
  | { type: "StateChanged"; state: PlayerState }
  | { type: "Position"; position_ms: number; duration_ms: number }
  | { type: "TrackEnded"; track_id: string }
  | { type: "Error"; message: string }
  | { type: "Prepared"; track_id: string }
  | ({ type: "Sync" } & SyncReport);

/** Raportul corecției de drift (crates/audio: SyncReport), la ~500 ms. */
export interface SyncReport {
  expected_ms: number;
  actual_ms: number;
  drift_ms: number; // pozitiv = în urmă
  rate: number; // 1 = viteză normală
  seeked: boolean;
  latency_ms: number; // offset manual din setări
  output_latency_ms: number; // latența raportată de sistem, compensată automat
}

export interface ScanReport {
  added: number;
  updated: number;
  unchanged: number;
  removed: number;
  failed: number;
}

export const api = {
  addFolder: (path: string) => invoke<void>("add_folder", { path }),
  getLibrary: () => invoke<LibraryTrack[]>("get_library"),
  searchLibrary: (query: string) => invoke<LibraryTrack[]>("search_library", { query }),
  getCover: (trackId: string) => invoke<ArrayBuffer>("get_cover", { trackId }),
  playTrack: (trackId: string, queue: string[]) => invoke<void>("play_track", { trackId, queue }),
  pause: () => invoke<void>("pause"),
  resume: () => invoke<void>("resume"),
  seek: (positionMs: number) => invoke<void>("seek", { positionMs: Math.round(positionMs) }),
  getVolume: () => invoke<number>("get_volume"),
  setVolume: (volume: number, save: boolean) => invoke<void>("set_volume", { volume, save }),
  next: () => invoke<void>("next"),
  previous: () => invoke<void>("previous"),

  // Setări audio: offset de latență și calibrare.
  getOutputLatency: () => invoke<number>("get_output_latency"),
  setOutputLatency: (latencyMs: number) => invoke<number>("set_output_latency", { latencyMs: Math.round(latencyMs) }),
  startCalibration: () =>
    invoke<{ beats: number; interval_ms: number; starts_in_ms: number; warmup_beats: number }>("start_calibration"),
  calibrationTap: () => invoke<number>("calibration_tap"),
  finishCalibration: () => invoke<{ latency_ms: number; spread_ms: number; taps_used: number }>("finish_calibration"),
  playTestSound: () => invoke<void>("play_test_sound"),
  listOutputDevices: () => invoke<string[]>("list_output_devices"),
  getOutputDevice: () => invoke<string | null>("get_output_device"),
  setOutputDevice: (name: string | null) => invoke<void>("set_output_device", { name }),

  /** Abonare la evenimentele player-ului printr-un Channel Tauri. */
  subscribePlayer(onEvent: (e: AudioEvent) => void) {
    const channel = new Channel<AudioEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("subscribe_player", { channel });
  },
};

/** 215000 ms -> "3:35" */
export function formatTime(ms: number): string {
  const total = Math.max(0, Math.floor(ms / 1000));
  const m = Math.floor(total / 60);
  const s = total % 60;
  return `${m}:${s.toString().padStart(2, "0")}`;
}
