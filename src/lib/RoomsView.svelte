<script lang="ts">
  // Ecranul Camere: Lobby (creează / intră) sau camera curentă.
  import ConnectionBadge from "./ConnectionBadge.svelte";
  import Logo from "./Logo.svelte";
  import { normalizeCode } from "./net";
  import { rooms } from "./room.svelte";

  let codeInput = $state("");
  let copied = $state(false);
  let connected = $derived(rooms.status?.state === "Connected");
  let validCode = $derived(normalizeCode(codeInput));

  function join(e: SubmitEvent) {
    e.preventDefault();
    if (validCode) rooms.join(validCode);
  }

  async function copyCode() {
    if (!rooms.room) return;
    await navigator.clipboard.writeText(rooms.room.code);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }

  // Codul afișat în două grupe, mai ușor de dictat: „K7M PQ2”.
  let prettyCode = $derived(rooms.room ? `${rooms.room.code.slice(0, 3)} ${rooms.room.code.slice(3)}` : "");
</script>

<section class="rooms">
  <header>
    <h2>{rooms.room ? "Camera ta" : "Camere"}</h2>
    <ConnectionBadge />
  </header>

  {#if rooms.room}
    <div class="room">
      <div class="code-card">
        <span class="muted small">Cod de invitație</span>
        <div class="code">{prettyCode}</div>
        <button class="ghost" onclick={copyCode}>{copied ? "✓ Copiat" : "Copiază codul"}</button>
        <span class="muted small">Trimite-l prietenilor ca să intre în cameră.</span>
      </div>

      <div class="members">
        <h3>Membri <span class="muted">· {rooms.room.members.length}</span></h3>
        <ul>
          {#each rooms.room.members as m (m.device_id)}
            <li class:offline={!m.connected}>
              <span class="avatar">{m.name.slice(0, 1).toUpperCase()}</span>
              <span class="name">
                {m.name}
                {#if m.device_id === rooms.myId}<span class="muted">(tu)</span>{/if}
              </span>
              {#if m.device_id === rooms.room.host_id}
                <span class="crown" title="Host">👑</span>
              {/if}
              {#if !m.connected}
                <span class="muted small">se reconectează…</span>
              {/if}
            </li>
          {/each}
        </ul>
        <button class="leave" onclick={() => rooms.leave()}>Ieși din cameră</button>
      </div>
    </div>
  {:else}
    <div class="lobby">
      <div class="card">
        <Logo size={44} />
        <h3>Creează o cameră</h3>
        <p class="muted">Primești un cod pe care îl dai prietenilor.</p>
        <button class="primary" disabled={!connected} onclick={() => rooms.create()}>Creează cameră</button>
      </div>
      <form class="card" onsubmit={join}>
        <div class="join-icon">⇥</div>
        <h3>Intră într-o cameră</h3>
        <p class="muted">Scrie codul de 6 caractere primit.</p>
        <input
          class="code-input"
          bind:value={codeInput}
          maxlength="7"
          placeholder="K7M PQ2"
          spellcheck="false"
          autocomplete="off"
        />
        <button class="primary" disabled={!connected || !validCode}>Intră</button>
      </form>
    </div>
    {#if !connected}
      <p class="muted hint">
        {#if rooms.status?.state === "Failed"}
          {rooms.status.last_error}
        {:else}
          Aștept conexiunea cu serverul ({rooms.profile?.server_url})…
        {/if}
      </p>
    {/if}
  {/if}
</section>

<style>
  .rooms {
    flex: 1;
    display: flex;
    flex-direction: column;
    min-height: 0;
    padding: 1.25rem 1.5rem;
    overflow-y: auto;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 1.5rem;
  }
  h2 {
    margin: 0;
    font-size: 1.4rem;
  }
  h3 {
    margin: 0;
    font-size: 1.05rem;
  }
  .small {
    font-size: 0.8rem;
  }
  .lobby {
    display: grid;
    grid-template-columns: repeat(auto-fit, minmax(240px, 1fr));
    gap: 1rem;
    max-width: 640px;
  }
  .card {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 1.5rem;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 0.6rem;
  }
  .card p {
    margin: 0;
    font-size: 0.9rem;
  }
  .join-icon {
    font-size: 1.9rem;
    color: var(--green);
    line-height: 44px;
  }
  .code-input {
    width: 100%;
    box-sizing: border-box;
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: 1.3rem;
    letter-spacing: 0.2em;
    text-transform: uppercase;
    text-align: center;
  }
  .hint {
    margin-top: 1rem;
    font-size: 0.85rem;
  }
  .room {
    display: grid;
    grid-template-columns: minmax(240px, 300px) 1fr;
    gap: 1.25rem;
    align-items: start;
  }
  .code-card {
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 12px;
    padding: 1.5rem;
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 0.6rem;
    text-align: center;
  }
  .code {
    font-family: ui-monospace, "SF Mono", Menlo, monospace;
    font-size: 2.6rem;
    font-weight: 700;
    letter-spacing: 0.12em;
    color: var(--accent);
    user-select: all;
  }
  .members ul {
    list-style: none;
    padding: 0;
    margin: 0.75rem 0 1rem;
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
  }
  .members li {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    padding: 0.55rem 0.75rem;
    border-radius: 8px;
    background: var(--hover);
  }
  .members li.offline {
    opacity: 0.55;
  }
  .avatar {
    width: 30px;
    height: 30px;
    border-radius: 50%;
    display: grid;
    place-items: center;
    background: var(--green-dark);
    color: var(--text);
    font-weight: 700;
    font-size: 0.9rem;
  }
  .name {
    flex: 1;
  }
  .crown {
    font-size: 1.05rem;
  }
  .leave {
    background: transparent;
    border: 1px solid #7a2f29;
    color: #f2a59f;
    padding: 0.45rem 0.9rem;
    border-radius: 999px;
  }
  .leave:hover {
    background: #4a1f1c;
  }
</style>
