//! Words in Thai, Lao, Khmer and Myanmar text, which is written without spaces between them:
//! where a line may break in it.
//!
//! JasperReports fills with the lines `java.text.BreakIterator` gives. Java has a dictionary for
//! Thai alone, used when the Java runtime's own locale is Thai (`-Duser.language=th`; the
//! report's locale does not count); otherwise, and in the other three scripts, it breaks at
//! spaces only and cuts what does not fit between characters. The PDF it writes breaks at spaces
//! only too, unless the report sets `net.sf.jasperreports.export.pdf.force.linebreak.policy`. Here the words are found
//! whatever the locale, in the four scripts, with the ICU project's dictionaries (feature
//! `dictionary-breaks`) or its much smaller LSTM models (`model-breaks`, what the WebAssembly
//! build has). Without either, Thai and Lao lines break at what surely starts or ends a
//! syllable.
//!
//! Both dictionaries take the longest word they find each time, and are now and then wrong the
//! same way (`ให้ท่า|นท|ราบ` for `ให้|ท่าน|ทราบ`).

use unicode_linebreak::{break_property, BreakClass};

/// Whether `c` is a letter or sign of a script whose words need a dictionary (its digits and
/// punctuation do not: they have line-break rules of their own).
pub(crate) fn needs_words(c: char) -> bool {
    // Thai and Lao; Myanmar; Khmer and Tai Le to Tai Tham; Myanmar Extended-B, -A and Tai Viet.
    matches!(c as u32, 0x0E00..=0x0EFF | 0x1000..=0x109F | 0x1780..=0x17FF | 0x1950..=0x1AAF | 0xA9E0..=0xA9FF | 0xAA60..=0xAADF)
        && break_property(c as u32) == BreakClass::ComplexContext
}

const ZERO_WIDTH_SPACE: char = '\u{200B}';

/// Adds to `out` the byte offsets where a line may break around and inside the words of
/// `paragraph` in these scripts, in order: between words, and after a zero-width space next to
/// them, the break a text asks for itself.
pub(crate) fn breaks(paragraph: &str, out: &mut Vec<usize>) {
    let mut chars = paragraph.char_indices().peekable();
    let mut before: Option<char> = None;
    while let Some((start, c)) = chars.next() {
        if !needs_words(c) {
            if let (ZERO_WIDTH_SPACE, Some(&(i, next))) = (c, chars.peek()) {
                if (needs_words(next) || before.is_some_and(needs_words)) && !matches!(next, ' ' | ZERO_WIDTH_SPACE) {
                    out.push(i);
                }
            }
            before = Some(c);
            continue;
        }
        let mut last = c;
        while let Some((_, c)) = chars.next_if(|&(_, c)| needs_words(c)) {
            last = c;
        }
        let end = chars.peek().map_or(paragraph.len(), |&(i, _)| i);
        let after = chars.peek().map(|&(_, c)| c);
        run(&paragraph[start..end], start, before, after, out);
        before = Some(last);
    }
}

/// The breaks of one run of letters, `at` bytes into its paragraph, between the characters
/// `before` and `after`.
#[cfg(any(feature = "dictionary-breaks", feature = "model-breaks"))]
fn run(text: &str, at: usize, before: Option<char>, after: Option<char>, out: &mut Vec<usize>) {
    // As Java's dictionary does: `ราคา|1250|บาท`, `ภาษา|ไทย|and`.
    let other_word = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
    if other_word(before) {
        out.push(at);
    }
    #[cfg(feature = "dictionary-breaks")]
    let segmenter = icu_segmenter::LineSegmenter::new_dictionary(Default::default());
    #[cfg(not(feature = "dictionary-breaks"))]
    let segmenter = icu_segmenter::LineSegmenter::new_lstm(Default::default());
    for i in segmenter.segment_str(text) {
        // Not at the ends, nor where a word the dictionary lacks was cut in a syllable.
        if i > 0 && i < text.len() && !text[i..].starts_with(starts_no_line) && !text[..i].ends_with(ends_no_line) {
            out.push(at + i);
        }
    }
    if other_word(after) {
        out.push(at + text.len());
    }
}

/// Thai and Lao signs that belong with what is before them: the vowels written after their
/// consonant (ะ า ำ ๅ) and the signs that shorten and repeat a word (ฯ ๆ).
#[cfg(any(feature = "dictionary-breaks", feature = "model-breaks"))]
fn starts_no_line(c: char) -> bool {
    matches!(c as u32, 0x0E2F | 0x0E30 | 0x0E32 | 0x0E33 | 0x0E45 | 0x0E46 | 0x0EAF | 0x0EB0 | 0x0EB2 | 0x0EB3 | 0x0EC6)
}

/// Thai and Lao vowels written before their consonant (เ แ โ ใ ไ).
#[cfg(any(feature = "dictionary-breaks", feature = "model-breaks"))]
fn ends_no_line(c: char) -> bool {
    matches!(c as u32, 0x0E40..=0x0E44 | 0x0EC0..=0x0EC4)
}

/// Without a dictionary: before a leading vowel (เ แ โ ใ ไ) and after a sign that ends a
/// syllable (ะ ำ ๆ ฯ), in Thai and Lao.
#[cfg(not(any(feature = "dictionary-breaks", feature = "model-breaks")))]
fn run(text: &str, at: usize, _before: Option<char>, _after: Option<char>, out: &mut Vec<usize>) {
    let mark =
        |c: char| matches!(c as u32, 0x0E31 | 0x0E34..=0x0E3A | 0x0E47..=0x0E4E | 0x0EB1 | 0x0EB4..=0x0EBC | 0x0EC8..=0x0ECE);
    let mut prev = None;
    for (i, c) in text.char_indices() {
        let leading = matches!(c as u32, 0x0E40..=0x0E44 | 0x0EC0..=0x0EC4);
        let ended =
            prev.is_some_and(|p| matches!(p as u32, 0x0E30 | 0x0E33 | 0x0E46 | 0x0E2F | 0x0EB0 | 0x0EB3 | 0x0EC6 | 0x0EAF));
        if prev.is_some() && !mark(c) && (leading || ended) {
            out.push(at + i);
        }
        prev = Some(c);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `text` with a `|` wherever a line may break.
    fn cut(text: &str) -> String {
        let mut at = Vec::new();
        breaks(text, &mut at);
        assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
        let mut out = text.to_string();
        for i in at.into_iter().rev() {
            out.insert(i, '|');
        }
        out
    }

    #[test]
    fn other_scripts_have_no_words_to_find() {
        for text in ["", "Hello world", "漢字とかな", "مرحبا بالعالم", "नमस्ते", "๑๒๓", "฿100"]
        {
            assert_eq!(cut(text), text);
        }
    }

    #[test]
    fn zero_width_spaces_are_breaks_next_to_these_scripts() {
        assert_eq!(cut("ก\u{200B}ข"), "ก\u{200B}|ข");
        assert_eq!(cut("ก\u{200B}100"), "ก\u{200B}|100");
        assert_eq!(cut("100\u{200B}ก"), "100\u{200B}|ก");
        assert_eq!(cut("ก\u{200B}฿100"), "ก\u{200B}|฿100");
        // Not at the end of the text, before a space, nor in the text of other scripts.
        assert_eq!(cut("ก\u{200B}"), "ก\u{200B}");
        assert_eq!(cut("ก\u{200B}\u{200B} ข"), "ก\u{200B}\u{200B} ข");
        assert_eq!(cut("100\u{200B}kg"), "100\u{200B}kg");
    }

    #[test]
    #[cfg(feature = "dictionary-breaks")]
    fn words_come_from_the_dictionaries() {
        // What Java's BreakIterator gives with -Duser.language=th.
        assert_eq!(cut("รายงานนี้แสดงยอดขายของทุกสาขาในเดือนมกราคม"), "รายงาน|นี้|แสดง|ยอด|ขาย|ของ|ทุก|สาขา|ใน|เดือน|มกราคม");
        assert_eq!(cut("ราคา1250บาทและ๑๒๓๔บาท"), "ราคา|1250|บาท|และ|๑๒๓๔|บาท");
        // Spaces and punctuation keep the rules they have in every script (UAX #14).
        assert_eq!(cut("(ประเทศไทย) และ/หรือ"), "(ประเทศไทย) และ/หรือ");
        // The signs that repeat and shorten a word stay with it.
        assert_eq!(cut("กรุงเทพฯและหลายๆหน้า"), "กรุงเทพฯ|และ|หลายๆ|หน้า");
        // A word it does not know is not cut before a vowel that follows its consonant.
        assert!(!cut("รายละเอียด").contains("|ะ"));
        // "The Lao language", "Khmer has no spaces", "the speech of the Burmese language".
        assert_eq!(cut("ພາສາລາວ"), "ພາສາ|ລາວ");
        assert_eq!(cut("ភាសាខ្មែរមិនមាន"), "ភាសាខ្មែរ|មិន|មាន");
        assert_eq!(cut("မြန်မာဘာသာစကားတွင်"), "မြန်မာဘာသာ|စကား|တွင်");
    }

    #[test]
    #[cfg(all(feature = "model-breaks", not(feature = "dictionary-breaks")))]
    fn words_come_from_the_models() {
        assert_eq!(cut("รายงานนี้แสดงยอดขาย"), "รายงาน|นี้|แสดง|ยอด|ขาย");
        assert_eq!(cut("ພາສາລາວ"), "ພາສາ|ລາວ");
        assert_eq!(cut("ភាសាខ្មែរមិនមាន"), "ភាសាខ្មែរ|មិន|មាន");
        assert_eq!(cut("ဘာသာစကားတွင်"), "ဘာသာ|စကား|တွင်");
    }

    #[test]
    #[cfg(not(any(feature = "dictionary-breaks", feature = "model-breaks")))]
    fn syllables_without_a_dictionary() {
        assert_eq!(cut("สวัสดีครับเราไปโรงเรียน"), "สวัสดีครับ|เรา|ไป|โรง|เรียน");
    }
}
