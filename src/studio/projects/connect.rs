//! One active library per app. Local project and recovery history stay separate.
use super::*;
use std::time::Duration;

#[derive(Default)]
pub(super) struct Panel {
    pub(super) host: bool,
    pub(super) count: u64,
    pub(super) join: String,
    pub(super) invite: Option<(String, Instant)>,
    confirm: bool,
}

impl Projects {
    pub(in crate::studio) fn direct(&self) -> bool {
        self.pc.host || self.link.as_ref().is_some_and(|l| l.desktop)
    }

    fn start_pc(&mut self, join: bool) -> Result<()> {
        let link = Link::new_pc(join.then_some(self.pc.join.as_str()))?;
        self.disconnected();
        self.link_problem = false;
        self.retry_link = None;
        self.link = Some(link);
        self.source = Source::Cloud;
        Ok(())
    }

    pub(super) fn connect_ui(&mut self, ui: &mut Ui, available: bool) -> bool {
        if self.direct() || self.link_problem && Link::pc_saved() {
            if self.account.is_empty() && !self.link_problem {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Connecting to computer…");
                });
                return true;
            }
            let mut disconnect = false;
            ui.horizontal(|ui| {
                if self.link_problem {
                    ui.label(title("Device key unavailable", 15.));
                } else {
                    ui.label(title(&self.account, 15.).color(MINT));
                    if self.pc.host {
                        ui.label(RichText::new(format!("{} paired", self.pc.count)).color(DIM));
                    }
                }
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled(available, InkButton::new("Disconnect"))
                        .clicked()
                    {
                        self.pc.confirm = true;
                    }
                });
            });
            if self.pc.confirm {
                label(
                    ui,
                    if self.pc.host {
                        "Stop hosting and unlink all devices? Songs stay on this PC."
                    } else {
                        "Forget this link? Pair again to access this computer."
                    },
                );
                ui.horizontal(|ui| {
                    if ui.ink_button("Cancel").clicked() {
                        self.pc.confirm = false;
                    }
                    disconnect = ui.ink_button("Unlink").clicked();
                });
                if disconnect {
                    match Link::forget_pc() {
                        Ok(()) => {
                            self.link_problem = false;
                            self.disconnected();
                        }
                        Err(e) => self.notice = e.to_string(),
                    }
                }
                return true;
            }
            if self.source == Source::Browser {
                label(
                    ui,
                    "Disconnect this computer to recover songs from a browser.",
                );
                return true;
            }
            if self.pc.host {
                if self
                    .pc
                    .invite
                    .as_ref()
                    .is_some_and(|(_, t)| t.elapsed() >= Duration::from_secs(300))
                {
                    self.pc.invite = None;
                }
                if let Some((code, since)) = &self.pc.invite {
                    let left = 300u64.saturating_sub(since.elapsed().as_secs());
                    let mut close = false;
                    ui.horizontal(|ui| {
                        draw_qr(ui, code);
                        ui.vertical(|ui| {
                            ui.set_width(ui.available_width());
                            ui.label(title(format!("Pair a device · {}:{:02}", left/60, left%60),15.));
                            label(ui, "Scan with the Vibe app on your phone, or paste the code in Projects → Connect on another computer. Anyone with it can read and edit every project on this computer.");
                            if button(ui, "Copy code", ACCENT).clicked() {
                                ui.ctx().copy_text(code.clone());
                                self.notice = "Code copied".into();
                            }
                            close = ui.ink_button("Cancel pairing").clicked();
                        });
                    });
                    if close
                        && let Err(e) = self.send(json!({"type":"cancelInvite"}), Request::Invite)
                    {
                        self.notice = e.to_string();
                    }
                    if !self.notice.is_empty() {
                        label(ui, &self.notice);
                    }
                    return true;
                }
                ui.horizontal(|ui| {
                    if ui
                        .add_enabled(available, InkButton::new("Pair a device"))
                        .clicked()
                        && let Err(e) = self.send(json!({"type":"invite"}), Request::Invite)
                    {
                        self.notice = e.to_string();
                    }
                    ui.label(RichText::new("Keep Vibe running on this PC.").color(DIM));
                });
            }
            return false;
        }
        if self.source != Source::Cloud
            || !self.account.is_empty()
            || self.link.as_ref().is_some_and(|l| !l.restoring)
        {
            return false;
        }
        ui.label(title("Vibe Connect", 19.));
        label(
            ui,
            "Host on the computer that has your songs. Every project on it is then ready on the devices you pair, over the internet, while Vibe is running. No account or browser required.",
        );
        if !self.notice.is_empty() {
            label(ui, &self.notice);
        }
        ui.add_space(4.);
        if button(ui, "Host on this computer", ACCENT).clicked() {
            if let Err(e) = self.start_pc(false) {
                self.notice = e.to_string();
            }
            return true;
        }
        ui.separator();
        ui.label(title("Link to another computer", 15.));
        ui.horizontal(|ui| {
            ui.add(input_box(
                TextEdit::singleline(&mut self.pc.join)
                    .password(true)
                    .char_limit(100)
                    .hint_text("Paste pairing code")
                    .desired_width(262.),
                true,
            ));
            if ui
                .add_enabled(!self.pc.join.trim().is_empty(), InkButton::new("Link"))
                .clicked()
                && let Err(e) = self.start_pc(true)
            {
                self.notice = e.to_string();
            }
        });
        label(
            ui,
            "You see every project on that computer. Projects here stay here unless you share them. Connections are encrypted and may use a relay.",
        );
        ui.separator();
        if self.link.is_some() || self.link_problem {
            return false;
        }
        if ui.ink_button("Use existing Vibe cloud…").clicked()
            && let Err(e) = self.start()
        {
            self.notice = e.to_string();
        }
        true
    }
}

fn draw_qr(ui: &mut Ui, code: &str) {
    let Ok(qr) = qrcode::QrCode::new(code.as_bytes()) else {
        return;
    };
    let n = qr.width();
    let scale = ui.ctx().pixels_per_point();
    let dot = (154. * scale / (n + 8) as f32).floor().max(1.) / scale;
    let (r, _) = ui.allocate_exact_size(Vec2::splat((n + 8) as f32 * dot), Sense::hover());
    let p = ui.painter();
    p.rect_filled(r, 6., Color32::WHITE);
    for y in 0..n {
        for x in 0..n {
            if qr[(x, y)] == qrcode::Color::Dark {
                let point = r.min + vec2((x + 4) as f32, (y + 4) as f32) * dot;
                p.rect_filled(
                    Rect::from_min_size(point, Vec2::splat(dot)),
                    0.,
                    Color32::BLACK,
                );
            }
        }
    }
}
