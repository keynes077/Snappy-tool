//! The welcome animation. A window of its own on a thread of its own, above everything on the main
//! screen. Clicks go through it, it never takes the keyboard, and it closes itself.
use crate::sound;
use smooth_core::config::General;
use smooth_platform::{stats, util};
use std::sync::mpsc::{channel, Receiver};
use std::time::{Duration, Instant};
use windows::core::{w, Interface, Result, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct2D::Common::*;
use windows::Win32::Graphics::Direct2D::*;
use windows::Win32::Graphics::DirectWrite::*;
use windows::Win32::Graphics::Dxgi::Common::DXGI_FORMAT_B8G8R8A8_UNORM;
use windows::Win32::Graphics::Dxgi::*;
use windows::Win32::Graphics::Gdi::{CreateRoundRectRgn, SetWindowRgn};
use windows::Win32::Media::Audio::{PlaySoundW, SND_ASYNC, SND_MEMORY, SND_NODEFAULT, SND_SYSTEM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::HKEY_LOCAL_MACHINE;
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows_numerics::Vector2;

/// Seconds.
const LENGTH: f32 = 7.6;
const LEAVING: f32 = 0.8;
const LEAVING_SKIPPED: f32 = 0.25;
/// Who is welcomed when the settings give no name.
const NAME: &str = "Keynes";

const BACKGROUND: u32 = 0xF4F8FF;
const BLUE: u32 = 0x398BFF;
const LIGHT: u32 = 0x75B7FF;
const SOFT: u32 = 0xDCEBFF;
const TEXT: u32 = 0x172B4D;
const QUIET: u32 = 0x70839F;
const WHITE: u32 = 0xFFFFFF;
const BORDER: u32 = 0xD9E7FA;

fn color(rgb: u32, a: f32) -> D2D1_COLOR_F {
    let part = |shift: u32| (rgb >> shift & 0xFF) as f32 / 255.0;
    D2D1_COLOR_F { r: part(16), g: part(8), b: part(0), a }
}

/// How far `t` is from `from` to `to`, 0 to 1, starting and ending gently.
fn phase(t: f32, from: f32, to: f32) -> f32 {
    let x = ((t - from) / (to - from)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// How solid the whole window is. `leave` is when it began to go, and how long that takes.
fn solid(t: f32, leave: (f32, f32)) -> f32 {
    phase(t, 0.0, 0.5) * (1.0 - phase(t, leave.0, leave.0 + leave.1))
}

/// The colour `x` of the way from one to the other.
fn mix(a: u32, b: u32, x: f32) -> u32 {
    let part = |shift: u32| (((a >> shift & 0xFF) as f32 * (1.0 - x) + (b >> shift & 0xFF) as f32 * x) as u32) << shift;
    part(16) | part(8) | part(0)
}

/// A round light that fades to nothing, as premultiplied BGRA.
const LIGHT_SIZE: u32 = 256;
fn light(rgb: u32) -> Vec<u8> {
    let half = LIGHT_SIZE as f32 / 2.0;
    (0..LIGHT_SIZE * LIGHT_SIZE)
        .flat_map(|i| {
            let (x, y) = ((i % LIGHT_SIZE) as f32 + 0.5 - half, (i / LIGHT_SIZE) as f32 + 0.5 - half);
            let a = (1.0 - (x * x + y * y).sqrt() / half).max(0.0);
            let a = a * a * (3.0 - 2.0 * a);
            let c = |shift: u32| ((rgb >> shift & 0xFF) as f32 * a) as u8;
            [c(0), c(8), c(16), (a * 255.0) as u8]
        })
        .collect()
}

fn welcomed(name: &str) -> String {
    let name = name.trim();
    let name = if name.is_empty() { NAME } else { name };
    name.chars().take(24).collect::<String>().to_uppercase()
}

/// What one card says: a large value and a line under it.
#[derive(Clone, Default)]
struct Card {
    value: String,
    detail: String,
}
impl Card {
    fn new(value: impl Into<String>, detail: impl Into<String>) -> Card {
        Card { value: value.into(), detail: detail.into() }
    }
    fn unknown() -> Card {
        Card::new("—", "Not available")
    }
}

const GIB: f64 = 1_073_741_824.0;

fn gpu() -> Card {
    let found = (|| unsafe {
        let factory: IDXGIFactory1 = CreateDXGIFactory1().ok()?;
        (0..)
            .map_while(|i| factory.EnumAdapters1(i).ok())
            .filter_map(|a| a.GetDesc1().ok())
            .filter(|d| d.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 == 0 && d.VendorId != 0x1414)
            .max_by_key(|d| d.DedicatedVideoMemory)
    })();
    match found {
        // Integrated graphics have next to no memory of their own; a number would mislead.
        Some(d) => {
            let own = d.DedicatedVideoMemory as f64 / GIB;
            Card::new(if own >= 1.0 { format!("{own:.0} GB") } else { "Shared".into() }, util::text(&d.Description))
        }
        None => Card::unknown(),
    }
}

/// CPU, RAM, GPU, storage: only what Windows really says, read off the drawing thread.
fn measure() -> Receiver<[Card; 4]> {
    let (tx, rx) = channel();
    util::thread("intro-stats", move || {
        let mut sampler = stats::Sampler::default();
        sampler.sample();
        // The load is the average between two readings, so give it something to average over.
        std::thread::sleep(Duration::from_millis(3000));
        let s = sampler.sample();
        let processor = util::reg_text(HKEY_LOCAL_MACHINE, r"HARDWARE\DESCRIPTION\System\CentralProcessor\0", "ProcessorNameString").unwrap_or_default();
        let cpu = if s.cpu.is_finite() && s.cpu >= 0.0 && !processor.trim().is_empty() { Card::new(format!("{:.0}%", s.cpu * 100.0), processor.trim()) } else { Card::unknown() };
        let ram = if s.mem_total > 0 { Card::new(format!("{:.1} GB", s.mem_used as f64 / GIB), format!("of {:.1} GB in use", s.mem_total as f64 / GIB)) } else { Card::unknown() };
        let system = std::env::var("SystemDrive").ok().and_then(|d| d.chars().next()).unwrap_or('C').to_ascii_uppercase();
        let storage = s
            .disks
            .iter()
            .find(|d| d.letter == system)
            .map_or_else(Card::unknown, |d| Card::new(format!("{:.0} GB", d.free as f64 / GIB), format!("free of {:.0} GB on {system}:", d.total as f64 / GIB)));
        let _ = tx.send([cpu, ram, gpu(), storage]);
    });
    rx
}

/// `asked` is somebody wanting to see it: then it plays even where Windows shows no animations.
pub fn play(general: &General, asked: bool) {
    let mut moving = windows::core::BOOL(1);
    let _ = unsafe { SystemParametersInfoW(SPI_GETCLIENTAREAANIMATION, 0, Some(&mut moving as *mut _ as *mut _), Default::default()) };
    if !moving.as_bool() && !asked {
        return;
    }
    // One at a time, however often it is asked for. The handle stays until the process ends or we close it.
    let Ok(one) = (unsafe { CreateMutexW(None, false, w!("Local\\SmoothIntro")) }) else { return };
    if unsafe { GetLastError() } != ERROR_ALREADY_EXISTS {
        let wave = general.startup_sound.then(sound::wav);
        if let Some(w) = &wave {
            // With SND_MEMORY the "name" is the file itself. It must live while it plays.
            let _ = unsafe { PlaySoundW(PCWSTR(w.as_ptr().cast()), None, SND_MEMORY | SND_ASYNC | SND_NODEFAULT | SND_SYSTEM) };
        }
        // Decoration only: whatever goes wrong, there is nothing to tell but the log.
        if let Err(e) = unsafe { show(general.animation_skip, &welcomed(&general.name)) } {
            eprintln!("welcome animation: {e}");
        }
        let _ = unsafe { PlaySoundW(PCWSTR::null(), None, SND_ASYNC) };
    }
    let _ = unsafe { CloseHandle(one) };
}

/// Our own lines, so there is nobody to misquote.
const QUOTES: [&str; 12] = [
    "Small steps still move the map.",
    "Start before you feel ready.",
    "Make today’s version better than yesterday’s.",
    "Focus is a superpower. Use it.",
    "Every expert once pressed Start for the first time.",
    "Play hard. Rest well. Come back sharper.",
    "Your next level is one attempt away.",
    "Calm mind, quick hands.",
    "Build something you are proud of.",
    "Lose the round, keep the lesson.",
    "Quiet progress is still progress.",
    "Today is an open world.",
];
/// How long the card stays, in seconds.
const CARD: f32 = 5.0;

fn quote(seed: u128) -> &'static str {
    QUOTES[(seed % QUOTES.len() as u128) as usize]
}

/// A little card with a quote near the top of the main screen. Clicks go through it.
pub fn card() {
    let seed = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
    if let Err(e) = unsafe { show_card(quote(seed)) } {
        eprintln!("start quote: {e}");
    }
}

unsafe fn show_card(line: &str) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("SmoothQuote");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let s = sh as f32 / 1080.0;
        let (wide, high) = ((680.0 * s) as i32, (76.0 * s) as i32);
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = Window(CreateWindowExW(style, class, w!("Snappy quote"), WS_POPUP, (sw - wide) / 2, (64.0 * s) as i32, wide, high, None, None, Some(instance.into()), None)?);
        SetLayeredWindowAttributes(window.0, COLORREF(0), 0, LWA_ALPHA)?;
        // The window takes over the shape and frees it.
        SetWindowRgn(window.0, Some(CreateRoundRectRgn(0, 0, wide + 1, high + 1, high / 2, high / 2)), false);
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);

        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        let target = factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES { dpiX: 96.0, dpiY: 96.0, ..Default::default() },
            &D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: window.0, pixelSize: D2D_SIZE_U { width: wide as u32, height: high as u32 }, presentOptions: D2D1_PRESENT_OPTIONS_NONE },
        )?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let pen = Pen { brush: target.CreateSolidColorBrush(&color(BLUE, 1.0), None)?, family: family(&write), write, s, middle: (wide as f32 / 2.0, high as f32 / 2.0), target };
        let font = pen.font(22.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;

        let since = Instant::now();
        loop {
            let t = since.elapsed().as_secs_f32();
            if t >= CARD {
                return Ok(());
            }
            let mut m = MSG::default();
            while PeekMessageW(&mut m, Some(window.0), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            pen.target.BeginDraw();
            pen.target.Clear(Some(&color(BACKGROUND, 1.0)));
            pen.fill(-320.0, 0.0, 6.0, 36.0, 3.0, BLUE, 1.0);
            pen.words(line, &font, 10.0, 0.0, 620.0, TEXT, 1.0);
            pen.target.EndDraw(None, None)?;
            SetLayeredWindowAttributes(window.0, COLORREF(0), (solid(t, (CARD - LEAVING, LEAVING)) * 245.0) as u8, LWA_ALPHA)?;
            std::thread::sleep(Duration::from_millis(16));
        }
    }
}

unsafe extern "system" fn proc(h: HWND, m: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe { DefWindowProcW(h, m, w, l) }
}

struct Window(HWND);
impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

unsafe fn show(can_skip: bool, name: &str) -> Result<()> {
    unsafe {
        let instance = GetModuleHandleW(None)?;
        let class = w!("SmoothIntro");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(proc), hInstance: instance.into(), lpszClassName: class, ..Default::default() });
        let (sw, sh) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
        let style = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE;
        let window = Window(CreateWindowExW(style, class, w!("Snappy welcome"), WS_POPUP, 0, 0, sw, sh, None, None, Some(instance.into()), None)?);
        SetLayeredWindowAttributes(window.0, COLORREF(0), 0, LWA_ALPHA)?;
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        frames(window.0, (sw as u32, sh as u32), can_skip, name)
    }
}

/// The drawing tools, in units of a 1080-high screen around its middle.
struct Pen {
    target: ID2D1HwndRenderTarget,
    brush: ID2D1SolidColorBrush,
    write: IDWriteFactory,
    family: PCWSTR,
    s: f32,
    middle: (f32, f32),
}
// A place, a size and a colour: a struct for each call would say less.
#[allow(clippy::too_many_arguments)]
impl Pen {
    fn at(&self, x: f32, y: f32) -> Vector2 {
        Vector2 { X: self.middle.0 + x * self.s, Y: self.middle.1 + y * self.s }
    }
    fn rect(&self, x: f32, y: f32, w: f32, h: f32) -> D2D_RECT_F {
        let (a, b) = (self.at(x - w / 2.0, y - h / 2.0), self.at(x + w / 2.0, y + h / 2.0));
        D2D_RECT_F { left: a.X, top: a.Y, right: b.X, bottom: b.Y }
    }
    fn solid(&self, rgb: u32, a: f32) -> &ID2D1SolidColorBrush {
        unsafe { self.brush.SetColor(&color(rgb, a)) };
        &self.brush
    }
    fn round(&self, x: f32, y: f32, w: f32, h: f32, r: f32) -> D2D1_ROUNDED_RECT {
        D2D1_ROUNDED_RECT { rect: self.rect(x, y, w, h), radiusX: r * self.s, radiusY: r * self.s }
    }
    fn fill(&self, x: f32, y: f32, w: f32, h: f32, r: f32, rgb: u32, a: f32) {
        unsafe { self.target.FillRoundedRectangle(&self.round(x, y, w, h, r), self.solid(rgb, a)) };
    }
    /// One centred line that ends in "…" where it does not fit.
    fn font(&self, px: f32, weight: DWRITE_FONT_WEIGHT) -> Result<IDWriteTextFormat> {
        unsafe {
            let f = self.write.CreateTextFormat(self.family, None, weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL, px * self.s, w!("en-us"))?;
            f.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            f.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            f.SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP)?;
            let dots = self.write.CreateEllipsisTrimmingSign(&f)?;
            f.SetTrimming(&DWRITE_TRIMMING { granularity: DWRITE_TRIMMING_GRANULARITY_CHARACTER, ..Default::default() }, &dots)?;
            Ok(f)
        }
    }
    fn text(&self, text: &str, font: &IDWriteTextFormat, at: D2D_RECT_F, brush: &ID2D1Brush) {
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe { self.target.DrawText(&text, font, &at, brush, D2D1_DRAW_TEXT_OPTIONS_CLIP, DWRITE_MEASURING_MODE_NATURAL) };
    }
    fn words(&self, text: &str, font: &IDWriteTextFormat, x: f32, y: f32, w: f32, rgb: u32, a: f32) {
        if a > 0.0 {
            self.text(text, font, self.rect(x, y, w, font_box(font)), self.solid(rgb, a));
        }
    }
}
// A place, a size and a colour: a struct for each call would say less.
#[allow(clippy::too_many_arguments)]
impl Pen {
    /// Like `words`, with air between the letters.
    fn tracked(&self, text: &str, font: &IDWriteTextFormat, x: f32, y: f32, w: f32, rgb: u32, a: f32) {
        if a <= 0.0 {
            return;
        }
        let at = self.rect(x, y, w, font_box(font));
        let text: Vec<u16> = text.encode_utf16().collect();
        unsafe {
            let Ok(layout) = self.write.CreateTextLayout(&text, font, at.right - at.left, at.bottom - at.top) else { return };
            // Where this is not to be had, the letters simply stand closer together.
            if let Ok(spacing) = layout.cast::<IDWriteTextLayout1>() {
                let all = DWRITE_TEXT_RANGE { startPosition: 0, length: text.len() as u32 };
                let _ = spacing.SetCharacterSpacing(0.0, font.GetFontSize() * 0.22, 0.0, all);
            }
            self.target.DrawTextLayout(Vector2 { X: at.left, Y: at.top }, &layout, self.solid(rgb, a), D2D1_DRAW_TEXT_OPTIONS_CLIP);
        }
    }
}
fn font_box(f: &IDWriteTextFormat) -> f32 {
    // In screen pixels; twice the size is room enough for any script.
    unsafe { f.GetFontSize() * 2.0 }
}

/// The font of Windows 11 where there is one.
fn family(write: &IDWriteFactory) -> PCWSTR {
    let new = w!("Segoe UI Variable Display");
    unsafe {
        let mut fonts = None;
        let (mut index, mut there) = (0, windows::core::BOOL(0));
        if write.GetSystemFontCollection(&mut fonts, false).is_ok() {
            if let Some(f) = fonts {
                let _ = f.FindFamilyName(new, &mut index, &mut there);
            }
        }
        if there.as_bool() {
            new
        } else {
            w!("Segoe UI")
        }
    }
}

unsafe fn frames(h: HWND, size: (u32, u32), can_skip: bool, name: &str) -> Result<()> {
    unsafe {
        let factory: ID2D1Factory = D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, None)?;
        // Drawn by the graphics card, one picture per refresh of the screen.
        let target = factory.CreateHwndRenderTarget(
            &D2D1_RENDER_TARGET_PROPERTIES { dpiX: 96.0, dpiY: 96.0, ..Default::default() },
            &D2D1_HWND_RENDER_TARGET_PROPERTIES { hwnd: h, pixelSize: D2D_SIZE_U { width: size.0, height: size.1 }, presentOptions: D2D1_PRESENT_OPTIONS_NONE },
        )?;
        let write: IDWriteFactory = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
        let (wide, high) = (size.0 as f32, size.1 as f32);
        let s = (high / 1080.0).min(wide / 1200.0);
        let pen = Pen { brush: target.CreateSolidColorBrush(&color(BLUE, 1.0), None)?, family: family(&write), write, s, middle: (wide / 2.0, high / 2.0), target };
        let target = &pen.target;

        let stop = |position, color| D2D1_GRADIENT_STOP { position, color };
        let stops = |a, b| target.CreateGradientStopCollection(&[stop(0.0, a), stop(1.0, b)], D2D1_GAMMA_2_2, D2D1_EXTEND_MODE_CLAMP);
        let linear = |from: Vector2, to: Vector2, a: u32, b: u32| -> Result<ID2D1LinearGradientBrush> {
            target.CreateLinearGradientBrush(&D2D1_LINEAR_GRADIENT_BRUSH_PROPERTIES { startPoint: from, endPoint: to }, None, &stops(color(a, 1.0), color(b, 1.0))?)
        };
        let glow = |rgb: u32| {
            let format = D2D1_PIXEL_FORMAT { format: DXGI_FORMAT_B8G8R8A8_UNORM, alphaMode: D2D1_ALPHA_MODE_PREMULTIPLIED };
            let about = D2D1_BITMAP_PROPERTIES { pixelFormat: format, dpiX: 96.0, dpiY: 96.0 };
            target.CreateBitmap(D2D_SIZE_U { width: LIGHT_SIZE, height: LIGHT_SIZE }, Some(light(rgb).as_ptr().cast()), LIGHT_SIZE * 4, &about)
        };
        let sky = linear(Vector2 { X: 0.0, Y: 0.0 }, Vector2 { X: wide, Y: high }, BACKGROUND, SOFT)?;
        let (blue_light, white_light) = (glow(LIGHT)?, glow(WHITE)?);
        let logo = linear(pen.at(-70.0, -70.0), pen.at(70.0, 70.0), LIGHT, BLUE)?;

        let n = name.chars().count().max(1) as f32;
        let huge = pen.font(160.0 * (9.0 / n).min(1.0), DWRITE_FONT_WEIGHT_BOLD)?;
        let greeting = pen.font(30.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let label = pen.font(20.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let value = pen.font(42.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        let small = pen.font(16.0, DWRITE_FONT_WEIGHT_NORMAL)?;
        let ready = pen.font(30.0, DWRITE_FONT_WEIGHT_SEMI_BOLD)?;
        // As wide as the letters of the name are, more or less.
        let half = (n * 55.0).min(560.0);

        let coming = measure();
        let mut cards: Option<[Card; 4]> = None;

        let since = Instant::now();
        let mut leave = (LENGTH - LEAVING, LEAVING);
        // A button that is down already is not a wish to skip.
        let down = || GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 || GetAsyncKeyState(VK_LBUTTON.0 as i32) < 0;
        let mut was = down();
        loop {
            let frame = Instant::now();
            let t = since.elapsed().as_secs_f32();
            if t >= leave.0 + leave.1 {
                return Ok(());
            }
            let now = down();
            if can_skip && now && !was && t < leave.0 {
                leave = (t, LEAVING_SKIPPED);
                // Skipped means quiet too.
                let _ = PlaySoundW(PCWSTR::null(), None, SND_ASYNC);
            }
            was = now;
            let mut m = MSG::default();
            while PeekMessageW(&mut m, Some(h), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&m);
            }
            cards = cards.or_else(|| coming.try_recv().ok());

            target.BeginDraw();
            target.FillRectangle(&D2D_RECT_F { left: 0.0, top: 0.0, right: wide, bottom: high }, &sky);
            // Two soft lights, wandering slowly.
            for (bitmap, x, y, r, a) in [(&blue_light, -0.28, -0.18, 0.45, 0.55), (&white_light, 0.20, 0.16, 0.45, 0.90), (&blue_light, 0.36, -0.30, 0.32, 0.40)] {
                let cx = wide * (0.5 + x) + (t * 0.5 + x * 9.0).sin() * 40.0 * s;
                let cy = high * (0.5 + y) + (t * 0.4 + y * 9.0).cos() * 30.0 * s;
                let r = wide * r;
                let to = D2D_RECT_F { left: cx - r, top: cy - r, right: cx + r, bottom: cy + r };
                target.DrawBitmap(bitmap, Some(&to), a, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR, None);
            }
            // Particles drifting upwards, over the whole screen.
            for i in 0..48u32 {
                let i = i as f32;
                let x = (i * 0.618_034).fract() * wide;
                let y = ((i * 0.381_97 + i * 0.013).fract() * high - t * (10.0 + i % 6.0 * 5.0) * s).rem_euclid(high);
                let r = (1.5 + i % 3.0) * s;
                target.FillEllipse(&D2D1_ELLIPSE { point: Vector2 { X: x, Y: y }, radiusX: r, radiusY: r }, pen.solid(LIGHT, 0.18 + i % 4.0 * 0.08));
            }

            // Power on: four tiles that settle into a window.
            let logo_out = phase(t, 2.95, 3.35);
            for (i, (dx, dy)) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)].into_iter().enumerate() {
                let come = phase(t, 0.2 + i as f32 * 0.12, 0.9 + i as f32 * 0.12);
                let apart = 30.0 + (1.0 - come) * 26.0;
                logo.SetOpacity(come * (1.0 - logo_out));
                target.FillRoundedRectangle(&pen.round(dx * apart, -80.0 + dy * apart, 54.0, 54.0, 10.0), &logo);
            }

            // Initialization: arcs that go round, and a line that fills.
            let starting = phase(t, 1.4, 1.8) * (1.0 - logo_out);
            if starting > 0.0 {
                for (radius, turn, pieces, width) in [(104.0, 2.2, 26, 3.0), (126.0, -1.5, 16, 2.0)] {
                    for k in 0..pieces {
                        let point = |k: i32| {
                            let a = t * turn + k as f32 * 0.07;
                            pen.at(a.cos() * radius, -80.0 + a.sin() * radius)
                        };
                        for half_turn in [0, 45] {
                            let fade = k as f32 / pieces as f32;
                            let fade = if turn > 0.0 { fade } else { 1.0 - fade };
                            target.DrawLine(point(k + half_turn), point(k + half_turn + 1), pen.solid(BLUE, starting * fade), width * s, None);
                        }
                    }
                }
                pen.tracked("SYSTEM INITIALIZING", &label, 0.0, 90.0, 800.0, TEXT, starting);
                let done = phase(t, 1.6, 3.0);
                pen.fill(0.0, 136.0, 420.0, 6.0, 3.0, BORDER, starting);
                if done > 0.01 {
                    let w = 420.0 * done;
                    pen.fill(-210.0 + w / 2.0, 136.0, w, 12.0, 6.0, LIGHT, 0.22 * starting);
                    pen.fill(-210.0 + w / 2.0, 136.0, w, 6.0, 3.0, BLUE, starting);
                }
            }

            // Welcome: the name in the middle, then up to make room.
            let welcome = phase(t, 3.2, 3.8);
            let up = phase(t, 4.3, 4.95);
            let y = (1.0 - welcome) * 24.0 - up * 210.0;
            pen.tracked("WELCOME BACK", &greeting, 0.0, y - 100.0, 900.0, QUIET, welcome);
            if welcome > 0.0 {
                // Shaded from left to right: the same word in narrow strips, each its own blue.
                const STRIPS: u32 = 24;
                let whole = pen.rect(0.0, y + 20.0, 1180.0, 220.0);
                for i in 0..STRIPS {
                    let edge = |i: u32| match i {
                        0 => whole.left,
                        STRIPS => whole.right,
                        _ => pen.at(-half + 2.0 * half * i as f32 / STRIPS as f32, 0.0).X.round(),
                    };
                    let strip = D2D_RECT_F { left: edge(i), right: edge(i + 1), ..whole };
                    target.PushAxisAlignedClip(&strip, D2D1_ANTIALIAS_MODE_ALIASED);
                    pen.text(name, &huge, whole, pen.solid(mix(BLUE, LIGHT, i as f32 / (STRIPS - 1) as f32), welcome));
                    target.PopAxisAlignedClip();
                }
            }

            // Status: four panes of glass, one after the other.
            for (i, title) in ["CPU", "RAM", "GPU", "STORAGE"].into_iter().enumerate() {
                let shown = phase(t, 4.6 + i as f32 * 0.13, 5.2 + i as f32 * 0.13);
                if shown <= 0.0 {
                    continue;
                }
                let (x, y) = ((i as f32 - 1.5) * 274.0, 50.0 + (1.0 - shown) * 30.0);
                for k in 1..=6 {
                    let grow = k as f32 * 4.0;
                    pen.fill(x, y + 8.0, 250.0 + grow, 160.0 + grow, 20.0 + grow / 2.0, BLUE, 0.014 * shown);
                }
                pen.fill(x, y, 250.0, 160.0, 20.0, WHITE, 0.72 * shown);
                target.DrawRoundedRectangle(&pen.round(x, y, 250.0, 160.0, 20.0), pen.solid(BORDER, shown), 1.5 * s, None);
                let card = cards.as_ref().map_or_else(|| Card::new("…", "Reading"), |c| c[i].clone());
                pen.words(title, &label, x, y - 50.0, 220.0, BLUE, shown);
                pen.words(&card.value, &value, x, y - 2.0, 230.0, TEXT, shown);
                pen.words(&card.detail, &small, x, y + 46.0, 220.0, QUIET, shown);
            }

            // Completion.
            pen.tracked("ALL SYSTEMS ONLINE", &ready, 0.0, 220.0, 1000.0, TEXT, phase(t, 5.7, 6.1));
            let go = phase(t, 6.0, 6.4);
            pen.fill(0.0, 282.0, 240.0, 46.0, 23.0, SOFT, go);
            pen.tracked("READY TO GO", &label, 0.0, 282.0, 240.0, BLUE, go);

            target.EndDraw(None, None)?;

            // The last part fades everything away and the desktop shows through.
            SetLayeredWindowAttributes(h, COLORREF(0), (solid(t, leave) * 255.0) as u8, LWA_ALPHA)?;
            // The bar is topmost too and may have appeared since.
            let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE);
            // Never faster than about 120 a second, should the screen not set the pace.
            if let Some(rest) = Duration::from_millis(8).checked_sub(frame.elapsed()) {
                std::thread::sleep(rest);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn it_fades_in_stays_and_leaves_within_eight_seconds() {
        let whole = (LENGTH - LEAVING, LEAVING);
        assert_eq!((solid(0.0, whole), solid(3.0, whole), solid(LENGTH, whole)), (0.0, 1.0, 0.0));
        assert!((5.0..=8.0).contains(&LENGTH));
    }
    #[test]
    fn skipping_leaves_quickly() {
        assert_eq!(solid(1.0 + LEAVING_SKIPPED, (1.0, LEAVING_SKIPPED)), 0.0);
    }
    #[test]
    fn the_blues_meet_and_the_light_fades_out() {
        assert_eq!((mix(BLUE, LIGHT, 0.0), mix(BLUE, LIGHT, 1.0)), (BLUE, LIGHT));
        let l = light(WHITE);
        let alpha = |x: u32, y: u32| l[((y * LIGHT_SIZE + x) * 4 + 3) as usize];
        assert!(alpha(128, 128) > 250 && alpha(0, 128) == 0 && alpha(0, 0) == 0);
    }
    #[test]
    fn the_name_comes_from_the_settings_or_is_keynes() {
        assert_eq!(welcomed("  "), "KEYNES");
        assert_eq!(welcomed(" Ada "), "ADA");
        assert_eq!(welcomed(&"x".repeat(80)).len(), 24);
    }
}
