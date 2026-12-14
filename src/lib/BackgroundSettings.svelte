<script lang="ts">
  // Fila „Fundal": tray, pornirea cu sistemul și notificările.
  import { onMount } from "svelte";
  import { desktopApi, isMac, type DesktopPrefs } from "./desktop";

  let prefs = $state<DesktopPrefs | null>(null);
  let autostart = $state(false);
  let error = $state<string | null>(null);

  const readAutostart = async () => (autostart = await desktopApi.autostart());

  onMount(() => {
    desktopApi.get().then((p) => (prefs = p));
    readAutostart().catch((e) => (error = String(e)));
  });

  const save = () => prefs && desktopApi.set($state.snapshot(prefs));

  async function setAutostart(enabled: boolean) {
    error = null;
    try {
      await desktopApi.setAutostart(enabled);
    } catch (e) {
      error = String(e);
    }
    await readAutostart();
  }
</script>

{#if prefs}
  <h3>Când închizi fereastra</h3>
  <label>
    <input type="checkbox" bind:checked={prefs.close_to_tray} onchange={save} />
    <span>
      Natrix rămâne pornit în {isMac ? "bara de meniu" : "zona de notificări"}
      <small class="muted">Muzica și vocea continuă. De tot ieși din meniul iconiței.</small>
    </span>
  </label>
  <label>
    <input type="checkbox" checked={autostart} onchange={(e) => setAutostart(e.currentTarget.checked)} />
    <span>
      Pornește odată cu sistemul
      <small class="muted">Direct în {isMac ? "bara de meniu" : "zona de notificări"}, fără fereastră.</small>
    </span>
  </label>
  {#if error}<p class="error">{error}</p>{/if}

  <h3>Notificări</h3>
  <label>
    <input type="checkbox" bind:checked={prefs.notices.member_joined} onchange={save} />
    <span>Cineva a intrat în cameră</span>
  </label>
  <label>
    <input type="checkbox" bind:checked={prefs.notices.missing_track} onchange={save} />
    <span>Piesa care se aude îți lipsește</span>
  </label>
  <p class="muted">Apar fără sunet și doar când nu te uiți la Natrix.</p>
{/if}

<style>
  h3 {
    margin: 1.1rem 0 0.45rem;
    font-size: 1rem;
  }
  p {
    margin: 0.5rem 0 0;
    font-size: 0.82rem;
  }
  .error {
    color: var(--danger-text);
  }
  label {
    display: flex;
    align-items: flex-start;
    gap: 0.6rem;
    padding: 0.3rem 0;
    font-size: 0.9rem;
    cursor: pointer;
  }
  small {
    display: block;
    font-size: 0.78rem;
  }
  input {
    margin-top: 0.2rem;
    accent-color: var(--green);
  }
</style>
