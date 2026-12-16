use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use rapc_protocol::{
    DEFAULT_HTTPS_PORT, DEFAULT_QUIC_PORT, PairedDevicePublic, cert_fingerprint_from_pem,
    generate_random_hex, generate_self_signed_cert, now_unix_seconds,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub pc_name: String,
    pub https_port: u16,
    pub quic_port: u16,
    pub auto_lock_on_disconnect: bool,
    pub idle_timeout_secs: u64,
    pub allow_clipboard: bool,
    pub dry_run: bool,
    pub running_as_service: bool,
    pub data_dir: PathBuf,
}

impl AgentConfig {
    pub fn default_data_dir(as_service: bool) -> PathBuf {
        if as_service {
            if let Ok(pd) = std::env::var("ProgramData") {
                return PathBuf::from(pd).join("RA-PC");
            }
        }
        if let Ok(la) = std::env::var("LOCALAPPDATA") {
            return PathBuf::from(la).join("RA-PC");
        }
        PathBuf::from(".").join("rapc-data")
    }

    pub fn detect_pc_name() -> String {
        std::env::var("COMPUTERNAME")
            .or_else(|_| std::env::var("HOSTNAME"))
            .unwrap_or_else(|_| "WINDOWS-PC".to_string())
    }

    pub fn new(
        data_dir: Option<PathBuf>,
        https_port: Option<u16>,
        quic_port: Option<u16>,
        dry_run: bool,
        auto_lock_on_disconnect: bool,
        idle_timeout_secs: u64,
        as_service: bool,
    ) -> Self {
        Self {
            pc_name: Self::detect_pc_name(),
            https_port: https_port.unwrap_or(DEFAULT_HTTPS_PORT),
            quic_port: quic_port.unwrap_or(DEFAULT_QUIC_PORT),
            auto_lock_on_disconnect,
            idle_timeout_secs,
            allow_clipboard: true,
            dry_run,
            running_as_service: as_service,
            data_dir: data_dir.unwrap_or_else(|| Self::default_data_dir(as_service)),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PairedDeviceRecord {
    pub device_id: String,
    pub device_name: String,
    pub public_key_spki_b64: String,
    pub paired_at_unix: i64,
    #[serde(default)]
    pub last_seen_unix: Option<i64>,
}

impl PairedDeviceRecord {
    pub fn to_public(&self) -> PairedDevicePublic {
        PairedDevicePublic {
            device_id: self.device_id.clone(),
            device_name: self.device_name.clone(),
            paired_at_unix: self.paired_at_unix,
            last_seen_unix: self.last_seen_unix,
        }
    }
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct DeviceStore {
    pub devices: Vec<PairedDeviceRecord>,
}

impl DeviceStore {
    pub fn load(data_dir: &Path) -> Result<Self> {
        let path = data_dir.join("paired_devices.json");
        if !path.exists() {
            return Ok(Self::default());
        }
        let text = fs::read_to_string(&path)
            .with_context(|| format!("Failed reading {}", path.display()))?;
        let store: Self = serde_json::from_str(&text)
            .with_context(|| format!("Invalid JSON in {}", path.display()))?;
        Ok(store)
    }

    pub fn save(&self, data_dir: &Path) -> Result<()> {
        fs::create_dir_all(data_dir)?;
        let path = data_dir.join("paired_devices.json");
        let tmp = data_dir.join("paired_devices.json.tmp");
        let body = serde_json::to_string_pretty(self)?;
        fs::write(&tmp, body)?;
        fs::rename(&tmp, &path)?;
        Ok(())
    }

    pub fn find(&self, device_id: &str) -> Option<&PairedDeviceRecord> {
        self.devices.iter().find(|d| d.device_id == device_id)
    }

    pub fn touch(&mut self, device_id: &str) {
        if let Some(d) = self.devices.iter_mut().find(|d| d.device_id == device_id) {
            d.last_seen_unix = Some(now_unix_seconds());
        }
    }

    pub fn revoke(&mut self, device_id: &str) -> Option<PairedDeviceRecord> {
        let pos = self.devices.iter().position(|d| d.device_id == device_id)?;
        Some(self.devices.remove(pos))
    }
}

pub struct TlsIdentity {
    pub cert_pem: String,
    pub key_pem: String,
    pub cert_path: PathBuf,
    pub key_path: PathBuf,
    pub fingerprint_hex: String,
}

pub fn load_or_create_tls_identity(data_dir: &Path, pc_name: &str) -> Result<TlsIdentity> {
    fs::create_dir_all(data_dir)?;
    let cert_path = data_dir.join("cert.pem");
    let key_path = data_dir.join("key.pem");

    if cert_path.exists() && key_path.exists() {
        let cert_pem = fs::read_to_string(&cert_path)?;
        let key_pem = fs::read_to_string(&key_path)?;
        let fp = cert_fingerprint_from_pem(&cert_pem)?;
        return Ok(TlsIdentity {
            cert_pem,
            key_pem,
            cert_path,
            key_path,
            fingerprint_hex: fp,
        });
    }

    let (cert_pem, key_pem, fp) = generate_self_signed_cert(pc_name)?;
    fs::write(&cert_path, &cert_pem)?;
    fs::write(&key_path, &key_pem)?;
    tracing::info!("Generated new TLS 1.3 ECDSA P-256 identity (fp={fp})");
    Ok(TlsIdentity {
        cert_pem,
        key_pem,
        cert_path,
        key_path,
        fingerprint_hex: fp,
    })
}

pub fn load_or_create_local_admin_token(data_dir: &Path) -> Result<String> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join("local_admin.token");
    if path.exists() {
        let tok = fs::read_to_string(&path)?.trim().to_string();
        if tok.len() >= 32 {
            return Ok(tok);
        }
    }
    let tok = generate_random_hex(32);
    fs::write(&path, &tok)?;
    Ok(tok)
}

pub fn load_or_create_iroh_secret_key(data_dir: &Path) -> Result<iroh::SecretKey> {
    fs::create_dir_all(data_dir)?;
    let path = data_dir.join("iroh_key.hex");
    if path.exists() {
        let hex_str = fs::read_to_string(&path)?.trim().to_string();
        if let Ok(bytes) = hex::decode(&hex_str) {
            if bytes.len() == 32 {
                let mut arr = [0u8; 32];
                arr.copy_from_slice(&bytes);
                return Ok(iroh::SecretKey::from_bytes(&arr));
            }
        }
    }
    let hex_str = generate_random_hex(32);
    let bytes = hex::decode(&hex_str)?;
    let mut arr = [0u8; 32];
    arr.copy_from_slice(&bytes);
    fs::write(&path, &hex_str)?;
    let sk = iroh::SecretKey::from_bytes(&arr);
    tracing::info!("Generated new persistent Iroh P2P EndpointId: {}", sk.public());
    Ok(sk)
}

#[derive(Debug, Clone)]
pub struct AuditLogger {
    path: PathBuf,
}

#[derive(Serialize)]
struct AuditRecord<'a> {
    ts: i64,
    event: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    device_id: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    peer: Option<&'a str>,
    detail: &'a str,
}

impl AuditLogger {
    pub fn new(data_dir: &Path) -> Self {
        Self {
            path: data_dir.join("audit.jsonl"),
        }
    }

    pub fn log(&self, event: &str, device_id: Option<&str>, peer: Option<&str>, detail: &str) {
        let rec = AuditRecord {
            ts: now_unix_seconds(),
            event,
            device_id,
            peer,
            detail,
        };
        if let Ok(line) = serde_json::to_string(&rec) {
            if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&self.path) {
                let _ = writeln!(f, "{line}");
            }
        }
    }
}
