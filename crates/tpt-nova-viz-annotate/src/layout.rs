// SPDX-License-Identifier: MIT OR Apache-2.0
//! Text layout (`annotation_layout_driver`).

/// Splits annotation text into lines no wider than `max_chars` characters.
pub trait AnnotationLayoutDriver: Send + Sync {
    fn name(&self) -> &'static str;
    fn layout(&self, text: &str, max_chars: usize) -> Vec<String>;
}

/// Greedy word wrap. Words longer than the limit are split at character boundaries.
/// Explicit newlines are kept.
#[derive(Debug, Clone, Copy, Default)]
pub struct WordWrapLayout;

impl AnnotationLayoutDriver for WordWrapLayout {
    fn name(&self) -> &'static str {
        "word-wrap"
    }

    fn layout(&self, text: &str, max_chars: usize) -> Vec<String> {
        let max = max_chars.max(1);
        let mut lines = Vec::new();
        for paragraph in text.split('\n') {
            let mut current = String::new();
            let mut width = 0usize;
            for word in paragraph.split_whitespace() {
                let mut word = word.to_string();
                // Break over-long words into chunks.
                while word.chars().count() > max {
                    if !current.is_empty() {
                        lines.push(std::mem::take(&mut current));
                        width = 0;
                    }
                    let head: String = word.chars().take(max).collect();
                    lines.push(head);
                    word = word.chars().skip(max).collect();
                }
                let w = word.chars().count();
                if current.is_empty() {
                    current = word;
                    width = w;
                } else if width + 1 + w <= max {
                    current.push(' ');
                    current.push_str(&word);
                    width += 1 + w;
                } else {
                    lines.push(std::mem::take(&mut current));
                    current = word;
                    width = w;
                }
            }
            lines.push(current);
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wraps_and_keeps_newlines() {
        let l = WordWrapLayout.layout("the quick brown fox\njumps", 10);
        assert_eq!(l, vec!["the quick", "brown fox", "jumps"]);
        let long = WordWrapLayout.layout("abcdefghijkl", 5);
        assert_eq!(long, vec!["abcde", "fghij", "kl"]);
        assert_eq!(WordWrapLayout.layout("", 5), vec![""]);
    }
}
