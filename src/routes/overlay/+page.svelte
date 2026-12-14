<script lang="ts">
  // Conținutul ferestrei de overlay (src-tauri/src/overlay.rs). Fără animații
  // și fără cronometre: redesenează doar când Rust trimite ceva nou.
  import { onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { desktopApi, type OverlayView } from "$lib/desktop";

  let view = $state<OverlayView | null>(null);

  onMount(async () => {
    await listen<OverlayView>("overlay://view", (e) => (view = e.payload));
    view ??= await desktopApi.overlayView();
  });
</script>

{#if view}
  <main
    class:right={view.right}
    class:bottom={view.bottom}
    class:center={view.center}
    style:font-size="{14 * view.scale}px"
    style:opacity={view.opacity}
  >
    {#if view.track}
      <div class="track">
        <span class="title">{view.track.title}</span>
        {#if view.track.artist}<span class="artist">{view.track.artist}</span>{/if}
      </div>
    {/if}
    {#each view.speakers.slice(0, 5) as name, i (i)}
      <div class="speaker"><span class="dot"></span>{name}</div>
    {/each}
  </main>
{/if}

<style>
  :global(html),
  :global(body) {
    margin: 0;
    background: transparent;
    overflow: hidden;
    font-family: system-ui, -apple-system, "Segoe UI", sans-serif;
    user-select: none;
    cursor: default;
  }
  main {
    height: 100vh;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.4em;
    color: #e4efe9;
  }
  .right {
    align-items: flex-end;
  }
  .center {
    align-items: center;
  }
  .bottom {
    flex-direction: column-reverse;
  }
  .track,
  .speaker {
    max-width: 100%;
    box-sizing: border-box;
    padding: 0.4em 0.75em;
    background: #0d181a;
    border-radius: 0.6em;
  }
  .track {
    display: flex;
    flex-direction: column;
    border-left: 0.2em solid #c0a060;
  }
  .title,
  .artist {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .title {
    font-weight: 600;
  }
  .artist {
    font-size: 0.85em;
    color: #85a39a;
  }
  .speaker {
    display: flex;
    align-items: center;
    gap: 0.5em;
  }
  .dot {
    width: 0.6em;
    height: 0.6em;
    border-radius: 50%;
    background: #4fc28a;
  }
</style>
