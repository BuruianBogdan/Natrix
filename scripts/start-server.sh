#!/usr/bin/env bash
# Pornește serverul Natrix pe calculatorul ăsta și arată ce adresă dai
# prietenilor. Oprești cu Ctrl+C.
#
#   ./scripts/start-server.sh            compilează (dacă e nevoie) și pornește
#   ./scripts/start-server.sh --docker   la fel, dar în Docker (docker-compose.yml)
#
# Porturile se schimbă cu NATRIX_PORT și NATRIX_VOICE_PORT.
set -euo pipefail
cd "$(dirname "$0")/.."

docker=false
case "${1:-}" in
  "") ;;
  --docker) docker=true ;;
  -h | --help)
    sed -n '2,8s/^# \{0,1\}//p' "$0"
    exit 0
    ;;
  *)
    echo "Opțiune necunoscută: $1 (vezi --help)" >&2
    exit 2
    ;;
esac

export NATRIX_PORT="${NATRIX_PORT:-8080}"
export NATRIX_VOICE_PORT="${NATRIX_VOICE_PORT:-8090}"

# Portul ocupat dă altfel o eroare greu de înțeles (de obicei e alt server pornit).
if command -v lsof >/dev/null && lsof -nP -iTCP:"$NATRIX_PORT" -sTCP:LISTEN >/dev/null 2>&1; then
  echo "Portul $NATRIX_PORT e deja folosit. Serverul rulează deja în altă fereastră?" >&2
  echo "Altfel, alege alt port: NATRIX_PORT=8081 $0" >&2
  exit 1
fi

# Pe macOS, aplicația Tailscale își ține comanda în interiorul ei.
tailscale_ip() {
  local cli
  for cli in tailscale /Applications/Tailscale.app/Contents/MacOS/Tailscale; do
    if command -v "$cli" >/dev/null 2>&1; then
      "$cli" ip -4 2>/dev/null | head -n 1
      return
    fi
  done
}

show_addresses() {
  local ip suffix=""
  ip="$(tailscale_ip || true)"
  # Portul implicit îl pune singură aplicația.
  [ "$NATRIX_PORT" = 8080 ] || suffix=":$NATRIX_PORT"
  echo
  echo "  Tu scrii în Natrix:        localhost$suffix"
  if [ -n "$ip" ]; then
    echo "  Prietenii scriu în Natrix: $ip$suffix"
  else
    echo "  Prietenii: pornește Tailscale ca să primești adresa pentru ei (docs/BETA.md)."
  fi
  echo
}

if $docker; then
  command -v docker >/dev/null || { echo "Docker nu e instalat." >&2; exit 1; }
  docker info >/dev/null 2>&1 || { echo "Docker nu e pornit. Deschide Docker Desktop și încearcă din nou." >&2; exit 1; }
  docker compose up --build --detach
  show_addresses
  echo "Rulează în fundal și pornește singur odată cu Docker."
  echo "Jurnal: docker compose logs -f     Oprire: docker compose down"
  exit 0
fi

if ! command -v cargo >/dev/null; then
  # shellcheck disable=SC1091
  [ -f "$HOME/.cargo/env" ] && . "$HOME/.cargo/env"
fi
command -v cargo >/dev/null || { echo "Rust nu e instalat: https://rustup.rs" >&2; exit 1; }

cargo build --release --locked -p natrix-server
mkdir -p data
export NATRIX_DATABASE="${NATRIX_DATABASE:-data/natrix-server.db}"
show_addresses

# Calculatorul adormit = toți prietenii deconectați. Pe macOS îl ținem treaz
# cât rulează serverul (ecranul se poate stinge).
if command -v caffeinate >/dev/null; then
  caffeinate -i -w $$ & # se oprește singur odată cu serverul
fi
exec target/release/natrix-server
