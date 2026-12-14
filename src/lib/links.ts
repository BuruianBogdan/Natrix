// Invitații și pagini externe (src-tauri/src/links.rs). Interfața nu poate
// deschide orice adresă, ci doar paginile știute de Rust.
import { invoke } from "@tauri-apps/api/core";
import { rooms } from "./room.svelte";

export interface Invite {
  link: string;
  /** `path` e pentru un `<path>` într-un viewBox de `size` × `size`. */
  qr: { size: number; path: string } | null;
}

export const getInvite = (code: string) => invoke<Invite>("invite", { code });

export async function openPage(page: "repo" | "issues" | "tailscale" | "mic_permission") {
  try {
    await invoke<void>("open_page", { page });
  } catch (e) {
    rooms.showError(String(e));
  }
}
