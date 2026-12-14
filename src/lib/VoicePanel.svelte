<script lang="ts">
  // Vocea camerei: intrare / ieșire, microfon, deafen și nivelul microfonului.
  import { openPage } from "./links";
  import MicMeter from "./MicMeter.svelte";
  import Spinner from "./Spinner.svelte";
  import { ui } from "./ui.svelte";
  import { keyLabel, voice } from "./voice.svelte";
</script>

<div class="voice">
  <div class="top">
    <h3>Voice</h3>
    {#if voice.status?.state === "Connecting"}<span class="muted small connecting"><Spinner size={13} /> se conectează…</span>{/if}
    <button class="ghost small" onclick={() => (ui.settings = "voice")}>Setări</button>
  </div>

  {#if voice.active}
    <div class="buttons">
      <button class="toggle" class:off={voice.micOff} onclick={voice.toggleMute}>
        {voice.micOff ? "Microfon oprit" : "Microfon pornit"}
      </button>
      <button class="toggle" class:off={voice.status?.deafened} onclick={voice.toggleDeafen}>
        {voice.status?.deafened ? "Sunet oprit" : "Sunet pornit"}
      </button>
    </div>
    {#if voice.connected && !voice.micOff}
      <MicMeter />
      {#if voice.settings?.mode === "ptt"}
        <p class="muted small">Ține apăsat <b>{keyLabel(voice.settings.ptt_key)}</b> ca să vorbești. Pentru joc alege o scurtătură globală în Setări.</p>
      {/if}
    {/if}
    <button class="ghost" onclick={voice.leave}>Ieși din voice</button>
  {:else}
    <button class="primary" onclick={voice.join}>Intră în voice</button>
    {#if !voice.settings?.echo_cancellation}
      <p class="muted small">Asculți din boxe? Pornește anularea ecoului din setări.</p>
    {/if}
  {/if}

  {#if voice.status?.error}<p class="error small">{voice.status.error}</p>{/if}
  {#if voice.status?.mic_blocked}
    <p class="error small">
      {voice.status.mic_error}
      <button class="link" onclick={() => openPage("mic_permission")}>Deschide setările</button>
    </p>
  {:else if voice.status?.mic_error}
    <p class="error small">Microfon: {voice.status.mic_error}</p>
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
  .top {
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
  .connecting {
    display: inline-flex;
    align-items: center;
    gap: 0.35rem;
  }
  .buttons {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.5rem;
  }
  .toggle {
    padding: 0.5rem 0.4rem;
    border-radius: 8px;
    background: var(--hover);
    color: var(--text);
    font-size: 0.85rem;
  }
  .toggle.off {
    background: var(--danger-bg);
    color: var(--danger-text);
  }
</style>
