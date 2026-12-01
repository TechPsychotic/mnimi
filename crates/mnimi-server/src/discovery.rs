//! LAN discovery: advertise `_mnimi._tcp.local.` over mDNS so phones find the
//! home server without typing an IP — and know they're *home* (the backup
//! client only syncs when it can see this service, optionally on an SSID it
//! has been told about).

use mdns_sd::{ServiceDaemon, ServiceInfo};

pub const SERVICE: &str = "_mnimi._tcp.local.";

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .or_else(|_| std::fs::read_to_string("/etc/hostname"))
        .map(|s| s.trim().to_string())
        .ok()
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "mnimi".into())
}

/// Start advertising; keep the returned daemon alive for as long as the
/// service should be visible.
pub fn advertise(port: u16, server_id: &str) -> anyhow::Result<ServiceDaemon> {
    let host = hostname();
    let daemon = ServiceDaemon::new()?;
    let props = [
        ("id", server_id),
        ("version", env!("CARGO_PKG_VERSION")),
        ("api", "1"),
        ("path", "/"),
    ];
    let info = ServiceInfo::new(
        SERVICE,
        &format!("mnimi on {host}"),
        &format!("{host}.local."),
        (),
        port,
        &props[..],
    )?
    .enable_addr_auto();
    daemon.register(info)?;
    tracing::info!("mDNS: advertising {SERVICE} as \"mnimi on {host}\" (port {port})");
    Ok(daemon)
}
