/// Stack-allocated 4-symbol Soundex code (zero heap allocations).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SoundexCode([char; 4]);

#[inline]
fn soundex_digit(c: char) -> char {
    match c {
        'b' | 'f' | 'p' | 'v' => '1',
        'c' | 'g' | 'j' | 'k' | 'q' | 's' | 'x' | 'z' => '2',
        'd' | 't' => '3',
        'l' => '4',
        'm' | 'n' => '5',
        'r' => '6',
        'h' | 'w' => '9',
        _ => '0',
    }
}

/// Computes the 4-symbol Soundex encoding of a lowercase word without heap
/// allocation, returning `None` for empty inputs instead of panicking.
///
/// Semantics match `natural::phonetics::soundex`: the leading character is
/// preserved verbatim, `'h'`/`'w'` are ignored prior to adjacent-code
/// deduplication, and vowels/other symbols (`'0'`) separate identical digits
/// before being dropped.
#[inline]
fn soundex_code(word: &str) -> Option<SoundexCode> {
    let mut chars = word.chars();
    let first = chars.next()?;
    let mut out = ['0'; 4];
    out[0] = first;
    let mut len = 1usize;
    let mut prev = first;

    for c in chars {
        let digit = soundex_digit(c);
        if digit == '9' || digit == prev {
            continue;
        }
        prev = digit;
        if digit != '0' {
            out[len] = digit;
            len += 1;
            if len == 4 {
                break;
            }
        }
    }

    Some(SoundexCode(out))
}

/// Computes Levenshtein distance over byte slices (ASCII fast path) using a
/// caller-owned reusable row buffer and early row-minimum pruning.
///
/// Returns `None` as soon as the edit distance is guaranteed to be `>= max_dist`.
#[inline]
fn levenshtein_ascii_bounded(
    a: &[u8],
    b: &[u8],
    max_dist: usize,
    dp: &mut Vec<usize>,
) -> Option<usize> {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let n = short.len();
    let m = long.len();
    if m - n >= max_dist {
        return None;
    }
    if n == 0 {
        return Some(m);
    }

    dp.clear();
    dp.extend(0..=n);

    for (i, &lb) in long.iter().enumerate() {
        let mut prev_diag = dp[0];
        dp[0] = i + 1;
        let mut row_min = dp[0];

        for (j, &sb) in short.iter().enumerate() {
            let cost = usize::from(lb != sb);
            let above = dp[j + 1];
            let left = dp[j];
            let cell = (above + 1).min(left + 1).min(prev_diag + cost);
            prev_diag = above;
            dp[j + 1] = cell;
            if cell < row_min {
                row_min = cell;
            }
        }

        if row_min >= max_dist {
            return None;
        }
    }

    let dist = dp[n];
    (dist < max_dist).then_some(dist)
}

/// Computes Levenshtein distance over Unicode scalar slices using a reusable
/// row buffer and early row-minimum pruning.
#[inline]
fn levenshtein_chars_bounded(
    a: &[char],
    b: &[char],
    max_dist: usize,
    dp: &mut Vec<usize>,
) -> Option<usize> {
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    let n = short.len();
    let m = long.len();
    if m - n >= max_dist {
        return None;
    }
    if n == 0 {
        return Some(m);
    }

    dp.clear();
    dp.extend(0..=n);

    for (i, &lc) in long.iter().enumerate() {
        let mut prev_diag = dp[0];
        dp[0] = i + 1;
        let mut row_min = dp[0];

        for (j, &sc) in short.iter().enumerate() {
            let cost = usize::from(lc != sc);
            let above = dp[j + 1];
            let left = dp[j];
            let cell = (above + 1).min(left + 1).min(prev_diag + cost);
            prev_diag = above;
            dp[j + 1] = cell;
            if cell < row_min {
                row_min = cell;
            }
        }

        if row_min >= max_dist {
            return None;
        }
    }

    let dist = dp[n];
    (dist < max_dist).then_some(dist)
}

struct PreparedWord<'a> {
    original: &'a str,
    lower: String,
    is_ascii: bool,
    chars: Vec<char>,
    char_len: usize,
    soundex: SoundexCode,
}

/// Applies custom word corrections to transcribed text using fuzzy matching.
///
/// This function corrects words in the input text by finding the best matches
/// from a list of custom words using a combination of:
/// - Levenshtein distance for string similarity
/// - Soundex phonetic matching for pronunciation similarity
///
/// # Arguments
/// * `text` - The input text to correct
/// * `custom_words` - List of custom words to match against
/// * `threshold` - Maximum similarity score to accept (0.0 = exact match, 1.0 = any match)
///
/// # Returns
/// The corrected text with custom words applied
pub fn apply_custom_words(text: &str, custom_words: &[String], threshold: f64) -> String {
    if custom_words.is_empty() || threshold <= 0.0 {
        return text.to_string();
    }

    // Precompute lowercase, char slice, and Soundex once per dictionary entry
    // instead of recomputing them for every (word, custom_word) pair.
    let prepared: Vec<PreparedWord<'_>> = custom_words
        .iter()
        .filter_map(|w| {
            let lower = w.to_lowercase();
            let soundex = soundex_code(&lower)?;
            let is_ascii = lower.is_ascii();
            let chars = if is_ascii {
                Vec::new()
            } else {
                lower.chars().collect()
            };
            let char_len = if is_ascii { lower.len() } else { chars.len() };
            Some(PreparedWord {
                original: w.as_str(),
                lower,
                is_ascii,
                chars,
                char_len,
                soundex,
            })
        })
        .collect();

    if prepared.is_empty() {
        return text.to_string();
    }

    let mut out = String::with_capacity(text.len());
    let mut dp_buf: Vec<usize> = Vec::with_capacity(64);
    let mut cleaned_buf = String::with_capacity(64);
    let mut word_chars: Vec<char> = Vec::with_capacity(64);
    let mut first_word = true;

    for word in text.split_whitespace() {
        if !first_word {
            out.push(' ');
        }
        first_word = false;

        let trimmed = word.trim_matches(|c: char| !c.is_alphabetic());
        if trimmed.is_empty() {
            out.push_str(word);
            continue;
        }

        cleaned_buf.clear();
        for c in trimmed.chars() {
            for lc in c.to_lowercase() {
                cleaned_buf.push(lc);
            }
        }

        // Skip extremely long words to avoid performance issues
        if cleaned_buf.len() > 50 {
            out.push_str(word);
            continue;
        }

        let Some(word_soundex) = soundex_code(&cleaned_buf) else {
            out.push_str(word);
            continue;
        };

        let word_is_ascii = cleaned_buf.is_ascii();
        let word_byte_len = cleaned_buf.len();
        let word_char_len = if word_is_ascii {
            word_byte_len
        } else {
            word_chars.clear();
            word_chars.extend(cleaned_buf.chars());
            word_chars.len()
        };

        let mut best_match: Option<&str> = None;
        let mut best_score = f64::MAX;

        for cand in &prepared {
            // Skip if byte lengths differ by more than 5 (matches original heuristic)
            if word_byte_len.abs_diff(cand.lower.len()) > 5 {
                continue;
            }

            // Fast path: exact case-insensitive match always achieves score 0.0
            if cleaned_buf == cand.lower {
                if 0.0 < threshold && 0.0 < best_score {
                    best_match = Some(cand.original);
                    break;
                }
                continue;
            }

            let phonetic_match = word_soundex == cand.soundex;
            let weight = if phonetic_match { 0.3 } else { 1.0 };
            let max_len = word_byte_len.max(cand.lower.len()) as f64;
            let cutoff = best_score.min(threshold);

            // Strict edit-distance upper bound: we need (dist / max_len) * weight < cutoff,
            // i.e. dist < (cutoff * max_len) / weight.
            let max_edits_f = (cutoff * max_len) / weight;
            if max_edits_f <= 0.0 {
                continue;
            }
            let max_edits = max_edits_f.ceil() as usize;
            if word_char_len.abs_diff(cand.char_len) >= max_edits {
                continue;
            }

            let dist = if word_is_ascii && cand.is_ascii {
                levenshtein_ascii_bounded(
                    cleaned_buf.as_bytes(),
                    cand.lower.as_bytes(),
                    max_edits,
                    &mut dp_buf,
                )
            } else {
                if word_is_ascii {
                    word_chars.clear();
                    word_chars.extend(cleaned_buf.chars());
                }
                if cand.is_ascii {
                    let cand_chars: Vec<char> = cand.lower.chars().collect();
                    levenshtein_chars_bounded(&word_chars, &cand_chars, max_edits, &mut dp_buf)
                } else {
                    levenshtein_chars_bounded(&word_chars, &cand.chars, max_edits, &mut dp_buf)
                }
            };

            let Some(levenshtein_dist) = dist else {
                continue;
            };

            let levenshtein_score = levenshtein_dist as f64 / max_len;
            let combined_score = levenshtein_score * weight;

            if combined_score < threshold && combined_score < best_score {
                best_match = Some(cand.original);
                best_score = combined_score;
            }
        }

        if let Some(replacement) = best_match {
            let (prefix, suffix) = extract_punctuation(word);
            out.push_str(prefix);
            write_preserved_case(&mut out, word, replacement);
            out.push_str(suffix);
        } else {
            out.push_str(word);
        }
    }

    out
}

/// Appends `replacement` into `out` while preserving the case pattern of `original`.
fn write_preserved_case(out: &mut String, original: &str, replacement: &str) {
    // Only alphabetic characters carry case information. Looking at the raw
    // `chars()` would let a leading emoji or CJK punctuation suppress the
    // uppercase detection entirely.
    let mut alpha = original.chars().filter(|c| c.is_alphabetic());
    let Some(first_alpha) = alpha.next() else {
        out.push_str(replacement);
        return;
    };

    let first_upper = first_alpha.is_uppercase();
    let all_upper = first_upper && alpha.all(|c| c.is_uppercase());

    if all_upper {
        for c in replacement.chars() {
            for uc in c.to_uppercase() {
                out.push(uc);
            }
        }
    } else if first_upper {
        let mut rep_chars = replacement.chars();
        if let Some(first_rep) = rep_chars.next() {
            if let Some(uc) = first_rep.to_uppercase().next() {
                out.push(uc);
            } else {
                out.push(first_rep);
            }
            out.push_str(rep_chars.as_str());
        }
    } else {
        out.push_str(replacement);
    }
}

/// Preserves the case pattern of the original word when applying a replacement.
#[cfg(test)]
fn preserve_case_pattern(original: &str, replacement: &str) -> String {
    let mut out = String::with_capacity(replacement.len());
    write_preserved_case(&mut out, original, replacement);
    out
}

/// Extracts the punctuation prefix and suffix surrounding a word.
///
/// Offsets are computed from `char_indices` so they are always valid **byte**
/// boundaries.
fn extract_punctuation(word: &str) -> (&str, &str) {
    let start = word
        .char_indices()
        .find(|(_, c)| c.is_alphabetic())
        .map(|(i, _)| i);

    let Some(start) = start else {
        // No alphabetic characters at all. Report the whole word as prefix
        // rather than as both prefix and suffix (which would duplicate it).
        return (word, "");
    };

    let end = word
        .char_indices()
        .rev()
        .find(|(_, c)| c.is_alphabetic())
        .map(|(i, c)| i + c.len_utf8())
        .unwrap_or(start);

    (&word[..start], &word[end..])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_apply_custom_words_exact_match() {
        let text = "hello world";
        let custom_words = vec!["Hello".to_string(), "World".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "Hello World");
    }

    #[test]
    fn test_apply_custom_words_fuzzy_match() {
        let text = "helo wrold";
        let custom_words = vec!["hello".to_string(), "world".to_string()];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    #[test]
    fn test_preserve_case_pattern() {
        assert_eq!(preserve_case_pattern("HELLO", "world"), "WORLD");
        assert_eq!(preserve_case_pattern("Hello", "world"), "World");
        assert_eq!(preserve_case_pattern("hello", "WORLD"), "WORLD");
    }

    #[test]
    fn test_extract_punctuation() {
        assert_eq!(extract_punctuation("hello"), ("", ""));
        assert_eq!(extract_punctuation("!hello?"), ("!", "?"));
        assert_eq!(extract_punctuation("...hello..."), ("...", "..."));
    }

    /// Regression: offsets were previously counted in chars but used as byte
    /// indices, so any multi-byte non-alphabetic character panicked.
    #[test]
    fn test_extract_punctuation_multibyte_does_not_panic() {
        assert_eq!(extract_punctuation("😀hello"), ("😀", ""));
        assert_eq!(extract_punctuation("hello😀"), ("", "😀"));
        assert_eq!(extract_punctuation("😀hello😀"), ("😀", "😀"));
        assert_eq!(extract_punctuation("「hello」"), ("「", "」"));
        assert_eq!(extract_punctuation("—hello…"), ("—", "…"));
        assert_eq!(extract_punctuation("😀"), ("😀", ""));
        assert_eq!(extract_punctuation(""), ("", ""));
    }

    #[test]
    fn test_apply_custom_words_with_emoji_does_not_panic() {
        let custom_words = vec!["hello".to_string()];

        let result = apply_custom_words("😀helo", &custom_words, 0.5);
        assert_eq!(result, "😀hello");

        let result = apply_custom_words("helo😀", &custom_words, 0.5);
        assert_eq!(result, "hello😀");

        let result = apply_custom_words("「helo」", &custom_words, 0.5);
        assert_eq!(result, "「hello」");
    }

    #[test]
    fn test_preserve_case_pattern_ignores_non_alphabetic_prefix() {
        assert_eq!(preserve_case_pattern("😀HELLO", "world"), "WORLD");
        assert_eq!(preserve_case_pattern("😀Hello", "world"), "World");
        assert_eq!(preserve_case_pattern("😀hello", "world"), "world");
    }

    #[test]
    fn test_empty_custom_words() {
        let text = "hello world";
        let custom_words = vec![];
        let result = apply_custom_words(text, &custom_words, 0.5);
        assert_eq!(result, "hello world");
    }

    /// Regression: empty custom word entry must never panic.
    #[test]
    fn test_empty_custom_word_entry_does_not_panic() {
        let custom_words = vec![String::new(), "hello".to_string()];
        let result = apply_custom_words("helo there", &custom_words, 0.5);
        assert_eq!(result, "hello there");
    }

    #[test]
    fn test_threshold_zero_disables_correction() {
        let custom_words = vec!["Hello".to_string()];
        assert_eq!(
            apply_custom_words("hello helo", &custom_words, 0.0),
            "hello helo"
        );
    }

    #[test]
    fn test_phonetic_match_is_preferred_at_default_threshold() {
        let custom_words = vec!["Smith".to_string()];
        assert_eq!(apply_custom_words("smyth", &custom_words, 0.18), "Smith");
        assert_eq!(apply_custom_words("smitz", &custom_words, 0.18), "smitz");
    }

    #[test]
    fn test_overlong_words_are_not_corrected() {
        let long = "a".repeat(60);
        let custom_words = vec![long.to_uppercase()];
        assert_eq!(apply_custom_words(&long, &custom_words, 0.5), long);
    }

    #[test]
    fn test_soundex_classic_pairs_and_empty() {
        assert_eq!(soundex_code(""), None);
        assert_eq!(soundex_code("smith"), soundex_code("smyth"));
        assert_eq!(soundex_code("robert"), soundex_code("rupert"));
        assert_eq!(soundex_code("ashcraft"), soundex_code("ashcroft"));
        assert_ne!(soundex_code("smith"), soundex_code("smitz"));
    }

    #[test]
    fn test_levenshtein_bounded_matches_exact_distances() {
        let mut buf = Vec::new();
        assert_eq!(
            levenshtein_ascii_bounded(b"kitten", b"sitting", 10, &mut buf),
            Some(3)
        );
        assert_eq!(
            levenshtein_ascii_bounded(b"kitten", b"sitting", 3, &mut buf),
            None
        );
        let a: Vec<char> = "café".chars().collect();
        let b: Vec<char> = "cafe".chars().collect();
        assert_eq!(levenshtein_chars_bounded(&a, &b, 5, &mut buf), Some(1));
    }
}
