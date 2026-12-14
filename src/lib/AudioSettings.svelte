<script lang="ts">
  // Setările. Fila de ieșire e aici: offset-ul de latență al dispozitivului (ex. căști
  // Bluetooth) și un asistent de calibrare cu metronom.
  import { onMount } from "svelte";
  import { api } from "./api";
  import AboutSettings from "./AboutSettings.svelte";
  import BackgroundSettings from "./BackgroundSettings.svelte";
  import Icon from "./Icon.svelte";
  import OverlaySettings from "./OverlaySettings.svelte";
  import ShortcutSettings from "./ShortcutSettings.svelte";
  import { ui, type SettingsTab } from "./ui.svelte";
  import VoiceSettings from "./VoiceSettings.svelte";

  let { onclose }: { onclose: () => void } = $props();

  const TABS: [SettingsTab, string][] = [
    ["output", "Audio"],
    ["voice", "Voce"],
    ["shortcuts", "Scurtături"],
    ["overlay", "Overlay"],
    ["background", "Fundal"],
    ["about", "Despre"],
  ];

  let latency = $state(0);
  let saved = $state(0);
  let devices = $state<string[]>([]);
  let device = $state<string>("");

  type Step = "idle" | "running" | "done" | "error";
  let step = $state<Step>("idle");
  let beat = $state(0);
  let totalBeats = $state(16);
  let taps = $state(0);
  let result = $state<{ latency_ms: number; spread_ms: number; taps_used: number } | null>(null);
  let message = $state<string | null>(null);
  let timers: ReturnType<typeof setTimeout>[] = [];

  onMount(() => {
    api.getOutputLatency().then((v) => (latency = saved = v));
    api.listOutputDevices().then((d) => (devices = d));
    api.getOutputDevice().then((d) => (device = d ?? ""));
    return () => timers.forEach(clearTimeout);
  });

  async function chooseDevice() {
    await api.setOutputDevice(device || null);
  }

  async function save(value = latency) {
    latency = saved = await api.setOutputLatency(value);
  }

  async function startCalibration() {
    result = null;
    message = null;
    taps = 0;
    beat = 0;
    step = "running";
    const plan = await api.startCalibration();
    totalBeats = plan.beats;
    // Doar pentru afișare: numărăm bătăile (momentul exact îl știe Rust).
    for (let i = 0; i < plan.beats; i++) {
      timers.push(setTimeout(() => (beat = i + 1), plan.starts_in_ms + i * plan.interval_ms));
    }
    const end = plan.starts_in_ms + plan.beats * plan.interval_ms + 400;
    timers.push(setTimeout(finish, end));
  }

  async function finish() {
    try {
      result = await api.finishCalibration();
      step = "done";
    } catch (e) {
      message = String(e);
      step = "error";
    }
  }

  async function tap() {
    if (step === "running") taps = await api.calibrationTap();
  }

  function onKey(e: KeyboardEvent) {
    if (step === "running" && (e.code === "Space" || e.code === "Enter")) {
      e.preventDefault();
      e.stopPropagation();
      tap();
    }
    if (e.code === "Escape") onclose();
  }
</script>

<svelte:window onkeydowncapture={onKey} />

<div class="backdrop" role="presentation" onclick={(e) => e.target === e.currentTarget && onclose()}>
  <div class="dialog">
    <header>
      <h2>Setări</h2>
      <button class="icon" onclick={onclose} title="Închide"><Icon name="close" size={16} /></button>
    </header>
    <nav>
      {#each TABS as [tab, label] (tab)}
        <button class:active={ui.settings === tab} onclick={() => (ui.settings = tab)}>{label}</button>
      {/each}
    </nav>

    {#if ui.settings === "voice"}
      <VoiceSettings />
    {:else if ui.settings === "shortcuts"}
      <ShortcutSettings />
    {:else if ui.settings === "overlay"}
      <OverlaySettings />
    {:else if ui.settings === "background"}
      <BackgroundSettings />
    {:else if ui.settings === "about"}
      <AboutSettings />
    {:else}

    <section>
      <h3>Ieșire audio</h3>
      <select bind:value={device} onchange={chooseDevice}>
        <option value="">Implicită a sistemului</option>
        {#each devices as d (d)}
          <option value={d}>{d}</option>
        {/each}
      </select>
    </section>

    <section>
      <h3>Întârziere suplimentară</h3>
      <p class="muted">
        Latența plăcii de sunet raportată de sistem se compensează automat. Unele căști Bluetooth raportează
        mai puțin decât întârzie de fapt: dacă la tine muzica se aude după prieteni, adaugă aici diferența
        (sau folosește asistentul). Pe căști cu fir și boxe lasă 0.
      </p>
      <div class="latency">
        <input type="range" min="-100" max="400" step="5" bind:value={latency} onchange={() => save()} />
        <input type="number" min="-500" max="1000" step="5" bind:value={latency} onchange={() => save()} />
        <span class="muted">ms</span>
      </div>
      {#if latency !== saved}<p class="muted small">Se salvează…</p>{/if}
    </section>

    <section>
      <h3>Asistent de calibrare</h3>
      {#if step === "idle" || step === "error"}
        <p class="muted">
          Pune căștile pe care le folosești, apasă <b>Start</b>, apoi apasă <b>Space</b> exact când auzi fiecare clic
          (16 clicuri, primele 4 sunt de încălzire).
        </p>
        {#if message}<p class="error">{message}</p>{/if}
        <button class="primary" onclick={startCalibration}>Start</button>
      {:else if step === "running"}
        <div class="metronome">
          <div class="pulse" class:on={beat > 0}>{beat || "…"}</div>
          <div>
            <div>Clic {beat} / {totalBeats}</div>
            <div class="muted small">Apăsări: {taps}</div>
          </div>
        </div>
        <button class="tap" onclick={tap}>Apasă aici sau Space</button>
      {:else if step === "done" && result}
        <p>
          Latența estimată: <b>{Math.round(result.latency_ms)} ms</b>
          <span class="muted">(±{Math.round(result.spread_ms)} ms, {result.taps_used} apăsări)</span>
        </p>
        {#if result.spread_ms > 40}
          <p class="muted small">Apăsările au fost destul de împrăștiate; merită repetat.</p>
        {/if}
        <div class="actions">
          <button class="primary" onclick={() => save(Math.max(0, result!.latency_ms)).then(() => (step = "idle"))}>
            Aplică {Math.max(0, Math.round(result.latency_ms))} ms
          </button>
          <button class="ghost" onclick={startCalibration}>Repetă</button>
        </div>
        <p class="muted small">
          Clicurile sunt deja compensate cu latența raportată de sistem, deci rezultatul arată doar întârzierea în
          plus. E o estimare: oamenii apasă de obicei puțin înaintea ritmului, așa că pe căști cu fir iese ~0.
        </p>
      {/if}
    </section>
    {/if}
  </div>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--overlay);
    display: grid;
    /* Ancorat sus: filele nu își schimbă locul după cât de lungă e fiecare. */
    place-items: start center;
    padding-top: 4rem;
    z-index: 10;
  }
  .dialog {
    width: 500px;
    max-height: calc(100vh - 9rem);
    overflow-y: auto;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 1.25rem 1.5rem 1.5rem;
  }
  header {
    display: flex;
    justify-content: space-between;
    align-items: center;
  }
  nav {
    display: flex;
    gap: 1rem;
    margin-top: 0.9rem;
    border-bottom: 1px solid var(--border);
  }
  nav button {
    padding: 0 0 0.5rem;
    background: none;
    border-radius: 0;
    color: var(--muted);
    border-bottom: 2px solid transparent;
  }
  nav button.active {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
  h2 {
    margin: 0;
  }
  h3 {
    margin: 1.25rem 0 0.35rem;
    font-size: 1rem;
  }
  p {
    margin: 0 0 0.75rem;
    font-size: 0.88rem;
  }
  .small {
    font-size: 0.78rem;
  }
  .error {
    color: var(--danger-text);
  }
  select {
    width: 100%;
  }
  .latency {
    display: flex;
    align-items: center;
    gap: 0.6rem;
  }
  .latency input[type="range"] {
    flex: 1;
  }
  .latency input[type="number"] {
    width: 4.5rem;
    background: var(--hover);
    border: 1px solid var(--border);
    border-radius: 6px;
    color: var(--text);
    padding: 0.3rem 0.4rem;
    font: inherit;
  }
  .metronome {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin-bottom: 0.75rem;
  }
  .pulse {
    width: 56px;
    height: 56px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--hover);
    font-weight: 700;
    font-size: 1.2rem;
  }
  .pulse.on {
    background: var(--green-dark);
    color: var(--accent);
  }
  .tap {
    width: 100%;
    padding: 0.9rem;
    border-radius: 10px;
    background: var(--selected);
    font-weight: 600;
  }
  .tap:active {
    background: var(--green-dark);
  }
  .actions {
    display: flex;
    gap: 0.5rem;
    margin-bottom: 0.75rem;
  }
</style>
