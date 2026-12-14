//! Erorile de conectare, pe înțelesul cuiva care vrea doar să asculte muzică.
//! Detaliile tehnice ajung în jurnal (vezi `session`).

use std::io::ErrorKind;
use tokio_tungstenite::tungstenite::Error;

/// „ws://100.64.0.7:8080/ws" -> „100.64.0.7:8080"
fn host(url: &str) -> &str {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    rest.split('/').next().unwrap_or(rest)
}

fn is_local(url: &str) -> bool {
    let host = host(url);
    ["localhost", "127.0.0.1", "[::1]"]
        .iter()
        .any(|l| host == *l || host.starts_with(&format!("{l}:")))
}

/// Adresa nu răspunde deloc.
pub(crate) fn unreachable(url: &str) -> String {
    format!(
        "Nu ajung la {}. Verifică adresa și dacă Tailscale e pornit, la tine și la cel cu serverul.",
        host(url)
    )
}

pub(crate) fn connect_error(url: &str, error: &Error) -> String {
    let host = host(url);
    match error {
        Error::Io(e) => match e.kind() {
            ErrorKind::ConnectionRefused if is_local(url) => {
                "Serverul nu rulează pe acest calculator. Pornește-l, sau scrie adresa primită de la prietenul care îl ține.".into()
            }
            ErrorKind::ConnectionRefused => format!(
                "Calculatorul de la {host} răspunde, dar serverul Natrix nu e pornit acolo (sau portul e altul)."
            ),
            ErrorKind::TimedOut | ErrorKind::HostUnreachable | ErrorKind::NetworkUnreachable => {
                unreachable(url)
            }
            // Numele nu se poate traduce în adresă; nu există un `ErrorKind` stabil.
            _ if e.to_string().contains("lookup") || e.raw_os_error() == Some(11001) => {
                format!("Nu găsesc adresa {host}. Verifică dacă e scrisă corect.")
            }
            _ => format!("Nu mă pot conecta la {host}. Verifică internetul și adresa serverului."),
        },
        Error::Http(_) | Error::Protocol(_) => {
            format!("La {host} răspunde altceva, nu un server Natrix. Verifică adresa și portul.")
        }
        Error::Url(_) | Error::HttpFormat(_) => {
            format!("Adresa serverului nu e bună: {host}.")
        }
        _ => format!("Nu mă pot conecta la {host}. Verifică internetul și adresa serverului."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn error(url: &str) -> String {
        let e = tokio_tungstenite::connect_async(url).await.unwrap_err();
        connect_error(url, &e)
    }

    #[tokio::test]
    async fn server_oprit() {
        // Un port liber: îl deschidem și îl închidem la loc.
        let port = {
            let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            l.local_addr().unwrap().port()
        };
        let text = error(&format!("ws://127.0.0.1:{port}/ws")).await;
        assert!(
            text.starts_with("Serverul nu rulează pe acest calculator"),
            "{text}"
        );
    }

    #[tokio::test]
    async fn alt_fel_de_server() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = l.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = l.accept().await.unwrap();
            let mut buf = [0; 1024];
            let _ = s.read(&mut buf).await;
            let _ = s
                .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\n\r\n")
                .await;
        });
        let text = error(&format!("ws://{addr}/ws")).await;
        assert!(text.contains("nu un server Natrix"), "{text}");
    }

    #[test]
    fn adresa_fara_detalii_tehnice() {
        assert_eq!(host("ws://100.64.0.7:8080/ws"), "100.64.0.7:8080");
        assert!(is_local("ws://localhost:8080/ws"));
        assert!(!is_local("ws://localhost.example.com/ws"));
        assert!(unreachable("ws://100.64.0.7:8080/ws").contains("Tailscale"));
    }
}
