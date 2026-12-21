//! Parameterized command snippets and MultiExec broadcast multiplexer.

#![cfg_attr(
    not(test),
    deny(clippy::unwrap_used, clippy::expect_used, clippy::panic)
)]

use std::collections::BTreeMap;

use tb_core::{EnvironmentTier, Result, Snippet, TermBaseError};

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

/// Renders a snippet replacing all `{{var}}` placeholders; fails if any required variable is missing.
pub fn render_snippet(snippet: &Snippet, values: &BTreeMap<String, String>) -> Result<String> {
    let mut rendered = snippet.body.clone();
    for var in extract_placeholders(snippet) {
        let Some(val) = values.get(&var) else {
            return Err(TermBaseError::invalid_input(format!(
                "missing snippet variable: {var}"
            )));
        };
        let token = format!("{{{{{var}}}}}");
        rendered = rendered.replace(&token, val);
    }
    Ok(rendered)
}

/// Summary of an active MultiExec broadcast target set driving the high-visibility warning bar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MultiExecSummary {
    /// Total number of panes selected for mirrored input.
    pub target_count: usize,
    /// Number of targeted panes classified as `PRODUCTION`.
    pub production_count: usize,
}

/// Evaluates target panes for MultiExec broadcast warnings.
pub fn summarize_broadcast_targets(tiers: &[EnvironmentTier]) -> MultiExecSummary {
    let production_count = tiers
        .iter()
        .filter(|&&t| t == EnvironmentTier::Production)
        .count();
    MultiExecSummary {
        target_count: tiers.len(),
        production_count,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_and_renders_snippet_placeholders() {
        let s = Snippet {
            id: "s1".to_owned(),
            vault_id: "v1".to_owned(),
            name: "Restart service".to_owned(),
            folder: None,
            body: "kubectl -n {{namespace}} rollout restart deploy/{{service}}".to_owned(),
            execute_immediately: false,
            tags: vec![],
        };
        assert_eq!(extract_placeholders(&s), vec!["namespace", "service"]);
        let mut vals = BTreeMap::new();
        vals.insert("namespace".to_owned(), "platform".to_owned());
        vals.insert("service".to_owned(), "api".to_owned());
        assert_eq!(
            render_snippet(&s, &vals).unwrap(),
            "kubectl -n platform rollout restart deploy/api"
        );
    }
}
