<script lang="ts">
  // VU-metrul microfonului. Cu `editable`, pragul activării vocale se trage
  // direct peste nivel: îl pui puțin deasupra zgomotului din cameră.
  import { onMount } from "svelte";
  import { voice, type MicLevel } from "./voice.svelte";

  let { editable = false }: { editable?: boolean } = $props();
  let mic = $state<MicLevel>({ level_db: -100, transmitting: false });

  let live = $derived(voice.status?.test === "Recording" || (voice.connected && !voice.micOff));
  let vad = $derived(voice.settings?.mode === "vad");
  // -80 dB = 0%, 0 dB = 100% (aceeași scară pentru nivel și prag).
  const percent = (db: number) => Math.min(100, Math.max(0, ((db + 80) / 80) * 100));

  onMount(() => {
    // De ~6 ori pe secundă și fără animație CSS: indicatorul nu are voie să
    // consume mai mult decât vocea însăși (animația redesena la 60 fps).
    const timer = setInterval(async () => {
      if (live && !document.hidden) mic = await voice.level();
    }, 160);
    return () => clearInterval(timer);
  });
</script>

<div class="meter" class:tall={editable} title={live && mic.transmitting ? "Te aud ceilalți" : "Nu se transmite"}>
  <div class="fill" class:on={mic.transmitting} style:width="{live ? percent(mic.level_db) : 0}%"></div>
  {#if vad && voice.settings}
    <div class="mark" style:left="{percent(voice.settings.threshold_db)}%"></div>
    {#if editable}
      <input
        type="range"
        min="-80"
        max="0"
        step="1"
        aria-label="Pragul activării vocale"
        value={voice.settings.threshold_db}
        oninput={(e) => voice.settings && (voice.settings.threshold_db = e.currentTarget.valueAsNumber)}
        onchange={(e) => voice.update({ threshold_db: e.currentTarget.valueAsNumber })}
      />
    {/if}
  {/if}
</div>

<style>
  .meter {
    position: relative;
    height: 8px;
    border-radius: 999px;
    background: var(--hover);
  }
  .tall {
    height: 20px;
    border-radius: 6px;
  }
  .fill {
    height: 100%;
    border-radius: inherit;
    background: var(--border);
  }
  .fill.on {
    background: var(--green-light);
  }
  .mark {
    position: absolute;
    top: -3px;
    bottom: -3px;
    width: 3px;
    margin-left: -1px;
    border-radius: 2px;
    background: var(--accent);
    pointer-events: none;
  }
  /* Slider invizibil peste VU-metru: se vede doar linia aurie a pragului. */
  input {
    position: absolute;
    inset: -4px 0;
    width: 100%;
    height: calc(100% + 8px);
    margin: 0;
    opacity: 0;
    cursor: ew-resize;
  }
</style>
