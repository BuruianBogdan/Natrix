<script lang="ts">
  // Iconițe simple, în culoarea textului. (Emoji-urile arată altfel pe fiecare
  // sistem și ignoră tema.)
  type Name = "volume" | "muted" | "crown" | "prev" | "next" | "play" | "pause" | "check" | "close" | "plus";
  let { name, size = 18 }: { name: Name; size?: number } = $props();

  // Conturate (stroke) sau pline (fill).
  const STROKE: Partial<Record<Name, string>> = {
    volume: "M4 9v6h4l5 4V5L8 9H4ZM16.5 9a4 4 0 0 1 0 6M19 6.5a8 8 0 0 1 0 11",
    muted: "M4 9v6h4l5 4V5L8 9H4ZM17 9.5l5 5M22 9.5l-5 5",
    check: "M5 12.5l4.5 4.5L19 7.5",
    close: "M6 6l12 12M18 6L6 18",
    plus: "M12 5v14M5 12h14",
  };
  const FILL: Partial<Record<Name, string>> = {
    crown: "M3 18h18l1.5-10-5.5 4L12 5l-5 7-5.5-4L3 18Z",
    prev: "M6 5h2.5v14H6zM20 5v14L9.5 12z",
    next: "M15.5 5H18v14h-2.5zM4 5v14l10.5-7z",
    play: "M7 4.5v15L20 12z",
    pause: "M6.5 5h4v14h-4zM13.5 5h4v14h-4z",
  };
</script>

<svg viewBox="0 0 24 24" width={size} height={size} aria-hidden="true">
  {#if STROKE[name]}
    <path d={STROKE[name]} fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" />
  {:else}
    <path d={FILL[name]} fill="currentColor" />
  {/if}
</svg>

<style>
  svg {
    display: block;
    flex-shrink: 0;
  }
</style>
