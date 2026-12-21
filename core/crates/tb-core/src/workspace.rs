//! Saved multi-pane Workspace layouts, Snippets, and default cross-platform Keymap presets.

use serde::{Deserialize, Serialize};

/// Maximum number of simultaneous split panes supported in a single Workspace tab.
pub const MAX_WORKSPACE_PANES: usize = 16;

/// Split pane orientation axis.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SplitAxis {
    /// Side-by-side split (left / right).
    Vertical,
    /// Stacked split (top / bottom).
    Horizontal,
}

/// Recursive binary split-pane layout tree for a saved Workspace tab.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "node", rename_all = "snake_case")]
pub enum PaneNode {
    /// Terminal or SFTP leaf pane bound to a host or local shell.
    Leaf {
        /// Stable pane identifier within the workspace.
        pane_id: String,
        /// Optional saved host ID (`None` opens a local PTY shell).
        host_id: Option<String>,
        /// Optional initial working directory.
        initial_cwd: Option<String>,
    },
    /// Split container dividing space between two child nodes.
    Split {
        /// Split orientation.
        axis: SplitAxis,
        /// Split proportion for the first child in basis points (`1000..=9000`, `5000` = 50%).
        ratio_bps: u16,
        /// Left or top child node.
        first: Box<Self>,
        /// Right or bottom child node.
        second: Box<Self>,
    },
}

impl PaneNode {
    /// Counts the total number of leaf panes in this layout subtree.
    pub fn leaf_count(&self) -> usize {
        match self {
            Self::Leaf { .. } => 1,
            Self::Split { first, second, .. } => first.leaf_count() + second.leaf_count(),
        }
    }
}

/// Named multi-pane Workspace layout saved inside a Vault.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WorkspaceLayout {
    /// Stable workspace identifier.
    pub id: String,
    /// Owning vault identifier.
    pub vault_id: String,
    /// Display name shown in the Workspaces section and tab strip.
    pub name: String,
    /// Root split-pane layout node (must not exceed `MAX_WORKSPACE_PANES` leaves).
    pub root: PaneNode,
    /// Tunnel rule IDs automatically started with this workspace.
    pub auto_start_tunnel_ids: Vec<String>,
}

/// Parameterized reusable command template (`{{variable}}` placeholders).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    /// Stable snippet identifier.
    pub id: String,
    /// Owning vault identifier.
    pub vault_id: String,
    /// Display title in the Snippets picker.
    pub name: String,
    /// Optional organizational folder name.
    pub folder: Option<String>,
    /// Command script template body.
    pub body: String,
    /// Whether dispatching appends a trailing newline to execute immediately.
    pub execute_immediately: bool,
    /// Free-form tags for fuzzy search.
    pub tags: Vec<String>,
}

/// Built-in cross-platform keyboard shortcut preset.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum KeymapPreset {
    /// macOS Command-key spatial layout (`⌘K`, `⌘1`, `⌘D`, `⇧⌘K`).
    MacOs,
    /// Windows and Linux Control-key spatial layout (`Ctrl+K`, `Ctrl+1`, `Ctrl+Shift+D`).
    #[default]
    StandardDesktop,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pane_node_counts_nested_leaves() {
        let layout = PaneNode::Split {
            axis: SplitAxis::Vertical,
            ratio_bps: 5000,
            first: Box::new(PaneNode::Leaf {
                pane_id: "p1".to_owned(),
                host_id: Some("h1".to_owned()),
                initial_cwd: None,
            }),
            second: Box::new(PaneNode::Split {
                axis: SplitAxis::Horizontal,
                ratio_bps: 5000,
                first: Box::new(PaneNode::Leaf {
                    pane_id: "p2".to_owned(),
                    host_id: Some("h2".to_owned()),
                    initial_cwd: None,
                }),
                second: Box::new(PaneNode::Leaf {
                    pane_id: "p3".to_owned(),
                    host_id: None,
                    initial_cwd: Some("/var/log".to_owned()),
                }),
            }),
        };
        assert_eq!(layout.leaf_count(), 3);
    }
}
