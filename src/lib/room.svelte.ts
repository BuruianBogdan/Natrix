// Starea reactivă pentru camere și conexiune. Sursa de adevăr e în Rust
// (crates/net + src-tauri/src/room.rs); aici oglindim ce primim.
import {
  netApi,
  type ConnectionStatus,
  type NetEvent,
  type Profile,
  type RoomView,
  type ServerMessage,
} from "./net";

class RoomStore {
  profile = $state<Profile | null>(null);
  status = $state<ConnectionStatus | null>(null);
  room = $state<RoomView | null>(null);
  error = $state<string | null>(null);
  private errorTimer: ReturnType<typeof setTimeout> | undefined;

  /** ID-ul meu public (după ce serverul ne-a identificat). */
  get myId() {
    return this.status?.device_id ?? null;
  }

  get amHost() {
    return !!this.room && this.room.host_id === this.myId;
  }

  async init() {
    await netApi.subscribe((e) => this.onEvent(e));
    this.profile = await netApi.getProfile();
    this.status = await netApi.getConnectionStatus();
    this.room = await netApi.getRoom();
  }

  async setName(name: string) {
    await netApi.setDisplayName(name);
    this.profile = await netApi.getProfile();
    // Prima setare pornește conexiunea; citim starea inițială.
    this.status ??= await netApi.getConnectionStatus();
  }

  async create() {
    await this.run(netApi.createRoom());
  }

  async join(code: string) {
    await this.run(netApi.joinRoom(code));
  }

  async leave() {
    await this.run(netApi.leaveRoom());
  }

  private async run(p: Promise<void>) {
    try {
      await p;
    } catch (e) {
      this.showError(String(e));
    }
  }

  showError(message: string) {
    this.error = message;
    clearTimeout(this.errorTimer);
    this.errorTimer = setTimeout(() => (this.error = null), 5000);
  }

  private onEvent(e: NetEvent) {
    switch (e.kind) {
      case "Status":
        this.status = e.status;
        if (!e.status.room) this.room = null;
        break;
      case "Identity":
        break;
      case "Server":
        this.onServer(e.message);
        break;
    }
  }

  private onServer(m: ServerMessage) {
    const r = this.room;
    switch (m.type) {
      case "RoomJoined":
        this.room = { code: m.code, members: m.members, host_id: m.host_id, playback: m.playback };
        break;
      case "RoomLeft":
        this.room = null;
        break;
      case "MemberJoined":
        if (r) r.members.push(m.member);
        break;
      case "MemberUpdated":
        if (r) r.members = r.members.map((x) => (x.device_id === m.member.device_id ? m.member : x));
        break;
      case "MemberLeft":
        if (r) r.members = r.members.filter((x) => x.device_id !== m.device_id);
        break;
      case "HostChanged":
        if (r) r.host_id = m.host_id;
        break;
      case "Error":
        this.showError(m.message);
        break;
    }
  }
}

export const rooms = new RoomStore();
