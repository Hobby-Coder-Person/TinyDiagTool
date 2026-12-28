//! Connections, adapters, DNS cache and the usual network test tools.

use crate::sys::{from_pwstr, wide, win_error};
use serde::Serialize;
use std::collections::HashMap;
use std::ffi::c_void;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};
use windows::Win32::NetworkManagement::IpHelper::*;
use windows::Win32::NetworkManagement::Ndis::IfOperStatusUp;
use windows::Win32::Networking::WinSock::*;
use windows::core::PCWSTR;

#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Connection {
    pub protocol: &'static str,
    pub local: String,
    pub local_port: u16,
    pub remote: String,
    pub remote_port: u16,
    pub state: &'static str,
    pub pid: u32,
    pub process: String,
}

impl Connection {
    pub fn is_public(&self) -> bool {
        self.remote.parse::<IpAddr>().is_ok_and(is_public)
    }
}

pub fn is_public(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            !(v.is_private()
                || v.is_loopback()
                || v.is_link_local()
                || v.is_unspecified()
                || v.is_broadcast()
                || v.is_multicast()
                || (o[0] == 100 && (64..128).contains(&o[1])))
        }
        IpAddr::V6(v) => match v.to_ipv4_mapped() {
            Some(m) => is_public(IpAddr::V4(m)),
            None => {
                let s = v.segments()[0];
                !(v.is_loopback() || v.is_unspecified() || v.is_multicast() || s & 0xFE00 == 0xFC00 || s & 0xFFC0 == 0xFE80)
            }
        },
    }
}

fn tcp_state(s: u32) -> &'static str {
    match s {
        1 => "Closed",
        2 => "Listening",
        3 => "SYN sent",
        4 => "SYN received",
        5 => "Established",
        6 => "FIN wait 1",
        7 => "FIN wait 2",
        8 => "Close wait",
        9 => "Closing",
        10 => "Last ACK",
        11 => "Time wait",
        12 => "Delete TCB",
        _ => "",
    }
}

fn table(f: impl Fn(*mut c_void, *mut u32) -> u32) -> Vec<u64> {
    let mut size = 64 * 1024u32;
    for _ in 0..8 {
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        size = (buf.len() * 8) as u32;
        match f(buf.as_mut_ptr() as *mut _, &mut size) {
            0 => return buf,
            122 => size += 8192, // table grew in between
            _ => break,
        }
    }
    vec![0]
}

unsafe fn rows<T: Copy>(buf: &[u64]) -> Vec<T> {
    // Every table is a DWORD count followed by DWORD-aligned rows.
    unsafe {
        let p = buf.as_ptr() as *const u32;
        let n = *p as usize;
        std::slice::from_raw_parts(p.add(1) as *const T, n).to_vec()
    }
}

fn port(p: u32) -> u16 {
    u16::from_be(p as u16)
}

pub fn connections() -> Vec<Connection> {
    let names: HashMap<u32, String> = super::process::list_basic().into_iter().map(|p| (p.pid, p.name)).collect();
    let mut out = Vec::new();
    let v4 = |a: u32| Ipv4Addr::from(a.to_ne_bytes()).to_string();
    let v6 = |a: [u8; 16]| Ipv6Addr::from(a).to_string();
    let mut add = |protocol, local, lp, remote, rp, state, pid| {
        out.push(Connection {
            protocol,
            local,
            local_port: port(lp),
            remote,
            remote_port: port(rp),
            state,
            pid,
            process: names.get(&pid).cloned().unwrap_or_default(),
        })
    };
    unsafe {
        let tcp = |af: ADDRESS_FAMILY| table(|b, n| GetExtendedTcpTable(Some(b), n, false, af.0 as u32, TCP_TABLE_OWNER_PID_ALL, 0));
        let udp = |af: ADDRESS_FAMILY| table(|b, n| GetExtendedUdpTable(Some(b), n, false, af.0 as u32, UDP_TABLE_OWNER_PID, 0));
        for r in rows::<MIB_TCPROW_OWNER_PID>(&tcp(AF_INET)) {
            let listen = r.dwState == 2;
            let (ra, rp) = if listen { (String::new(), 0) } else { (v4(r.dwRemoteAddr), r.dwRemotePort) };
            add("TCP", v4(r.dwLocalAddr), r.dwLocalPort, ra, rp, tcp_state(r.dwState), r.dwOwningPid);
        }
        for r in rows::<MIB_TCP6ROW_OWNER_PID>(&tcp(AF_INET6)) {
            let listen = r.dwState == 2;
            let (ra, rp) = if listen { (String::new(), 0) } else { (v6(r.ucRemoteAddr), r.dwRemotePort) };
            add("TCPv6", v6(r.ucLocalAddr), r.dwLocalPort, ra, rp, tcp_state(r.dwState), r.dwOwningPid);
        }
        for r in rows::<MIB_UDPROW_OWNER_PID>(&udp(AF_INET)) {
            add("UDP", v4(r.dwLocalAddr), r.dwLocalPort, String::new(), 0, "", r.dwOwningPid);
        }
        for r in rows::<MIB_UDP6ROW_OWNER_PID>(&udp(AF_INET6)) {
            add("UDPv6", v6(r.ucLocalAddr), r.dwLocalPort, String::new(), 0, "", r.dwOwningPid);
        }
    }
    out
}

/// Drops an established IPv4 connection. Windows has no equivalent for IPv6.
pub fn close_connection(c: &Connection) -> Result<(), String> {
    let (Ok(l), Ok(r)) = (c.local.parse::<Ipv4Addr>(), c.remote.parse::<Ipv4Addr>()) else {
        return Err("Windows can only close IPv4 connections.".into());
    };
    let row = MIB_TCPROW_LH {
        Anonymous: MIB_TCPROW_LH_0 { dwState: 12 },
        dwLocalAddr: u32::from_ne_bytes(l.octets()),
        dwLocalPort: c.local_port.to_be() as u32,
        dwRemoteAddr: u32::from_ne_bytes(r.octets()),
        dwRemotePort: c.remote_port.to_be() as u32,
    };
    match unsafe { SetTcpEntry(&row) } {
        0 => Ok(()),
        317 | 5 => Err("Administrator rights are needed to close a connection.".into()),
        e => Err(win_error(e)),
    }
}

// ---------------------------------------------------------------- adapters

#[derive(Clone, Debug, Default, Serialize)]
pub struct Adapter {
    pub name: String,
    pub description: String,
    pub index: u32,
    pub up: bool,
    pub kind: &'static str,
    pub mac: String,
    pub addresses: Vec<String>,
    pub gateways: Vec<String>,
    pub dns: Vec<String>,
    pub dhcp: bool,
    pub dhcp_server: String,
    pub link_bps: u64,
    pub mtu: u32,
}

unsafe fn sockaddr(a: &SOCKET_ADDRESS) -> Option<IpAddr> {
    unsafe {
        let p = a.lpSockaddr;
        if p.is_null() {
            return None;
        }
        match (*p).sa_family {
            AF_INET => Some(IpAddr::V4(Ipv4Addr::from((*(p as *const SOCKADDR_IN)).sin_addr.S_un.S_addr.to_ne_bytes()))),
            AF_INET6 => Some(IpAddr::V6(Ipv6Addr::from((*(p as *const SOCKADDR_IN6)).sin6_addr.u.Byte))),
            _ => None,
        }
    }
}

pub fn adapters() -> Vec<Adapter> {
    let mut out = Vec::new();
    unsafe {
        let mut size = 32 * 1024u32;
        let mut buf;
        loop {
            buf = vec![0u64; (size as usize).div_ceil(8)];
            let r = GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GAA_FLAG_INCLUDE_GATEWAYS | GAA_FLAG_SKIP_ANYCAST | GAA_FLAG_SKIP_MULTICAST,
                None,
                Some(buf.as_mut_ptr() as *mut _),
                &mut size,
            );
            match r {
                0 => break,
                111 => continue,
                _ => return out,
            }
        }
        let mut p = buf.as_ptr() as *const IP_ADAPTER_ADDRESSES_LH;
        while !p.is_null() {
            let a = &*p;
            p = a.Next;
            if a.IfType == 24 {
                continue; // loopback
            }
            let mut ad = Adapter {
                name: from_pwstr(a.FriendlyName),
                description: from_pwstr(a.Description),
                index: a.Anonymous1.Anonymous.IfIndex.max(a.Ipv6IfIndex),
                up: a.OperStatus == IfOperStatusUp,
                kind: match a.IfType {
                    6 => "Ethernet",
                    71 => "Wi-Fi",
                    131 => "Tunnel",
                    23 => "PPP",
                    243 | 244 => "Mobile broadband",
                    53 => "Virtual",
                    _ => "Other",
                },
                mac: a.PhysicalAddress[..a.PhysicalAddressLength.min(8) as usize].iter().map(|b| format!("{b:02X}")).collect::<Vec<_>>().join("-"),
                // All bits set means "unknown", as disconnected adapters report.
                link_bps: if a.TransmitLinkSpeed == u64::MAX { 0 } else { a.TransmitLinkSpeed },
                mtu: a.Mtu,
                dhcp: a.Anonymous2.Flags & 4 != 0,
                dhcp_server: sockaddr(&a.Dhcpv4Server).map(|i| i.to_string()).unwrap_or_default(),
                ..Default::default()
            };
            let mut u = a.FirstUnicastAddress;
            while !u.is_null() {
                if let Some(ip) = sockaddr(&(*u).Address) {
                    ad.addresses.push(format!("{ip}/{}", (*u).OnLinkPrefixLength));
                }
                u = (*u).Next;
            }
            let mut g = a.FirstGatewayAddress;
            while !g.is_null() {
                ad.gateways.extend(sockaddr(&(*g).Address).map(|i| i.to_string()));
                g = (*g).Next;
            }
            let mut d = a.FirstDnsServerAddress;
            while !d.is_null() {
                ad.dns.extend(sockaddr(&(*d).Address).map(|i| i.to_string()));
                d = (*d).Next;
            }
            out.push(ad);
        }
    }
    out.sort_by_key(|a| (!a.up, a.gateways.is_empty()));
    out
}

/// Total bytes received and sent per interface index, and drops/errors.
#[derive(Clone, Copy, Default, Debug, Serialize)]
pub struct Counters {
    pub rx: u64,
    pub tx: u64,
    pub errors: u64,
    pub discards: u64,
}

pub fn counters() -> HashMap<u32, Counters> {
    let mut out = HashMap::new();
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).0 != 0 || t.is_null() {
            return out;
        }
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        for r in rows {
            // Filter drivers repeat the numbers of the adapter below them.
            if r.InterfaceAndOperStatusFlags._bitfield & 2 == 0 {
                out.insert(
                    r.InterfaceIndex,
                    Counters { rx: r.InOctets, tx: r.OutOctets, errors: r.InErrors + r.OutErrors, discards: r.InDiscards + r.OutDiscards },
                );
            }
        }
        FreeMibTable(t as *const _);
    }
    out
}

// ---------------------------------------------------------------- DNS

#[derive(Clone, Debug, Serialize)]
pub struct DnsRecord {
    pub name: String,
    pub kind: String,
    pub data: String,
    pub ttl: u32,
}

#[repr(C)]
struct DnsCacheEntry {
    next: *mut DnsCacheEntry,
    name: *const u16,
    kind: u16,
    length: u16,
    flags: u32,
}

#[link(name = "dnsapi", kind = "raw-dylib")]
unsafe extern "system" {
    fn DnsGetCacheDataTable(entry: *mut *mut DnsCacheEntry) -> i32;
    fn DnsFlushResolverCache() -> i32;
    fn DnsFree(p: *const c_void, kind: i32);
}

pub fn flush_dns() -> Result<(), String> {
    if unsafe { DnsFlushResolverCache() } != 0 { Ok(()) } else { Err("The resolver cache could not be cleared.".into()) }
}

fn dns_type(t: u16) -> String {
    match t {
        1 => "A".into(),
        2 => "NS".into(),
        5 => "CNAME".into(),
        6 => "SOA".into(),
        12 => "PTR".into(),
        15 => "MX".into(),
        16 => "TXT".into(),
        28 => "AAAA".into(),
        33 => "SRV".into(),
        65 => "HTTPS".into(),
        n => format!("TYPE{n}"),
    }
}

pub const DNS_TYPES: [(&str, u16); 8] = [("A", 1), ("AAAA", 28), ("CNAME", 5), ("MX", 15), ("TXT", 16), ("NS", 2), ("SRV", 33), ("PTR", 12)];

pub fn dns_cache() -> Vec<DnsRecord> {
    use windows::Win32::NetworkManagement::Dns::DNS_QUERY_NO_WIRE_QUERY;
    let mut out = Vec::new();
    unsafe {
        let mut e: *mut DnsCacheEntry = std::ptr::null_mut();
        if DnsGetCacheDataTable(&mut e) == 0 {
            return out;
        }
        while !e.is_null() {
            let c = &*e;
            let name = from_pwstr(windows::core::PWSTR(c.name as *mut u16));
            // Reads the cached answer only; nothing goes on the wire.
            let recs = dns_query(&name, c.kind, None, DNS_QUERY_NO_WIRE_QUERY.0).unwrap_or_default();
            if recs.is_empty() {
                out.push(DnsRecord { name, kind: dns_type(c.kind), data: String::new(), ttl: 0 });
            } else {
                out.extend(recs);
            }
            let next = c.next;
            DnsFree(c.name as *const _, 0);
            DnsFree(e as *const _, 0);
            e = next;
        }
    }
    let mut seen = std::collections::HashSet::new();
    out.retain(|r| seen.insert((r.name.clone(), r.kind.clone(), r.data.clone())));
    out
}

fn dns_query(name: &str, kind: u16, server: Option<Ipv4Addr>, flags: u32) -> Result<Vec<DnsRecord>, String> {
    use windows::Win32::NetworkManagement::Dns::*;
    let n = wide(name);
    let mut out = Vec::new();
    unsafe {
        let mut res: *mut DNS_RECORDA = std::ptr::null_mut();
        let servers = server.map(|s| IP4_ARRAY { AddrCount: 1, AddrArray: [u32::from_ne_bytes(s.octets())] });
        let extra = servers.as_ref().map(|s| s as *const _ as *mut c_void);
        let mut st = DnsQuery_W(PCWSTR(n.as_ptr()), DNS_TYPE(kind), DNS_QUERY_OPTIONS(flags), extra, &mut res, None);
        if st.0 == 9502 {
            // Simple DNS proxies (routers, Hyper-V) now and then send one damaged answer.
            st = DnsQuery_W(PCWSTR(n.as_ptr()), DNS_TYPE(kind), DNS_QUERY_OPTIONS(flags), extra, &mut res, None);
        }
        if st.0 != 0 {
            return Err(match st.0 {
                9003 => "The name does not exist.".into(),
                9501 => "The name has no records of this type.".into(),
                1460 => "The DNS server did not answer.".into(),
                9502 | 234 => "The DNS server sent a damaged or cut-off answer. Try another DNS server.".into(),
                e => win_error(e),
            });
        }
        let mut p = res as *const DNS_RECORDW;
        while !p.is_null() {
            let r = &*p;
            let d = &r.Data;
            let data = match r.wType {
                1 => Ipv4Addr::from(d.A.IpAddress.to_ne_bytes()).to_string(),
                28 => Ipv6Addr::from(d.AAAA.Ip6Address.IP6Byte).to_string(),
                2 | 5 | 12 => from_pwstr(d.CNAME.pNameHost),
                15 => format!("{} {}", d.MX.wPreference, from_pwstr(d.MX.pNameExchange)),
                16 => {
                    let list = std::slice::from_raw_parts(d.TXT.pStringArray.as_ptr(), d.TXT.dwStringCount as usize);
                    list.iter().map(|s| from_pwstr(*s)).collect::<Vec<_>>().join("")
                }
                33 => format!("{} {} {}:{}", d.SRV.wPriority, d.SRV.wWeight, from_pwstr(d.SRV.pNameTarget), d.SRV.wPort),
                6 => from_pwstr(d.SOA.pNamePrimaryServer),
                _ => format!("{} bytes", r.wDataLength),
            };
            out.push(DnsRecord { name: from_pwstr(r.pName), kind: dns_type(r.wType), data, ttl: r.dwTtl });
            p = r.pNext;
        }
        self::DnsFree(res as *const _, 1);
    }
    Ok(out)
}

/// Looks a name up, optionally at a specific server. For PTR an address is accepted.
pub fn lookup(name: &str, kind: u16, server: &str) -> Result<Vec<DnsRecord>, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err("Enter a name.".into());
    }
    let server = match server.trim() {
        "" => None,
        s => Some(s.parse::<Ipv4Addr>().map_err(|_| "The DNS server must be an IPv4 address.")?),
    };
    let ptr = name.parse::<IpAddr>().ok().map(reverse_name);
    const BYPASS_CACHE: u32 = 0x8;
    match ptr {
        Some(p) => dns_query(&p, 12, server, BYPASS_CACHE),
        None => dns_query(name, kind, server, BYPASS_CACHE),
    }
}

pub fn reverse_name(ip: IpAddr) -> String {
    match ip {
        IpAddr::V4(v) => {
            let o = v.octets();
            format!("{}.{}.{}.{}.in-addr.arpa", o[3], o[2], o[1], o[0])
        }
        IpAddr::V6(v) => {
            let hex: String = v.octets().iter().map(|b| format!("{b:02x}")).collect();
            hex.chars().rev().map(|c| format!("{c}.")).collect::<String>() + "ip6.arpa"
        }
    }
}

// ---------------------------------------------------------------- ping, route, ports

pub fn resolve(host: &str) -> Result<IpAddr, String> {
    let host = host.trim();
    if host.is_empty() {
        return Err("Enter a host name or address.".into());
    }
    if let Ok(ip) = host.parse() {
        return Ok(ip);
    }
    let mut all = (host, 0u16).to_socket_addrs().map_err(|_| format!("{host} could not be resolved."))?.map(|a| a.ip()).collect::<Vec<_>>();
    all.sort_by_key(|a| a.is_ipv6());
    all.first().copied().ok_or_else(|| format!("{host} has no address."))
}

#[derive(Clone, Debug, PartialEq)]
pub enum Echo {
    Reply {
        from: IpAddr,
        ms: u32,
    },
    /// A router on the way answered.
    Hop {
        from: IpAddr,
        ms: u32,
    },
    Timeout,
    Failed(String),
}

pub fn echo(ip: IpAddr, ttl: u8, timeout_ms: u32) -> Echo {
    let payload = *b"TinyDiagTool network check......";
    let opt = IP_OPTION_INFORMATION { Ttl: ttl, ..Default::default() };
    let mut reply = [0u64; 64];
    let fail = |e: windows::core::Error| Echo::Failed(crate::sys::err_text(&e));
    unsafe {
        match ip {
            IpAddr::V4(v4) => {
                let h = match IcmpCreateFile() {
                    Ok(h) => h,
                    Err(e) => return fail(e),
                };
                let n = IcmpSendEcho(
                    h,
                    u32::from_ne_bytes(v4.octets()),
                    payload.as_ptr() as *const _,
                    payload.len() as u16,
                    Some(&opt),
                    reply.as_mut_ptr() as *mut _,
                    size_of_val(&reply) as u32,
                    timeout_ms,
                );
                let _ = IcmpCloseHandle(h);
                if n == 0 {
                    return Echo::Timeout;
                }
                let r = &*(reply.as_ptr() as *const ICMP_ECHO_REPLY);
                classify(r.Status, IpAddr::V4(Ipv4Addr::from(r.Address.to_ne_bytes())), r.RoundTripTime)
            }
            IpAddr::V6(v6) => {
                let h = match Icmp6CreateFile() {
                    Ok(h) => h,
                    Err(e) => return fail(e),
                };
                let src = SOCKADDR_IN6 { sin6_family: AF_INET6, ..Default::default() };
                let mut dst = SOCKADDR_IN6 { sin6_family: AF_INET6, ..Default::default() };
                dst.sin6_addr.u.Byte = v6.octets();
                let n = Icmp6SendEcho2(
                    h,
                    None,
                    None,
                    None,
                    &src,
                    &dst,
                    payload.as_ptr() as *const _,
                    payload.len() as u16,
                    Some(&opt),
                    reply.as_mut_ptr() as *mut _,
                    size_of_val(&reply) as u32,
                    timeout_ms,
                );
                let _ = IcmpCloseHandle(h);
                if n == 0 {
                    return Echo::Timeout;
                }
                // ICMPV6_ECHO_REPLY is packed: address at 6, status at 28, time at 32.
                let b = reply.as_ptr() as *const u8;
                let mut a = [0u8; 16];
                std::ptr::copy_nonoverlapping(b.add(6), a.as_mut_ptr(), 16);
                let word = |o: usize| (b.add(o) as *const u32).read_unaligned();
                classify(word(28), IpAddr::V6(Ipv6Addr::from(a)), word(32))
            }
        }
    }
}

fn classify(status: u32, from: IpAddr, ms: u32) -> Echo {
    match status {
        0 => Echo::Reply { from, ms },
        11013 | 11014 => Echo::Hop { from, ms },
        11010 => Echo::Timeout,
        11002..=11005 => Echo::Failed(format!("Destination unreachable (from {from})")),
        s => Echo::Failed(format!("ICMP status {s}")),
    }
}

/// Text output of a running network tool, polled by the UI.
#[derive(Clone, Default)]
pub struct Tool {
    pub lines: Arc<Mutex<Vec<String>>>,
    pub stop: Arc<AtomicBool>,
    pub running: Arc<AtomicBool>,
}

impl Tool {
    pub fn run(f: impl FnOnce(&Tool) -> Result<(), String> + Send + 'static) -> Tool {
        let t = Tool::default();
        t.running.store(true, Ordering::Release);
        let u = t.clone();
        std::thread::spawn(move || {
            if let Err(e) = f(&u) {
                u.say(e);
            }
            u.running.store(false, Ordering::Release);
            crate::sys::task::wake();
        });
        t
    }

    pub fn say(&self, s: impl Into<String>) {
        self.lines.lock().unwrap().push(s.into());
        crate::sys::task::wake();
    }

    pub fn stopped(&self) -> bool {
        self.stop.load(Ordering::Relaxed)
    }

    pub fn is_running(&self) -> bool {
        self.running.load(Ordering::Acquire)
    }
}

/// `count` 0 pings until stopped.
pub fn ping(host: &str, count: u32, t: &Tool) -> Result<(), String> {
    let ip = resolve(host)?;
    t.say(format!("Pinging {host} [{ip}] with 32 bytes"));
    let (mut sent, mut got, mut min, mut max, mut sum) = (0u32, 0u32, u32::MAX, 0u32, 0u64);
    while !t.stopped() && (count == 0 || sent < count) {
        let begin = Instant::now();
        sent += 1;
        match echo(ip, 128, 2000) {
            Echo::Reply { from, ms } => {
                got += 1;
                min = min.min(ms);
                max = max.max(ms);
                sum += ms as u64;
                t.say(format!("Reply from {from}: {}", if ms == 0 { "<1 ms".into() } else { format!("{ms} ms") }));
            }
            Echo::Hop { from, .. } => t.say(format!("{from}: TTL expired in transit")),
            Echo::Timeout => t.say("Request timed out"),
            Echo::Failed(e) => t.say(e),
        }
        while begin.elapsed() < Duration::from_secs(1) && !t.stopped() && (count == 0 || sent < count) {
            std::thread::sleep(Duration::from_millis(50));
        }
    }
    let loss = ((sent - got) * 100).checked_div(sent).unwrap_or(0);
    t.say(format!("Sent {sent}, received {got}, lost {} ({loss}%)", sent - got));
    if got > 0 {
        t.say(format!("Minimum {min} ms, maximum {max} ms, average {} ms", sum / got as u64));
    }
    Ok(())
}

pub fn traceroute(host: &str, t: &Tool) -> Result<(), String> {
    let ip = resolve(host)?;
    t.say(format!("Route to {host} [{ip}], up to 30 hops"));
    for ttl in 1..=30u8 {
        let mut times = Vec::new();
        let mut from = None;
        let mut done = false;
        for _ in 0..3 {
            if t.stopped() {
                return Ok(());
            }
            // Routers rarely fill in the round trip time, so measure it here.
            let begin = Instant::now();
            match echo(ip, ttl, 1500) {
                Echo::Reply { from: f, .. } => {
                    times.push(format!("{:>5} ms", begin.elapsed().as_millis()));
                    from = Some(f);
                    done = true;
                }
                Echo::Hop { from: f, .. } => {
                    times.push(format!("{:>5} ms", begin.elapsed().as_millis()));
                    from = Some(f);
                }
                Echo::Timeout => times.push("       *".into()),
                Echo::Failed(e) => return Err(e),
            }
        }
        let who = match from {
            Some(f) => {
                let name = dns_query(&reverse_name(f), 12, None, 0).ok().and_then(|r| r.into_iter().find(|r| r.kind == "PTR").map(|r| r.data));
                name.map(|n| format!("{n} [{f}]")).unwrap_or_else(|| f.to_string())
            }
            None => "no answer".into(),
        };
        t.say(format!("{ttl:>3}  {}  {who}", times.join(" ")));
        if done {
            t.say("Destination reached");
            return Ok(());
        }
    }
    Ok(())
}

/// `80,443,8000-8010` to a sorted list.
pub fn parse_ports(s: &str) -> Result<Vec<u16>, String> {
    let mut out = Vec::new();
    for part in s.split([',', ' ', ';']).map(str::trim).filter(|p| !p.is_empty()) {
        let bad = || format!("\"{part}\" is not a port or a range.");
        match part.split_once('-') {
            Some((a, b)) => {
                let (a, b): (u16, u16) = (a.trim().parse().map_err(|_| bad())?, b.trim().parse().map_err(|_| bad())?);
                if a > b {
                    return Err(bad());
                }
                out.extend(a..=b);
            }
            None => out.push(part.parse().map_err(|_| bad())?),
        }
    }
    out.retain(|p| *p != 0);
    out.sort_unstable();
    out.dedup();
    if out.is_empty() { Err("Enter at least one port.".into()) } else { Ok(out) }
}

pub fn port_name(p: u16) -> &'static str {
    match p {
        21 => "FTP",
        22 => "SSH",
        23 => "Telnet",
        25 => "SMTP",
        53 => "DNS",
        67 | 68 => "DHCP",
        80 => "HTTP",
        88 => "Kerberos",
        110 => "POP3",
        123 => "NTP",
        135 => "RPC",
        137..=139 => "NetBIOS",
        143 => "IMAP",
        161 | 162 => "SNMP",
        389 => "LDAP",
        443 => "HTTPS",
        445 => "SMB",
        465 | 587 => "SMTP (submission)",
        500 | 4500 => "IPsec",
        514 => "Syslog",
        636 => "LDAPS",
        993 => "IMAPS",
        995 => "POP3S",
        1433 => "SQL Server",
        1521 => "Oracle",
        1900 => "SSDP",
        3268 | 3269 => "Global catalog",
        3306 => "MySQL",
        3389 => "RDP",
        5353 => "mDNS",
        5355 => "LLMNR",
        5432 => "PostgreSQL",
        5985 | 5986 => "WinRM",
        8080 | 8443 => "HTTP (alternate)",
        9100 => "Printer (raw)",
        _ => "",
    }
}

/// Tests TCP ports of one host, 64 at a time.
pub fn test_ports(host: &str, ports: &[u16], t: &Tool) -> Result<(), String> {
    let ip = resolve(host)?;
    t.say(format!("Testing {} on {host} [{ip}]", crate::fmt::count(ports.len(), "TCP port")));
    // Long scans list only what is open.
    let all = ports.len() <= 16;
    // Windows tries a refused connection again for 2 seconds before it reports it,
    // so a shorter limit would show closed ports as filtered.
    let limit = Duration::from_millis(if all { 3000 } else { 1500 });
    let next = AtomicUsize::new(0);
    let open = AtomicUsize::new(0);
    let lines = std::sync::Mutex::new(std::collections::BTreeMap::new());
    std::thread::scope(|s| {
        for _ in 0..ports.len().min(64) {
            s.spawn(|| {
                while !t.stopped() {
                    let Some(&p) = ports.get(next.fetch_add(1, Ordering::Relaxed)) else { break };
                    let begin = Instant::now();
                    let label = match port_name(p) {
                        "" => p.to_string(),
                        n => format!("{p} ({n})"),
                    };
                    let result = match TcpStream::connect_timeout(&SocketAddr::new(ip, p), limit) {
                        Ok(_) => {
                            open.fetch_add(1, Ordering::Relaxed);
                            format!("open, {} ms", begin.elapsed().as_millis())
                        }
                        Err(_) if !all => continue,
                        Err(e) => match e.kind() {
                            std::io::ErrorKind::TimedOut => "no answer (filtered)".into(),
                            std::io::ErrorKind::ConnectionRefused => "closed".into(),
                            _ => e.to_string(),
                        },
                    };
                    if all {
                        lines.lock().unwrap().insert(p, format!("{label}: {result}"));
                    } else {
                        t.say(format!("{label}: {result}"));
                    }
                }
            });
        }
    });
    for l in lines.into_inner().unwrap().into_values() {
        t.say(l);
    }
    t.say(format!("{} of {} open", open.into_inner(), ports.len()));
    Ok(())
}
// ---------------------------------------------------------------- Wi-Fi

#[derive(Clone, Debug, Serialize)]
pub struct Wifi {
    pub ssid: String,
    pub signal: u32,
    pub rx_mbps: u32,
    pub tx_mbps: u32,
    pub auth: &'static str,
}

pub fn wifi() -> Option<Wifi> {
    use windows::Win32::NetworkManagement::WiFi::*;
    unsafe {
        let (mut h, mut v) = (Default::default(), 0);
        if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
            return None;
        }
        let mut result = None;
        let mut list = std::ptr::null_mut();
        if WlanEnumInterfaces(h, None, &mut list) == 0 {
            let l = &*list;
            for i in std::slice::from_raw_parts(l.InterfaceInfo.as_ptr(), l.dwNumberOfItems as usize) {
                let (mut size, mut data) = (0, std::ptr::null_mut());
                if WlanQueryInterface(h, &i.InterfaceGuid, wlan_intf_opcode_current_connection, None, &mut size, &mut data, None) == 0 {
                    let a = &(*(data as *const WLAN_CONNECTION_ATTRIBUTES)).wlanAssociationAttributes;
                    let auth = (*(data as *const WLAN_CONNECTION_ATTRIBUTES)).wlanSecurityAttributes.dot11AuthAlgorithm;
                    let n = (a.dot11Ssid.uSSIDLength as usize).min(32);
                    result = Some(Wifi {
                        ssid: String::from_utf8_lossy(&a.dot11Ssid.ucSSID[..n]).into_owned(),
                        signal: a.wlanSignalQuality,
                        rx_mbps: a.ulRxRate / 1000,
                        tx_mbps: a.ulTxRate / 1000,
                        auth: match auth.0 {
                            1 => "Open",
                            2 => "WEP",
                            3 | 4 => "WPA",
                            6 => "WPA2 Enterprise",
                            7 => "WPA2",
                            8 | 11 => "WPA3 Enterprise",
                            9 => "WPA3",
                            10 => "Enhanced Open",
                            _ => "Other",
                        },
                    });
                    WlanFreeMemory(data);
                }
            }
            WlanFreeMemory(list as *const _);
        }
        WlanCloseHandle(h, None);
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn port_lists() {
        assert_eq!(parse_ports("443, 80 8000-8002,80").unwrap(), [80, 443, 8000, 8001, 8002]);
        assert!(parse_ports("").is_err() && parse_ports("9-1").is_err() && parse_ports("70000").is_err());
        assert_eq!(parse_ports("1-65535").unwrap().len(), 65535);
    }

    #[test]
    fn public_addresses() {
        let p = |s: &str| is_public(s.parse().unwrap());
        assert!(p("8.8.8.8") && p("2606:4700::1111") && p("::ffff:8.8.8.8"));
        assert!(!p("10.1.2.3") && !p("172.20.0.1") && !p("100.64.1.1") && !p("fe80::1") && !p("fd00::1") && !p("::ffff:10.0.0.1"));
    }

    #[test]
    fn reverse_names() {
        assert_eq!(reverse_name("8.8.4.4".parse().unwrap()), "4.4.8.8.in-addr.arpa");
        assert!(reverse_name("2001:db8::1".parse().unwrap()).starts_with("1.0.0.0") && reverse_name("::1".parse().unwrap()).ends_with(".ip6.arpa"));
    }

    #[test]
    fn sees_and_closes_own_connection() {
        let me = std::process::id();
        for (addr, proto) in [("127.0.0.1:0", "TCP"), ("[::1]:0", "TCPv6")] {
            let l = std::net::TcpListener::bind(addr).unwrap();
            let port = l.local_addr().unwrap().port();
            let c = TcpStream::connect(l.local_addr().unwrap()).unwrap();
            let all = connections();
            assert!(all.iter().any(|c| c.protocol == proto && c.local_port == port && c.state == "Listening" && c.pid == me));
            let mine = c.local_addr().unwrap().port();
            let found = all.iter().find(|x| x.protocol == proto && x.local_port == mine && x.remote_port == port).unwrap();
            assert_eq!(found.state, "Established");
        }
    }

    #[test]
    fn echo_loopback() {
        for a in ["127.0.0.1", "::1"] {
            let ip: IpAddr = a.parse().unwrap();
            assert!(matches!(echo(ip, 64, 1000), Echo::Reply { from, .. } if from == ip), "{:?}", echo(ip, 64, 1000));
        }
    }

    #[test]
    fn adapters_and_counters() {
        let a = adapters();
        let up = a.iter().find(|a| a.up).expect("an active adapter");
        assert!(!up.name.is_empty() && !up.addresses.is_empty() && up.mac.len() == 17);
        assert!(counters().get(&up.index).unwrap().rx > 0);
    }
}
