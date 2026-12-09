<script lang="ts">
  // Ecranul Bibliotecă: adăugare folder, căutare, listă de piese.
  import { open } from "@tauri-apps/plugin-dialog";
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { api, formatTime, type LibraryTrack, type ScanReport } from "./api";
  import { player } from "./player.svelte";
  import Logo from "./Logo.svelte";
  import { netApi } from "./net";
  import { rooms } from "./room.svelte";

  let tracks = $state<LibraryTrack[]>([]);
  let query = $state("");
  let scan = $state<{ done: number; total: number } | null>(null);
  let selected = $state<string | null>(null);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  async function reload() {
    // Ținem minte toate piesele pentru player (titlu după track_id).
    player.setTracks(await api.getLibrary());
    tracks = await api.searchLibrary(query);
  }

  // Căutare cu „debounce": așteptăm 150 ms după ultima tastă.
  function onSearch() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(reload, 150);
  }

  async function addFolder() {
    const path = await open({ directory: true, title: "Alege un folder cu muzică" });
    if (typeof path === "string") {
      scan = { done: 0, total: 0 };
      await api.addFolder(path);
    }
  }

  onMount(() => {
    reload();
    const unlisten = [
      listen<{ done: number; total: number }>("library://scan-progress", (e) => {
        scan = e.payload;
      }),
      listen<ScanReport>("library://updated", () => {
        scan = null;
        reload();
      }),
    ];
    return () => unlisten.forEach((p) => p.then((f) => f()));
  });
</script>

<section class="library">
  <header>
    <h2>Bibliotecă</h2>
    <input
      type="search"
      placeholder="Caută titlu, artist, album…"
      bind:value={query}
      oninput={onSearch}
    />
    <button class="primary" onclick={addFolder}>+ Adaugă folder</button>
  </header>

  {#if scan}
    <p class="status">Scanez… {scan.total ? `${scan.done} / ${scan.total}` : ""}</p>
  {/if}

  {#if tracks.length === 0 && !scan}
    <div class="empty">
      {#if query}
        <p>Nicio piesă pentru „{query}”.</p>
      {:else}
        <div class="egg"><Logo size={88} /></div>
        <p>Cuibul e gol.</p>
        <p class="muted">Apasă „Adaugă folder” și alege un folder cu muzică (mp3, flac, ogg, wav, m4a).</p>
      {/if}
    </div>
  {:else}
    <div class="table">
      <div class="row head">
        <span>#</span><span>Titlu</span><span>Artist</span><span>Album</span><span class="right">Durată</span><span></span>
      </div>
      {#each tracks as t, i (t.path)}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          class="row"
          class:selected={selected === t.path}
          class:playing={player.current?.id === t.id}
          role="button"
          tabindex="-1"
          onclick={() => (selected = t.path)}
          ondblclick={() => player.play(t, tracks)}
        >
          <span class="muted">
            {#if player.current?.id === t.id}
              <!-- indicator „se redă”: un mic șarpe care se unduiește -->
              <svg class="slither" class:moving={player.isPlaying} viewBox="0 0 24 12" width="22" height="11">
                <path d="M1 6 Q4 1 7 6 T13 6 T19 6" />
                <circle cx="21" cy="6" r="2.2" />
              </svg>
            {:else}
              {i + 1}
            {/if}
          </span>
          <span class="title">{t.title}</span>
          <span class="muted">{t.artist ?? "—"}</span>
          <span class="muted">{t.album ?? "—"}</span>
          <span class="muted right">{formatTime(t.duration)}</span>
          <span class="right">
            {#if rooms.inRoom}
              <button
                class="add"
                title="Adaugă în coada camerei"
                onclick={(e) => {
                  e.stopPropagation();
                  rooms.request(netApi.add(t.id, false));
                }}>＋</button
              >
            {/if}
          </span>
        </div>
      {/each}
    </div>
  {/if}
</section>

<style>
  .library {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 1.25rem 1.5rem 0;
  }
  header {
    display: flex;
    gap: 0.75rem;
    align-items: center;
    margin-bottom: 1rem;
  }
  h2 {
    margin: 0 auto 0 0;
    font-size: 1.4rem;
  }
  input[type="search"] {
    width: 280px;
  }
  .status {
    color: var(--accent);
    font-size: 0.85rem;
    margin: 0 0 0.5rem;
  }
  .empty {
    margin: auto;
    text-align: center;
  }
  .egg {
    display: flex;
    justify-content: center;
    margin-bottom: 0.75rem;
  }
  .table {
    overflow-y: auto;
    flex: 1;
    padding-bottom: 1rem;
  }
  .row {
    display: grid;
    grid-template-columns: 2.5rem 2fr 1.3fr 1.3fr 4rem 2rem;
    gap: 0.75rem;
    padding: 0.45rem 0.75rem;
    border-radius: 6px;
    cursor: default;
    user-select: none;
    font-size: 0.9rem;
  }
  .row span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .row:not(.head):hover {
    background: var(--hover);
  }
  .row.selected {
    background: var(--selected);
  }
  .row.playing .title {
    color: var(--accent);
  }
  .head {
    position: sticky;
    top: 0;
    background: var(--bg);
    color: var(--muted);
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.05em;
    border-bottom: 1px solid var(--border);
    border-radius: 0;
  }
  .right {
    text-align: right;
  }
  .add {
    background: transparent;
    color: var(--muted);
    padding: 0 0.3rem;
    border-radius: 4px;
    visibility: hidden;
  }
  .row:hover .add {
    visibility: visible;
  }
  .add:hover {
    color: var(--accent);
    background: var(--selected);
  }
  .slither path {
    fill: none;
    stroke: var(--green);
    stroke-width: 2.2;
    stroke-linecap: round;
    stroke-dasharray: 4 2;
  }
  .slither circle {
    fill: var(--accent);
  }
  .slither.moving path {
    animation: slither 0.6s linear infinite;
  }
  @keyframes slither {
    to {
      stroke-dashoffset: -6;
    }
  }
</style>
