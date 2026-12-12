<script lang="ts">
  // Vocea camerei: intrare / ieșire, mut, modul de activare și microfonul.
  import { onMount } from "svelte";
  import { keyLabel, voice, type MicLevel } from "./voice.svelte";

  let showSettings = $state(false);
  let devices = $state<string[]>([]);
  let mic = $state<MicLevel>({ level_db: -100, transmitting: false });
  let choosingKey = $state(false);

  // Nivelul în procente: -80 dB = 0%, 0 dB = 100% (aceeași scară ca pragul).
  const percent = (db: number) => Math.min(100, Math.max(0, ((db + 80) / 80) * 100));

  onMount(() => {
    // De ~6 ori pe secundă și fără animație CSS: indicatorul nu are voie să
    // consume mai mult decât vocea însăși (animația redesena la 60 fps).
    const timer = setInterval(async () => {
      if (voice.connected && !voice.status?.muted && !document.hidden) mic = await voice.level();
    }, 160);
    return () => clearInterval(timer);
  });

  async function toggleSettings() {
    showSettings = !showSettings;
    if (showSettings) devices = await voice.inputDevices();
  }

  function pickKey(e: KeyboardEvent) {
    if (!choosingKey) return;
    e.preventDefault();
    e.stopPropagation();
    choosingKey = false;
    if (e.code !== "Escape") voice.update({ ptt_key: e.code });
  }
</script>

<svelte:window onkeydowncapture={pickKey} />

<div class="voice">
  <div class="top">
    <h3>Voce</h3>
    {#if voice.status?.state === "Connecting"}<span class="muted small">se conectează…</span>{/if}
    <button class="ghost small" onclick={toggleSettings}>{showSettings ? "Gata" : "Setări"}</button>
  </div>

  {#if voice.active}
    <div class="buttons">
      <button class="mute" class:on={voice.status?.muted} onclick={voice.toggleMute}>
        {voice.status?.muted ? "Pornește microfonul" : "Oprește microfonul"}
      </button>
      <button class="ghost" onclick={voice.leave}>Ieși din voce</button>
    </div>
    {#if voice.connected && !voice.status?.muted}
      <div class="meter" class:live={mic.transmitting} title={mic.transmitting ? "Te aud ceilalți" : "Nu se transmite"}>
        <div class="fill" style:width="{percent(mic.level_db)}%"></div>
        {#if voice.settings?.mode === "vad"}
          <div class="mark" style:left="{percent(voice.settings.threshold_db)}%"></div>
        {/if}
      </div>
      {#if voice.settings?.mode === "ptt"}
        <p class="muted small">Ține apăsat <b>{keyLabel(voice.settings.ptt_key)}</b> ca să vorbești (cu Natrix în față).</p>
      {/if}
    {/if}
  {:else}
    <button class="primary" onclick={voice.join}>Intră în voce</button>
    <p class="muted small">Folosește căști: din boxe, prietenii s-ar auzi pe ei înșiși.</p>
  {/if}

  {#if voice.status?.error}<p class="error small">{voice.status.error}</p>{/if}
  {#if voice.status?.mic_error}<p class="error small">Microfon: {voice.status.mic_error}</p>{/if}

  {#if showSettings && voice.settings}
    <div class="settings">
      <label>
        <span class="muted small">Când se transmite</span>
        <select
          value={voice.settings.mode}
          onchange={(e) => voice.update({ mode: e.currentTarget.value as "vad" | "ptt" })}
        >
          <option value="vad">Când vorbesc (automat)</option>
          <option value="ptt">Cât țin o tastă (PTT)</option>
        </select>
      </label>
      {#if voice.settings.mode === "vad"}
        <label>
          <span class="muted small">Prag: {Math.round(voice.settings.threshold_db)} dB (spre dreapta: mai puțin sensibil)</span>
          <input
            type="range"
            min="-80"
            max="0"
            step="1"
            value={voice.settings.threshold_db}
            oninput={(e) => voice.settings && (voice.settings.threshold_db = e.currentTarget.valueAsNumber)}
            onchange={(e) => voice.update({ threshold_db: e.currentTarget.valueAsNumber })}
          />
        </label>
      {:else}
        <div class="row">
          <span class="muted small">Tasta</span>
          <button class="ghost" onclick={() => (choosingKey = true)}>
            {choosingKey ? "apasă o tastă…" : keyLabel(voice.settings.ptt_key)}
          </button>
        </div>
      {/if}
      <label>
        <span class="muted small">Microfon</span>
        <select
          value={voice.settings.input_device ?? ""}
          onchange={(e) => voice.update({ input_device: e.currentTarget.value || null })}
        >
          <option value="">Implicit al sistemului</option>
          {#each devices as d (d)}<option value={d}>{d}</option>{/each}
        </select>
      </label>
    </div>
  {/if}
</div>

<style>
  .voice {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.6rem;
  }
  .top,
  .row {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: 0.5rem;
  }
  h3 {
    margin: 0;
    font-size: 1.05rem;
  }
  p {
    margin: 0;
  }
  .small {
    font-size: 0.8rem;
  }
  .error {
    color: var(--danger-text);
  }
  .buttons {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
  }
  .mute {
    padding: 0.45rem 0.9rem;
    border-radius: 999px;
    background: var(--hover);
    color: var(--text);
  }
  .mute.on {
    background: var(--danger-bg);
    color: var(--danger-text);
  }
  .meter {
    position: relative;
    height: 8px;
    border-radius: 999px;
    background: var(--hover);
  }
  .fill {
    height: 100%;
    border-radius: 999px;
    background: var(--border);
  }
  .meter.live .fill {
    background: var(--green-light);
  }
  .mark {
    position: absolute;
    top: -3px;
    width: 2px;
    height: 14px;
    background: var(--accent);
  }
  .settings,
  .settings label {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }
  .settings {
    gap: 0.75rem;
    border-top: 1px solid var(--border);
    padding-top: 0.75rem;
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
</style>
