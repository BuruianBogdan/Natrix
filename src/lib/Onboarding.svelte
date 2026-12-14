<script lang="ts">
  // Prima pornire: nume, muzică, sunet, server. Fiecare pas în afară de nume
  // se poate sări; totul se poate schimba apoi din Setări și din Camere.
  import { onMount } from "svelte";
  import { api } from "./api";
  import Icon from "./Icon.svelte";
  import { library } from "./library.svelte";
  import { openPage } from "./links";
  import Logo from "./Logo.svelte";
  import MicMeter from "./MicMeter.svelte";
  import MicTest from "./MicTest.svelte";
  import { rooms } from "./room.svelte";
  import ServerForm from "./ServerForm.svelte";
  import Spinner from "./Spinner.svelte";
  import { ui } from "./ui.svelte";
  import { voice } from "./voice.svelte";

  const STEPS = ["Nume", "Muzică", "Sunet", "Server"];
  let step = $state(0);

  let name = $state(rooms.profile?.display_name ?? "");
  let busy = $state(false);
  let error = $state<string | null>(null);

  let outputs = $state<string[]>([]);
  let output = $state("");
  let inputs = $state<string[]>([]);

  let host = $state<"friend" | "me">("friend");
  let connected = $derived(rooms.status?.state === "Connected");
  let missingServer = $derived(!connected && step === 3);

  onMount(() => {
    api.listOutputDevices().then((d) => (outputs = d));
    api.getOutputDevice().then((d) => (output = d ?? ""));
    voice.inputDevices().then((d) => (inputs = d));
  });

  async function saveName(e: SubmitEvent) {
    e.preventDefault();
    busy = true;
    error = null;
    try {
      await rooms.setName(name);
      step = 1;
    } catch (err) {
      error = String(err);
    }
    busy = false;
  }

  async function finish() {
    await rooms.finishSetup();
    // Dacă a venit printr-un link, e deja în cameră.
    ui.screen = rooms.inRoom || library.all.length > 0 ? "rooms" : "library";
  }
</script>

<div class="screen">
  <div class="card">
    <header>
      <Logo size={44} />
      <ol aria-label="Pașii">
        {#each STEPS as label, i (label)}
          <li class:done={i < step} class:now={i === step} aria-current={i === step ? "step" : undefined}>{label}</li>
        {/each}
      </ol>
    </header>

    {#if step === 0}
      <form onsubmit={saveName}>
        <h1>Bun venit în Natrix</h1>
        <p class="muted">Asculți muzică în același timp cu prietenii și vorbiți peste ea. Cum să te vadă ei?</p>
        <!-- svelte-ignore a11y_autofocus -->
        <input bind:value={name} maxlength="32" placeholder="ex. Bogdan" aria-label="Numele tău" autofocus />
        {#if error}<p class="error">{error}</p>{/if}
        <footer>
          <button class="primary" disabled={busy || !name.trim()}>Continuă</button>
        </footer>
      </form>
    {:else if step === 1}
      <h1>Unde ți-e muzica?</h1>
      <p class="muted">
        Alege folderul cu fișierele tale (mp3, flac, ogg, wav, m4a). Fiecare ascultă copia lui: piesele nu pleacă de pe
        calculatorul tău, deci prietenii au nevoie și ei de ele.
      </p>
      <button class="ghost" onclick={() => library.addFolder()} disabled={!!library.scan}>
        {library.all.length ? "Adaugă alt folder" : "Alege folderul"}
      </button>
      {#if library.scan}
        <p class="line">
          <Spinner />
          {library.scan.total ? `Citesc piesele: ${library.scan.done} din ${library.scan.total}` : "Caut piese…"}
        </p>
        {#if library.scan.total}<progress max={library.scan.total} value={library.scan.done}></progress>{/if}
      {:else if library.all.length}
        <p class="line ok"><Icon name="check" size={16} /> {library.all.length} {library.all.length === 1 ? "piesă găsită" : "piese găsite"}</p>
      {/if}
      <footer>
        <button class="ghost" onclick={() => (step = 0)}>Înapoi</button>
        <button class="primary" onclick={() => (step = 2)}>{library.all.length || library.scan ? "Continuă" : "Mai târziu"}</button>
      </footer>
    {:else if step === 2}
      <h1>Auzi și te auzi?</h1>
      <p class="muted">Pune-ți căștile. Cu boxe, prietenii s-ar auzi pe ei înșiși prin microfonul tău.</p>

      <h2>Căști</h2>
      <div class="row">
        <select bind:value={output} aria-label="Ieșirea audio" onchange={() => api.setOutputDevice(output || null)}>
          <option value="">Implicite ale sistemului</option>
          {#each outputs as d (d)}<option value={d}>{d}</option>{/each}
        </select>
        <button class="ghost" onclick={() => api.playTestSound()}>Redă trei clicuri</button>
      </div>

      <h2>Microfon</h2>
      <select
        value={voice.settings?.input_device ?? ""}
        aria-label="Microfonul"
        onchange={(e) => voice.update({ input_device: e.currentTarget.value || null })}
      >
        <option value="">Implicit al sistemului</option>
        {#each inputs as d (d)}<option value={d}>{d}</option>{/each}
      </select>
      <div class="meter"><MicMeter /></div>
      <MicTest />
      <footer>
        <button class="ghost" onclick={() => (step = 1)}>Înapoi</button>
        <button class="primary" onclick={() => (step = 3)}>Continuă</button>
      </footer>
    {:else}
      <h1>La ce server vă întâlniți?</h1>
      <p class="muted">Unul dintre voi ține serverul pe calculatorul lui. El doar vă sincronizează: muzica nu trece prin el.</p>
      <div class="choice">
        <button class:active={host === "friend"} onclick={() => (host = "friend")}>Îl ține un prieten</button>
        <button class:active={host === "me"} onclick={() => (host = "me")}>Îl țin eu</button>
      </div>
      {#if host === "friend"}
        <ol class="guide">
          <li>
            Instalează <button class="link" onclick={() => openPage("tailscale")}>Tailscale</button> (gratuit) și
            conectează-te. Face o rețea privată între voi, fără setări în router.
          </li>
          <li>Deschide invitația Tailscale primită de la prieten și accept-o.</li>
          <li>Cere-i adresa serverului (începe cu 100.) și scrie-o aici:</li>
        </ol>
        <ServerForm />
      {:else}
        <ol class="guide">
          <li>Pornește serverul din folderul proiectului: <code>./scripts/start-server.sh</code></li>
          <li>Scriptul îți arată și adresa pe care o dai prietenilor. Pașii pentru Tailscale sunt în docs/BETA.md.</li>
          <li>Tu te conectezi la propriul calculator:</li>
        </ol>
        <ServerForm initial="localhost" />
      {/if}
      <footer>
        <button class="ghost" onclick={() => (step = 2)}>Înapoi</button>
        <button class="primary" onclick={finish}>{missingServer ? "Termină fără server" : "Gata"}</button>
      </footer>
    {/if}
  </div>
</div>

<style>
  .screen {
    position: fixed;
    inset: 0;
    z-index: 12;
    display: grid;
    /* Ancorat sus: cardul nu sare când apare un mesaj. */
    place-items: start center;
    overflow-y: auto;
    padding: 10vh 1.5rem 1.5rem;
    background: radial-gradient(120% 90% at 0% 0%, var(--bg-top) 0%, var(--bg) 60%);
  }
  .card {
    width: min(520px, 100%);
    box-sizing: border-box;
    padding: 1.75rem 2rem;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: 16px;
  }
  header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    margin-bottom: 1.5rem;
  }
  header ol {
    display: flex;
    gap: 1.1rem;
    margin: 0;
    padding: 0;
    list-style: none;
    font-size: 0.8rem;
    color: var(--muted);
  }
  header li {
    padding-bottom: 0.3rem;
    border-bottom: 2px solid var(--border);
  }
  header li.done {
    border-color: var(--green);
  }
  header li.now {
    color: var(--text);
    border-color: var(--accent);
  }
  h1 {
    margin: 0 0 0.4rem;
    font-size: 1.4rem;
  }
  h2 {
    margin: 1.1rem 0 0.4rem;
    font-size: 0.95rem;
  }
  p {
    margin: 0 0 1rem;
    font-size: 0.92rem;
    line-height: 1.45;
  }
  form input {
    width: 100%;
    box-sizing: border-box;
  }
  select {
    width: 100%;
  }
  .row {
    display: flex;
    gap: 0.6rem;
  }
  .row select {
    flex: 1;
    min-width: 0;
  }
  .row button {
    flex-shrink: 0;
  }
  .meter {
    margin-top: 0.75rem;
  }
  .line {
    display: flex;
    align-items: center;
    gap: 0.5rem;
    margin: 0.9rem 0 0.5rem;
  }
  .ok {
    color: var(--green-light);
  }
  .error {
    margin: 0.6rem 0 0;
    color: var(--danger-text);
  }
  .choice {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 0.5rem;
  }
  .choice button {
    padding: 0.6rem;
    border-radius: 8px;
    background: var(--hover);
    color: var(--muted);
  }
  .choice button.active {
    background: var(--green-dark);
    color: var(--text);
  }
  .guide {
    margin: 1rem 0;
    padding-left: 1.2rem;
    font-size: 0.9rem;
    line-height: 1.5;
  }
  .guide li {
    margin-bottom: 0.35rem;
  }
  code {
    padding: 0.1rem 0.35rem;
    background: var(--hover);
    border-radius: 4px;
    user-select: all;
  }
  footer {
    display: flex;
    justify-content: flex-end;
    gap: 0.6rem;
    margin-top: 1.6rem;
  }
</style>
