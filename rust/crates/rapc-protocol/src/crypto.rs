use std::collections::{HashMap, VecDeque};
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as B64;
use p256::ecdsa::signature::{Signer, Verifier};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};
use p256::pkcs8::DecodePublicKey;
use rand::RngCore;
use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, PKCS_ECDSA_P256_SHA256};
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::crypto::WebPkiSupportedAlgorithms;
use rustls::pki_types::{CertificateDer, PrivateKeyDer, PrivatePkcs8KeyDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, SignatureScheme};
use sha2::{Digest, Sha256};
use thiserror::Error;

use crate::models::QUIC_ALPN;

pub const MAX_CLOCK_SKEW_SECONDS: i64 = 30;
pub const NONCE_TTL_SECONDS: u64 = 60;

#[derive(Debug, Error)]
pub enum CryptoError {
    #[error("certificate generation failed: {0}")]
    CertGen(String),
    #[error("invalid PEM block: {0}")]
    InvalidPem(String),
    #[error("invalid public key SPKI: {0}")]
    InvalidPublicKey(String),
    #[error("invalid signature encoding: {0}")]
    InvalidSignature(String),
    #[error("signature verification failed")]
    VerificationFailed,
    #[error("timestamp outside allowed skew window")]
    TimestampOutOfWindow,
    #[error("invalid TLS configuration: {0}")]
    TlsConfig(String),
}

pub fn now_unix_seconds() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub fn now_unix_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}

pub fn sha256_bytes(data: &[u8]) -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().into()
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex::encode(sha256_bytes(data))
}

pub fn generate_random_hex(num_bytes: usize) -> String {
    let mut buf = vec![0u8; num_bytes];
    rand::rngs::OsRng.fill_bytes(&mut buf);
    hex::encode(buf)
}

/// Constant-time equality comparison for secrets, tokens, and cert fingerprints
pub fn constant_time_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (&x, &y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

pub fn extract_first_pem_der(pem: &str) -> Result<Vec<u8>, CryptoError> {
    let mut in_block = false;
    let mut b64_body = String::new();
    for line in pem.lines() {
        let trimmed = line.trim();
        if trimmed.starts_with("-----BEGIN ") {
            in_block = true;
            continue;
        }
        if trimmed.starts_with("-----END ") {
            break;
        }
        if in_block {
            b64_body.push_str(trimmed);
        }
    }
    if b64_body.is_empty() {
        return Err(CryptoError::InvalidPem("no PEM body found".into()));
    }
    B64.decode(b64_body)
        .map_err(|e| CryptoError::InvalidPem(e.to_string()))
}

pub fn cert_fingerprint_from_der(der: &[u8]) -> String {
    sha256_hex(der)
}

pub fn cert_fingerprint_from_pem(cert_pem: &str) -> Result<String, CryptoError> {
    let der = extract_first_pem_der(cert_pem)?;
    Ok(cert_fingerprint_from_der(&der))
}

/// Generates a self-signed ECDSA P-256 certificate for TLS 1.3 (HTTPS + QUIC)
pub fn generate_self_signed_cert(
    common_name: &str,
) -> Result<(String, String, String), CryptoError> {
    let key_pair = KeyPair::generate_for(&PKCS_ECDSA_P256_SHA256)
        .map_err(|e| CryptoError::CertGen(e.to_string()))?;

    let mut params = CertificateParams::new(vec![
        common_name.to_string(),
        "localhost".to_string(),
        "127.0.0.1".to_string(),
    ])
    .map_err(|e| CryptoError::CertGen(e.to_string()))?;

    let mut dn = DistinguishedName::new();
    dn.push(DnType::CommonName, common_name);
    dn.push(DnType::OrganizationName, "RA-PC");
    params.distinguished_name = dn;

    let cert = params
        .self_signed(&key_pair)
        .map_err(|e| CryptoError::CertGen(e.to_string()))?;

    let cert_der = cert.der().as_ref();
    let fp = cert_fingerprint_from_der(cert_der);
    let cert_pem = cert.pem();
    let key_pem = key_pair.serialize_pem();
    Ok((cert_pem, key_pem, fp))
}

pub fn build_http_canonical_payload(
    method: &str,
    path_and_query: &str,
    timestamp: i64,
    nonce: &str,
    body: &[u8],
) -> Vec<u8> {
    let body_hash = sha256_hex(body);
    format!(
        "{}\n{}\n{}\n{}\n{}",
        method.to_ascii_uppercase(),
        path_and_query,
        timestamp,
        nonce,
        body_hash
    )
    .into_bytes()
}

pub fn build_session_challenge_payload(
    device_id: &str,
    session_id: &str,
    server_nonce_hex: &str,
    client_nonce_hex: &str,
    server_timestamp_unix: i64,
    server_cert_fp_hex: &str,
) -> Vec<u8> {
    format!(
        "rapc-session-v1\n{}\n{}\n{}\n{}\n{}\n{}",
        device_id,
        session_id,
        server_nonce_hex.to_ascii_lowercase(),
        client_nonce_hex.to_ascii_lowercase(),
        server_timestamp_unix,
        server_cert_fp_hex.to_ascii_lowercase()
    )
    .into_bytes()
}

pub fn build_rpc_challenge_payload(
    device_id: &str,
    server_nonce_hex: &str,
    client_nonce_hex: &str,
    server_timestamp_unix: i64,
    server_cert_fp_hex: &str,
    rpc_tag: &str,
) -> Vec<u8> {
    format!(
        "rapc-rpc-v1\n{}\n{}\n{}\n{}\n{}\n{}",
        device_id,
        server_nonce_hex.to_ascii_lowercase(),
        client_nonce_hex.to_ascii_lowercase(),
        server_timestamp_unix,
        server_cert_fp_hex.to_ascii_lowercase(),
        rpc_tag
    )
    .into_bytes()
}

pub fn verify_timestamp_skew(timestamp: i64, now: i64) -> Result<(), CryptoError> {
    if (now - timestamp).abs() > MAX_CLOCK_SKEW_SECONDS {
        return Err(CryptoError::TimestampOutOfWindow);
    }
    Ok(())
}

/// Signs raw message bytes using ECDSA P-256 and returns Base64 ASN.1 DER
pub fn sign_ecdsa_p256(signing_key: &SigningKey, message: &[u8]) -> String {
    let sig: Signature = signing_key.sign(message);
    B64.encode(sig.to_der().as_bytes())
}

/// Verifies a Base64 ASN.1 DER ECDSA P-256 signature against Base64 X.509 SPKI DER public key.
/// Accepts both low-S and high-S DER signatures (Android Keystore may output high-S).
pub fn verify_ecdsa_p256(
    public_key_spki_b64: &str,
    message: &[u8],
    signature_der_b64: &str,
) -> Result<(), CryptoError> {
    let spki_der = B64
        .decode(public_key_spki_b64.trim())
        .map_err(|e| CryptoError::InvalidPublicKey(e.to_string()))?;
    let verifying_key = VerifyingKey::from_public_key_der(&spki_der)
        .map_err(|e| CryptoError::InvalidPublicKey(e.to_string()))?;

    let sig_der = B64
        .decode(signature_der_b64.trim())
        .map_err(|e| CryptoError::InvalidSignature(e.to_string()))?;
    let sig = Signature::from_der(&sig_der)
        .map_err(|e| CryptoError::InvalidSignature(e.to_string()))?;

    let normalized = sig.normalize_s().unwrap_or(sig);
    verifying_key
        .verify(message, &normalized)
        .map_err(|_| CryptoError::VerificationFailed)
}

#[allow(deprecated)]
fn ring_provider() -> rustls::crypto::CryptoProvider {
    rustls::crypto::ring::default_provider()
}

/// Installs the rustls ring CryptoProvider once per process
pub fn ensure_rustls_provider() {
    let _ = ring_provider().install_default();
}

/// Custom TLS 1.3 verifier that enforces exact SHA-256 leaf certificate pinning
/// while still validating the server's cryptographic TLS handshake signature.
#[derive(Debug)]
pub struct PinnedServerCertVerifier {
    expected_sha256: [u8; 32],
    algs: WebPkiSupportedAlgorithms,
}

impl PinnedServerCertVerifier {
    pub fn from_hex(expected_fp_hex: &str) -> Result<Self, CryptoError> {
        let bytes = hex::decode(expected_fp_hex.trim())
            .map_err(|e| CryptoError::TlsConfig(format!("invalid fingerprint hex: {e}")))?;
        if bytes.len() != 32 {
            return Err(CryptoError::TlsConfig(
                "certificate SHA-256 fingerprint must be 32 bytes (64 hex chars)".into(),
            ));
        }
        let mut expected_sha256 = [0u8; 32];
        expected_sha256.copy_from_slice(&bytes);
        Ok(Self {
            expected_sha256,
            algs: ring_provider().signature_verification_algorithms,
        })
    }
}

impl ServerCertVerifier for PinnedServerCertVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        _intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let actual = sha256_bytes(end_entity.as_ref());
        if constant_time_eq(&actual, &self.expected_sha256) {
            Ok(ServerCertVerified::assertion())
        } else {
            Err(rustls::Error::InvalidCertificate(
                rustls::CertificateError::BadSignature,
            ))
        }
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.algs)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.algs)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.algs.supported_schemes()
    }
}

fn build_transport_config() -> quinn::TransportConfig {
    let mut transport = quinn::TransportConfig::default();
    if let Ok(timeout) = quinn::IdleTimeout::try_from(Duration::from_secs(20)) {
        transport.max_idle_timeout(Some(timeout));
    }
    transport.keep_alive_interval(Some(Duration::from_secs(3)));
    transport.datagram_receive_buffer_size(Some(65536));
    transport.datagram_send_buffer_size(65536);
    transport.max_concurrent_uni_streams(512u32.into());
    transport.max_concurrent_bidi_streams(16u32.into());
    transport.receive_window((16 * 1024 * 1024u32).into());
    transport.stream_receive_window((8 * 1024 * 1024u32).into());
    transport.send_window(12 * 1024 * 1024);
    transport.congestion_controller_factory(Arc::new(quinn::congestion::BbrConfig::default()));
    transport
}

pub fn build_quic_server_config(
    cert_pem: &str,
    key_pem: &str,
) -> Result<quinn::ServerConfig, CryptoError> {
    ensure_rustls_provider();
    let cert_der = CertificateDer::from(extract_first_pem_der(cert_pem)?);
    let key_der = PrivateKeyDer::Pkcs8(PrivatePkcs8KeyDer::from(extract_first_pem_der(key_pem)?));

    let mut tls_cfg = rustls::ServerConfig::builder_with_provider(Arc::new(ring_provider()))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .map_err(|e| CryptoError::TlsConfig(e.to_string()))?
    .with_no_client_auth()
    .with_single_cert(vec![cert_der], key_der)
    .map_err(|e| CryptoError::TlsConfig(e.to_string()))?;

    tls_cfg.alpn_protocols = vec![QUIC_ALPN.to_vec()];
    tls_cfg.max_early_data_size = 0; // Disable 0-RTT for strict replay protection

    let quic_tls = quinn::crypto::rustls::QuicServerConfig::try_from(tls_cfg)
        .map_err(|e| CryptoError::TlsConfig(e.to_string()))?;
    let mut server_cfg = quinn::ServerConfig::with_crypto(Arc::new(quic_tls));
    server_cfg.transport_config(Arc::new(build_transport_config()));
    Ok(server_cfg)
}

pub fn build_pinned_quic_client_config(
    expected_cert_fp_hex: &str,
) -> Result<quinn::ClientConfig, CryptoError> {
    ensure_rustls_provider();
    let verifier = Arc::new(PinnedServerCertVerifier::from_hex(expected_cert_fp_hex)?);

    let mut tls_cfg = rustls::ClientConfig::builder_with_provider(Arc::new(ring_provider()))
    .with_protocol_versions(&[&rustls::version::TLS13])
    .map_err(|e| CryptoError::TlsConfig(e.to_string()))?
    .dangerous()
    .with_custom_certificate_verifier(verifier)
    .with_no_client_auth();

    tls_cfg.alpn_protocols = vec![QUIC_ALPN.to_vec()];

    let quic_tls = quinn::crypto::rustls::QuicClientConfig::try_from(tls_cfg)
        .map_err(|e| CryptoError::TlsConfig(e.to_string()))?;
    let mut client_cfg = quinn::ClientConfig::new(Arc::new(quic_tls));
    client_cfg.transport_config(Arc::new(build_transport_config()));
    Ok(client_cfg)
}

// ---------------------------------------------------------------------------
// Replay Protection (60s Rolling Nonce Cache) & Per-IP Brute-Force Limiter
// ---------------------------------------------------------------------------

#[derive(Debug, Default)]
pub struct NonceCache {
    seen: HashMap<String, Instant>,
    order: VecDeque<(String, Instant)>,
}

impl NonceCache {
    pub fn check_and_insert(&mut self, nonce: &str) -> bool {
        let now = Instant::now();
        let ttl = Duration::from_secs(NONCE_TTL_SECONDS);
        while let Some((old_nonce, ts)) = self.order.front() {
            let ts_val = *ts;
            if now.duration_since(ts_val) > ttl {
                let key = old_nonce.clone();
                self.order.pop_front();
                if self.seen.get(&key) == Some(&ts_val) {
                    self.seen.remove(&key);
                }
            } else {
                break;
            }
        }
        if self.seen.contains_key(nonce) {
            return false;
        }
        self.seen.insert(nonce.to_string(), now);
        self.order.push_back((nonce.to_string(), now));
        true
    }
}

#[derive(Debug, Default)]
struct IpFailureRecord {
    failures: u32,
    banned_until: Option<Instant>,
    last_failure: Option<Instant>,
}

#[derive(Debug, Default)]
pub struct AuthRateLimiter {
    records: HashMap<IpAddr, IpFailureRecord>,
}

impl AuthRateLimiter {
    pub fn is_banned(&mut self, ip: IpAddr) -> bool {
        let now = Instant::now();
        if let Some(rec) = self.records.get_mut(&ip) {
            if let Some(until) = rec.banned_until {
                if now < until {
                    return true;
                }
                rec.banned_until = None;
                rec.failures = 0;
            }
        }
        false
    }

    pub fn record_failure(&mut self, ip: IpAddr) -> Option<Duration> {
        let now = Instant::now();
        let rec = self.records.entry(ip).or_default();
        if let Some(last) = rec.last_failure {
            if now.duration_since(last) > Duration::from_secs(300) {
                rec.failures = 0;
            }
        }
        rec.last_failure = Some(now);
        rec.failures = rec.failures.saturating_add(1);

        // Exponential lockout after 5 failures: 30s, 60s, 120s, 240s, max 900s
        if rec.failures >= 5 {
            let shift = (rec.failures - 5).min(5);
            let secs = (30u64 << shift).min(900);
            let dur = Duration::from_secs(secs);
            rec.banned_until = Some(now + dur);
            return Some(dur);
        }
        None
    }

    pub fn record_success(&mut self, ip: IpAddr) {
        self.records.remove(&ip);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p256::pkcs8::EncodePublicKey;

    #[test]
    fn cert_gen_and_fingerprint_roundtrip() {
        let (cert_pem, key_pem, fp) = generate_self_signed_cert("TEST-PC").unwrap();
        assert_eq!(fp.len(), 64);
        assert!(cert_pem.contains("BEGIN CERTIFICATE"));
        assert!(key_pem.contains("BEGIN PRIVATE KEY"));
        assert_eq!(cert_fingerprint_from_pem(&cert_pem).unwrap(), fp);

        // Build both QUIC server and pinned client configs cleanly
        let _srv = build_quic_server_config(&cert_pem, &key_pem).unwrap();
        let _cli = build_pinned_quic_client_config(&fp).unwrap();
    }

    #[test]
    fn ecdsa_sign_and_verify_including_session_challenge() {
        let sk = SigningKey::random(&mut rand::rngs::OsRng);
        let spki = sk.verifying_key().to_public_key_der().unwrap();
        let spki_b64 = B64.encode(spki.as_bytes());

        let msg = build_session_challenge_payload(
            "dev-1",
            "sess-1",
            "aabb",
            "ccdd",
            1700000000,
            "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef",
        );
        let sig_b64 = sign_ecdsa_p256(&sk, &msg);
        verify_ecdsa_p256(&spki_b64, &msg, &sig_b64).unwrap();

        // Tampered payload must fail
        let mut tampered = msg.clone();
        tampered[0] ^= 0xFF;
        assert!(verify_ecdsa_p256(&spki_b64, &tampered, &sig_b64).is_err());
    }

    #[test]
    fn nonce_cache_rejects_replay() {
        let mut cache = NonceCache::default();
        assert!(cache.check_and_insert("nonce-1"));
        assert!(!cache.check_and_insert("nonce-1"));
        assert!(cache.check_and_insert("nonce-2"));
    }

    #[test]
    fn rate_limiter_locks_out_after_five_failures() {
        let mut rl = AuthRateLimiter::default();
        let ip: IpAddr = "192.168.1.99".parse().unwrap();
        for _ in 0..4 {
            assert!(rl.record_failure(ip).is_none());
            assert!(!rl.is_banned(ip));
        }
        assert!(rl.record_failure(ip).is_some());
        assert!(rl.is_banned(ip));
        rl.record_success(ip);
        assert!(!rl.is_banned(ip));
    }
}
