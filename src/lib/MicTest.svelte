<script lang="ts">
  // Testul de microfon: vorbești câteva secunde, apoi te auzi ca prietenii.
  // Îl folosesc setările vocii și prima pornire.
  import { onMount } from "svelte";
  import { openPage } from "./links";
  import { voice } from "./voice.svelte";

  let test = $derived(voice.status?.test ?? "Off");

  // Ai plecat de pe ecran: oprim și înregistrarea.
  onMount(() => () => {
    if (voice.status?.test === "Recording") voice.testStop();
  });
</script>

<div class="row">
  <button type="button" class="ghost" onclick={test === "Off" ? voice.testStart : voice.testStop}>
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
{#if voice.status?.mic_blocked}
  <p class="error">
    {voice.status.mic_error ?? voice.status.test_error}
    <button type="button" class="link" onclick={() => openPage("mic_permission")}>Deschide setările</button>
  </p>
{:else if voice.status?.test_error || voice.status?.mic_error}
  <p class="error">Microfon: {voice.status.test_error ?? voice.status.mic_error}</p>
{/if}

<style>
  .row {
    display: flex;
    align-items: center;
    gap: 0.75rem;
    margin-top: 0.6rem;
    font-size: 0.82rem;
    text-align: left;
  }
  .row .ghost {
    flex-shrink: 0;
  }
  p {
    margin: 0.5rem 0 0;
    font-size: 0.82rem;
    text-align: left;
  }
  .error {
    color: var(--danger-text);
  }
</style>
