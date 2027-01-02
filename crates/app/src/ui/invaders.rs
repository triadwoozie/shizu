//! Minimal retro Space Invaders offline game with procedural 8-bit SFX.

use std::time::Instant;

use egui::{pos2, vec2, Align2, Color32, CornerRadius, FontId, Key, Rect, RichText, Stroke, Ui};

use crate::retro_audio::{RetroAudio, SfxKind};
use crate::storage::{load_high_score, save_high_score};
use crate::theme::{Palette, CHROME_RADIUS};

const COLS: usize = 9;
const ROWS: usize = 4;

const SQUID_A: &[&str] = &[
    "...XX...", "..XXXX..", ".XXXXXX.", "XX.XX.XX", "XXXXXXXX", "..X..X..", ".X.XX.X.", "X.X..X.X",
];
const SQUID_B: &[&str] = &[
    "...XX...", "..XXXX..", ".XXXXXX.", "XX.XX.XX", "XXXXXXXX", ".X.XX.X.", "X......X", ".X....X.",
];
const CRAB_A: &[&str] = &[
    "..X.....X..",
    "...X...X...",
    "..XXXXXXX..",
    ".XX.XXX.XX.",
    "XXXXXXXXXXX",
    "X.XXXXXXX.X",
    "X.X.....X.X",
    "...XX.XX...",
];
const CRAB_B: &[&str] = &[
    "..X.....X..",
    "X..X...X..X",
    "X.XXXXXXX.X",
    "XXX.XXX.XXX",
    "XXXXXXXXXXX",
    ".XXXXXXXXX.",
    "..X.....X..",
    ".X.......X.",
];
const OCTOPUS_A: &[&str] = &[
    "....XXXX....",
    ".XXXXXXXXXX.",
    "XXXXXXXXXXXX",
    "XXX..XX..XXX",
    "XXXXXXXXXXXX",
    "..XXX..XXX..",
    ".XX..XX..XX.",
    "XX........XX",
];
const OCTOPUS_B: &[&str] = &[
    "....XXXX....",
    ".XXXXXXXXXX.",
    "XXXXXXXXXXXX",
    "XXX..XX..XXX",
    "XXXXXXXXXXXX",
    "...XX..XX...",
    "..XX.XX.XX..",
    "..X......X..",
];
const PLAYER_SPRITE: &[&str] = &[
    ".....X.....",
    "....XXX....",
    "....XXX....",
    ".XXXXXXXXX.",
    "XXXXXXXXXXX",
    "XXXXXXXXXXX",
    "XXXXXXXXXXX",
];
const EXPLOSION_SPRITE: &[&str] = &[
    "X..X..X..X",
    ".X..XX..X.",
    "..X....X..",
    "XX......XX",
    "..X....X..",
    ".X..XX..X.",
    "X..X..X..X",
];

fn draw_bitmap(
    painter: &egui::Painter,
    center: egui::Pos2,
    bitmap: &[&str],
    px: f32,
    color: Color32,
) {
    let rows = bitmap.len();
    let cols = bitmap.first().map_or(0, |r| r.len());
    let ox = center.x - (cols as f32 * px) * 0.5;
    let oy = center.y - (rows as f32 * px) * 0.5;
    for (ry, row) in bitmap.iter().enumerate() {
        for (cx, ch) in row.bytes().enumerate() {
            if ch == b'X' {
                let r = Rect::from_min_size(
                    pos2((ox + cx as f32 * px).round(), (oy + ry as f32 * px).round()),
                    vec2(px.ceil(), px.ceil()),
                );
                painter.rect_filled(r, CornerRadius::ZERO, color);
            }
        }
    }
}

#[derive(Clone, Debug)]
struct Alien {
    x: f32,
    y: f32,
    row: usize,
    alive: bool,
}

/// Self-contained Space Invaders state. Only repaints while unpaused and active.
pub struct InvadersGame {
    player_x: f32,
    bullets: Vec<(f32, f32)>,
    enemy_bullets: Vec<(f32, f32)>,
    aliens: Vec<Alien>,
    explosions: Vec<(f32, f32, f32)>,
    alien_dir: f32,
    alien_speed: f32,
    edge_bounce_cooldown: f32,
    anim_timer: f32,
    anim_frame: bool,
    pub score: u32,
    pub high_score: u32,
    pub wave: u32,
    pub lives: u8,
    pub paused: bool,
    pub game_over: bool,
    pub offline_reason: Option<String>,
    last_tick: Instant,
    shoot_cooldown: f32,
    enemy_shoot_timer: f32,
    rng_state: u32,
}

impl Default for InvadersGame {
    fn default() -> Self {
        let mut game = Self {
            player_x: 0.5,
            bullets: Vec::new(),
            enemy_bullets: Vec::new(),
            aliens: Vec::new(),
            explosions: Vec::new(),
            alien_dir: 1.0,
            alien_speed: 0.14,
            edge_bounce_cooldown: 0.0,
            anim_timer: 0.0,
            anim_frame: false,
            score: 0,
            high_score: load_high_score(),
            wave: 1,
            lives: 3,
            paused: false,
            game_over: false,
            offline_reason: None,
            last_tick: Instant::now(),
            shoot_cooldown: 0.0,
            enemy_shoot_timer: 1.1,
            rng_state: 0x1337_BEEF,
        };
        game.spawn_wave();
        game
    }
}

impl InvadersGame {
    pub fn restart(&mut self) {
        self.score = 0;
        self.wave = 1;
        self.lives = 3;
        self.paused = false;
        self.game_over = false;
        self.player_x = 0.5;
        self.last_tick = Instant::now();
        self.spawn_wave();
    }

    pub fn spawn_wave(&mut self) {
        self.aliens.clear();
        self.bullets.clear();
        self.enemy_bullets.clear();
        self.explosions.clear();
        self.alien_dir = 1.0;
        self.alien_speed = 0.13 + (self.wave.saturating_sub(1) as f32) * 0.03;
        self.edge_bounce_cooldown = 0.0;
        self.anim_timer = 0.0;
        self.anim_frame = false;
        self.enemy_shoot_timer = (1.1 - self.wave as f32 * 0.08).max(0.45);

        for r in 0..ROWS {
            for c in 0..COLS {
                let x = 0.14 + (c as f32) * 0.082;
                let y = 0.12 + (r as f32) * 0.075;
                self.aliens.push(Alien {
                    x,
                    y,
                    row: r,
                    alive: true,
                });
            }
        }
    }

    /// Headless simulation tick used by unit tests (no egui input).
    #[cfg(test)]
    pub fn tick_headless(&mut self, dt_raw: f32) {
        let dt = dt_raw.clamp(0.0, 0.05);
        self.step_aliens_only(dt);
    }

    #[cfg(test)]
    pub fn max_alien_y(&self) -> f32 {
        self.aliens
            .iter()
            .filter(|a| a.alive)
            .map(|a| a.y)
            .fold(0.0_f32, f32::max)
    }

    fn step_aliens_only(&mut self, dt: f32) {
        self.anim_timer += dt;
        if self.anim_timer >= 0.36 {
            self.anim_timer = 0.0;
            self.anim_frame = !self.anim_frame;
        }
        self.edge_bounce_cooldown = (self.edge_bounce_cooldown - dt).max(0.0);
        let mut hit_edge = false;
        let mut overshoot = 0.0_f32;
        for alien in &mut self.aliens {
            if !alien.alive {
                continue;
            }
            alien.x += self.alien_dir * self.alien_speed * dt;
            if alien.x > 0.94 {
                hit_edge = true;
                overshoot = overshoot.max(alien.x - 0.94);
            } else if alien.x < 0.06 {
                hit_edge = true;
                overshoot = overshoot.max(0.06 - alien.x);
            }
        }
        if hit_edge && self.edge_bounce_cooldown <= 0.0 {
            let push = if self.alien_dir > 0.0 {
                -overshoot
            } else {
                overshoot
            };
            self.alien_dir = -self.alien_dir;
            self.edge_bounce_cooldown = 0.25;
            for alien in &mut self.aliens {
                alien.x = (alien.x + push).clamp(0.06, 0.94);
                alien.y += 0.032;
            }
        }
    }

    fn next_rand(&mut self) -> u32 {
        self.rng_state = self
            .rng_state
            .wrapping_mul(1664525)
            .wrapping_add(1013904223);
        self.rng_state
    }

    /// Renders the Space Invaders playfield inside `ui` and steps simulation if unpaused.
    pub fn show(&mut self, ui: &mut Ui, p: &Palette, audio: &mut RetroAudio) {
        let now = Instant::now();
        let dt = now.duration_since(self.last_tick).as_secs_f32().min(0.05);
        self.last_tick = now;

        // Handle keyboard controls when egui URL bar doesn't own focus
        if !ui.ctx().egui_wants_keyboard_input() {
            ui.input(|i| {
                if i.key_pressed(Key::P) {
                    self.paused = !self.paused;
                }
                if i.key_pressed(Key::R) {
                    self.restart();
                }
                if i.key_pressed(Key::M) {
                    audio.muted = !audio.muted;
                }
            });
        }

        if !self.paused && !self.game_over && !ui.ctx().egui_wants_keyboard_input() {
            self.step(ui, dt, audio);
            ui.ctx().request_repaint();
        }

        ui.vertical_centered(|ui| {
            ui.add_space(16.0);
            if let Some(reason) = &self.offline_reason {
                ui.label(
                    RichText::new(format!("OFFLINE · {reason}"))
                        .size(11.0)
                        .monospace()
                        .color(p.danger),
                );
                ui.add_space(4.0);
            }

            ui.label(
                RichText::new(format!(
                    "INVADERS  |  SCORE {:05}  |  HI {:05}  |  WAVE {}  |  LIVES {}  |  SFX {}",
                    self.score,
                    self.high_score,
                    self.wave,
                    self.lives,
                    if audio.muted { "OFF" } else { "ON" }
                ))
                .size(12.5)
                .monospace()
                .color(p.accent),
            );
            ui.add_space(8.0);

            let avail = ui.available_size();
            let board_w = (avail.x - 48.0).clamp(320.0, 620.0);
            let board_h = (avail.y - 84.0).clamp(260.0, 440.0);
            let (rect, _) = ui.allocate_exact_size(vec2(board_w, board_h), egui::Sense::hover());

            ui.painter().rect(
                rect,
                CornerRadius::same(CHROME_RADIUS),
                Color32::from_rgba_unmultiplied(0x06, 0x06, 0x08, 210),
                Stroke::new(1.0, p.border_contrast),
                egui::StrokeKind::Inside,
            );

            // Detailed 2-frame classic pixel-art alien sprites
            for alien in &self.aliens {
                if !alien.alive {
                    continue;
                }
                let ax = (rect.left() + alien.x * rect.width()).round();
                let ay = (rect.top() + alien.y * rect.height()).round();
                let (bmp, col) = match alien.row {
                    0 => (if self.anim_frame { SQUID_B } else { SQUID_A }, p.accent),
                    1 | 2 => (if self.anim_frame { CRAB_B } else { CRAB_A }, p.text_primary),
                    _ => (if self.anim_frame { OCTOPUS_B } else { OCTOPUS_A }, p.text_secondary),
                };
                draw_bitmap(ui.painter(), pos2(ax, ay), bmp, 2.2, col);
            }

            // Explosion flashes
            for &(ex, ey, _) in &self.explosions {
                let epos = pos2(
                    (rect.left() + ex * rect.width()).round(),
                    (rect.top() + ey * rect.height()).round(),
                );
                draw_bitmap(ui.painter(), epos, EXPLOSION_SPRITE, 2.2, p.danger);
            }

            // Classic stepped player turret silhouette
            let px = (rect.left() + self.player_x * rect.width()).round();
            let py = (rect.bottom() - 22.0).round();
            draw_bitmap(ui.painter(), pos2(px, py), PLAYER_SPRITE, 2.5, p.accent);

            // Player bullets
            for &(bx, by) in &self.bullets {
                let bpos = pos2(
                    (rect.left() + bx * rect.width()).round(),
                    (rect.top() + by * rect.height()).round(),
                );
                ui.painter().rect_filled(
                    Rect::from_center_size(bpos, vec2(3.0, 10.0)),
                    CornerRadius::ZERO,
                    p.text_primary,
                );
            }

            // Enemy bullets
            for &(bx, by) in &self.enemy_bullets {
                let bpos = pos2(
                    (rect.left() + bx * rect.width()).round(),
                    (rect.top() + by * rect.height()).round(),
                );
                ui.painter().rect_filled(
                    Rect::from_center_size(bpos, vec2(4.0, 10.0)),
                    CornerRadius::ZERO,
                    p.danger,
                );
            }

            if self.paused || self.game_over {
                let msg = if self.game_over {
                    "GAME OVER — PRESS R TO RESTART"
                } else {
                    "PAUSED — PRESS P TO RESUME"
                };
                ui.painter().text(
                    rect.center(),
                    Align2::CENTER_CENTER,
                    msg,
                    FontId::monospace(15.0),
                    p.accent,
                );
            }

            ui.add_space(8.0);
            ui.label(
                RichText::new("MOVE: A/D or Left/Right  ·  SHOOT: Space  ·  PAUSE: P  ·  RESTART: R  ·  MUTE: M")
                    .size(11.0)
                    .monospace()
                    .color(p.text_secondary),
            );
        });
    }

    fn step(&mut self, ui: &Ui, dt: f32, audio: &mut RetroAudio) {
        let (move_left, move_right, shoot) = ui.input(|i| {
            (
                i.key_down(Key::ArrowLeft) || i.key_down(Key::A),
                i.key_down(Key::ArrowRight) || i.key_down(Key::D),
                i.key_down(Key::Space),
            )
        });

        let speed = 0.65;
        if move_left {
            self.player_x = (self.player_x - speed * dt).max(0.05);
        }
        if move_right {
            self.player_x = (self.player_x + speed * dt).min(0.95);
        }

        self.shoot_cooldown = (self.shoot_cooldown - dt).max(0.0);
        if shoot && self.shoot_cooldown <= 0.0 && self.bullets.len() < 3 {
            self.bullets.push((self.player_x, 0.90));
            self.shoot_cooldown = 0.22;
            audio.play(SfxKind::Laser);
        }

        // Advance bullets
        for b in &mut self.bullets {
            b.1 -= 1.15 * dt;
        }
        self.bullets.retain(|b| b.1 > 0.02);

        for eb in &mut self.enemy_bullets {
            eb.1 += 0.55 * dt;
        }
        self.enemy_bullets.retain(|eb| eb.1 < 0.98);

        // Advance aliens (clamped bounce with cooldown — never stacks drops on spawn!)
        self.step_aliens_only(dt);
        if self.aliens.iter().any(|a| a.alive && a.y >= 0.88) {
            self.game_over = true;
            audio.play(SfxKind::GameOver);
        }
        self.explosions.retain_mut(|e| {
            e.2 -= dt;
            e.2 > 0.0
        });

        // Bullet vs Alien collisions
        let mut new_high = false;
        self.bullets.retain(|&(bx, by)| {
            for alien in &mut self.aliens {
                if alien.alive && (bx - alien.x).abs() < 0.035 && (by - alien.y).abs() < 0.03 {
                    alien.alive = false;
                    self.explosions.push((alien.x, alien.y, 0.14));
                    self.score += ((ROWS - alien.row) as u32) * 10;
                    if self.score > self.high_score {
                        self.high_score = self.score;
                        new_high = true;
                    }
                    audio.play(SfxKind::Hit);
                    return false;
                }
            }
            true
        });
        if new_high {
            save_high_score(self.high_score);
        }

        // Enemy shooting
        self.enemy_shoot_timer -= dt;
        if self.enemy_shoot_timer <= 0.0 {
            self.enemy_shoot_timer = (1.1 - self.wave as f32 * 0.08).max(0.35);
            let alive_coords: Vec<(f32, f32)> = self
                .aliens
                .iter()
                .filter(|a| a.alive)
                .map(|a| (a.x, a.y))
                .collect();
            if !alive_coords.is_empty() {
                let idx = (self.next_rand() as usize) % alive_coords.len();
                let (ax, ay) = alive_coords[idx];
                self.enemy_bullets.push((ax, ay + 0.03));
            }
        }

        // Enemy bullet vs Player
        let mut hit_player = false;
        self.enemy_bullets.retain(|&(bx, by)| {
            if (bx - self.player_x).abs() < 0.035 && (by - 0.93).abs() < 0.03 {
                hit_player = true;
                false
            } else {
                true
            }
        });
        if hit_player {
            self.lives = self.lives.saturating_sub(1);
            if self.lives == 0 {
                self.game_over = true;
                audio.play(SfxKind::GameOver);
            } else {
                audio.play(SfxKind::Explosion);
            }
        }

        // Wave clear check
        if self.aliens.iter().all(|a| !a.alive) {
            self.wave += 1;
            self.spawn_wave();
            audio.play(SfxKind::WaveClear);
        }
    }
}
