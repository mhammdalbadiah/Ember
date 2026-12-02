//! A small kitty graphics encoder for animated theme art (the turning
//! record, cover cross-fades, Flow's neighbours) in Ghostty and kitty.
//!
//! The general encoder sends every image at the screen's full pixel size,
//! uncompressed. That's right for the cover, but a record is 24 images and
//! a fade 5 more, which would mean tens of megabytes per song (four times
//! that on a Retina screen). Here each image is sent small and compressed,
//! and the terminal scales it to its cells (`c` and `r`), so a whole turn
//! of the record costs well under a megabyte.

use std::{
    fmt::Write as _,
    io::Write as _,
    num::NonZeroU16,
    sync::{
        Mutex,
        atomic::{AtomicBool, Ordering},
    },
};

use base64::Engine as _;
use image::RgbaImage;
use ratatui::{
    buffer::{Buffer, CellDiffOption},
    layout::{Rect, Size},
    style::Color,
    widgets::Widget,
};

/// The character kitty reserves for image placeholders.
const PLACEHOLDER: char = '\u{10EEEE}';
/// Base64 characters per chunk, the protocol's maximum.
const CHUNK: usize = 4096;

pub struct KittyImage {
    id: u32,
    size: Size,
    /// The image itself, until it has gone out.
    transmit: Mutex<Option<String>>,
    sent: AtomicBool,
}

impl std::fmt::Debug for KittyImage {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("KittyImage")
            .field("id", &self.id)
            .field("size", &self.size)
            .finish_non_exhaustive()
    }
}

impl KittyImage {
    /// `image` shown across `size` cells, scaled by the terminal.
    pub fn new(image: &RgbaImage, size: Size, compress: bool) -> Self {
        let id = rand::random::<u32>().max(1);
        // Opaque images go out as RGB, a quarter less to send and keep.
        let opaque = image.pixels().all(|p| p.0[3] == 255);
        let rgb: Vec<u8>;
        let raw: &[u8] = if opaque {
            rgb = image
                .pixels()
                .flat_map(|p| [p.0[0], p.0[1], p.0[2]])
                .collect();
            &rgb
        } else {
            image.as_raw()
        };
        let payload = if compress {
            // Fast compression: a turn of the record is hundreds of images.
            let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::fast());
            // Writing into a Vec can't fail.
            let _ = z.write_all(raw);
            z.finish().unwrap_or_default()
        } else {
            raw.to_vec()
        };
        let encoded = base64::engine::general_purpose::STANDARD.encode(payload);
        let mut transmit = String::with_capacity(encoded.len() + encoded.len() / CHUNK * 16 + 96);
        let chunks: Vec<&[u8]> = encoded.as_bytes().chunks(CHUNK).collect();
        for (i, chunk) in chunks.iter().enumerate() {
            transmit.push_str("\x1b_Gq=2,");
            if i == 0 {
                let _ = write!(
                    transmit,
                    "i={id},a=T,U=1,f={},{}t=d,s={},v={},c={},r={},",
                    if opaque { 24 } else { 32 },
                    if compress { "o=z," } else { "" },
                    image.width(),
                    image.height(),
                    size.width,
                    size.height
                );
            }
            let more = u8::from(i + 1 < chunks.len());
            let _ = write!(transmit, "m={more};");
            // Base64 is ASCII.
            transmit.push_str(std::str::from_utf8(chunk).unwrap_or_default());
            transmit.push_str("\x1b\\");
        }
        Self {
            id,
            size,
            transmit: Mutex::new(Some(transmit)),
            sent: AtomicBool::new(false),
        }
    }

    pub fn id(&self) -> u32 {
        self.id
    }

    pub fn size(&self) -> Size {
        self.size
    }

    /// Bytes this image sends to the terminal, once.
    #[cfg(test)]
    pub fn transmit_len(&self) -> usize {
        self.transmit
            .lock()
            .map_or(0, |t| t.as_ref().map_or(0, String::len))
    }
}

/// Images dropped since the last [`take_freed`], to delete in the terminal.
static FREED: Mutex<Vec<u32>> = Mutex::new(Vec::new());

impl Drop for KittyImage {
    fn drop(&mut self) {
        if self.sent.load(Ordering::Relaxed)
            && let Ok(mut freed) = FREED.lock()
        {
            freed.push(self.id);
        }
    }
}

/// Commands that free the terminal's copy of every image dropped since the
/// last call, so a long session doesn't fill the terminal's image memory.
pub fn take_freed() -> String {
    let ids = FREED
        .lock()
        .map(|mut f| std::mem::take(&mut *f))
        .unwrap_or_default();
    ids.iter()
        .map(|id| format!("\x1b_Gq=2,a=d,d=I,i={id}\x1b\\"))
        .collect()
}

impl Widget for &KittyImage {
    fn render(self, area: Rect, buf: &mut Buffer) {
        // The image goes out with the first cell the first time it's drawn;
        // after that only placeholders, which the terminal fills in.
        // It's dropped then: the terminal keeps its own copy.
        let mut transmit = if self.sent.swap(true, Ordering::Relaxed) {
            None
        } else {
            self.transmit.lock().ok().and_then(|mut t| t.take())
        };
        let [extra, r, g, b] = self.id.to_be_bytes();
        let fg = Color::Rgb(r, g, b);
        let width = area.width.min(self.size.width).min(DIACRITICS.len() as u16);
        let height = area
            .height
            .min(self.size.height)
            .min(DIACRITICS.len() as u16);
        let one = CellDiffOption::ForcedWidth(NonZeroU16::MIN);
        let mut symbol = String::new();
        for y in 0..height {
            for x in 0..width {
                let Some(cell) = buf.cell_mut((area.x + x, area.y + y)) else {
                    continue;
                };
                symbol.clear();
                if let Some(t) = transmit.take() {
                    symbol.push_str(&t);
                }
                // Every cell names its own row, column and image. Cells
                // without them inherit from the cell to their left, and
                // Ghostty works that out when it draws: next to another
                // image (the record's label over the record), they'd lose
                // their place and show nothing.
                symbol.push(PLACEHOLDER);
                symbol.push(diacritic(y));
                symbol.push(diacritic(x));
                symbol.push(diacritic(u16::from(extra)));
                cell.set_symbol(&symbol).set_fg(fg).set_diff_option(one);
            }
        }
    }
}

fn diacritic(n: u16) -> char {
    DIACRITICS
        .get(usize::from(n))
        .copied()
        .unwrap_or(DIACRITICS[0])
}

/// Row and column numbers for placeholders, from kitty's
/// rowcolumn-diacritics.txt.
const DIACRITICS: [char; 297] = [
    '\u{305}',
    '\u{30D}',
    '\u{30E}',
    '\u{310}',
    '\u{312}',
    '\u{33D}',
    '\u{33E}',
    '\u{33F}',
    '\u{346}',
    '\u{34A}',
    '\u{34B}',
    '\u{34C}',
    '\u{350}',
    '\u{351}',
    '\u{352}',
    '\u{357}',
    '\u{35B}',
    '\u{363}',
    '\u{364}',
    '\u{365}',
    '\u{366}',
    '\u{367}',
    '\u{368}',
    '\u{369}',
    '\u{36A}',
    '\u{36B}',
    '\u{36C}',
    '\u{36D}',
    '\u{36E}',
    '\u{36F}',
    '\u{483}',
    '\u{484}',
    '\u{485}',
    '\u{486}',
    '\u{487}',
    '\u{592}',
    '\u{593}',
    '\u{594}',
    '\u{595}',
    '\u{597}',
    '\u{598}',
    '\u{599}',
    '\u{59C}',
    '\u{59D}',
    '\u{59E}',
    '\u{59F}',
    '\u{5A0}',
    '\u{5A1}',
    '\u{5A8}',
    '\u{5A9}',
    '\u{5AB}',
    '\u{5AC}',
    '\u{5AF}',
    '\u{5C4}',
    '\u{610}',
    '\u{611}',
    '\u{612}',
    '\u{613}',
    '\u{614}',
    '\u{615}',
    '\u{616}',
    '\u{617}',
    '\u{657}',
    '\u{658}',
    '\u{659}',
    '\u{65A}',
    '\u{65B}',
    '\u{65D}',
    '\u{65E}',
    '\u{6D6}',
    '\u{6D7}',
    '\u{6D8}',
    '\u{6D9}',
    '\u{6DA}',
    '\u{6DB}',
    '\u{6DC}',
    '\u{6DF}',
    '\u{6E0}',
    '\u{6E1}',
    '\u{6E2}',
    '\u{6E4}',
    '\u{6E7}',
    '\u{6E8}',
    '\u{6EB}',
    '\u{6EC}',
    '\u{730}',
    '\u{732}',
    '\u{733}',
    '\u{735}',
    '\u{736}',
    '\u{73A}',
    '\u{73D}',
    '\u{73F}',
    '\u{740}',
    '\u{741}',
    '\u{743}',
    '\u{745}',
    '\u{747}',
    '\u{749}',
    '\u{74A}',
    '\u{7EB}',
    '\u{7EC}',
    '\u{7ED}',
    '\u{7EE}',
    '\u{7EF}',
    '\u{7F0}',
    '\u{7F1}',
    '\u{7F3}',
    '\u{816}',
    '\u{817}',
    '\u{818}',
    '\u{819}',
    '\u{81B}',
    '\u{81C}',
    '\u{81D}',
    '\u{81E}',
    '\u{81F}',
    '\u{820}',
    '\u{821}',
    '\u{822}',
    '\u{823}',
    '\u{825}',
    '\u{826}',
    '\u{827}',
    '\u{829}',
    '\u{82A}',
    '\u{82B}',
    '\u{82C}',
    '\u{82D}',
    '\u{951}',
    '\u{953}',
    '\u{954}',
    '\u{F82}',
    '\u{F83}',
    '\u{F86}',
    '\u{F87}',
    '\u{135D}',
    '\u{135E}',
    '\u{135F}',
    '\u{17DD}',
    '\u{193A}',
    '\u{1A17}',
    '\u{1A75}',
    '\u{1A76}',
    '\u{1A77}',
    '\u{1A78}',
    '\u{1A79}',
    '\u{1A7A}',
    '\u{1A7B}',
    '\u{1A7C}',
    '\u{1B6B}',
    '\u{1B6D}',
    '\u{1B6E}',
    '\u{1B6F}',
    '\u{1B70}',
    '\u{1B71}',
    '\u{1B72}',
    '\u{1B73}',
    '\u{1CD0}',
    '\u{1CD1}',
    '\u{1CD2}',
    '\u{1CDA}',
    '\u{1CDB}',
    '\u{1CE0}',
    '\u{1DC0}',
    '\u{1DC1}',
    '\u{1DC3}',
    '\u{1DC4}',
    '\u{1DC5}',
    '\u{1DC6}',
    '\u{1DC7}',
    '\u{1DC8}',
    '\u{1DC9}',
    '\u{1DCB}',
    '\u{1DCC}',
    '\u{1DD1}',
    '\u{1DD2}',
    '\u{1DD3}',
    '\u{1DD4}',
    '\u{1DD5}',
    '\u{1DD6}',
    '\u{1DD7}',
    '\u{1DD8}',
    '\u{1DD9}',
    '\u{1DDA}',
    '\u{1DDB}',
    '\u{1DDC}',
    '\u{1DDD}',
    '\u{1DDE}',
    '\u{1DDF}',
    '\u{1DE0}',
    '\u{1DE1}',
    '\u{1DE2}',
    '\u{1DE3}',
    '\u{1DE4}',
    '\u{1DE5}',
    '\u{1DE6}',
    '\u{1DFE}',
    '\u{20D0}',
    '\u{20D1}',
    '\u{20D4}',
    '\u{20D5}',
    '\u{20D6}',
    '\u{20D7}',
    '\u{20DB}',
    '\u{20DC}',
    '\u{20E1}',
    '\u{20E7}',
    '\u{20E9}',
    '\u{20F0}',
    '\u{2CEF}',
    '\u{2CF0}',
    '\u{2CF1}',
    '\u{2DE0}',
    '\u{2DE1}',
    '\u{2DE2}',
    '\u{2DE3}',
    '\u{2DE4}',
    '\u{2DE5}',
    '\u{2DE6}',
    '\u{2DE7}',
    '\u{2DE8}',
    '\u{2DE9}',
    '\u{2DEA}',
    '\u{2DEB}',
    '\u{2DEC}',
    '\u{2DED}',
    '\u{2DEE}',
    '\u{2DEF}',
    '\u{2DF0}',
    '\u{2DF1}',
    '\u{2DF2}',
    '\u{2DF3}',
    '\u{2DF4}',
    '\u{2DF5}',
    '\u{2DF6}',
    '\u{2DF7}',
    '\u{2DF8}',
    '\u{2DF9}',
    '\u{2DFA}',
    '\u{2DFB}',
    '\u{2DFC}',
    '\u{2DFD}',
    '\u{2DFE}',
    '\u{2DFF}',
    '\u{A66F}',
    '\u{A67C}',
    '\u{A67D}',
    '\u{A6F0}',
    '\u{A6F1}',
    '\u{A8E0}',
    '\u{A8E1}',
    '\u{A8E2}',
    '\u{A8E3}',
    '\u{A8E4}',
    '\u{A8E5}',
    '\u{A8E6}',
    '\u{A8E7}',
    '\u{A8E8}',
    '\u{A8E9}',
    '\u{A8EA}',
    '\u{A8EB}',
    '\u{A8EC}',
    '\u{A8ED}',
    '\u{A8EE}',
    '\u{A8EF}',
    '\u{A8F0}',
    '\u{A8F1}',
    '\u{AAB0}',
    '\u{AAB2}',
    '\u{AAB3}',
    '\u{AAB7}',
    '\u{AAB8}',
    '\u{AABE}',
    '\u{AABF}',
    '\u{AAC1}',
    '\u{FE20}',
    '\u{FE21}',
    '\u{FE22}',
    '\u{FE23}',
    '\u{FE24}',
    '\u{FE25}',
    '\u{FE26}',
    '\u{10A0F}',
    '\u{10A38}',
    '\u{1D185}',
    '\u{1D186}',
    '\u{1D187}',
    '\u{1D188}',
    '\u{1D189}',
    '\u{1D1AA}',
    '\u{1D1AB}',
    '\u{1D1AC}',
    '\u{1D1AD}',
    '\u{1D242}',
    '\u{1D243}',
    '\u{1D244}',
];

#[cfg(test)]
mod tests {
    use super::*;
    use image::Rgba;

    #[test]
    fn diacritics_match_the_general_encoder() {
        // Same table as ratatui-image's, which kitty and Ghostty accept.
        assert_eq!(DIACRITICS.len(), 297);
        assert_eq!(DIACRITICS[0], '\u{305}');
        assert_eq!(DIACRITICS[296], '\u{1D244}');
    }

    #[test]
    fn sends_once_then_only_placeholders() {
        let image = RgbaImage::from_pixel(64, 64, Rgba([10, 10, 10, 255]));
        let k = KittyImage::new(&image, Size::new(8, 4), true);
        let area = Rect::new(0, 0, 8, 4);
        let mut buf = Buffer::empty(area);
        (&k).render(area, &mut buf);
        let first = buf[(0, 0)].symbol().to_owned();
        assert!(first.starts_with("\x1b_Gq=2,i="), "{first:?}");
        assert!(first.contains("o=z,") && first.contains("c=8,r=4,"));
        let mut again = Buffer::empty(area);
        (&k).render(area, &mut again);
        assert!(again[(0, 0)].symbol().starts_with(PLACEHOLDER));
        assert!(again[(7, 3)].symbol().starts_with(PLACEHOLDER));
    }

    #[test]
    fn flat_images_compress_well() {
        let image = RgbaImage::from_pixel(300, 300, Rgba([18, 18, 20, 255]));
        let small = KittyImage::new(&image, Size::new(30, 15), true);
        let raw = KittyImage::new(&image, Size::new(30, 15), false);
        assert!(small.transmit_len() * 20 < raw.transmit_len());
    }
}
