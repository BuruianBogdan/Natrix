// Tipurile și apelurile pentru scurtături globale, overlay și rularea în
// fundal. Oglindesc src-tauri/src/{shortcuts,overlay,desktop}.rs.
import { invoke } from "@tauri-apps/api/core";

export interface Shortcut {
  action: string;
  label: string;
  chord: string | null; // "Control+Shift+F6"
  error: string | null; // sistemul n-a acceptat-o
}

export type Corner = "top_left" | "top_center" | "top_right" | "bottom_left" | "bottom_right";

export interface OverlayPrefs {
  enabled: boolean;
  corner: Corner;
  scale: number; // 1 = normal
  opacity: number; // 0.2–1
}

export interface DesktopPrefs {
  close_to_tray: boolean;
  notices: { member_joined: boolean; missing_track: boolean };
  overlay: OverlayPrefs;
}

/** Ce desenează overlay-ul (crates/desktop: OverlayView). */
export interface OverlayView {
  track: { title: string; artist: string | null } | null;
  speakers: string[];
  scale: number;
  opacity: number;
  right: boolean;
  bottom: boolean;
  center: boolean;
}

export const desktopApi = {
  shortcuts: () => invoke<Shortcut[]>("get_shortcuts"),
  setShortcut: (action: string, chord: string | null) => invoke<void>("set_shortcut", { action, chord }),
  resetShortcuts: () => invoke<void>("reset_shortcuts"),
  pauseShortcuts: (paused: boolean) => invoke<void>("pause_shortcuts", { paused }),
  get: () => invoke<DesktopPrefs>("get_desktop_settings"),
  set: (settings: DesktopPrefs) => invoke<void>("set_desktop_settings", { settings }),
  autostart: () => invoke<boolean>("get_autostart"),
  setAutostart: (enabled: boolean) => invoke<void>("set_autostart", { enabled }),
  overlayView: () => invoke<OverlayView | null>("get_overlay_view"),
  overlayPreview: (on: boolean) => invoke<void>("overlay_preview", { on }),
};

export const isMac = navigator.userAgent.includes("Mac");

/** Combinația apăsată, în forma din Rust; `null` cât ții doar modificatori. */
export function chordOf(e: KeyboardEvent): string | null {
  if (/^(Control|Shift|Alt|Meta|OS)/.test(e.code)) return null;
  const parts = [e.ctrlKey && "Control", e.altKey && "Alt", e.shiftKey && "Shift", e.metaKey && "Super", e.code];
  return parts.filter(Boolean).join("+");
}

/** "Control+Shift+KeyM" -> "⌃⇧M" pe macOS, "Ctrl + Shift + M" în rest. */
export function chordLabel(chord: string): string {
  const names: Record<string, string> = isMac
    ? { Control: "⌃", Alt: "⌥", Shift: "⇧", Super: "⌘" }
    : { Control: "Ctrl", Super: "Win" };
  const keys: Record<string, string> = {
    ArrowUp: "↑",
    ArrowDown: "↓",
    ArrowLeft: "←",
    ArrowRight: "→",
    Space: "Spațiu",
    NumpadAdd: "Num +",
    NumpadSubtract: "Num −",
    NumpadMultiply: "Num ×",
    NumpadDivide: "Num ÷",
    NumpadDecimal: "Num .",
  };
  const parts = chord.split("+");
  const key = parts.pop()!;
  const label = keys[key] ?? key.replace(/^(Key|Digit)/, "").replace(/^Numpad/, "Num ");
  return [...parts.map((p) => names[p] ?? p), label].join(isMac ? "" : " + ");
}
