<script lang="ts">
  // Dialogul pentru numele afișat: obligatoriu la prima pornire,
  // opțional mai târziu (click pe nume în bara laterală).
  import Logo from "./Logo.svelte";
  import { rooms } from "./room.svelte";

  let { onclose }: { onclose?: () => void } = $props();
  let name = $state(rooms.profile?.display_name ?? "");
  let busy = $state(false);
  let error = $state<string | null>(null);
  let firstTime = !rooms.profile?.display_name;

  async function save(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = null;
    try {
      await rooms.setName(name);
      onclose?.();
    } catch (err) {
      error = String(err);
    } finally {
      busy = false;
    }
  }
</script>

<div class="backdrop">
  <form class="dialog" onsubmit={save}>
    <Logo size={56} />
    <h2>{firstTime ? "Bun venit în Natrix" : "Numele tău"}</h2>
    <p class="muted">Cum să te vadă prietenii în cameră?</p>
    <!-- svelte-ignore a11y_autofocus -->
    <input bind:value={name} maxlength="32" placeholder="ex. Bogdan" autofocus />
    {#if error}<p class="error">{error}</p>{/if}
    <div class="actions">
      {#if !firstTime}
        <button type="button" class="ghost" onclick={() => onclose?.()}>Renunță</button>
      {/if}
      <button class="primary" disabled={busy || !name.trim()}>
        {firstTime ? "Intră" : "Salvează"}
      </button>
    </div>
  </form>
</div>

<style>
  .backdrop {
    position: fixed;
    inset: 0;
    background: var(--overlay);
    display: grid;
    place-items: center;
    z-index: 10;
  }
  .dialog {
    width: 340px;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 14px;
    padding: 1.75rem;
    display: flex;
    flex-direction: column;
    align-items: center;
    text-align: center;
    gap: 0.5rem;
  }
  h2 {
    margin: 0.5rem 0 0;
  }
  p {
    margin: 0;
  }
  input {
    width: 100%;
    box-sizing: border-box;
    margin-top: 0.75rem;
  }
  .error {
    color: var(--danger-text);
    font-size: 0.85rem;
  }
  .actions {
    display: flex;
    gap: 0.5rem;
    margin-top: 0.75rem;
  }
</style>
