<script lang="ts">
  // Ceva se încarcă: un șarpe mic care se rotește.
  let { size = 16 }: { size?: number } = $props();
</script>

<svg viewBox="0 0 24 24" width={size} height={size} role="img" aria-label="Se încarcă">
  <circle cx="12" cy="12" r="9" />
</svg>

<style>
  svg {
    flex-shrink: 0;
    animation: spin 0.9s linear infinite;
  }
  circle {
    fill: none;
    stroke: var(--accent);
    stroke-width: 3;
    stroke-linecap: round;
    stroke-dasharray: 38 20;
  }
  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }
</style>
