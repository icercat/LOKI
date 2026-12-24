//! How hosts on the same private network find each other. Whoever looks sends
//! a small question to everybody, and each host answers that sender alone.
//! Answers to a question may pass a firewall, so looking needs no exception.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    net::{IpAddr, Ipv4Addr, SocketAddr},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{
    net::UdpSocket,
    task::JoinHandle,
    time::{Instant, interval, sleep, timeout},
};

use crate::network::network_address;

/// Hosts are looked for here, the port of the default config.
const PORT: u16 = 25654;
/// Ends with the version of the question. A host ignores the ones it does not know.
const MAGIC: &[u8] = b"loki:find:1\n";
const VERSION: u32 = 1;
const NONCE_BYTES: usize = 8;
/// The question is padded to this and no answer is longer, so that a host is
/// of no use for sending somebody more than was sent to it.
const QUESTION_BYTES: usize = 512;
const NAME_CHARS: usize = 63;

/// Far more than a few people looking at once need.
const ANSWERS_PER_SECOND: u32 = 40;
/// Windows reports a refused earlier answer as an error of the next receive.
const AFTER_ERROR: Duration = Duration::from_millis(10);

const ROUNDS: u32 = 3;
const BETWEEN_ROUNDS: Duration = Duration::from_millis(400);
const LISTENING: Duration = Duration::from_millis(1_500);
const LOOKUP: Duration = Duration::from_millis(300);
const MAX_HOSTS: usize = 32;
const MAX_TARGETS: usize = 9;

type Nonce = [u8; NONCE_BYTES];

/// Another computer's host. Its name is whatever that computer says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct FoundHost {
    pub name: String,
    pub address: String,
}

#[derive(Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Answer {
    v: u32,
    nonce: String,
    name: String,
    port: u16,
}

fn question(nonce: Nonce) -> [u8; QUESTION_BYTES] {
    let mut bytes = [0; QUESTION_BYTES];
    let (magic, rest) = bytes.split_at_mut(MAGIC.len());
    magic.copy_from_slice(MAGIC);
    rest[..NONCE_BYTES].copy_from_slice(&nonce);
    bytes
}

fn nonce_of(datagram: &[u8]) -> Option<Nonce> {
    let rest = datagram.strip_prefix(MAGIC)?;
    let is_whole = datagram.len() == QUESTION_BYTES;
    is_whole.then(|| rest.first_chunk().copied()).flatten()
}

fn written(nonce: Nonce) -> String {
    format!("{:016x}", u64::from_be_bytes(nonce))
}

/// Whether an address can only belong to this computer or a network around it.
fn is_near(address: IpAddr) -> bool {
    match address.to_canonical() {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unique_local() || v6.is_unicast_link_local(),
    }
}

/// Characters that draw nothing or turn the words around them.
fn is_hidden(letter: char) -> bool {
    letter.is_control()
        || matches!(letter,
            '\u{ad}' | '\u{61c}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
            | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fff9}'..='\u{fffb}'
            | '\u{e0000}'..='\u{e007f}')
}

fn clean_name(name: &str) -> String {
    let shown: String = name.chars().filter(|letter| !is_hidden(*letter)).collect();
    let words = shown.split_whitespace().collect::<Vec<_>>().join(" ");
    let short: String = words.chars().take(NAME_CHARS).collect();
    short.trim_end().to_owned()
}

/// At most so many answers in any one second.
struct Pace {
    since: Instant,
    given: u32,
}

impl Pace {
    fn new() -> Self {
        Self {
            since: Instant::now(),
            given: 0,
        }
    }

    fn allows(&mut self) -> bool {
        if self.since.elapsed() >= Duration::from_secs(1) {
            *self = Self::new();
        }
        self.given += 1;
        self.given <= ANSWERS_PER_SECOND
    }
}

/// Answers whoever looks for hosts, until it is dropped or stopped.
pub(crate) struct Answering {
    task: JoinHandle<()>,
}

impl Answering {
    /// Listens beside the host's TCP port, on the same number. `None` when only
    /// this computer can connect, or when the port is taken: the host is still
    /// of use to those who know its address. A host with one address instead of
    /// 0.0.0.0 hears the questions on Windows only.
    pub async fn start(host: SocketAddr, name: &str) -> Option<Self> {
        if host.ip().to_canonical().is_loopback() {
            return None;
        }
        match UdpSocket::bind(host).await {
            Ok(socket) => Some(Self::on(socket, host.port(), name)),
            Err(error) => {
                tracing::warn!(%error, address = %host, "other devices cannot find this host by themselves");
                None
            }
        }
    }

    fn on(socket: UdpSocket, port: u16, name: &str) -> Self {
        let name = clean_name(name);
        Self {
            task: tokio::spawn(async move { answer_all(&socket, port, &name).await }),
        }
    }

    /// The port is free again afterwards.
    pub async fn stop(mut self) {
        self.task.abort();
        let _ = (&mut self.task).await;
    }
}

impl Drop for Answering {
    fn drop(&mut self) {
        self.task.abort();
    }
}

async fn answer_all(socket: &UdpSocket, port: u16, name: &str) {
    let mut pace = Pace::new();
    // One byte more, to tell a longer datagram from a whole question.
    let mut buffer = [0; QUESTION_BYTES + 1];
    loop {
        let Ok((length, sender)) = socket.recv_from(&mut buffer).await else {
            sleep(AFTER_ERROR).await;
            continue;
        };
        let Some(nonce) = nonce_of(&buffer[..length]) else {
            continue;
        };
        if !is_near(sender.ip()) || !pace.allows() {
            continue;
        }
        let answer = Answer {
            v: VERSION,
            nonce: written(nonce),
            name: name.to_owned(),
            port,
        };
        let Ok(bytes) = serde_json::to_vec(&answer) else {
            continue;
        };
        if bytes.len() <= length
            && let Err(error) = socket.send_to(&bytes, sender).await
        {
            tracing::debug!(%error, "an answer did not leave");
        }
    }
}

/// Where the host that sent this can be reached, and its name.
fn read_answer(datagram: &[u8], sender: SocketAddr, nonce: Nonce) -> Option<(SocketAddr, String)> {
    if datagram.len() > QUESTION_BYTES || !is_near(sender.ip()) {
        return None;
    }
    let answer: Answer = serde_json::from_slice(datagram).ok()?;
    let is_ours = answer.v == VERSION && answer.nonce == written(nonce) && answer.port != 0;
    is_ours.then(|| {
        let address = SocketAddr::new(sender.ip().to_canonical(), answer.port);
        (address, clean_name(&answer.name))
    })
}

/// Asks a few times, because datagrams get lost, and gathers who answers.
async fn ask(
    socket: &UdpSocket,
    targets: &BTreeSet<SocketAddr>,
    nonce: Nonce,
) -> BTreeMap<SocketAddr, String> {
    let question = question(nonce);
    let mut found = BTreeMap::new();
    let mut rounds = interval(BETWEEN_ROUNDS);
    let mut left = ROUNDS;
    let mut buffer = [0; QUESTION_BYTES + 1];
    let over = sleep(LISTENING);
    tokio::pin!(over);
    loop {
        tokio::select! {
            () = &mut over => return found,
            _ = rounds.tick(), if left > 0 => {
                left -= 1;
                for target in targets {
                    // Some networks refuse one kind of address and take another.
                    if let Err(error) = socket.send_to(&question, target).await {
                        tracing::debug!(%error, %target, "a question did not leave");
                    }
                }
            }
            heard = socket.recv_from(&mut buffer) => match heard {
                Ok((length, sender)) => {
                    if let Some((address, name)) = read_answer(&buffer[..length], sender, nonce)
                        && (found.len() < MAX_HOSTS || found.contains_key(&address))
                    {
                        found.insert(address, name);
                    }
                }
                Err(_) => sleep(AFTER_ERROR).await,
            }
        }
    }
}

/// The addresses of this computer that the system tells without asking for
/// each interface. Windows knows all of them by the computer's own name.
async fn own_addresses() -> Vec<Ipv4Addr> {
    let name = gethostname::gethostname().to_string_lossy().into_owned();
    let by_name = timeout(LOOKUP, tokio::net::lookup_host((name, 0))).await;
    let by_name = by_name.into_iter().flatten().flatten();
    network_address()
        .into_iter()
        .chain(by_name.map(|address| address.ip()))
        .filter_map(|address| match address {
            IpAddr::V4(v4) if is_near(address) && !v4.is_loopback() => Some(v4),
            _ => None,
        })
        .collect()
}

/// Everybody on the network, and everybody around each of these addresses:
/// the first alone would leave through one interface only.
fn targets(own: &[Ipv4Addr]) -> BTreeSet<SocketAddr> {
    let around = own.iter().map(|address| {
        let [a, b, c, _] = address.octets();
        Ipv4Addr::new(a, b, c, 255)
    });
    let mut targets = BTreeSet::new();
    for address in std::iter::once(Ipv4Addr::BROADCAST).chain(around) {
        // The system may tell the same address several times.
        if targets.len() < MAX_TARGETS {
            targets.insert(SocketAddr::from((address, PORT)));
        }
    }
    targets
}

/// Only an address of this computer can be listened on.
fn is_own(address: IpAddr) -> bool {
    std::net::UdpSocket::bind((address, 0)).is_ok()
}

fn listed(found: BTreeMap<SocketAddr, String>) -> Vec<FoundHost> {
    let mut hosts: Vec<_> = found
        .into_iter()
        .map(|(address, name)| FoundHost {
            name: if name.is_empty() {
                address.ip().to_string()
            } else {
                name
            },
            address: address.to_string(),
        })
        .collect();
    // Stable, so hosts of one name stay in the order of their addresses.
    hosts.sort_by_key(|host| host.name.to_lowercase());
    hosts
}

/// Looks for hosts on other computers of this network. Takes a second and a half.
pub async fn find_hosts() -> io::Result<Vec<FoundHost>> {
    let targets = targets(&own_addresses().await);
    let socket = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    socket.set_broadcast(true)?;
    let mut nonce = Nonce::default();
    getrandom::fill(&mut nonce).map_err(io::Error::other)?;
    let mut found = ask(&socket, &targets, nonce).await;
    found.retain(|address, _| !is_own(address.ip()));
    Ok(listed(found))
}

#[cfg(test)]
mod tests {
    use super::*;

    const NONCE: Nonce = [1, 2, 3, 4, 5, 6, 7, 8];

    async fn local() -> UdpSocket {
        UdpSocket::bind("127.0.0.1:0").await.unwrap()
    }

    async fn answering(name: &str) -> (Answering, SocketAddr) {
        let socket = local().await;
        let address = socket.local_addr().unwrap();
        (Answering::on(socket, 4321, name), address)
    }

    async fn reply(socket: &UdpSocket) -> Option<Vec<u8>> {
        let mut buffer = [0; 2_048];
        let received = timeout(Duration::from_millis(200), socket.recv_from(&mut buffer)).await;
        let (length, _) = received.ok()?.unwrap();
        Some(buffer[..length].to_vec())
    }

    #[tokio::test]
    async fn a_host_is_found_once_by_whoever_asks() {
        let (host, address) = answering("書房\u{202e}").await;
        let found = ask(&local().await, &BTreeSet::from([address]), NONCE).await;
        let expected = FoundHost {
            name: "書房".into(),
            address: "127.0.0.1:4321".into(),
        };
        assert_eq!(listed(found), [expected]);
        host.stop().await;
    }

    #[tokio::test]
    async fn only_a_whole_question_is_answered_and_never_with_more() {
        let (host, address) = answering(&"\"字".repeat(200)).await;
        let asker = local().await;
        let whole = question(NONCE);
        let mut other = whole;
        other[0] = b'L';
        let mut long = whole.to_vec();
        long.push(0);
        for wrong in [&other[..], &whole[..40], &long, b""] {
            asker.send_to(wrong, address).await.unwrap();
            assert_eq!(reply(&asker).await, None);
        }
        asker.send_to(&whole, address).await.unwrap();
        let answer = reply(&asker).await.unwrap();
        assert!(answer.len() <= whole.len(), "{}", answer.len());
        host.stop().await;
    }

    #[tokio::test]
    async fn a_flood_is_answered_only_so_often() {
        let (host, address) = answering("a").await;
        let asker = local().await;
        for _ in 0..ANSWERS_PER_SECOND + 20 {
            asker.send_to(&question(NONCE), address).await.unwrap();
        }
        let mut answers = 0;
        while reply(&asker).await.is_some() {
            answers += 1;
        }
        assert!((1..=ANSWERS_PER_SECOND).contains(&answers), "{answers}");
        host.stop().await;
    }

    #[tokio::test]
    async fn a_stopped_host_is_silent_and_gives_the_port_back() {
        let (host, address) = answering("a").await;
        host.stop().await;
        let again = UdpSocket::bind(address).await;
        assert!(again.is_ok());
    }

    #[tokio::test]
    async fn a_host_for_this_computer_alone_does_not_listen() {
        for address in ["127.0.0.1:0", "[::1]:0"] {
            assert!(
                Answering::start(address.parse().unwrap(), "a")
                    .await
                    .is_none()
            );
        }
    }

    #[test]
    fn only_senders_nearby_count() {
        for near in [
            "127.0.0.1",
            "10.1.2.3",
            "172.16.0.1",
            "192.168.1.5",
            "169.254.3.4",
            "::1",
            "fd00::1",
            "fe80::1",
            "::ffff:192.168.1.5",
        ] {
            assert!(is_near(near.parse().unwrap()), "{near}");
        }
        for far in [
            "8.8.8.8",
            "172.32.0.1",
            "100.64.0.1",
            "255.255.255.255",
            "0.0.0.0",
            "2001:db8::1",
            "::ffff:8.8.8.8",
        ] {
            assert!(!is_near(far.parse().unwrap()), "{far}");
        }
    }

    #[test]
    fn an_answer_counts_only_for_its_own_question() {
        let sender: SocketAddr = "192.168.1.5:25654".parse().unwrap();
        let answer = |v, nonce: &str, port| {
            let nonce = nonce.to_owned();
            let name = "\u{200b}書房\n".to_owned();
            let answer = Answer {
                v,
                nonce,
                name,
                port,
            };
            serde_json::to_vec(&answer).unwrap()
        };
        let right = answer(VERSION, "0102030405060708", 9);
        assert_eq!(
            read_answer(&right, sender, NONCE),
            Some(("192.168.1.5:9".parse().unwrap(), "書房".into()))
        );
        let public = "8.8.8.8:25654".parse().unwrap();
        assert_eq!(read_answer(&right, public, NONCE), None);
        let mut long = right;
        long.resize(QUESTION_BYTES + 1, b' ');
        for wrong in [
            answer(VERSION, "0102030405060709", 9),
            answer(VERSION, "0102030405060708", 0),
            answer(VERSION + 1, "0102030405060708", 9),
            long,
            b"{}".to_vec(),
        ] {
            assert_eq!(read_answer(&wrong, sender, NONCE), None);
        }
    }

    #[test]
    fn a_name_is_plain_and_short() {
        assert_eq!(clean_name(" 書房\r\n的\t電腦 "), "書房的電腦");
        assert_eq!(clean_name("a\u{202e}b\u{2066}c\u{feff}\u{e0041}"), "abc");
        assert_eq!(clean_name("Living  Room"), "Living Room");
        assert_eq!(clean_name("\u{200f}\u{7}"), "");
        assert_eq!(clean_name(&"字".repeat(500)).chars().count(), NAME_CHARS);
    }

    #[test]
    fn hosts_are_listed_by_name_and_one_without_by_its_address() {
        let found = BTreeMap::from([
            ("10.0.0.1:1".parse().unwrap(), "nas".into()),
            ("10.0.0.3:1".parse().unwrap(), "Den".into()),
            ("10.0.0.2:1".parse().unwrap(), "Den".into()),
            ("10.0.0.4:1".parse().unwrap(), String::new()),
        ]);
        let hosts = listed(found);
        let shown: Vec<_> = hosts
            .iter()
            .map(|host| (host.name.as_str(), host.address.as_str()))
            .collect();
        assert_eq!(
            shown,
            [
                ("10.0.0.4", "10.0.0.4:1"),
                ("Den", "10.0.0.2:1"),
                ("Den", "10.0.0.3:1"),
                ("nas", "10.0.0.1:1"),
            ]
        );
    }

    #[test]
    fn every_network_of_this_computer_is_asked_once() {
        let own = ["192.168.1.5", "192.168.1.9", "10.0.3.4"].map(|own| own.parse().unwrap());
        let asked = targets(&own).into_iter().map(|target| target.to_string());
        assert_eq!(
            asked.collect::<Vec<_>>(),
            [
                "10.0.3.255:25654",
                "192.168.1.255:25654",
                "255.255.255.255:25654"
            ]
        );
    }

    #[test]
    fn only_so_many_networks_are_asked_and_repeats_do_not_count() {
        let same = std::iter::repeat_n(Ipv4Addr::new(10, 0, 0, 1), 20);
        let own: Vec<_> = same
            .chain((1..=20).map(|network| Ipv4Addr::new(10, 0, network, 1)))
            .collect();
        assert_eq!(targets(&own).len(), MAX_TARGETS);
    }

    #[test]
    fn an_address_is_told_from_one_of_another_computer() {
        assert!(is_own("127.0.0.1".parse().unwrap()));
        assert!(!is_own("192.0.2.1".parse().unwrap()));
    }
}
