// Starea reactivă pentru camere și conexiune. Sursa de adevăr e în Rust
// (crates/net + src-tauri/src/room.rs); aici oglindim ce primim.
import { listen } from "@tauri-apps/api/event";
import {
  netApi,
  type ConnectionStatus,
  type LocalStatus,
  type NetEvent,
  type Profile,
  type QueueItem,
  type RoomView,
  type ServerMessage,
} from "./net";

class RoomStore {
  profile = $state<Profile | null>(null);
  status = $state<ConnectionStatus | null>(null);
  room = $state<RoomView | null>(null);
  error = $state<string | null>(null);
  /** Ce lipsește din biblioteca mea / ce piesă locală corespunde (din Rust). */
  local = $state<LocalStatus>({ missing: [], local_ids: {} });
  /** Cine a confirmat piesa curentă în starea Waiting. */
  /** Cod primit printr-un link cât eram în altă cameră: întrebăm întâi. */
  invite = $state<string | null>(null);
  readiness = $state<{ item: string; ready: string[]; missing: string[] } | null>(null);
  /** Am cerut o cameră și așteptăm răspunsul serverului. */
  pending = $state<"create" | "join" | null>(null);
  private pendingTimer: ReturnType<typeof setTimeout> | undefined;
  private errorTimer: ReturnType<typeof setTimeout> | undefined;

  get inRoom() {
    return this.room !== null;
  }

  /** Pot controla redarea? (Nu, dacă host-ul a activat „Doar eu controlez”.) */
  get canControl() {
    return !!this.room && (!this.room.host_only || this.amHost);
  }

  get playback() {
    return this.room?.playback ?? null;
  }

  /** Elementul de coadă care se redă (sau se încarcă) acum. */
  get currentItem(): QueueItem | null {
    const p = this.playback;
    return p ? (this.room?.queue.find((q) => q.id === p.queue_item_id) ?? null) : null;
  }

  isMissing(queueItemId: string) {
    return this.local.missing.includes(queueItemId);
  }

  /** Starea de voce a unui membru (`undefined` = nu e în voce). */
  voiceOf(deviceId: string) {
    return this.room?.voice.find((v) => v.device_id === deviceId);
  }

  /** ID-ul meu public (după ce serverul ne-a identificat). */
  get myId() {
    return this.status?.device_id ?? null;
  }

  get amHost() {
    return !!this.room && this.room.host_id === this.myId;
  }

  async init() {
    await listen<LocalStatus>("room://local", (e) => (this.local = e.payload));
    await listen<string>("room://invite", (e) => (this.invite = e.payload));
    await listen<string>("ui://error", (e) => this.showError(e.payload));
    await netApi.subscribe((e) => this.onEvent(e));
    this.profile = await netApi.getProfile();
    await this.refresh();
  }

  /** Recitește starea din Rust (la pornire și când fereastra redevine vizibilă). */
  async refresh() {
    this.status = await netApi.getConnectionStatus();
    this.room = await netApi.getRoom();
    this.local = (await netApi.getLocalStatus()) ?? this.local;
    this.readiness = null;
  }

  async setName(name: string) {
    await netApi.setDisplayName(name);
    this.profile = await netApi.getProfile();
    // Prima setare pornește conexiunea; citim starea inițială.
    this.status ??= await netApi.getConnectionStatus();
  }

  /** Schimbă serverul (conexiunea repornește). */
  async setServer(url: string) {
    await this.run(netApi.setServerUrl(url));
    this.profile = await netApi.getProfile();
    // Conexiunea e nouă: starea celei vechi nu mai spune nimic.
    await this.refresh();
  }

  async create() {
    this.wait("create");
    await this.run(netApi.createRoom());
  }

  async join(code: string) {
    this.wait("join");
    await this.run(netApi.joinRoom(code));
  }

  private wait(what: "create" | "join") {
    this.pending = what;
    clearTimeout(this.pendingTimer);
    this.pendingTimer = setTimeout(() => {
      if (this.pending) this.showError("Serverul nu răspunde. Încearcă din nou.");
    }, 8000);
  }

  private settled() {
    this.pending = null;
    clearTimeout(this.pendingTimer);
  }

  async finishSetup() {
    await this.run(netApi.setOnboarded(true));
    this.profile = await netApi.getProfile();
  }

  async redoSetup() {
    await this.run(netApi.setOnboarded(false));
    this.profile = await netApi.getProfile();
  }

  async leave() {
    await this.run(netApi.leaveRoom());
  }

  /** Rulează o cerere către cameră; erorile apar ca mesaj scurt. */
  async request(p: Promise<void>) {
    await this.run(p);
  }

  private async run(p: Promise<void>) {
    try {
      await p;
    } catch (e) {
      this.showError(String(e));
    }
  }

  showError(message: string) {
    this.settled();
    this.error = message;
    clearTimeout(this.errorTimer);
    this.errorTimer = setTimeout(() => (this.error = null), 7000);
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
        this.settled();
        this.room = {
          code: m.code,
          members: m.members,
          host_id: m.host_id,
          playback: m.playback,
          queue: m.queue,
          host_only: m.host_only,
          version: m.version,
          voice: m.voice,
        };
        this.readiness = null;
        break;
      case "RoomLeft":
        this.room = null;
        this.readiness = null;
        break;
      case "PlaybackUpdate":
        if (r) {
          r.playback = m.playback;
          r.version = m.version;
        }
        if (!m.playback?.waiting) this.readiness = null;
        break;
      case "QueueUpdate":
        if (r) {
          r.queue = m.queue;
          r.version = m.version;
        }
        break;
      case "HostOnlyChanged":
        if (r) {
          r.host_only = m.host_only;
          r.version = m.version;
        }
        break;
      case "ReadyStatus":
        this.readiness = { item: m.queue_item_id, ready: m.ready, missing: m.missing };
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
      case "VoiceJoined":
        if (r) r.voice = [...r.voice.filter((v) => v.device_id !== m.member.device_id), m.member];
        break;
      case "VoiceLeft":
        if (r) r.voice = r.voice.filter((v) => v.device_id !== m.device_id);
        break;
      case "SpeakingChanged": {
        const v = this.voiceOf(m.device_id);
        if (v) v.speaking = m.speaking;
        break;
      }
      case "MuteChanged": {
        const v = this.voiceOf(m.device_id);
        if (v) v.muted = m.muted;
        break;
      }
      case "HostChanged":
        if (r) r.host_id = m.host_id;
        break;
      case "Error":
        // O cerere pe o stare veche: starea nouă a venit deja, doar anunțăm.
        this.showError(m.code === "StaleVersion" ? "Altcineva a schimbat redarea chiar atunci. Încearcă din nou." : m.message);
        break;
    }
  }
}

export const rooms = new RoomStore();
