//! Fuzzy matching for the quick switcher and command palette.

/// Score how well `query` matches `text`: every query character must appear
/// in order. Higher is better; `None` means no match. Consecutive runs, word
/// starts and an early first match score higher.
pub fn fuzzy_score(query: &str, text: &str) -> Option<f64> {
    let q: Vec<char> = query
        .chars()
        .filter(|c| !c.is_whitespace())
        .flat_map(char::to_lowercase)
        .collect();
    if q.is_empty() {
        return Some(0.0);
    }
    let t: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let (mut score, mut ti, mut run, mut first) = (0.0, 0, 0u32, None);
    for &ch in &q {
        let found = ti + t[ti..].iter().position(|&c| c == ch)?;
        first.get_or_insert(found);
        run = if found == ti { run + 1 } else { 1 };
        let word_start =
            found == 0 || matches!(t[found - 1], c if c.is_whitespace() || "/_-.".contains(c));
        score += 1.0 + f64::from(run) * 2.0 + if word_start { 3.0 } else { 0.0 };
        ti = found + 1;
    }
    if t.starts_with(&q) {
        score += 10.0;
    }
    if t == q {
        score += 20.0;
    }
    let first = first.map_or_default(|f| f as f64);
    Some(score - first * 0.1 - t.len() as f64 * 0.01)
}

/// Items matching `query`, best first; `keys` gives the texts to match
/// (title, aliases, path), and the best of them counts.
pub fn fuzzy_filter<'a, T, K>(query: &str, items: &'a [T], keys: K, limit: usize) -> Vec<&'a T>
where
    K: Fn(&T) -> Vec<&str>,
{
    let mut scored: Vec<(f64, &T)> = items
        .iter()
        .filter_map(|it| {
            keys(it)
                .into_iter()
                .filter_map(|k| fuzzy_score(query, k))
                .max_by(f64::total_cmp)
                .map(|s| (s, it))
        })
        .collect();
    scored.sort_by(|a, b| b.0.total_cmp(&a.0));
    scored.into_iter().take(limit).map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn order_and_misses() {
        assert!(fuzzy_score("xyz", "Dune").is_none());
        let exact = fuzzy_score("dune", "Dune").unwrap();
        let prefix = fuzzy_score("dune", "Dune Messiah").unwrap();
        let spread = fuzzy_score("dune", "Daily unexpected news").unwrap();
        assert!(
            exact > prefix && prefix > spread,
            "{exact} {prefix} {spread}"
        );
        assert_eq!(fuzzy_score("  ", "x"), Some(0.0));
    }

    #[test]
    fn filter_uses_the_best_key() {
        let notes = [
            ("Dune", "Books/Dune.md"),
            ("Welcome", "Welcome.md"),
            ("Messiah", "Books/Dune Messiah.md"),
        ];
        let got = fuzzy_filter("dune", &notes, |n| vec![n.0, n.1], 10);
        assert_eq!(
            got.iter().map(|n| n.0).collect::<Vec<_>>(),
            ["Dune", "Messiah"]
        );
    }
}
