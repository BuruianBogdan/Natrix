// Starea ferestrelor comune mai multor ecrane.
export type SettingsTab = "voice" | "output";

class UiStore {
  /** Fila deschisă în „Setări audio" (`null` = fereastra e închisă). */
  settings = $state<SettingsTab | null>(null);
}

export const ui = new UiStore();
