<script lang="ts">
  // Fila „Scurtături": merg și cu alt program (sau joc) în față.
  import { onMount } from "svelte";
  import { chordLabel, chordOf, desktopApi, isMac, type Shortcut } from "./desktop";
  import { voice } from "./voice.svelte";

  let list = $state<Shortcut[]>([]);
  /** Acțiunea pentru care așteptăm o combinație. */
  let capturing = $state<string | null>(null);
  let refused = $state<{ action: string; text: string } | null>(null);

  const load = async () => (list = await desktopApi.shortcuts());

  onMount(() => {
    load();
    // Închizi fereastra în timp ce alegi: scurtăturile trebuie să revină.
    return () => {
      if (capturing) desktopApi.pauseShortcuts(false);
    };
  });

  async function start(action: string) {
    refused = null;
    capturing = action;
    // Altfel sistemul ar „înghiți" chiar combinația pe care vrei s-o apeși.
    await desktopApi.pauseShortcuts(true);
  }

  async function stop() {
    if (!capturing) return;
    capturing = null;
    await desktopApi.pauseShortcuts(false);
    await load();
  }

  async function onKey(e: KeyboardEvent) {
    if (!capturing) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    if (e.repeat) return;
    if (e.code === "Escape") return stop();
    const chord = chordOf(e);
    if (!chord) return;
    const action = capturing;
    try {
      await desktopApi.setShortcut(action, chord);
      refused = null;
    } catch (err) {
      refused = { action, text: `${chordLabel(chord)}: ${err}` };
    }
    await stop();
  }

  async function clear(action: string) {
    refused = null;
    await desktopApi.setShortcut(action, null);
    await load();
  }

  async function reset() {
    refused = null;
    await desktopApi.resetShortcuts();
    await load();
  }
</script>

<svelte:window onkeydowncapture={onKey} onblur={stop} />

<p class="muted intro">
  Merg și când ești în joc. Cât sunt active, combinațiile nu mai ajung la alte programe, deci alege unele pe care
  jocul nu le folosește.
</p>

<ul>
  {#each list as s (s.action)}
    <li>
      <span class="label">{s.label}</span>
      <button class="chord" class:active={capturing === s.action} class:bad={s.error} onclick={() => start(s.action)}>
        {capturing === s.action ? "apasă…" : s.chord ? chordLabel(s.chord) : "alege"}
      </button>
      <button class="icon" title="Fără scurtătură" disabled={!s.chord} onclick={() => clear(s.action)}>✕</button>
      {#if refused?.action === s.action}
        <span class="error">{refused.text}</span>
      {:else if s.error}
        <span class="error">{s.error}</span>
      {:else if s.action === "push_to_talk" && s.chord && voice.settings?.mode !== "ptt"}
        <span class="note">
          Acum te aud când vorbești.
          <button class="link" onclick={() => voice.update({ mode: "ptt" })}>Treci pe push-to-talk</button>
        </span>
      {/if}
    </li>
  {/each}
</ul>

<p class="muted">
  Push-to-talk merge și cât ții Shift sau Ctrl. Pentru el alege o tastă care nu scrie nimic: F1–F24, tastele
  numerice sau Insert.
  {#if isMac}
    Pe Mac, F1–F12 se apasă împreună cu <b>fn</b>, dacă nu ai ales „Folosește tastele F1, F2 ca taste funcționale
    standard” în Configurări sistem.
  {/if}
</p>
<button class="ghost" onclick={reset}>Revino la cele implicite</button>

<style>
  .intro {
    margin: 1rem 0 0.5rem;
  }
  p {
    margin: 0.75rem 0;
    font-size: 0.82rem;
  }
  ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }
  li {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.5rem;
    padding: 0.3rem 0;
    font-size: 0.9rem;
  }
  .label {
    flex: 1;
  }
  .chord {
    min-width: 8.5rem;
    padding: 0.35rem 0.7rem;
    background: var(--hover);
    border: 1px solid var(--border);
    border-radius: 6px;
    letter-spacing: 0.08em;
  }
  .chord.active {
    border-color: var(--accent);
    color: var(--accent);
  }
  .chord.bad {
    border-color: var(--danger);
  }
  .error,
  .note {
    flex-basis: 100%;
    font-size: 0.8rem;
  }
  .error {
    color: var(--danger-text);
  }
  .note {
    color: var(--muted);
  }
  .link {
    padding: 0;
    background: none;
    color: var(--accent);
    text-decoration: underline;
  }
</style>
