<script lang="ts">
  // Sigla Natrix: șarpele în formă de „N", cu unda sonoră pe corp
  // (aceeași imagine ca iconița aplicației).
  let { size = 40 }: { size?: number } = $props();
</script>

<img src="/logo.png" width={size} height={size} alt="" aria-hidden="true" />

<style>
  img {
    display: block;
    flex-shrink: 0;
    border-radius: 22%;
  }
</style>
