use super::services::hash;
use super::*;
use crate::collect::accounts::{self, Session, User};

type Data = (Vec<User>, Vec<String>, Vec<Session>);

pub struct Accounts {
    data: Loader<Data>,
    watch: Watch,
    st: TableState,
    message: Option<(u32, String)>,
}

impl Default for Accounts {
    fn default() -> Self {
        Accounts { data: Default::default(), watch: Default::default(), st: TableState::new(0, false), message: None }
    }
}

fn read() -> Data {
    (accounts::users(), accounts::administrators(), accounts::sessions())
}

impl Page for Accounts {
    fn id(&self) -> &'static str {
        "accounts"
    }
    fn title(&self) -> &'static str {
        "Users"
    }
    fn icon(&self) -> &'static str {
        icon::PEOPLE
    }
    fn group(&self) -> &'static str {
        "Machine"
    }
    fn keywords(&self) -> &'static str {
        "accounts sessions administrators logon rdp sign out local users"
    }

    fn header(&mut self, ui: &mut Ui, s: &Shared) {
        right(ui, |ui| {
            if reload(ui, self.data.busy()) {
                self.refresh(s);
            }
        });
    }

    fn refresh(&mut self, _: &Shared) {
        self.data.start(read);
    }

    fn ui(&mut self, ui: &mut Ui, s: &Shared) {
        self.data.ensure(read);
        if self.watch.changed(s) {
            self.refresh(s);
        }
        let Some(d) = self.data.get() else { return spinner_text(ui, "Reading accounts") };
        let p = pal(ui);
        ui.label(bold("Signed in").size(15.0));
        if d.2.is_empty() {
            muted(ui, "Nobody is signed in.");
        }
        egui::Grid::new("sessions").num_columns(6).spacing([22.0, 8.0]).show(ui, |ui| {
            for x in &d.2 {
                ui.label(bold(&x.user));
                ui.label(x.state);
                muted(
                    ui,
                    format!(
                        "session {}{}{}",
                        x.id,
                        if x.station.is_empty() { String::new() } else { format!(", {}", x.station) },
                        if x.client.is_empty() { String::new() } else { format!(", from {}", x.client) }
                    ),
                );
                muted(ui, format!("since {}", crate::sys::local_time(x.logon)));
                muted(ui, if x.idle_secs > 60 { format!("idle for {}", fmt::duration(x.idle_secs)) } else { String::new() });
                ui.horizontal(|ui| {
                    let id = x.id;
                    if ui.button("Send message").clicked() {
                        self.message = Some((id, String::new()));
                    }
                    if ui.button("Disconnect").clicked() {
                        s.confirm(
                            format!("Disconnect {}?", x.user),
                            "The programs keep running, and the user can sign in again to continue.",
                            "Disconnect",
                            move |s| s.run("Session disconnected", move || accounts::disconnect(id)),
                        );
                    }
                    if ui.button("Sign out").clicked() {
                        s.confirm(
                            format!("Sign {} out?", x.user),
                            "All programs of this user are closed. Unsaved work is lost.",
                            "Sign out",
                            move |s| s.run("User signed out", move || accounts::sign_out(id)),
                        );
                    }
                });
                ui.end_row();
            }
        });
        if let Some((id, t)) = &mut self.message {
            let (id, mut done) = (*id, false);
            ui.horizontal(|ui| {
                search(ui, t, "Message", 380.0);
                if primary(ui, "Send").clicked() && !t.trim().is_empty() {
                    let t = t.clone();
                    s.run("Message sent", move || accounts::message(id, &t));
                    done = true;
                }
                done |= ui.button("Cancel").clicked();
            });
            if done {
                self.message = None;
            }
        }
        ui.add_space(14.0);
        ui.label(bold("Members of the administrators group").size(15.0));
        ui.add(egui::Label::new(if d.1.is_empty() { "Could not be read.".to_owned() } else { d.1.join(", ") }).wrap());
        ui.add_space(14.0);
        ui.horizontal(|ui| {
            ui.label(bold("Local accounts").size(15.0));
            right(ui, |ui| {
                // Home editions lack this console.
                let have = std::path::Path::new(&crate::sys::windows_dir()).join("System32\\lusrmgr.msc").exists();
                if have && ui.button("Local users and groups").clicked() {
                    s.check(crate::sys::shell_open("lusrmgr.msc", ""));
                }
            });
        });
        let mut rows: Vec<_> = d.0.iter().collect();
        if rows.is_empty() {
            return empty(ui, "No local accounts could be read.");
        }
        let st = &mut self.st;
        rows.sort_by(|a, b| {
            st.order(match st.sort {
                1 => cmp_text(&a.full_name, &b.full_name),
                2 => b.enabled.cmp(&a.enabled),
                3 => a.admin.cmp(&b.admin),
                4 => a.last_logon.cmp(&b.last_logon),
                5 => a.password_age_days.cmp(&b.password_age_days),
                _ => cmp_text(&a.name, &b.name),
            })
        });
        const C: [Col; 7] = [
            col("Name", 170.0),
            col("Full name", 170.0),
            col("State", 80.0),
            col("Role", 100.0),
            col("Last sign-in", 150.0),
            num("Password age", 100.0),
            rest("Notes"),
        ];
        table(
            ui,
            "users",
            &C,
            &rows,
            st,
            |x| hash(&x.name),
            |ui, x, c| match c {
                0 => text(ui, &x.name),
                1 => text(ui, &x.full_name),
                2 if x.locked => text_in(ui, "Locked", p.warn),
                2 => text_in(ui, if x.enabled { "Enabled" } else { "Disabled" }, if x.enabled { p.text } else { p.muted }),
                3 => text_in(ui, if x.admin { "Administrator" } else { "User" }, if x.admin { p.text } else { p.muted }),
                4 => text_in(ui, &if x.last_logon > 0 { crate::sys::local_time(x.last_logon) } else { "Never".into() }, p.muted),
                5 => text_in(ui, &fmt::count(x.password_age_days as usize, "day"), p.muted),
                _ => {
                    let mut n = Vec::new();
                    if x.password_not_required {
                        n.push("may have an empty password");
                    }
                    if x.password_never_expires {
                        n.push("password never expires");
                    }
                    if !x.comment.is_empty() {
                        n.push(&x.comment);
                    }
                    text_in(ui, &n.join(", "), p.muted);
                }
            },
            |ui, x| copy_item(ui, "Copy name", &x.name),
        );
    }
}
