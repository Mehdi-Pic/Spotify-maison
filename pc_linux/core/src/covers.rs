//! Embedded covers stored on disk, downscaled and deduplicated by content hash
//! (port of `data/CoverStore.kt`), plus small thumbnails for lists.

use std::fs;
use std::io::BufWriter;
use std::path::{Path, PathBuf};

use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::DynamicImage;
use sha1::{Digest, Sha1};

pub const MAX_SIZE: u32 = 600;
pub const THUMB_SIZE: u32 = 128;

#[derive(Debug, Clone)]
pub struct CoverStore {
    pub dir: PathBuf,
}

impl CoverStore {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        let dir = dir.into();
        let _ = fs::create_dir_all(dir.join("thumbs"));
        CoverStore { dir }
    }

    pub fn file(&self, key: &str) -> PathBuf {
        self.dir.join(format!("{key}.jpg"))
    }

    pub fn thumb_file(&self, key: &str) -> PathBuf {
        self.dir.join("thumbs").join(format!("{key}.jpg"))
    }

    /// Saves `bytes` (an embedded picture) and returns its key, or None if it can't be decoded.
    pub fn save(&self, bytes: &[u8]) -> Option<String> {
        let key = hash(bytes);
        let out = self.file(&key);
        if out.exists() {
            return Some(key);
        }
        let img = image::load_from_memory(bytes).ok()?;
        if img.width() == 0 {
            return None;
        }
        let scaled = if img.width() > MAX_SIZE {
            let h = (img.height() as u64 * MAX_SIZE as u64 / img.width() as u64).max(1) as u32;
            img.resize_exact(MAX_SIZE, h, FilterType::Triangle)
        } else {
            img
        };
        write_jpeg(&scaled, &out, 88).ok()?;
        Some(key)
    }

    /// The small version of a cover, made on first use. None when the cover is missing.
    pub fn ensure_thumb(&self, key: &str) -> Option<PathBuf> {
        let thumb = self.thumb_file(key);
        if thumb.exists() {
            return Some(thumb);
        }
        let img = image::open(self.file(key)).ok()?;
        let small = img.resize(THUMB_SIZE, THUMB_SIZE, FilterType::Triangle);
        write_jpeg(&small, &thumb, 85).ok()?;
        Some(thumb)
    }

    /// Deletes cached covers no track uses any more.
    pub fn prune(&self, used: &std::collections::HashSet<String>) {
        for dir in [self.dir.clone(), self.dir.join("thumbs")] {
            if let Ok(rd) = fs::read_dir(&dir) {
                for e in rd.flatten() {
                    let p = e.path();
                    if p.is_file() {
                        let stem = p.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                        if !used.contains(stem) {
                            let _ = fs::remove_file(&p);
                        }
                    }
                }
            }
        }
    }
}

fn write_jpeg(img: &DynamicImage, out: &Path, quality: u8) -> std::io::Result<()> {
    let tmp = out.with_extension("tmp");
    {
        let f = fs::File::create(&tmp)?;
        let mut w = BufWriter::new(f);
        let rgb = img.to_rgb8();
        JpegEncoder::new_with_quality(&mut w, quality)
            .encode_image(&rgb)
            .map_err(std::io::Error::other)?;
    }
    fs::rename(&tmp, out)
}

fn hash(bytes: &[u8]) -> String {
    let d = Sha1::digest(bytes);
    let hex: String = d.iter().map(|b| format!("{b:02x}")).collect();
    hex[..24].to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saves_scaled_cover_and_thumb() {
        let dir = std::env::temp_dir().join(format!("md-covers-{}", std::process::id()));
        let store = CoverStore::new(&dir);
        let img = DynamicImage::new_rgb8(1200, 800);
        let mut png = Vec::new();
        img.write_to(&mut std::io::Cursor::new(&mut png), image::ImageFormat::Png).unwrap();
        let key = store.save(&png).unwrap();
        assert_eq!(24, key.len());
        let saved = image::open(store.file(&key)).unwrap();
        assert_eq!((600, 400), (saved.width(), saved.height()));
        let thumb = image::open(store.ensure_thumb(&key).unwrap()).unwrap();
        assert_eq!(128, thumb.width());
        assert!(store.save(b"not an image").is_none());
        let _ = fs::remove_dir_all(dir);
    }
}
