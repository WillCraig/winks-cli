use qrcode::render::unicode::Dense1x2;
use qrcode::{EcLevel, QrCode};

use crate::error::Error;

/// Unicode QR of `text` with medium error correction and a four-module quiet zone.
pub fn terminal_qr(text: &str) -> Result<String, Error> {
    let code = QrCode::with_error_correction_level(text.as_bytes(), EcLevel::M)
        .map_err(|_| Error::validation("Could not encode the short URL as a QR code."))?;
    let mut image = code.render::<Dense1x2>().build();
    if !image.ends_with('\n') {
        image.push('\n');
    }
    Ok(image)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terminal_qr_is_medium_correction_with_a_four_module_border() {
        let image = terminal_qr("https://willc.pro/docs").unwrap();
        let modules = modules_from_unicode(&image);
        let zone = 4;
        assert!(modules.len() > zone * 2);
        let width = modules[0].len();
        assert!(modules.iter().all(|row| row.len() == width));
        assert!(border_is_light(&modules, zone));
        let inner = width - zone * 2;
        let grid = rqrr::SimpleGrid::from_func(inner, |x, y| modules[y + zone][x + zone]);
        let (meta, content) = rqrr::Grid::new(grid).decode().unwrap();
        assert_eq!(meta.ecc_level, 0);
        assert_eq!(content, "https://willc.pro/docs");
    }

    fn border_is_light(modules: &[Vec<bool>], zone: usize) -> bool {
        let height = modules.len();
        modules
            .iter()
            .take(zone)
            .all(|row| row.iter().all(|dark| !dark))
            && modules
                .iter()
                .rev()
                .take(zone)
                .all(|row| row.iter().all(|dark| !dark))
            && modules.iter().all(|row| {
                row.iter().take(zone).all(|dark| !dark)
                    && row.iter().rev().take(zone).all(|dark| !dark)
            })
            && height == modules[0].len()
    }

    fn modules_from_unicode(image: &str) -> Vec<Vec<bool>> {
        let lines: Vec<&str> = image.lines().filter(|line| !line.is_empty()).collect();
        let mut rows = Vec::new();
        for (index, line) in lines.iter().enumerate() {
            let last = index + 1 == lines.len();
            let mut top = Vec::new();
            let mut bottom = Vec::new();
            for symbol in line.chars() {
                let (upper, lower) = match symbol {
                    ' ' => (false, false),
                    '\u{2584}' => (false, true),
                    '\u{2580}' => (true, false),
                    '\u{2588}' => (true, true),
                    other => panic!("unexpected QR symbol {other:?}"),
                };
                top.push(upper);
                if !last {
                    bottom.push(lower);
                }
            }
            rows.push(top);
            if !last {
                rows.push(bottom);
            }
        }
        rows
    }
}
