<script lang="ts">
  // „Aici încă nu e nimic": ce lipsește și ce poți face.
  import type { Snippet } from "svelte";
  import Logo from "./Logo.svelte";

  let { title, children }: { title: string; children?: Snippet } = $props();
</script>

<div class="empty">
  <div class="egg"><Logo size={88} /></div>
  <h3>{title}</h3>
  {@render children?.()}
</div>

<style>
  .empty {
    margin: auto;
    max-width: 360px;
    padding: 2rem 1rem;
    text-align: center;
    color: var(--muted);
    font-size: 0.92rem;
  }
  .egg {
    display: flex;
    justify-content: center;
    margin-bottom: 1rem;
    opacity: 0.9;
  }
  h3 {
    margin: 0 0 0.4rem;
    color: var(--text);
    font-size: 1.1rem;
  }
  .empty :global(p) {
    margin: 0 0 1rem;
  }
</style>
