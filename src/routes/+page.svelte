<script lang="ts">
  // Ecranul principal: biblioteca sus, player-ul jos.
  import { onMount } from "svelte";
  import LibraryView from "$lib/LibraryView.svelte";
  import PlayerBar from "$lib/PlayerBar.svelte";
  import { player } from "$lib/player.svelte";

  onMount(() => {
    player.init();
  });

  // Space = play/pauză, dar nu când scrii într-un câmp de text.
  function onKey(e: KeyboardEvent) {
    const el = e.target as HTMLElement;
    if (e.code !== "Space" || el.tagName === "INPUT" || el.tagName === "TEXTAREA") return;
    e.preventDefault();
    player.togglePlay();
  }
</script>

<svelte:window onkeydown={onKey} />

<div class="app">
  <LibraryView />
  <PlayerBar />
</div>

<style>
  /* Tema întunecată: culorile stau în variabile CSS, folosite de toate componentele. */
  :global(:root) {
    --bg: #111418;
    --panel: #181c22;
    --hover: #1f242c;
    --selected: #262d37;
    --border: #262b33;
    --text: #eef0f3;
    --muted: #8a93a0;
    --accent: #ffd23f;
    color-scheme: dark;
  }
  :global(body) {
    margin: 0;
    background: var(--bg);
    color: var(--text);
    font-family: system-ui, -apple-system, "Segoe UI", sans-serif;
    overflow: hidden;
  }
  :global(.muted) {
    color: var(--muted);
  }
  :global(button) {
    font: inherit;
    color: inherit;
    border: none;
    cursor: pointer;
  }
  :global(button:disabled) {
    opacity: 0.35;
    cursor: default;
  }
  :global(button.primary) {
    background: var(--accent);
    color: #1a1a1a;
    font-weight: 600;
    padding: 0.5rem 0.9rem;
    border-radius: 999px;
  }
  :global(button.icon) {
    background: transparent;
    font-size: 1.1rem;
    padding: 0.25rem 0.5rem;
    border-radius: 6px;
  }
  :global(button.icon:hover:not(:disabled)) {
    color: var(--accent);
  }
  :global(input[type="search"]) {
    background: var(--hover);
    border: 1px solid var(--border);
    border-radius: 999px;
    padding: 0.45rem 0.9rem;
    color: var(--text);
    font: inherit;
    outline: none;
  }
  :global(input[type="search"]:focus) {
    border-color: var(--accent);
  }
  :global(input[type="range"]) {
    accent-color: var(--accent);
  }
  .app {
    height: 100vh;
    display: flex;
    flex-direction: column;
  }
</style>
