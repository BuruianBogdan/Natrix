// Starea bibliotecii, comună ecranului Bibliotecă și primei porniri:
// piesele, scanarea în curs și adăugarea unui folder.
import { listen } from "@tauri-apps/api/event";
import { open } from "@tauri-apps/plugin-dialog";
import { api, type LibraryTrack, type ScanReport } from "./api";
import { player } from "./player.svelte";
import { rooms } from "./room.svelte";

class LibraryStore {
  /** Toate piesele (necăutate). */
  all = $state.raw<LibraryTrack[]>([]);
  /** Piesele care se potrivesc cu `query`. */
  tracks = $state.raw<LibraryTrack[]>([]);
  query = $state("");
  /** `false` până la prima citire, ca să nu arătăm „e gol" o clipă. */
  loaded = $state(false);
  scan = $state<{ done: number; total: number } | null>(null);

  async init() {
    await listen<{ done: number; total: number }>("library://scan-progress", (e) => (this.scan = e.payload));
    await listen<ScanReport>("library://updated", (e) => {
      this.scan = null;
      this.reload();
      if (e.payload.failed > 0) {
        rooms.showError(`${e.payload.failed} fișiere nu au putut fi citite (stricate sau protejate).`);
      }
    });
    await this.reload();
  }

  async reload() {
    try {
      this.all = await api.getLibrary();
      // Ținem minte toate piesele pentru player (titlu după track_id).
      player.setTracks(this.all);
      this.tracks = this.query.trim() ? await api.searchLibrary(this.query) : this.all;
    } catch (e) {
      rooms.showError(`Nu pot citi biblioteca: ${e}`);
    }
    this.loaded = true;
  }

  async addFolder() {
    const path = await open({ directory: true, title: "Alege folderul cu muzică" });
    if (typeof path !== "string") return;
    this.scan = { done: 0, total: 0 };
    try {
      await api.addFolder(path);
    } catch (e) {
      this.scan = null;
      rooms.showError(`Nu pot adăuga folderul: ${e}`);
    }
  }
}

export const library = new LibraryStore();
