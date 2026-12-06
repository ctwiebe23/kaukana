//! kaukana - a teleprompter.
//!
//! Usage: kaukana FILE [--font-size SIZE] [--wpm RATE]

use eframe::egui::{
    self,
    text::{LayoutJob, TextFormat},
    Align2, Color32, FontFamily, FontId, Key, PointerButton, Rect, Stroke,
};
use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::{
    collections::HashMap,
    sync::Arc,
    time::{Duration, Instant},
};

// ============================================================================
// TUNING - everything you are likely to tweak by feel lives here.
// ============================================================================

const DEFAULT_FONT_SIZE: f32 = 52.0; // points; --font-size overrides
const DEFAULT_WPM: f32 = 150.0; // --wpm overrides

// Mouse wheel: one notch is WHEEL_UNIT egui points of scroll delta.
const WHEEL_UNIT: f32 = 50.0;
const FONT_STEP_PER_NOTCH: f32 = 4.0; // points
const MIN_FONT_SIZE: f32 = 12.0;
const MAX_FONT_SIZE: f32 = 100.0;
const WPM_STEP_PER_NOTCH: f32 = 20.0;
const MIN_WPM: f32 = 60.0;
const MAX_WPM: f32 = 200.0;

// Layout.
const MAX_COLUMN_CHARS: f32 = 65.0; // text column is at most this many chars wide
const SIDE_MARGIN: f32 = 24.0;
const LINE_HEIGHT: f32 = 1.35; // multiple of font size
const INDENT_EM: f32 = 0.8; // per list / quote level
const GAP_BLOCK_EM: f32 = 0.9; // space between blocks
const GAP_TIGHT_EM: f32 = 0.35; // space between list items

// Animation rates (higher = snappier).
const GLIDE_RATE: f32 = 12.0; // click jumps
const DIM_RATE: f32 = 8.0; // pause / finish dimming
const PAUSE_BRIGHTNESS: f32 = 0.45;
const FIN_BRIGHTNESS: f32 = 0.7;

const CURSOR_HIDE_SECS: f32 = 2.0;

// Colors: dim red, like an old digital clock.
const BG: Color32 = Color32::BLACK;
const TEXT: Color32 = Color32::from_rgb(168, 22, 22);
const BOLD: Color32 = Color32::from_rgb(212, 40, 40); // bold = brighter red
const HUD: Color32 = Color32::from_rgb(140, 20, 20);
const BAR_TRACK: Color32 = Color32::from_rgb(45, 8, 8);
const BAR_FILL: Color32 = Color32::from_rgb(140, 20, 20);

// HUD geometry.
const HUD_HEIGHT: f32 = 50.0;
const HUD_FONT_SIZE: f32 = 20.0;
const BAR_HEIGHT: f32 = 4.0;

// ============================================================================
// FONTS - egui's built-in fonts are used by default (Ubuntu-Light for text,
// Hack for code).  To use your own, replace a `None` below with e.g.
//     Some(include_bytes!("../assets/MyFont.ttf"))
// ============================================================================

const CUSTOM_PROPORTIONAL: Option<&'static [u8]> =
    Some(include_bytes!("../data/RobotoSlab-VariableFont_wght.ttf"));
const CUSTOM_MONOSPACE: Option<&'static [u8]> =
    Some(include_bytes!("../data/essential-pragmatapro_400.otf"));

fn setup_fonts(ctx: &egui::Context) {
    let mut fonts = egui::FontDefinitions::default();
    if let Some(bytes) = CUSTOM_PROPORTIONAL {
        fonts
            .font_data
            .insert("custom-prop".to_owned(), egui::FontData::from_static(bytes));
        fonts
            .families
            .entry(FontFamily::Proportional)
            .or_default()
            .insert(0, "custom-prop".to_owned());
    }
    if let Some(bytes) = CUSTOM_MONOSPACE {
        fonts
            .font_data
            .insert("custom-mono".to_owned(), egui::FontData::from_static(bytes));
        fonts
            .families
            .entry(FontFamily::Monospace)
            .or_default()
            .insert(0, "custom-mono".to_owned());
    }
    ctx.set_fonts(fonts);
}

// ============================================================================
// MARKDOWN -> paragraphs
// ============================================================================

#[derive(Clone, Copy, PartialEq, Debug)]
enum Kind {
    Normal,
    Heading(u8),
    Code,
    Rule,
}

#[derive(Clone, Debug)]
struct Run {
    text: String,
    bold: bool,
    italic: bool,
    code: bool,
    image: bool,
}

#[derive(Clone, Debug)]
struct Para {
    kind: Kind,
    indent: u32,
    marker: String, // list marker; not counted as words
    runs: Vec<Run>,
    gap: f32, // em of space after this block
}

impl Para {
    fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }
}

#[derive(Default)]
struct Builder {
    paras: Vec<Para>,
    cur: Option<Para>,
    bold: u32,
    italic: u32,
    quote: u32,
    lists: Vec<Option<u64>>,
    pending_marker: Option<String>,
    in_code: bool,
    in_html: bool,
    link: Option<(usize, String)>,
    image: Option<(String, String)>, // (dest, alt)
}

impl Builder {
    fn begin(&mut self, kind: Kind) {
        self.flush();
        let gap = if self.lists.is_empty() {
            GAP_BLOCK_EM
        } else {
            GAP_TIGHT_EM
        };
        self.cur = Some(Para {
            kind,
            indent: self.quote + self.lists.len() as u32,
            marker: self.pending_marker.take().unwrap_or_default(),
            runs: Vec::new(),
            gap,
        });
    }

    fn ensure(&mut self) {
        if self.cur.is_none() {
            self.begin(Kind::Normal);
        }
    }

    fn flush(&mut self) {
        let Some(mut p) = self.cur.take() else { return };
        if p.runs.iter().all(|r| r.text.trim().is_empty()) {
            return;
        }
        if let Some(last) = p.runs.last_mut() {
            let n = last.text.trim_end_matches(['\n', ' ']).len();
            last.text.truncate(n);
        }
        // Images: "Image: X" alone in a block, "(Image: X)" inline.
        let sole = p.runs.len() == 1 && p.runs[0].image;
        if !sole {
            for r in p.runs.iter_mut().filter(|r| r.image) {
                r.text = format!("({})", r.text);
            }
        }
        self.paras.push(p);
    }

    fn push_run(&mut self, run: Run) {
        self.ensure();
        if let Some(p) = self.cur.as_mut() {
            p.runs.push(run);
        }
    }

    fn push(&mut self, text: &str, code: bool) {
        let run = Run {
            text: text.to_owned(),
            bold: self.bold > 0,
            italic: self.italic > 0,
            code,
            image: false,
        };
        self.push_run(run);
    }

    fn event(&mut self, ev: Event) {
        match ev {
            Event::Start(tag) => match tag {
                Tag::Paragraph => {
                    // Keep the empty paragraph that a list item just opened.
                    if !matches!(&self.cur, Some(p) if p.runs.is_empty()) {
                        self.begin(Kind::Normal);
                    }
                }
                Tag::Heading { level, .. } => self.begin(Kind::Heading(level as u8)),
                Tag::BlockQuote => {
                    self.flush();
                    self.quote += 1;
                }
                Tag::CodeBlock(_) => {
                    self.begin(Kind::Code);
                    self.in_code = true;
                }
                Tag::HtmlBlock => {
                    self.begin(Kind::Code);
                    self.in_html = true;
                }
                Tag::List(start) => {
                    self.flush();
                    self.lists.push(start);
                }
                Tag::Item => {
                    self.flush();
                    let marker = match self.lists.last_mut() {
                        Some(Some(n)) => {
                            let m = format!("{}. ", n);
                            *n += 1;
                            m
                        }
                        _ => "\u{2022} ".to_owned(),
                    };
                    self.pending_marker = Some(marker);
                    self.begin(Kind::Normal);
                }
                Tag::Emphasis => self.italic += 1,
                Tag::Strong => self.bold += 1,
                Tag::Link { dest_url, .. } => {
                    self.ensure();
                    let idx = self.cur.as_ref().map_or(0, |p| p.runs.len());
                    self.link = Some((idx, dest_url.to_string()));
                }
                Tag::Image { dest_url, .. } => {
                    self.image = Some((dest_url.to_string(), String::new()));
                }
                _ => {}
            },
            Event::End(end) => match end {
                TagEnd::Paragraph | TagEnd::Heading(_) | TagEnd::Item => self.flush(),
                TagEnd::BlockQuote => {
                    self.flush();
                    self.quote = self.quote.saturating_sub(1);
                }
                TagEnd::CodeBlock => {
                    self.flush();
                    self.in_code = false;
                }
                TagEnd::HtmlBlock => {
                    self.flush();
                    self.in_html = false;
                }
                TagEnd::List(_) => {
                    self.flush();
                    self.lists.pop();
                    if self.lists.is_empty() {
                        if let Some(p) = self.paras.last_mut() {
                            p.gap = GAP_BLOCK_EM;
                        }
                    }
                }
                TagEnd::Emphasis => self.italic = self.italic.saturating_sub(1),
                TagEnd::Strong => self.bold = self.bold.saturating_sub(1),
                TagEnd::Link => {
                    if let Some((idx, url)) = self.link.take() {
                        // A link with no text shows the whole URL.
                        let empty = self.cur.as_ref().map_or(true, |p| {
                            p.runs
                                .get(idx..)
                                .unwrap_or(&[])
                                .iter()
                                .all(|r| r.text.trim().is_empty())
                        });
                        if empty {
                            self.push(&url, false);
                        }
                    }
                }
                TagEnd::Image => {
                    if let Some((dest, alt)) = self.image.take() {
                        let alt = alt.trim();
                        let label = if alt.is_empty() {
                            dest.rsplit('/').next().unwrap_or(&dest).to_owned()
                        } else {
                            alt.to_owned()
                        };
                        self.push_run(Run {
                            text: format!("Image: {}", label),
                            bold: false,
                            italic: false,
                            code: false,
                            image: true,
                        });
                    }
                }
                _ => {}
            },
            Event::Text(t) => {
                if let Some((_, alt)) = self.image.as_mut() {
                    alt.push_str(&t);
                } else {
                    let code = self.in_code || self.in_html;
                    self.push(&t, code);
                }
            }
            Event::Code(t) => {
                if let Some((_, alt)) = self.image.as_mut() {
                    alt.push_str(&t);
                } else {
                    self.push(&t, true);
                }
            }
            // Raw HTML is shown as written (monospaced when it is a block).
            Event::Html(h) => {
                let code = self.in_html;
                self.push(&h, code);
            }
            Event::SoftBreak => {
                if let Some((_, alt)) = self.image.as_mut() {
                    alt.push(' ');
                } else {
                    self.push(" ", false);
                }
            }
            Event::HardBreak => self.push("\n", false),
            Event::Rule => {
                self.flush();
                self.paras.push(Para {
                    kind: Kind::Rule,
                    indent: 0,
                    marker: String::new(),
                    runs: vec![Run {
                        text: "* * *".to_owned(),
                        bold: true,
                        italic: false,
                        code: false,
                        image: false,
                    }],
                    gap: GAP_BLOCK_EM,
                });
            }
            _ => {}
        }
    }
}

fn parse_markdown(src: &str) -> Vec<Para> {
    let mut b = Builder::default();
    for ev in Parser::new_ext(src, Options::empty()) {
        b.event(ev);
    }
    b.flush();
    b.paras
}

// ============================================================================
// LAYOUT
// ============================================================================

/// (size multiplier, bold, italic, underline) for a block kind.
fn heading_style(kind: Kind) -> (f32, bool, bool, bool) {
    match kind {
        Kind::Heading(1) => (1.3, true, false, true),
        Kind::Heading(2) => (1.2, true, false, false),
        Kind::Heading(3) => (1.1, true, true, false),
        Kind::Heading(_) => (1.0, false, true, true),
        _ => (1.0, false, false, false),
    }
}

fn build_job(p: &Para, size: f32, wrap: f32) -> LayoutJob {
    let (mult, hb, hi, hu) = heading_style(p.kind);
    let fsize = size * mult;
    let mut job = LayoutJob::default();
    job.wrap.max_width = wrap;
    let mut add = |text: &str, bold: bool, italic: bool, underline: bool, mono: bool| {
        let color = if bold { BOLD } else { TEXT };
        let family = if mono {
            FontFamily::Monospace
        } else {
            FontFamily::Proportional
        };
        job.append(
            text,
            0.0,
            TextFormat {
                font_id: FontId::new(fsize, family),
                color,
                italics: italic,
                underline: if underline {
                    Stroke::new((fsize * 0.06).max(1.0), color)
                } else {
                    Stroke::NONE
                },
                line_height: Some(fsize * LINE_HEIGHT),
                ..Default::default()
            },
        );
    };
    if !p.marker.is_empty() {
        add(&p.marker, false, false, false, false);
    }
    for r in &p.runs {
        add(
            &r.text,
            r.bold || hb,
            r.italic || hi,
            hu,
            r.code || p.kind == Kind::Code,
        );
    }
    job
}

struct Slot {
    y: f32,                            // document coordinate of the block's top
    h: f32,                            // estimated until the block is laid out for real, then exact
    gap: f32,                          // space after the block
    galley: Option<Arc<egui::Galley>>, // only kept for blocks near the view
}

#[derive(Default, Clone, Copy)]
struct Geo {
    size: f32,
    col_w: f32,
    col_left: f32,
}

/// Snap the font size to a coarser ladder at large sizes so zooming does not
/// fill egui's glyph atlas with hundreds of nearly identical sizes.
fn quantize(size: f32) -> f32 {
    let s = size.round().max(1.0);
    if s < 40.0 {
        s
    } else if s < 80.0 {
        (s / 2.0).round() * 2.0
    } else {
        (s / 4.0).round() * 4.0
    }
}

/// Glyph advances are measured once at a reference size and scaled, so
/// estimating the height of the whole document costs no glyph rasterizing.
const REF_SIZE: f32 = 32.0;

#[derive(Default)]
struct EmCache {
    map: HashMap<(bool, char), f32>,
}

impl EmCache {
    fn get(&mut self, ctx: &egui::Context, ch: char, mono: bool) -> f32 {
        *self.map.entry((mono, ch)).or_insert_with(|| {
            let fam = if mono {
                FontFamily::Monospace
            } else {
                FontFamily::Proportional
            };
            ctx.fonts(|f| f.glyph_width(&FontId::new(REF_SIZE, fam), ch)) / REF_SIZE
        })
    }
}

/// Greedy word-wrap line counter used for height estimates.
struct Wrap {
    wrap: f32,
    lines: f32,
    line_w: f32,
    word_w: f32,
    space: f32,
}

impl Wrap {
    fn end_word(&mut self) {
        if self.word_w <= 0.0 {
            return;
        }
        let need = if self.line_w > 0.0 {
            self.line_w + self.space + self.word_w
        } else {
            self.word_w
        };
        if need <= self.wrap {
            self.line_w = need;
        } else {
            if self.line_w > 0.0 {
                self.lines += 1.0;
            }
            if self.word_w > self.wrap {
                let extra = (self.word_w / self.wrap).ceil() - 1.0;
                self.lines += extra;
                self.line_w = self.word_w - extra * self.wrap;
            } else {
                self.line_w = self.word_w;
            }
        }
        self.word_w = 0.0;
        self.space = 0.0;
    }

    fn feed(&mut self, ch: char, w: f32) {
        if ch == '\n' {
            self.end_word();
            self.lines += 1.0;
            self.line_w = 0.0;
            self.space = 0.0;
        } else if ch.is_whitespace() {
            self.end_word();
            self.space += w;
        } else {
            self.word_w += w;
        }
    }
}

fn estimate_height(p: &Para, size: f32, col_w: f32, em: &mut EmCache, ctx: &egui::Context) -> f32 {
    let (mult, ..) = heading_style(p.kind);
    let fsize = size * mult;
    let wrap = (col_w - p.indent as f32 * INDENT_EM * size).max(50.0);
    let mut w = Wrap {
        wrap,
        lines: 1.0,
        line_w: 0.0,
        word_w: 0.0,
        space: 0.0,
    };
    for ch in p.marker.chars() {
        w.feed(ch, em.get(ctx, ch, false) * fsize);
    }
    for r in &p.runs {
        let mono = r.code || p.kind == Kind::Code;
        for ch in r.text.chars() {
            w.feed(ch, em.get(ctx, ch, mono) * fsize);
        }
    }
    w.end_word();
    w.lines * fsize * LINE_HEIGHT
}

// ============================================================================
// APP
// ============================================================================

#[derive(Clone, Copy, PartialEq)]
enum Mode {
    Prep,
    Scroll,
    Pause,
    Fin,
}

struct App {
    paras: Vec<Para>,
    words: usize,

    mode: Mode,
    edit_speed: bool,
    shift_down: bool,
    font_size: f32,
    wpm: f32,

    pos: f32,     // logical scroll position (points)
    shown: f32,   // displayed position, chases `pos` for smooth glides
    elapsed: f32, // stopwatch seconds
    bright: f32,  // current text brightness (animated)

    slots: Vec<Slot>,
    geo: Geo,
    em: EmCache,
    total_h: f32,
    view_h: f32,
    key: Option<(u32, u32, u32, u32)>,

    fullscreen: bool,
    last_move: Instant,
}

impl App {
    fn new(paras: Vec<Para>, font_size: f32, wpm: f32) -> Self {
        let words = paras
            .iter()
            .filter(|p| p.kind != Kind::Rule)
            .map(|p| p.text().split_whitespace().count())
            .sum();
        Self {
            paras,
            words,
            mode: Mode::Prep,
            edit_speed: false,
            shift_down: false,
            font_size,
            wpm,
            pos: 0.0,
            shown: 0.0,
            elapsed: 0.0,
            bright: 1.0,
            slots: Vec::new(),
            geo: Geo::default(),
            em: EmCache::default(),
            total_h: 0.0,
            view_h: 0.0,
            key: None,
            fullscreen: false,
            last_move: Instant::now(),
        }
    }

    fn max_scroll(&self) -> f32 {
        (self.total_h - self.view_h).max(0.0)
    }

    /// Points per second.  WPM is constant over the whole document.
    fn speed(&self) -> f32 {
        if self.words == 0 || self.total_h <= 0.0 {
            0.0
        } else {
            self.wpm / 60.0 * self.total_h / self.words as f32
        }
    }

    fn enter_prep(&mut self) {
        self.mode = Mode::Prep;
        self.pos = 0.0;
        self.elapsed = 0.0;
    }

    fn enter_fin(&mut self) {
        self.mode = Mode::Fin;
        self.pos = self.max_scroll();
    }

    fn jump(&mut self, dir: f32) {
        let target = self.pos + dir * self.view_h * 0.5;
        if dir > 0.0 && target >= self.max_scroll() {
            self.enter_fin();
        } else if dir < 0.0 && target <= 0.0 {
            self.enter_prep();
        } else {
            self.pos = target;
        }
    }

    fn click_forward(&mut self) {
        match self.mode {
            Mode::Prep => self.mode = Mode::Scroll,
            Mode::Scroll | Mode::Pause => self.jump(1.0),
            Mode::Fin => self.enter_prep(),
        }
    }

    fn click_back(&mut self) {
        match self.mode {
            Mode::Prep => {}
            Mode::Scroll | Mode::Pause => self.jump(-1.0),
            Mode::Fin => {
                self.mode = Mode::Scroll;
                self.pos = (self.max_scroll() - self.view_h * 0.5).max(0.0);
            }
        }
    }

    fn handle_input(&mut self, ctx: &egui::Context) {
        let (
            click_l,
            click_r,
            middle,
            wheel,
            quit,
            pause,
            restart,
            full,
            moved,
            enter,
            back,
            plus,
            minus,
            shift,
            h,
            j,
            k,
            l,
            left,
            down,
            up,
            right,
        ) = ctx.input(|i| {
            (
                i.pointer.button_pressed(PointerButton::Primary),
                i.pointer.button_pressed(PointerButton::Secondary),
                i.pointer.button_pressed(PointerButton::Middle),
                i.raw_scroll_delta.y,
                i.key_pressed(Key::Escape) || i.key_pressed(Key::Q),
                i.key_pressed(Key::P) || i.key_pressed(Key::Space),
                i.key_pressed(Key::R),
                i.key_pressed(Key::F),
                i.pointer.delta() != egui::Vec2::ZERO,
                i.key_pressed(Key::Enter),
                i.key_pressed(Key::Backspace),
                i.key_pressed(Key::Plus) || i.key_pressed(Key::Equals),
                i.key_pressed(Key::Minus),
                i.modifiers.shift,
                i.key_pressed(Key::H),
                i.key_pressed(Key::J),
                i.key_pressed(Key::K),
                i.key_pressed(Key::L),
                i.key_pressed(Key::ArrowLeft),
                i.key_pressed(Key::ArrowDown),
                i.key_pressed(Key::ArrowUp),
                i.key_pressed(Key::ArrowRight),
            )
        });
        if moved || click_l || click_r || middle {
            self.last_move = Instant::now();
        }
        // Enter / Backspace act exactly like left / right click.
        let go_forward = click_l || enter || l || j || right || down;
        let go_backward = click_r || back || h || k || left || up;
        if quit {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
        if full {
            self.fullscreen = !self.fullscreen;
            ctx.send_viewport_cmd(egui::ViewportCommand::Fullscreen(self.fullscreen));
        }
        if restart {
            self.enter_prep();
        }
        if pause {
            match self.mode {
                Mode::Scroll => self.mode = Mode::Pause,
                Mode::Pause => self.mode = Mode::Scroll,
                _ => {}
            }
        }
        if middle {
            self.edit_speed = !self.edit_speed;
        }
        // Holding Shift is EDIT SPEED: keydown enters it, keyup leaves it.
        if shift != self.shift_down {
            self.shift_down = shift;
            self.edit_speed = shift;
        }
        if go_forward {
            self.click_forward();
        }
        if go_backward {
            self.click_back();
        }
        // Wheel up / plus = +1 notch, wheel down / minus = -1 notch.
        let notches =
            wheel / WHEEL_UNIT + if plus { 1.0 } else { 0.0 } - if minus { 1.0 } else { 0.0 };
        if notches != 0.0 {
            if self.edit_speed {
                self.wpm = (self.wpm + notches * WPM_STEP_PER_NOTCH).clamp(MIN_WPM, MAX_WPM);
            } else {
                self.font_size = (self.font_size + notches * FONT_STEP_PER_NOTCH)
                    .clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
            }
        }
    }

    /// Re-estimate block heights when the font size, column width or DPI
    /// changes.  Nothing is laid out for real here; see `layout_visible`.
    fn update_geometry(&mut self, ctx: &egui::Context, text_rect: Rect) {
        let size = quantize(self.font_size);
        let ppp = ctx.pixels_per_point();
        let char_w = self.em.get(ctx, 'n', false) * size;
        let col_w = (text_rect.width() - 2.0 * SIDE_MARGIN)
            .min(MAX_COLUMN_CHARS * char_w)
            .max(100.0);
        let col_left = text_rect.left() + (text_rect.width() - col_w) / 2.0;
        let key = (
            size.to_bits(),
            col_w.round().to_bits(),
            col_left.round().to_bits(),
            ppp.to_bits(),
        );
        if self.key == Some(key) {
            return;
        }
        self.key = Some(key);
        self.geo = Geo {
            size,
            col_w,
            col_left,
        };

        let mut slots = Vec::with_capacity(self.paras.len());
        let (mut y, mut last_gap) = (0.0, 0.0);
        for p in &self.paras {
            let h = estimate_height(p, size, col_w, &mut self.em, ctx);
            let gap = p.gap * size;
            slots.push(Slot {
                y,
                h,
                gap,
                galley: None,
            });
            y += h + gap;
            last_gap = gap;
        }
        let new_total = (y - last_gap).max(0.0);

        // Keep the same spot in the document when the total height changes.
        if self.total_h > 0.0 && new_total > 0.0 {
            let r = new_total / self.total_h;
            self.pos *= r;
            self.shown *= r;
        }
        self.total_h = new_total;
        self.slots = slots;
    }

    /// Lay out (for real) only the blocks near what is on screen, swap their
    /// estimated heights for exact ones, and drop galleys far from the view.
    fn layout_visible(&mut self, ctx: &egui::Context) {
        let view = self.view_h;
        let ranges = [
            (self.shown - view * 0.25, self.shown + view * 1.25),
            (self.pos - view * 0.25, self.pos + view * 1.25),
        ];
        let keep = view * 2.0;
        let geo = self.geo;
        let anchor = self.pos;
        let mut shift = 0.0;
        let (mut y, mut last_gap) = (0.0, 0.0);
        for (p, slot) in self.paras.iter().zip(self.slots.iter_mut()) {
            slot.y = y;
            let (top, bot) = (y, y + slot.h);
            if ranges.iter().any(|&(lo, hi)| bot >= lo && top <= hi) {
                if slot.galley.is_none() {
                    let indent = p.indent as f32 * INDENT_EM * geo.size;
                    let wrap = (geo.col_w - indent).max(50.0);
                    let g = ctx.fonts(|f| f.layout_job(build_job(p, geo.size, wrap)));
                    let h = g.size().y;
                    if (h - slot.h).abs() > 0.01 {
                        // A block above the reading position changed height:
                        // shift the position so the text does not jump.
                        if bot <= anchor {
                            shift += h - slot.h;
                        }
                        slot.h = h;
                    }
                    slot.galley = Some(g);
                }
            } else if ranges
                .iter()
                .all(|&(lo, hi)| bot < lo - keep || top > hi + keep)
            {
                slot.galley = None;
            }
            y += slot.h + slot.gap;
            last_gap = slot.gap;
        }
        self.total_h = (y - last_gap).max(0.0);
        self.pos += shift;
        self.shown += shift;
    }

    fn step(&mut self, dt: f32) {
        let max = self.max_scroll();
        if self.mode == Mode::Scroll {
            self.pos += self.speed() * dt;
            self.elapsed += dt;
            if self.pos >= max {
                self.enter_fin();
            }
        }
        if self.mode == Mode::Fin {
            self.pos = max;
        }
        self.pos = self.pos.clamp(0.0, max);

        let k = 1.0 - (-GLIDE_RATE * dt).exp();
        self.shown += (self.pos - self.shown) * k;
        if (self.pos - self.shown).abs() < 0.25 {
            self.shown = self.pos;
        }

        let target = self.target_brightness();
        let k = 1.0 - (-DIM_RATE * dt).exp();
        self.bright += (target - self.bright) * k;
        if (target - self.bright).abs() < 0.005 {
            self.bright = target;
        }
    }

    fn target_brightness(&self) -> f32 {
        match self.mode {
            Mode::Pause => PAUSE_BRIGHTNESS,
            Mode::Fin => FIN_BRIGHTNESS,
            _ => 1.0,
        }
    }

    fn draw(&self, ui: &egui::Ui, text_rect: Rect, hud_rect: Rect) {
        let painter = ui.painter();

        // Document.
        let tp = painter.with_clip_rect(text_rect);
        for (p, slot) in self.paras.iter().zip(&self.slots) {
            let Some(g) = &slot.galley else { continue };
            let y = text_rect.top() + slot.y - self.shown;
            if y + slot.h < text_rect.top() {
                continue;
            }
            if y > text_rect.bottom() {
                break;
            }
            let mut x = self.geo.col_left + p.indent as f32 * INDENT_EM * self.geo.size;
            if p.kind == Kind::Rule {
                x = self.geo.col_left + (self.geo.col_w - g.size().x) / 2.0;
            }
            tp.galley(egui::pos2(x, y), g.clone(), TEXT);
        }
        if self.bright < 0.999 {
            let alpha = ((1.0 - self.bright) * 255.0) as u8;
            tp.rect_filled(text_rect, 0.0, Color32::from_black_alpha(alpha));
        }

        // HUD (never dimmed).
        let max = self.max_scroll();
        let speed = self.speed();
        let remaining = if speed > 0.0 {
            (max - self.pos).max(0.0) / speed
        } else {
            0.0
        };
        let total = self.elapsed + remaining;
        let font = FontId::monospace(HUD_FONT_SIZE);
        let top = hud_rect.top() + 6.0;
        painter.text(
            egui::pos2(hud_rect.left() + SIDE_MARGIN, top),
            Align2::LEFT_TOP,
            format!("{:.0} WPM", self.wpm),
            font.clone(),
            HUD,
        );
        painter.text(
            egui::pos2(hud_rect.right() - SIDE_MARGIN, top),
            Align2::RIGHT_TOP,
            format!("{} / {}", fmt_time(self.elapsed), fmt_time(total)),
            font,
            HUD,
        );
        let bar = Rect::from_min_size(
            egui::pos2(
                hud_rect.left() + SIDE_MARGIN,
                hud_rect.bottom() - BAR_HEIGHT - 10.0,
            ),
            egui::vec2(hud_rect.width() - 2.0 * SIDE_MARGIN, BAR_HEIGHT),
        );
        painter.rect_filled(bar, 0.0, BAR_TRACK);
        let frac = if max > 0.0 {
            (self.pos / max).clamp(0.0, 1.0)
        } else {
            0.0
        };
        painter.rect_filled(
            Rect::from_min_size(bar.min, egui::vec2(bar.width() * frac, BAR_HEIGHT)),
            0.0,
            BAR_FILL,
        );
    }
}

fn fmt_time(secs: f32) -> String {
    let s = secs.max(0.0) as u64;
    let (h, m, s) = (s / 3600, (s % 3600) / 60, s % 60);
    if h > 0 {
        format!("{}:{:02}:{:02}", h, m, s)
    } else {
        format!("{}:{:02}", m, s)
    }
}

impl eframe::App for App {
    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0, 0.0, 0.0, 1.0]
    }

    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        let dt = ctx.input(|i| i.stable_dt).min(0.1);

        let screen = ctx.screen_rect();
        let text_rect = Rect::from_min_max(
            screen.min,
            egui::pos2(screen.right(), screen.bottom() - HUD_HEIGHT),
        );
        let hud_rect = Rect::from_min_max(
            egui::pos2(screen.left(), screen.bottom() - HUD_HEIGHT),
            screen.max,
        );
        self.view_h = text_rect.height();

        self.handle_input(ctx);
        self.update_geometry(ctx, text_rect);
        self.step(dt);
        self.layout_visible(ctx);

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG))
            .show(ctx, |ui| self.draw(ui, text_rect, hud_rect));

        if self.last_move.elapsed().as_secs_f32() > CURSOR_HIDE_SECS {
            ctx.set_cursor_icon(egui::CursorIcon::None);
        }

        let animating = self.mode == Mode::Scroll
            || (self.pos - self.shown).abs() > 0.25
            || (self.target_brightness() - self.bright).abs() > 0.005;
        if animating {
            ctx.request_repaint();
        } else {
            ctx.request_repaint_after(Duration::from_millis(250));
        }
    }
}

// ============================================================================
// CLI
// ============================================================================

const USAGE: &str = "Usage: kaukana FILE [--font-size SIZE] [--wpm RATE]";

fn die(msg: &str) -> ! {
    eprintln!("kaukana: {}\n{}", msg, USAGE);
    std::process::exit(2);
}

fn parse_args() -> (String, f32, f32) {
    let mut file: Option<String> = None;
    let mut font_size = DEFAULT_FONT_SIZE;
    let mut wpm = DEFAULT_WPM;

    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        let (name, inline) = match arg.split_once('=') {
            Some((n, v)) if n.starts_with("--") => (n.to_owned(), Some(v.to_owned())),
            _ => (arg.clone(), None),
        };
        match name.as_str() {
            "-h" | "--help" => {
                println!("{}", USAGE);
                std::process::exit(0);
            }
            "--font-size" | "--wpm" => {
                let v = inline
                    .or_else(|| args.next())
                    .unwrap_or_else(|| die(&format!("{} needs a value", name)));
                let n: f32 = v
                    .parse()
                    .ok()
                    .filter(|n: &f32| n.is_finite() && *n > 0.0)
                    .unwrap_or_else(|| die(&format!("invalid value for {}: {}", name, v)));
                if name == "--wpm" {
                    wpm = n;
                } else {
                    font_size = n;
                }
            }
            _ if name.starts_with('-') && name.len() > 1 => {
                die(&format!("unknown option: {}", name))
            }
            _ => {
                if file.is_some() {
                    die("only one FILE may be given");
                }
                file = Some(arg);
            }
        }
    }
    let file = file.unwrap_or_else(|| die("missing FILE"));
    (
        file,
        font_size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE),
        wpm.clamp(MIN_WPM, MAX_WPM),
    )
}

fn main() -> eframe::Result<()> {
    let (path, font_size, wpm) = parse_args();
    let bytes = std::fs::read(&path).unwrap_or_else(|e| {
        eprintln!("kaukana: cannot read {}: {}", path, e);
        std::process::exit(1);
    });
    let src = String::from_utf8_lossy(&bytes);
    let paras = parse_markdown(&src);

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("kaukana")
            .with_app_id("kaukana")
            .with_inner_size([1100.0, 700.0]),
        ..Default::default()
    };
    eframe::run_native(
        "kaukana",
        options,
        Box::new(move |cc| {
            setup_fonts(&cc.egui_ctx);
            Ok(Box::new(App::new(paras, font_size, wpm)))
        }),
    )
}
