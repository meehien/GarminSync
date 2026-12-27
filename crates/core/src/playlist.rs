//! Playlists on the watch, as Garmin Express writes them: a file
//! <name>.m3u8 in the folder of the MEDIA_PLAYLIST data type (Music), one
//! track per line as its path from the root of the storage with
//! backslashes, CRLF line ends, UTF-8 without BOM and no #EXTM3U lines. The
//! watch indexes the file and makes the playlist from it.

/// The file for these tracks ("/" separated paths from the storage root).
pub fn m3u8(tracks: &[String]) -> Vec<u8> {
    let mut out = String::new();
    for t in tracks {
        out.push_str(&t.replace('/', "\\"));
        out.push_str("\r\n");
    }
    out.into_bytes()
}

/// The track paths of a playlist file, "/" separated. Comment lines and a
/// BOM are skipped, so playlists made by other programs read as well.
pub fn tracks(file: &[u8]) -> Vec<String> {
    let text = String::from_utf8_lossy(file);
    text.trim_start_matches('\u{feff}')
        .lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .map(|l| l.replace('\\', "/").trim_start_matches('/').to_string())
        .collect()
}

/// A file name for a playlist called `name`: characters Windows does not
/// allow in file names become "_", and characters above U+FFFF (emoji) become
/// U+25A1, as Express names every file it writes over MTP.
pub fn file_name(name: &str) -> String {
    let clean: String = name
        .trim()
        .chars()
        .map(|c| match c {
            '\u{10000}'.. => '\u{25a1}',
            c if "<>:\"/\\|?*".contains(c) || c.is_control() => '_',
            c => c,
        })
        .collect();
    format!("{}.m3u8", if clean.is_empty() { "Playlist".to_string() } else { clean })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn writes_what_express_writes_and_reads_it_back() {
        let t = vec!["Music/Daft Punk/Discovery/01 one more time.mp3".to_string(), "Music/x.m4a".to_string()];
        let b = m3u8(&t);
        assert_eq!(b, b"Music\\Daft Punk\\Discovery\\01 one more time.mp3\r\nMusic\\x.m4a\r\n");
        assert_eq!(tracks(&b), t);
        assert_eq!(tracks("\u{feff}#EXTM3U\r\n#EXTINF:1,a\r\n\\Music\\a.mp3\n".as_bytes()), ["Music/a.mp3"]);
        assert_eq!(file_name(" Run: fast/slow "), "Run_ fast_slow.m3u8");
        assert_eq!(file_name("  "), "Playlist.m3u8");
    }

    #[test]
    fn a_name_has_no_character_above_ffff() {
        assert_eq!(file_name("Caf\u{e9} \u{1f3c3}\u{1f3b5} mix"), "Caf\u{e9} \u{25a1}\u{25a1} mix.m3u8");
    }

    #[test]
    fn names_outside_ascii_are_utf8_without_bom() {
        let t = vec!["Music/Bj\u{f6}rk/\u{65e5}\u{672c}/01 \u{e9}t\u{e9}.mp3".to_string()];
        let b = m3u8(&t);
        assert_eq!(b, b"Music\\Bj\xc3\xb6rk\\\xe6\x97\xa5\xe6\x9c\xac\\01 \xc3\xa9t\xc3\xa9.mp3\r\n");
        assert_eq!(tracks(&b), t);
    }
}
