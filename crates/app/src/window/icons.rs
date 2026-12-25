//! Pictures that macOS has: its symbols, the icons of apps and files, and small
//! previews of what is in a file.

use std::cell::RefCell;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::mpsc::{Receiver, Sender, channel};

use block2::RcBlock;
use eframe::egui::{
    self, Color32, ColorImage, Context, Pos2, Rect, Response, Sense, TextureHandle, TextureOptions,
    Ui, Vec2, pos2, vec2,
};
use objc2::AnyThread;
use objc2::rc::Retained;
use objc2_app_kit::{
    NSBitmapImageRep, NSDeviceRGBColorSpace, NSFontWeightMedium, NSGraphicsContext, NSImage,
    NSImageInterpolation, NSImageSymbolConfiguration, NSImageSymbolScale, NSWorkspace,
};
use objc2_foundation::{NSError, NSPoint, NSRect, NSSize, NSString, NSURL};
use objc2_quick_look_thumbnailing::{
    QLThumbnailGenerationRequest, QLThumbnailGenerationRequestRepresentationTypes,
    QLThumbnailGenerator, QLThumbnailRepresentation,
};

/// Icons that may be read from the disk in one frame, so that no frame is slow.
const ICONS_A_FRAME: u32 = 6;

type Preview = (PathBuf, Option<ColorImage>);

struct Cache {
    symbols: HashMap<(String, u32), Option<TextureHandle>>,
    files: HashMap<PathBuf, Option<TextureHandle>>,
    /// `None` until the preview came, or if there is none.
    previews: HashMap<PathBuf, Option<TextureHandle>>,
    apps: HashMap<String, Option<PathBuf>>,
    frame: (u64, u32),
    tx: Sender<Preview>,
    rx: Receiver<Preview>,
}

impl Default for Cache {
    fn default() -> Cache {
        let (tx, rx) = channel();
        Cache {
            symbols: HashMap::new(),
            files: HashMap::new(),
            previews: HashMap::new(),
            apps: HashMap::new(),
            frame: (0, 0),
            tx,
            rx,
        }
    }
}

thread_local! {
    /// Only the thread that draws uses it.
    static CACHE: RefCell<Cache> = RefCell::default();
}

/// Draws a picture into pixels with alpha multiplied in.
fn pixels(image: &NSImage, width: usize, height: usize) -> Option<ColorImage> {
    let (w, h) = (width as isize, height as isize);
    // SAFETY: with no planes given, the object makes a buffer of `h * w * 4` bytes.
    let rep = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            std::ptr::null_mut(),
            w,
            h,
            8,
            4,
            true,
            false,
            NSDeviceRGBColorSpace,
            w * 4,
            32,
        )
    }?;
    let context = NSGraphicsContext::graphicsContextWithBitmapImageRep(&rep)?;
    NSGraphicsContext::saveGraphicsState_class();
    NSGraphicsContext::setCurrentContext(Some(&context));
    context.setImageInterpolation(NSImageInterpolation::High);
    image.drawInRect(NSRect::new(
        NSPoint::new(0.0, 0.0),
        NSSize::new(w as f64, h as f64),
    ));
    context.flushGraphics();
    NSGraphicsContext::restoreGraphicsState_class();
    let data = rep.bitmapData();
    if data.is_null() {
        return None;
    }
    // SAFETY: the buffer is as large as asked for above, and `rep` keeps it.
    let bytes = unsafe { std::slice::from_raw_parts(data, width * height * 4) };
    Some(ColorImage::from_rgba_premultiplied([width, height], bytes))
}

/// A symbol as a white shape, to be tinted when it is painted.
fn load_symbol(ctx: &Context, name: &str, points: f32) -> Option<TextureHandle> {
    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(
        &NSString::from_str(name),
        None,
    )?;
    // SAFETY: the weight is a constant of AppKit.
    let weight = unsafe { NSFontWeightMedium };
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight_scale(
        f64::from(points),
        weight,
        NSImageSymbolScale::Medium,
    );
    let image = image.imageWithSymbolConfiguration(&config)?;
    let (size, scale) = (image.size(), f64::from(ctx.pixels_per_point()));
    let side = |points: f64| (points * scale).ceil().max(1.0) as usize;
    let mut picture = pixels(&image, side(size.width), side(size.height))?;
    for p in picture.pixels_mut() {
        *p = Color32::from_white_alpha(p.a());
    }
    Some(ctx.load_texture(name, picture, TextureOptions::LINEAR))
}

/// Paints a symbol of macOS around `center`. `points` is the size of its font.
pub fn paint(ui: &Ui, name: &str, center: Pos2, points: f32, color: Color32) {
    let ctx = ui.ctx();
    let scale = ctx.pixels_per_point();
    let key = (name.to_owned(), (points * scale * 4.0) as u32);
    let texture = CACHE.with_borrow_mut(|c| {
        c.symbols
            .entry(key)
            .or_insert_with(|| {
                let texture = load_symbol(ctx, name, points);
                if texture.is_none() {
                    eprintln!("macOS has no symbol named {name}");
                }
                texture
            })
            .clone()
    });
    let Some(texture) = texture else { return };
    let size = texture.resolution_vec2() / scale;
    // On whole pixels, so that thin lines stay sharp.
    let corner = center - size / 2.0;
    let corner = pos2(
        (corner.x * scale).round() / scale,
        (corner.y * scale).round() / scale,
    );
    image(ui, &texture, Rect::from_min_size(corner, size), color);
}

fn image(ui: &Ui, texture: &TextureHandle, rect: Rect, tint: Color32) {
    let uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
    ui.painter().image(texture.id(), rect, uv, tint);
}

/// A symbol that takes `side` points of the layout.
pub fn symbol(ui: &mut Ui, name: &str, side: f32, points: f32, color: Color32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    paint(ui, name, rect.center(), points, color);
    response
}

/// The icon that Finder shows for an app, a folder or a file.
pub fn paint_file(ui: &Ui, path: &Path, rect: Rect) {
    let ctx = ui.ctx();
    let texture = CACHE.with_borrow_mut(|c| {
        if let Some(known) = c.files.get(path) {
            return known.clone();
        }
        let frame = ctx.cumulative_frame_nr();
        if c.frame.0 != frame {
            c.frame = (frame, 0);
        }
        if c.frame.1 >= ICONS_A_FRAME {
            ctx.request_repaint();
            return None;
        }
        c.frame.1 += 1;
        let name = NSString::from_str(&path.to_string_lossy());
        let icon = NSWorkspace::sharedWorkspace().iconForFile(&name);
        let texture = pixels(&icon, 96, 96).map(|p| {
            ctx.load_texture(
                "icon",
                p,
                TextureOptions::LINEAR.with_mipmap_mode(Some(egui::TextureFilter::Linear)),
            )
        });
        c.files.insert(path.to_owned(), texture.clone());
        texture
    });
    if let Some(texture) = texture {
        image(ui, &texture, rect, Color32::WHITE);
    }
}

pub fn file(ui: &mut Ui, path: &Path, side: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    paint_file(ui, path, rect);
    response
}

/// Where the app with this name is, if it is in one of the usual places.
pub fn app_named(name: &str) -> Option<PathBuf> {
    CACHE.with_borrow_mut(|c| {
        c.apps
            .entry(name.to_owned())
            .or_insert_with(|| {
                let home = crate::paths::home().join("Applications");
                let places = [
                    "/Applications",
                    "/System/Applications",
                    "/Applications/Utilities",
                    "/System/Applications/Utilities",
                    "/System/Library/CoreServices",
                ];
                let file = format!("{name}.app");
                let mut all = places.iter().map(PathBuf::from).chain([home]);
                all.find_map(|p| Some(p.join(&file)).filter(|p| p.exists()))
                    .or_else(|| in_own_folder(name))
            })
            .clone()
    })
}

/// Some makers put an app into a folder with a year in its name.
fn in_own_folder(name: &str) -> Option<PathBuf> {
    let folders = std::fs::read_dir("/Applications").ok()?.flatten();
    let folder = folders.map(|f| f.path()).find(|f| {
        let is_it = f
            .file_name()
            .is_some_and(|n| n.to_string_lossy().starts_with(name));
        is_it && f.is_dir()
    })?;
    if folder.extension().is_some_and(|e| e == "app") {
        return Some(folder);
    }
    let inside = std::fs::read_dir(folder).ok()?.flatten().map(|f| f.path());
    inside.into_iter().find(|p| {
        p.extension().is_some_and(|e| e == "app")
            && p.file_name()
                .is_some_and(|n| n.to_string_lossy().starts_with(name))
    })
}

/// The icon of a program. Those without one get a plain sign.
pub fn paint_program(ui: &Ui, name: &str, path: Option<&Path>, rect: Rect) {
    let app = path
        .filter(|p| p.extension().is_some_and(|e| e == "app"))
        .map(Path::to_owned);
    if let Some(app) = app.or_else(|| app_named(name)) {
        return paint_file(ui, &app, rect);
    }
    let t = super::theme::theme(ui);
    let side = rect.width();
    let chip = rect.shrink(side * 0.09);
    ui.painter().rect_filled(chip, side * 0.2, t.track);
    // macOS keeps its own programs in these places.
    let system = |p: &Path| {
        ["/System", "/usr/libexec", "/usr/sbin"]
            .iter()
            .any(|s| p.starts_with(s))
    };
    let symbol = if path.is_some_and(system) {
        "gearshape.fill"
    } else {
        "terminal.fill"
    };
    paint(ui, symbol, chip.center(), side * 0.42, t.ink2);
}

pub fn program(ui: &mut Ui, name: &str, path: Option<&Path>, side: f32) -> Response {
    let (rect, response) = ui.allocate_exact_size(Vec2::splat(side), Sense::hover());
    paint_program(ui, name, path, rect);
    response
}

/// The app with an identifier such as `com.apple.Safari`.
fn app_with_id(id: &str) -> Option<PathBuf> {
    CACHE.with_borrow_mut(|c| {
        c.apps
            .entry(id.to_owned())
            .or_insert_with(|| {
                let id = NSString::from_str(id);
                let url =
                    NSWorkspace::sharedWorkspace().URLForApplicationWithBundleIdentifier(&id)?;
                Some(PathBuf::from(url.path()?.to_string()))
            })
            .clone()
    })
}

/// Words in the title of a cache, and the app that it belongs to.
const APPS: [(&str, &str); 14] = [
    ("After Effects", "Adobe After Effects"),
    ("Adobe", "Adobe Premiere Pro"),
    ("Google Chrome", "Google Chrome"),
    ("Brave", "Brave Browser"),
    ("Firefox", "Firefox"),
    ("Microsoft Edge", "Microsoft Edge"),
    ("Spotify", "Spotify"),
    ("VS Code", "Visual Studio Code"),
    ("Slack", "Slack"),
    ("Discord", "Discord"),
    ("Xcode", "Xcode"),
    ("Simulator", "Xcode"),
    ("Swift", "Xcode"),
    ("App logs", "Console"),
];

/// Words in a title or a path, and the symbol for that kind of thing.
const KINDS: [(&str, &str); 19] = [
    (".build", "hammer.fill"),
    ("node-gyp", "hammer.fill"),
    ("node_modules", "shippingbox.fill"),
    ("target in", "hammer.fill"),
    ("venv", "shippingbox.fill"),
    ("browsers", "globe"),
    ("huggingface", "brain"),
    ("whisper", "brain"),
    ("torch", "brain"),
    ("Homebrew", "mug.fill"),
    ("go-build", "hammer.fill"),
    ("npm", "shippingbox.fill"),
    ("arn", "shippingbox.fill"),
    ("bun", "shippingbox.fill"),
    ("electron", "shippingbox.fill"),
    (".cache/uv", "shippingbox.fill"),
    ("pip", "shippingbox.fill"),
    (".cargo", "shippingbox.fill"),
    (".next", "hammer.fill"),
];

/// A picture for something to clean: the icon of its app, or a symbol.
pub fn art(ui: &mut Ui, title: &str, path: &Path, side: f32, color: Color32) -> Response {
    let app = APPS
        .iter()
        .find(|(word, _)| title.contains(word))
        .and_then(|(_, app)| app_named(app));
    let last = path.file_name().unwrap_or_default().to_string_lossy();
    // Many caches have the identifier of their app as a name.
    let app = app.or_else(|| app_with_id(&last).filter(|_| last.matches('.').count() >= 2));
    if let Some(app) = app {
        return file(ui, &app, side);
    }
    let whole = path.to_string_lossy();
    let kind = KINDS
        .iter()
        .find(|(word, _)| title.contains(word) || whole.contains(word));
    super::theme::chip(
        ui,
        kind.map_or("folder.fill", |(_, symbol)| symbol),
        color,
        side,
    )
}

/// Asks Quick Look for a small picture of what is in a file. It comes later.
fn ask_preview(ctx: &Context, path: &Path, size: Vec2, tx: Sender<Preview>) {
    let url = NSURL::fileURLWithPath(&NSString::from_str(&path.to_string_lossy()));
    let (ctx, path) = (ctx.clone(), path.to_owned());
    let scale = f64::from(ctx.pixels_per_point());
    // SAFETY: a plain object with the values given here.
    let request = unsafe {
        QLThumbnailGenerationRequest::initWithFileAtURL_size_scale_representationTypes(
            QLThumbnailGenerationRequest::alloc(),
            &url,
            NSSize::new(f64::from(size.x), f64::from(size.y)),
            scale,
            QLThumbnailGenerationRequestRepresentationTypes::Thumbnail,
        )
    };
    let done = RcBlock::new(
        move |found: *mut QLThumbnailRepresentation, _: *mut NSError| {
            // SAFETY: Quick Look passes an object or null, and it lives until the end of this.
            let picture = unsafe { found.as_ref() }.and_then(|found| {
                // SAFETY: reading a finished representation has no conditions.
                let image: Retained<NSImage> = unsafe { found.NSImage() };
                let size = image.size();
                pixels(
                    &image,
                    (size.width * scale) as usize,
                    (size.height * scale) as usize,
                )
            });
            let _ = tx.send((path.clone(), picture));
            ctx.request_repaint();
        },
    );
    // SAFETY: the generator copies the block and calls it once.
    unsafe {
        QLThumbnailGenerator::sharedGenerator()
            .generateBestRepresentationForRequest_completionHandler(&request, &done);
    }
}

/// What is in a file, as a picture that fills `size`. Its icon stands in until
/// the preview comes, and stays if there is none.
pub fn preview(ui: &mut Ui, path: &Path, size: Vec2) -> Response {
    let (rect, response) = ui.allocate_exact_size(size, Sense::hover());
    if !ui.is_rect_visible(rect) {
        return response;
    }
    let ctx = ui.ctx().clone();
    let texture = CACHE.with_borrow_mut(|c| {
        while let Ok((path, picture)) = c.rx.try_recv() {
            let texture = picture.map(|p| ctx.load_texture("preview", p, TextureOptions::LINEAR));
            c.previews.insert(path, texture);
        }
        if let Some(known) = c.previews.get(path) {
            return known.clone();
        }
        c.previews.insert(path.to_owned(), None);
        ask_preview(&ctx, path, size * 1.5, c.tx.clone());
        None
    });
    let t = super::theme::theme(ui);
    ui.painter().rect_filled(rect, 8, t.track);
    if let Some(texture) = texture {
        // The middle of the picture, cut to the shape of the frame.
        let of = texture.resolution_vec2();
        let fit = (rect.width() / of.x).max(rect.height() / of.y);
        let part = vec2(rect.width() / (of.x * fit), rect.height() / (of.y * fit)) / 2.0;
        let middle = pos2(0.5, 0.5);
        let uv = Rect::from_min_max(middle - part, middle + part);
        ui.painter().add(
            egui::epaint::RectShape::filled(rect, 8, Color32::WHITE).with_texture(texture.id(), uv),
        );
    } else {
        let side = rect.height() * 0.72;
        paint_file(
            ui,
            path,
            Rect::from_center_size(rect.center(), Vec2::splat(side)),
        );
    }
    response
}

/// If the person asked macOS for less motion.
pub fn less_motion() -> bool {
    NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion()
}
