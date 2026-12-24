use std::net::{IpAddr, Ipv4Addr, UdpSocket};

/// The address this computer uses on the network. Nothing is sent: connecting
/// a UDP socket only asks the system which interface it would use.
pub fn network_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).ok()?;
    socket.connect((Ipv4Addr::new(192, 0, 2, 1), 9)).ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}
