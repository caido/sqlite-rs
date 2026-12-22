use std::io::{self, Read};

use memchr::memmem::Finder;

use crate::{
    errors::MatcherError,
    utils::{Segment, compile_segments},
};

const STREAM_CHUNK: usize = 16 * 1024;

/// Compiled `LIKE` pattern, cached across rows through SQLite auxdata.
pub enum Matcher {
    /// No `_`: lowercase literals that must appear in order.
    Ordered {
        finders: Vec<Finder<'static>>,
        case_sensitive: bool,
    },
    /// At least one `_`: segments matched over the buffered stream.
    WithAny {
        segments: Vec<Segment>,
        case_sensitive: bool,
    },
}

impl Matcher {
    pub fn compile(pattern: &[u8], case_sensitive: bool) -> Self {
        let segments = compile_segments(pattern, case_sensitive);
        if segments.iter().any(|s| matches!(s, Segment::Any)) {
            return Self::WithAny {
                segments,
                case_sensitive,
            };
        }

        let finders = segments
            .into_iter()
            .filter_map(|s| match s {
                Segment::Literal(f) => Some(*f),
                _ => None,
            })
            .collect();
        Self::Ordered {
            finders,
            case_sensitive,
        }
    }

    pub fn find_in<R: Read>(&self, reader: R, skip: usize) -> Result<bool, MatcherError> {
        match self {
            Self::Ordered {
                finders,
                case_sensitive,
            } => fast_path_ordered_segments(reader, finders, skip, *case_sensitive),
            Self::WithAny {
                segments,
                case_sensitive,
            } => slow_path_with_any(reader, segments, skip, *case_sensitive),
        }
    }
}

/// Finds each literal after the end of the previous one, over a byte stream.
///
/// Leftmost matching is optimal for `%`-separated literals, so no
/// backtracking is needed. The window keeps `len - 1` bytes of the current
/// literal's prefix so matches spanning chunks are found.
fn fast_path_ordered_segments<R: Read>(
    mut reader: R,
    finders: &[Finder<'static>],
    mut skip: usize,
    case_sensitive: bool,
) -> Result<bool, MatcherError> {
    let Some(longest) = finders.iter().map(|f| f.needle().len()).max() else {
        return Ok(true);
    };

    let mut buf = vec![0u8; longest - 1 + STREAM_CHUNK];
    let mut kept = 0;
    let mut current = 0;

    loop {
        let n = reader.read(&mut buf[kept..kept + STREAM_CHUNK])?;
        if n == 0 {
            return Ok(false);
        }
        let mut end = kept + n;

        if skip > 0 {
            if skip >= n {
                skip -= n;
                continue;
            }
            buf.copy_within(kept + skip..end, kept);
            end -= skip;
            skip = 0;
        }

        if !case_sensitive {
            buf[kept..end].make_ascii_lowercase();
        }

        let mut pos = 0;
        while let Some(i) = finders[current].find(&buf[pos..end]) {
            pos += i + finders[current].needle().len();
            current += 1;
            if current == finders.len() {
                return Ok(true);
            }
        }

        let keep = (finders[current].needle().len() - 1).min(end - pos);
        buf.copy_within(end - keep..end, 0);
        kept = keep;
    }
}

/// Matches each `%`-separated group at its leftmost position, using a bounded
/// buffer that retains only bytes needed by the current group.
///
/// The leftmost match of a group leaves the most room for the next ones, so
/// backtracking never crosses a `Skip`: on mismatch, only the group's start
/// moves forward, guided by the next hit of its first literal.
fn slow_path_with_any<R: Read>(
    mut reader: R,
    segments: &[Segment],
    mut skip: usize,
    case_sensitive: bool,
) -> Result<bool, MatcherError> {
    let mut buf = Vec::new();
    let mut eof = false;
    let mut group_start = 0;
    let mut pos = 0;

    loop {
        let group_end = segments[group_start..]
            .iter()
            .position(|s| matches!(s, Segment::Skip))
            .map_or(segments.len(), |i| group_start + i);

        match find_group(&segments[group_start..group_end], &buf, pos, eof) {
            Group::Found(end) => {
                if group_end == segments.len() {
                    return Ok(true);
                }
                group_start = group_end + 1;
                pos = end;
            }
            Group::Missing => return Ok(false),
            Group::Pending(from) => {
                buf.drain(..from);
                pos = 0;
                eof = !read_more(&mut reader, &mut buf, &mut skip, case_sensitive)?;
            }
        }
    }
}

/// Appends the next bytes past `skip`, lowercased; returns `false` at EOF.
fn read_more<R: Read>(
    reader: &mut R,
    buf: &mut Vec<u8>,
    skip: &mut usize,
    case_sensitive: bool,
) -> io::Result<bool> {
    loop {
        let len = buf.len();
        buf.resize(len + STREAM_CHUNK, 0);
        let n = reader.read(&mut buf[len..])?;
        let dropped = n.min(*skip);
        *skip -= dropped;
        buf.copy_within(len + dropped..len + n, len);
        buf.truncate(len + n - dropped);

        if n == 0 {
            return Ok(false);
        }
        if n > dropped {
            if !case_sensitive {
                buf[len..].make_ascii_lowercase();
            }
            return Ok(true);
        }
    }
}

enum Group {
    /// Matched, ending at this offset.
    Found(usize),
    /// No match starts before this offset, more input is needed past it.
    Pending(usize),
    Missing,
}

/// Longest UTF-8 character, so the most bytes one `_` can match.
const MAX_ANY_LEN: usize = 4;

/// Finds the leftmost match of a `Skip`-free group starting at or after `from`.
///
/// The group's first literal is searched for, then the starts that its leading
/// `_`s allow before the hit are tried from left to right. Starts further left
/// cannot reach the hit, and no earlier hit exists for them to match.
fn find_group(group: &[Segment], hay: &[u8], mut from: usize, eof: bool) -> Group {
    let leading = group
        .iter()
        .take_while(|s| matches!(s, Segment::Any))
        .count();
    let Some(Segment::Literal(finder)) = group.get(leading) else {
        return find_any_group(group, hay, from, eof);
    };
    let max_leading_len = leading * MAX_ANY_LEN;

    loop {
        // Each leading `_` takes at least one byte.
        let search_from = from + leading;
        let hit = hay
            .get(search_from..)
            .and_then(|rest| finder.find(rest))
            .map(|i| search_from + i);
        let Some(hit) = hit else {
            if eof {
                return Group::Missing;
            }
            // The literal may be split by the end of the buffer.
            let tail = hay.len().saturating_sub(finder.needle().len() - 1);
            return Group::Pending(tail.saturating_sub(max_leading_len).max(from));
        };

        let first = hit.saturating_sub(max_leading_len).max(from);
        let last = hit - leading;
        for start in first..=last {
            match match_at(group, hay, start, eof) {
                Step::Match(end) => return Group::Found(end),
                Step::Mismatch => {}
                Step::NeedMore => return Group::Pending(start),
            }
        }
        from = last + 1;
    }
}

/// `find_group` for a group made only of `_`, which has no literal to search.
fn find_any_group(group: &[Segment], hay: &[u8], from: usize, eof: bool) -> Group {
    for start in from..hay.len() {
        match match_at(group, hay, start, eof) {
            Step::Match(end) => return Group::Found(end),
            Step::Mismatch => {}
            Step::NeedMore => return Group::Pending(start),
        }
    }
    if eof {
        Group::Missing
    } else {
        Group::Pending(hay.len())
    }
}

enum Step {
    Match(usize),
    Mismatch,
    NeedMore,
}

/// Matches a `Skip`-free group anchored at `pos`.
fn match_at(group: &[Segment], hay: &[u8], mut pos: usize, eof: bool) -> Step {
    for segment in group {
        let rest = &hay[pos..];
        match segment {
            Segment::Literal(f) => {
                let needle = f.needle();
                if rest.len() < needle.len() {
                    return if !eof && needle.starts_with(rest) {
                        Step::NeedMore
                    } else {
                        Step::Mismatch
                    };
                }
                if !rest.starts_with(needle) {
                    return Step::Mismatch;
                }
                pos += needle.len();
            }
            Segment::Any => match any_len(rest, eof) {
                Some(0) => return Step::Mismatch,
                Some(n) => pos += n,
                None => return Step::NeedMore,
            },
            Segment::Skip => unreachable!("groups are split on Skip"),
        }
    }
    Step::Match(pos)
}

/// Bytes taken by one `_` at the start of `hay`: a whole UTF-8 character, or
/// a single byte when the sequence is invalid. `None` when more input could
/// change the answer.
fn any_len(hay: &[u8], eof: bool) -> Option<usize> {
    let Some(&lead) = hay.first() else {
        return if eof { Some(0) } else { None };
    };
    let width = match lead {
        0xC2..=0xDF => 2,
        0xE0..=0xEF => 3,
        0xF0..=0xF4 => 4,
        _ => return Some(1),
    };
    match std::str::from_utf8(&hay[..width.min(hay.len())]) {
        Ok(_) => Some(width),
        Err(e) if e.error_len().is_none() && !eof => None,
        Err(_) => Some(1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn matches(pattern: &str, haystack: &[u8]) -> bool {
        Matcher::compile(pattern.as_bytes(), false)
            .find_in(haystack, 0)
            .unwrap()
    }

    fn matches_case_sensitive(pattern: &str, haystack: &[u8]) -> bool {
        Matcher::compile(pattern.as_bytes(), true)
            .find_in(haystack, 0)
            .unwrap()
    }

    /// Feeds one byte per `read` to exercise matches spanning chunks.
    struct Trickle<'a>(&'a [u8]);

    impl Read for Trickle<'_> {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            let Some((&b, rest)) = self.0.split_first() else {
                return Ok(0);
            };
            buf[0] = b;
            self.0 = rest;
            Ok(1)
        }
    }

    #[test]
    fn case_sensitive_ordered_literals() {
        assert!(matches_case_sensitive("needle%tail", b"needle---tail"));
        assert!(!matches_case_sensitive("needle%tail", b"NEEDLE---tail"));
        assert!(!matches_case_sensitive("needle%tail", b"needle---TAIL"));
    }

    #[test]
    fn case_sensitive_literals_with_any_and_skip() {
        assert!(matches_case_sensitive("a_%Z", b"--aX---Z--"));
        assert!(!matches_case_sensitive("a_%Z", b"--aX---z--"));
        assert!(!matches_case_sensitive("a_%Z", b"--AX---Z--"));
    }

    #[test]
    fn case_sensitive_matches_span_chunks() {
        for pattern in ["needle%tail", "ne_dle%tail"] {
            let matcher = Matcher::compile(pattern.as_bytes(), true);

            assert!(matcher.find_in(Trickle(b"..needle..tail.."), 0).unwrap());
            assert!(!matcher.find_in(Trickle(b"..needle..TAIL.."), 0).unwrap());
        }
    }

    #[test]
    fn case_sensitive_offset_skips_prefix() {
        let matcher = Matcher::compile(b"needle", true);

        assert!(!matcher.find_in(&b"NEEDLE"[..], 0).unwrap());
        assert!(matcher.find_in(&b"NEEDLE--needle"[..], 8).unwrap());
    }

    #[test]
    fn literals_are_case_insensitive_and_ordered() {
        assert!(matches("hello", b"say HeLLo world"));
        assert!(matches("say%WORLD", b"say hello world"));
        assert!(!matches("world%say", b"say hello world"));
        assert!(matches("", b"anything"));
        assert!(matches("%%", b""));
        assert!(!matches("x", b""));
    }

    #[test]
    fn underscore_matches_one_character() {
        assert!(matches("h_llo", b"xx HALLO yy"));
        assert!(matches("a_c", "aéc".as_bytes()));
        assert!(!matches("a__c", "aéc".as_bytes()));
        assert!(matches("a_c", b"a\xFFc"));
        assert!(matches("a_c", b"a\xE2c"));
        assert!(!matches("a_c", b"ac"));
        assert!(matches("_", b"z"));
        assert!(!matches("_", b""));
        assert!(matches("a_%z", b"ab----Z"));
        assert!(matches("%_%", b"z"));
        assert!(!matches("a_", b"a"));
    }

    #[test]
    fn backtracks_to_next_literal_hit() {
        assert!(matches("test_oui", b"testXtestYoui"));
        assert!(matches("te%test_oui", b"te---testX---te---testYoui"));
        assert!(!matches("te%test_oui", b"te---testX---testYnon"));
        assert!(matches("a_c", b"axxa_c"));
        assert!(matches("aa_b", b"aaaxb"));
        assert!(matches("_%z", b"..z"));
        assert!(!matches("_%z", b"z"));
        assert!(matches("_b", b"aab"));
    }

    #[test]
    fn matches_span_chunks() {
        for pattern in ["needle%tail", "ne_dle%tail"] {
            let m = Matcher::compile(pattern.as_bytes(), false);
            assert!(m.find_in(Trickle(b"..NEEDLE..TAIL.."), 0).unwrap());
            assert!(!m.find_in(Trickle(b"..TAIL..NEEDLE.."), 0).unwrap());
        }
        let m = Matcher::compile(b"a_c", false);
        assert!(m.find_in(Trickle("xaéc".as_bytes()), 0).unwrap());
        assert!(!m.find_in(Trickle("xaé".as_bytes()), 0).unwrap());
    }

    #[test]
    fn offset_skips_prefix() {
        for pattern in ["abc", "a_c"] {
            let m = Matcher::compile(pattern.as_bytes(), false);
            assert!(m.find_in(&b"abc---abc"[..], 3).unwrap());
            assert!(!m.find_in(&b"abc------"[..], 1).unwrap());
        }
    }

    /// Checks the whole haystack in one read, then one byte per read.
    fn assert_matches(pattern: &str, haystack: &[u8], expected: bool) {
        let m = Matcher::compile(pattern.as_bytes(), false);
        assert_eq!(
            m.find_in(haystack, 0).unwrap(),
            expected,
            "{pattern:?} on {haystack:?}"
        );
        assert_eq!(
            m.find_in(Trickle(haystack), 0).unwrap(),
            expected,
            "{pattern:?} on {haystack:?}, one byte per read"
        );
    }

    #[test]
    fn leading_any_before_literal() {
        assert_matches("%_erver: %", b"Date: x\r\nServer: y", true);
        assert_matches("_erver", b"erver", false);
        assert_matches("_erver", b"erver erver", true);
        assert_matches("__c", b"abc", true);
        assert_matches("__c", b"bc", false);
        assert_matches("__c", b"cc-c", true);
        assert_matches("_b_d", b"abxxabcd", true);
        assert_matches("_b_d", b"abxxabcx", false);
    }

    #[test]
    fn leading_any_takes_multi_byte_and_invalid_characters() {
        // The end of the first group tells how many bytes the `_`s took.
        for c in ["é", "€", "😀"] {
            assert_matches("a_b", format!("a{c}b").as_bytes(), true);
            assert_matches("a%_b", format!("a{c}b").as_bytes(), true);
            assert_matches("__b", format!("{c}{c}b").as_bytes(), true);
            assert_matches("_b%_b", format!("{c}b{c}b").as_bytes(), true);
            assert_matches("_b%_b", format!("{c}bb").as_bytes(), false);
        }
        // A start inside a character takes its continuation bytes one by one.
        assert_matches("__b", "€b".as_bytes(), true);
        assert_matches("___b", "€b".as_bytes(), false);
        assert_matches("__b", "éb".as_bytes(), false);

        assert_matches("_b", b"\xFFb", true);
        assert_matches("__b", b"\xE2\x82b", true);
        assert_matches("___b", b"\xE2\x82b", false);
        assert_matches("_b", b"\xF0b", true);
        assert_matches("_\u{e9}", b"\xC3\xC3\xA9", true);
    }

    #[test]
    fn leading_any_ignores_literal_too_close_to_previous_group() {
        assert_matches("ab%_b", b"abb", false);
        assert_matches("ab%_b", b"abb-b", true);
        assert_matches("ab%_b", b"abxb", true);
        assert_matches("a%__b", b"axb", false);
        assert_matches("a%__b", b"axbb", true);
        assert_matches("a%__b", b"a\xC3\xA9b", false);
        assert_matches("a%__b", b"a\xC3\xA9xb", true);
    }

    #[test]
    fn leading_any_tries_leftmost_start_first() {
        // Taking the later start would leave no `c` after the group.
        assert_matches("_a_%c", b"xaaac", true);
        assert_matches("_a_%c", b"xaac", true);
        assert_matches("_a_%c", b"xac", false);
    }

    #[test]
    fn leading_any_matches_across_full_chunks() {
        for (pattern, tail) in [("_needle", "énEEdle"), ("__needle", "😀😀needle")] {
            for shift in 0..=tail.len() {
                let mut haystack = vec![b'.'; STREAM_CHUNK - shift];
                haystack.extend_from_slice(tail.as_bytes());
                assert!(matches(pattern, &haystack), "{pattern:?} at -{shift}");
                haystack.pop();
                assert!(!matches(pattern, &haystack), "{pattern:?} at -{shift}");
            }
        }
    }

    #[test]
    fn leading_any_keeps_buffer_bounded() {
        let group = compile_segments(b"__needle", false);
        let hay = vec![b'.'; STREAM_CHUNK];
        let Group::Pending(from) = find_group(&group, &hay, 0, false) else {
            panic!("expected to need more input");
        };
        assert_eq!(hay.len() - from, 2 * MAX_ANY_LEN + "needle".len() - 1);
    }
}
