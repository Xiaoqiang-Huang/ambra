use std::collections::HashMap;

pub const DEFAULT_RRF_K: f64 = 60.0;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RrfHit {
    pub id: i64,
    pub score: f64,
    pub in_vec: bool,
    pub in_fts: bool,
}

/// Escapes arbitrary user queries into a safe FTS5 `MATCH` expression.
///
/// Wraps every token that contains at least one alphanumeric character in double
/// quotes (doubling internal `"`), neutralizing FTS5 operators (`AND`, `OR`,
/// `NOT`, `NEAR`), column filters (`foo:bar`), prefixes (`*`), and punctuation
/// (`C++`, `[[link]]`, `a/b`). Returns `None` if no searchable token exists.
pub fn build_fts5_match_query(raw: &str) -> Option<String> {
    build_fts5_query_with_joiner(raw, " ")
}

/// Same safe escaping as [`build_fts5_match_query`], joining terms with `OR`
/// for relaxed recall when a strict `AND` query yields no hits.
pub fn build_fts5_or_query(raw: &str) -> Option<String> {
    build_fts5_query_with_joiner(raw, " OR ")
}

fn build_fts5_query_with_joiner(raw: &str, joiner: &str) -> Option<String> {
    let mut quoted_tokens: Vec<String> = Vec::new();

    for token in raw.split_whitespace() {
        if !token.chars().any(char::is_alphanumeric) {
            continue;
        }
        let escaped = token.replace('"', "\"\"");
        if !escaped.is_empty() {
            quoted_tokens.push(format!("\"{escaped}\""));
        }
    }

    if quoted_tokens.is_empty() {
        None
    } else {
        Some(quoted_tokens.join(joiner))
    }
}

/// Reciprocal Rank Fusion over two ranked ID lists (`vec_ids` and `fts_ids`).
///
/// Uses 1-based rank (`index + 1`): `score = sum(1 / (k + rank))`.
pub fn fuse_rrf(vec_ids: &[i64], fts_ids: &[i64], k: f64) -> Vec<RrfHit> {
    let k = if k <= 0.0 { DEFAULT_RRF_K } else { k };
    let mut map: HashMap<i64, RrfHit> = HashMap::new();

    for (idx, &id) in vec_ids.iter().enumerate() {
        let contrib = 1.0 / (k + (idx + 1) as f64);
        let entry = map.entry(id).or_insert(RrfHit {
            id,
            score: 0.0,
            in_vec: false,
            in_fts: false,
        });
        entry.score += contrib;
        entry.in_vec = true;
    }

    for (idx, &id) in fts_ids.iter().enumerate() {
        let contrib = 1.0 / (k + (idx + 1) as f64);
        let entry = map.entry(id).or_insert(RrfHit {
            id,
            score: 0.0,
            in_vec: false,
            in_fts: false,
        });
        entry.score += contrib;
        entry.in_fts = true;
    }

    let mut out: Vec<RrfHit> = map.into_values().collect();
    out.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.id.cmp(&b.id)));
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_dangerous_fts5_tokens() {
        assert_eq!(
            build_fts5_match_query("C++ foo:bar NOT OR AND (test)"),
            Some("\"C++\" \"foo:bar\" \"NOT\" \"OR\" \"AND\" \"(test)\"".to_string())
        );
        assert_eq!(
            build_fts5_match_query("a\"b 中文测试"),
            Some("\"a\"\"b\" \"中文测试\"".to_string())
        );
        assert_eq!(build_fts5_match_query("   +++ --- ???  "), None);
    }

    #[test]
    fn rrf_fuses_and_ranks_shared_items_higher() {
        let fused = fuse_rrf(&[10, 20, 30], &[20, 40, 10], DEFAULT_RRF_K);
        // id 10: 1/61 + 1/63, id 20: 1/62 + 1/61 => 10 and 20 tie?
        // 1/61 + 1/63 = 0.032266..., 1/62 + 1/61 = 0.032522... => 20 > 10 > 40 > 30
        assert_eq!(fused[0].id, 20);
        assert!(fused[0].in_vec && fused[0].in_fts);
        assert_eq!(fused[1].id, 10);
        assert_eq!(fused[2].id, 40);
        assert!(!fused[2].in_vec && fused[2].in_fts);
        assert_eq!(fused[3].id, 30);
    }
}
