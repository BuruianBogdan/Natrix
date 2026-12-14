<script lang="ts">
  // Adresa serverului, cu verificarea pe loc. Folosită la prima pornire și în
  // ecranul Camere.
  import Icon from "./Icon.svelte";
  import { normalizeServerUrl } from "./net";
  import { rooms } from "./room.svelte";
  import Spinner from "./Spinner.svelte";

  let { initial = "", onsaved }: { initial?: string; onsaved?: () => void } = $props();
  // svelte-ignore state_referenced_locally
  let input = $state(initial);
  let valid = $derived(normalizeServerUrl(input));
  /** Am încercat adresa scrisă acum? */
  let tried = $state<string | null>(null);
  let state_ = $derived(rooms.status?.state);

  async function save(e: SubmitEvent) {
    e.preventDefault();
    if (!valid) return;
    await rooms.setServer(valid);
    tried = valid;
    onsaved?.();
  }
</script>

<form onsubmit={save}>
  <input bind:value={input} placeholder="ex. 100.64.0.7" spellcheck="false" autocomplete="off" aria-label="Adresa serverului" />
  <button class="primary" disabled={!valid}>Verifică</button>
</form>
{#if input.trim() && !valid}
  <p class="error">Adresa nu arată bine. Scrie-o exact cum ai primit-o, de exemplu 100.64.0.7.</p>
{:else if tried && tried === valid}
  {#if state_ === "Connected"}
    <p class="ok"><Icon name="check" size={16} /> Conectat. Serverul răspunde.</p>
  {:else if rooms.status?.last_error}
    <p class="error">{rooms.status.last_error}</p>
  {:else}
    <p class="wait"><Spinner /> Mă conectez…</p>
  {/if}
{/if}

<style>
  form {
    display: flex;
    gap: 0.6rem;
  }
  input {
    flex: 1;
    min-width: 0;
  }
  p {
    display: flex;
    align-items: center;
    gap: 0.45rem;
    margin: 0.6rem 0 0;
    font-size: 0.85rem;
    text-align: left;
  }
  .error {
    color: var(--danger-text);
  }
  .ok {
    color: var(--green-light);
  }
  .wait {
    color: var(--muted);
  }
</style>
