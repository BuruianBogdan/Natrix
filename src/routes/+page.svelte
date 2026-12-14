<script lang="ts">
  // Ecranul principal: bara laterală, ecranul curent și player-ul jos.
  import { onMount } from "svelte";
  import AudioSettings from "$lib/AudioSettings.svelte";
  import ConnectionBadge from "$lib/ConnectionBadge.svelte";
  import DebugPanel from "$lib/DebugPanel.svelte";
  import { library } from "$lib/library.svelte";
  import LibraryView from "$lib/LibraryView.svelte";
  import Logo from "$lib/Logo.svelte";
  import NameDialog from "$lib/NameDialog.svelte";
  import Onboarding from "$lib/Onboarding.svelte";
  import PlayerBar from "$lib/PlayerBar.svelte";
  import RoomsView from "$lib/RoomsView.svelte";
  import { player } from "$lib/player.svelte";
  import { rooms } from "$lib/room.svelte";
  import { ui } from "$lib/ui.svelte";
  import { voice } from "$lib/voice.svelte";

  let ready = $state(false);
  let editingName = $state(false);
  let showDebug = $state(false);
  /** Prima pornire: pașii de configurare, înainte de orice. */
  let setup = $derived(ready && !!rooms.profile?.needs_setup);

  onMount(async () => {
    await player.init();
    await rooms.init();
    await voice.init();
    await library.init();
    await ui.init(() => {
      rooms.refresh();
      voice.refresh();
    });
    ready = true;
  });

  // Am intrat într-o cameră (și printr-un link): o arătăm.
  let roomCode = $derived(rooms.room?.code);
  $effect(() => {
    if (roomCode) ui.screen = "rooms";
  });

  function acceptInvite() {
    if (rooms.invite) rooms.join(rooms.invite);
    rooms.invite = null;
  }

  // Space = play/pauză, dar nu când scrii într-un câmp de text.
  // Ctrl/Cmd+Shift+D = ecranul de Debug (ascuns).
  function onKey(e: KeyboardEvent) {
    if ((e.ctrlKey || e.metaKey) && e.shiftKey && e.code === "KeyD") {
      e.preventDefault();
      showDebug = !showDebug;
      return;
    }
    const el = e.target as HTMLElement;
    const typing = el.tagName === "TEXTAREA" || (el instanceof HTMLInputElement && !["range", "checkbox"].includes(el.type));
    // PTT merge oriunde nu scrii (și cu setările deschise sau un slider activ).
    if (!typing && voice.onKey(e, true)) {
      e.preventDefault();
      return;
    }
    if (setup || ui.settings || el.tagName === "INPUT" || typing) return;
    if (e.code !== "Space") return;
    e.preventDefault();
    player.togglePlay();
  }
</script>

<svelte:window onkeydown={onKey} onkeyup={(e) => voice.onKey(e, false)} onblur={() => voice.release()} />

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
        <button class="nav-item" class:active={ui.screen === "library"} onclick={() => (ui.screen = "library")}>
          Bibliotecă
        </button>
        <button class="nav-item" class:active={ui.screen === "rooms"} onclick={() => (ui.screen = "rooms")}>
          Camere
          {#if rooms.room}<span class="pill">{rooms.room.members.length}</span>{/if}
        </button>
        <button class="nav-item" onclick={() => (ui.settings = "output")}>Setări</button>
      </nav>
      <div class="me">
        <button class="me-name" title="Schimbă numele" onclick={() => (editingName = true)}>
          {rooms.profile?.display_name ?? "…"}
        </button>
        <ConnectionBadge />
      </div>
    </aside>
    {#if ui.screen === "library"}
      <LibraryView />
    {:else}
      <RoomsView />
    {/if}
  </div>
  <PlayerBar />
</div>

{#if ui.settings}
  <AudioSettings onclose={() => (ui.settings = null)} />
{/if}

{#if showDebug}
  <DebugPanel onclose={() => (showDebug = false)} />
{/if}

{#if editingName}
  <NameDialog onclose={() => (editingName = false)} />
{/if}

{#if setup}
  <Onboarding />
{/if}

{#if rooms.invite && rooms.room}
  <div class="backdrop">
    <div class="invite" role="alertdialog" aria-label="Invitație în altă cameră">
      <p>Ai deschis un link către camera <b>{rooms.invite}</b>. Ieși din camera {rooms.room.code} și intri acolo?</p>
      <div>
        <button class="ghost" onclick={() => (rooms.invite = null)}>Rămân aici</button>
        <button class="primary" onclick={acceptInvite}>Intră în {rooms.invite}</button>
      </div>
    </div>
  </div>
{/if}

{#if rooms.error}
  <div class="toast" role="alert">{rooms.error}</div>
{/if}

<style>
  /* Tema „Natrix”, copiată din logo: fundal verde-petrol închis (de la
     #203d39 sus la #0d181a jos), șarpele verde-smarald, inelul și dungile
     aurii, limba roșie. Toate culorile stau în variabile CSS, folosite de
     toate componentele. */
  :global(:root) {
    --bg: #0d181a;
    --bg-top: #203d39;
    --panel: #122222;
    --hover: #18302b;
    --selected: #1f3532;
    --border: #284a44;
    --border-strong: #335c56;
    --text: #e4efe9;
    --muted: #85a39a;
    --green: #30a070;
    --green-light: #4fc28a;
    --green-dark: #207858;
    --accent: #c0a060;
    --accent-light: #d8bd7c;
    --danger: #c8434c;
    --danger-bg: #3a1a1d;
    --danger-text: #f0a7ac;
    --overlay: #081011cc;
    color-scheme: dark;
  }
  :global(body) {
    margin: 0;
    /* Gradientul din logo: mai luminos sus-stânga, mai închis jos-dreapta. */
    background: radial-gradient(120% 90% at 0% 0%, var(--bg-top) 0%, var(--bg) 60%) fixed;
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
    color: var(--bg);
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
  /* Arată ca un link, dar face ceva în aplicație. */
  :global(button.link) {
    padding: 0;
    background: none;
    color: var(--accent);
    text-decoration: underline;
  }
  :global(:focus-visible) {
    outline: 2px solid var(--accent);
    outline-offset: 2px;
  }
  :global(::selection) {
    background: var(--green-dark);
    color: var(--text);
  }
  :global(*) {
    scrollbar-color: var(--border-strong) transparent;
  }
  :global(progress) {
    width: 100%;
    height: 6px;
    accent-color: var(--green);
  }
  :global(select) {
    background: var(--hover);
    border: 1px solid var(--border);
    border-radius: 8px;
    color: var(--text);
    padding: 0.45rem 0.6rem;
    font: inherit;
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
  .nav-item:not(.active):hover {
    color: var(--text);
    background: var(--hover);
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
  /* Fereastra nu se vede: nicio animație (vezi ui.svelte.ts). */
  :global(.asleep *) {
    animation-play-state: paused !important;
    transition: none !important;
  }
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--overlay);
    display: grid;
    place-items: center;
    z-index: 15;
  }
  .invite {
    width: 360px;
    padding: 1.25rem 1.5rem;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 14px;
  }
  .invite p {
    margin: 0 0 1rem;
  }
  .invite div {
    display: flex;
    justify-content: flex-end;
    gap: 0.5rem;
  }
  .toast {
    position: fixed;
    top: 1rem;
    left: 50%;
    transform: translateX(-50%);
    background: var(--danger-bg);
    color: var(--danger-text);
    border: 1px solid var(--danger);
    padding: 0.55rem 1rem;
    border-radius: 8px;
    font-size: 0.85rem;
    max-width: min(560px, 80vw);
    z-index: 20;
  }
</style>
