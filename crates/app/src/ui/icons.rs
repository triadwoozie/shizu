//! Phosphor Icons (Regular, static `Phosphor.ttf`) rendered via `FontFamily::Name("phosphor")`.

use egui::{Align2, Color32, FontFamily, FontId, Painter, Pos2, Ui};

/// Name of the dedicated Phosphor icon font family registered in `theme::load_fonts`.
pub const PHOSPHOR_FAMILY: &str = "phosphor";

/// Phosphor icon kinds used across browser chrome (verified codepoints from `phosphor-icons/web`).
#[allow(dead_code)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum IconKind {
    ArrowLeft,
    ArrowRight,
    Reload,
    House,
    SidebarLeft,
    Lock,
    Search,
    Shield,
    ShieldOff,
    Plus,
    Close,
    Minimize,
    Maximize,
    Copy,
    Volume2,
    VolumeOff,
    Moon,
    Globe,
    Loader,
    Download,
    Clock,
    Sliders,
    DotsVertical,
    Star,
    StarFilled,
    Folder,
    Gear,
    Trash,
    ExternalLink,
    Info,
    Cpu,
    Link,
    User,
    UserCircle,
    Users,
    File,
    FileZip,
    FileText,
    FileCode,
    FileAudio,
    FileVideo,
    FileImage,
    Pause,
    Play,
    Check,
    Terminal,
    Pencil,
    PuzzlePiece,
    PushPin,
    PushPinSlash,
    Warning,
}

impl IconKind {
    /// Returns the verified UTF-8 glyph codepoint in `Phosphor.ttf` (Regular).
    #[must_use]
    pub const fn glyph(self) -> &'static str {
        match self {
            Self::ArrowLeft => "\u{e058}",    // arrow-left
            Self::ArrowRight => "\u{e06c}",   // arrow-right
            Self::Reload => "\u{e036}",       // arrow-clockwise
            Self::House => "\u{e2c2}",        // house
            Self::SidebarLeft => "\u{ec24}",  // sidebar-simple
            Self::Lock => "\u{e2fa}",         // lock
            Self::Search => "\u{e30c}",       // magnifying-glass
            Self::Shield => "\u{e40c}",       // shield-check
            Self::ShieldOff => "\u{e410}",    // shield-slash
            Self::Plus => "\u{e3d4}",         // plus
            Self::Close => "\u{e4f6}",        // x
            Self::Minimize => "\u{e32a}",     // minus
            Self::Maximize => "\u{e45e}",     // square
            Self::Copy => "\u{e1ca}",         // copy
            Self::Volume2 => "\u{e44a}",      // speaker-high
            Self::VolumeOff => "\u{e45a}",    // speaker-slash
            Self::Moon => "\u{e330}",         // moon
            Self::Globe => "\u{e288}",        // globe
            Self::Loader => "\u{e036}",       // arrow-clockwise
            Self::Download => "\u{e20c}",     // download-simple
            Self::Clock => "\u{e19a}",        // clock
            Self::Sliders => "\u{e432}",      // sliders
            Self::DotsVertical => "\u{e208}", // dots-three-vertical
            Self::Star => "\u{e46a}",         // star
            Self::StarFilled => "\u{e46a}",   // star (tinted accent when active)
            Self::Folder => "\u{e24a}",       // folder
            Self::Gear => "\u{e272}",         // gear-six
            Self::Trash => "\u{e4a6}",        // trash
            Self::ExternalLink => "\u{e5de}", // arrow-square-out
            Self::Info => "\u{e2ce}",         // info
            Self::Cpu => "\u{e610}",          // cpu
            Self::Link => "\u{e2e2}",         // link
            Self::User => "\u{e4c2}",         // user
            Self::UserCircle => "\u{e4c4}",   // user-circle
            Self::Users => "\u{e4d4}",        // users
            Self::File => "\u{e230}",         // file
            Self::FileZip => "\u{e266}",      // file-zip
            Self::FileText => "\u{e25e}",     // file-text
            Self::FileCode => "\u{e23a}",     // file-code
            Self::FileAudio => "\u{e234}",    // file-audio
            Self::FileVideo => "\u{e262}",    // file-video
            Self::FileImage => "\u{e246}",    // file-image
            Self::Pause => "\u{e39e}",        // pause
            Self::Play => "\u{e3d0}",         // play
            Self::Check => "\u{e182}",        // check
            Self::Terminal => "\u{e480}",     // terminal
            Self::Pencil => "\u{e3ae}",       // pencil
            Self::PuzzlePiece => "\u{e596}",  // puzzle-piece
            Self::PushPin => "\u{e3e2}",      // push-pin
            Self::PushPinSlash => "\u{e3e4}", // push-pin-slash
            Self::Warning => "\u{e4e0}",      // warning
        }
    }
}

/// Returns the `FontId` for rendering a Phosphor icon at `size` logical points.
#[must_use]
pub fn font_id(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(PHOSPHOR_FAMILY.into()))
}

/// Paints a crisp `16px` Phosphor glyph centered at `center` with `tint`.
pub fn paint(ui: &Ui, center: Pos2, kind: IconKind, tint: Color32) {
    paint_sized(ui.painter(), center, kind, 16.0, tint);
}

/// Paints a Phosphor glyph at an explicit point `size` centered at `center`.
pub fn paint_sized(painter: &Painter, center: Pos2, kind: IconKind, size: f32, tint: Color32) {
    painter.text(
        egui::pos2(center.x.round(), center.y.round()),
        Align2::CENTER_CENTER,
        kind.glyph(),
        font_id(size),
        tint,
    );
}

/// Paints a smooth rotating circular arc spinner centered at `center` (requests repaint only while loading).
pub fn paint_spinner(ui: &Ui, center: Pos2, radius: f32, tint: Color32) {
    let time = ui.ctx().input(|i| i.time) as f32;
    let start_angle = time * 5.2;
    let sweep = std::f32::consts::PI * 1.45;
    let painter = ui.painter();

    // Faint background ring track
    let track = Color32::from_rgba_unmultiplied(tint.r(), tint.g(), tint.b(), 48);
    painter.circle_stroke(center, radius, egui::Stroke::new(1.8, track));

    // Rotating arc
    let segs = 18usize;
    let mut pts = Vec::with_capacity(segs + 1);
    for i in 0..=segs {
        let a = start_angle + (i as f32 / segs as f32) * sweep;
        pts.push(egui::pos2(
            center.x + a.cos() * radius,
            center.y + a.sin() * radius,
        ));
    }
    painter.add(egui::Shape::line(pts, egui::Stroke::new(1.9, tint)));
    ui.ctx()
        .request_repaint_after(std::time::Duration::from_millis(16));
}
