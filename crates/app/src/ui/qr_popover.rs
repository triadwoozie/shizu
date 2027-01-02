//! Compact zero-dependency inline QR code popover for sharing page URLs.

use egui::{
    pos2, Align2, Area, Button, Color32, CornerRadius, Frame, Id, Key, Margin, Order, RichText,
    Stroke, Vec2,
};

use crate::theme::{Palette, CHROME_RADIUS, MODAL_RADIUS};
use crate::ui::UiAction;

/// Encoded square QR module matrix (`true` = dark module).
#[derive(Clone, Debug)]
pub struct QrMatrix {
    pub size: usize,
    pub modules: Vec<bool>,
}

impl QrMatrix {
    #[must_use]
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.modules[y * self.size + x]
    }
}

/// GF(256) multiplication with primitive polynomial `0x11d`.
fn gf_mul(mut a: u8, mut b: u8) -> u8 {
    let mut p = 0u8;
    for _ in 0..8 {
        if (b & 1) != 0 {
            p ^= a;
        }
        let hi = a & 0x80;
        a <<= 1;
        if hi != 0 {
            a ^= 0x1d;
        }
        b >>= 1;
    }
    p
}

/// Computes `ec_len` Reed-Solomon error correction bytes for `data`.
fn rs_encode(data: &[u8], ec_len: usize) -> Vec<u8> {
    let mut gen = vec![0u8; ec_len + 1];
    gen[0] = 1;
    let mut alpha_i = 1u8;
    for i in 0..ec_len {
        for j in (0..=i).rev() {
            gen[j + 1] ^= gf_mul(gen[j], alpha_i);
        }
        alpha_i = gf_mul(alpha_i, 2);
    }
    let mut rem = vec![0u8; ec_len];
    for &b in data {
        let factor = b ^ rem[0];
        rem.rotate_left(1);
        rem[ec_len - 1] = 0;
        for j in 0..ec_len {
            rem[j] ^= gf_mul(gen[j + 1], factor);
        }
    }
    rem
}

/// Encodes a byte slice into a scannable QR code (Versions 1..=6, ECC Level L, Mask 0).
/// Returns `None` if the payload exceeds Version 6-L capacity (134 bytes).
#[must_use]
pub fn encode_qr_l(payload: &[u8]) -> Option<QrMatrix> {
    // (version, size, data_codewords, ec_codewords_per_block, alignment_centers)
    const SPECS: &[(usize, usize, usize, usize, &[usize])] = &[
        (1, 21, 19, 7, &[]),
        (2, 25, 34, 10, &[6, 18]),
        (3, 29, 55, 15, &[6, 22]),
        (4, 33, 80, 20, &[6, 26]),
        (5, 37, 108, 26, &[6, 30]),
        (6, 41, 136, 18, &[6, 34]),
    ];

    let max_len_for = |data_cw: usize| -> usize { data_cw.saturating_sub(2) };
    let &(ver, size, data_cw, ec_cw, align) = SPECS
        .iter()
        .find(|&&(_, _, dcw, _, _)| payload.len() <= max_len_for(dcw))?;

    // Bit buffer: byte-mode indicator (0100) + 8-bit length + bytes + terminator + padding
    let mut bits: Vec<bool> = Vec::with_capacity(data_cw * 8);
    let push_bits = |buf: &mut Vec<bool>, val: usize, count: usize| {
        for i in (0..count).rev() {
            buf.push(((val >> i) & 1) != 0);
        }
    };
    push_bits(&mut bits, 0b0100, 4);
    push_bits(&mut bits, payload.len(), 8);
    for &b in payload {
        push_bits(&mut bits, b as usize, 8);
    }
    let term_len = (data_cw * 8 - bits.len()).min(4);
    push_bits(&mut bits, 0, term_len);
    while !bits.len().is_multiple_of(8) {
        bits.push(false);
    }
    let mut data_bytes: Vec<u8> = bits
        .chunks_exact(8)
        .map(|chunk| {
            chunk
                .iter()
                .enumerate()
                .fold(0u8, |acc, (i, &bit)| acc | ((u8::from(bit)) << (7 - i)))
        })
        .collect();
    const PAD: [u8; 2] = [0xec, 0x11];
    let mut pad_idx = 0;
    while data_bytes.len() < data_cw {
        data_bytes.push(PAD[pad_idx % 2]);
        pad_idx += 1;
    }

    // Version 6-L uses 2 equal blocks of 68 data + 18 EC; V1..V5 use 1 block.
    let codewords: Vec<u8> = if ver == 6 {
        let (b1, b2) = data_bytes.split_at(68);
        let e1 = rs_encode(b1, ec_cw);
        let e2 = rs_encode(b2, ec_cw);
        let mut out = Vec::with_capacity(data_cw + ec_cw * 2);
        for i in 0..68 {
            out.push(b1[i]);
            out.push(b2[i]);
        }
        for i in 0..ec_cw {
            out.push(e1[i]);
            out.push(e2[i]);
        }
        out
    } else {
        let ec = rs_encode(&data_bytes, ec_cw);
        let mut out = data_bytes;
        out.extend(ec);
        out
    };

    let mut modules = vec![false; size * size];
    let mut reserved = vec![false; size * size];

    let set_fn = |modules: &mut [bool], reserved: &mut [bool], x: usize, y: usize, val: bool| {
        modules[y * size + x] = val;
        reserved[y * size + x] = true;
    };

    let draw_finder = |modules: &mut [bool], reserved: &mut [bool], ox: usize, oy: usize| {
        for dy in -1i32..=7 {
            for dx in -1i32..=7 {
                let nx = ox as i32 + dx;
                let ny = oy as i32 + dy;
                if nx < 0 || ny < 0 || nx >= size as i32 || ny >= size as i32 {
                    continue;
                }
                let in_outer = (0..=6).contains(&dx) && (0..=6).contains(&dy);
                let val = in_outer
                    && (dx == 0
                        || dx == 6
                        || dy == 0
                        || dy == 6
                        || ((2..=4).contains(&dx) && (2..=4).contains(&dy)));
                set_fn(modules, reserved, nx as usize, ny as usize, val);
            }
        }
    };
    draw_finder(&mut modules, &mut reserved, 0, 0);
    draw_finder(&mut modules, &mut reserved, size - 7, 0);
    draw_finder(&mut modules, &mut reserved, 0, size - 7);

    // Alignment patterns
    for &ay in align {
        for &ax in align {
            if reserved[ay * size + ax] {
                continue;
            }
            for dy in -2i32..=2 {
                for dx in -2i32..=2 {
                    let dark = dx.abs().max(dy.abs()) != 1;
                    set_fn(
                        &mut modules,
                        &mut reserved,
                        (ax as i32 + dx) as usize,
                        (ay as i32 + dy) as usize,
                        dark,
                    );
                }
            }
        }
    }

    // Timing patterns
    for i in 8..size - 8 {
        if !reserved[6 * size + i] {
            set_fn(&mut modules, &mut reserved, i, 6, i % 2 == 0);
        }
        if !reserved[i * size + 6] {
            set_fn(&mut modules, &mut reserved, 6, i, i % 2 == 0);
        }
    }

    // Dark module
    set_fn(&mut modules, &mut reserved, 8, size - 8, true);

    // Reserve format info strips
    for i in 0..9 {
        if !reserved[8 * size + i] {
            reserved[8 * size + i] = true;
        }
        if !reserved[i * size + 8] {
            reserved[i * size + 8] = true;
        }
    }
    for i in 0..8 {
        reserved[8 * size + (size - 1 - i)] = true;
        reserved[(size - 1 - i) * size + 8] = true;
    }

    // Place data bits in zig-zag columns from right to left, applying Mask 0: (x + y) % 2 == 0
    let mut bit_idx = 0usize;
    let total_bits = codewords.len() * 8;
    let mut x = size as i32 - 1;
    let mut upward = true;
    while x > 0 {
        if x == 6 {
            x -= 1;
        }
        let ys: Vec<usize> = if upward {
            (0..size).rev().collect()
        } else {
            (0..size).collect()
        };
        for y in ys {
            for dx in [0i32, -1i32] {
                let cx = (x + dx) as usize;
                if reserved[y * size + cx] {
                    continue;
                }
                let raw_bit = if bit_idx < total_bits {
                    let byte = codewords[bit_idx / 8];
                    let shift = 7 - (bit_idx % 8);
                    bit_idx += 1;
                    ((byte >> shift) & 1) != 0
                } else {
                    false
                };
                let masked = raw_bit ^ ((cx + y) % 2 == 0);
                modules[y * size + cx] = masked;
            }
        }
        x -= 2;
        upward = !upward;
    }

    // Format info for ECC Level L (01) + Mask 0 (000) masked with 101010000010010 => 0x77c4
    const FMT_L_M0: u16 = 0x77c4;
    let fmt_bit = |i: usize| ((FMT_L_M0 >> i) & 1) != 0;
    // Top-left horizontal & vertical copies
    let h_coords = [0, 1, 2, 3, 4, 5, 7, 8];
    for (i, &cx) in h_coords.iter().enumerate() {
        modules[8 * size + cx] = fmt_bit(14 - i);
    }
    let v_coords = [7, 5, 4, 3, 2, 1, 0];
    for (i, &cy) in v_coords.iter().enumerate() {
        modules[cy * size + 8] = fmt_bit(6 - i);
    }
    // Bottom-left vertical & top-right horizontal copies
    for i in 0..7 {
        modules[(size - 1 - i) * size + 8] = fmt_bit(14 - i);
    }
    for i in 0..8 {
        modules[8 * size + (size - 8 + i)] = fmt_bit(7 - i);
    }

    Some(QrMatrix { size, modules })
}

/// Renders the inline QR code sharing popover centered on screen.
pub fn show_qr_popover(
    ctx: &egui::Context,
    p: &Palette,
    url: &str,
    slot: &mut Option<String>,
    actions: &mut Vec<UiAction>,
) {
    if ctx.input(|i| i.key_pressed(Key::Escape)) {
        *slot = None;
        return;
    }

    let mut close = false;
    let area_resp = Area::new(Id::unique("inline_qr_popover"))
        .order(Order::Foreground)
        .anchor(Align2::CENTER_CENTER, Vec2::ZERO)
        .show(ctx, |ui| {
            Frame::new()
                .fill(p.popover_bg)
                .stroke(Stroke::new(1.0, p.border_contrast))
                .corner_radius(CornerRadius::same(MODAL_RADIUS))
                .inner_margin(Margin::same(16))
                .show(ui, |ui| {
                    ui.set_width(248.0);
                    ui.horizontal(|ui| {
                        ui.label(
                            RichText::new("Share QR Code")
                                .size(13.5)
                                .strong()
                                .color(p.text_primary),
                        );
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            if ui
                                .add(
                                    Button::new(
                                        RichText::new("×").size(14.0).color(p.text_secondary),
                                    )
                                    .fill(Color32::TRANSPARENT)
                                    .frame(false),
                                )
                                .clicked()
                            {
                                close = true;
                            }
                        });
                    });
                    ui.add_space(10.0);

                    if let Some(qr) = encode_qr_l(url.as_bytes()) {
                        let quiet = 3usize;
                        let total_cells = qr.size + quiet * 2;
                        let draw_px = 200.0;
                        let cell_px = draw_px / total_cells as f32;
                        let (rect, _) =
                            ui.allocate_exact_size(Vec2::splat(draw_px), egui::Sense::hover());
                        ui.painter()
                            .rect_filled(rect, CornerRadius::same(8), Color32::WHITE);
                        for y in 0..qr.size {
                            for x in 0..qr.size {
                                if qr.get(x, y) {
                                    let min = pos2(
                                        rect.left() + (x + quiet) as f32 * cell_px,
                                        rect.top() + (y + quiet) as f32 * cell_px,
                                    );
                                    let r =
                                        egui::Rect::from_min_size(min, Vec2::splat(cell_px + 0.2));
                                    ui.painter()
                                        .rect_filled(r, CornerRadius::ZERO, Color32::BLACK);
                                }
                            }
                        }
                    } else {
                        ui.label(
                            RichText::new("URL is too long for inline QR code (max 134 bytes).")
                                .size(12.0)
                                .color(p.text_secondary),
                        );
                    }

                    ui.add_space(8.0);
                    let display = if url.len() > 40 {
                        format!("{}...", &url[..37])
                    } else {
                        url.to_owned()
                    };
                    ui.label(RichText::new(display).size(11.0).color(p.text_secondary));
                    ui.add_space(8.0);

                    if ui
                        .add(
                            Button::new(
                                RichText::new("Copy link").size(12.0).color(p.text_primary),
                            )
                            .fill(p.surface_elevated)
                            .stroke(Stroke::new(1.0, p.border))
                            .corner_radius(CornerRadius::same(CHROME_RADIUS))
                            .min_size(Vec2::new(ui.available_width(), 28.0)),
                        )
                        .clicked()
                    {
                        actions.push(UiAction::ContextCopyText(url.to_owned()));
                        close = true;
                    }
                });
        });

    if close
        || (ctx.input(|i| i.pointer.any_click())
            && ctx
                .input(|i| i.pointer.interact_pos())
                .is_some_and(|pt| !area_resp.response.rect.contains(pt)))
    {
        *slot = None;
    }
}
