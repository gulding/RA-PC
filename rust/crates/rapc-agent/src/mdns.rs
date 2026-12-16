use mdns_sd::{ServiceDaemon, ServiceInfo};
use rapc_protocol::{MDNS_SERVICE_TYPE, PROTOCOL_VERSION};

pub struct MdnsAdvertiser {
    daemon: ServiceDaemon,
    fullname: String,
}

impl MdnsAdvertiser {
    pub fn start(
        pc_name: &str,
        https_port: u16,
        quic_port: u16,
        lan_ip: &str,
        mac: &str,
    ) -> anyhow::Result<Self> {
        let daemon = ServiceDaemon::new()?;
        let instance_name = format!("RA-PC-{}", sanitize_label(pc_name));
        let host_name = format!("{}.local.", sanitize_label(pc_name));
        let ver_str = PROTOCOL_VERSION.to_string();
        let qport_str = quic_port.to_string();
        let props = [
            ("version", ver_str.as_str()),
            ("qport", qport_str.as_str()),
            ("mac", mac),
            ("name", pc_name),
        ];

        let info = ServiceInfo::new(
            MDNS_SERVICE_TYPE,
            &instance_name,
            &host_name,
            lan_ip,
            https_port,
            &props[..],
        )?;
        let fullname = info.get_fullname().to_string();
        daemon.register(info)?;
        tracing::info!(
            "mDNS advertising {} at {}:{} (QUIC {})",
            fullname,
            lan_ip,
            https_port,
            quic_port
        );
        Ok(Self { daemon, fullname })
    }
}

impl Drop for MdnsAdvertiser {
    fn drop(&mut self) {
        let _ = self.daemon.unregister(&self.fullname);
        let _ = self.daemon.shutdown();
    }
}

fn sanitize_label(s: &str) -> String {
    let clean: String = s
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-')
        .take(32)
        .collect();
    if clean.is_empty() {
        "rapc-host".to_string()
    } else {
        clean
    }
}
