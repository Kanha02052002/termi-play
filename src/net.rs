//! One small web client, using Windows' own encryption.
use std::io::Read;
use std::sync::OnceLock;
use std::time::Duration;
use ureq::Agent;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

pub fn agent() -> &'static Agent {
    static AGENT: OnceLock<Agent> = OnceLock::new();
    AGENT.get_or_init(|| {
        Agent::config_builder()
            .tls_config(TlsConfig::builder().provider(TlsProvider::NativeTls).root_certs(RootCerts::PlatformVerifier).build())
            .timeout_connect(Some(Duration::from_secs(8)))
            .timeout_recv_response(Some(Duration::from_secs(12)))
            .timeout_recv_body(Some(Duration::from_secs(25)))
            .http_status_as_error(false)
            .max_idle_connections(4)
            .build()
            .new_agent()
    })
}

/// Download at most `limit` bytes.
pub fn bytes(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    let mut r = agent().get(url).call().map_err(|e| plain(&e))?;
    if !r.status().is_success() {
        return Err(format!("The server answered {}.", r.status().as_u16()));
    }
    let mut out = Vec::new();
    r.body_mut().as_reader().take(limit + 1).read_to_end(&mut out).map_err(|e| e.to_string())?;
    if out.len() as u64 > limit { Err("The download is larger than expected.".into()) } else { Ok(out) }
}

/// A network error as one plain sentence. Addresses stay out of it: they can hold private tokens.
pub fn plain(e: &ureq::Error) -> String {
    match e {
        ureq::Error::Timeout(_) => "The connection timed out.".into(),
        ureq::Error::HostNotFound | ureq::Error::ConnectionFailed | ureq::Error::Io(_) => "No connection.".into(),
        _ => "The connection failed.".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Needs the network: cargo test -- --ignored
    #[test]
    #[ignore]
    fn live_connection() {
        let t = std::time::Instant::now();
        let r = agent().get("https://music.youtube.com/generate_204").call();
        println!("{:?} in {:?}", r.as_ref().map(|r| r.status()), t.elapsed());
        assert!(r.is_ok());
    }
}
