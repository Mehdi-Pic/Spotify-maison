//! Minimal ID3v2.3 writer: replaces a file's ID3v2 tags with title, artist, album and cover
//! (the Android `Id3` object, byte for byte).

/// `mp3` with its ID3v2 tags replaced.
pub fn retag(mp3: &[u8], title: &str, artist: &str, album: &str, cover: Option<&[u8]>) -> Vec<u8> {
    let mut start = 0;
    // Skip every existing ID3v2 tag at the start.
    while mp3.len() >= start + 10 && &mp3[start..start + 3] == b"ID3" {
        let b = |i: usize| (mp3[start + i] & 0x7f) as usize;
        let size = (b(6) << 21) | (b(7) << 14) | (b(8) << 7) | b(9);
        let footer = if mp3[start + 5] & 0x10 != 0 { 10 } else { 0 };
        start = (start + 10 + size + footer).min(mp3.len());
    }
    let mut frames = Vec::new();
    let mut frame = |id: &str, data: &[u8]| {
        frames.extend_from_slice(id.as_bytes());
        frames.extend_from_slice(&(data.len() as u32).to_be_bytes());
        frames.extend_from_slice(&[0, 0]);
        frames.extend_from_slice(data);
    };
    // Encoding 1 = UTF-16 with BOM.
    let text = |s: &str| {
        let mut v = vec![1u8, 0xFF, 0xFE];
        s.encode_utf16().for_each(|u| v.extend_from_slice(&u.to_le_bytes()));
        v
    };
    for (id, value) in [("TIT2", title), ("TPE1", artist), ("TALB", album)] {
        if !value.trim().is_empty() {
            frame(id, &text(value));
        }
    }
    if let Some(c) = cover.filter(|c| !c.is_empty()) {
        let mime: &[u8] = if c.len() > 3 && c[0] == 0x89 && c[1] == b'P' { b"image/png" } else { b"image/jpeg" };
        // Encoding 0, MIME, picture type 3 (front cover), empty description.
        let mut data = vec![0u8];
        data.extend_from_slice(mime);
        data.extend_from_slice(&[0, 3, 0]);
        data.extend_from_slice(c);
        frame("APIC", &data);
    }
    let n = frames.len();
    let mut out = Vec::with_capacity(10 + n + mp3.len() - start);
    out.extend_from_slice(&[b'I', b'D', b'3', 3, 0, 0, (n >> 21 & 0x7f) as u8, (n >> 14 & 0x7f) as u8, (n >> 7 & 0x7f) as u8, (n & 0x7f) as u8]);
    out.extend_from_slice(&frames);
    out.extend_from_slice(&mp3[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_replace_the_old_ones_and_read_back() {
        // An old tag ("ID3" v2.4, 4 bytes of body) then silent MPEG-1 layer III frames (128 kb/s, 44.1 kHz).
        let mut old = vec![b'I', b'D', b'3', 4, 0, 0, 0, 0, 0, 4, 1, 2, 3, 4];
        for _ in 0..20 {
            let mut frame = vec![0u8; 417];
            frame[..4].copy_from_slice(&[0xFF, 0xFB, 0x90, 0x64]);
            old.extend(frame);
        }
        let mut cover = Vec::new();
        image::DynamicImage::new_rgb8(8, 8).write_to(&mut std::io::Cursor::new(&mut cover), image::ImageFormat::Jpeg).unwrap();
        let out = retag(&old, "Été", "AC/DC", "", Some(&cover));
        assert!(out.ends_with(&old[14..]), "the audio is kept as it was");
        assert_eq!(1, out.windows(3).filter(|w| *w == b"ID3").count(), "the old tag is gone");
        assert_eq!(3, out[3], "ID3v2.3");
        // lofty reads what Android players read.
        let dir = crate::storage::TempDir::new("id3");
        let f = dir.join("a.mp3");
        std::fs::write(&f, &out).unwrap();
        use lofty::file::TaggedFileExt;
        use lofty::tag::Accessor;
        let tagged = lofty::read_from_path(&f).unwrap();
        let tag = tagged.primary_tag().unwrap();
        assert_eq!(Some("Été"), tag.title().as_deref());
        assert_eq!(Some("AC/DC"), tag.artist().as_deref());
        assert_eq!(None, tag.album());
        assert_eq!(cover, tag.pictures()[0].data());
    }
}
