//! Bounded rendering of request-supplied keys for an error message.

/// Render `keys` with the reflected content bounded: at most `limit` keys (at least 1), each cut
/// to `max_length` characters with `…`, and `…and N more` for the rest. Un-allow-listed keys come
/// straight off the wire, so this caps how much of them a 400 and the logs reflect.
pub fn summarize(keys: &[String], limit: usize, max_length: usize) -> String {
    let shown = &keys[..keys.len().min(limit.max(1))];
    let mut summary = shown
        .iter()
        .map(|key| {
            if key.chars().count() > max_length {
                let mut cut: String = key.chars().take(max_length).collect();
                cut.push('…');
                cut
            } else {
                key.clone()
            }
        })
        .collect::<Vec<_>>()
        .join(", ");
    let remaining = keys.len() - shown.len();
    if remaining > 0 {
        summary.push_str(" …and ");
        summary.push_str(&remaining.to_string());
        summary.push_str(" more");
    }
    summary
}

#[cfg(test)]
mod tests {
    use super::summarize;

    fn keys(names: &[&str]) -> Vec<String> {
        names.iter().map(|name| (*name).to_owned()).collect()
    }

    #[test]
    fn joins_a_short_list_unchanged() {
        assert_eq!(summarize(&keys(&["a", "b"]), 5, 64), "a, b");
    }

    #[test]
    fn caps_the_keys_and_reports_the_remainder() {
        let list = keys(&["a", "b", "c", "d", "e", "f", "g"]);
        assert_eq!(summarize(&list, 5, 64), "a, b, c, d, e …and 2 more");
        assert_eq!(summarize(&list, 0, 64), "a …and 6 more");
    }

    #[test]
    fn truncates_an_over_long_key() {
        assert_eq!(summarize(&keys(&["ábcdef"]), 5, 3), "ábc…");
    }
}
