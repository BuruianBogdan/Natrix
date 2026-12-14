<script lang="ts">
  // Ecranul Camere: Lobby (creează / intră) sau camera curentă.
  import ConnectionBadge from "./ConnectionBadge.svelte";
  import Logo from "./Logo.svelte";
  import RoomQueue from "./RoomQueue.svelte";
  import { netApi, normalizeCode, normalizeServerUrl } from "./net";
  import { rooms } from "./room.svelte";
  import { voice } from "./voice.svelte";
  import VoicePanel from "./VoicePanel.svelte";

  /** Membrul al cărui volum îl reglăm acum. */
  let adjusting = $state<string | null>(null);

  let codeInput = $state("");
  let copied = $state<"code" | "link" | null>(null);
  let connected = $derived(rooms.status?.state === "Connected");
  let validCode = $derived(normalizeCode(codeInput));

  function join(e: SubmitEvent) {
    e.preventDefault();
    if (validCode) rooms.join(validCode);
  }

  // Adresa serverului: `null` = nu o edităm acum.
  let serverInput = $state<string | null>(null);
  let validServer = $derived(normalizeServerUrl(serverInput ?? ""));

  async function saveServer(e: SubmitEvent) {
    e.preventDefault();
    if (!validServer) return;
    await rooms.setServer(validServer);
    serverInput = null;
  }

  async function copy(what: "code" | "link") {
    if (!rooms.room) return;
    const { code } = rooms.room;
    await navigator.clipboard.writeText(what === "code" ? code : await netApi.inviteLink(code));
    copied = what;
    setTimeout(() => (copied = null), 1500);
  }

  // În starea Waiting: ✓ gata, ✗ îi lipsește piesa, … încă se încarcă.
  function readyMark(deviceId: string) {
    const r = rooms.readiness;
    if (!r || !rooms.playback?.waiting) return null;
    if (r.ready.includes(deviceId)) return { sign: "✓", cls: "ok", title: "Piesa e încărcată" };
    if (r.missing.includes(deviceId)) return { sign: "✗", cls: "no", title: "Nu are piesa" };
    return { sign: "…", cls: "wait", title: "Se încarcă" };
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
      <div class="side">
      <div class="code-card">
        <span class="muted small">Cod de invitație</span>
        <div class="code">{prettyCode}</div>
        <div class="copy">
          <button class="ghost" onclick={() => copy("code")}>{copied === "code" ? "✓ Copiat" : "Copiază cod"}</button>
          <button class="ghost" onclick={() => copy("link")}>{copied === "link" ? "✓ Copiat" : "Copiază link"}</button>
        </div>
        <span class="muted small">Linkul deschide Natrix direct în cameră.</span>
      </div>

      <VoicePanel />

      <div class="members">
        <h3>Membri <span class="muted">· {rooms.room.members.length}</span></h3>
        <ul>
          {#each rooms.room.members as m (m.device_id)}
            {@const v = rooms.voiceOf(m.device_id)}
            <li class:offline={!m.connected}>
              <span class="avatar" class:speaking={v?.speaking && !v.muted}>{m.name.slice(0, 1).toUpperCase()}</span>
              <span class="name">
                {m.name}
                {#if m.device_id === rooms.myId}<span class="muted">(tu)</span>{/if}
              </span>
              {#if m.device_id === rooms.room.host_id}
                <span class="crown" title="Host">👑</span>
              {/if}
              {#if v}
                <span class="muted small">{v.muted ? "pe mut" : v.speaking ? "vorbește" : "în voice"}</span>
                {#if m.device_id !== rooms.myId}
                  <button
                    class="volume"
                    class:active={adjusting === m.device_id}
                    title="Volumul lui {m.name}"
                    onclick={() => (adjusting = adjusting === m.device_id ? null : m.device_id)}
                  >
                    {Math.round(voice.volumeOf(m.device_id) * 100)}%
                  </button>
                {/if}
              {/if}
              {#if !m.connected}
                <span class="muted small">se reconectează…</span>
              {/if}
              {#if readyMark(m.device_id)}
                {@const mark = readyMark(m.device_id)!}
                <span class="mark {mark.cls}" title={mark.title}>{mark.sign}</span>
              {/if}
              {#if v && adjusting === m.device_id}
                <input
                  class="slider"
                  type="range"
                  min="0"
                  max="2"
                  step="0.05"
                  aria-label="Volumul lui {m.name}"
                  value={voice.volumeOf(m.device_id)}
                  onchange={(e) => voice.setVolume(m.device_id, e.currentTarget.valueAsNumber)}
                  ondblclick={() => voice.setVolume(m.device_id, 1)}
                />
              {/if}
            </li>
          {/each}
        </ul>

        {#if rooms.amHost}
          <label class="switch">
            <input
              type="checkbox"
              checked={rooms.room.host_only}
              onchange={(e) => rooms.request(netApi.setHostOnly(e.currentTarget.checked))}
            />
            <span class="track"><span class="knob"></span></span>
            Doar eu controlez redarea
          </label>
        {:else if rooms.room.host_only}
          <p class="muted small">👑 Doar host-ul controlează redarea. Tu poți adăuga piese în coadă.</p>
        {/if}

        <button class="leave" onclick={() => rooms.leave()}>Ieși din cameră</button>
      </div>
      </div>
      <RoomQueue />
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
    <form class="server" onsubmit={saveServer}>
      {#if serverInput === null}
        <span class="muted small">Server: {rooms.profile?.server_url}</span>
        <button type="button" class="ghost small" onclick={() => (serverInput = rooms.profile?.server_url ?? "")}>
          Schimbă
        </button>
      {:else}
        <input bind:value={serverInput} placeholder="ex. 100.64.0.7" spellcheck="false" autocomplete="off" />
        <button class="primary" disabled={!validServer}>Salvează</button>
        <button type="button" class="ghost" onclick={() => (serverInput = null)}>Renunță</button>
      {/if}
    </form>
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
  .server {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    margin-top: 1rem;
    max-width: 640px;
  }
  .server input {
    flex: 1;
  }
  .hint {
    margin-top: 1rem;
    font-size: 0.85rem;
  }
  .room {
    display: grid;
    grid-template-columns: minmax(240px, 280px) 1fr;
    gap: 1.5rem;
    align-items: start;
  }
  .side {
    display: flex;
    flex-direction: column;
    gap: 1.25rem;
  }
  .mark {
    font-weight: 700;
    width: 1rem;
    text-align: center;
  }
  .mark.ok {
    color: var(--green-light);
  }
  .mark.no {
    color: var(--danger);
  }
  .mark.wait {
    color: var(--accent);
  }
  .switch {
    display: flex;
    align-items: center;
    gap: 0.6rem;
    font-size: 0.9rem;
    margin-bottom: 1rem;
    cursor: pointer;
    user-select: none;
  }
  .switch input {
    display: none;
  }
  .switch .track {
    width: 34px;
    height: 18px;
    border-radius: 999px;
    background: var(--border);
    position: relative;
    transition: background 0.15s;
  }
  .switch .knob {
    position: absolute;
    top: 2px;
    left: 2px;
    width: 14px;
    height: 14px;
    border-radius: 50%;
    background: var(--text);
    transition: transform 0.15s;
  }
  .switch input:checked + .track {
    background: var(--green);
  }
  .switch input:checked + .track .knob {
    transform: translateX(16px);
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
  .members li {
    flex-wrap: wrap;
  }
  .volume {
    padding: 0.1rem 0.45rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: transparent;
    color: var(--muted);
    font-size: 0.75rem;
  }
  .volume.active {
    color: var(--accent);
    border-color: var(--accent);
  }
  .slider {
    flex-basis: 100%;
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
  .avatar.speaking {
    box-shadow: 0 0 0 3px var(--green-light);
  }
  .name {
    flex: 1;
  }
  .crown {
    font-size: 1.05rem;
  }
  .leave {
    background: transparent;
    border: 1px solid var(--danger);
    color: var(--danger-text);
    padding: 0.45rem 0.9rem;
    border-radius: 999px;
  }
  .leave:hover {
    background: var(--danger-bg);
  }
  .copy {
    display: flex;
    gap: 0.4rem;
  }
  .copy button {
    flex: 1;
    padding-inline: 0.4rem;
    font-size: 0.82rem;
    white-space: nowrap;
  }
</style>
