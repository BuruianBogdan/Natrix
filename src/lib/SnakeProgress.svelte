<script lang="ts">
  // Bara de progres sub formă de șarpe: un corp ondulat care se „umple”
  // pe măsură ce piesa avansează, cu capul la poziția curentă.
  // Peste SVG stă un <input type="range"> transparent, care face seek-ul
  // (așa păstrăm accesibilitatea și tastatura fără cod în plus).
  let {
    value,
    max,
    disabled = false,
    oninput,
    onchange,
  }: {
    value: number;
    max: number;
    disabled?: boolean;
    oninput: (v: number) => void;
    onchange: (v: number) => void;
  } = $props();

  const W = 1000;
  const H = 24;
  // Unduirea corpului: o sinusoidă cu 6 bucle.
  const WAVES = 6;
  const path = (() => {
    let d = `M 0 ${H / 2}`;
    for (let x = 4; x <= W; x += 4) {
      d += ` L ${x} ${(H / 2 + Math.sin((x / W) * WAVES * 2 * Math.PI) * 6).toFixed(2)}`;
    }
    return d;
  })();

  let fraction = $derived(max > 0 ? Math.min(1, Math.max(0, value / max)) : 0);
  let headY = $derived(H / 2 + Math.sin(fraction * WAVES * 2 * Math.PI) * 6);
</script>

<div class="snake" class:disabled>
  <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-hidden="true">
    <path d={path} class="body" />
  </svg>
  <!-- Partea parcursă: același corp, tăiat în dreptul capului. (Cu
       `stroke-dasharray` umplutura o lua înaintea capului: lungimea liniei nu
       ține cont de întinderea SVG-ului pe lățime.) -->
  <svg viewBox="0 0 {W} {H}" preserveAspectRatio="none" aria-hidden="true" style:clip-path="inset(-10px {(1 - fraction) * 100}% -10px -10px)">
    <path d={path} class="fill" />
  </svg>
  {#if !disabled}
    <!-- capul e desenat în HTML ca să rămână rotund indiferent de lățime -->
    <span class="head" style="left: {fraction * 100}%; top: {(headY / H) * 100}%"></span>
  {/if}
  <input
    type="range"
    min="0"
    max={max || 1}
    step="100"
    {value}
    {disabled}
    aria-label="Poziția în piesă"
    oninput={(e) => oninput(Number(e.currentTarget.value))}
    onchange={(e) => onchange(Number(e.currentTarget.value))}
  />
</div>

<style>
  .snake {
    position: relative;
    flex: 1;
    height: 24px;
  }
  svg {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    overflow: visible;
  }
  path {
    fill: none;
    stroke-linecap: round;
    vector-effect: non-scaling-stroke;
  }
  .body {
    stroke: var(--border);
    stroke-width: 5;
  }
  .fill {
    stroke: var(--green);
    stroke-width: 5;
  }
  .snake:hover .fill {
    stroke: var(--accent);
  }
  .head {
    position: absolute;
    width: 12px;
    height: 12px;
    border-radius: 50% 60% 60% 50%;
    background: var(--green);
    box-shadow: inset -3px 0 0 var(--accent);
    transform: translate(-50%, -50%);
    pointer-events: none;
  }
  .disabled .body {
    opacity: 0.5;
  }
  input {
    position: absolute;
    inset: 0;
    width: 100%;
    height: 100%;
    margin: 0;
    opacity: 0;
    cursor: pointer;
  }
  input:disabled {
    cursor: default;
  }
</style>
