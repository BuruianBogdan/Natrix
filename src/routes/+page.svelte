<script lang="ts">
  // Pagina principală (Faza 0): doar verifică legătura UI -> nucleul Rust.
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";

  let version = $state("…");
  let player = $state("…");

  onMount(async () => {
    version = await invoke<string>("core_version");
    const s = await invoke<{ state: string }>("player_state");
    player = s.state;
  });
</script>

<svelte:head>
  <title>Canario</title>
</svelte:head>

<main>
  <h1>🐤 Canario</h1>
  <p>Muzică sincronizată cu prietenii + voice chat ușor.</p>
  <p class="muted">Nucleu v{version} · player: {player}</p>
</main>

<style>
  :global(body) {
    margin: 0;
    font-family: system-ui, -apple-system, sans-serif;
    background: #111418;
    color: #f2f2f2;
  }
  main {
    min-height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 0.25rem;
  }
  h1 { font-size: 3rem; margin: 0; color: #ffd23f; }
  .muted { opacity: 0.6; font-size: 0.9rem; }
</style>
