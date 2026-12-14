<script lang="ts">
  // Bara de player de jos: copertă, titlu, controale, progres, volum.
  import { formatTime } from "./api";
  import { player } from "./player.svelte";
  import { rooms } from "./room.svelte";
  import Icon from "./Icon.svelte";
  import Logo from "./Logo.svelte";
  import SnakeProgress from "./SnakeProgress.svelte";
  import Spinner from "./Spinner.svelte";

  // În timp ce utilizatorul trage de bara de progres, nu o actualizăm din Rust.
  let dragging = $state(false);
  let dragValue = $state(0);
  let shown = $derived(dragging ? dragValue : player.position);

  // În cameră, starea vine de la cameră; altfel de la playerul local.
  let inRoom = $derived(rooms.inRoom);
  let item = $derived(rooms.currentItem);
  let missing = $derived(!!item && rooms.isMissing(item.id));
  let waiting = $derived(!!rooms.playback?.waiting);
  let playing = $derived(inRoom ? player.roomPlaying : player.isPlaying);
  let idle = $derived(inRoom ? !rooms.playback : player.state.state === "Idle");
  let canPlay = $derived(inRoom ? rooms.canControl && (!!rooms.playback || (rooms.room?.queue.length ?? 0) > 0) : !idle);
  let controls = $derived(inRoom ? rooms.canControl && !idle : !idle);
  // Titlul: din biblioteca mea dacă am piesa, altfel din coada camerei.
  let title = $derived(
    inRoom && item && (missing || !player.current) ? item.track.title : (player.current?.title ?? "Nimic nu se redă"),
  );
  let artist = $derived(
    inRoom && item && (missing || !player.current) ? (item.track.artist ?? "") : (player.current?.artist ?? ""),
  );
</script>

<footer class="player">
  <div class="now">
    <div class="cover">
      {#if player.coverUrl && !missing}
        <img src={player.coverUrl} alt="Copertă" />
      {:else}
        <Logo size={34} />
      {/if}
    </div>
    <div class="meta">
      <div class="title">{title}</div>
      <div class="muted">
        {#if missing}
          <span class="badge" title="Nu ai piesa în bibliotecă: la tine e liniște până la următoarea.">Lipsește la tine</span>
        {:else if waiting}
          <span class="loading"><Spinner size={12} /> Se încarcă la toți…</span>
        {:else}
          {artist}
        {/if}
      </div>
      {#if inRoom}<div class="room-tag">camera {rooms.room?.code}</div>{/if}
    </div>
  </div>

  <div class="center">
    <div class="controls">
      <button class="icon" title="Înapoi" disabled={!controls} onclick={() => player.previous()}><Icon name="prev" /></button>
      <button
        class="icon play"
        title={inRoom && !rooms.canControl ? "Doar host-ul controlează redarea" : "Play/Pauză (Space)"}
        disabled={!canPlay || waiting}
        onclick={() => player.togglePlay()}
      >
        <Icon name={playing ? "pause" : "play"} size={20} />
      </button>
      <button class="icon" title="Înainte" disabled={!controls} onclick={() => player.next()}><Icon name="next" /></button>
    </div>
    <div class="progress">
      <span class="time">{formatTime(shown)}</span>
      <SnakeProgress
        value={shown}
        max={player.duration}
        disabled={!controls || missing || waiting}
        oninput={(v) => {
          dragging = true;
          dragValue = v;
        }}
        onchange={(v) => {
          dragging = false;
          player.seek(v);
        }}
      />
      <span class="time">{formatTime(player.duration)}</span>
    </div>
  </div>

  <div class="volume">
    <span class="muted" title="Volum"><Icon name={player.volume === 0 ? "muted" : "volume"} /></span>
    <input
      type="range"
      min="0"
      max="1"
      step="0.01"
      value={player.volume}
      oninput={(e) => player.setVolume(Number(e.currentTarget.value), false)}
      onchange={(e) => player.setVolume(Number(e.currentTarget.value), true)}
    />
  </div>

  {#if player.error}
    <div class="toast">{player.error}</div>
  {/if}
</footer>

<style>
  .player {
    position: relative;
    display: grid;
    grid-template-columns: 1fr 2fr 1fr;
    align-items: center;
    gap: 1rem;
    padding: 0.75rem 1.25rem;
    border-top: 1px solid var(--border);
    background: var(--panel);
  }
  .now {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    min-width: 0;
  }
  .cover {
    width: 52px;
    height: 52px;
    flex-shrink: 0;
    border-radius: 6px;
    background: var(--hover);
    display: grid;
    place-items: center;
    overflow: hidden;
    color: var(--muted);
    font-size: 1.4rem;
  }
  .cover img {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }
  .meta {
    min-width: 0;
  }
  .meta div {
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .title {
    font-weight: 600;
  }
  .meta .muted {
    font-size: 0.8rem;
  }
  .center {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.35rem;
  }
  .controls {
    display: flex;
    gap: 0.5rem;
    align-items: center;
  }
  .play {
    display: grid;
    place-items: center;
    padding: 0;
    width: 38px;
    height: 38px;
    border-radius: 50%;
    background: var(--accent);
    color: var(--bg);
  }
  .play:hover:not(:disabled) {
    background: var(--accent-light);
  }
  .progress {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    width: 100%;
  }
  .time {
    font-size: 0.75rem;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
    width: 2.8rem;
    text-align: center;
  }
  .volume {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: 0.5rem;
  }
  .volume input {
    width: 110px;
  }
  .badge {
    font-size: 0.7rem;
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    background: var(--danger-bg);
    color: var(--danger-text);
    border: 1px solid var(--danger);
  }
  .loading {
    color: var(--accent);
    font-size: 0.8rem;
  }
  .room-tag {
    font-size: 0.7rem;
    color: var(--green);
    margin-top: 0.1rem;
  }
  .toast {
    position: absolute;
    bottom: calc(100% + 0.5rem);
    left: 50%;
    transform: translateX(-50%);
    background: var(--danger-bg);
    color: var(--danger-text);
    border: 1px solid var(--danger);
    padding: 0.5rem 0.9rem;
    border-radius: 6px;
    font-size: 0.85rem;
    max-width: 80%;
  }
</style>
