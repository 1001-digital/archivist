use crate::{
    kubo::{File, Node},
    media,
};
use anyhow::Result;
use std::path::Path;

// Four backing pixels per source pixel keep 2x previews sharp on Retina.
const PIXEL_SCALE: u32 = 4;

pub struct Thumbnail {
    pub image: rune::Image,
    pub grid: Option<[u32; 2]>,
}

pub fn pixel_size([w, h]: [u32; 2], available: f32) -> [f32; 2] {
    pixel_fit(
        [w, h],
        available.min(w as f32 * 2.),
        available.min(h as f32 * 2.),
    )
}

pub fn pixel_fit([w, h]: [u32; 2], width: f32, height: f32) -> [f32; 2] {
    let fit = (width / w as f32).min(height / h as f32);
    let scale = if fit < 1. { fit } else { fit.floor() };
    [w as f32 * scale, h as f32 * scale]
}

pub enum Preview {
    Encoded(Vec<u8>),
    Pixels {
        width: u32,
        height: u32,
        rgba: Vec<u8>,
    },
}

impl Preview {
    pub fn prepare(data: Vec<u8>) -> Option<Self> {
        if !crate::viewer::image(&data) {
            return None;
        }
        Some(pixel_art(&data).unwrap_or(Self::Encoded(data)))
    }

    pub fn decode(self, cache: &rune::ImageCache) -> Thumbnail {
        let (image, grid) = match self {
            Self::Pixels {
                width,
                height,
                rgba,
            } => (
                cache.rgba(width, height, rgba),
                Some([width / PIXEL_SCALE, height / PIXEL_SCALE]),
            ),
            Self::Encoded(data) if crate::viewer::svg(&data) => (cache.svg(data, 400., 1.), None),
            Self::Encoded(data) => (cache.load_scaled(data, 400., 1.), None),
        };
        Thumbnail { image, grid }
    }
}

// Composite the layers at their authored grid resolution before scaling.
// Rasterizing directly to a thumbnail interpolates each layer separately.
fn pixel_art(data: &[u8]) -> Option<Preview> {
    if !crate::viewer::svg(data) {
        return None;
    }
    let svg = std::str::from_utf8(data).ok()?;
    let root = svg.split_once("<svg")?.1.split_once('>')?.0;
    if !root.contains("image-rendering") || !root.contains("pixelated") || !svg.contains("<image ")
    {
        return None;
    }
    let attr = root.split_once("viewBox=")?.1;
    let quote = attr.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let grid = attr[1..].split_once(quote)?.0;
    let mut values = grid.split_ascii_whitespace();
    let w = values.nth(2)?.parse::<u32>().ok()?;
    let h = values.next()?.parse::<u32>().ok()?;
    let edge = w.max(h);
    if w == 0 || h == 0 || edge > 256 {
        return None;
    }
    let (width, height, pixels) = rune::image::svg_rgba(data, edge).ok()?;
    if (width, height) != (w, h) {
        return None;
    }
    let scale = PIXEL_SCALE;
    let mut rgba = Vec::with_capacity((width * height * scale * scale * 4) as usize);
    for row in pixels.chunks_exact(width as usize * 4) {
        let start = rgba.len();
        for pixel in row.as_chunks::<4>().0 {
            for _ in 0..scale {
                rgba.extend_from_slice(pixel);
            }
        }
        let end = rgba.len();
        for _ in 1..scale {
            rgba.extend_from_within(start..end);
        }
    }
    Some(Preview::Pixels {
        width: width * scale,
        height: height * scale,
        rgba,
    })
}

pub struct Request {
    pub key: String,
    pub cid: String,
    pub node: Node,
    pub large: bool,
}

pub fn eligible(file: &File) -> bool {
    file.size <= 16 << 20
        || (cfg!(target_os = "macos")
            && match file.mime.as_deref() {
                Some("image/png") => file.size <= 160 << 20,
                Some("video/mp4") => file.size <= 32 << 20,
                _ => false,
            })
}

impl Request {
    pub fn load(&self, root: &Path) -> Result<Vec<u8>> {
        // Only allow larger reads from the local blockstore. Bound peak memory
        // across all thumbnail workers, including the native decoder.
        static LARGE: std::sync::Mutex<()> = std::sync::Mutex::new(());
        let _guard = self
            .large
            .then(|| LARGE.lock().unwrap_or_else(|e| e.into_inner()));
        let raw = if self.large {
            self.node.read(
                "cat",
                &[("arg", &self.cid), ("offline", "true")],
                160 << 20,
                45,
            )?
        } else if media::location(&self.key) == "IPFS" {
            self.node.read("cat", &[("arg", &self.cid)], 16 << 20, 12)?
        } else {
            media::read(root, &self.key, 16 << 20)?
        };
        let data = media::embedded_thumbnail(&self.key, &raw).unwrap_or(raw);
        #[cfg(target_os = "macos")]
        if let Some(kind) = native_kind(&data)
            && let Some(png) = native_thumbnail(kind, &data)
        {
            return Ok(png);
        }
        anyhow::ensure!(!self.large, "Unable to downsample large preview");
        Ok(data)
    }
}

#[cfg(any(target_os = "macos", test))]
fn native_kind(data: &[u8]) -> Option<i32> {
    match crate::viewer::mime("", data) {
        "image/png" if data.len() > 16 << 20 => Some(1),
        "video/mp4" if data.len() <= 32 << 20 => Some(2),
        "image/svg+xml" => {
            let svg = std::str::from_utf8(data).ok()?;
            (svg.contains("<foreignObject") || svg.contains("<text")).then_some(3)
        }
        _ => None,
    }
}

#[cfg(target_os = "macos")]
fn native_thumbnail(kind: i32, data: &[u8]) -> Option<Vec<u8>> {
    unsafe extern "C" {
        fn archivist_thumbnail(
            kind: i32,
            bytes: *const u8,
            len: usize,
            target: *mut std::ffi::c_void,
            write: unsafe extern "C" fn(*mut std::ffi::c_void, *const u8, usize),
        );
    }
    unsafe extern "C" fn write(target: *mut std::ffi::c_void, bytes: *const u8, len: usize) {
        // The native function calls back synchronously while the PNG is alive.
        unsafe {
            (*target.cast::<Vec<u8>>()).extend_from_slice(std::slice::from_raw_parts(bytes, len))
        };
    }
    let mut result = Vec::new();
    unsafe {
        archivist_thumbnail(
            kind,
            data.as_ptr(),
            data.len(),
            std::ptr::from_mut(&mut result).cast(),
            write,
        )
    };
    (!result.is_empty()).then_some(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pixel_art_preserves_layers_and_hard_edges() {
        use base64::Engine;
        let png = rune::encode_png_rgba8(1, 1, &[255, 0, 0, 255]).unwrap();
        let encoded = base64::engine::general_purpose::STANDARD.encode(png);
        let svg = format!(
            r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 72 24" style="image-rendering:pixelated"><rect width="72" height="24" fill="blue"/><image x="1" y="0" width="1" height="1" href="data:image/png;base64,{encoded}"/></svg>"#
        );
        let Some(Preview::Pixels {
            width,
            height,
            rgba,
        }) = pixel_art(svg.as_bytes())
        else {
            panic!("expected pixel grid")
        };
        assert_eq!((width, height), (288, 96));
        for (i, pixel) in rgba.as_chunks::<4>().0.iter().copied().enumerate() {
            if (4..8).contains(&(i % 288)) && i / 288 < 4 {
                assert_eq!(pixel, [255, 0, 0, 255]);
            } else {
                assert_eq!(pixel, [0, 0, 255, 255]);
            }
        }
        assert!(pixel_art(svg.replace("pixelated", "auto").as_bytes()).is_none());
    }

    #[test]
    fn pixel_previews_use_whole_multiples_when_they_fit() {
        assert_eq!(pixel_size([72, 24], 252.), [144., 48.]);
        assert_eq!(pixel_size([144, 24], 252.), [144., 24.]);
        assert_eq!(pixel_size([72, 24], 36.), [36., 12.]);
    }

    #[test]
    fn native_preview_selection() {
        assert_eq!(native_kind(b"<svg><text>x</text></svg>"), Some(3));
        assert_eq!(native_kind(b"<svg><foreignObject/></svg>"), Some(3));
        assert_eq!(native_kind(b"<svg><path/></svg>"), None);
        assert_eq!(native_kind(b"<html><svg><text>"), None);
        assert_eq!(native_kind(b"0000ftypisom"), Some(2));
        assert_eq!(native_kind(b"0000ftypavif"), None);
    }
}
