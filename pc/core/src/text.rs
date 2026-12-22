//! Song identity and text matching, ported from `data/Text.kt`.

use std::sync::LazyLock;

use regex::Regex;
use unicode_normalization::UnicodeNormalization;

use crate::model::Track;

static MARKS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}+").unwrap());
static NON_WORD: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\p{L}\p{N}]+").unwrap());
static BRACKETS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[(\[].*?[)\]]").unwrap());
static FEAT: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s(feat|ft|featuring)\.?\s.*$").unwrap());
static VERSION: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\s-\s.*(remaster|version|edit|mix|live).*$").unwrap());
static ARTIST_SEP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i),|&| x | feat\.? | ft\.? |;").unwrap());

/// Lower case, no accents, punctuation as single spaces: "Beyoncé - Halo!" -> "beyonce halo".
pub fn normalize(s: &str) -> String {
    let decomposed: String = s.to_lowercase().nfd().collect();
    let no_marks = MARKS.replace_all(&decomposed, "");
    NON_WORD.replace_all(&no_marks, " ").trim().to_string()
}

/// Title without "(Radio Edit)", "[Remastered]", "feat. X" or "- 2011 Remaster".
pub fn base_title(title: &str) -> String {
    normalize(&bare_title(title))
}

/// The same, as written: "Can't Stop (Radio Edit)" -> "Can't Stop".
pub fn bare_title(title: &str) -> String {
    let a = BRACKETS.replace_all(title, " ");
    let b = FEAT.replace_all(&a, " ");
    let c = VERSION.replace_all(&b, " ");
    c.trim().to_string()
}

/// "Fyex, Hyper Hamster & PET3RPUNX" -> each artist as written ("AC/DC" stays whole).
pub fn split_artists(artist: &str) -> Vec<String> {
    ARTIST_SEP
        .split(artist)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map(str::to_string)
        .collect()
}

/// "Fyex, Hyper Hamster & PET3RPUNX" -> each artist, normalized.
pub fn artist_words(artist: &str) -> std::collections::BTreeSet<String> {
    split_artists(artist)
        .iter()
        .map(|a| normalize(a))
        .filter(|a| !a.is_empty())
        .collect()
}

/// See [`Track::key`]. The length is rounded to the second.
pub fn track_key(artist: &str, title: &str, duration_ms: i64) -> String {
    format!("{}|{}|{}", normalize(artist), normalize(title), (duration_ms + 500) / 1000)
}

/// Same song (any version) by the same artist, as the download popup warns about.
pub fn same_song(title: &str, artist: &str, t: &Track) -> bool {
    let base = base_title(title);
    if base.is_empty() || base_title(&t.title) != base {
        return false;
    }
    let want = artist_words(artist);
    let have = artist_words(&t.artist);
    want.is_empty() || have.is_empty() || have.iter().any(|a| want.contains(a))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Ported from DuplicateTest.kt
    #[test]
    fn versions_match_the_same_song() {
        let base = base_title("Alors on danse");
        assert_eq!(base, base_title("Alors on danse (Radio Edit)"));
        assert_eq!(base, base_title("ALORS ON DANSE [Remastered]"));
        assert_eq!(base_title("Roxanne"), base_title("Roxanne - Remastered 2003"));
        assert_eq!(base_title("Señorita"), base_title("Senorita"));
        assert_eq!(base_title("Song"), base_title("Song feat. Someone"));
    }

    #[test]
    fn different_songs_dont_match() {
        assert_ne!(base_title("Carry on Wayward Son"), base_title("Carry On"));
        assert_ne!(
            base_title("One More Time"),
            base_title("One More Time - Bonus Track Interlude")
        );
    }

    #[test]
    fn artists_are_split() {
        let want: std::collections::BTreeSet<String> =
            ["fyex", "hyper hamster", "pet3rpunx"].iter().map(|s| s.to_string()).collect();
        assert_eq!(want, artist_words("Fyex, Hyper Hamster & PET3RPUNX"));
        assert!(artist_words("The Police").contains("the police"));
        assert!(artist_words("Beyoncé").contains("beyonce"));
        assert_eq!(vec!["AC/DC"], split_artists("AC/DC"));
    }

    #[test]
    fn normalize_and_keys() {
        assert_eq!("beyonce halo", normalize("Beyoncé - Halo!"));
        assert_eq!("", normalize("  ...  "));
        assert_eq!("daft punk|one more time|321", track_key("Daft Punk", "One More Time", 320_500));
        assert_eq!("a|b|320", track_key("A", "B", 320_499));
        assert_eq!("angele|balance ton quoi|0", track_key("Angèle", "Balance ton quoi", 0));
    }

    #[test]
    fn same_song_matches_artist_overlap() {
        let t = Track::new("/m/x.mp3", "Alors on danse (Radio Edit)", "Stromae & Someone", "", 1000, None, 1, 1);
        assert!(same_song("Alors on danse", "Stromae", &t));
        assert!(!same_song("Alors on danse", "Other", &t));
        assert!(same_song("Alors on danse", "", &t));
        assert!(!same_song("Papaoutai", "Stromae", &t));
    }
}
