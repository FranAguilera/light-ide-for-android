//! Tells the windows of a project's clones and worktrees apart: each branch
//! has a colour and a short label, on the Dock icon and in the toolbar.

/// White text can be read on all of them, and no two are close.
const COLOURS: [(u8, u8, u8); 8] = [
    (214, 84, 52),
    (36, 116, 214),
    (146, 84, 210),
    (196, 52, 118),
    (0, 134, 140),
    (166, 108, 0),
    (52, 138, 62),
    (92, 100, 200),
];

/// Always the same for the same branch.
pub fn colour(branch: &str) -> (u8, u8, u8) {
    let hash = branch.bytes().fold(0xcbf2_9ce4_8422_2325_u64, |h, b| (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3));
    COLOURS[((hash ^ (hash >> 32)) % COLOURS.len() as u64) as usize]
}

/// The most letters that can be read on an icon.
const MOST: usize = 8;

/// The number of the ticket a branch is for, `1336` in `PROJ-1336-dark-theme`,
/// and which part of it where the work is split: `1336-2` in `PROJ-1336-part-2-ui`.
fn ticket(branch: &str) -> Option<String> {
    let words: Vec<&str> = branch.split(['/', '-', '_']).collect();
    let digits = |word: &str| !word.is_empty() && word.chars().all(|c| c.is_ascii_digit());
    let at = (1..words.len()).find(|&i| {
        let (project, number) = (words[i - 1], words[i]);
        project.len() > 1
            && project.chars().all(|c| c.is_ascii_alphabetic())
            && (2..=MOST).contains(&number.len())
            && digits(number)
            && branch.contains(&format!("{project}-{number}"))
    })?;
    // `part-2`, `part2`, `pt2` or only `2`.
    let part = words[at + 1..].iter().find_map(|word| {
        let lower = word.to_ascii_lowercase();
        let number = ["part", "pt", "p", "step"].iter().find_map(|name| lower.strip_prefix(name)).unwrap_or(&lower);
        (number.len() <= 2 && digits(number)).then(|| number.to_string())
    });
    let whole = part.map(|part| format!("{}-{part}", words[at])).filter(|whole| whole.len() <= MOST);
    Some(whole.unwrap_or_else(|| words[at].to_string()))
}

/// Words that many branches begin with, and that tell none of them apart.
const COMMON: [&str; 22] = [
    "a",
    "add",
    "adding",
    "an",
    "bugfix",
    "change",
    "chore",
    "create",
    "feat",
    "feature",
    "fix",
    "fixes",
    "hotfix",
    "implement",
    "improve",
    "make",
    "new",
    "refactor",
    "remove",
    "support",
    "the",
    "update",
];

/// What fits on an icon: the number of its ticket, which differs where the
/// project's letters do not; else the name after the last `/`, or as many of
/// its words as there is room for, from the first that says something: `login`
/// for `fix/login-bug` and for `feature/add-login`.
pub fn label(branch: &str) -> String {
    if let Some(number) = ticket(branch) {
        return number;
    }
    let between = ['-', '_', '.', ' '];
    let fits = |name: &str| name.trim_end_matches(between).chars().count() <= MOST;
    let mut name = branch.rsplit('/').find(|part| !part.is_empty()).unwrap_or(branch);
    while !fits(name) {
        let Some((first, rest)) = name.split_once(between) else { break };
        if !COMMON.contains(&first.to_ascii_lowercase().as_str()) || !rest.contains(char::is_alphabetic) {
            break;
        }
        name = rest;
    }
    let mut out = String::new();
    for word in name.split_inclusive(between) {
        if !out.is_empty() && !fits(&(out.clone() + word)) {
            break;
        }
        out += word;
    }
    let out = out.trim_end_matches(between);
    if fits(out) {
        out.to_string()
    } else {
        out.chars().take(MOST - 1).chain(['…']).collect()
    }
}

/// Puts the branch on the icon in the Dock, or takes it off. It lasts as long
/// as the app runs.
#[cfg(target_os = "macos")]
pub fn show_on_dock(branch: Option<&str>) {
    use objc2::runtime::AnyObject;
    use objc2::{AnyThread, MainThreadMarker};
    use objc2_app_kit::{
        NSApplication, NSBezierPath, NSBitmapImageRep, NSColor, NSDeviceRGBColorSpace, NSFont, NSFontAttributeName,
        NSForegroundColorAttributeName, NSImage, NSStringDrawing,
    };
    use objc2_foundation::{NSDictionary, NSPoint, NSRect, NSSize, NSString};

    let Some(main) = MainThreadMarker::new() else { return };
    let Ok(icon) = image::load_from_memory(include_bytes!("../assets/icon.png")) else { return };
    let mut icon = icon.into_rgba8();
    let (width, height) = (icon.width() as isize, icon.height() as isize);
    // SAFETY: the pixels are laid out as described, and outlive the drawing.
    let pixels = unsafe {
        NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
            NSBitmapImageRep::alloc(),
            [icon.as_mut_ptr()].as_mut_ptr(),
            width, height, 8, 4, true, false, NSDeviceRGBColorSpace, width * 4, 32,
        )
    };
    let Some(pixels) = pixels else { return };
    const SIDE: f64 = 256.0;
    let side = NSSize::new(SIDE, SIDE);
    let picture = NSImage::initWithSize(NSImage::alloc(), side);
    #[expect(deprecated, reason = "its replacement needs a block, and this is drawn once at a fixed size")]
    picture.lockFocus();
    pixels.drawInRect(NSRect::new(NSPoint::new(0.0, 0.0), side));
    if let Some(branch) = branch {
        let part = |c: u8| f64::from(c) / 255.0;
        let (r, g, b) = colour(branch);
        NSColor::colorWithSRGBRed_green_blue_alpha(part(r), part(g), part(b), 1.0).set();
        let (left, bottom, high) = (12.0, 8.0, 76.0);
        let band = NSRect::new(NSPoint::new(left, bottom), NSSize::new(SIDE - 2.0 * left, high));
        NSBezierPath::bezierPathWithRoundedRect_xRadius_yRadius(band, 26.0, 26.0).fill();
        let text = NSString::from_str(&label(branch));
        let mut size = 58.0;
        loop {
            let font = NSFont::boldSystemFontOfSize(size);
            let white = NSColor::whiteColor();
            // SAFETY: a font and a colour are what these two names stand for.
            unsafe {
                let style = NSDictionary::<NSString, AnyObject>::from_slices(
                    &[NSFontAttributeName, NSForegroundColorAttributeName],
                    &[font.as_ref(), white.as_ref()],
                );
                let taken = text.sizeWithAttributes(Some(&style));
                if taken.width <= band.size.width - 20.0 || size < 24.0 {
                    let at = NSPoint::new((SIDE - taken.width) / 2.0, bottom + (high - taken.height) / 2.0);
                    text.drawAtPoint_withAttributes(at, Some(&style));
                    break;
                }
            }
            size -= 2.0;
        }
    }
    #[expect(deprecated, reason = "see above")]
    picture.unlockFocus();
    // For looking at it without the Dock.
    if let (Some(file), Some(data)) = (std::env::var_os("LIGHTDROID_ICON"), picture.TIFFRepresentation()) {
        let _ = std::fs::write(file, data.to_vec());
    }
    // SAFETY: there is an icon to set.
    unsafe { NSApplication::sharedApplication(main).setApplicationIconImage(Some(&picture)) };
}

#[cfg(not(target_os = "macos"))]
pub fn show_on_dock(_: Option<&str>) {}

#[cfg(test)]
#[path = "./badge_test.rs"]
mod badge_test;
