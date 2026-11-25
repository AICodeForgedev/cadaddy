#![allow(clippy::unwrap_used, clippy::expect_used)]
use cadaddy_mepfix::ocr;
fn main() {
    let args: Vec<String> = std::env::args().collect();
    let rgba = image::open(&args[1]).unwrap().to_rgba8();
    let img = image::GrayImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let p = rgba.get_pixel(x, y).0;
        let a = p[3] as u32;
        let g = (p[0] as u32 * 3 + p[1] as u32 * 6 + p[2] as u32) / 10;
        image::Luma([((g * a + 255 * (255 - a)) / 255) as u8])
    });
    let (w, h) = (img.width() as usize, img.height() as usize);
    let max_px: f64 = args.get(2).map(|s| s.parse().unwrap()).unwrap_or(60.0);
    let ink = ocr::Ink::from_gray(img.as_raw(), w, h, 128);
    let comps = ocr::components(&ink);
    let t = std::time::Instant::now();
    let lines = ocr::read_lines(&ink, &comps, &ocr::LetterSize { max_px, min_ink: 4, min_px: 6.0 }, 0.0);
    eprintln!("{} comps, {} lines in {:?}", comps.len(), lines.len(), t.elapsed());
    for l in &lines {
        println!("{:>4.0} {:>7.0},{:>5.0} h{:>3.0} c{:.2} {}", l.angle_deg, l.origin.x, l.origin.y, l.height, l.confidence(), l.text);
    }
}
