<script lang="ts">
  // Fila „Overlay". Cât e deschisă, overlay-ul arată un exemplu, ca să vezi
  // unde stă chiar dacă nu se redă nimic.
  import { onMount } from "svelte";
  import { desktopApi, type Corner, type DesktopPrefs, type OverlayPrefs } from "./desktop";

  const CORNERS: [Corner, string][] = [
    ["top_left", "Stânga sus"],
    ["top_center", "Centru sus"],
    ["top_right", "Dreapta sus"],
    ["bottom_left", "Stânga jos"],
    ["bottom_right", "Dreapta jos"],
  ];

  let prefs = $state<DesktopPrefs | null>(null);

  onMount(() => {
    desktopApi.get().then((p) => (prefs = p));
    desktopApi.overlayPreview(true);
    return () => desktopApi.overlayPreview(false);
  });

  function update(change: Partial<OverlayPrefs>) {
    if (!prefs) return;
    prefs.overlay = { ...prefs.overlay, ...change };
    return desktopApi.set($state.snapshot(prefs));
  }
</script>

{#if prefs}
  {@const o = prefs.overlay}
  <label class="switch">
    <input type="checkbox" checked={o.enabled} onchange={(e) => update({ enabled: e.currentTarget.checked })} />
    <span>Arată peste joc cine vorbește și ce se aude</span>
  </label>
  <p class="notice">
    Merge doar peste jocuri în modul <b>windowed</b> sau <b>borderless</b>, nu în fullscreen exclusiv. E o fereastră
    obișnuită prin care trec click-urile: nu se atinge de joc.
  </p>

  <fieldset disabled={!o.enabled}>
    <h3>Poziție</h3>
    <div class="corners">
      {#each CORNERS as [corner, label] (corner)}
        <button class:active={o.corner === corner} onclick={() => update({ corner })}>{label}</button>
      {/each}
    </div>
    <label class="row">
      <span>Mărime</span>
      <input
        type="range"
        min="0.75"
        max="2"
        step="0.05"
        value={o.scale}
        oninput={(e) => update({ scale: e.currentTarget.valueAsNumber })}
      />
      <span class="value">{Math.round(o.scale * 100)}%</span>
    </label>
    <label class="row">
      <span>Opacitate</span>
      <input
        type="range"
        min="0.2"
        max="1"
        step="0.05"
        value={o.opacity}
        oninput={(e) => update({ opacity: e.currentTarget.valueAsNumber })}
      />
      <span class="value">{Math.round(o.opacity * 100)}%</span>
    </label>
    <p class="muted">Cât e deschisă fila asta, vezi un exemplu pe ecran. În rest dispare când e liniște.</p>
  </fieldset>
{/if}

<style>
  h3 {
    margin: 1rem 0 0.45rem;
    font-size: 1rem;
  }
  p {
    margin: 0.75rem 0 0;
    font-size: 0.82rem;
  }
  fieldset {
    margin: 0;
    padding: 0;
    border: none;
  }
  fieldset:disabled {
    opacity: 0.5;
  }
  .switch {
    display: flex;
    gap: 0.6rem;
    margin-top: 1rem;
    font-size: 0.95rem;
    cursor: pointer;
  }
  .notice {
    padding: 0.6rem 0.75rem;
    border-left: 3px solid var(--accent);
    background: var(--hover);
    border-radius: 0 6px 6px 0;
  }
  .corners {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
  }
  .corners button {
    padding: 0.4rem 0.7rem;
    border-radius: 8px;
    background: var(--hover);
    color: var(--muted);
    font-size: 0.85rem;
  }
  .corners button.active {
    background: var(--green-dark);
    color: var(--text);
  }
  .row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-top: 0.8rem;
    font-size: 0.9rem;
  }
  .row span:first-child {
    width: 5rem;
  }
  .row input {
    flex: 1;
  }
  .value {
    width: 3rem;
    text-align: right;
  }
  input[type="checkbox"] {
    accent-color: var(--green);
  }
</style>
