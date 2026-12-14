<script lang="ts">
  // Coada comună a camerei: reordonare prin drag, ștergere, „redă acum”,
  // și marcajul pentru piesele care lipsesc din biblioteca mea.
  import { formatTime } from "./api";
  import EmptyState from "./EmptyState.svelte";
  import Icon from "./Icon.svelte";
  import { library } from "./library.svelte";
  import { netApi } from "./net";
  import { rooms } from "./room.svelte";
  import { ui } from "./ui.svelte";

  let dragging = $state<string | null>(null);
  let dropIndex = $state<number | null>(null);

  let queue = $derived(rooms.room?.queue ?? []);
  let currentId = $derived(rooms.playback?.queue_item_id ?? null);

  function onDragStart(e: DragEvent, id: string) {
    dragging = id;
    e.dataTransfer?.setData("text/plain", id);
    if (e.dataTransfer) e.dataTransfer.effectAllowed = "move";
  }

  function onDragOver(e: DragEvent, index: number) {
    if (!dragging) return;
    e.preventDefault();
    // Jumătatea de sus a rândului = înaintea lui, jumătatea de jos = după el.
    const rect = (e.currentTarget as HTMLElement).getBoundingClientRect();
    dropIndex = e.clientY < rect.top + rect.height / 2 ? index : index + 1;
  }

  function onDrop(e: DragEvent) {
    e.preventDefault();
    const id = dragging;
    const target = dropIndex;
    dragging = null;
    dropIndex = null;
    if (!id || target === null) return;
    const from = queue.findIndex((q) => q.id === id);
    // După ce scoatem elementul, pozițiile de după el se mută cu una.
    const to = target > from ? target - 1 : target;
    if (to !== from) rooms.request(netApi.move(id, to));
  }

  function addedBy(deviceId: string) {
    return rooms.room?.members.find((m) => m.device_id === deviceId)?.name ?? "cineva";
  }
</script>

<section class="queue">
  <h3>Coada camerei <span class="muted">· {queue.length}</span></h3>
  {#if queue.length === 0}
    <EmptyState title="Coada e goală">
      {#if library.loaded && library.all.length === 0}
        <p>Întâi adaugă-ți muzica în Bibliotecă.</p>
      {:else}
        <p>Dublu-click pe o piesă din Bibliotecă o adaugă aici, pentru toți.</p>
      {/if}
      <button class="primary" onclick={() => (ui.screen = "library")}>Deschide Biblioteca</button>
    </EmptyState>
  {:else}
    <ol ondragleave={() => (dropIndex = null)}>
      {#each queue as item, i (item.id)}
        {@const missing = rooms.isMissing(item.id)}
        {@const current = item.id === currentId}
        <li
          class:current
          class:missing
          class:drop-before={dropIndex === i}
          class:drop-after={dropIndex === i + 1 && i === queue.length - 1}
          class:dragged={dragging === item.id}
          draggable={rooms.canControl}
          ondragstart={(e) => onDragStart(e, item.id)}
          ondragover={(e) => onDragOver(e, i)}
          ondrop={onDrop}
          ondragend={() => {
            dragging = null;
            dropIndex = null;
          }}
        >
          <span class="handle" title={rooms.canControl ? "Trage ca să reordonezi" : ""}>
            {rooms.canControl ? "⋮⋮" : ""}
          </span>
          <span class="index muted">
            {#if current && rooms.playback?.waiting}…{:else if current}♪{:else}{i + 1}{/if}
          </span>
          <span class="meta">
            <span class="title">{item.track.title}</span>
            <span class="muted small">
              {item.track.artist ?? "—"} · adăugată de {addedBy(item.added_by)}
            </span>
          </span>
          {#if missing}
            <span class="badge" title="Piesa nu e în biblioteca ta: la tine va fi liniște cât se redă.">
              Lipsește la tine
            </span>
          {/if}
          <span class="muted small time">{formatTime(item.track.duration_ms)}</span>
          {#if rooms.canControl}
            <button class="icon" title="Redă acum" onclick={() => rooms.request(netApi.play(item.id))}><Icon name="play" size={15} /></button>
            <button class="icon" title="Scoate din coadă" onclick={() => rooms.request(netApi.remove(item.id))}>
              <Icon name="close" size={14} />
            </button>
          {/if}
        </li>
      {/each}
    </ol>
  {/if}
</section>

<style>
  .queue {
    min-width: 0;
  }
  h3 {
    margin: 0 0 0.75rem;
    font-size: 1.05rem;
  }
  ol {
    list-style: none;
    margin: 0;
    padding: 0;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }
  li {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.45rem 0.6rem;
    border-radius: 8px;
    background: var(--hover);
    border-top: 2px solid transparent;
    border-bottom: 2px solid transparent;
  }
  li.current {
    background: var(--selected);
    box-shadow: inset 3px 0 0 var(--accent);
  }
  li.current .title {
    color: var(--accent);
  }
  li.missing .title {
    opacity: 0.6;
  }
  li.dragged {
    opacity: 0.4;
  }
  li.drop-before {
    border-top-color: var(--accent);
  }
  li.drop-after {
    border-bottom-color: var(--accent);
  }
  .handle {
    width: 1rem;
    color: var(--muted);
    cursor: grab;
    font-size: 0.8rem;
    letter-spacing: -2px;
  }
  .index {
    width: 1.2rem;
    text-align: center;
    font-size: 0.85rem;
  }
  .meta {
    flex: 1;
    min-width: 0;
    display: flex;
    flex-direction: column;
  }
  .meta span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .small {
    font-size: 0.75rem;
  }
  .time {
    font-variant-numeric: tabular-nums;
  }
  .badge {
    font-size: 0.7rem;
    padding: 0.15rem 0.5rem;
    border-radius: 999px;
    background: var(--danger-bg);
    color: var(--danger-text);
    border: 1px solid var(--danger);
    white-space: nowrap;
  }
</style>
