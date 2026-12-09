<script lang="ts">
  // Indicatorul de conexiune: verde (bine), galben (lent / reconectare),
  // roșu (fără conexiune), plus ping-ul în ms.
  import { rooms } from "./room.svelte";

  let level = $derived.by(() => {
    const s = rooms.status;
    if (!s || s.state === "Failed") return "red";
    if (s.state !== "Connected") return "yellow";
    if (s.rtt_ms !== null && s.rtt_ms > 150) return "yellow";
    return "green";
  });

  let label = $derived.by(() => {
    const s = rooms.status;
    if (!s) return "Neconectat";
    switch (s.state) {
      case "Connecting":
        return "Mă conectez…";
      case "Reconnecting":
        return "Reconectare…";
      case "Failed":
        return "Eroare";
      case "Connected":
        return s.rtt_ms !== null ? `${s.rtt_ms} ms` : "Conectat";
    }
  });

  let title = $derived(rooms.status?.last_error ?? rooms.profile?.server_url ?? "");
</script>

<span class="badge" {title}>
  <span class="dot {level}"></span>
  {label}
</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    font-size: 0.8rem;
    color: var(--muted);
    font-variant-numeric: tabular-nums;
  }
  .dot {
    width: 9px;
    height: 9px;
    border-radius: 50%;
  }
  .green {
    background: #5fbf5f;
    box-shadow: 0 0 6px #5fbf5f88;
  }
  .yellow {
    background: var(--accent);
    animation: pulse 1.2s ease-in-out infinite;
  }
  .red {
    background: #d9534f;
  }
  @keyframes pulse {
    50% {
      opacity: 0.4;
    }
  }
</style>
