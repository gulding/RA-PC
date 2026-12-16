use std::net::Ipv4Addr;

use network_interface::{Addr, NetworkInterface, NetworkInterfaceConfig};

#[derive(Debug, Clone)]
pub struct NetworkSummary {
    pub lan_ip: String,
    pub broadcast_ip: String,
    pub mac_address: String,
    pub tailscale_ip: Option<String>,
}

fn is_tailscale_ipv4(ip: Ipv4Addr) -> bool {
    let o = ip.octets();
    // Tailscale uses RFC 6598 CGNAT 100.64.0.0/10 (100.64.0.0 - 100.127.255.255)
    o[0] == 100 && (64..=127).contains(&o[1])
}

fn is_private_lan_ipv4(ip: Ipv4Addr) -> bool {
    ip.is_private() && !ip.is_loopback() && !ip.is_link_local()
}

pub fn detect_network_summary() -> NetworkSummary {
    let mut lan_ip: Option<Ipv4Addr> = None;
    let mut broadcast_ip: Option<Ipv4Addr> = None;
    let mut mac_address: Option<String> = None;
    let mut tailscale_ip: Option<Ipv4Addr> = None;

    if let Ok(ifaces) = NetworkInterface::show() {
        for iface in ifaces {
            let name_lower = iface.name.to_ascii_lowercase();
            let looks_virtual = name_lower.contains("vethernet")
                || name_lower.contains("vmware")
                || name_lower.contains("virtualbox")
                || name_lower.contains("wsl")
                || name_lower.contains("docker")
                || name_lower.contains("loopback");

            for addr in &iface.addr {
                if let Addr::V4(v4) = addr {
                    let ip = v4.ip;
                    if is_tailscale_ipv4(ip) || name_lower.contains("tailscale") {
                        if !ip.is_loopback() && tailscale_ip.is_none() {
                            tailscale_ip = Some(ip);
                        }
                        continue;
                    }
                    if is_private_lan_ipv4(ip) && !looks_virtual && lan_ip.is_none() {
                        lan_ip = Some(ip);
                        broadcast_ip = v4.broadcast.or_else(|| {
                            v4.netmask.map(|mask| {
                                let ip_u = u32::from(ip);
                                let m_u = u32::from(mask);
                                Ipv4Addr::from(ip_u | !m_u)
                            })
                        });
                        if let Some(mac) = &iface.mac_addr {
                            if !mac.is_empty() && mac != "00:00:00:00:00:00" {
                                mac_address = Some(mac.to_ascii_uppercase());
                            }
                        }
                    }
                }
            }
        }
    }

    let final_lan = lan_ip.unwrap_or(Ipv4Addr::new(127, 0, 0, 1));
    let final_bcast = broadcast_ip.unwrap_or_else(|| {
        let o = final_lan.octets();
        Ipv4Addr::new(o[0], o[1], o[2], 255)
    });

    NetworkSummary {
        lan_ip: final_lan.to_string(),
        broadcast_ip: final_bcast.to_string(),
        mac_address: mac_address.unwrap_or_else(|| "00:00:00:00:00:00".to_string()),
        tailscale_ip: tailscale_ip.map(|ip| ip.to_string()),
    }
}
