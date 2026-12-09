<script lang="ts">
  // Sigla Natrix: un șarpe de apă (Natrix natrix) încolăcit, cu „gulerul”
  // galben caracteristic speciei. SVG pur, fără imagini externe.
  let { size = 40 }: { size?: number } = $props();
</script>

<svg width={size} height={size} viewBox="0 0 64 64" aria-hidden="true">
  <!-- corpul încolăcit -->
  <path
    d="M32 56c-13 0-22-9-22-21S19 13 31 13s19 8 19 18-7 15-15 15-12-5-12-11 4-9 9-9 7 3 7 6"
    fill="none"
    stroke="var(--green)"
    stroke-width="7"
    stroke-linecap="round"
  />
  <!-- solzii: o linie punctată mai închisă pe corp -->
  <path
    d="M32 56c-13 0-22-9-22-21S19 13 31 13s19 8 19 18-7 15-15 15-12-5-12-11 4-9 9-9 7 3 7 6"
    fill="none"
    stroke="var(--green-dark)"
    stroke-width="2"
    stroke-dasharray="1 4"
    stroke-linecap="round"
  />
  <!-- capul, gulerul galben, ochiul și limba -->
  <circle cx="39" cy="31" r="5.5" fill="var(--green)" />
  <path d="M34.5 28.5a5.5 5.5 0 0 0 0 5" stroke="var(--accent)" stroke-width="2.2" fill="none" />
  <circle cx="41" cy="29.5" r="1.3" fill="var(--bg)" />
  <path d="M44.5 31h4l1.5-1.5M48.5 31l1.5 1.5" stroke="#d9534f" stroke-width="1.2" fill="none" stroke-linecap="round" />
</svg>
