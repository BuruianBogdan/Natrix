// Tipurile și apelurile pentru camere și conexiunea cu serverul.
// Oglindesc structurile serde din crates/protocol și crates/net.
import { Channel, invoke } from "@tauri-apps/api/core";

export interface Member {
  device_id: string;
  name: string;
  connected: boolean; // false = deconectat, dar încă în perioada de grație (60 s)
}

/** Ancora de redare a camerei (crates/protocol: RoomPlayback). */
export interface RoomPlayback {
  track_id: string;
  queue_item_id: string;
  position_ms: number;
  at_server_ms: number; // ceasul serverului
  paused: boolean;
  version: number;
}

export interface RoomView {
  code: string;
  members: Member[];
  host_id: string;
  playback: RoomPlayback | null;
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
  | { type: "RoomJoined"; code: string; members: Member[]; host_id: string; playback: RoomPlayback | null }
  | { type: "MemberJoined"; member: Member }
  | { type: "MemberUpdated"; member: Member }
  | { type: "MemberLeft"; device_id: string }
  | { type: "HostChanged"; host_id: string }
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
}

export const netApi = {
  getProfile: () => invoke<Profile>("get_profile"),
  setDisplayName: (name: string) => invoke<void>("set_display_name", { name }),
  setServerUrl: (url: string) => invoke<void>("set_server_url", { url }),
  createRoom: () => invoke<void>("create_room"),
  joinRoom: (code: string) => invoke<void>("join_room", { code }),
  leaveRoom: () => invoke<void>("leave_room"),
  getConnectionStatus: () => invoke<ConnectionStatus | null>("get_connection_status"),
  getRoom: () => invoke<RoomView | null>("get_room"),

  subscribe(onEvent: (e: NetEvent) => void) {
    const channel = new Channel<NetEvent>();
    channel.onmessage = onEvent;
    return invoke<void>("subscribe_room", { channel });
  },
};

/** Normalizează un cod scris de om ("k7m-pq2" -> "K7MPQ2"); null dacă e invalid. */
export function normalizeCode(input: string): string | null {
  const code = input.replace(/[\s-]/g, "").toUpperCase();
  return /^[ABCDEFGHJKLMNPQRSTUVWXYZ23456789]{6}$/.test(code) ? code : null;
}
