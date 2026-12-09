<script lang="ts">
  // Ecranul principal: biblioteca sus, player-ul jos.
  import { onMount } from "svelte";
  import LibraryView from "$lib/LibraryView.svelte";
  import PlayerBar from "$lib/PlayerBar.svelte";
  import { player } from "$lib/player.svelte";
  import Logo from "$lib/Logo.svelte";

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
  <div class="main">
    <aside class="sidebar">
      <div class="brand">
        <Logo size={42} />
        <div>
          <div class="name">Natrix</div>
          <div class="tagline">ascultă împreună</div>
        </div>
      </div>
      <nav>
        <span class="nav-item active">Bibliotecă</span>
        <span class="nav-item soon" title="Vine în Faza 2">Camere</span>
        <span class="nav-item soon" title="Vine în Faza 5">Voce</span>
      </nav>
    </aside>
    <LibraryView />
  </div>
  <PlayerBar />
</div>

<style>
  /* Tema „Natrix”: verde-măsliniu întunecat ca solzii șarpelui de apă,
     cu galbenul gulerului lui drept culoare de accent. Toate culorile stau
     în variabile CSS, folosite de toate componentele. */
  :global(:root) {
    --bg: #0d1410;
    --panel: #121b15;
    --hover: #18241b;
    --selected: #1f3024;
    --border: #223126;
    --text: #e6eee2;
    --muted: #84957f;
    --green: #6f9f55;
    --green-dark: #3d5c30;
    --accent: #ead04f;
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
  .main {
    flex: 1;
    display: flex;
    min-height: 0;
  }
  .sidebar {
    width: 200px;
    flex-shrink: 0;
    padding: 1.25rem 1rem;
    border-right: 1px solid var(--border);
    /* model discret de solzi, din gradienți CSS (fără imagini) */
    background-color: var(--panel);
    background-image: radial-gradient(circle at 50% 0%, transparent 62%, #ffffff06 63%, transparent 70%);
    background-size: 18px 12px;
  }
  .brand {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-bottom: 2rem;
  }
  .name {
    font-size: 1.35rem;
    font-weight: 700;
    letter-spacing: 0.02em;
  }
  .tagline {
    font-size: 0.75rem;
    color: var(--muted);
  }
  nav {
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  .nav-item {
    padding: 0.5rem 0.75rem;
    border-radius: 6px;
    font-size: 0.95rem;
    color: var(--muted);
  }
  .nav-item.active {
    color: var(--text);
    background: var(--selected);
    box-shadow: inset 3px 0 0 var(--accent);
  }
  .nav-item.soon {
    opacity: 0.45;
  }
</style>
