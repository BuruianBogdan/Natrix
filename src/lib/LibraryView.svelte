<script lang="ts">
  // Ecranul Bibliotecă: adăugare folder, căutare, listă de piese.
  import { formatTime } from "./api";
  import EmptyState from "./EmptyState.svelte";
  import Icon from "./Icon.svelte";
  import { library } from "./library.svelte";
  import { netApi } from "./net";
  import { player } from "./player.svelte";
  import { rooms } from "./room.svelte";
  import Spinner from "./Spinner.svelte";

  let selected = $state<string | null>(null);
  let searchTimer: ReturnType<typeof setTimeout> | undefined;

  // Căutare cu „debounce": așteptăm 150 ms după ultima tastă.
  function onSearch() {
    clearTimeout(searchTimer);
    searchTimer = setTimeout(() => library.reload(), 150);
  }
</script>

<section class="library">
  <header>
    <h2>Bibliotecă</h2>
    <input
      type="search"
      placeholder="Caută titlu, artist, album…"
      bind:value={library.query}
      oninput={onSearch}
    />
    {#if library.all.length}
      <button class="primary" onclick={() => library.addFolder()} disabled={!!library.scan}>Adaugă folder</button>
    {/if}
  </header>

  {#if library.scan}
    <p class="status">
      <Spinner />
      {library.scan.total ? `Citesc piesele: ${library.scan.done} din ${library.scan.total}` : "Caut piese…"}
    </p>
  {/if}

  {#if !library.loaded}
    <div class="loading"><Spinner size={28} /></div>
  {:else if library.tracks.length === 0 && !library.scan}
    {#if library.query.trim()}
      <EmptyState title="Nimic pentru „{library.query.trim()}”">
        <p>Caut în titlu, artist și album. Încearcă mai puține litere.</p>
      </EmptyState>
    {:else}
      <EmptyState title="Cuibul e gol">
        <p>Alege un folder cu muzică (mp3, flac, ogg, wav, m4a). Fișierele rămân unde sunt.</p>
        <button class="primary" onclick={() => library.addFolder()}>Adaugă folder</button>
      </EmptyState>
    {/if}
  {:else}
    <div class="table">
      <div class="row head">
        <span>#</span><span>Titlu</span><span>Artist</span><span>Album</span><span class="right">Durată</span><span></span>
      </div>
      {#each library.tracks as t, i (t.path)}
        <!-- svelte-ignore a11y_click_events_have_key_events -->
        <div
          class="row"
          class:selected={selected === t.path}
          class:playing={player.current?.id === t.id}
          role="button"
          tabindex="-1"
          onclick={() => (selected = t.path)}
          ondblclick={() => player.play(t, library.tracks)}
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
                }}><Icon name="plus" size={15} /></button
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
    display: flex;
    align-items: center;
    gap: 0.5rem;
    color: var(--accent);
    font-size: 0.85rem;
    margin: 0 0 0.5rem;
  }
  .loading {
    margin: auto;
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
