// Tipurile și apelurile pentru camere și conexiunea cu serverul.
// Oglindesc structurile serde din crates/protocol și crates/net.
import { Channel, invoke } from "@tauri-apps/api/core";

export interface Member {
  device_id: string;
  name: string;
  connected: boolean; // false = deconectat, dar încă în perioada de grație (60 s)
}

/** Un membru aflat în vocea camerei (crates/protocol: VoiceMember). */
export interface VoiceMember {
  device_id: string;
  speaker_id: number;
  muted: boolean;
  speaking: boolean;
}

/** Ancora de redare a camerei (crates/protocol: RoomPlayback). */
export interface RoomPlayback {
  track_id: string;
  queue_item_id: string;
  position_ms: number;
  at_server_ms: number; // ceasul serverului
  paused: boolean;
  waiting: boolean; // serverul așteaptă ca membrii să încarce piesa
  version: number;
}

/** Ce știe toată lumea despre o piesă din coadă (fișierul nu circulă). */
export interface TrackInfo {
  track_id: string;
  title: string;
  artist: string | null;
  duration_ms: number;
}

export interface QueueItem {
  id: string;
  track: TrackInfo;
  added_by: string;
}

export interface RoomView {
  code: string;
  members: Member[];
  host_id: string;
  playback: RoomPlayback | null;
  queue: QueueItem[];
  host_only: boolean;
  version: number;
  voice: VoiceMember[];
}

/** Starea redării comune pe acest calculator (eveniment `room://local`). */
export interface LocalStatus {
  missing: string[]; // elementele de coadă care nu sunt în biblioteca mea
  local_ids: Record<string, string>; // element de coadă -> ID-ul piesei mele
}

export type ConnectionState = "Connecting" | "Connected" | "Reconnecting" | "Failed";

export interface ConnectionStatus {
  state: ConnectionState;
  rtt_ms: number | null;
  min_rtt_ms: number | null;
  offset_ms: number | null; // ceas_server ≈ ceas_local + offset
  offset_error_ms: number | null;
  clock_synced: boolean;
  room: string | null;
  device_id: string | null;
  last_error: string | null;
}

/** Mesajele serverului (crates/protocol: ServerMessage, tag "type"). */
export type ServerMessage =
  | { type: "Welcome"; device_id: string; device_token: string }
  | {
      type: "RoomJoined";
      code: string;
      members: Member[];
      host_id: string;
      playback: RoomPlayback | null;
      queue: QueueItem[];
      host_only: boolean;
      version: number;
      voice: VoiceMember[];
    }
  | { type: "PlaybackUpdate"; playback: RoomPlayback | null; version: number }
  | { type: "QueueUpdate"; queue: QueueItem[]; version: number }
  | { type: "HostOnlyChanged"; host_only: boolean; version: number }
  | { type: "ReadyStatus"; queue_item_id: string; ready: string[]; missing: string[] }
  | { type: "MemberJoined"; member: Member }
  | { type: "MemberUpdated"; member: Member }
  | { type: "MemberLeft"; device_id: string }
  | { type: "HostChanged"; host_id: string }
  | { type: "VoiceToken"; token: string; port: number; fingerprint: string; speaker_id: number }
  | { type: "VoiceJoined"; member: VoiceMember }
  | { type: "VoiceLeft"; device_id: string; speaker_id: number }
  | { type: "SpeakingChanged"; device_id: string; speaking: boolean }
  | { type: "MuteChanged"; device_id: string; muted: boolean }
  | { type: "RoomLeft" }
  | { type: "Pong"; client_time_ms: number; server_recv_ms: number; server_send_ms: number }
  | { type: "Error"; code: string; message: string };

/** Evenimentele clientului de rețea (crates/net: NetEvent, tag "kind"). */
export type NetEvent =
  | { kind: "Status"; status: ConnectionStatus }
  | { kind: "Identity"; device_id: string; device_token: string }
  | { kind: "Server"; message: ServerMessage };

export interface Profile {
  display_name: string | null;
  server_url: string;
  needs_setup: boolean; // arată pașii de la prima pornire
}

export const netApi = {
  getProfile: () => invoke<Profile>("get_profile"),
  setOnboarded: (done: boolean) => invoke<void>("set_onboarded", { done }),
  setDisplayName: (name: string) => invoke<void>("set_display_name", { name }),
  setServerUrl: (url: string) => invoke<void>("set_server_url", { url }),
  createRoom: () => invoke<void>("create_room"),
  joinRoom: (code: string) => invoke<void>("join_room", { code }),
  leaveRoom: () => invoke<void>("leave_room"),
  getConnectionStatus: () => invoke<ConnectionStatus | null>("get_connection_status"),
  getRoom: () => invoke<RoomView | null>("get_room"),
  getLocalStatus: () => invoke<LocalStatus | null>("get_local_status"),

  // Redarea comună (cererile pleacă la server; versiunea o pune clientul Rust).
  play: (queueItemId: string | null = null) => invoke<void>("room_play", { queueItemId }),
  pause: () => invoke<void>("room_pause"),
  resume: () => invoke<void>("room_resume"),
  seek: (positionMs: number) => invoke<void>("room_seek", { positionMs: Math.round(positionMs) }),
  skip: () => invoke<void>("room_skip"),
  add: (trackId: string, playNow = false) => invoke<void>("room_add", { trackId, playNow }),
  remove: (queueItemId: string) => invoke<void>("room_remove", { queueItemId }),
  move: (queueItemId: string, toIndex: number) => invoke<void>("room_move", { queueItemId, toIndex }),
  setHostOnly: (hostOnly: boolean) => invoke<void>("room_set_host_only", { hostOnly }),

  subscribe(onEvent: (e: NetEvent) => void) {
    const channel = new Channel<NetEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("subscribe_room", { channel });
  },
};

/** Adresa scrisă de om -> URL complet: "100.64.0.7" -> "ws://100.64.0.7:8080/ws". */
export function normalizeServerUrl(input: string): string | null {
  const text = input.trim();
  if (!text) return null;
  try {
    const url = new URL(/^wss?:\/\//.test(text) ? text : `ws://${text}`);
    if (!url.hostname) return null;
    // Portul implicit al serverului Natrix; la wss:// rămâne cel standard (443).
    if (!url.port && url.protocol === "ws:") url.port = "8080";
    return `${url.protocol}//${url.host}/ws`;
  } catch {
    return null;
  }
}

/** Normalizează un cod scris de om ("k7m-pq2" -> "K7MPQ2"); null dacă e invalid. */
export function normalizeCode(input: string): string | null {
  const code = input.replace(/[\s-]/g, "").toUpperCase();
  return /^[ABCDEFGHJKLMNPQRSTUVWXYZ23456789]{6}$/.test(code) ? code : null;
}
