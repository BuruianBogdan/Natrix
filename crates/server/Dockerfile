# Imaginea serverului Natrix, construită în două etape:
#  1. „builder": compilează binarul în modul release (imagine mare, cu Rust);
#  2. „runtime": doar binarul, peste o imagine Debian minimă (~30 MB).
#
# Construire (din rădăcina repo-ului):
#   docker build -f crates/server/Dockerfile -t natrix-server .
# Rulare:
#   docker run -p 8080:8080 -p 8090:8090/udp -v natrix-data:/data natrix-server

FROM rust:1-slim-bookworm AS builder
WORKDIR /src
COPY . .
# Compilăm doar serverul; restul workspace-ului (aplicația Tauri) nu e necesar.
RUN cargo build --release --locked -p natrix-server

FROM debian:bookworm-slim AS runtime
RUN useradd --system --uid 10001 natrix \
    && mkdir /data && chown natrix /data
COPY --from=builder /src/target/release/natrix-server /usr/local/bin/natrix-server
USER natrix
ENV NATRIX_HOST=0.0.0.0 \
    NATRIX_PORT=8080 \
    NATRIX_VOICE_PORT=8090 \
    NATRIX_DATABASE=/data/natrix-server.db \
    RUST_LOG=info
EXPOSE 8080
# Releul de voce (QUIC).
EXPOSE 8090/udp
VOLUME ["/data"]
CMD ["natrix-server"]
