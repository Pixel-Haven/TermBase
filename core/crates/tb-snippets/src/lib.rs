//! Parameterized command snippets and MultiExec broadcast multiplexer
//! (Milestone 0 foundation stub).

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use tb_core::Snippet;

/// Extracts unique `{{placeholder}}` variable names in order of first appearance.
pub fn extract_placeholders(snippet: &Snippet) -> Vec<String> {
    let mut vars = Vec::new();
    let mut rest = snippet.body.as_str();
    while let Some(start) = rest.find("{{") {
        let after_start = &rest[start + 2..];
        let Some(end) = after_start.find("}}") else {
            break;
        };
        let candidate = after_start[..end].trim();
        if !candidate.is_empty() && !vars.iter().any(|v| v == candidate) {
            vars.push(candidate.to_owned());
        }
        rest = &after_start[end + 2..];
    }
    vars
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_unique_snippet_placeholders() {
        let s = Snippet {
            id: "s1".to_owned(),
            vault_id: "v1".to_owned(),
            name: "Restart service".to_owned(),
            folder: None,
            body: "kubectl -n {{namespace}} rollout restart deploy/{{service}} && kubectl -n {{namespace}} get pods".to_owned(),
            execute_immediately: false,
            tags: vec![],
        };
        assert_eq!(extract_placeholders(&s), vec!["namespace", "service"]);
    }
}
