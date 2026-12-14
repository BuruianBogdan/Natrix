<script lang="ts">
  // Ecranul de Debug (Ctrl/Cmd+Shift+D): ceasul, ancora camerei și
  // corecția de drift, ca să vezi exact cât de bine e sincronizat playerul.
  import Icon from "./Icon.svelte";
  import { player } from "./player.svelte";
  import { rooms } from "./room.svelte";
  import { ui } from "./ui.svelte";
  import { voice, type VoiceStats } from "./voice.svelte";

  let { onclose }: { onclose: () => void } = $props();

  // Vocea: cifrele și lățimea de bandă, măsurate din secundă în secundă.
  let vs = $state<VoiceStats | null>(null);
  let kbps = $state({ up: 0, down: 0 });
  $effect(() => {
    if (!ui.awake) return;
    const timer = setInterval(async () => {
      const now = await voice.stats();
      if (now && vs) {
        // +28 de octeți pe datagramă: antetele IPv4 și UDP.
        const rate = (b1: number, b0: number, d1: number, d0: number) =>
          Math.max(0, ((b1 - b0 + 28 * (d1 - d0)) * 8) / 1000);
        kbps = {
          up: rate(now.sent_bytes, vs.sent_bytes, now.sent_datagrams, vs.sent_datagrams),
          down: rate(now.received_bytes, vs.received_bytes, now.received_datagrams, vs.received_datagrams),
        };
      }
      vs = now;
    }, 1000);
    return () => clearInterval(timer);
  });

  let s = $derived(rooms.status);
  let p = $derived(rooms.playback);
  let sync = $derived(player.sync);

  const f = (v: number | null | undefined, digits = 1) => (v == null ? "—" : v.toFixed(digits));

  let correction = $derived.by(() => {
    if (!sync) return "—";
    if (sync.seeked) return "seek";
    if (Math.abs(sync.rate - 1) > 1e-6) return `viteză ${((sync.rate - 1) * 100).toFixed(2)}%`;
    return "niciuna";
  });

  // Istoricul drift-ului: bare de la −100 la +100 ms.
  let bars = $derived(player.driftHistory.map((d) => Math.max(-100, Math.min(100, d))));
</script>

<aside class="debug">
  <header>
    <b>Debug sincronizare</b>
    <button class="icon" onclick={onclose} title="Închide (Ctrl/Cmd+Shift+D)"><Icon name="close" size={14} /></button>
  </header>

  <h4>Ceas</h4>
  <dl>
    <dt>Stare conexiune</dt>
    <dd>{s?.state ?? "—"}</dd>
    <dt>Offset ceas server</dt>
    <dd>{f(s?.offset_ms)} ms ±{f(s?.offset_error_ms)}</dd>
    <dt>Stabil</dt>
    <dd>{s?.clock_synced ? "da" : "nu"}</dd>
    <dt>RTT ultim / minim</dt>
    <dd>{s?.rtt_ms ?? "—"} / {s?.min_rtt_ms ?? "—"} ms</dd>
  </dl>

  <h4>Cameră</h4>
  <dl>
    <dt>Version stare</dt>
    <dd>{rooms.room?.version ?? "—"}</dd>
    <dt>Ancoră</dt>
    <dd>
      {#if p}
        {p.position_ms} ms @ server {p.at_server_ms} ms{p.paused ? ", pauză" : ""}{p.waiting ? ", Waiting" : ""}
      {:else}—{/if}
    </dd>
  </dl>

  <h4>Player</h4>
  <dl>
    <dt>Poziție așteptată</dt>
    <dd>{f(sync?.expected_ms, 0)} ms</dd>
    <dt>Poziție reală</dt>
    <dd>{f(sync?.actual_ms, 0)} ms</dd>
    <dt>Drift</dt>
    <dd class:bad={!!sync && Math.abs(sync.drift_ms) > 30}>{f(sync?.drift_ms)} ms</dd>
    <dt>Corecție activă</dt>
    <dd>{correction}</dd>
    <dt>Latență sistem (auto)</dt>
    <dd>{f(sync?.output_latency_ms)} ms</dd>
    <dt>Offset manual</dt>
    <dd>{sync?.latency_ms ?? "—"} ms</dd>
  </dl>

  {#if vs}
    <h4>Voce</h4>
    <dl>
      <dt>Trimis / primit</dt>
      <dd>{f(kbps.up, 0)} / {f(kbps.down, 0)} kb/s</dd>
      <dt>RTT releu</dt>
      <dd>{f(vs.rtt_ms, 0)} ms</dd>
      <dt>Rezervă (jitter buffer)</dt>
      <dd>{f(vs.buffer_ms, 0)} ms</dd>
      <dt>Refăcute / ascunse / târzii</dt>
      <dd>{vs.voice_recovered} / {vs.voice_concealed} / {vs.voice_late} din {vs.voice_received}</dd>
    </dl>
  {/if}

  <div class="chart" title="Drift în ultimele ~30 s (±100 ms)">
    {#each bars as d, i (i)}
      <span class="col">
        <span
          class="bar"
          class:bad={Math.abs(d) > 30}
          style="height: {Math.max(1, Math.abs(d) / 2)}%; {d >= 0 ? 'bottom: 50%' : 'top: 50%'}"
        ></span>
      </span>
    {/each}
    <span class="zero"></span>
  </div>
  {#if !sync}
    <p class="muted">Rapoartele de drift apar cât se redă o piesă în cameră.</p>
  {/if}
</aside>

<style>
  .debug {
    position: fixed;
    top: 0.75rem;
    right: 0.75rem;
    width: 300px;
    max-height: calc(100vh - 7rem);
    overflow-y: auto;
    background: #0b1517f2;
    border: 1px solid var(--border);
    border-radius: 10px;
    padding: 0.75rem 0.9rem;
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: 0.75rem;
    z-index: 30;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  h4 {
    margin: 0.75rem 0 0.3rem;
    color: var(--green);
    font-size: 0.75rem;
    text-transform: uppercase;
    letter-spacing: 0.05em;
  }
  dl {
    display: grid;
    grid-template-columns: auto 1fr;
    gap: 0.15rem 0.6rem;
    margin: 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    text-align: right;
    font-variant-numeric: tabular-nums;
  }
  .bad {
    color: var(--danger-text);
  }
  .chart {
    position: relative;
    display: flex;
    align-items: stretch;
    gap: 1px;
    height: 60px;
    margin-top: 0.75rem;
    background: var(--hover);
    border-radius: 4px;
    overflow: hidden;
  }
  .col {
    position: relative;
    flex: 1;
  }
  .bar {
    position: absolute;
    left: 0;
    right: 0;
    background: var(--green);
  }
  .bar.bad {
    background: var(--danger);
  }
  .zero {
    position: absolute;
    left: 0;
    right: 0;
    top: 50%;
    border-top: 1px dashed var(--border);
  }
</style>
