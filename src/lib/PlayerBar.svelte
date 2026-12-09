<script lang="ts">
  // Bara de player de jos: copertă, titlu, controale, progres, volum.
  import { formatTime } from "./api";
  import { player } from "./player.svelte";
  import { api } from "./api";

  // În timp ce utilizatorul trage de bara de progres, nu o actualizăm din Rust.
  let dragging = $state(false);
  let dragValue = $state(0);
  let shown = $derived(dragging ? dragValue : player.position);
  let idle = $derived(player.state.state === "Idle");
</script>

<footer class="player">
  <div class="now">
    <div class="cover">
      {#if player.coverUrl}
        <img src={player.coverUrl} alt="Copertă" />
      {:else}
        <span>♪</span>
      {/if}
    </div>
    <div class="meta">
      <div class="title">{player.current?.title ?? "Nimic nu se redă"}</div>
      <div class="muted">{player.current?.artist ?? ""}</div>
    </div>
  </div>

  <div class="center">
    <div class="controls">
      <button class="icon" title="Înapoi" disabled={idle} onclick={() => api.previous()}>⏮</button>
      <button class="icon play" title="Play/Pauză (Space)" disabled={idle} onclick={() => player.togglePlay()}>
        {player.isPlaying ? "⏸" : "▶"}
      </button>
      <button class="icon" title="Înainte" disabled={idle} onclick={() => api.next()}>⏭</button>
    </div>
    <div class="progress">
      <span class="time">{formatTime(shown)}</span>
      <input
        type="range"
        min="0"
        max={player.duration || 1}
        step="100"
        value={shown}
        disabled={idle}
        oninput={(e) => {
          dragging = true;
          dragValue = Number(e.currentTarget.value);
        }}
        onchange={(e) => {
          dragging = false;
          player.seek(Number(e.currentTarget.value));
        }}
      />
      <span class="time">{formatTime(player.duration)}</span>
    </div>
  </div>

  <div class="volume">
    <span class="muted" title="Volum">{player.volume === 0 ? "🔇" : "🔊"}</span>
    <input
      type="range"
      min="0"
      max="1"
      step="0.01"
      value={player.volume}
      oninput={(e) => player.setVolume(Number(e.currentTarget.value))}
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
    width: 38px;
    height: 38px;
    border-radius: 50%;
    background: var(--text);
    color: var(--bg);
  }
  .play:hover:not(:disabled) {
    background: var(--accent);
  }
  .progress {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    width: 100%;
  }
  .progress input {
    flex: 1;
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
  .toast {
    position: absolute;
    bottom: calc(100% + 0.5rem);
    left: 50%;
    transform: translateX(-50%);
    background: #5c1f24;
    color: #ffd7d9;
    padding: 0.5rem 0.9rem;
    border-radius: 6px;
    font-size: 0.85rem;
    max-width: 80%;
  }
</style>
