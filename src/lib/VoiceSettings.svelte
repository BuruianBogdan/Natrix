<script lang="ts">
  // Setările vocii (fila „Voce" din Setări).
  import { onMount } from "svelte";
  import MicMeter from "./MicMeter.svelte";
  import { ui } from "./ui.svelte";
  import { keyLabel, voice } from "./voice.svelte";

  let devices = $state<string[]>([]);
  let choosingKey = $state(false);
  let test = $derived(voice.status?.test ?? "Off");

  onMount(() => {
    voice.inputDevices().then((d) => (devices = d));
    // Închizi fereastra = oprești și testul.
    return () => {
      if (voice.status?.test === "Recording") voice.testStop();
    };
  });

  function pickKey(e: KeyboardEvent) {
    if (!choosingKey) return;
    e.preventDefault();
    e.stopPropagation();
    choosingKey = false;
    if (e.code !== "Escape") voice.update({ ptt_key: e.code });
  }
</script>

<svelte:window onkeydowncapture={pickKey} />

{#if voice.settings}
  {@const s = voice.settings}
  <section>
    <h3>Microfon</h3>
    <select value={s.input_device ?? ""} onchange={(e) => voice.update({ input_device: e.currentTarget.value || null })}>
      <option value="">Implicit al sistemului</option>
      {#each devices as d (d)}<option value={d}>{d}</option>{/each}
      {#if s.input_device && !devices.includes(s.input_device)}
        <option value={s.input_device}>{s.input_device} (deconectat)</option>
      {/if}
    </select>
  </section>

  <section>
    <h3>Când te aud ceilalți</h3>
    <div class="choice">
      <button class:active={s.mode === "vad"} onclick={() => voice.update({ mode: "vad" })}>Când vorbesc</button>
      <button class:active={s.mode === "ptt"} onclick={() => voice.update({ mode: "ptt" })}>Cât țin o tastă</button>
    </div>
    <MicMeter editable />
    {#if s.mode === "vad"}
      <p class="muted">
        Trage linia aurie ({Math.round(s.threshold_db)} dB) puțin peste zgomotul din cameră. Verde = te aud ceilalți.
      </p>
    {:else}
      <div class="row">
        <span class="muted">Tasta cu Natrix în față</span>
        <button class="ghost" onclick={() => (choosingKey = true)}>
          {choosingKey ? "apasă o tastă…" : keyLabel(s.ptt_key)}
        </button>
      </div>
      <p class="muted">
        Pentru joc ai nevoie de o scurtătură globală:
        <button class="link" onclick={() => (ui.settings = "shortcuts")}>alege-o la Scurtături</button>.
      </p>
    {/if}
    <div class="row">
      <button class="ghost" onclick={test === "Off" ? voice.testStart : voice.testStop}>
        {test === "Off" ? "Testează microfonul" : test === "Recording" ? "Ascultă acum" : "Oprește"}
      </button>
      <span class="muted">
        {test === "Off"
          ? "Vorbești 5 secunde, apoi te auzi ca prietenii."
          : test === "Recording"
            ? "Vorbește… (prietenii nu te aud acum)"
            : "Așa te aud prietenii."}
      </span>
    </div>
    {#if voice.status?.test_error}<p class="error">{voice.status.test_error}</p>{/if}
    {#if voice.status?.mic_error}<p class="error">Microfon: {voice.status.mic_error}</p>{/if}
  </section>

  <section>
    <h3>Prelucrare</h3>
    <label>
      <input type="checkbox" checked={s.noise_suppression} onchange={(e) => voice.update({ noise_suppression: e.currentTarget.checked })} />
      <span>Suprimă zgomotul <small class="muted">ventilator, tastatură, stradă</small></span>
    </label>
    <label>
      <input type="checkbox" checked={s.agc} onchange={(e) => voice.update({ agc: e.currentTarget.checked })} />
      <span>Reglează automat nivelul <small class="muted">aceeași tărie, aproape sau departe de microfon</small></span>
    </label>
    <label>
      <input type="checkbox" checked={s.echo_cancellation} onchange={(e) => voice.update({ echo_cancellation: e.currentTarget.checked })} />
      <span>Anulează ecoul <small class="muted">doar dacă asculți din boxe; cu căști nu e nevoie</small></span>
    </label>
  </section>

  <section>
    <h3>Muzica sub voce</h3>
    <div class="row">
      <input
        type="range"
        min="0"
        max="20"
        step="1"
        aria-label="Cu cât scade muzica"
        value={s.duck_db}
        oninput={(e) => voice.settings && (voice.settings.duck_db = e.currentTarget.valueAsNumber)}
        onchange={(e) => voice.update({ duck_db: e.currentTarget.valueAsNumber })}
      />
      <span class="value">{s.duck_db ? `−${Math.round(s.duck_db)} dB` : "oprit"}</span>
    </div>
    <p class="muted">Cu cât scade muzica atunci când vorbește un prieten.</p>
  </section>
{/if}

<style>
  h3 {
    margin: 1.1rem 0 0.45rem;
    font-size: 1rem;
  }
  p {
    margin: 0.5rem 0 0;
    font-size: 0.82rem;
  }
  .error {
    color: var(--danger-text);
  }
  select {
    width: 100%;
    background: var(--hover);
    border: 1px solid var(--border);
    border-radius: 6px;
    color: var(--text);
    padding: 0.4rem 0.5rem;
    font: inherit;
  }
  .link {
    padding: 0;
    background: none;
    color: var(--accent);
    text-decoration: underline;
  }
  .choice {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.4rem;
    margin-bottom: 0.75rem;
  }
  .choice button {
    padding: 0.45rem;
    border-radius: 8px;
    background: var(--hover);
    color: var(--muted);
  }
  .choice button.active {
    background: var(--green-dark);
    color: var(--text);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-top: 0.6rem;
    font-size: 0.82rem;
  }
  .row .ghost {
    flex-shrink: 0;
  }
  .row input[type="range"] {
    flex: 1;
  }
  .value {
    width: 4rem;
    text-align: right;
  }
  label {
    display: flex;
    align-items: flex-start;
    gap: 0.6rem;
    padding: 0.3rem 0;
    font-size: 0.9rem;
    cursor: pointer;
  }
  label small {
    display: block;
    font-size: 0.78rem;
  }
  input[type="checkbox"] {
    margin-top: 0.2rem;
    accent-color: var(--green);
  }
</style>
