//! Shows all items without the menu bar, to check them: `--show FOLDER` prints
//! their lines and saves one picture of them all.

use std::collections::VecDeque;
use std::error::Error;
use std::path::Path;

use shared::settings::Kind;

use crate::icon::{self, BARS, HEIGHT};
use crate::items;
use crate::watch::Sampler;

pub fn show(folder: &Path) -> Result<(), Box<dyn Error>> {
    let mut sampler = Sampler::new();
    let mut past = vec![VecDeque::new(); Kind::ALL.len()];
    let mut looks = Vec::new();
    for _ in 0..BARS {
        std::thread::sleep(std::time::Duration::from_millis(500));
        let reading = sampler.read().ok_or("the Mac gave no figures")?;
        looks = Kind::ALL.iter().map(|kind| items::look(*kind, &reading)).collect();
        for (past, look) in past.iter_mut().zip(&looks) {
            past.extend(look.value);
        }
    }
    const WIDTH: u32 = 120;
    let mut all = vec![255u8; (WIDTH * HEIGHT * Kind::ALL.len() as u32) as usize];
    for (i, ((kind, look), past)) in Kind::ALL.iter().zip(&looks).zip(&past).enumerate() {
        println!("{} [{}]", kind.label(), look.title);
        look.lines.iter().for_each(|l| println!("    {l}"));
        let p = icon::picture(*kind, look.level, &items::graph(*kind, past));
        for (at, pixel) in p.pixels.chunks_exact(4).enumerate() {
            let (x, y) = (at as u32 % p.width, at as u32 / p.width);
            all[((i as u32 * HEIGHT + y) * WIDTH + x) as usize] = 255 - pixel[3];
        }
    }
    let file = std::fs::File::create(folder.join("menu-items.png"))?;
    let mut png = png::Encoder::new(file, WIDTH, HEIGHT * Kind::ALL.len() as u32);
    png.set_color(png::ColorType::Grayscale);
    png.write_header()?.write_image_data(&all)?;
    Ok(())
}
