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

  // La hover: serverul și, după sincronizare, offset-ul ceasului cu eroarea maximă.
  let title = $derived.by(() => {
    const s = rooms.status;
    if (s?.last_error) return s.last_error;
    const lines = [rooms.profile?.server_url ?? ""];
    if (s?.offset_ms != null) {
      const sign = s.offset_ms >= 0 ? "+" : "−";
      lines.push(
        `Ceas server: ${sign}${Math.abs(s.offset_ms).toFixed(1)} ms ±${(s.offset_error_ms ?? 0).toFixed(1)} ms` +
          (s.clock_synced ? "" : " (se sincronizează…)"),
      );
    }
    return lines.join("\n");
  });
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
    background: var(--green-light);
    box-shadow: 0 0 6px #4fc28a88;
  }
  .yellow {
    background: var(--accent);
    animation: pulse 1.2s ease-in-out infinite;
  }
  .red {
    background: var(--danger);
  }
  @keyframes pulse {
    50% {
      opacity: 0.4;
    }
  }
</style>
