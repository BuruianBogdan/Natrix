//! Conexiunea QUIC cu releul de voce.
//!
//! De ce QUIC datagrams și nu WebSocket: WebSocket merge peste TCP, care la un
//! pachet pierdut oprește tot până îl retrimite. La voce, un pachet vechi nu
//! mai ajută pe nimeni; datagramele QUIC nu se retrimit și nu se așteaptă
//! unele pe altele, dar sunt criptate (TLS 1.3).

use natrix_protocol::voice::{VOICE_ALPN, VOICE_SERVER_NAME};
use quinn::crypto::rustls::QuicClientConfig;
use quinn::rustls::client::danger::{
    HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier,
};
use quinn::rustls::crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature};
use quinn::rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use quinn::rustls::{self, DigitallySignedStruct, SignatureScheme};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::Arc;
use std::time::Duration;

/// Cât încercăm fiecare adresă a serverului.
const CONNECT_TIMEOUT: Duration = Duration::from_secs(3);
/// Ține deschisă „poarta" din router (NAT) cât tăcem.
const KEEP_ALIVE: Duration = Duration::from_secs(2);
/// Atât durează să observăm că rețeaua a căzut (trei keep-alive pierdute).
const IDLE_TIMEOUT: Duration = Duration::from_secs(6);

/// Ce ne-a dat serverul pe WebSocket (`VoiceToken`).
#[derive(Debug, Clone)]
pub struct Ticket {
    pub host: String,
    pub port: u16,
    /// SHA-256 (hex) al certificatului.
    pub fingerprint: String,
    pub token: String,
}

/// Conectare + autentificare. La întoarcere, releul ne acceptă pachetele.
pub async fn connect(ticket: &Ticket) -> Result<quinn::Connection, String> {
    let mut addrs: Vec<SocketAddr> = tokio::net::lookup_host((ticket.host.as_str(), ticket.port))
        .await
        .map_err(|e| format!("nu găsesc serverul {}: {e}", ticket.host))?
        .collect();
    // IPv4 întâi: serverul ascultă implicit pe 0.0.0.0, iar la UDP o adresă
    // greșită nu dă eroare, doar expiră.
    addrs.sort_by_key(SocketAddr::is_ipv6);
    let config = client_config(&ticket.fingerprint)?;
    let mut last = format!("serverul {} nu are nicio adresă", ticket.host);
    for addr in addrs {
        match tokio::time::timeout(CONNECT_TIMEOUT, dial(addr, config.clone(), &ticket.token)).await
        {
            Ok(Ok(conn)) => return Ok(conn),
            Ok(Err(e)) => last = e,
            Err(_) => {
                last =
                    format!("releul de voce nu răspunde pe UDP {addr} (firewall sau port închis?)")
            }
        }
    }
    Err(last)
}

async fn dial(
    addr: SocketAddr,
    config: quinn::ClientConfig,
    token: &str,
) -> Result<quinn::Connection, String> {
    let local: SocketAddr = if addr.is_ipv6() {
        (Ipv6Addr::UNSPECIFIED, 0).into()
    } else {
        (Ipv4Addr::UNSPECIFIED, 0).into()
    };
    // Endpoint-ul rămâne viu cât există conexiunea, chiar dacă îl „scăpăm".
    let endpoint = quinn::Endpoint::client(local).map_err(|e| format!("socket UDP: {e}"))?;
    let conn = endpoint
        .connect_with(config, addr, VOICE_SERVER_NAME)
        .map_err(|e| format!("conectare la voce: {e}"))?
        .await
        .map_err(|e| format!("conectare la voce: {e}"))?;
    let auth = async {
        let (mut send, mut recv) = conn.open_bi().await.map_err(|e| e.to_string())?;
        send.write_all(token.as_bytes())
            .await
            .map_err(|e| e.to_string())?;
        send.finish().map_err(|e| e.to_string())?;
        let reply = recv.read_to_end(16).await.map_err(|e| e.to_string())?;
        (reply == b"ok")
            .then_some(())
            .ok_or("răspuns neașteptat".to_string())
    };
    auth.await
        .map_err(|e| format!("releul de voce nu m-a acceptat: {e}"))?;
    Ok(conn)
}

// Vezi nota din `natrix-server/src/voice.rs`: alegem `ring` în loc de aws-lc.
#[allow(deprecated)]
fn client_config(fingerprint: &str) -> Result<quinn::ClientConfig, String> {
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let verifier = Arc::new(PinnedCert {
        fingerprint: fingerprint.to_ascii_lowercase(),
        provider: Arc::clone(&provider),
    });
    let mut tls = rustls::ClientConfig::builder_with_provider(provider)
        .with_protocol_versions(&[&rustls::version::TLS13])
        .map_err(|e| e.to_string())?
        .dangerous()
        .with_custom_certificate_verifier(verifier)
        .with_no_client_auth();
    tls.alpn_protocols = vec![VOICE_ALPN.to_vec()];

    let mut transport = quinn::TransportConfig::default();
    transport
        .keep_alive_interval(Some(KEEP_ALIVE))
        .max_idle_timeout(Some(
            IDLE_TIMEOUT
                .try_into()
                .map_err(|_| "timeout invalid".to_string())?,
        ))
        .max_concurrent_bidi_streams(0u32.into())
        .max_concurrent_uni_streams(0u32.into())
        .datagram_receive_buffer_size(Some(64 * 1024))
        // ~300 ms de voce: dacă rețeaua se blochează, aruncăm ce e vechi.
        .datagram_send_buffer_size(2 * 1024);
    let crypto = QuicClientConfig::try_from(tls).map_err(|e| e.to_string())?;
    let mut config = quinn::ClientConfig::new(Arc::new(crypto));
    config.transport_config(Arc::new(transport));
    Ok(config)
}

/// Verificarea certificatului self-signed: în loc de o autoritate (plătită
/// sau nu), îl comparăm cu amprenta primită pe WebSocket.
#[derive(Debug)]
struct PinnedCert {
    fingerprint: String,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for PinnedCert {
    fn verify_server_cert(
        &self,
        cert: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _name: &ServerName<'_>,
        _ocsp: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual: String = ring::digest::digest(&ring::digest::SHA256, cert)
            .as_ref()
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        if actual == self.fingerprint {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::General(
                "amprenta certificatului nu se potrivește".into(),
            ))
        }
    }

    // Semnăturile se verifică pe bune: altfel cineva care doar a copiat
    // certificatul (public) s-ar putea da drept server fără cheia lui.
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(
            message,
            cert,
            dss,
            &self.provider.signature_verification_algorithms,
        )
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider
            .signature_verification_algorithms
            .supported_schemes()
    }
}

/// Numele gazdei dintr-un URL `ws://gazdă:port/ws`.
pub fn host_of(url: &str) -> Option<String> {
    let rest = url.split_once("://")?.1;
    let authority = rest.split(['/', '?', '#']).next()?;
    let authority = authority.rsplit_once('@').map_or(authority, |(_, h)| h);
    let host = match authority.strip_prefix('[') {
        Some(v6) => v6.split_once(']')?.0,
        None => authority.split(':').next()?,
    };
    (!host.is_empty()).then(|| host.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gazda_din_url() {
        for (url, host) in [
            ("ws://localhost:8080/ws", Some("localhost")),
            ("wss://natrix.example/ws", Some("natrix.example")),
            ("ws://100.64.0.7:8080", Some("100.64.0.7")),
            ("ws://[fd7a::1]:8080/ws", Some("fd7a::1")),
            ("localhost", None),
            ("ws://:80/", None),
        ] {
            assert_eq!(host_of(url).as_deref(), host, "{url}");
        }
    }
}
