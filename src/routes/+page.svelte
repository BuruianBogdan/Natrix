<script lang="ts">
  // Ecranul principal: bara laterală, ecranul curent și player-ul jos.
  import { onMount } from "svelte";
  import AudioSettings from "$lib/AudioSettings.svelte";
  import ConnectionBadge from "$lib/ConnectionBadge.svelte";
  import DebugPanel from "$lib/DebugPanel.svelte";
  import LibraryView from "$lib/LibraryView.svelte";
  import Logo from "$lib/Logo.svelte";
  import NameDialog from "$lib/NameDialog.svelte";
  import PlayerBar from "$lib/PlayerBar.svelte";
  import RoomsView from "$lib/RoomsView.svelte";
  import { player } from "$lib/player.svelte";
  import { rooms } from "$lib/room.svelte";

  type Screen = "library" | "rooms";
  let screen = $state<Screen>("library");
  let ready = $state(false);
  let editingName = $state(false);
  let showSettings = $state(false);
  let showDebug = $state(false);
  // La prima pornire (fără nume salvat) cerem numele înainte de orice.
  let askName = $derived(ready && (!rooms.profile?.display_name || editingName));

  onMount(async () => {
    player.init();
    await rooms.init();
    ready = true;
  });

  // Space = play/pauză, dar nu când scrii într-un câmp de text.
  // Ctrl/Cmd+Shift+D = ecranul de Debug (ascuns).
  function onKey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.code === "KeyD") {
      e.preventDefault();
      showDebug = !showDebug;
      return;
    }
    if (showSettings) return;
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
        <button class="nav-item" class:active={screen === "library"} onclick={() => (screen = "library")}>
          Bibliotecă
        </button>
        <button class="nav-item" class:active={screen === "rooms"} onclick={() => (screen = "rooms")}>
          Camere
          {#if rooms.room}<span class="pill">{rooms.room.members.length}</span>{/if}
        </button>
        <span class="nav-item soon" title="Vine în Faza 5">Voce</span>
        <button class="nav-item" onclick={() => (showSettings = true)}>Setări audio</button>
      </nav>
      <div class="me">
        <button class="me-name" title="Schimbă numele" onclick={() => (editingName = true)}>
          {rooms.profile?.display_name ?? "…"}
        </button>
        <ConnectionBadge />
      </div>
    </aside>
    {#if screen === "library"}
      <LibraryView />
    {:else}
      <RoomsView />
    {/if}
  </div>
  <PlayerBar />
</div>

{#if showSettings}
  <AudioSettings onclose={() => (showSettings = false)} />
{/if}

{#if showDebug}
  <DebugPanel onclose={() => (showDebug = false)} />
{/if}

{#if askName}
  <NameDialog onclose={() => (editingName = false)} />
{/if}

{#if rooms.error}
  <div class="toast">{rooms.error}</div>
{/if}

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
  :global(button.ghost) {
    background: transparent;
    border: 1px solid var(--border);
    padding: 0.45rem 0.9rem;
    border-radius: 999px;
  }
  :global(button.ghost:hover) {
    border-color: var(--green);
  }
  :global(input:not([type])) {
    background: var(--hover);
    border: 1px solid var(--border);
    border-radius: 8px;
    padding: 0.55rem 0.8rem;
    color: var(--text);
    font: inherit;
    outline: none;
  }
  :global(input:not([type]):focus) {
    border-color: var(--accent);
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
    display: flex;
    flex-direction: column;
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
    display: flex;
    align-items: center;
    justify-content: space-between;
    text-align: left;
    background: transparent;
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
  .nav-item:not(.soon):not(.active):hover {
    color: var(--text);
    background: var(--hover);
  }
  .nav-item.soon {
    opacity: 0.45;
  }
  .pill {
    background: var(--green-dark);
    color: var(--text);
    font-size: 0.7rem;
    padding: 0.05rem 0.45rem;
    border-radius: 999px;
  }
  .me {
    margin-top: auto;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding: 0.75rem;
    border-top: 1px solid var(--border);
  }
  .me-name {
    background: transparent;
    padding: 0;
    text-align: left;
    font-weight: 600;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .me-name:hover {
    color: var(--accent);
  }
  .toast {
    position: fixed;
    top: 1rem;
    left: 50%;
    transform: translateX(-50%);
    background: #4a1f1c;
    color: #ffd9d4;
    border: 1px solid #7a2f29;
    padding: 0.55rem 1rem;
    border-radius: 8px;
    font-size: 0.85rem;
    z-index: 20;
  }
</style>
