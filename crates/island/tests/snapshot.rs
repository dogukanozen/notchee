//! runs `--snapshot` on the built island and checks every sheet decodes and has something drawn on it. pixels are
//! not compared with stored images: text drawing differs between Windows builds and graphics drivers, and CI falls
//! back to the WARP software renderer. CI keeps the sheets as an artifact for a person to look at.

#![cfg(feature = "dev")]

use std::collections::HashSet;
use std::path::Path;
use std::process::Command;

const SHEETS: [&str; 5] = ["media@2x.png", "pages-dark@2x.png", "pages-light@2x.png", "cards@2x.png", "mixer@2x.png"];

struct Sheet {
    width: u32,
    height: u32,
    rgb: Vec<u8>,
}

impl Sheet {
    fn read(path: &Path) -> Self {
        let file = std::fs::File::open(path).unwrap_or_else(|e| panic!("{}: {e}", path.display()));
        let mut reader = png::Decoder::new(std::io::BufReader::new(file)).read_info().expect("a valid PNG");
        let mut buf = vec![0; reader.output_buffer_size().expect("a sheet that fits in memory")];
        let info = reader.next_frame(&mut buf).expect("one frame");
        assert_eq!((info.color_type, info.bit_depth), (png::ColorType::Rgb, png::BitDepth::Eight));
        buf.truncate(info.buffer_size());
        Self { width: info.width, height: info.height, rgb: buf }
    }

    fn colors(&self) -> usize {
        self.rgb.as_chunks::<3>().0.iter().collect::<HashSet<_>>().len()
    }

    fn mean_luma(&self) -> f64 {
        let sum: u64 =
            self.rgb.as_chunks::<3>().0.iter().map(|p| (p[0] as u64 * 3 + p[1] as u64 * 6 + p[2] as u64) / 10).sum();
        sum as f64 / (self.rgb.len() / 3) as f64
    }
}

#[test]
fn every_sheet_is_drawn() {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join("snapshot");
    let _ = std::fs::remove_dir_all(&dir);
    let out = Command::new(env!("CARGO_BIN_EXE_notchee"))
        .args(["--snapshot", dir.to_str().unwrap(), "en"])
        .output()
        .expect("the island runs");
    assert!(out.status.success(), "snapshot failed: {}", String::from_utf8_lossy(&out.stderr));

    let sheets: Vec<(&str, Sheet)> = SHEETS.iter().map(|name| (*name, Sheet::read(&dir.join(name)))).collect();
    for (name, sheet) in &sheets {
        assert!(sheet.width >= 400 && sheet.height >= 100, "{name}: {}x{}", sheet.width, sheet.height);
        // text and icons are antialiased, so a drawn sheet has many shades; a blank or failed one has a few.
        assert!(sheet.colors() > 64, "{name} looks empty: {} colors", sheet.colors());
    }
    let luma = |wanted: &str| sheets.iter().find(|(n, _)| *n == wanted).unwrap().1.mean_luma();
    assert!(luma("pages-light@2x.png") > luma("pages-dark@2x.png") + 20.0, "the light theme draws lighter");
}
