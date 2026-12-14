// Starea ferestrelor comune mai multor ecrane.
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";

export type SettingsTab = "voice" | "output" | "shortcuts" | "overlay" | "background" | "about";
export type Screen = "library" | "rooms";

class UiStore {
  /** Fila deschisă în „Setări" (`null` = fereastra e închisă). */
  settings = $state<SettingsTab | null>(null);
  screen = $state<Screen>("library");
  /** Fereastra se vede. Cât e `false`, nimic nu are voie să deseneze sau să
   *  ceară date periodic: Rust oricum nu mai trimite (vezi src-tauri/window.rs). */
  awake = $state(true);

  /** `onWake` reface starea pierdută cât fereastra a fost ascunsă. */
  async init(onWake: () => void) {
    const apply = (low: boolean) => {
      const woke = !low && !this.awake;
      this.awake = !low;
      // Animațiile CSS se opresc din aceeași clasă (vezi +page.svelte).
      document.documentElement.classList.toggle("asleep", low);
      if (woke) onWake();
    };
    await listen<boolean>("ui://power", (e) => apply(e.payload));
    await listen<Screen>("ui://screen", (e) => (this.screen = e.payload));
    const report = async () => apply(await invoke<boolean>("set_ui_visible", { visible: !document.hidden }));
    document.addEventListener("visibilitychange", report);
    await report();
  }
}

export const ui = new UiStore();
