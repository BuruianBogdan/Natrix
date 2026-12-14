<script lang="ts">
  // Fila „Despre": versiunea, proiectul, jurnalul pentru bug report, licențele.
  import { onMount } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import { openPage } from "./links";
  import Logo from "./Logo.svelte";
  import { rooms } from "./room.svelte";
  import Spinner from "./Spinner.svelte";
  import { ui } from "./ui.svelte";

  /** static/licenses.json, generat cu `npm run licenses`. */
  interface License {
    name: string;
    text: string;
    used_by: string[];
  }

  let version = $state("");
  let licenses = $state.raw<License[] | null>(null);
  let showLicenses = $state(false);
  let saved = $state<string | null>(null);
  let error = $state<string | null>(null);

  onMount(() => {
    invoke<string>("app_version").then((v) => (version = v));
  });

  async function toggleLicenses() {
    showLicenses = !showLicenses;
    if (!showLicenses || licenses) return;
    try {
      licenses = await (await fetch("/licenses.json")).json();
    } catch (e) {
      error = `Nu pot citi licențele: ${e}`;
      showLicenses = false;
    }
  }

  async function exportReport() {
    error = saved = null;
    try {
      saved = await invoke<string | null>("export_report");
    } catch (e) {
      error = String(e);
    }
  }

  async function redoSetup() {
    ui.settings = null;
    await rooms.redoSetup();
  }
</script>

<section class="head">
  <Logo size={56} />
  <div>
    <b>Natrix {version}</b>
    <div class="muted">Ascultă împreună. Cod deschis, licență MIT.</div>
    <button class="link" onclick={() => openPage("repo")}>github.com/BuruianBogdan/Natrix</button>
  </div>
</section>

<h3>Ceva nu merge?</h3>
<p class="muted">
  Salvează jurnalul și trimite-l odată cu descrierea problemei. Nu pleacă nicăieri singur. Nu conține numele tău, dar
  conține adresa serverului, codurile camerelor și numele pieselor. Pe GitHub e public: dacă te deranjează, trimite-l
  direct lui Bogdan.
</p>
<div class="row">
  <button class="primary" onclick={exportReport}>Exportă jurnalul pentru bug report</button>
  <button class="ghost" onclick={() => openPage("issues")}>Raportează pe GitHub</button>
</div>
{#if saved}<p class="ok">Salvat: {saved}</p>{/if}
{#if error}<p class="error">{error}</p>{/if}

<h3>Configurare</h3>
<button class="ghost" onclick={redoSetup}>Reia pașii de la prima pornire</button>

<h3>Componente folosite</h3>
<button class="ghost" onclick={toggleLicenses}>{showLicenses ? "Ascunde licențele" : "Arată licențele"}</button>
{#if showLicenses}
  {#if licenses}
    <div class="licenses">
      {#each licenses as l, i (i)}
        <details>
          <summary>
            {l.used_by.slice(0, 3).join(", ")}{l.used_by.length > 3 ? ` și încă ${l.used_by.length - 3}` : ""}
            <span class="muted">· {l.name}</span>
          </summary>
          {#if l.used_by.length > 3}<p class="muted">{l.used_by.join(", ")}</p>{/if}
          <pre>{l.text}</pre>
        </details>
      {/each}
    </div>
  {:else}
    <p><Spinner /></p>
  {/if}
{/if}

<style>
  .head {
    display: flex;
    align-items: center;
    gap: 1rem;
    margin-top: 1.1rem;
    font-size: 0.9rem;
    line-height: 1.5;
  }
  .head b {
    font-size: 1.05rem;
  }
  h3 {
    margin: 1.3rem 0 0.4rem;
    font-size: 1rem;
  }
  p {
    margin: 0 0 0.7rem;
    font-size: 0.82rem;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 0.5rem;
    margin-bottom: 0.6rem;
    font-size: 0.88rem;
  }
  .ok {
    color: var(--green-light);
    overflow-wrap: anywhere;
  }
  .error {
    color: var(--danger-text);
  }
  .licenses {
    margin-top: 0.7rem;
    font-size: 0.85rem;
  }
  details {
    padding: 0.3rem 0;
    border-bottom: 1px solid var(--border);
  }
  summary {
    cursor: pointer;
  }
  pre {
    max-height: 220px;
    overflow: auto;
    padding: 0.6rem;
    background: var(--bg);
    border-radius: 6px;
    font-size: 0.72rem;
    white-space: pre-wrap;
    user-select: text;
  }
</style>
