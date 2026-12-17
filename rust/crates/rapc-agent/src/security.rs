use std::net::IpAddr;
use std::sync::Arc;
use std::time::{Duration, Instant};

use rapc_protocol::{
    ActiveSessionInfo, AuthRateLimiter, NonceCache, PairedDevicePublic,
    build_http_canonical_payload, build_rpc_challenge_payload, build_session_challenge_payload,
    constant_time_eq, generate_random_hex, now_unix_seconds, verify_ecdsa_p256,
    verify_timestamp_skew,
};
use tokio::sync::{Mutex, Notify};
use uuid::Uuid;

use crate::config::{AgentConfig, AuditLogger, DeviceStore, PairedDeviceRecord};

pub const PAIRING_WINDOW_SECONDS: u64 = 120;

pub struct PairingWindow {
    pub token: String,
    pub expires_at: Instant,
}

pub struct ActiveSessionSlot {
    pub info: ActiveSessionInfo,
    pub kill_notify: Arc<Notify>,
}

pub struct SecurityState {
    pub config: AgentConfig,
    pub cert_fingerprint_hex: String,
    pub iroh_endpoint_id: Option<String>,
    pub local_admin_token: String,
    pub audit: AuditLogger,
    pub devices: Mutex<DeviceStore>,
    pub pairing: Mutex<Option<PairingWindow>>,
    pub nonces: Mutex<NonceCache>,
    pub rate_limiter: Mutex<AuthRateLimiter>,
    pub active_session: Mutex<Option<ActiveSessionSlot>>,
}

impl SecurityState {
    pub fn new(
        config: AgentConfig,
        cert_fingerprint_hex: String,
        iroh_endpoint_id: Option<String>,
        local_admin_token: String,
        devices: DeviceStore,
    ) -> Arc<Self> {
        let audit = AuditLogger::new(&config.data_dir);
        Arc::new(Self {
            config,
            cert_fingerprint_hex,
            iroh_endpoint_id,
            local_admin_token,
            audit,
            devices: Mutex::new(devices),
            pairing: Mutex::new(None),
            nonces: Mutex::new(NonceCache::default()),
            rate_limiter: Mutex::new(AuthRateLimiter::default()),
            active_session: Mutex::new(None),
        })
    }

    pub async fn open_pairing_window(&self) -> String {
        let token = generate_random_hex(16);
        let mut guard = self.pairing.lock().await;
        *guard = Some(PairingWindow {
            token: token.clone(),
            expires_at: Instant::now() + Duration::from_secs(PAIRING_WINDOW_SECONDS),
        });
        self.audit
            .log("pair_window_opened", None, None, "60s single-use pairing token opened");
        token
    }

    pub async fn consume_pairing_token(&self, candidate: &str) -> bool {
        let mut guard = self.pairing.lock().await;
        if let Some(win) = guard.as_ref() {
            if Instant::now() <= win.expires_at
                && constant_time_eq(win.token.as_bytes(), candidate.trim().as_bytes())
            {
                *guard = None; // single-use
                return true;
            }
            if Instant::now() > win.expires_at {
                *guard = None;
            }
        }
        false
    }

    pub async fn register_device(
        &self,
        device_name: String,
        public_key_spki_b64: String,
        peer: &str,
    ) -> anyhow::Result<PairedDeviceRecord> {
        // Validate SPKI public key format before storing
        let dummy = b"rapc-spki-check";
        if let Err(rapc_protocol::CryptoError::InvalidPublicKey(e)) =
            verify_ecdsa_p256(&public_key_spki_b64, dummy, "AAAA")
        {
            return Err(anyhow::anyhow!("Invalid ECDSA P-256 public key: {e}"));
        }

        let clean_name: String = device_name
            .trim()
            .chars()
            .filter(|c| !c.is_control())
            .take(64)
            .collect();
        let rec = PairedDeviceRecord {
            device_id: Uuid::new_v4().to_string(),
            device_name: if clean_name.is_empty() {
                "Android Device".to_string()
            } else {
                clean_name
            },
            public_key_spki_b64: public_key_spki_b64.trim().to_string(),
            paired_at_unix: now_unix_seconds(),
            last_seen_unix: Some(now_unix_seconds()),
        };

        let mut store = self.devices.lock().await;
        store.devices.push(rec.clone());
        store.save(&self.config.data_dir)?;
        self.audit.log(
            "pair_success",
            Some(&rec.device_id),
            Some(peer),
            &format!("Paired device '{}'", rec.device_name),
        );
        Ok(rec)
    }

    pub async fn list_devices(&self) -> Vec<PairedDevicePublic> {
        let store = self.devices.lock().await;
        store.devices.iter().map(|d| d.to_public()).collect()
    }

    pub async fn revoke_device(&self, device_id: &str, actor: &str) -> anyhow::Result<bool> {
        let removed = {
            let mut store = self.devices.lock().await;
            let rem = store.revoke(device_id);
            if rem.is_some() {
                store.save(&self.config.data_dir)?;
            }
            rem
        };

        if let Some(dev) = removed {
            // Immediately kick if this revoked phone currently holds an active remote session!
            let mut active = self.active_session.lock().await;
            if let Some(slot) = active.as_ref() {
                if slot.info.device_id == device_id {
                    slot.kill_notify.notify_waiters();
                    *active = None;
                }
            }
            self.audit.log(
                "device_revoked",
                Some(device_id),
                Some(actor),
                &format!("Revoked device '{}'", dev.device_name),
            );
            Ok(true)
        } else {
            Ok(false)
        }
    }

    pub async fn kick_active_session(&self, reason: &str, actor: &str) -> bool {
        let mut active = self.active_session.lock().await;
        if let Some(slot) = active.take() {
            slot.kill_notify.notify_waiters();
            self.audit.log(
                "session_kicked",
                Some(&slot.info.device_id),
                Some(actor),
                reason,
            );
            true
        } else {
            false
        }
    }

    pub async fn active_session_info(&self) -> Option<ActiveSessionInfo> {
        self.active_session
            .lock()
            .await
            .as_ref()
            .map(|s| s.info.clone())
    }

    pub fn verify_local_admin(&self, token_header: Option<&str>, peer_ip: IpAddr) -> bool {
        if !peer_ip.is_loopback() {
            return false;
        }
        match token_header {
            Some(tok) => constant_time_eq(tok.as_bytes(), self.local_admin_token.as_bytes()),
            None => false,
        }
    }

    pub async fn verify_http_request(
        &self,
        peer_ip: IpAddr,
        device_id: &str,
        timestamp_str: &str,
        nonce: &str,
        signature_b64: &str,
        method: &str,
        path_and_query: &str,
        body: &[u8],
    ) -> Result<PairedDeviceRecord, (axum::http::StatusCode, String)> {
        use axum::http::StatusCode;

        {
            let mut rl = self.rate_limiter.lock().await;
            if rl.is_banned(peer_ip) {
                return Err((StatusCode::TOO_MANY_REQUESTS, "IP temporarily locked out".into()));
            }
        }

        let ts: i64 = timestamp_str
            .parse()
            .map_err(|_| (StatusCode::UNAUTHORIZED, "Invalid timestamp header".into()))?;
        if verify_timestamp_skew(ts, now_unix_seconds()).is_err() {
            self.record_auth_fail(peer_ip, Some(device_id), "HTTP timestamp skew")
                .await;
            return Err((StatusCode::UNAUTHORIZED, "Timestamp outside ±30s window".into()));
        }

        if nonce.len() < 12 || nonce.len() > 128 {
            self.record_auth_fail(peer_ip, Some(device_id), "Invalid HTTP nonce")
                .await;
            return Err((StatusCode::UNAUTHORIZED, "Invalid nonce".into()));
        }

        let dev = {
            let store = self.devices.lock().await;
            store.find(device_id).cloned()
        };
        let Some(dev) = dev else {
            self.record_auth_fail(peer_ip, Some(device_id), "Unknown device_id")
                .await;
            return Err((StatusCode::UNAUTHORIZED, "Unknown or revoked device".into()));
        };

        let canonical = build_http_canonical_payload(method, path_and_query, ts, nonce, body);
        if verify_ecdsa_p256(&dev.public_key_spki_b64, &canonical, signature_b64).is_err() {
            self.record_auth_fail(peer_ip, Some(device_id), "Bad HTTP ECDSA signature")
                .await;
            return Err((StatusCode::UNAUTHORIZED, "Signature verification failed".into()));
        }

        // Check replay nonce AFTER signature verification so unauthenticated attackers cannot pollute nonce cache
        {
            let mut nc = self.nonces.lock().await;
            if !nc.check_and_insert(nonce) {
                self.record_auth_fail(peer_ip, Some(device_id), "Replayed HTTP nonce")
                    .await;
                return Err((StatusCode::UNAUTHORIZED, "Replayed nonce rejected".into()));
            }
        }

        self.rate_limiter.lock().await.record_success(peer_ip);
        {
            let mut store = self.devices.lock().await;
            store.touch(&dev.device_id);
        }
        Ok(dev)
    }

    pub async fn verify_session_challenge(
        &self,
        peer_ip: IpAddr,
        device_id: &str,
        session_id: &str,
        server_nonce_hex: &str,
        client_nonce_hex: &str,
        server_timestamp_unix: i64,
        signature_der_b64: &str,
    ) -> Result<PairedDeviceRecord, String> {
        let dev = {
            let store = self.devices.lock().await;
            store.find(device_id).cloned()
        }
        .ok_or_else(|| "Unknown or revoked device".to_string())?;

        let payload = build_session_challenge_payload(
            device_id,
            session_id,
            server_nonce_hex,
            client_nonce_hex,
            server_timestamp_unix,
            &self.cert_fingerprint_hex,
        );

        if verify_ecdsa_p256(&dev.public_key_spki_b64, &payload, signature_der_b64).is_err() {
            self.record_auth_fail(peer_ip, Some(device_id), "Bad QUIC session signature")
                .await;
            return Err("Hardware signature verification failed".to_string());
        }

        {
            let mut nc = self.nonces.lock().await;
            if !nc.check_and_insert(client_nonce_hex) {
                self.record_auth_fail(peer_ip, Some(device_id), "Replayed QUIC client nonce")
                    .await;
                return Err("Replayed client nonce rejected".to_string());
            }
        }

        self.rate_limiter.lock().await.record_success(peer_ip);
        {
            let mut store = self.devices.lock().await;
            store.touch(&dev.device_id);
        }
        Ok(dev)
    }

    pub async fn verify_rpc_challenge(
        &self,
        peer_ip: IpAddr,
        device_id: &str,
        server_nonce_hex: &str,
        client_nonce_hex: &str,
        server_timestamp_unix: i64,
        rpc_tag: &str,
        signature_der_b64: &str,
    ) -> Result<PairedDeviceRecord, String> {
        let dev = {
            let store = self.devices.lock().await;
            store.find(device_id).cloned()
        }
        .ok_or_else(|| "Unknown or revoked device".to_string())?;

        let payload = build_rpc_challenge_payload(
            device_id,
            server_nonce_hex,
            client_nonce_hex,
            server_timestamp_unix,
            &self.cert_fingerprint_hex,
            rpc_tag,
        );

        if verify_ecdsa_p256(&dev.public_key_spki_b64, &payload, signature_der_b64).is_err() {
            self.record_auth_fail(peer_ip, Some(device_id), "Bad P2P RPC signature")
                .await;
            return Err("Hardware signature verification failed".to_string());
        }

        {
            let mut nc = self.nonces.lock().await;
            if !nc.check_and_insert(client_nonce_hex) {
                self.record_auth_fail(peer_ip, Some(device_id), "Replayed P2P RPC nonce")
                    .await;
                return Err("Replayed client nonce rejected".to_string());
            }
        }

        self.rate_limiter.lock().await.record_success(peer_ip);
        {
            let mut store = self.devices.lock().await;
            store.touch(&dev.device_id);
        }
        Ok(dev)
    }

    pub async fn record_auth_fail(&self, peer_ip: IpAddr, device_id: Option<&str>, reason: &str) {
        let peer_s = peer_ip.to_string();
        let ban = self.rate_limiter.lock().await.record_failure(peer_ip);
        if let Some(dur) = ban {
            self.audit.log(
                "auth_ban",
                device_id,
                Some(&peer_s),
                &format!("{reason} — IP banned for {}s", dur.as_secs()),
            );
        } else {
            self.audit.log("auth_failed", device_id, Some(&peer_s), reason);
        }
    }
}
