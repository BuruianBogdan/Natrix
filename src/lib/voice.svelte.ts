// Starea reactivă a vocii pe acest calculator. Cine e în voce și cine
// vorbește se află în `rooms.room.voice` (vine de la server).
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

/** crates/voice: VoiceStatus */
export interface VoiceStatus {
  state: "Off" | "Connecting" | "Connected";
  muted: boolean;
  mode: "vad" | "ptt";
  error: string | null;
  mic_error: string | null;
}

/** src-tauri/src/settings.rs: VoiceSettings */
export interface VoiceSettings {
  mode: "vad" | "ptt";
  threshold_db: number;
  ptt_key: string; // KeyboardEvent.code
  input_device: string | null;
}

/** crates/voice: VoiceStats */
export interface VoiceStats {
  sent_bytes: number;
  sent_datagrams: number;
  received_bytes: number;
  received_datagrams: number;
  rtt_ms: number;
  voice_received: number;
  voice_recovered: number;
  voice_concealed: number;
  voice_late: number;
  buffer_ms: number;
}

export interface MicLevel {
  level_db: number;
  transmitting: boolean;
}

class VoiceStore {
  status = $state<VoiceStatus | null>(null);
  settings = $state<VoiceSettings | null>(null);
  private pressed = false;

  get active() {
    return !!this.status && this.status.state !== "Off";
  }

  get connected() {
    return this.status?.state === "Connected";
  }

  async init() {
    await listen<VoiceStatus>("voice://status", (e) => (this.status = e.payload));
    this.status = await invoke<VoiceStatus>("get_voice_status");
    this.settings = await invoke<VoiceSettings>("get_voice_settings");
  }

  join = () => invoke<void>("voice_join");
  leave = () => invoke<void>("voice_leave");
  toggleMute = () => invoke<void>("voice_set_muted", { muted: !this.status?.muted });
  level = () => invoke<MicLevel>("voice_level");
  stats = () => invoke<VoiceStats | null>("get_voice_stats");
  inputDevices = () => invoke<string[]>("list_input_devices");

  /** Schimbă o parte din setări; se aplică și se salvează imediat. */
  async update(change: Partial<VoiceSettings>) {
    if (!this.settings) return;
    this.settings = { ...this.settings, ...change };
    await invoke<void>("set_voice_settings", { settings: this.settings });
  }

  private ptt(pressed: boolean) {
    if (pressed === this.pressed) return;
    this.pressed = pressed;
    invoke<void>("voice_ptt", { pressed });
  }

  /** Tastatura, cât fereastra e în față. `true` = tasta a fost a noastră. */
  onKey(e: KeyboardEvent, down: boolean): boolean {
    if (!this.active || this.settings?.mode !== "ptt" || e.code !== this.settings.ptt_key) return false;
    this.ptt(down);
    return true;
  }

  /** Fereastra a pierdut focusul: nu mai aflăm când se ridică tasta. */
  release() {
    this.ptt(false);
  }
}

export const voice = new VoiceStore();

/** "KeyV" -> "V", "ControlLeft" -> "Control stânga" */
export function keyLabel(code: string): string {
  return code
    .replace(/^(Key|Digit)/, "")
    .replace(/Left$/, " stânga")
    .replace(/Right$/, " dreapta");
}
