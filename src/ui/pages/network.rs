use super::services::hash;
use super::*;
use crate::collect::network::{self, Adapter, Connection, DnsRecord, Tool, Wifi};
use crate::repair;
use std::sync::atomic::Ordering;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
enum View {
    Connections,
    Adapters,
    Tools,
    Lookup,
    Cache,
}

#[derive(Clone, Copy, PartialEq)]
enum Show {
    All,
    Listening,
    Internet,
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    Ping,
    Trace,
    Ports,
}

pub struct Network {
    view: View,
    show: Show,
    filter: String,
    conns: Loader<Vec<Connection>>,
    st: TableState,
    adapters: Loader<(Vec<Adapter>, Option<Wifi>)>,
    cache: Loader<Vec<DnsRecord>>,
    cache_st: TableState,
    kind: Kind,
    host: String,
    ports: String,
    tool: Option<Tool>,
    name: String,
    server: String,
    record: u16,
    answer: Loader<Result<Vec<DnsRecord>, String>>,
    answer_st: TableState,
    isolated: Loader<bool>,
    job_was_running: bool,
}

impl Default for Network {
    fn default() -> Self {
        Network {
            view: View::Connections,
            show: Show::All,
            filter: String::new(),
            conns: Default::default(),
            st: TableState::new(0, false),
            adapters: Default::default(),
            cache: Default::default(),
            cache_st: TableState::new(0, false),
            kind: Kind::Ping,
            host: String::new(),
            ports: "22, 80, 443, 445, 3389".into(),
            tool: None,
            name: String::new(),
            server: String::new(),
            record: network::DNS_TYPES[0].1,
            answer: Default::default(),
            answer_st: TableState::new(0, false),
            isolated: Default::default(),
            job_was_running: false,
        }
    }
}

fn address(ip: &str, port: u16) -> String {
    match (ip.is_empty(), ip.contains(':')) {
        (true, _) => String::new(),
        (_, true) => format!("[{ip}]:{port}"),
        _ => format!("{ip}:{port}"),
    }
}

pub fn connection_table(ui: &mut Ui, s: &Shared, rows: &[&Connection], st: &mut TableState, with_process: bool) {
    let p = pal(ui);
    const WITH: [Col; 7] = [
        col("Process", 190.0),
        num("PID", 56.0),
        col("Protocol", 66.0),
        col("Local address", 210.0),
        col("Remote address", 240.0),
        col("State", 110.0),
        rest("Service"),
    ];
    const WITHOUT: [Col; 5] =
        [col("Protocol", 66.0), col("Local address", 210.0), col("Remote address", 240.0), col("State", 110.0), rest("Service")];
    let skip = if with_process { 0 } else { 2 };
    let cols: &[Col] = if with_process { &WITH } else { &WITHOUT };
    let mut rows = rows.to_vec();
    rows.sort_by(|a, b| {
        st.order(match st.sort + skip {
            1 => a.pid.cmp(&b.pid),
            2 => a.protocol.cmp(b.protocol),
            3 => a.local_port.cmp(&b.local_port),
            4 => a.remote.cmp(&b.remote).then(a.remote_port.cmp(&b.remote_port)),
            5 => a.state.cmp(b.state),
            6 => service(a).cmp(service(b)),
            _ => cmp_text(&a.process, &b.process),
        })
        .then_with(|| (a.local_port, a.remote_port, &a.local).cmp(&(b.local_port, b.remote_port, &b.local)))
    });
    table(
        ui,
        "connections",
        cols,
        &rows,
        st,
        |c| hash(&format!("{}{}{}{}{}{}", c.protocol, c.local, c.local_port, c.remote, c.remote_port, c.pid)),
        |ui, c, i| match i + skip {
            0 => text(ui, &c.process),
            1 => text_in(ui, &c.pid.to_string(), p.muted),
            2 => text_in(ui, c.protocol, p.muted),
            3 => text(ui, &address(&c.local, c.local_port)),
            4 if c.is_public() => text_in(ui, &address(&c.remote, c.remote_port), p.accent),
            4 => text(ui, &address(&c.remote, c.remote_port)),
            5 => text_in(ui, c.state, p.muted),
            _ => text_in(ui, service(c), p.muted),
        },
        |ui, c| {
            if ui.button("Show process").clicked() {
                s.go(Goto { page: "processes", pid: Some(c.pid), ..Default::default() });
                ui.close();
            }
            copy_item(ui, "Copy local address", &address(&c.local, c.local_port));
            copy_item(ui, "Copy remote address", &c.remote);
            // Windows can only cut established IPv4 connections.
            let can = c.protocol == "TCP" && !c.remote.is_empty() && !c.remote.contains(':') && c.state != "Listening";
            if ui.add_enabled(can, egui::Button::new("Close connection")).clicked() {
                let c = Connection::clone(c);
                s.run("Connection closed", move || network::close_connection(&c));
                ui.close();
            }
        },
    );
}

fn service(c: &Connection) -> &'static str {
    match network::port_name(c.remote_port) {
        "" => network::port_name(c.local_port),
        n => n,
    }
}

fn dns_table(ui: &mut Ui, id: &str, l: &[DnsRecord], filter: &str, st: &mut TableState) {
    let p = pal(ui);
    let mut rows: Vec<_> = l.iter().filter(|r| matches(filter, &[&r.name, &r.kind, &r.data])).collect();
    if rows.is_empty() {
        return empty(ui, "No records.");
    }
    rows.sort_by(|a, b| {
        st.order(match st.sort {
            1 => a.kind.cmp(&b.kind),
            2 => a.ttl.cmp(&b.ttl),
            3 => cmp_text(&a.data, &b.data),
            _ => cmp_text(&a.name, &b.name),
        })
    });
    table(
        ui,
        id,
        &[col("Name", 330.0), col("Type", 60.0), num("Valid for", 90.0), rest("Data")],
        &rows,
        st,
        |r| hash(&format!("{}{}{}", r.name, r.kind, r.data)),
        |ui, r, c| match c {
            0 => text(ui, &r.name),
            1 => text_in(ui, &r.kind, p.muted),
            2 => text_in(ui, &fmt::duration(r.ttl as u64), p.muted),
            _ => text(ui, &r.data),
        },
        |ui, r| {
            copy_item(ui, "Copy name", &r.name);
            copy_item(ui, "Copy data", &r.data);
        },
    );
}

impl Network {
    fn isolation(&mut self, ui: &mut Ui, s: &Shared) {
        self.isolated.refresh_every(Duration::from_secs(30), repair::is_isolated);
        let running = s.job_running();
        if self.job_was_running && !running {
            self.isolated.start(repair::is_isolated);
        }
        self.job_was_running = running;
        let admin = crate::sys::token::is_elevated();
        if self.isolated.get().is_some_and(|x| *x) {
            ui.add_enabled_ui(admin && !running, |ui| {
                if primary(ui, "Reconnect this computer").clicked() {
                    s.start_job(repair::restore_network());
                }
            });
            ui.colored_label(pal(ui).bad, "Isolated from the network");
        } else if ui
            .add_enabled(admin && !running, egui::Button::new("Isolate computer"))
            .on_disabled_hover_text("Needs administrator rights")
            .on_hover_text("Emergency switch: turns off every network adapter until you reconnect")
            .clicked()
        {
            s.confirm(
                "Cut this computer off the network?",
                "All network adapters are turned off, also after a restart, until you choose Reconnect here. If you work on this computer remotely, you lose the connection and someone has to reconnect it on site.",
                "Isolate",
                |s| s.start_job(repair::isolate()),
            );
        }
    }

    fn adapters(&mut self, ui: &mut Ui, s: &Shared) {
        self.adapters.refresh_every(Duration::from_secs(10), || (network::adapters(), network::wifi()));
        let Some(d) = self.adapters.get() else { return spinner_text(ui, "Reading adapters") };
        let f = s.live.frame();
        let p = pal(ui);
        egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 10.0;
            if let Some(w) = &d.1 {
                card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.label(bold(format!("Wi-Fi: {}", w.ssid)));
                    facts(
                        ui,
                        "wifi",
                        &[
                            ("Signal", format!("{}%", w.signal)),
                            ("Speed", format!("{} Mbit/s in, {} Mbit/s out", w.rx_mbps, w.tx_mbps)),
                            ("Security", w.auth.to_owned()),
                        ],
                    );
                });
            }
            for a in &d.0 {
                card(ui, |ui| {
                    ui.set_min_width(ui.available_width());
                    ui.horizontal(|ui| {
                        ui.label(bold(&a.name));
                        ui.colored_label(if a.up { p.good } else { p.muted }, if a.up { "Connected" } else { "Not connected" });
                        if let Some(l) = f.net.get(&a.index).filter(|_| a.up) {
                            right(ui, |ui| muted(ui, format!("in {}/s, out {}/s", fmt::bytes(l.rx as u64), fmt::bytes(l.tx as u64))));
                        }
                    });
                    let errors = f.net.get(&a.index).map(|l| (l.errors, l.discards)).filter(|e| e.0 + e.1 > 0);
                    facts(
                        ui,
                        &format!("a{}", a.index),
                        &[
                            ("Adapter", format!("{}, {}", a.description, a.kind)),
                            ("Addresses", a.addresses.join(", ")),
                            ("Gateway", a.gateways.join(", ")),
                            ("DNS servers", a.dns.join(", ")),
                            (
                                "Address source",
                                if a.addresses.is_empty() {
                                    String::new()
                                } else if a.dhcp {
                                    format!("DHCP {}", a.dhcp_server)
                                } else {
                                    "Fixed".into()
                                },
                            ),
                            ("MAC address", a.mac.clone()),
                            ("Link", if a.up { format!("{}, MTU {}", fmt::bits(a.link_bps), a.mtu) } else { String::new() }),
                            ("Errors", errors.map(|e| format!("{} errors, {} discarded packets", e.0, e.1)).unwrap_or_default()),
                        ],
                    );
                });
            }
        });
    }

    fn tools(&mut self, ui: &mut Ui, s: &Shared) {
        ui.horizontal(|ui| {
            tabs(ui, &mut self.kind, &[(Kind::Ping, "Ping"), (Kind::Trace, "Trace route"), (Kind::Ports, "Port test")]);
            let r = search(ui, &mut self.host, "Host name or address", 240.0);
            let mut enter = entered(ui, &r);
            if self.kind == Kind::Ports {
                let r = search(ui, &mut self.ports, "Ports, e.g. 80, 443, 8000-8010", 240.0);
                enter |= entered(ui, &r);
            }
            let running = self.tool.as_ref().is_some_and(|t| t.is_running());
            if running {
                if ui.button("Stop").clicked()
                    && let Some(t) = &self.tool
                {
                    t.stop.store(true, Ordering::Relaxed);
                }
                spinner(ui);
            } else if (primary(ui, "Start").clicked() || enter) && !self.host.trim().is_empty() {
                let h = self.host.trim().to_owned();
                match self.kind {
                    Kind::Ping => self.tool = Some(Tool::run(move |t| network::ping(&h, 0, t))),
                    Kind::Trace => self.tool = Some(Tool::run(move |t| network::traceroute(&h, t))),
                    Kind::Ports => match network::parse_ports(&self.ports) {
                        Ok(p) => self.tool = Some(Tool::run(move |t| network::test_ports(&h, &p, t))),
                        Err(e) => s.fail(e),
                    },
                }
            }
        });
        ui.add_space(8.0);
        match &self.tool {
            None => empty(ui, "Enter a host and press Start."),
            Some(t) => {
                let l = t.lines.lock().unwrap().join("\n");
                right_aligned_copy(ui, &l);
                crate::ui::output(ui, &l);
            }
        }
    }

    fn lookup(&mut self, ui: &mut Ui) {
        ui.horizontal(|ui| {
            let r = search(ui, &mut self.name, "Name or IP address", 240.0);
            let mut enter = entered(ui, &r);
            let cur = network::DNS_TYPES.iter().find(|t| t.1 == self.record).map(|t| t.0).unwrap_or("");
            egui::ComboBox::from_id_salt("type").width(80.0).selected_text(cur).show_ui(ui, |ui| {
                for (n, v) in network::DNS_TYPES {
                    ui.selectable_value(&mut self.record, v, n);
                }
            });
            let r = search(ui, &mut self.server, "DNS server (optional)", 170.0);
            enter |= entered(ui, &r);
            if (primary(ui, "Look up").clicked() || enter) && !self.name.trim().is_empty() {
                let (mut n, mut k, v) = (self.name.trim().to_owned(), self.record, self.server.trim().to_owned());
                if let Ok(ip) = n.parse() {
                    n = network::reverse_name(ip);
                    k = 12;
                }
                self.answer.reset();
                self.answer.start(move || network::lookup(&n, k, &v));
            }
        });
        ui.add_space(8.0);
        match self.answer.get().as_deref() {
            None if self.answer.busy() => spinner_text(ui, "Asking"),
            None => empty(ui, "Asks a DNS server directly. Compare the answers of two servers to find stale or manipulated records."),
            Some(Err(e)) => empty(ui, e),
            Some(Ok(l)) => dns_table(ui, "answer", l, "", &mut self.answer_st),
        }
    }
}

fn right_aligned_copy(ui: &mut Ui, s: &str) {
    if ui.button("Copy output").clicked() {
        ui.ctx().copy_text(s.to_owned());
    }
}

impl Page for Network {
    fn id(&self) -> &'static str {
        "network"
    }
    fn title(&self) -> &'static str {
        "Network"
    }
    fn icon(&self) -> &'static str {
        icon::NETWORK
    }
    fn group(&self) -> &'static str {
        "Machine"
    }
    fn keywords(&self) -> &'static str {
        "ping traceroute port scan dns nslookup ipconfig netstat wifi firewall isolate panic connections adapters"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        tabs(
            ui,
            &mut self.view,
            &[
                (View::Connections, "Connections"),
                (View::Adapters, "Adapters"),
                (View::Tools, "Ping and ports"),
                (View::Lookup, "DNS lookup"),
                (View::Cache, "DNS cache"),
            ],
        );
        right(ui, |ui| self.isolation(ui, s));
    }

    fn refresh(&mut self, _: &Shared) {
        self.conns.start(network::connections);
        self.cache.reset();
        self.adapters.reset();
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        match self.view {
            View::Connections => {
                self.conns.refresh_every(Duration::from_secs(2), network::connections);
                ui.horizontal(|ui| {
                    tabs(ui, &mut self.show, &[(Show::All, "All"), (Show::Listening, "Listening"), (Show::Internet, "To the internet")]);
                    search(ui, &mut self.filter, "Filter by process, address, port", 240.0);
                });
                ui.add_space(4.0);
                let Some(l) = self.conns.get() else { return spinner_text(ui, "Reading connections") };
                let rows: Vec<_> = l
                    .iter()
                    .filter(|c| match self.show {
                        Show::All => true,
                        Show::Listening => c.state == "Listening",
                        Show::Internet => c.is_public(),
                    })
                    .filter(|c| {
                        matches(
                            &self.filter,
                            &[
                                &c.process,
                                &c.pid.to_string(),
                                c.protocol,
                                &address(&c.local, c.local_port),
                                &address(&c.remote, c.remote_port),
                                service(c),
                                c.state,
                            ],
                        )
                    })
                    .collect();
                if rows.is_empty() {
                    return empty(ui, "No connection matches.");
                }
                connection_table(ui, s, &rows, &mut self.st, true);
            }
            View::Adapters => self.adapters(ui, s),
            View::Tools => self.tools(ui, s),
            View::Lookup => self.lookup(ui),
            View::Cache => {
                self.cache.ensure(network::dns_cache);
                ui.horizontal(|ui| {
                    search(ui, &mut self.filter, "Filter names", 240.0);
                    if reload(ui, self.cache.busy()) {
                        self.cache.start(network::dns_cache);
                    }
                    if ui.button("Clear cache").clicked() {
                        s.run("DNS cache cleared", network::flush_dns);
                        self.cache.reset();
                    }
                });
                ui.add_space(4.0);
                match self.cache.get() {
                    None => spinner_text(ui, "Reading"),
                    Some(l) => dns_table(ui, "cache", &l, &self.filter, &mut self.cache_st),
                }
            }
        }
    }
}
