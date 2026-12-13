//! Releul de voce: primește datagrame QUIC de la un membru și le retransmite
//! celorlalți membri din vocea aceleiași camere.
//!
//! Serverul NU decodează, NU mixează și NU păstrează nimic: doar scrie ID-ul
//! vorbitorului în antet și trimite mai departe. De aceea consumă foarte
//! puțin. Clienții vorbesc doar cu serverul, deci IP-urile jucătorilor rămân
//! ascunse unii față de alții.
//!
//! # Cine are voie să intre
//!
//! 1. Clientul cere `VoiceJoin` pe WebSocket (unde e deja identificat).
//! 2. Actorul camerei îi dă un token aleator, de unică folosință, valabil
//!    [`TOKEN_TTL`], plus amprenta certificatului.
//! 3. Clientul deschide conexiunea QUIC, verifică amprenta și trimite
//!    token-ul pe un stream. Abia apoi releul îi acceptă datagramele.
//!
//! # Certificatul
//!
//! QUIC cere TLS 1.3. Generăm un certificat self-signed la fiecare pornire
//! (gratuit, fără domeniu) și trimitem amprenta lui SHA-256 pe WebSocket.
//! Securitatea vocii depinde deci de WebSocket: prin Tailscale e criptat; un
//! server public trebuie pus în spatele `wss://`, altfel cineva de pe traseu
//! ar putea înlocui amprenta.

use crate::code::generate_token;
use natrix_protocol::voice::{VOICE_ALPN, VOICE_HEADER, VOICE_MAX_PACKET, VOICE_SERVER_NAME};
use quinn::crypto::rustls::QuicServerConfig;
use quinn::rustls;
use std::collections::HashMap;
use std::error::Error;
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant};

/// Cât e valabil un token nefolosit.
const TOKEN_TTL: Duration = Duration::from_secs(20);
/// Cât are un client la dispoziție să se autentifice după conectare.
const AUTH_TIMEOUT: Duration = Duration::from_secs(5);
/// Fără niciun pachet (nici keep-alive) atât timp, conexiunea e moartă.
const IDLE_TIMEOUT: Duration = Duration::from_secs(10);
/// Vocea înseamnă 50 de pachete/s; lăsăm loc pentru rafale după un blocaj.
const MAX_PACKETS_PER_SEC: f64 = 100.0;
const BURST: f64 = 50.0;
/// Datagramele care nu pleacă la timp se aruncă (vocea veche nu ajută pe
/// nimeni). ~16 KB = câteva sute de ms pentru câțiva vorbitori.
const SEND_BUFFER: usize = 16 * 1024;

/// ID-ul camerei în releu (rândul din baza de date: unic, spre deosebire de
/// codul de invitație, care se poate refolosi).
pub type VoiceRoomId = i64;

struct Grant {
    room: VoiceRoomId,
    speaker_id: u16,
    expires: Instant,
}

struct Peer {
    speaker_id: u16,
    conn: quinn::Connection,
}

/// Vorbitorii conectați dintr-o cameră. Citită la fiecare pachet, scrisă rar.
type Peers = Arc<RwLock<Vec<Peer>>>;

#[derive(Default)]
struct State {
    tokens: HashMap<String, Grant>,
    rooms: HashMap<VoiceRoomId, Peers>,
}

pub struct VoiceRelay {
    endpoint: quinn::Endpoint,
    port: u16,
    fingerprint: String,
    state: Mutex<State>,
}

impl VoiceRelay {
    /// Pornește releul pe adresa UDP dată (portul 0 = unul liber).
    pub fn start(addr: SocketAddr) -> Result<Arc<Self>, Box<dyn Error + Send + Sync>> {
        let (config, fingerprint) = server_config()?;
        let endpoint = quinn::Endpoint::server(config, addr)
            .map_err(|e| format!("nu pot asculta vocea pe UDP {addr}: {e}"))?;
        let port = endpoint.local_addr()?.port();
        let relay = Arc::new(Self {
            endpoint,
            port,
            fingerprint,
            state: Mutex::default(),
        });
        tokio::spawn(Arc::clone(&relay).accept_loop());
        Ok(relay)
    }

    pub fn port(&self) -> u16 {
        self.port
    }

    /// SHA-256 (hex) al certificatului.
    pub fn fingerprint(&self) -> &str {
        &self.fingerprint
    }

    /// Emite un token pentru un membru al camerei.
    pub fn grant(&self, room: VoiceRoomId, speaker_id: u16) -> String {
        let token = generate_token();
        let now = Instant::now();
        let mut s = self.state.lock().unwrap();
        s.tokens.retain(|_, g| g.expires > now);
        s.tokens.insert(
            token.clone(),
            Grant {
                room,
                speaker_id,
                expires: now + TOKEN_TTL,
            },
        );
        token
    }

    /// Scoate un membru din voce: token-ul nefolosit și conexiunea lui.
    pub fn revoke(&self, room: VoiceRoomId, speaker_id: u16) {
        let mut s = self.state.lock().unwrap();
        s.tokens
            .retain(|_, g| g.room != room || g.speaker_id != speaker_id);
        if let Some(peers) = s.rooms.get(&room).cloned() {
            let mut list = peers.write().unwrap();
            list.retain(|p| {
                if p.speaker_id == speaker_id {
                    p.conn.close(0u32.into(), b"iesit din voce");
                    return false;
                }
                true
            });
            if list.is_empty() {
                s.rooms.remove(&room);
            }
        }
    }

    async fn accept_loop(self: Arc<Self>) {
        while let Some(incoming) = self.endpoint.accept().await {
            let relay = Arc::clone(&self);
            tokio::spawn(async move {
                if let Err(e) = relay.serve(incoming).await {
                    tracing::debug!("conexiune de voce închisă: {e}");
                }
            });
        }
    }

    /// Viața unei conexiuni: autentificare, apoi retransmiterea pachetelor.
    async fn serve(&self, incoming: quinn::Incoming) -> Result<(), Box<dyn Error + Send + Sync>> {
        let (conn, mut reply, grant) = tokio::time::timeout(AUTH_TIMEOUT, async {
            let conn = incoming.await?;
            let (reply, mut recv) = conn.accept_bi().await?;
            let token = String::from_utf8(recv.read_to_end(128).await?)?;
            // Scoatem token-ul din hartă: a doua oară nu mai merge.
            let grant = self.state.lock().unwrap().tokens.remove(&token);
            let grant = grant.filter(|g| g.expires > Instant::now());
            Ok::<_, Box<dyn Error + Send + Sync>>((conn, reply, grant))
        })
        .await??;

        let Some(grant) = grant else {
            conn.close(1u32.into(), b"token invalid");
            return Err("token de voce invalid sau expirat".into());
        };

        let peers = {
            let mut s = self.state.lock().unwrap();
            let peers = Arc::clone(s.rooms.entry(grant.room).or_default());
            peers.write().unwrap().push(Peer {
                speaker_id: grant.speaker_id,
                conn: conn.clone(),
            });
            peers
        };
        tracing::debug!(
            room = grant.room,
            speaker = grant.speaker_id,
            "conectat la voce"
        );
        // Confirmarea: clientul știe că e în releu și poate vorbi.
        reply.write_all(b"ok").await?;
        let _ = reply.finish();

        let result = relay_packets(&conn, &peers, grant.speaker_id).await;
        self.forget(grant.room, conn.stable_id());
        result
    }

    /// Conexiunea s-a închis: o scoatem din listă.
    fn forget(&self, room: VoiceRoomId, conn_id: usize) {
        let mut s = self.state.lock().unwrap();
        let Some(peers) = s.rooms.get(&room).cloned() else {
            return;
        };
        let mut list = peers.write().unwrap();
        list.retain(|p| p.conn.stable_id() != conn_id);
        if list.is_empty() {
            s.rooms.remove(&room);
        }
    }
}

/// Primește pachetele unui vorbitor și le trimite celorlalți.
async fn relay_packets(
    conn: &quinn::Connection,
    peers: &Peers,
    speaker_id: u16,
) -> Result<(), Box<dyn Error + Send + Sync>> {
    let me = conn.stable_id();
    let mut allowance = BURST;
    let mut last = Instant::now();
    loop {
        let packet = conn.read_datagram().await?;
        // Limita de pachete: un client stricat nu poate îneca camera.
        let now = Instant::now();
        allowance =
            (allowance + now.duration_since(last).as_secs_f64() * MAX_PACKETS_PER_SEC).min(BURST);
        last = now;
        if allowance < 1.0 || packet.len() <= VOICE_HEADER || packet.len() > VOICE_MAX_PACKET {
            continue;
        }
        allowance -= 1.0;

        // ID-ul vorbitorului îl punem noi: ce a scris clientul nu contează.
        let mut out = Vec::from(&packet[..]);
        out[..2].copy_from_slice(&speaker_id.to_be_bytes());
        let out = bytes::Bytes::from(out);
        for peer in peers.read().unwrap().iter() {
            if peer.conn.stable_id() != me {
                // Nu așteaptă: dacă buffer-ul e plin, quinn aruncă pachetele vechi.
                let _ = peer.conn.send_datagram(out.clone());
            }
        }
    }
}

/// Configurația QUIC, cu un certificat nou, și amprenta lui.
// rustls recomandă aws-lc-rs pentru schimbul de chei post-cuantic, dar acela
// cere un build greu în C; `ring` e suficient pentru un voice chat.
#[allow(deprecated)]
fn server_config() -> Result<(quinn::ServerConfig, String), Box<dyn Error + Send + Sync>> {
    let cert = rcgen::generate_simple_self_signed(vec![VOICE_SERVER_NAME.to_string()])?;
    let der = cert.cert.der().clone();
    let fingerprint = ring::digest::digest(&ring::digest::SHA256, &der)
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();
    let key = rustls::pki_types::PrivatePkcs8KeyDer::from(cert.signing_key.serialize_der());

    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let mut tls = rustls::ServerConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])?
        .with_no_client_auth()
        .with_single_cert(vec![der], key.into())?;
    tls.alpn_protocols = vec![VOICE_ALPN.to_vec()];

    let mut transport = quinn::TransportConfig::default();
    transport
        .max_idle_timeout(Some(IDLE_TIMEOUT.try_into()?))
        .max_concurrent_bidi_streams(1u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .datagram_receive_buffer_size(Some(64 * 1024))
        .datagram_send_buffer_size(SEND_BUFFER);
    let mut config = quinn::ServerConfig::with_crypto(Arc::new(QuicServerConfig::try_from(tls)?));
    config.transport_config(Arc::new(transport));
    Ok((config, fingerprint))
}
