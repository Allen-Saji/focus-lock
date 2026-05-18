//! Floating always-on-top countdown window. Spawned as a detached child of
//! `focus-lock start`. Polls the session file every ~250ms. Unlock button
//! prompts for the password, kills the enforcer, deletes state, and exits.

use crate::{password, paths, state};
use anyhow::{Context, Result};
use eframe::egui;
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const WIN_W: f32 = 260.0;
const WIN_H: f32 = 130.0;

#[derive(Debug, Default, Serialize, Deserialize)]
struct WindowPos {
    x: f32,
    y: f32,
}

fn load_pos() -> Option<WindowPos> {
    let path = paths::overlay_pos_file().ok()?;
    let raw = std::fs::read_to_string(&path).ok()?;
    toml::from_str(&raw).ok()
}

fn save_pos(pos: &WindowPos) -> Result<()> {
    let path = paths::overlay_pos_file()?;
    std::fs::write(&path, toml::to_string_pretty(pos)?).context("save pos")?;
    Ok(())
}

pub fn run() -> Result<()> {
    // Stamp our pid so cmd_unlock can kill us.
    if let Some(mut s) = state::read()? {
        s.overlay_pid = std::process::id() as i32;
        state::write(&s).ok();
    }

    let mut viewport = egui::ViewportBuilder::default()
        .with_inner_size([WIN_W, WIN_H])
        .with_min_inner_size([WIN_W, WIN_H])
        .with_decorations(false)
        .with_resizable(false)
        .with_always_on_top()
        .with_transparent(false)
        .with_title("focus-lock");
    if let Some(p) = load_pos() {
        viewport = viewport.with_position([p.x, p.y]);
    }

    let opts = eframe::NativeOptions {
        viewport,
        ..Default::default()
    };

    eframe::run_native(
        "focus-lock",
        opts,
        Box::new(|_cc| Ok(Box::new(App::new()))),
    )
    .map_err(|e| anyhow::anyhow!("eframe: {e}"))?;
    Ok(())
}

struct App {
    last_poll: Instant,
    session: Option<state::Session>,
    unlock_open: bool,
    unlock_input: String,
    unlock_error: Option<String>,
    last_saved_pos: Option<(f32, f32)>,
    pos_debounce: Instant,
}

impl App {
    fn new() -> Self {
        Self {
            last_poll: Instant::now() - Duration::from_secs(10),
            session: None,
            unlock_open: false,
            unlock_input: String::new(),
            unlock_error: None,
            last_saved_pos: None,
            pos_debounce: Instant::now(),
        }
    }

    fn poll_session(&mut self) {
        if self.last_poll.elapsed() < Duration::from_millis(250) {
            return;
        }
        self.last_poll = Instant::now();
        self.session = state::read().ok().flatten();
    }

    fn try_unlock(&mut self) -> Result<()> {
        if !password::verify(&self.unlock_input)? {
            anyhow::bail!("wrong password");
        }
        // Kill enforcer (we'll exit ourselves after).
        if let Some(s) = &self.session {
            if s.enforcer_pid > 0 {
                use nix::sys::signal::{kill, Signal};
                use nix::unistd::Pid;
                let _ = kill(Pid::from_raw(s.enforcer_pid), Signal::SIGTERM);
            }
        }
        state::delete().ok();
        Ok(())
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_session();

        // If state vanished (timer expired or unlocked from CLI), close ourselves.
        let session = match &self.session {
            Some(s) if !s.expired() => s.clone(),
            _ => {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                return;
            }
        };

        // Save window position (debounced) so it persists across sessions.
        ctx.input(|i| {
            if let Some(rect) = i.viewport().outer_rect {
                let cur = (rect.min.x, rect.min.y);
                let changed = self
                    .last_saved_pos
                    .map(|p| (p.0 - cur.0).abs() > 0.5 || (p.1 - cur.1).abs() > 0.5)
                    .unwrap_or(true);
                if changed && self.pos_debounce.elapsed() > Duration::from_millis(500) {
                    let _ = save_pos(&WindowPos { x: cur.0, y: cur.1 });
                    self.last_saved_pos = Some(cur);
                    self.pos_debounce = Instant::now();
                }
            }
        });

        egui::CentralPanel::default().show(ctx, |ui| {
            // Whole-area drag handle.
            let resp = ui.interact(
                ui.max_rect(),
                egui::Id::new("drag-handle"),
                egui::Sense::click_and_drag(),
            );
            if resp.drag_started() {
                ctx.send_viewport_cmd(egui::ViewportCommand::StartDrag);
            }

            ui.vertical(|ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(8.0);
                    ui.heading(format_remaining(session.remaining()));
                    ui.add_space(ui.available_width() - 70.0);
                    if ui
                        .add(egui::Button::new("unlock").min_size(egui::vec2(60.0, 22.0)))
                        .clicked()
                    {
                        self.unlock_open = true;
                        self.unlock_input.clear();
                        self.unlock_error = None;
                    }
                });
                ui.separator();
                ui.add_space(2.0);
                for t in session.allowed.iter().take(4) {
                    let title = if t.title.is_empty() {
                        t.url.as_str()
                    } else {
                        t.title.as_str()
                    };
                    ui.label(egui::RichText::new(format!("· {}", truncate(title, 38))).small());
                }
                if session.allowed.len() > 4 {
                    ui.label(
                        egui::RichText::new(format!("  +{} more", session.allowed.len() - 4))
                            .small()
                            .italics(),
                    );
                }
            });
        });

        if self.unlock_open {
            let mut close_modal = false;
            egui::Window::new("unlock")
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label("password:");
                    let resp = ui.add(
                        egui::TextEdit::singleline(&mut self.unlock_input)
                            .password(true)
                            .desired_width(160.0),
                    );
                    if let Some(err) = &self.unlock_error {
                        ui.colored_label(egui::Color32::RED, err);
                    }
                    ui.horizontal(|ui| {
                        let go = ui.button("unlock").clicked()
                            || (resp.lost_focus()
                                && ui.input(|i| i.key_pressed(egui::Key::Enter)));
                        if go {
                            match self.try_unlock() {
                                Ok(()) => {
                                    close_modal = true;
                                    ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                                }
                                Err(e) => {
                                    self.unlock_error = Some(format!("{e}"));
                                    self.unlock_input.clear();
                                }
                            }
                        }
                        if ui.button("cancel").clicked() {
                            close_modal = true;
                        }
                    });
                });
            if close_modal {
                self.unlock_open = false;
            }
        }

        // Drive ~10 fps so the countdown updates without burning CPU.
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}

fn format_remaining(d: Duration) -> String {
    let total = d.as_secs();
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m:02}:{s:02}")
    }
}

fn truncate(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        s.to_string()
    } else {
        let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
        out.push('…');
        out
    }
}

// Suppress unused warning if Mutex/Arc imports aren't needed.
#[allow(dead_code)]
fn _unused(_a: Arc<Mutex<()>>) {}
