use std::sync::Arc;
pub const LIMIT: usize = 20;
pub const MAX_BYTES: usize = 65_536;
pub const IMAGE_LIMIT: usize = 5;
pub const IMAGE_BYTES: usize = 24 << 20;
pub const MAX_PIXELS: u64 = 40_000_000;
pub const MAX_PNG_BYTES: usize = IMAGE_BYTES;
#[derive(Debug, PartialEq, Eq)]
pub struct Image {
    /// hash of the pixels, since apps like Teams re-encode pasted images.
    pub hash: u64,
    /// recognizes our own copy without decoding it.
    pub png_hash: u64,
    pub width: u32,
    pub height: u32,
    pub png: Vec<u8>,
    pub thumb: Thumb,
}
#[derive(Debug, PartialEq, Eq)]
pub struct Thumb {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Clip {
    Text(Arc<str>),
    Image(Arc<Image>),
}
impl Clip {
    pub fn same(&self, other: &Self) -> bool {
        match (self, other) {
            (Self::Text(a), Self::Text(b)) => a == b,
            (Self::Image(a), Self::Image(b)) => a.hash == b.hash,
            _ => false,
        }
    }
    pub fn span(&self) -> usize {
        match self {
            Self::Text(_) => 1,
            Self::Image(_) => 2,
        }
    }
}
/// clipboard memory may carry trailing bytes past IEND.
pub fn png_len(bytes: &[u8]) -> Option<usize> {
    if !bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    let mut at = 8;
    while at + 12 <= bytes.len() {
        let len = u32::from_be_bytes(bytes[at..at + 4].try_into().ok()?) as usize;
        let end = at.checked_add(12 + len)?;
        if &bytes[at + 4..at + 8] == b"IEND" {
            return (end <= bytes.len()).then_some(end);
        }
        at = end;
    }
    None
}
/// browsers and Electron apps also put an image's alt text on the clipboard as text.
pub fn html_is_only_image(html: &str) -> bool {
    let fragment = match (html.find("<!--StartFragment-->"), html.find("<!--EndFragment-->")) {
        (Some(a), Some(b)) if a < b => &html[a + "<!--StartFragment-->".len()..b],
        _ => html.find('<').map_or("", |a| &html[a..]),
    };
    if !fragment.to_ascii_lowercase().contains("<img") {
        return false;
    }
    let mut inside = false;
    let visible: String = fragment
        .chars()
        .filter(|&c| match c {
            '<' => {
                inside = true;
                false
            }
            '>' => {
                inside = false;
                false
            }
            _ => !inside,
        })
        .collect();
    visible.replace("&nbsp;", " ").trim().is_empty()
}
/// Teams puts a cut image on the clipboard only as a data URI inside HTML.
pub fn html_image_data(html: &str) -> Option<Vec<u8>> {
    if !html_is_only_image(html) {
        return None;
    }
    let lower = html.to_ascii_lowercase();
    let src = lower.find("src=\"data:image/").or_else(|| lower.find("src='data:image/"))?;
    let data = src + lower[src..].find(";base64,")? + ";base64,".len();
    let end = data + html[data..].find(['"', '\''])?;
    if (end - data) / 4 * 3 > MAX_PNG_BYTES {
        return None;
    }
    base64(&html[data..end])
}
fn base64(s: &str) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(s.len() / 4 * 3);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            b'=' => break,
            b' ' | b'\r' | b'\n' | b'\t' => continue,
            _ => return None,
        };
        acc = (acc << 6) | u32::from(v);
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    (!out.is_empty()).then_some(out)
}
#[derive(Clone, Debug, Default)]
pub struct RecentClips {
    items: Vec<Clip>,
}
impl RecentClips {
    pub fn items(&self) -> &[Clip] {
        &self.items
    }
    pub fn spans(&self) -> Vec<usize> {
        self.items.iter().map(Clip::span).collect()
    }
    pub fn clear(&mut self) {
        self.items.clear();
    }
    pub fn push(&mut self, text: String) -> bool {
        if text.trim().is_empty() || text.len() > MAX_BYTES || text.contains('\0') {
            return false;
        }
        self.push_clip(Clip::Text(Arc::from(text)))
    }
    pub fn push_image(&mut self, image: Image) -> bool {
        if image.png.is_empty()
            || image.png.len() > MAX_PNG_BYTES
            || u64::from(image.width) * u64::from(image.height) > MAX_PIXELS
        {
            return false;
        }
        self.push_clip(Clip::Image(Arc::new(image)))
    }
    pub fn bump_image(&mut self, png_hash: u64) -> Option<bool> {
        let i = self.items.iter().position(|c| matches!(c, Clip::Image(image) if image.png_hash == png_hash))?;
        let clip = self.items.remove(i);
        self.items.insert(0, clip);
        Some(i > 0)
    }
    fn push_clip(&mut self, clip: Clip) -> bool {
        if self.items.first().is_some_and(|c| c.same(&clip)) {
            return false;
        }
        self.items.retain(|c| !c.same(&clip));
        self.items.insert(0, clip);
        self.items.truncate(LIMIT);
        let (mut images, mut bytes) = (0, 0);
        self.items.retain(|c| match c {
            Clip::Text(_) => true,
            Clip::Image(i) => {
                images += 1;
                bytes += i.png.len();
                images <= IMAGE_LIMIT && bytes <= IMAGE_BYTES
            }
        });
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn image(hash: u64) -> Image {
        Image {
            hash,
            png_hash: hash + 1000,
            width: 2,
            height: 2,
            png: vec![1],
            thumb: Thumb { width: 1, height: 1, bgra: vec![0; 4] },
        }
    }
    #[test]
    fn history_is_bounded_and_duplicates_move_to_the_front() {
        let mut h = RecentClips::default();
        for i in 0..25 {
            h.push(format!("item{i}"));
        }
        assert_eq!(h.items().len(), 20);
        assert_eq!(h.items()[0], Clip::Text("item24".into()));
        assert!(h.push("item10".into()));
        assert_eq!(h.items()[0], Clip::Text("item10".into()));
        assert_eq!(h.items().len(), 20);
        assert!(!h.push("item10".into()));
        assert!(!h.push(" ".into()));
        assert!(!h.push("x".repeat(MAX_BYTES + 1)));
        assert!(!h.push("a\0b".into()));
        h.clear();
        assert!(h.items().is_empty());
    }
    #[test]
    fn an_html_fragment_of_only_an_image_means_the_image_was_copied() {
        let wrap = |f: &str| {
            format!(
                "Version:0.9\r\nStartHTML:0000000105\r\n<html><body>\r\n<!--StartFragment-->{f}<!--EndFragment-->\r\n</body></html>"
            )
        };
        assert!(html_is_only_image(&wrap(r#"<img src="https://x/a.png" alt="image">"#)));
        assert!(html_is_only_image(&wrap(r#"<div>&nbsp;<IMG src="blob:x"> </div>"#)));
        assert!(!html_is_only_image(&wrap(r#"<table><tr><td>Total</td><td><img src="a"></td></tr></table>"#)));
        assert!(!html_is_only_image(&wrap("<p>text</p>")));
        assert!(html_is_only_image(r#"<img src="a">"#), "markers are optional");
        assert!(!html_is_only_image(""));
    }
    #[test]
    fn png_length_ends_at_iend_and_ignores_trailing_bytes() {
        let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
        png.extend([0, 0, 0, 1]);
        png.extend(b"IHDR\x00");
        png.extend([0; 4]);
        png.extend([0, 0, 0, 0]);
        png.extend(b"IEND");
        png.extend([0; 4]);
        let n = png.len();
        png.extend([0; 7]);
        assert_eq!(png_len(&png), Some(n));
        assert_eq!(png_len(&png[..n - 1]), None, "a cut file has no end");
        assert_eq!(png_len(b"GIF89a"), None);
    }
    #[test]
    fn an_image_embedded_in_html_is_read_from_its_data_uri() {
        let html = r#"<!--StartFragment--><span data-teams="true"><img src="data:image/png;base64,iVBORw0KGgo=" alt="image"></span><!--EndFragment-->"#;
        assert_eq!(html_image_data(html), Some(b"\x89PNG\r\n\x1a\n".to_vec()));
        assert_eq!(html_image_data(r#"<img src="https://x/a.png">"#), None, "a linked image has no bytes");
        assert_eq!(html_image_data(r#"<p>text</p><img src="data:image/png;base64,iVBORw0KGgo=">"#), None);
        assert_eq!(base64("TWFu"), Some(b"Man".to_vec()));
        assert_eq!(base64("TWE="), Some(b"Ma".to_vec()));
        assert_eq!(base64("T!"), None);
    }
    #[test]
    fn images_share_the_list_but_only_the_newest_five_stay() {
        let mut h = RecentClips::default();
        h.push("text".into());
        for i in 0..7 {
            assert!(h.push_image(image(i)));
        }
        let images = h.items().iter().filter(|c| matches!(c, Clip::Image(_))).count();
        assert_eq!(images, IMAGE_LIMIT);
        assert!(matches!(&h.items()[0], Clip::Image(i) if i.hash == 6));
        assert_eq!(h.items().last(), Some(&Clip::Text("text".into())));
        assert!(!h.push_image(image(6)), "the same image again is no new entry");
        assert!(h.push_image(image(3)));
        assert!(matches!(&h.items()[0], Clip::Image(i) if i.hash == 3));
        assert_eq!(h.spans()[..2], [2, 2]);
        assert_eq!(h.bump_image(1003), Some(false));
        assert_eq!(h.bump_image(1005), Some(true));
        assert!(matches!(&h.items()[0], Clip::Image(i) if i.hash == 5));
        assert_eq!(h.bump_image(1000), None, "dropped images are decoded again");
        let mut reencoded = image(5);
        reencoded.png_hash = 7777;
        assert!(!h.push_image(reencoded), "same pixels in another encoding are the same image");
        let mut big = image(50);
        big.png = vec![0; IMAGE_BYTES];
        assert!(h.push_image(big));
        let images = h.items().iter().filter(|c| matches!(c, Clip::Image(_))).count();
        assert_eq!(images, 1, "older images fall off once the byte budget is full");
        let mut huge = image(99);
        huge.width = 10_000;
        huge.height = 10_000;
        assert!(!h.push_image(huge));
    }
}
